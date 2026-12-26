use crate::args::{ArgCursor, dim_slug, parse_box, parse_dim, parse_ivec3};
use crate::render_ctx::{
    HeadlessRenderer, SceneCacheKey, compose_contact_sheet, draw_2d_coordinate_ruler,
};
use crate::shot::{
    CameraPoseJson, ShotRequest, build_shot_overlays, clip_chunk_to_box, effective_clip_box,
    parse_shot_flag, resolve_cameras,
};
use crate::world_ctx::WorldContext;
use ahash::{AHashMap, AHashSet};
use glam::IVec3;
use image::RgbaImage;
use mcedit_core::{
    BlockStateId, BoundingBox, Chunk, ChunkPos, CompareConfig, CompareViewMode, DiffKind,
    DimensionId, LodChunkSurface, LodChunkVoxels, World, classify_block_diff,
};
use mcedit_formats::FormatRegistry;
use mcedit_render::{
    CameraController, ChunkNeighborSnapshot, CompareWorldBSnapshot, LodRegionKey, MeshOptions,
    SectionMeshData, ViewMode, mesh_chunk_compare, mesh_lod_overhead_tile_compare,
    mesh_lod_voxel_tile_compare,
};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct CompareRequest {
    pub world_b: PathBuf,
    pub offset: [i32; 3],
    pub hide_matching: bool,
    pub ignore_properties: bool,
    pub view_mode: String,
    pub stats_box: Option<String>,
    pub sample_limit: usize,
    #[serde(flatten)]
    pub shot: ShotRequest,
}

