use crate::config::AppConfig;
use crate::tools::compare::CompareToolState;
use ahash::{AHashMap, AHashSet};
use mcedit_core::{
    BlockRegistry, Chunk, ChunkPos, DimensionId, LodChunkSurface, LodChunkVoxels, World,
};
use mcedit_render::{
    CameraController, ChunkNeighborSnapshot, CompareWorldBSnapshot, LodColorTable, LodRaycastIndex,
    LodRegionKey, LodTileOccupancy, MeshOptions, OverlayMeshBuilder, SectionMeshData, ViewMode,
    WorldRenderer, mesh_chunk_compare, mesh_chunk_full, mesh_lod_overhead_tile,
    mesh_lod_overhead_tile_compare, mesh_lod_voxel_tile, mesh_lod_voxel_tile_compare,
};
use parking_lot::RwLock;
use rayon::prelude::*;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

type EvictState = (DimensionId, ChunkPos, i32, i32, bool);
type LodScanState = (DimensionId, (i32, i32), i32, i32, bool);
pub(crate) type SharedMeshChunkCache = Arc<RwLock<AHashMap<(DimensionId, ChunkPos), Arc<Chunk>>>>;

pub(crate) enum MeshTaskResult {
    Lod0Chunk {
        world_gen: u64,
        dim: DimensionId,
        pos: ChunkPos,
        mesh: SectionMeshData,
        loaded_clean: Option<Box<Chunk>>,
    },
    Lod0Aborted {
        world_gen: u64,
        dim: DimensionId,
        pos: ChunkPos,
    },
    LodRegion {
        world_gen: u64,
        dim: DimensionId,
        key: LodRegionKey,
        mesh: SectionMeshData,
        occupancy: Option<Arc<LodTileOccupancy>>,
        covered_chunks: Vec<ChunkPos>,
    },
}

pub(crate) struct StreamContext<'a> {
    pub config: &'a AppConfig,
    pub camera: &'a CameraController,
    pub compare: &'a CompareToolState,
    pub registry: &'a Arc<RwLock<BlockRegistry>>,
    pub lod_colors: &'a Arc<LodColorTable>,
}

/// Manages asynchronous multi-LOD chunk/region meshing, spiral scheduling, eviction,
/// VRAM budget synchronization, and the world-locked 4-state floor chunk grid.
pub(crate) struct ChunkStreamer {
    lod0_meshed: AHashSet<(DimensionId, ChunkPos)>,
    lod0_surface_only: AHashSet<(DimensionId, ChunkPos)>,
    lod0_inflight: AHashSet<(DimensionId, ChunkPos)>,
    lod0_priority_queue: VecDeque<ChunkPos>,
    lod_regions_meshed: AHashMap<(DimensionId, i32, i32), u8>,
    lod2d_regions_meshed: AHashSet<(DimensionId, i32, i32)>,
    lod_regions_inflight: AHashSet<(DimensionId, LodRegionKey)>,
    lod_region_chunks: AHashMap<(DimensionId, LodRegionKey), Vec<ChunkPos>>,
    pub lod_raycast: LodRaycastIndex,
    loaded_chunks_for_grid: AHashSet<(DimensionId, ChunkPos)>,
    mesh_tx: Sender<MeshTaskResult>,
    mesh_rx: Receiver<MeshTaskResult>,
    world_gen: u64,
    active_world_gen: Arc<AtomicU64>,
    urgent_near_active: Arc<AtomicUsize>,
    pub mesh_chunk_cache: SharedMeshChunkCache,

    spiral_lod0_radius: i32,
    spiral_lod0_offsets: Vec<(i32, i32)>,
    spiral_cursor: usize,
    last_lod0_cam_cp: Option<ChunkPos>,
    last_surface_upgrade_state: Option<(DimensionId, ChunkPos, bool)>,
    last_evict_state: Option<EvictState>,
    last_lod_scan_state: Option<LodScanState>,
    lod_schedule_dirty: bool,
    last_detail_distance: i32,
    active_lod_tiles: Vec<(i32, i32)>,
    lod_tiles_dirty: bool,

    pub chunk_grid_dirty: bool,
    grid_center_cp: ChunkPos,
    last_grid_vd: i32,
    last_grid_rebuild: Instant,
    last_streaming_status: Option<(String, Instant)>,

    /// Monotonically incremented on any chunk load, edit invalidation, or world clear.
    pub chunk_dirty_rev: u64,
}

impl ChunkStreamer {
    pub fn new() -> Self {
        let (mesh_tx, mesh_rx) = mpsc::channel();
        Self {
            lod0_meshed: AHashSet::new(),
            lod0_surface_only: AHashSet::new(),
            lod0_inflight: AHashSet::new(),
            lod0_priority_queue: VecDeque::new(),
            lod_regions_meshed: AHashMap::new(),
            lod2d_regions_meshed: AHashSet::new(),
            lod_regions_inflight: AHashSet::new(),
            lod_region_chunks: AHashMap::new(),
            lod_raycast: LodRaycastIndex::new(),
            loaded_chunks_for_grid: AHashSet::new(),
            mesh_tx,
            mesh_rx,
            world_gen: 1,
            active_world_gen: Arc::new(AtomicU64::new(1)),
            urgent_near_active: Arc::new(AtomicUsize::new(0)),
            mesh_chunk_cache: Arc::new(RwLock::new(AHashMap::new())),
            spiral_lod0_radius: -1,
            spiral_lod0_offsets: Vec::new(),
            spiral_cursor: 0,
            last_lod0_cam_cp: None,
            last_surface_upgrade_state: None,
            last_evict_state: None,
            last_lod_scan_state: None,
            lod_schedule_dirty: true,
            last_detail_distance: -1,
            active_lod_tiles: Vec::new(),
            lod_tiles_dirty: true,
            chunk_grid_dirty: true,
            grid_center_cp: ChunkPos::new(0, 0),
            last_grid_vd: -1,
            last_grid_rebuild: Instant::now() - Duration::from_secs(10),
            last_streaming_status: None,
            chunk_dirty_rev: 1,
        }
    }

    pub fn world_gen(&self) -> u64 {
        self.world_gen
    }

    pub fn streaming_status(&self, mode: ViewMode, detail_distance: i32) -> Option<String> {
        let lod0_active = self.lod0_inflight.len() + self.lod0_priority_queue.len();
        let lod_active = self.lod_regions_inflight.len();
        if let Some(msg) = format_active_streaming_status(lod0_active, lod_active) {
            return Some(msg);
        }
        let spiral_active = mode != ViewMode::Chunk2D
            && detail_distance > 0
            && self.spiral_cursor < self.spiral_lod0_offsets.len();
        if spiral_active {
            let pct = ((self.spiral_cursor as f32
                / (self.spiral_lod0_offsets.len().max(1) as f32))
                * 100.0)
                .clamp(0.0, 99.0) as u32;
            return Some(format!("Scanning chunks in range ({pct}%)..."));
        }
        if self.chunk_grid_dirty {
            return Some("Rebuilding chunk grid...".to_string());
        }
        if let Some((msg, at)) = &self.last_streaming_status
            && at.elapsed() < Duration::from_millis(300)
        {
            return Some(msg.clone());
        }
        None
    }

    pub fn on_camera_teleported(&mut self) {
        self.spiral_cursor = 0;
        self.last_lod0_cam_cp = None;
        self.last_surface_upgrade_state = None;
        self.last_evict_state = None;
        self.last_lod_scan_state = None;
        self.lod_schedule_dirty = true;
        self.chunk_grid_dirty = true;
    }

    pub fn request_reschedule(&mut self) {
        self.lod_schedule_dirty = true;
        self.spiral_cursor = 0;
    }

    pub fn invalidate_lod_meshes_only(&mut self, renderer: &mut WorldRenderer) {
        let keys: Vec<LodRegionKey> = self
            .lod_regions_meshed
            .iter()
            .map(|(&(_, rx8, rz8), &lod)| LodRegionKey { rx8, rz8, lod })
            .chain(
                self.lod2d_regions_meshed
                    .iter()
                    .map(|&(_, rx8, rz8)| LodRegionKey { rx8, rz8, lod: 3 }),
            )
            .collect();
        for key in keys {
            renderer.remove_lod_region(&key);
        }
        self.lod_regions_meshed.clear();
        self.lod2d_regions_meshed.clear();
        self.lod_regions_inflight.clear();
        self.lod_region_chunks.clear();
        self.lod_raycast.clear();
        self.lod_schedule_dirty = true;
    }

    /// Batch O(1)-per-chunk invalidation taking a single `mesh_chunk_cache` write lock.
    pub fn invalidate_chunks(
        &mut self,
        world: Option<&World>,
        chunks: &[ChunkPos],
        renderer: &mut WorldRenderer,
    ) {
        if chunks.is_empty() {
            return;
        }
        let Some(world) = world else {
            return;
        };
        let dim = world.active_dim;
        let mut cache_w = self.mesh_chunk_cache.write();
        let mut queued: AHashSet<ChunkPos> = self.lod0_priority_queue.iter().copied().collect();

        for &pos in chunks {
            renderer.invalidate_chunk(pos);
            let rx8 = pos.cx().div_euclid(8);
            let rz8 = pos.cz().div_euclid(8);

            self.lod0_meshed.remove(&(dim, pos));
            self.lod0_surface_only.remove(&(dim, pos));
            self.lod0_inflight.remove(&(dim, pos));
            cache_w.remove(&(dim, pos));
            self.lod_regions_meshed.remove(&(dim, rx8, rz8));
            self.lod2d_regions_meshed.remove(&(dim, rx8, rz8));
            for lod in 1u8..=3u8 {
                let key = LodRegionKey { rx8, rz8, lod };
                self.lod_regions_inflight.remove(&(dim, key));
                self.lod_region_chunks.remove(&(dim, key));
            }
            self.lod_raycast.remove(&(rx8, rz8));

            if !world.chunk_exists(dim, pos) {
                self.loaded_chunks_for_grid.remove(&(dim, pos));
            }
            if queued.insert(pos) {
                self.lod0_priority_queue.push_front(pos);
            }
        }
        drop(cache_w);

        self.lod_tiles_dirty = true;
        self.lod_schedule_dirty = true;
        self.chunk_grid_dirty = true;
        self.chunk_dirty_rev = self.chunk_dirty_rev.wrapping_add(1);
    }

    pub fn invalidate_all_meshes(&mut self, renderer: &mut WorldRenderer) {
        self.world_gen = self.world_gen.wrapping_add(1);
        self.active_world_gen
            .store(self.world_gen, Ordering::Relaxed);
        self.urgent_near_active.store(0, Ordering::Relaxed);
        self.mesh_chunk_cache.write().clear();
        mcedit_core::profiler::milestones_reset();
        while self.mesh_rx.try_recv().is_ok() {}
        renderer.clear_all_meshes();
        self.lod0_meshed.clear();
        self.lod0_surface_only.clear();
        self.lod0_inflight.clear();
        self.lod0_priority_queue.clear();
        self.lod_regions_meshed.clear();
        self.lod2d_regions_meshed.clear();
        self.lod_regions_inflight.clear();
        self.lod_region_chunks.clear();
        self.lod_raycast.clear();
        self.loaded_chunks_for_grid.clear();
        self.spiral_cursor = 0;
        self.last_lod0_cam_cp = None;
        self.last_surface_upgrade_state = None;
        self.last_evict_state = None;
        self.last_lod_scan_state = None;
        self.lod_schedule_dirty = true;
        self.lod_tiles_dirty = true;
        self.chunk_grid_dirty = true;
        self.chunk_dirty_rev = self.chunk_dirty_rev.wrapping_add(1);
    }

    fn ensure_lod0_spiral(&mut self, lod0_r: i32) {
        if self.spiral_lod0_radius != lod0_r {
            self.spiral_lod0_radius = lod0_r;
            let mut offsets = Vec::new();
            if lod0_r > 0 {
                let r2 = lod0_r * lod0_r;
                for dz in -lod0_r..=lod0_r {
                    for dx in -lod0_r..=lod0_r {
                        let d2 = dx * dx + dz * dz;
                        if d2 <= r2 {
                            offsets.push((d2, dx, dz));
                        }
                    }
                }
                offsets.sort_unstable_by_key(|(d2, _, _)| *d2);
            }
            self.spiral_lod0_offsets = offsets.into_iter().map(|(_, dx, dz)| (dx, dz)).collect();
        }
    }

    fn sync_renderer_evictions(&mut self, dim: DimensionId, renderer: &mut WorldRenderer) {
        let (evicted_lod0, evicted_lods) = renderer.take_evictions();
        if evicted_lod0.is_empty() && evicted_lods.is_empty() {
            return;
        }
        for cp in evicted_lod0 {
            self.lod0_surface_only.remove(&(dim, cp));
            if self.lod0_meshed.remove(&(dim, cp)) {
                let rx8 = cp.cx().div_euclid(8);
                let rz8 = cp.cz().div_euclid(8);
                let covered_by_lod = self.lod_regions_meshed.contains_key(&(dim, rx8, rz8))
                    || self.lod2d_regions_meshed.contains(&(dim, rx8, rz8));
                if !covered_by_lod && self.loaded_chunks_for_grid.remove(&(dim, cp)) {
                    self.chunk_grid_dirty = true;
                }
            }
        }
        for key in evicted_lods {
            if key.lod == 3 {
                self.lod2d_regions_meshed.remove(&(dim, key.rx8, key.rz8));
            } else if self.lod_regions_meshed.get(&(dim, key.rx8, key.rz8)) == Some(&key.lod) {
                self.lod_regions_meshed.remove(&(dim, key.rx8, key.rz8));
                self.lod_raycast.remove(&(key.rx8, key.rz8));
            }
            if let Some(chunks) = self.lod_region_chunks.remove(&(dim, key)) {
                for cp in chunks {
                    if !self.lod0_meshed.contains(&(dim, cp))
                        && self.loaded_chunks_for_grid.remove(&(dim, cp))
                    {
                        self.chunk_grid_dirty = true;
                    }
                }
            }
        }
    }