impl Default for CompareRequest {
    fn default() -> Self {
        Self {
            world_b: PathBuf::new(),
            offset: [0, 0, 0],
            hide_matching: false,
            ignore_properties: false,
            view_mode: "both".to_string(),
            stats_box: None,
            sample_limit: 50,
            shot: ShotRequest::default(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct DiffSample {
    pub pos: [i32; 3],
    pub kind: String,
    pub block_a: String,
    pub block_b: String,
}

#[derive(Debug, Serialize)]
pub struct CompareStatsReport {
    pub min: [i32; 3],
    pub max: [i32; 3],
    pub matched: u64,
    pub mismatched: u64,
    pub only_in_a: u64,
    pub only_in_b: u64,
    pub samples: Vec<DiffSample>,
}

#[derive(Debug, Serialize)]
pub struct CompareReport {
    pub world_a: String,
    pub world_b: String,
    pub dimension: String,
    pub offset: [i32; 3],
    pub outputs: Vec<String>,
    pub render_ms: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub views: Vec<CameraPoseJson>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stats: Option<CompareStatsReport>,
}

fn parse_compare_view_mode(s: &str) -> Result<(CompareViewMode, bool), String> {
    match s.trim().to_ascii_lowercase().as_str() {
        "both" | "all" | "diff" => Ok((CompareViewMode::Diff, false)),
        "only-a" | "only_a" | "a" => Ok((CompareViewMode::OnlyWorldA, false)),
        "only-b" | "only_b" | "b" => Ok((CompareViewMode::OnlyWorldB, false)),
        "diffs-only" | "diffs_only" | "diffs" => Ok((CompareViewMode::Diff, true)),
        other => Err(format!(
            "invalid --view-mode '{other}' (use both, only-a, only-b, or diffs-only)"
        )),
    }
}

/// Opens World B sharing World A's `BlockRegistry` so `BlockStateId`s compare identically.
pub fn open_world_b_shared(ctx_a: &WorldContext, path_b: &Path) -> Result<World, String> {
    let fmt_b = {
        let reg = ctx_a.registry.read();
        FormatRegistry::open_world(path_b, &reg)
            .map_err(|e| format!("failed to open world B '{}': {e}", path_b.display()))?
    };
    World::open(fmt_b, ctx_a.registry.clone(), 1)
        .map_err(|e| format!("failed to load world B '{}': {e}", path_b.display()))
}

fn load_world_b_chunks(
    world_b: &World,
    dim: DimensionId,
    positions: &[ChunkPos],
    cache_b: &mut AHashMap<ChunkPos, Arc<Chunk>>,
) {
    let mut to_load = Vec::new();
    let mut seen = AHashSet::new();
    for &cp in positions {
        if !cache_b.contains_key(&cp) && world_b.chunk_exists(dim, cp) && seen.insert(cp) {
            to_load.push(cp);
        }
    }
    if to_load.is_empty() {
        return;
    }
    let fmt = world_b.format.clone();
    let reg = world_b.registry.clone();
    let loaded: Vec<(ChunkPos, Arc<Chunk>)> = to_load
        .into_par_iter()
        .filter_map(|cp| {
            fmt.load_chunk_with_registry(dim, cp, &reg)
                .ok()
                .flatten()
                .map(|c| (cp, Arc::new(c)))
        })
        .collect();
    for (cp, arc) in loaded {
        cache_b.insert(cp, arc);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn compute_compare_stats(
    ctx_a: &mut WorldContext,
    world_b: &World,
    cache_b: &mut AHashMap<ChunkPos, Arc<Chunk>>,
    dim: DimensionId,
    box_: BoundingBox,
    cmp: CompareConfig,
    hide_barriers: bool,
    sample_limit: usize,
) -> CompareStatsReport {
    let chunks_a = ctx_a.chunks_in_box(dim, box_);
    ctx_a.ensure_chunks_loaded(dim, &chunks_a);

    let [ox, oy, oz] = cmp.block_offset;
    let b_box = BoundingBox::from_min_max(
        box_.min + IVec3::new(ox, oy, oz),
        box_.max + IVec3::new(ox, oy, oz),
    );
    let mut chunks_b = Vec::new();
    if !b_box.is_empty() {
        for cz in b_box.min.z.div_euclid(16)..=(b_box.max.z - 1).div_euclid(16) {
            for cx in b_box.min.x.div_euclid(16)..=(b_box.max.x - 1).div_euclid(16) {
                chunks_b.push(ChunkPos::new(cx, cz));
            }
        }
    }
    load_world_b_chunks(world_b, dim, &chunks_b, cache_b);

    let reg = ctx_a.registry.read();
    let mut matched = 0u64;
    let mut mismatched = 0u64;
    let mut only_in_a = 0u64;
    let mut only_in_b = 0u64;
    let mut samples = Vec::new();

    for wy in box_.min.y..box_.max.y {
        let by = wy + oy;
        for wz in box_.min.z..box_.max.z {
            let bz = wz + oz;
            let cz_a = wz.div_euclid(16);
            let lz_a = wz.rem_euclid(16) as usize;
            let cz_b = bz.div_euclid(16);
            let lz_b = bz.rem_euclid(16) as usize;
            for wx in box_.min.x..box_.max.x {
                let bx = wx + ox;
                let cp_a = ChunkPos::new(wx.div_euclid(16), cz_a);
                let lx_a = wx.rem_euclid(16) as usize;
                let id_a = ctx_a
                    .chunks
                    .get(&(dim, cp_a))
                    .map(|c| c.get_block(lx_a, wy, lz_a))
                    .unwrap_or(BlockStateId::AIR);

                let cp_b = ChunkPos::new(bx.div_euclid(16), cz_b);
                let lx_b = bx.rem_euclid(16) as usize;
                let id_b = cache_b
                    .get(&cp_b)
                    .map(|c| c.get_block(lx_b, by, lz_b))
                    .unwrap_or(BlockStateId::AIR);

                let kind = classify_block_diff(id_a, id_b, &reg, cmp.ignore_properties, hide_barriers);
                match kind {
                    DiffKind::Match => matched += 1,
                    DiffKind::Mismatch => {
                        mismatched += 1;
                        if samples.len() < sample_limit {
                            samples.push(DiffSample {
                                pos: [wx, wy, wz],
                                kind: "mismatch".to_string(),
                                block_a: reg.get_state(id_a).to_string(),
                                block_b: reg.get_state(id_b).to_string(),
                            });
                        }
                    }
                    DiffKind::OnlyInA => {
                        only_in_a += 1;
                        if samples.len() < sample_limit {
                            samples.push(DiffSample {
                                pos: [wx, wy, wz],
                                kind: "only_in_a".to_string(),
                                block_a: reg.get_state(id_a).to_string(),
                                block_b: "minecraft:air".to_string(),
                            });
                        }
                    }
                    DiffKind::OnlyInB => {
                        only_in_b += 1;
                        if samples.len() < sample_limit {
                            samples.push(DiffSample {
                                pos: [wx, wy, wz],
                                kind: "only_in_b".to_string(),
                                block_a: "minecraft:air".to_string(),
                                block_b: reg.get_state(id_b).to_string(),
                            });
                        }
                    }
                }
            }
        }
    }

    CompareStatsReport {
        min: box_.min.to_array(),
        max: (box_.max - IVec3::ONE).to_array(),
        matched,
        mismatched,
        only_in_a,
        only_in_b,
        samples,
    }
}

fn chunk_exists_union(
    world_a: &World,
    world_b: &World,
    dim: DimensionId,
    cmp: CompareConfig,
    cp_a: ChunkPos,
) -> bool {
    if world_a.chunk_exists(dim, cp_a) {
        return true;
    }
    let (x0, x1, z0, z1) = cmp.world_b_chunk_bounds_for_a(cp_a);
    for cz in z0..=z1 {
        for cx in x0..=x1 {
            if world_b.chunk_exists(dim, ChunkPos::new(cx, cz)) {
                return true;
            }
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn prepare_compare_scene(
    ctx_a: &mut WorldContext,
    world_b: &World,
    cache_b: &mut AHashMap<ChunkPos, Arc<Chunk>>,
    gpu: &mut HeadlessRenderer,
    dim: DimensionId,
    cam: &CameraController,
    mode: ViewMode,
    view_distance: i32,
    detail_distance: i32,
    mesh_opts: MeshOptions,
    cmp: CompareConfig,
    clip_box: Option<BoundingBox>,
) {
    let cam_cp = ChunkPos::new(
        (cam.pos.x / 16.0).floor() as i32,
        (cam.pos.z / 16.0).floor() as i32,
    );
    gpu.renderer.set_camera_chunk(cam_cp);

    let [ox, oy, oz] = cmp.block_offset;

    if mode == ViewMode::Chunk2D {
        let r = view_distance.clamp(4, 256);
        let min_rx8 = (cam_cp.cx() - r).div_euclid(8);
        let max_rx8 = (cam_cp.cx() + r).div_euclid(8);
        let min_rz8 = (cam_cp.cz() - r).div_euclid(8);
        let max_rz8 = (cam_cp.cz() + r).div_euclid(8);

        let mut regions = Vec::new();
        for rz8 in min_rz8..=max_rz8 {
            for rx8 in min_rx8..=max_rx8 {
                let key = LodRegionKey { rx8, rz8, lod: 3 };
                if gpu.uploaded_lods.contains(&(dim, key)) {
                    continue;
                }
                let has_any = (0..8).any(|dz| {
                    (0..8).any(|dx| {
                        chunk_exists_union(
                            &ctx_a.world,
                            world_b,
                            dim,
                            cmp,
                            ChunkPos::new(rx8 * 8 + dx, rz8 * 8 + dz),
                        )
                    })
                });
                if has_any {
                    regions.push((rx8, rz8));
                }
            }
        }

        if !regions.is_empty() {
            let fmt_a = ctx_a.world.format.clone();
            let fmt_b = world_b.format.clone();
            let reg = ctx_a.registry.clone();
            let min_y = ctx_a.world.min_y();
            let max_y = ctx_a.world.max_y();
            let lod_colors = &gpu.lod_colors;

            let meshes: Vec<(LodRegionKey, SectionMeshData)> = regions
                .into_par_iter()
                .filter_map(|(rx8, rz8)| {
                    let mut surfs_a = Vec::new();
                    let mut surfs_b = Vec::new();
                    let mut b_seen = AHashSet::new();
                    for dz in 0..8 {
                        for dx in 0..8 {
                            let cp = ChunkPos::new(rx8 * 8 + dx, rz8 * 8 + dz);
                            if let Ok(Some(ch)) = fmt_a.load_chunk_with_registry(dim, cp, &reg) {
                                let ch = if let Some(c) = clip_box {
                                    clip_chunk_to_box(&ch, c)
                                } else {
                                    ch
                                };
                                let r = reg.read();
                                surfs_a.push(LodChunkSurface::from_chunk(&ch, &r));
                            }
                            let (bx0, bx1, bz0, bz1) = cmp.world_b_chunk_bounds_for_a(cp);
                            for cz_b in bz0..=bz1 {
                                for cx_b in bx0..=bx1 {
                                    let cp_b = ChunkPos::new(cx_b, cz_b);
                                    if b_seen.insert(cp_b)
                                        && let Ok(Some(ch)) =
                                            fmt_b.load_chunk_with_registry(dim, cp_b, &reg)
                                    {
                                        let r = reg.read();
                                        surfs_b.push(LodChunkSurface::from_chunk(&ch, &r));
                                    }
                                }
                            }
                        }
                    }
                    if surfs_a.is_empty() && surfs_b.is_empty() {
                        return None;
                    }
                    let r = reg.read();
                    let mesh = mesh_lod_overhead_tile_compare(
                        rx8, rz8, &surfs_a, &surfs_b, 1, lod_colors, min_y, max_y, &r, cmp,
                    );
                    (!mesh.is_empty()).then_some((LodRegionKey { rx8, rz8, lod: 3 }, mesh))
                })
                .collect();

            for (key, mesh) in meshes {
                gpu.renderer.upload_lod_region(&gpu.device, key, &mesh);
                gpu.uploaded_lods.insert((dim, key));
            }
        }
        return;
    }

    // 3D Compare LOD 0
    let lod0_r = detail_distance.clamp(0, view_distance.clamp(2, 256));
    let mut targets_a: Vec<ChunkPos> = Vec::new();
    let (min_cx, max_cx, min_cz, max_cz) =
        if let Some(clip) = clip_box.filter(|c| c.min.x > i32::MIN / 4 && c.max.x < i32::MAX / 4) {
            (
                clip.min.x.div_euclid(16),
                (clip.max.x - 1).div_euclid(16),
                clip.min.z.div_euclid(16),
                (clip.max.z - 1).div_euclid(16),
            )
        } else {
            (
                cam_cp.cx() - lod0_r,
                cam_cp.cx() + lod0_r,
                cam_cp.cz() - lod0_r,
                cam_cp.cz() + lod0_r,
            )
        };
    for cz in min_cz..=max_cz {
        for cx in min_cx..=max_cx {
            let cp = ChunkPos::new(cx, cz);
            let dx = cx - cam_cp.cx();
            let dz = cz - cam_cp.cz();
            if clip_box.is_none() && dx * dx + dz * dz > lod0_r * lod0_r {
                continue;
            }
            if !gpu.uploaded_lod0.contains(&(dim, cp))
                && chunk_exists_union(&ctx_a.world, world_b, dim, cmp, cp)
            {
                targets_a.push(cp);
            }
        }
    }

    if !targets_a.is_empty() {
        let mut need_a = Vec::with_capacity(targets_a.len() * 5);
        let mut need_b = Vec::with_capacity(targets_a.len() * 9);
        for &cp in &targets_a {
            for nb in [
                cp,
                ChunkPos::new(cp.cx() + 1, cp.cz()),
                ChunkPos::new(cp.cx() - 1, cp.cz()),
                ChunkPos::new(cp.cx(), cp.cz() + 1),
                ChunkPos::new(cp.cx(), cp.cz() - 1),
            ] {
                need_a.push(nb);
            }
            let (bx0, bx1, bz0, bz1) = cmp.world_b_chunk_bounds_for_a(cp);
            for cz_b in (bz0 - 1)..=(bz1 + 1) {
                for cx_b in (bx0 - 1)..=(bx1 + 1) {
                    need_b.push(ChunkPos::new(cx_b, cz_b));
                }
            }
        }
        ctx_a.ensure_chunks_loaded(dim, &need_a);
        load_world_b_chunks(world_b, dim, &need_b, cache_b);

        let clipped_a: Option<AHashMap<ChunkPos, Arc<Chunk>>> = clip_box.map(|clip| {
            let unique: Vec<ChunkPos> = need_a
                .iter()
                .copied()
                .collect::<AHashSet<_>>()
                .into_iter()
                .collect();
            let pairs: Vec<(ChunkPos, Arc<Chunk>)> = unique
                .into_par_iter()
                .filter_map(|cp| {
                    ctx_a
                        .chunks
                        .get(&(dim, cp))
                        .map(|c| (cp, Arc::new(clip_chunk_to_box(c, clip))))
                })
                .collect();
            pairs.into_iter().collect()
        });
        let clipped_b: Option<AHashMap<ChunkPos, Arc<Chunk>>> = clip_box.map(|clip| {
            let b_clip = BoundingBox::from_min_max(
                clip.min + IVec3::new(ox, oy, oz),
                clip.max + IVec3::new(ox, oy, oz),
            );
            let unique: Vec<ChunkPos> = need_b
                .iter()
                .copied()
                .collect::<AHashSet<_>>()
                .into_iter()
                .collect();
            let pairs: Vec<(ChunkPos, Arc<Chunk>)> = unique
                .into_par_iter()
                .filter_map(|cp| {
                    cache_b
                        .get(&cp)
                        .map(|c| (cp, Arc::new(clip_chunk_to_box(c, b_clip))))
                })
                .collect();
            pairs.into_iter().collect()
        });

        let reg = ctx_a.registry.read();
        let meshed: Vec<(ChunkPos, SectionMeshData)> = targets_a
            .into_par_iter()
            .map(|cp| {
                let snap_a = if let Some(ca) = &clipped_a {
                    ca.get(&cp).cloned().map(|center| ChunkNeighborSnapshot {
                        center,
                        east: ca.get(&ChunkPos::new(cp.cx() + 1, cp.cz())).cloned(),
                        west: ca.get(&ChunkPos::new(cp.cx() - 1, cp.cz())).cloned(),
                        south: ca.get(&ChunkPos::new(cp.cx(), cp.cz() + 1)).cloned(),
                        north: ca.get(&ChunkPos::new(cp.cx(), cp.cz() - 1)).cloned(),
                    })
                } else {
                    ctx_a.build_neighbor_snapshot(dim, cp)
                };
                let snap_b = CompareWorldBSnapshot::from_fetcher(cp, cmp.block_offset, |p| {
                    if let Some(cb) = &clipped_b {
                        cb.get(&p).cloned()
                    } else {
                        cache_b.get(&p).cloned()
                    }
                });
                let data = mesh_chunk_compare(
                    cp,
                    snap_a.as_ref(),
                    snap_b.as_ref(),
                    &reg,
                    mesh_opts,
                    cmp,
                );
                (cp, data)
            })
            .collect();
        drop(reg);

        for (cp, data) in meshed {
            gpu.renderer.upload_section(&gpu.device, cp, data);
            gpu.uploaded_lod0.insert((dim, cp));
        }
    }

    // Distant 3D Compare LODs
    let skip_distant = clip_box.is_some_and(|c| c.min.x > i32::MIN / 4);
    if !skip_distant && view_distance > lod0_r {
        let vd = view_distance.clamp(2, 256);
        let min_rx8 = (cam_cp.cx() - vd).div_euclid(8);
        let max_rx8 = (cam_cp.cx() + vd).div_euclid(8);
        let min_rz8 = (cam_cp.cz() - vd).div_euclid(8);
        let max_rz8 = (cam_cp.cz() + vd).div_euclid(8);

        let mut lod_jobs = Vec::new();
        for rz8 in min_rz8..=max_rz8 {
            for rx8 in min_rx8..=max_rx8 {
                let dx = rx8 * 8 + 4 - cam_cp.cx();
                let dz = rz8 * 8 + 4 - cam_cp.cz();
                let dist = ((dx * dx + dz * dz) as f32).sqrt();
                if dist > vd as f32 + 8.0 {
                    continue;
                }
                let lod = if dist <= (lod0_r as f32 + 24.0) { 1u8 } else { 2u8 };
                let key = LodRegionKey { rx8, rz8, lod };
                if gpu.uploaded_lods.contains(&(dim, key)) {
                    continue;
                }
                let has_any = (0..8).any(|cz| {
                    (0..8).any(|cx| {
                        chunk_exists_union(
                            &ctx_a.world,
                            world_b,
                            dim,
                            cmp,
                            ChunkPos::new(rx8 * 8 + cx, rz8 * 8 + cz),
                        )
                    })
                });
                if has_any {
                    lod_jobs.push(key);
                }
            }
        }

        if !lod_jobs.is_empty() {
            let fmt_a = ctx_a.world.format.clone();
            let fmt_b = world_b.format.clone();
            let reg = ctx_a.registry.clone();
            let min_y = ctx_a.world.min_y();
            let lod_colors = &gpu.lod_colors;

            let meshes: Vec<(LodRegionKey, SectionMeshData)> = lod_jobs
                .into_par_iter()
                .filter_map(|key| {
                    let step = if key.lod == 1 { 2u8 } else { 4u8 };
                    let mut vox_a = Vec::new();
                    let mut vox_b = Vec::new();
                    let mut b_seen = AHashSet::new();
                    for dz in 0..8 {
                        for dx in 0..8 {
                            let cp = ChunkPos::new(key.rx8 * 8 + dx, key.rz8 * 8 + dz);
                            if let Ok(Some(ch)) = fmt_a.load_chunk_with_registry(dim, cp, &reg) {
                                let r = reg.read();
                                vox_a.push(LodChunkVoxels::from_chunk_exact(&ch, step, &r));
                            }
                            let (bx0, bx1, bz0, bz1) = cmp.world_b_chunk_bounds_for_a(cp);
                            for cz_b in bz0..=bz1 {
                                for cx_b in bx0..=bx1 {
                                    let cp_b = ChunkPos::new(cx_b, cz_b);
                                    if b_seen.insert(cp_b)
                                        && let Ok(Some(ch)) =
                                            fmt_b.load_chunk_with_registry(dim, cp_b, &reg)
                                    {
                                        let r = reg.read();
                                        vox_b.push(LodChunkVoxels::from_chunk_exact(&ch, step, &r));
                                    }
                                }
                            }
                        }
                    }
                    if vox_a.is_empty() && vox_b.is_empty() {
                        return None;
                    }
                    let r = reg.read();
                    let (mesh, _) = mesh_lod_voxel_tile_compare(
                        key.rx8, key.rz8, &vox_a, &vox_b, step, lod_colors, min_y, &r, cmp,
                    );
                    (!mesh.is_empty()).then_some((key, mesh))
                })
                .collect();

            for (key, mesh) in meshes {
                gpu.renderer.upload_lod_region(&gpu.device, key, &mesh);
                gpu.uploaded_lods.insert((dim, key));
            }
        }
    }
}

pub fn execute_compare(
    ctx_a: &mut WorldContext,
    gpu: Option<&mut HeadlessRenderer>,
    req: &CompareRequest,
) -> Result<CompareReport, String> {
    let t0 = Instant::now();
    let dim = parse_dim(&req.shot.dim)?;
    let (view_mode, force_hide_matching) = parse_compare_view_mode(&req.view_mode)?;
    let cmp = CompareConfig {
        enabled: true,
        view_mode,
        hide_matching: req.hide_matching || force_hide_matching,
        ignore_properties: req.ignore_properties,
        block_offset: req.offset,
        ..Default::default()
    };

    let world_b = open_world_b_shared(ctx_a, &req.world_b)?;
    let mut cache_b: AHashMap<ChunkPos, Arc<Chunk>> = AHashMap::new();

    let stats_box_str = req.stats_box.as_deref().or(req.shot.frame_box.as_deref());
    let stats = if let Some(s) = stats_box_str {
        let b = parse_box(s)?;
        Some(compute_compare_stats(
            ctx_a,
            &world_b,
            &mut cache_b,
            dim,
            b,
            cmp,
            !req.shot.show_barriers,
            req.sample_limit,
        ))
    } else {
        None
    };

    let mut saved_paths = Vec::new();
    let mut pose_meta = Vec::new();

    if let Some(out_path) = &req.shot.output {
        let gpu = gpu.ok_or("internal error: GPU renderer required when output path is given")?;
        let clip_box = effective_clip_box(&req.shot, ctx_a.world.min_y(), ctx_a.world.max_y())?;
        let highlight_box = match &req.shot.highlight_box {
            Some(s) => Some(parse_box(s)?),
            None => None,
        };
        mcedit_core::set_hide_barriers(!req.shot.show_barriers);
        gpu.renderer.diff_params = cmp.shader_params();

        let compare_sig = format!(
            "{}:{:?}:{}:{}:{:?}",
            req.world_b.display(),
            cmp.block_offset,
            cmp.hide_matching,
            cmp.ignore_properties,
            cmp.view_mode
        );
        gpu.sync_scene_key(SceneCacheKey {
            dim,
            fast_leaves: req.shot.fast_leaves,
            clear_glass: req.shot.clear_glass,
            barrier_glass_style: req.shot.barrier_glass_style,
            rough_graphics: req.shot.rough_graphics,
            show_hidden_ores: req.shot.show_hidden_ores,
            show_barriers: req.shot.show_barriers,
            clip_box,
            compare_sig: Some(compare_sig),
        });

        let mesh_opts = MeshOptions {
            fast_leaves: req.shot.fast_leaves,
            clear_glass: req.shot.clear_glass,
            barrier_glass_style: req.shot.barrier_glass_style,
            rough_graphics: req.shot.rough_graphics,
            show_hidden_ores: req.shot.show_hidden_ores,
            hide_barriers: !req.shot.show_barriers,
        };
        let (mode, cams) = resolve_cameras(ctx_a, dim, &req.shot)?;
        let sky = ctx_a.sky_color(dim, req.shot.black_skybox);

        let mut tiles: Vec<(String, RgbaImage)> = Vec::with_capacity(cams.len());
        for (label, cam) in &cams {
            prepare_compare_scene(
                ctx_a,
                &world_b,
                &mut cache_b,
                gpu,
                dim,
                cam,
                mode,
                req.shot.view_distance,
                req.shot.detail_distance,
                mesh_opts,
                cmp,
                clip_box,
            );
            gpu.renderer
                .set_sign_text_mesh(&gpu.device, &gpu.queue, None);
            let ov = build_shot_overlays(ctx_a, gpu, dim, cam, &req.shot, highlight_box);
            let mut img = gpu.render_to_image(cam, req.shot.width, req.shot.height, sky, &ov)?;
            if mode == ViewMode::Chunk2D && req.shot.ruler {
                draw_2d_coordinate_ruler(&mut img, cam);
            }
            tiles.push((label.clone(), img));
            pose_meta.push(CameraPoseJson {
                label: label.clone(),
                pos: cam.pos.to_array(),
                yaw_deg: cam.yaw_deg,
                pitch_deg: cam.pitch_deg,
                fov_deg: cam.fov_deg,
                forward: cam.forward_vec().to_array(),
                chunk_scale: cam.chunk_scale,
            });
        }

        let out_str = out_path.to_string_lossy();
        if tiles.len() > 1 && out_str.contains("{view}") {
            for (label, img) in &tiles {
                let slug = label.to_ascii_lowercase().replace(' ', "_");
                let p = PathBuf::from(out_str.replace("{view}", &slug));
                if let Some(parent) = p.parent()
                    && !parent.as_os_str().is_empty()
                {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                img.save(&p)
                    .map_err(|e| format!("failed to save '{}': {e}", p.display()))?;
                saved_paths.push(p.display().to_string());
            }
        } else {
            let final_img = if tiles.len() > 1 {
                compose_contact_sheet(&tiles)?
            } else {
                tiles.into_iter().next().unwrap().1
            };
            if let Some(parent) = out_path.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            final_img
                .save(out_path)
                .map_err(|e| format!("failed to save '{}': {e}", out_path.display()))?;
            saved_paths.push(out_path.display().to_string());
        }
    }

    Ok(CompareReport {
        world_a: ctx_a.path.display().to_string(),
        world_b: req.world_b.display().to_string(),
        dimension: dim_slug(dim),
        offset: req.offset,
        outputs: saved_paths,
        render_ms: t0.elapsed().as_secs_f64() * 1000.0,
        views: pose_meta,
        stats,
    })
}

pub fn run_compare_cli(args: &[String]) -> Result<(), String> {
    let mut cur = ArgCursor::new(args);
    let mut world_a: Option<String> = None;
    let mut world_b: Option<String> = None;
    let mut req = CompareRequest::default();
    let mut json = false;

    while let Some(a) = cur.next() {
        match a {
            "-h" | "--help" => {
                println!(
                    "Usage: mcedit-cli compare <world_a> <world_b> [-o <diff.png>] [options]\n\n\
                     Compare Options:\n  \
                       --offset X,Y,Z             Align World B by sub-chunk block offset\n  \
                       --hide-matching            Hide matching blocks (show diffs only)\n  \
                       --ignore-properties        Compare base block IDs only\n  \
                       --view-mode both|only-a|only-b|diffs-only\n  \
                       --stats-box x1,y1,z1..x2,y2,z2  Compute exact block diff stats\n  \
                       --sample-limit N           Max sample differing coords (default 50)\n\n\
                     Also accepts all `shot` camera, --frame-box, --views, --mode 2d, --clip-box, and --json flags."
                );
                return Ok(());
            }
            "--offset" => req.offset = parse_ivec3(cur.next_value("--offset")?)?.to_array(),
            "--hide-matching" => req.hide_matching = true,
            "--ignore-properties" => req.ignore_properties = true,
            "--view-mode" => req.view_mode = cur.next_value("--view-mode")?.to_string(),
            "--stats-box" => {
                let s = cur.next_value("--stats-box")?;
                let _ = parse_box(s)?;
                req.stats_box = Some(s.to_string());
            }
            "--sample-limit" => req.sample_limit = cur.parse_next("--sample-limit")?,
            "--json" => json = true,
            flag if flag.starts_with('-') => {
                if !parse_shot_flag(flag, &mut cur, &mut req.shot)? {
                    return Err(format!("unknown flag '{flag}'"));
                }
            }
            other => {
                if world_a.is_none() {
                    world_a = Some(other.to_string());
                } else if world_b.is_none() {
                    world_b = Some(other.to_string());
                } else {
                    return Err(format!("unexpected extra argument '{other}'"));
                }
            }
        }
    }

    let path_a = world_a.ok_or("missing <world_a> path (see `mcedit-cli compare --help`)")?;
    let path_b = world_b.ok_or("missing <world_b> path (see `mcedit-cli compare --help`)")?;
    req.world_b = PathBuf::from(&path_b);
    if req.shot.output.is_none() && req.stats_box.is_none() && req.shot.frame_box.is_none() {
        return Err("specify -o <out.png> and/or --stats-box x1,y1,z1..x2,y2,z2".into());
    }

    let mut ctx_a = WorldContext::open(Path::new(&path_a))?;
    let mut gpu = if req.shot.output.is_some() {
        Some(HeadlessRenderer::new(
            req.shot.width,
            req.shot.height,
            req.shot.resource_pack.as_deref(),
            req.shot.clear_glass,
            req.shot.barrier_glass_style,
            req.shot.old_textures,
            &mut ctx_a.registry.write(),
        )?)
    } else {
        None
    };

    let rep = execute_compare(&mut ctx_a, gpu.as_mut(), &req)?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&rep).map_err(|e| e.to_string())?
        );
    } else {
        if !rep.outputs.is_empty() {
            println!("Saved diff {} ({:.1} ms)", rep.outputs.join(", "), rep.render_ms);
        }
        if let Some(st) = &rep.stats {
            println!(
                "Diff stats ({:?}..{:?}): matched={} mismatched={} only_in_a={} only_in_b={}",
                st.min, st.max, st.matched, st.mismatched, st.only_in_a, st.only_in_b
            );
            for s in st.samples.iter().take(10) {
                println!(
                    "  ({}, {}, {})  [{}]  A={}  B={}",
                    s.pos[0], s.pos[1], s.pos[2], s.kind, s.block_a, s.block_b
                );
            }
        }
    }
    Ok(())
}