    /// Runs one frame of streaming: drains completed meshes, evicts distant chunks/tiles,
    /// schedules LOD 0 and LOD 1/2/2D work, flushes 4x4 GPU batches, and refreshes the floor grid.
    pub fn pump(
        &mut self,
        device: &wgpu::Device,
        renderer: &mut WorldRenderer,
        world: &mut Option<World>,
        ctx: &StreamContext<'_>,
        jobs_busy: bool,
        last_dim: &mut Option<DimensionId>,
    ) {
        let cam_cp = ChunkPos::new(
            (ctx.camera.pos.x / 16.0).floor() as i32,
            (ctx.camera.pos.z / 16.0).floor() as i32,
        );
        renderer.set_camera_chunk(cam_cp);
        renderer.diff_params = ctx.compare.config.shader_params();

        // 1. Drain completed async meshes from rayon (4ms frame budget)
        let uploaded_any = self.drain_completed_meshes(device, renderer, world, ctx.compare);

        // 2. Check active world & dimension transitions
        let vd = ctx.config.view_distance.clamp(2, 1024);
        if (cam_cp.cx() - self.grid_center_cp.cx())
            .abs()
            .max((cam_cp.cz() - self.grid_center_cp.cz()).abs())
            >= 2
            || self.last_grid_vd != vd
        {
            self.grid_center_cp = cam_cp;
            self.last_grid_vd = vd;
            self.chunk_grid_dirty = true;
        }

        // While a background job owns `world`, keep existing GPU meshes and chunk grid intact.
        if jobs_busy {
            return;
        }

        let Some(dim) = world.as_ref().map(|w| w.active_dim) else {
            if self.chunk_grid_dirty {
                renderer.set_chunk_grid(device, None);
                self.chunk_grid_dirty = false;
            }
            return;
        };
        if *last_dim != Some(dim) {
            *last_dim = Some(dim);
            self.invalidate_all_meshes(renderer);
        }
        self.sync_renderer_evictions(dim, renderer);

        let cam_r8 = (cam_cp.cx().div_euclid(8), cam_cp.cz().div_euclid(8));
        let detail_r = ctx.config.detail_distance.clamp(0, 128).min(vd);
        let reg_r = (vd + 7) / 8 + 1;
        let is_2d = ctx.camera.mode == ViewMode::Chunk2D;

        let detail_changed = self.last_detail_distance != detail_r;
        self.last_detail_distance = detail_r;
        self.ensure_lod0_spiral(detail_r);
        if detail_changed || self.last_lod0_cam_cp != Some(cam_cp) {
            self.spiral_cursor = 0;
            self.last_lod0_cam_cp = Some(cam_cp);
        }

        let Some(world_ref) = world.as_ref() else {
            return;
        };

        if self.lod_tiles_dirty {
            self.refresh_active_lod_tiles(world_ref, dim, ctx.compare);
        }

        // 3. Evict out-of-range LOD 0 chunks and far LOD super-regions when camera/config changes
        self.evict_out_of_range(dim, cam_cp, cam_r8, detail_r, vd, reg_r, detail_changed, is_2d, renderer);

        // 4. Schedule LOD 0 full-3D chunks completely off the main thread
        let near_area_pending = if !is_2d && detail_r > 0 {
            self.schedule_lod0_chunks(world_ref, dim, cam_cp, ctx, renderer)
        } else {
            false
        };

        // 5. Schedule true-3D 8x8-chunk LOD super-regions across active_lod_tiles
        self.schedule_lod_regions(
            world_ref,
            dim,
            cam_cp,
            cam_r8,
            detail_r,
            vd,
            is_2d,
            near_area_pending,
            ctx,
            renderer,
        );

        // Flush any dirty 4x4 LOD 0 GPU batches modified this frame and sync any VRAM evictions
        renderer.flush_dirty_batches(device);
        self.sync_renderer_evictions(dim, renderer);

        // 6. Rebuild static world-wide 4-state chunk grid at Y=min_y-4 when dirty
        let streaming = !self.lod0_inflight.is_empty() || !self.lod_regions_inflight.is_empty();
        let grid_due = self.chunk_grid_dirty
            && ((!streaming && self.last_grid_rebuild.elapsed() >= Duration::from_millis(90))
                || self.last_grid_rebuild.elapsed() >= Duration::from_millis(1000));
        if grid_due {
            self.rebuild_static_chunk_grid(device, renderer, world_ref, ctx.config, ctx.compare);
            self.last_streaming_status =
                Some(("Rebuilding chunk grid...".to_string(), Instant::now()));
        } else if uploaded_any || streaming {
            let lod0_active = self.lod0_inflight.len() + self.lod0_priority_queue.len();
            let lod_active = self.lod_regions_inflight.len();
            let msg = format_active_streaming_status(lod0_active, lod_active)
                .unwrap_or_else(|| "Processing terrain...".to_string());
            self.last_streaming_status = Some((msg, Instant::now()));
        }
    }

    fn drain_completed_meshes(
        &mut self,
        device: &wgpu::Device,
        renderer: &mut WorldRenderer,
        world: &mut Option<World>,
        compare: &CompareToolState,
    ) -> bool {
        let upload_start = Instant::now();
        let mut uploaded_any = false;
        let cmp_active = compare.is_active();
        let cmp_cfg_cur = compare.config;

        while upload_start.elapsed() < Duration::from_millis(4) {
            let Ok(result) = self.mesh_rx.try_recv() else {
                break;
            };
            match result {
                MeshTaskResult::Lod0Chunk {
                    world_gen,
                    dim,
                    pos,
                    mesh,
                    loaded_clean,
                } => {
                    if world_gen != self.world_gen {
                        continue;
                    }
                    uploaded_any = true;
                    self.lod0_inflight.remove(&(dim, pos));
                    let exists_in_b = cmp_active
                        && compare.world_b.as_ref().is_some_and(|wb| {
                            wb.any_chunk_overlapping_a(dim, pos, &cmp_cfg_cur)
                        });
                    if let Some(w) = world.as_mut()
                        && w.active_dim == dim
                        && (w.chunk_exists(dim, pos) || exists_in_b)
                    {
                        if let Some(clean_chunk) = loaded_clean {
                            w.insert_loaded_clean_chunk(dim, *clean_chunk);
                            self.chunk_dirty_rev = self.chunk_dirty_rev.wrapping_add(1);
                        }
                        renderer.upload_section(device, pos, mesh);
                        self.lod0_meshed.insert((dim, pos));
                        if self.loaded_chunks_for_grid.insert((dim, pos)) {
                            self.chunk_grid_dirty = true;
                        }
                    }
                }
                MeshTaskResult::Lod0Aborted {
                    world_gen,
                    dim,
                    pos,
                } => {
                    if world_gen != self.world_gen {
                        continue;
                    }
                    self.lod0_inflight.remove(&(dim, pos));
                }
                MeshTaskResult::LodRegion {
                    world_gen,
                    dim,
                    key,
                    mesh,
                    occupancy,
                    covered_chunks,
                } => {
                    if world_gen != self.world_gen {
                        continue;
                    }
                    uploaded_any = true;
                    self.lod_regions_inflight.remove(&(dim, key));
                    if world.as_ref().is_some_and(|w| w.active_dim == dim) {
                        if key.lod == 3 {
                            self.lod2d_regions_meshed.insert((dim, key.rx8, key.rz8));
                        } else {
                            if let Some(&old_lod) =
                                self.lod_regions_meshed.get(&(dim, key.rx8, key.rz8))
                                && old_lod != key.lod
                            {
                                let old_key = LodRegionKey {
                                    rx8: key.rx8,
                                    rz8: key.rz8,
                                    lod: old_lod,
                                };
                                renderer.remove_lod_region(&old_key);
                                self.lod_region_chunks.remove(&(dim, old_key));
                            }
                            self.lod_regions_meshed
                                .insert((dim, key.rx8, key.rz8), key.lod);
                            if let Some(occ) = occupancy {
                                self.lod_raycast.insert((key.rx8, key.rz8), occ);
                            }
                        }
                        renderer.upload_lod_region(device, key, &mesh);
                        for &cp in &covered_chunks {
                            if self.loaded_chunks_for_grid.insert((dim, cp)) {
                                self.chunk_grid_dirty = true;
                            }
                        }
                        self.lod_region_chunks.insert((dim, key), covered_chunks);
                    }
                }
            }
        }
        uploaded_any
    }

    fn refresh_active_lod_tiles(
        &mut self,
        world: &World,
        dim: DimensionId,
        compare: &CompareToolState,
    ) {
        self.lod_tiles_dirty = false;
        self.lod_schedule_dirty = true;
        let mut tile_set = AHashSet::new();
        if let Some(known) = world.known_chunks.get(&dim) {
            for &cp in known {
                tile_set.insert((cp.cx().div_euclid(8), cp.cz().div_euclid(8)));
            }
        }
        for (&(d, cp), oc) in &world.dirty_chunks {
            if d == dim && oc.is_some() {
                tile_set.insert((cp.cx().div_euclid(8), cp.cz().div_euclid(8)));
            }
        }
        if compare.is_active()
            && let Some(wb) = &compare.world_b
            && let Some(b_chunks) = wb.known_chunks.get(&dim)
        {
            let cmp_cfg = compare.config;
            for &cp_b in b_chunks {
                let (min_ax, max_ax, min_az, max_az) = cmp_cfg.world_a_chunk_bounds_for_b(cp_b);
                for az in min_az..=max_az {
                    for ax in min_ax..=max_ax {
                        tile_set.insert((ax.div_euclid(8), az.div_euclid(8)));
                    }
                }
            }
        }
        self.active_lod_tiles = tile_set.into_iter().collect();
    }

    #[allow(clippy::too_many_arguments)]
    fn evict_out_of_range(
        &mut self,
        dim: DimensionId,
        cam_cp: ChunkPos,
        cam_r8: (i32, i32),
        detail_r: i32,
        vd: i32,
        reg_r: i32,
        detail_changed: bool,
        is_2d: bool,
        renderer: &mut WorldRenderer,
    ) {
        let evict_state = (dim, cam_cp, detail_r, vd, is_2d);
        if self.last_evict_state == Some(evict_state) {
            return;
        }
        self.last_evict_state = Some(evict_state);

        if !is_2d {
            let to_evict_lod0: Vec<ChunkPos> = self
                .lod0_meshed
                .iter()
                .filter_map(|&(d, cp)| {
                    if d != dim {
                        return None;
                    }
                    let dx = cp.cx() - cam_cp.cx();
                    let dz = cp.cz() - cam_cp.cz();
                    let out_of_range = if detail_r == 0 {
                        true
                    } else if detail_changed {
                        dx * dx + dz * dz > detail_r * detail_r
                    } else {
                        dx.abs().max(dz.abs()) > detail_r + 2
                    };
                    out_of_range.then_some(cp)
                })
                .collect();
            if !to_evict_lod0.is_empty() {
                for cp in to_evict_lod0 {
                    renderer.remove_chunk_lod0_only(cp);
                    self.lod0_meshed.remove(&(dim, cp));
                    self.lod0_surface_only.remove(&(dim, cp));
                }
                self.lod_schedule_dirty = true;
            }
        }

        let reg_evict_r = reg_r + 2;
        let to_evict_regs: Vec<LodRegionKey> = self
            .lod_regions_meshed
            .iter()
            .filter_map(|(&(d, rx8, rz8), &lod)| {
                (d == dim && (rx8 - cam_r8.0).abs().max((rz8 - cam_r8.1).abs()) > reg_evict_r)
                    .then_some(LodRegionKey { rx8, rz8, lod })
            })
            .collect();
        for key in to_evict_regs {
            renderer.remove_lod_region(&key);
            self.lod_regions_meshed.remove(&(dim, key.rx8, key.rz8));
            self.lod_raycast.remove(&(key.rx8, key.rz8));
            if let Some(chunks) = self.lod_region_chunks.remove(&(dim, key)) {
                for cp in chunks {
                    if !self.lod0_meshed.contains(&(dim, cp)) {
                        self.loaded_chunks_for_grid.remove(&(dim, cp));
                        self.chunk_grid_dirty = true;
                    }
                }
            }
        }
    }

    fn schedule_lod0_chunks(
        &mut self,
        world: &World,
        dim: DimensionId,
        cam_cp: ChunkPos,
        ctx: &StreamContext<'_>,
        renderer: &WorldRenderer,
    ) -> bool {
        let compare_ctx = if ctx.compare.is_active() {
            ctx.compare
                .world_b
                .as_ref()
                .map(|wb| (wb.format.clone(), wb.chunk_cache.clone(), ctx.compare.config))
        } else {
            None
        };
        let compare_wb_ref = if ctx.compare.is_active() {
            ctx.compare.world_b.as_ref()
        } else {
            None
        };
        let cmp_cfg_live = ctx.compare.config;
        let chunk_exists_union = |cp: ChunkPos| -> bool {
            world.chunk_exists(dim, cp)
                || compare_wb_ref
                    .is_some_and(|wb| wb.any_chunk_overlapping_a(dim, cp, &cmp_cfg_live))
        };

        // Upgrade any distant surface-only chunks when camera enters 16-chunk range or drops below Y=40.
        // Gated on `(dim, cam_cp, cam_underground)` so we don't scan `lod0_surface_only` every frame.
        if !self.lod0_surface_only.is_empty() {
            let cam_underground = ctx.camera.pos.y <= 40.0;
            let upgrade_state = (dim, cam_cp, cam_underground);
            if self.last_surface_upgrade_state != Some(upgrade_state) {
                self.last_surface_upgrade_state = Some(upgrade_state);
                let to_upgrade: Vec<ChunkPos> = self
                    .lod0_surface_only
                    .iter()
                    .filter_map(|&(d, cp)| {
                        if d != dim {
                            return None;
                        }
                        if cam_underground {
                            return Some(cp);
                        }
                        let dx = cp.cx() - cam_cp.cx();
                        let dz = cp.cz() - cam_cp.cz();
                        (dx * dx + dz * dz <= 16 * 16).then_some(cp)
                    })
                    .collect();
                for cp in to_upgrade {
                    self.lod0_surface_only.remove(&(dim, cp));
                    self.lod0_meshed.remove(&(dim, cp));
                    self.lod0_priority_queue.push_back(cp);
                }
            }
        }

        let mut urgent_targets: Vec<ChunkPos> = Vec::new();
        while let Some(cp) = self.lod0_priority_queue.pop_front() {
            if chunk_exists_union(cp)
                && !self.lod0_meshed.contains(&(dim, cp))
                && !self.lod0_inflight.contains(&(dim, cp))
                && !urgent_targets.contains(&cp)
            {
                urgent_targets.push(cp);
            }
        }

        let mut near_area_pending = false;
        for &(dx, dz) in &self.spiral_lod0_offsets {
            if dx * dx + dz * dz > 32 {
                break;
            }
            if dx.abs() <= 4 && dz.abs() <= 4 {
                let cp = ChunkPos::new(cam_cp.cx() + dx, cam_cp.cz() + dz);
                if chunk_exists_union(cp) && !self.lod0_meshed.contains(&(dim, cp)) {
                    near_area_pending = true;
                    if !self.lod0_inflight.contains(&(dim, cp)) && !urgent_targets.contains(&cp) {
                        urgent_targets.push(cp);
                    }
                }
            }
        }

        {
            use mcedit_core::profiler::{Milestone, milestone_mark};
            if !self.lod0_meshed.is_empty() {
                milestone_mark(Milestone::FirstChunk);
                if !near_area_pending {
                    milestone_mark(Milestone::Near8x8);
                    if self.spiral_cursor >= self.spiral_lod0_offsets.len()
                        && self.lod0_inflight.is_empty()
                    {
                        milestone_mark(Milestone::FullDetail);
                    }
                }
            }
        }

        let mut batches_to_spawn: Vec<(Vec<ChunkPos>, bool)> = Vec::new();
        if !urgent_targets.is_empty() {
            for sub in urgent_targets.chunks(8) {
                batches_to_spawn.push((sub.to_vec(), true));
            }
        } else if !near_area_pending && self.lod0_inflight.len() < 96 {
            let lod0_vram_cap_d2 =
                if renderer.is_vram_near_limit() && !renderer.has_lod_regions() {
                    renderer.furthest_lod0_dist_sq()
                } else {
                    None
                };
            let max_new = (96 - self.lod0_inflight.len()).min(32);
            let mut outer_targets: Vec<ChunkPos> = Vec::with_capacity(max_new);
            let mut scanned_this_frame = 0usize;
            while outer_targets.len() < max_new
                && self.spiral_cursor < self.spiral_lod0_offsets.len()
                && scanned_this_frame < 8192
            {
                let (dx, dz) = self.spiral_lod0_offsets[self.spiral_cursor];
                if let Some(max_d2) = lod0_vram_cap_d2 {
                    let cand_d2 = (dx as i64) * (dx as i64) + (dz as i64) * (dz as i64);
                    if cand_d2 + 16 >= max_d2 {
                        break;
                    }
                }
                self.spiral_cursor += 1;
                scanned_this_frame += 1;
                let cp = ChunkPos::new(cam_cp.cx() + dx, cam_cp.cz() + dz);
                if chunk_exists_union(cp)
                    && !self.lod0_meshed.contains(&(dim, cp))
                    && !self.lod0_inflight.contains(&(dim, cp))
                {
                    outer_targets.push(cp);
                }
            }
            for sub in outer_targets.chunks(16) {
                batches_to_spawn.push((sub.to_vec(), false));
            }
        }

        for (batch_targets, is_urgent) in batches_to_spawn {
            let mut dirty_overrides: AHashMap<ChunkPos, Option<Arc<Chunk>>> = AHashMap::new();
            let mut already_in_world: AHashSet<ChunkPos> = AHashSet::new();
            for &cp in &batch_targets {
                self.lod0_inflight.insert((dim, cp));
                if world.get_loaded_chunk(dim, cp).is_some() {
                    already_in_world.insert(cp);
                }
                for neighbor in [
                    cp,
                    ChunkPos::new(cp.cx() + 1, cp.cz()),
                    ChunkPos::new(cp.cx() - 1, cp.cz()),
                    ChunkPos::new(cp.cx(), cp.cz() + 1),
                    ChunkPos::new(cp.cx(), cp.cz() - 1),
                ] {
                    if let Some(dirty_opt) = world.dirty_chunks.get(&(dim, neighbor)) {
                        dirty_overrides
                            .entry(neighbor)
                            .or_insert_with(|| dirty_opt.as_ref().cloned().map(Arc::new));
                    }
                }
            }

            if is_urgent {
                self.urgent_near_active
                    .fetch_add(batch_targets.len(), Ordering::Relaxed);
            }

            let format_arc = world.format.clone();
            let reg_arc = ctx.registry.clone();
            let cache_arc = self.mesh_chunk_cache.clone();
            let tx = self.mesh_tx.clone();
            let task_gen = self.world_gen;
            let active_gen = self.active_world_gen.clone();
            let urgent_near = self.urgent_near_active.clone();
            let cmp_batch = compare_ctx.clone();
            let mesh_opts = MeshOptions {
                fast_leaves: ctx.config.fast_leaves,
                rough_graphics: ctx.config.rough_graphics,
                show_hidden_ores: ctx.config.show_hidden_ores,
                hide_barriers: !ctx.config.show_barriers,
                cull_underground: false,
            };
            let cam_above_ground = ctx.camera.pos.y > 40.0;
            let mut inserted_surface_only = false;
            let batch_cull_flags: Vec<(ChunkPos, bool)> = batch_targets
                .iter()
                .map(|&cp| {
                    let dx = cp.cx() - cam_cp.cx();
                    let dz = cp.cz() - cam_cp.cz();
                    let cull_ug = cmp_batch.is_none()
                        && !is_urgent
                        && dim == DimensionId::Overworld
                        && cam_above_ground
                        && !ctx.config.show_hidden_ores
                        && dx * dx + dz * dz > 16 * 16;
                    if cull_ug {
                        self.lod0_surface_only.insert((dim, cp));
                        inserted_surface_only = true;
                    } else {
                        self.lod0_surface_only.remove(&(dim, cp));
                    }
                    (cp, cull_ug)
                })
                .collect();
            if inserted_surface_only {
                self.last_surface_upgrade_state = None;
            }

            rayon::spawn(move || {
                let abort_batch = |targets: &[ChunkPos]| {
                    if is_urgent {
                        urgent_near.fetch_sub(targets.len(), Ordering::Relaxed);
                    }
                    if active_gen.load(Ordering::Relaxed) == task_gen {
                        for &cp in targets {
                            let _ = tx.send(MeshTaskResult::Lod0Aborted {
                                world_gen: task_gen,
                                dim,
                                pos: cp,
                            });
                        }
                    }
                };

                if active_gen.load(Ordering::Relaxed) != task_gen
                    || (!is_urgent && urgent_near.load(Ordering::Relaxed) > 0)
                {
                    abort_batch(&batch_targets);
                    return;
                }

                // Collect unique chunks (targets + 4 cardinal neighbors) via AHashSet
                let mut needed_set: AHashSet<ChunkPos> =
                    AHashSet::with_capacity(batch_targets.len() * 5);
                {
                    let cache_r = cache_arc.read();
                    for &cp in &batch_targets {
                        for neighbor in [
                            cp,
                            ChunkPos::new(cp.cx() + 1, cp.cz()),
                            ChunkPos::new(cp.cx() - 1, cp.cz()),
                            ChunkPos::new(cp.cx(), cp.cz() + 1),
                            ChunkPos::new(cp.cx(), cp.cz() - 1),
                        ] {
                            if !dirty_overrides.contains_key(&neighbor)
                                && !cache_r.contains_key(&(dim, neighbor))
                            {
                                needed_set.insert(neighbor);
                            }
                        }
                    }
                }

                if !needed_set.is_empty() {
                    let needed: Vec<ChunkPos> = needed_set.into_iter().collect();
                    let use_exact_reg = cmp_batch.is_some();
                    let loaded_from_disk: Vec<(ChunkPos, Arc<Chunk>)> = needed
                        .into_par_iter()
                        .filter_map(|p| {
                            if active_gen.load(Ordering::Relaxed) != task_gen
                                || (!is_urgent && urgent_near.load(Ordering::Relaxed) > 0)
                            {
                                return None;
                            }
                            if let Some(existing) = cache_arc.read().get(&(dim, p)).cloned() {
                                return Some((p, existing));
                            }
                            if use_exact_reg {
                                format_arc
                                    .load_chunk_with_registry(dim, p, &reg_arc)
                                    .ok()
                                    .flatten()
                                    .map(|c| (p, Arc::new(c)))
                            } else {
                                let reg = reg_arc.read();
                                format_arc
                                    .load_chunk_readonly(dim, p, &reg)
                                    .ok()
                                    .flatten()
                                    .map(|c| (p, Arc::new(c)))
                            }
                        })
                        .collect();

                    if !loaded_from_disk.is_empty() {
                        let mut cache_w = cache_arc.write();
                        if cache_w.len() > 8192 {
                            cache_w.clear();
                        }
                        for (p, arc_c) in loaded_from_disk {
                            cache_w.insert((dim, p), arc_c);
                        }
                    }
                }

                // If Compare mode is active, load World B's overlapping chunks + neighbors in parallel
                if let Some((fmt_b, cache_b, cmp_cfg)) = &cmp_batch {
                    let mut needed_b_set: AHashSet<ChunkPos> =
                        AHashSet::with_capacity(batch_targets.len() * 6);
                    {
                        let cb_r = cache_b.read();
                        for &cp in &batch_targets {
                            for p_b in CompareWorldBSnapshot::needed_chunks(cp, cmp_cfg.block_offset)
                            {
                                if !cb_r.contains_key(&(dim, p_b)) {
                                    needed_b_set.insert(p_b);
                                }
                            }
                        }
                    }
                    if !needed_b_set.is_empty() {
                        let needed_b: Vec<ChunkPos> = needed_b_set.into_iter().collect();
                        let loaded_b: Vec<(ChunkPos, Arc<Chunk>)> = needed_b
                            .into_par_iter()
                            .filter_map(|p_b| {
                                if active_gen.load(Ordering::Relaxed) != task_gen
                                    || (!is_urgent && urgent_near.load(Ordering::Relaxed) > 0)
                                {
                                    return None;
                                }
                                if let Some(existing) = cache_b.read().get(&(dim, p_b)).cloned() {
                                    return Some((p_b, existing));
                                }
                                fmt_b
                                    .load_chunk_with_registry(dim, p_b, &reg_arc)
                                    .ok()
                                    .flatten()
                                    .map(|c| (p_b, Arc::new(c)))
                            })
                            .collect();
                        if !loaded_b.is_empty() {
                            let mut cb_w = cache_b.write();
                            if cb_w.len() > 8192 {
                                cb_w.clear();
                            }
                            for (p_b, arc_c) in loaded_b {
                                cb_w.insert((dim, p_b), arc_c);
                            }
                        }
                    }
                }

                if active_gen.load(Ordering::Relaxed) != task_gen
                    || (!is_urgent && urgent_near.load(Ordering::Relaxed) > 0)
                {
                    abort_batch(&batch_targets);
                    return;
                }

                batch_cull_flags.into_par_iter().for_each(|(cp, cull_ug)| {
                    if active_gen.load(Ordering::Relaxed) != task_gen {
                        if is_urgent {
                            urgent_near.fetch_sub(1, Ordering::Relaxed);
                        }
                        return;
                    }
                    if !is_urgent && urgent_near.load(Ordering::Relaxed) > 0 {
                        let _ = tx.send(MeshTaskResult::Lod0Aborted {
                            world_gen: task_gen,
                            dim,
                            pos: cp,
                        });
                        return;
                    }

                    // Batch all 5 World A chunk cache lookups under a single read lock!
                    let (center_a, east, west, south, north) = {
                        let cache_r = cache_arc.read();
                        let fetch_a = |p: ChunkPos| -> Option<Arc<Chunk>> {
                            if let Some(dirty_opt) = dirty_overrides.get(&p) {
                                return dirty_opt.clone();
                            }
                            cache_r.get(&(dim, p)).cloned()
                        };
                        (
                            fetch_a(cp),
                            fetch_a(ChunkPos::new(cp.cx() + 1, cp.cz())),
                            fetch_a(ChunkPos::new(cp.cx() - 1, cp.cz())),
                            fetch_a(ChunkPos::new(cp.cx(), cp.cz() + 1)),
                            fetch_a(ChunkPos::new(cp.cx(), cp.cz() - 1)),
                        )
                    };

                    let need_clean_copy =
                        !dirty_overrides.contains_key(&cp) && !already_in_world.contains(&cp);

                    if let Some((_, cache_b, cmp_cfg)) = &cmp_batch {
                        let snap_b = {
                            let cb_r = cache_b.read();
                            CompareWorldBSnapshot::from_fetcher(
                                cp,
                                cmp_cfg.block_offset,
                                |p_b| cb_r.get(&(dim, p_b)).cloned(),
                            )
                        };
                        if center_a.is_none()
                            && snap_b.as_ref().is_none_or(|sb| !sb.has_interior())
                        {
                            if is_urgent {
                                urgent_near.fetch_sub(1, Ordering::Relaxed);
                            }
                            let _ = tx.send(MeshTaskResult::Lod0Chunk {
                                world_gen: task_gen,
                                dim,
                                pos: cp,
                                mesh: SectionMeshData::default(),
                                loaded_clean: None,
                            });
                            return;
                        }
                        let loaded_clean = if need_clean_copy {
                            center_a.as_ref().map(|c| Box::new((**c).clone()))
                        } else {
                            None
                        };
                        let snap_a = center_a.map(|center| ChunkNeighborSnapshot {
                            center,
                            east,
                            west,
                            south,
                            north,
                        });
                        let mut opts = mesh_opts;
                        opts.cull_underground = cull_ug;
                        let mesh = {
                            let reg = reg_arc.read();
                            mesh_chunk_compare(
                                cp,
                                snap_a.as_ref(),
                                snap_b.as_ref(),
                                &reg,
                                opts,
                                *cmp_cfg,
                            )
                        };
                        if is_urgent {
                            urgent_near.fetch_sub(1, Ordering::Relaxed);
                        }
                        let _ = tx.send(MeshTaskResult::Lod0Chunk {
                            world_gen: task_gen,
                            dim,
                            pos: cp,
                            mesh,
                            loaded_clean,
                        });
                        return;
                    }

                    let Some(center) = center_a else {
                        if is_urgent {
                            urgent_near.fetch_sub(1, Ordering::Relaxed);
                        }
                        let _ = tx.send(MeshTaskResult::Lod0Chunk {
                            world_gen: task_gen,
                            dim,
                            pos: cp,
                            mesh: SectionMeshData::default(),
                            loaded_clean: None,
                        });
                        return;
                    };

                    let loaded_clean = if need_clean_copy {
                        Some(Box::new((*center).clone()))
                    } else {
                        None
                    };
                    let snap = ChunkNeighborSnapshot {
                        center,
                        east,
                        west,
                        south,
                        north,
                    };
                    let mut opts = mesh_opts;
                    opts.cull_underground = cull_ug;
                    let mesh = {
                        let reg = reg_arc.read();
                        mesh_chunk_full(&snap, &reg, opts)
                    };
                    if is_urgent {
                        urgent_near.fetch_sub(1, Ordering::Relaxed);
                    }
                    let _ = tx.send(MeshTaskResult::Lod0Chunk {
                        world_gen: task_gen,
                        dim,
                        pos: cp,
                        mesh,
                        loaded_clean,
                    });
                });
            });
        }

        near_area_pending
    }

    #[allow(clippy::too_many_arguments)]
    fn schedule_lod_regions(
        &mut self,
        world: &World,
        dim: DimensionId,
        cam_cp: ChunkPos,
        cam_r8: (i32, i32),
        detail_r: i32,
        vd: i32,
        is_2d: bool,
        near_area_pending: bool,
        ctx: &StreamContext<'_>,
        renderer: &WorldRenderer,
    ) {
        let lod_scan_state = (dim, cam_r8, detail_r, vd, is_2d);
        if self.last_lod_scan_state != Some(lod_scan_state) {
            self.last_lod_scan_state = Some(lod_scan_state);
            self.lod_schedule_dirty = true;
        }
        if !self.lod_schedule_dirty
            || (!is_2d && near_area_pending)
            || self.lod_regions_inflight.len() >= 16
            || self.active_lod_tiles.is_empty()
        {
            return;
        }

        let compare_ctx = if ctx.compare.is_active() {
            ctx.compare
                .world_b
                .as_ref()
                .map(|wb| (wb.format.clone(), wb.chunk_cache.clone(), ctx.compare.config))
        } else {
            None
        };
        let compare_wb_ref = if ctx.compare.is_active() {
            ctx.compare.world_b.as_ref()
        } else {
            None
        };
        let cmp_cfg_live = ctx.compare.config;

        let min_y = world.min_y();
        let max_y = world.max_y();
        let lod1_limit = (detail_r + 32).max(40);
        let detail_r2 = detail_r * detail_r;
        let vram_near_limit = renderer.is_vram_near_limit();
        let furthest_lod_d2 = if vram_near_limit {
            renderer.furthest_lod_dist_sq(is_2d)
        } else {
            None
        };
        let vram_full_without_lods = vram_near_limit && furthest_lod_d2.is_none();

        let mut candidates: Vec<(i32, i32, i32, u8, u8)> = Vec::new();
        if !vram_full_without_lods {
            for &(rx8, rz8) in &self.active_lod_tiles {
                let center_cx = rx8 * 8 + 4;
                let center_cz = rz8 * 8 + 4;
                let dx_i64 = (center_cx - cam_cp.cx()) as i64;
                let dz_i64 = (center_cz - cam_cp.cz()) as i64;
                let cand_d2 = dx_i64 * dx_i64 + dz_i64 * dz_i64;
                if let Some(max_d2) = furthest_lod_d2
                    && cand_d2 + 256 >= max_d2
                {
                    continue;
                }
                let dist_chunks = ((dx_i64 as f32).hypot(dz_i64 as f32)) as i32;
                if !is_2d && dist_chunks > vd + 8 {
                    continue;
                }
                if !is_2d && detail_r > 0 {
                    let max_dx = (rx8 * 8 - cam_cp.cx())
                        .abs()
                        .max((rx8 * 8 + 7 - cam_cp.cx()).abs());
                    let max_dz = (rz8 * 8 - cam_cp.cz())
                        .abs()
                        .max((rz8 * 8 + 7 - cam_cp.cz()).abs());
                    if max_dx * max_dx + max_dz * max_dz <= detail_r2 {
                        continue;
                    }
                }
                let (desired_lod, step) = if is_2d {
                    let s = if dist_chunks > 64 { 2u8 } else { 1u8 };
                    (3u8, s)
                } else if dist_chunks <= lod1_limit {
                    (1u8, 2u8)
                } else {
                    (2u8, 4u8)
                };
                let key = LodRegionKey {
                    rx8,
                    rz8,
                    lod: desired_lod,
                };
                let already_done = if is_2d {
                    self.lod2d_regions_meshed.contains(&(dim, rx8, rz8))
                } else {
                    self.lod_regions_meshed.get(&(dim, rx8, rz8)) == Some(&desired_lod)
                };
                if !already_done && !self.lod_regions_inflight.contains(&(dim, key)) {
                    candidates.push((dist_chunks, rx8, rz8, desired_lod, step));
                }
            }
        }
        candidates.sort_unstable_by_key(|c| c.0);
        let total_candidates = candidates.len();

        let mut dispatched = 0usize;
        for (_, rx8, rz8, desired_lod, step) in candidates {
            if dispatched >= 4 || self.lod_regions_inflight.len() >= 16 {
                break;
            }
            let key = LodRegionKey {
                rx8,
                rz8,
                lod: desired_lod,
            };

            let mut tile_chunks: Vec<(ChunkPos, Option<Arc<Chunk>>, bool, bool)> = Vec::new();
            for lz in 0..8 {
                for lx in 0..8 {
                    let cp = ChunkPos::new(rx8 * 8 + lx, rz8 * 8 + lz);
                    let in_a = world.chunk_exists(dim, cp);
                    let in_b = compare_wb_ref
                        .is_some_and(|wb| wb.any_chunk_overlapping_a(dim, cp, &cmp_cfg_live));
                    if in_a || in_b {
                        let override_chunk = if in_a {
                            world
                                .dirty_chunks
                                .get(&(dim, cp))
                                .and_then(|o| o.as_ref().cloned().map(Arc::new))
                        } else {
                            None
                        };
                        tile_chunks.push((cp, override_chunk, in_a, in_b));
                    }
                }
            }

            if tile_chunks.is_empty() {
                if is_2d {
                    self.lod2d_regions_meshed.insert((dim, rx8, rz8));
                } else {
                    self.lod_regions_meshed.insert((dim, rx8, rz8), desired_lod);
                }
                continue;
            }

            let mut b_tile_chunks: Vec<ChunkPos> = Vec::new();
            if let Some(wb) = compare_wb_ref {
                let [off_x, _, off_z] = cmp_cfg_live.block_offset;
                let min_bx = (rx8 * 128 + off_x).div_euclid(16);
                let max_bx = (rx8 * 128 + 127 + off_x).div_euclid(16);
                let min_bz = (rz8 * 128 + off_z).div_euclid(16);
                let max_bz = (rz8 * 128 + 127 + off_z).div_euclid(16);
                for bz in min_bz..=max_bz {
                    for bx in min_bx..=max_bx {
                        let cp_b = ChunkPos::new(bx, bz);
                        if wb.chunk_exists(dim, cp_b) {
                            b_tile_chunks.push(cp_b);
                        }
                    }
                }
            }

            self.lod_regions_inflight.insert((dim, key));
            dispatched += 1;

            let format_arc = world.format.clone();
            let reg_arc = ctx.registry.clone();
            let cache_arc = self.mesh_chunk_cache.clone();
            let palette_arc = ctx.lod_colors.clone();
            let tx = self.mesh_tx.clone();
            let task_gen = self.world_gen;
            let active_gen = self.active_world_gen.clone();
            let cmp_lod = compare_ctx.clone();
            let off_y = cmp_cfg_live.block_offset[1];
            let tile_min_y = compare_wb_ref.map_or(min_y, |wb| min_y.min(wb.min_y - off_y));
            let tile_max_y = compare_wb_ref.map_or(max_y, |wb| max_y.max(wb.max_y - off_y));

            let load_compare_chunk = |dim: DimensionId,
                                      cp: ChunkPos,
                                      override_c: Option<Arc<Chunk>>,
                                      cache: &crate::tools::compare::CompareChunkCache,
                                      fmt: &Arc<dyn mcedit_core::WorldFormat>,
                                      reg: &Arc<RwLock<BlockRegistry>>|
             -> Option<Arc<Chunk>> {
                override_c
                    .or_else(|| cache.read().get(&(dim, cp)).cloned())
                    .or_else(|| {
                        fmt.load_chunk_with_registry(dim, cp, reg)
                            .ok()
                            .flatten()
                            .map(Arc::new)
                    })
            };

            if is_2d {
                rayon::spawn(move || {
                    if active_gen.load(Ordering::Relaxed) != task_gen {
                        return;
                    }
                    if let Some((fmt_b, cache_b, cmp_cfg)) = cmp_lod {
                        let covered_chunks: Vec<ChunkPos> =
                            tile_chunks.iter().map(|(cp, _, _, _)| *cp).collect();
                        let surfs_a: Vec<LodChunkSurface> = tile_chunks
                            .into_par_iter()
                            .filter_map(|(cp, override_c, in_a, _)| {
                                if !in_a || active_gen.load(Ordering::Relaxed) != task_gen {
                                    return None;
                                }
                                load_compare_chunk(
                                    dim,
                                    cp,
                                    override_c,
                                    &cache_arc,
                                    &format_arc,
                                    &reg_arc,
                                )
                                .map(|c| LodChunkSurface::from_chunk(&c, &reg_arc.read()))
                            })
                            .collect();
                        let surfs_b: Vec<LodChunkSurface> = b_tile_chunks
                            .into_par_iter()
                            .filter_map(|cp_b| {
                                if active_gen.load(Ordering::Relaxed) != task_gen {
                                    return None;
                                }
                                load_compare_chunk(dim, cp_b, None, &cache_b, &fmt_b, &reg_arc)
                                    .map(|c| LodChunkSurface::from_chunk(&c, &reg_arc.read()))
                            })
                            .collect();
                        if active_gen.load(Ordering::Relaxed) != task_gen {
                            return;
                        }
                        let reg = reg_arc.read();
                        let mesh = mesh_lod_overhead_tile_compare(
                            rx8,
                            rz8,
                            &surfs_a,
                            &surfs_b,
                            step as usize,
                            &palette_arc,
                            tile_min_y,
                            tile_max_y,
                            &reg,
                            cmp_cfg,
                        );
                        let _ = tx.send(MeshTaskResult::LodRegion {
                            world_gen: task_gen,
                            dim,
                            key,
                            mesh,
                            occupancy: None,
                            covered_chunks,
                        });
                        return;
                    }
                    let surfaces: Vec<LodChunkSurface> = tile_chunks
                        .into_par_iter()
                        .filter_map(|(cp, override_c, in_a, _)| {
                            if !in_a || active_gen.load(Ordering::Relaxed) != task_gen {
                                return None;
                            }
                            let cached =
                                override_c.or_else(|| cache_arc.read().get(&(dim, cp)).cloned());
                            let reg = reg_arc.read();
                            if let Some(c) = cached {
                                Some(LodChunkSurface::from_chunk(&c, &reg))
                            } else {
                                format_arc
                                    .load_chunk_lod_surface(dim, cp, &reg)
                                    .ok()
                                    .flatten()
                            }
                        })
                        .collect();
                    if active_gen.load(Ordering::Relaxed) != task_gen {
                        return;
                    }
                    let covered_chunks: Vec<ChunkPos> = surfaces.iter().map(|s| s.pos).collect();
                    let reg = reg_arc.read();
                    let mesh = mesh_lod_overhead_tile(
                        rx8,
                        rz8,
                        &surfaces,
                        step as usize,
                        &palette_arc,
                        min_y,
                        max_y,
                        &reg,
                    );
                    let _ = tx.send(MeshTaskResult::LodRegion {
                        world_gen: task_gen,
                        dim,
                        key,
                        mesh,
                        occupancy: None,
                        covered_chunks,
                    });
                });
            } else {
                rayon::spawn(move || {
                    if active_gen.load(Ordering::Relaxed) != task_gen {
                        return;
                    }
                    if let Some((fmt_b, cache_b, cmp_cfg)) = cmp_lod {
                        let covered_chunks: Vec<ChunkPos> =
                            tile_chunks.iter().map(|(cp, _, _, _)| *cp).collect();
                        let voxels_a: Vec<LodChunkVoxels> = tile_chunks
                            .into_par_iter()
                            .filter_map(|(cp, override_c, in_a, _)| {
                                if !in_a || active_gen.load(Ordering::Relaxed) != task_gen {
                                    return None;
                                }
                                load_compare_chunk(
                                    dim,
                                    cp,
                                    override_c,
                                    &cache_arc,
                                    &format_arc,
                                    &reg_arc,
                                )
                                .map(|c| {
                                    LodChunkVoxels::from_chunk_exact(&c, step, &reg_arc.read())
                                })
                            })
                            .collect();
                        let voxels_b: Vec<LodChunkVoxels> = b_tile_chunks
                            .into_par_iter()
                            .filter_map(|cp_b| {
                                if active_gen.load(Ordering::Relaxed) != task_gen {
                                    return None;
                                }
                                load_compare_chunk(dim, cp_b, None, &cache_b, &fmt_b, &reg_arc)
                                    .map(|c| {
                                        LodChunkVoxels::from_chunk_exact(&c, step, &reg_arc.read())
                                    })
                            })
                            .collect();
                        if active_gen.load(Ordering::Relaxed) != task_gen {
                            return;
                        }
                        let reg = reg_arc.read();
                        let (mesh, occ) = mesh_lod_voxel_tile_compare(
                            rx8,
                            rz8,
                            &voxels_a,
                            &voxels_b,
                            step,
                            &palette_arc,
                            tile_min_y,
                            &reg,
                            cmp_cfg,
                        );
                        let _ = tx.send(MeshTaskResult::LodRegion {
                            world_gen: task_gen,
                            dim,
                            key,
                            mesh,
                            occupancy: Some(Arc::new(occ)),
                            covered_chunks,
                        });
                        return;
                    }
                    let voxels: Vec<LodChunkVoxels> = tile_chunks
                        .into_par_iter()
                        .filter_map(|(cp, override_c, in_a, _)| {
                            if !in_a || active_gen.load(Ordering::Relaxed) != task_gen {
                                return None;
                            }
                            let cached =
                                override_c.or_else(|| cache_arc.read().get(&(dim, cp)).cloned());
                            let reg = reg_arc.read();
                            if let Some(c) = cached {
                                Some(LodChunkVoxels::from_chunk(&c, step, &reg))
                            } else {
                                format_arc
                                    .load_chunk_lod_voxels(dim, cp, step, &reg)
                                    .ok()
                                    .flatten()
                            }
                        })
                        .collect();
                    if active_gen.load(Ordering::Relaxed) != task_gen {
                        return;
                    }
                    let covered_chunks: Vec<ChunkPos> = voxels.iter().map(|v| v.pos).collect();
                    let reg = reg_arc.read();
                    let (mesh, occ) =
                        mesh_lod_voxel_tile(rx8, rz8, &voxels, step, &palette_arc, min_y, &reg);
                    let _ = tx.send(MeshTaskResult::LodRegion {
                        world_gen: task_gen,
                        dim,
                        key,
                        mesh,
                        occupancy: Some(Arc::new(occ)),
                        covered_chunks,
                    });
                });
            }
        }
        if dispatched >= total_candidates {
            self.lod_schedule_dirty = false;
        }
    }

    fn rebuild_static_chunk_grid(
        &mut self,
        device: &wgpu::Device,
        renderer: &mut WorldRenderer,
        world: &World,
        config: &AppConfig,
        compare: &CompareToolState,
    ) {
        self.chunk_grid_dirty = false;
        self.last_grid_rebuild = Instant::now();

        if !config.show_floor_grid {
            renderer.set_chunk_grid(device, None);
            return;
        }

        let vd = config.view_distance.clamp(2, 1024);
        let min_cx = self.grid_center_cp.cx() - vd;
        let max_cx = self.grid_center_cp.cx() + vd;
        let min_cz = self.grid_center_cp.cz() - vd;
        let max_cz = self.grid_center_cp.cz() + vd;
        let min_rx = min_cx.div_euclid(32);
        let max_rx = max_cx.div_euclid(32);
        let min_rz = min_cz.div_euclid(32);
        let max_rz = max_cz.div_euclid(32);

        let dim = world.active_dim;
        let mut region_set: AHashSet<(i32, i32)> = AHashSet::new();
        if let Some(known) = world.known_regions.get(&dim) {
            for &(rx, rz) in known {
                if rx >= min_rx && rx <= max_rx && rz >= min_rz && rz <= max_rz {
                    region_set.insert((rx, rz));
                }
            }
        }
        for (&(d, cp), oc) in &world.dirty_chunks {
            if d == dim && oc.is_some() {
                let (rx, rz) = cp.region_pos();
                if rx >= min_rx && rx <= max_rx && rz >= min_rz && rz <= max_rz {
                    region_set.insert((rx, rz));
                }
            }
        }

        let compare_wb = if compare.is_active() {
            compare.world_b.as_ref()
        } else {
            None
        };
        let cmp_cfg = compare.config;
        if let Some(wb) = compare_wb
            && let Some(b_regions) = wb.known_regions.get(&dim)
        {
            let [off_x, _, off_z] = cmp_cfg.block_offset;
            for &(rx_b, rz_b) in b_regions {
                let r_min_ax = (rx_b * 512 - off_x).div_euclid(16).div_euclid(32);
                let r_max_ax = (rx_b * 512 + 511 - off_x).div_euclid(16).div_euclid(32);
                let r_min_az = (rz_b * 512 - off_z).div_euclid(16).div_euclid(32);
                let r_max_az = (rz_b * 512 + 511 - off_z).div_euclid(16).div_euclid(32);
                if r_max_ax < min_rx || r_min_ax > max_rx || r_max_az < min_rz || r_min_az > max_rz
                {
                    continue;
                }
                for rz in r_min_az.max(min_rz)..=r_max_az.min(max_rz) {
                    for rx in r_min_ax.max(min_rx)..=r_max_ax.min(max_rx) {
                        region_set.insert((rx, rz));
                    }
                }
            }
        }
        let mut regions: Vec<(i32, i32)> = region_set.into_iter().collect();
        regions.sort_unstable();

        // Position the grid 4.0 blocks below the bottom of the map so the map clearly floats above the grid
        let grid_y = world.min_y() as f32 - 4.0;
        let grid = OverlayMeshBuilder::build_universal_chunk_grid(
            min_cx,
            max_cx,
            min_cz,
            max_cz,
            grid_y,
            &regions,
            |cp| {
                world.chunk_exists(dim, cp)
                    || compare_wb.is_some_and(|wb| wb.any_chunk_overlapping_a(dim, cp, &cmp_cfg))
            },
            |cp| self.loaded_chunks_for_grid.contains(&(dim, cp)),
        );
        renderer.set_chunk_grid(device, Some(&grid));
    }
}

fn format_active_streaming_status(lod0_active: usize, lod_active: usize) -> Option<String> {
    if lod0_active > 0 && lod_active > 0 {
        Some(format!(
            "Processing terrain ({lod0_active} chunks, {lod_active} LOD tiles)..."
        ))
    } else if lod0_active > 0 {
        Some(format!("Processing 3D chunks ({lod0_active} in flight)..."))
    } else if lod_active > 0 {
        Some(format!("Processing LOD terrain ({lod_active} tiles)..."))
    } else {
        None
    }
}
