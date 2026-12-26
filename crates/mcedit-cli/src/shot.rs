use crate::args::{
    ArgCursor, ViewPreset, dim_slug, parse_box, parse_dim, parse_vec3,
};
use crate::render_ctx::{
    HeadlessRenderer, SceneCacheKey, compose_contact_sheet, draw_2d_coordinate_ruler,
};
use crate::world_ctx::WorldContext;
use ahash::{AHashMap, AHashSet};
use glam::{IVec3, Vec3};
use image::RgbaImage;
use mcedit_core::{
    BlockStateId, BoundingBox, Chunk, ChunkPos, DimensionId, LodChunkSurface, LodChunkVoxels,
    extract_sign_display, read_nbt_pos3,
};
use mcedit_render::{
    CameraController, ChunkNeighborSnapshot, LodRegionKey, MeshBucket, MeshOptions,
    OverlayMeshBuilder, SectionMeshData, SignPlacement, ViewMode, mesh_chunk_full,
    mesh_lod_overhead_tile, mesh_lod_voxel_tile, push_sign_text_quads,
};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ShotRequest {
    pub output: Option<PathBuf>,
    pub dim: String,
    pub mode: String,
    pub width: u32,
    pub height: u32,
    pub fov: f32,
    pub pos: Option<[f32; 3]>,
    pub look_at: Option<[f32; 3]>,
    pub yaw: Option<f32>,
    pub pitch: Option<f32>,
    pub at_spawn: bool,
    pub at_player: Option<String>,
    pub frame_box: Option<String>,
    pub angle: Option<String>,
    pub views: Vec<String>,
    pub orbit: Option<usize>,
    pub scale: Option<f32>,
    pub ruler: bool,
    pub view_distance: i32,
    pub detail_distance: i32,
    pub resource_pack: Option<PathBuf>,
    pub clip_box: Option<String>,
    pub clip_y_min: Option<i32>,
    pub clip_y_max: Option<i32>,
    pub highlight_box: Option<String>,
    pub sign_text: bool,
    pub chunk_borders: bool,
    pub floor_grid: bool,
    pub entities: bool,
    pub show_barriers: bool,
    pub show_hidden_ores: bool,
    pub fast_leaves: bool,
    pub clear_glass: bool,
    pub barrier_glass_style: bool,
    pub old_textures: bool,
    pub rough_graphics: bool,
    pub black_skybox: bool,
}

impl Default for ShotRequest {
    fn default() -> Self {
        Self {
            output: None,
            dim: "overworld".to_string(),
            mode: "3d".to_string(),
            width: 1280,
            height: 720,
            fov: 70.0,
            pos: None,
            look_at: None,
            yaw: None,
            pitch: None,
            at_spawn: false,
            at_player: None,
            frame_box: None,
            angle: None,
            views: Vec::new(),
            orbit: None,
            scale: None,
            ruler: false,
            view_distance: 32,
            detail_distance: 12,
            resource_pack: None,
            clip_box: None,
            clip_y_min: None,
            clip_y_max: None,
            highlight_box: None,
            sign_text: true,
            chunk_borders: false,
            floor_grid: false,
            entities: false,
            show_barriers: false,
            show_hidden_ores: false,
            fast_leaves: false,
            clear_glass: true,
            barrier_glass_style: false,
            old_textures: false,
            rough_graphics: false,
            black_skybox: false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CameraPoseJson {
    pub label: String,
    pub pos: [f32; 3],
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub fov_deg: f32,
    pub forward: [f32; 3],
    pub chunk_scale: f32,
}

#[derive(Debug, Serialize)]
pub struct ShotReport {
    pub outputs: Vec<String>,
    pub width: u32,
    pub height: u32,
    pub mode: String,
    pub dimension: String,
    pub chunks_lod0: usize,
    pub lod_regions: usize,
    pub render_ms: f64,
    pub views: Vec<CameraPoseJson>,
}

pub fn effective_clip_box(
    req: &ShotRequest,
    min_y: i32,
    max_y: i32,
) -> Result<Option<BoundingBox>, String> {
    let base = match &req.clip_box {
        Some(s) => Some(parse_box(s)?),
        None => None,
    };
    if base.is_none() && req.clip_y_min.is_none() && req.clip_y_max.is_none() {
        return Ok(None);
    }
    let mut b = base.unwrap_or(BoundingBox {
        min: IVec3::new(i32::MIN / 2, min_y, i32::MIN / 2),
        max: IVec3::new(i32::MAX / 2, max_y, i32::MAX / 2),
    });
    if let Some(ymin) = req.clip_y_min {
        b.min.y = b.min.y.max(ymin);
    }
    if let Some(ymax) = req.clip_y_max {
        b.max.y = b.max.y.min(ymax + 1);
    }
    Ok(Some(b))
}

pub fn compute_framed_3d_camera(
    box_: BoundingBox,
    dir_from_target: Vec3,
    width: u32,
    height: u32,
    fov_deg: f32,
) -> CameraController {
    let min_f = box_.min.as_vec3();
    let max_f = box_.max.as_vec3();
    let center = (min_f + max_f) * 0.5;
    let half_ext = (max_f - min_f) * 0.5;
    let radius = half_ext.length().max(1.5);

    let fov_y = fov_deg.clamp(25.0, 120.0).to_radians();
    let aspect = (width.max(1) as f32) / (height.max(1) as f32);
    let fov_x = 2.0 * ((fov_y * 0.5).tan() * aspect).atan();
    let min_half_fov = (fov_x.min(fov_y) * 0.5).max(0.15);
    let dist = (radius / min_half_fov.sin()) * 1.15;

    let mut cam = CameraController {
        mode: ViewMode::Perspective3D,
        fov_deg,
        ..Default::default()
    };
    cam.set_look_at(center + dir_from_target.normalize() * dist, center);
    cam
}

pub fn compute_framed_2d_camera(
    min_x: f32,
    max_x: f32,
    min_z: f32,
    max_z: f32,
    width: u32,
    height: u32,
    explicit_scale: Option<f32>,
) -> CameraController {
    let cx = (min_x + max_x) * 0.5;
    let cz = (min_z + max_z) * 0.5;
    let span_x = (max_x - min_x).max(16.0);
    let span_z = (max_z - min_z).max(16.0);
    let scale = explicit_scale.unwrap_or_else(|| {
        let sx = (width.max(1) as f32 * 0.88) / span_x;
        let sz = (height.max(1) as f32 * 0.88) / span_z;
        sx.min(sz).clamp(0.05, 16.0)
    });
    CameraController {
        mode: ViewMode::Chunk2D,
        pos: Vec3::new(cx, 512.0, cz),
        chunk_scale: scale,
        ..Default::default()
    }
}

/// Resolves one or more `(label, CameraController)` poses for a `ShotRequest`.
pub fn resolve_cameras(
    ctx: &mut WorldContext,
    dim: DimensionId,
    req: &ShotRequest,
) -> Result<(ViewMode, Vec<(String, CameraController)>), String> {
    let mode = match req.mode.trim().to_ascii_lowercase().as_str() {
        "2d" | "map" | "overhead" | "chunk2d" => ViewMode::Chunk2D,
        "3d" | "perspective" | "perspective3d" => ViewMode::Perspective3D,
        other => return Err(format!("invalid --mode '{other}' (use '3d' or '2d')")),
    };

    let frame_box = match &req.frame_box {
        Some(s) => Some(parse_box(s)?),
        None => None,
    };

    if mode == ViewMode::Chunk2D {
        let cam = if let Some(b) = frame_box {
            compute_framed_2d_camera(
                b.min.x as f32,
                b.max.x as f32,
                b.min.z as f32,
                b.max.z as f32,
                req.width,
                req.height,
                req.scale,
            )
        } else if let Some(p) = req.pos {
            let radius_blocks = (req.view_distance.clamp(2, 512) * 16) as f32;
            compute_framed_2d_camera(
                p[0] - radius_blocks,
                p[0] + radius_blocks,
                p[2] - radius_blocks,
                p[2] + radius_blocks,
                req.width,
                req.height,
                req.scale,
            )
        } else if let Some(known) = ctx.world.known_chunks.get(&dim)
            && !known.is_empty()
        {
            // Auto-fit the largest populated cluster so huge worlds with distant outliers stay readable
            let clusters = crate::queries::compute_chunk_clusters(known, 1);
            if let Some(c) = clusters.first() {
                compute_framed_2d_camera(
                    c.block_min[0] as f32,
                    (c.block_max[0] + 1) as f32,
                    c.block_min[1] as f32,
                    (c.block_max[1] + 1) as f32,
                    req.width,
                    req.height,
                    req.scale,
                )
            } else {
                compute_framed_2d_camera(-128.0, 128.0, -128.0, 128.0, req.width, req.height, req.scale)
            }
        } else {
            let focus = ctx.default_focus_point(dim);
            compute_framed_2d_camera(
                focus.x - 128.0,
                focus.x + 128.0,
                focus.z - 128.0,
                focus.z + 128.0,
                req.width,
                req.height,
                req.scale,
            )
        };
        return Ok((mode, vec![("2D MAP".to_string(), cam)]));
    }

    // Multi-angle contact sheet via `--views` or `--orbit N`
    if !req.views.is_empty() || req.orbit.is_some() {
        let box_for_views = if let Some(b) = frame_box {
            b
        } else {
            let center = req
                .look_at
                .map(Vec3::from_array)
                .unwrap_or_else(|| ctx.default_focus_point(dim));
            let c = center.as_ivec3();
            BoundingBox::from_corners_inclusive(c - IVec3::splat(16), c + IVec3::splat(16))
        };

        let mut cams = Vec::new();
        if let Some(n) = req.orbit {
            let count = n.clamp(2, 16);
            for i in 0..count {
                let deg = (i as f32) * (360.0 / count as f32);
                let rad = deg.to_radians();
                let dir = Vec3::new(rad.sin(), 0.6, rad.cos()).normalize();
                let cam = compute_framed_3d_camera(box_for_views, dir, req.width, req.height, req.fov);
                cams.push((format!("ORBIT {deg:.0}DEG"), cam));
            }
        } else {
            for v_str in &req.views {
                let preset = ViewPreset::parse(v_str)?;
                let cam = compute_framed_3d_camera(
                    box_for_views,
                    preset.offset_dir(),
                    req.width,
                    req.height,
                    req.fov,
                );
                cams.push((preset.label().to_string(), cam));
            }
        }
        return Ok((mode, cams));
    }

    // Single 3D camera pose
    if let Some(b) = frame_box {
        let preset = match &req.angle {
            Some(s) => ViewPreset::parse(s)?,
            None => ViewPreset::IsoNw,
        };
        let cam = compute_framed_3d_camera(
            b,
            preset.offset_dir(),
            req.width,
            req.height,
            req.fov,
        );
        return Ok((mode, vec![(preset.label().to_string(), cam)]));
    }

    let mut cam = CameraController {
        mode: ViewMode::Perspective3D,
        fov_deg: req.fov,
        ..Default::default()
    };

    if let Some(player_query) = &req.at_player {
        let q = (!player_query.is_empty()).then_some(player_query.as_str());
        let (_pdim, ppos, prot) = ctx.player_eye_pos(q)?;
        cam.pos = ppos;
        cam.yaw_deg = -prot[0] + 180.0;
        cam.pitch_deg = -prot[1];
    } else if req.at_spawn {
        let sp = ctx.world.metadata.spawn_pos;
        let wy = ctx.surface_y_at(dim, sp.x, sp.z).unwrap_or(sp.y);
        let target = Vec3::new(sp.x as f32 + 0.5, wy as f32 + 1.0, sp.z as f32 + 0.5);
        let preset = match &req.angle {
            Some(s) => ViewPreset::parse(s)?,
            None => ViewPreset::IsoNw,
        };
        cam.set_look_at(target + preset.offset_dir() * 36.0, target);
    } else if let Some(p) = req.pos {
        cam.pos = Vec3::from_array(p);
        if let Some(la) = req.look_at {
            cam.look_at(Vec3::from_array(la));
        } else {
            cam.yaw_deg = req.yaw.unwrap_or(0.0);
            cam.pitch_deg = req.pitch.unwrap_or(-20.0);
        }
    } else {
        // Smart default: frame around --look-at or default world focus point
        let target = req
            .look_at
            .map(Vec3::from_array)
            .unwrap_or_else(|| ctx.default_focus_point(dim));
        let preset = match &req.angle {
            Some(s) => ViewPreset::parse(s)?,
            None => ViewPreset::IsoNw,
        };
        cam.set_look_at(target + preset.offset_dir() * 48.0, target);
    }

    if let Some(y) = req.yaw {
        cam.yaw_deg = y;
    }
    if let Some(p) = req.pitch {
        cam.pitch_deg = p;
    }
    if let Some(la) = req.look_at
        && req.yaw.is_none()
        && req.pitch.is_none()
    {
        cam.look_at(Vec3::from_array(la));
    }

    Ok((mode, vec![("VIEW".to_string(), cam)]))
}

/// Clones a chunk and clears all blocks outside `clip` to air so cutaways cleanly
/// expose interior cross-section faces without modifying cached world data.
pub fn clip_chunk_to_box(chunk: &Chunk, clip: BoundingBox) -> Chunk {
    let mut out = chunk.clone();
    let base_x = chunk.pos.cx() * 16;
    let base_z = chunk.pos.cz() * 16;
    let sections_to_remove: Vec<i32> = out
        .sections
        .keys()
        .copied()
        .filter(|&sy| sy * 16 + 15 < clip.min.y || sy * 16 >= clip.max.y)
        .collect();
    for sy in sections_to_remove {
        out.sections.remove(&sy);
    }
    if base_x + 15 < clip.min.x
        || base_x >= clip.max.x
        || base_z + 15 < clip.min.z
        || base_z >= clip.max.z
    {
        out.sections.clear();
        return out;
    }
    for (&sy, sec) in out.sections.iter_mut() {
        let base_y = sy * 16;
        let fully_inside = base_x >= clip.min.x
            && base_x + 16 <= clip.max.x
            && base_z >= clip.min.z
            && base_z + 16 <= clip.max.z
            && base_y >= clip.min.y
            && base_y + 16 <= clip.max.y;
        if fully_inside {
            continue;
        }
        for ly in 0..16 {
            let wy = base_y + ly as i32;
            let y_out = wy < clip.min.y || wy >= clip.max.y;
            for lz in 0..16 {
                let wz = base_z + lz as i32;
                let z_out = wz < clip.min.z || wz >= clip.max.z;
                for lx in 0..16 {
                    let wx = base_x + lx as i32;
                    if y_out || z_out || wx < clip.min.x || wx >= clip.max.x {
                        sec.set_block(lx, ly, lz, BlockStateId::AIR);
                    }
                }
            }
        }
    }
    out
}

/// Loads and uploads LOD 0 chunks and distant LOD/2D regions around `cam` into `gpu`.
#[allow(clippy::too_many_arguments)]
pub fn prepare_scene_for_camera(
    ctx: &mut WorldContext,
    gpu: &mut HeadlessRenderer,
    dim: DimensionId,
    cam: &CameraController,
    mode: ViewMode,
    view_distance: i32,
    detail_distance: i32,
    mesh_opts: MeshOptions,
    clip_box: Option<BoundingBox>,
) {
    let cam_cp = ChunkPos::new(
        (cam.pos.x / 16.0).floor() as i32,
        (cam.pos.z / 16.0).floor() as i32,
    );
    gpu.renderer.set_camera_chunk(cam_cp);

    if mode == ViewMode::Chunk2D {
        // Compute visible 8x8 super-regions for 2D overhead rendering
        let half_w_blocks = (gpu.renderer.stats().2 as f32).max(0.0); // unused; use view_distance / scale
        let _ = half_w_blocks;
        let radius_chunks = view_distance.clamp(4, 512);
        let min_rx8 = (cam_cp.cx() - radius_chunks).div_euclid(8);
        let max_rx8 = (cam_cp.cx() + radius_chunks).div_euclid(8);
        let min_rz8 = (cam_cp.cz() - radius_chunks).div_euclid(8);
        let max_rz8 = (cam_cp.cz() + radius_chunks).div_euclid(8);

        let mut regions_needed: Vec<(i32, i32)> = Vec::new();
        for rz8 in min_rz8..=max_rz8 {
            for rx8 in min_rx8..=max_rx8 {
                let key = LodRegionKey { rx8, rz8, lod: 3 };
                if gpu.uploaded_lods.contains(&(dim, key)) {
                    continue;
                }
                let has_any = (0..8).any(|dz| {
                    (0..8).any(|dx| {
                        ctx.world
                            .chunk_exists(dim, ChunkPos::new(rx8 * 8 + dx, rz8 * 8 + dz))
                    })
                });
                if has_any {
                    regions_needed.push((rx8, rz8));
                }
            }
        }

        if !regions_needed.is_empty() {
            let fmt = ctx.world.format.clone();
            let reg = ctx.registry.clone();
            let min_y = ctx.world.min_y();
            let max_y = ctx.world.max_y();
            let lod_colors = &gpu.lod_colors;

            let meshes: Vec<(LodRegionKey, SectionMeshData)> = regions_needed
                .into_par_iter()
                .filter_map(|(rx8, rz8)| {
                    let mut surfs = Vec::with_capacity(64);
                    let r = reg.read();
                    for dz in 0..8 {
                        for dx in 0..8 {
                            let cp = ChunkPos::new(rx8 * 8 + dx, rz8 * 8 + dz);
                            if let Some(clip) = clip_box {
                                if let Ok(Some(ch)) = fmt.load_chunk_readonly(dim, cp, &r) {
                                    let clipped = clip_chunk_to_box(&ch, clip);
                                    surfs.push(LodChunkSurface::from_chunk(&clipped, &r));
                                }
                            } else if let Ok(Some(s)) = fmt.load_chunk_lod_surface(dim, cp, &r) {
                                surfs.push(s);
                            }
                        }
                    }
                    if surfs.is_empty() {
                        return None;
                    }
                    let mesh = mesh_lod_overhead_tile(
                        rx8, rz8, &surfs, 1, lod_colors, min_y, max_y, &r,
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

    // 3D Mode: LOD 0 full-detail chunks around camera (or within clip_box)
    let lod0_r = detail_distance.clamp(0, view_distance.clamp(2, 256));
    let lod0_targets: Vec<ChunkPos> = if let Some(clip) = clip_box {
        // If clip_box is finite in XZ, mesh every chunk intersecting it (capped to view_distance)
        if clip.min.x > i32::MIN / 4 && clip.max.x < i32::MAX / 4 {
            ctx.chunks_in_box(dim, clip)
        } else {
            ctx.chunks_in_radius(dim, cam_cp, lod0_r)
        }
    } else {
        ctx.chunks_in_radius(dim, cam_cp, lod0_r)
    };

    let missing_lod0: Vec<ChunkPos> = lod0_targets
        .iter()
        .copied()
        .filter(|cp| !gpu.uploaded_lod0.contains(&(dim, *cp)))
        .collect();

    if !missing_lod0.is_empty() {
        // Load targets + 4 cardinal neighbors in parallel
        let mut to_load: Vec<ChunkPos> = Vec::with_capacity(missing_lod0.len() * 5);
        for &cp in &missing_lod0 {
            to_load.push(cp);
            to_load.push(ChunkPos::new(cp.cx() + 1, cp.cz()));
            to_load.push(ChunkPos::new(cp.cx() - 1, cp.cz()));
            to_load.push(ChunkPos::new(cp.cx(), cp.cz() + 1));
            to_load.push(ChunkPos::new(cp.cx(), cp.cz() - 1));
        }
        ctx.ensure_chunks_loaded(dim, &to_load);

        // If clipped, build temporary clipped Arc<Chunk> map
        let clipped_map: Option<AHashMap<ChunkPos, Arc<Chunk>>> = clip_box.map(|clip| {
            let unique: Vec<ChunkPos> = to_load
                .iter()
                .copied()
                .collect::<AHashSet<_>>()
                .into_iter()
                .collect();
            let pairs: Vec<(ChunkPos, Arc<Chunk>)> = unique
                .into_par_iter()
                .filter_map(|cp| {
                    ctx.chunks
                        .get(&(dim, cp))
                        .map(|c| (cp, Arc::new(clip_chunk_to_box(c, clip))))
                })
                .collect();
            pairs.into_iter().collect()
        });

        let reg = ctx.registry.read();
        let meshed: Vec<(ChunkPos, SectionMeshData)> = missing_lod0
            .into_par_iter()
            .filter_map(|cp| {
                let snap = if let Some(cmap) = &clipped_map {
                    let center = cmap.get(&cp)?.clone();
                    ChunkNeighborSnapshot {
                        center,
                        east: cmap.get(&ChunkPos::new(cp.cx() + 1, cp.cz())).cloned(),
                        west: cmap.get(&ChunkPos::new(cp.cx() - 1, cp.cz())).cloned(),
                        south: cmap.get(&ChunkPos::new(cp.cx(), cp.cz() + 1)).cloned(),
                        north: cmap.get(&ChunkPos::new(cp.cx(), cp.cz() - 1)).cloned(),
                    }
                } else {
                    ctx.build_neighbor_snapshot(dim, cp)?
                };
                let data = mesh_chunk_full(&snap, &reg, mesh_opts);
                Some((cp, data))
            })
            .collect();
        drop(reg);

        for (cp, data) in meshed {
            gpu.renderer.upload_section(&gpu.device, cp, data);
            gpu.uploaded_lod0.insert((dim, cp));
        }
    }

    // Distant 3D LOD regions beyond LOD 0 (skipped when finite XZ clip_box isolates a single build)
    let skip_distant_lod = clip_box.is_some_and(|c| c.min.x > i32::MIN / 4);
    if !skip_distant_lod && view_distance > lod0_r {
        let vd = view_distance.clamp(2, 256);
        let min_rx8 = (cam_cp.cx() - vd).div_euclid(8);
        let max_rx8 = (cam_cp.cx() + vd).div_euclid(8);
        let min_rz8 = (cam_cp.cz() - vd).div_euclid(8);
        let max_rz8 = (cam_cp.cz() + vd).div_euclid(8);

        let mut lod_jobs: Vec<LodRegionKey> = Vec::new();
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
                        ctx.world
                            .chunk_exists(dim, ChunkPos::new(rx8 * 8 + cx, rz8 * 8 + cz))
                    })
                });
                if has_any {
                    lod_jobs.push(key);
                }
            }
        }

        if !lod_jobs.is_empty() {
            let fmt = ctx.world.format.clone();
            let reg = ctx.registry.clone();
            let min_y = ctx.world.min_y();
            let lod_colors = &gpu.lod_colors;

            let meshes: Vec<(LodRegionKey, SectionMeshData)> = lod_jobs
                .into_par_iter()
                .filter_map(|key| {
                    let step = if key.lod == 1 { 2u8 } else { 4u8 };
                    let r = reg.read();
                    let mut vox = Vec::with_capacity(64);
                    for dz in 0..8 {
                        for dx in 0..8 {
                            let cp = ChunkPos::new(key.rx8 * 8 + dx, key.rz8 * 8 + dz);
                            if let Some(clip) = clip_box {
                                if let Ok(Some(ch)) = fmt.load_chunk_readonly(dim, cp, &r) {
                                    let clipped = clip_chunk_to_box(&ch, clip);
                                    vox.push(LodChunkVoxels::from_chunk(&clipped, step, &r));
                                }
                            } else if let Ok(Some(v)) = fmt.load_chunk_lod_voxels(dim, cp, step, &r)
                            {
                                vox.push(v);
                            }
                        }
                    }
                    if vox.is_empty() {
                        return None;
                    }
                    let (mesh, _) =
                        mesh_lod_voxel_tile(key.rx8, key.rz8, &vox, step, lod_colors, min_y, &r);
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

pub fn build_sign_text_for_camera(
    ctx: &WorldContext,
    dim: DimensionId,
    cam: &CameraController,
    clip_box: Option<BoundingBox>,
) -> MeshBucket {
    let mut bucket = MeshBucket::default();
    let cam_cp = ChunkPos::new(
        (cam.pos.x / 16.0).floor() as i32,
        (cam.pos.z / 16.0).floor() as i32,
    );
    let reg = ctx.registry.read();

    for dz in -5..=5 {
        for dx in -5..=5 {
            let cp = ChunkPos::new(cam_cp.cx() + dx, cam_cp.cz() + dz);
            let Some(chunk) = ctx.chunks.get(&(dim, cp)) else {
                continue;
            };
            for be in &chunk.block_entities {
                let Some(sign) = extract_sign_display(be) else {
                    continue;
                };
                if let Some(clip) = clip_box
                    && !clip.contains(sign.block_pos)
                {
                    continue;
                }
                let lx = sign.block_pos.x.rem_euclid(16) as usize;
                let lz = sign.block_pos.z.rem_euclid(16) as usize;
                let bid = chunk.get_block(lx, sign.block_pos.y, lz);
                let placement = SignPlacement::from_block(
                    sign.block_pos,
                    reg.get_state(bid),
                    reg.get_meta(bid),
                )
                .with_hanging(sign.block_pos, sign.is_hanging);
                let fc = sign.front_color;
                let bc = sign.back_color;
                push_sign_text_quads(
                    &mut bucket,
                    &placement,
                    &sign.front_lines,
                    &sign.back_lines,
                    [fc[0], fc[1], fc[2], 255],
                    sign.front_glowing,
                    [bc[0], bc[1], bc[2], 255],
                    sign.back_glowing,
                    0,
                );
            }
        }
    }
    bucket
}

pub fn build_shot_overlays(
    ctx: &mut WorldContext,
    gpu: &mut HeadlessRenderer,
    dim: DimensionId,
    cam: &CameraController,
    req: &ShotRequest,
    highlight_box: Option<BoundingBox>,
) -> OverlayMeshBuilder {
    let mut ov = OverlayMeshBuilder::default();

    if let Some(b) = highlight_box {
        let min_f = b.min.as_vec3();
        let max_f = b.max.as_vec3();
        gpu.renderer.set_selection_highlight(
            Some((min_f, max_f)),
            [0xFC as f32 / 255.0, 0xA0 as f32 / 255.0, 0x02 as f32 / 255.0],
            0.22,
        );
        ov.push_wire_box(min_f, max_f, [0.99, 0.63, 0.01, 1.0]);
    } else {
        gpu.renderer.set_selection_highlight(None, [1.0, 0.63, 0.0], 0.0);
    }

    let cam_cp = ChunkPos::new(
        (cam.pos.x / 16.0).floor() as i32,
        (cam.pos.z / 16.0).floor() as i32,
    );
    let min_y = ctx.world.min_y() as f32;
    let max_y = ctx.world.max_y() as f32;

    if req.chunk_borders {
        for dz in -4..=4 {
            for dx in -4..=4 {
                let cp = ChunkPos::new(cam_cp.cx() + dx, cam_cp.cz() + dz);
                if ctx.world.chunk_exists(dim, cp) {
                    let x0 = (cp.cx() * 16) as f32;
                    let z0 = (cp.cz() * 16) as f32;
                    ov.push_wire_box(
                        Vec3::new(x0, min_y, z0),
                        Vec3::new(x0 + 16.0, max_y, z0 + 16.0),
                        [1.0, 0.86, 0.16, 0.55],
                    );
                }
            }
        }
    }

    if req.entities {
        for dz in -4..=4 {
            for dx in -4..=4 {
                let cp = ChunkPos::new(cam_cp.cx() + dx, cam_cp.cz() + dz);
                if let Some(ch) = ctx.chunks.get(&(dim, cp)) {
                    for be in &ch.block_entities {
                        if let (Some(x), Some(y), Some(z)) =
                            (be.get_int("x"), be.get_int("y"), be.get_int("z"))
                        {
                            let p = Vec3::new(x as f32, y as f32, z as f32);
                            ov.push_wire_box(
                                p + Vec3::splat(0.05),
                                p + Vec3::splat(0.95),
                                [1.0, 0.82, 0.24, 0.9],
                            );
                        }
                    }
                }
                for ent in ctx.chunk_entities(dim, cp) {
                    if let Some(p) = read_nbt_pos3(&ent) {
                        let v = Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32);
                        ov.push_wire_box(
                            v - Vec3::new(0.35, 0.0, 0.35),
                            v + Vec3::new(0.35, 1.8, 0.35),
                            [1.0, 0.27, 0.27, 0.94],
                        );
                    }
                }
            }
        }
    }

    if req.floor_grid {
        let r = req.view_distance.clamp(4, 64);
        let grid = OverlayMeshBuilder::build_universal_chunk_grid(
            cam_cp.cx() - r,
            cam_cp.cx() + r,
            cam_cp.cz() - r,
            cam_cp.cz() + r,
            min_y - 0.05,
            &[],
            |cp| ctx.world.chunk_exists(dim, cp),
            |cp| ctx.chunks.contains_key(&(dim, cp)),
        );
        gpu.renderer.set_chunk_grid(&gpu.device, Some(&grid));
    } else {
        gpu.renderer.set_chunk_grid(&gpu.device, None);
    }

    ov
}

pub fn execute_shot(
    ctx: &mut WorldContext,
    gpu: &mut HeadlessRenderer,
    req: &ShotRequest,
) -> Result<ShotReport, String> {
    let t0 = Instant::now();
    let dim = parse_dim(&req.dim)?;
    let out_path = req
        .output
        .as_ref()
        .ok_or("missing output path (-o <out.png>)")?;
    let clip_box = effective_clip_box(req, ctx.world.min_y(), ctx.world.max_y())?;
    let highlight_box = match &req.highlight_box {
        Some(s) => Some(parse_box(s)?),
        None => None,
    };

    mcedit_core::set_hide_barriers(!req.show_barriers);
    gpu.renderer.diff_params = [0.55, 0.85, 0.62, 0.0];
    gpu.sync_scene_key(SceneCacheKey {
        dim,
        fast_leaves: req.fast_leaves,
        clear_glass: req.clear_glass,
        barrier_glass_style: req.barrier_glass_style,
        rough_graphics: req.rough_graphics,
        show_hidden_ores: req.show_hidden_ores,
        show_barriers: req.show_barriers,
        clip_box,
        compare_sig: None,
    });

    let mesh_opts = MeshOptions {
        fast_leaves: req.fast_leaves,
        clear_glass: req.clear_glass,
        barrier_glass_style: req.barrier_glass_style,
        rough_graphics: req.rough_graphics,
        show_hidden_ores: req.show_hidden_ores,
        hide_barriers: !req.show_barriers,
    };

    let (mode, cams) = resolve_cameras(ctx, dim, req)?;
    let sky = ctx.sky_color(dim, req.black_skybox);

    let mut rendered_tiles: Vec<(String, RgbaImage)> = Vec::with_capacity(cams.len());
    let mut pose_meta: Vec<CameraPoseJson> = Vec::with_capacity(cams.len());

    for (label, cam) in &cams {
        prepare_scene_for_camera(
            ctx,
            gpu,
            dim,
            cam,
            mode,
            req.view_distance,
            req.detail_distance,
            mesh_opts,
            clip_box,
        );

        if req.sign_text && mode == ViewMode::Perspective3D {
            let sign_mesh = build_sign_text_for_camera(ctx, dim, cam, clip_box);
            gpu.renderer.set_sign_text_mesh(
                &gpu.device,
                &gpu.queue,
                (!sign_mesh.is_empty()).then_some(&sign_mesh),
            );
        } else {
            gpu.renderer
                .set_sign_text_mesh(&gpu.device, &gpu.queue, None);
        }

        let ov = build_shot_overlays(ctx, gpu, dim, cam, req, highlight_box);
        let mut img = gpu.render_to_image(cam, req.width, req.height, sky, &ov)?;
        if mode == ViewMode::Chunk2D && req.ruler {
            draw_2d_coordinate_ruler(&mut img, cam);
        }
        rendered_tiles.push((label.clone(), img));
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
    let mut saved_paths = Vec::new();
    if rendered_tiles.len() > 1 && out_str.contains("{view}") {
        for (label, img) in &rendered_tiles {
            let slug = label.to_ascii_lowercase().replace(' ', "_");
            let path = PathBuf::from(out_str.replace("{view}", &slug));
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("failed to create directory {}: {e}", parent.display()))?;
            }
            img.save(&path)
                .map_err(|e| format!("failed to save '{}': {e}", path.display()))?;
            saved_paths.push(path.display().to_string());
        }
    } else {
        let final_img = if rendered_tiles.len() > 1 {
            compose_contact_sheet(&rendered_tiles)?
        } else {
            rendered_tiles.into_iter().next().unwrap().1
        };
        if let Some(parent) = out_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create directory {}: {e}", parent.display()))?;
        }
        final_img
            .save(out_path)
            .map_err(|e| format!("failed to save '{}': {e}", out_path.display()))?;
        saved_paths.push(out_path.display().to_string());
    }

    let (lod0_cnt, lod_reg_cnt, _) = gpu.renderer.stats();
    Ok(ShotReport {
        outputs: saved_paths,
        width: req.width,
        height: req.height,
        mode: if mode == ViewMode::Chunk2D {
            "2d".to_string()
        } else {
            "3d".to_string()
        },
        dimension: dim_slug(dim),
        chunks_lod0: lod0_cnt,
        lod_regions: lod_reg_cnt,
        render_ms: t0.elapsed().as_secs_f64() * 1000.0,
        views: pose_meta,
    })
}

pub fn parse_shot_flag(
    flag: &str,
    cur: &mut ArgCursor<'_>,
    req: &mut ShotRequest,
) -> Result<bool, String> {
    match flag {
        "-o" | "--out" | "--output" => req.output = Some(PathBuf::from(cur.next_value(flag)?)),
        "--dim" => {
            let val = cur.next_value("--dim")?;
            let _ = parse_dim(val)?;
            req.dim = val.to_string();
        }
        "--mode" => req.mode = cur.next_value("--mode")?.to_string(),
        "--width" => req.width = cur.parse_next("--width")?,
        "--height" => req.height = cur.parse_next("--height")?,
        "--fov" => req.fov = cur.parse_next("--fov")?,
        "--pos" => req.pos = Some(parse_vec3(cur.next_value("--pos")?)?.to_array()),
        "--look-at" => req.look_at = Some(parse_vec3(cur.next_value("--look-at")?)?.to_array()),
        "--yaw" => req.yaw = Some(cur.parse_next("--yaw")?),
        "--pitch" => req.pitch = Some(cur.parse_next("--pitch")?),
        "--at-spawn" => req.at_spawn = true,
        "--at-player" => req.at_player = Some(cur.next_value("--at-player")?.to_string()),
        "--frame-box" => {
            let s = cur.next_value("--frame-box")?;
            let _ = parse_box(s)?;
            req.frame_box = Some(s.to_string());
        }
        "--angle" => {
            let s = cur.next_value("--angle")?;
            let _ = ViewPreset::parse(s)?;
            req.angle = Some(s.to_string());
        }
        "--views" => {
            let s = cur.next_value("--views")?;
            req.views = s
                .split(',')
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
                .collect();
        }
        "--orbit" => req.orbit = Some(cur.parse_next("--orbit")?),
        "--scale" => req.scale = Some(cur.parse_next("--scale")?),
        "--ruler" => req.ruler = true,
        "--no-ruler" => req.ruler = false,
        "--view-distance" => req.view_distance = cur.parse_next("--view-distance")?,
        "--detail-distance" => req.detail_distance = cur.parse_next("--detail-distance")?,
        "--resource-pack" => req.resource_pack = Some(PathBuf::from(cur.next_value("--resource-pack")?)),
        "--clip-box" => {
            let s = cur.next_value("--clip-box")?;
            let _ = parse_box(s)?;
            req.clip_box = Some(s.to_string());
        }
        "--clip-y-min" => req.clip_y_min = Some(cur.parse_next("--clip-y-min")?),
        "--clip-y-max" => req.clip_y_max = Some(cur.parse_next("--clip-y-max")?),
        "--highlight-box" => {
            let s = cur.next_value("--highlight-box")?;
            let _ = parse_box(s)?;
            req.highlight_box = Some(s.to_string());
        }
        "--sign-text" => req.sign_text = true,
        "--no-sign-text" => req.sign_text = false,
        "--chunk-borders" => req.chunk_borders = true,
        "--floor-grid" => req.floor_grid = true,
        "--entities" => req.entities = true,
        "--show-barriers" => req.show_barriers = true,
        "--show-hidden-ores" => req.show_hidden_ores = true,
        "--fast-leaves" => req.fast_leaves = true,
        "--clear-glass" => req.clear_glass = true,
        "--no-clear-glass" => req.clear_glass = false,
        "--barrier-glass" => req.barrier_glass_style = true,
        "--old-textures" => req.old_textures = true,
        "--rough-graphics" => req.rough_graphics = true,
        "--black-skybox" => req.black_skybox = true,
        _ => return Ok(false),
    }
    Ok(true)
}

pub fn run_shot_cli(args: &[String], default_2d: bool) -> Result<(), String> {
    let mut cur = ArgCursor::new(args);
    let mut world_path: Option<String> = None;
    let mut req = ShotRequest::default();
    if default_2d {
        req.mode = "2d".to_string();
        req.ruler = true;
        req.view_distance = 64;
    }
    let mut json = false;

    while let Some(a) = cur.next() {
        match a {
            "-h" | "--help" => {
                let cmd = if default_2d { "map" } else { "shot" };
                println!(
                    "Usage: mcedit-cli {cmd} <world> -o <out.png> [options]\n\n\
                     Camera:\n  \
                       --pos X,Y,Z              Camera world coordinates\n  \
                       --look-at X,Y,Z          Target world coordinates to aim at\n  \
                       --yaw DEG --pitch DEG    Explicit Euler angles\n  \
                       --at-spawn               Frame around world spawn\n  \
                       --at-player <name|\"\">    Camera at player's eyes\n  \
                       --frame-box x1,y1,z1..x2,y2,z2  Auto-frame a bounding box\n  \
                       --angle iso-nw|iso-ne|iso-sw|iso-se|north|south|east|west|top\n  \
                       --views v1,v2,...        Multi-angle contact sheet (or {{view}} in -o)\n  \
                       --orbit N                N-angle turntable contact sheet\n  \
                       --mode 3d|2d             Perspective 3D or top-down 2D map\n  \
                       --scale PX               Pixels per block in 2D mode\n  \
                       --ruler / --no-ruler     Toggle X/Z coordinate ruler in 2D mode\n\n\
                     Rendering & Overlays:\n  \
                       --width W --height H --fov F\n  \
                       --view-distance N --detail-distance N\n  \
                       --clip-box ... / --clip-y-min Y / --clip-y-max Y\n  \
                       --highlight-box x1,y1,z1..x2,y2,z2\n  \
                       --resource-pack <pack.zip>\n  \
                       --sign-text / --no-sign-text, --chunk-borders, --floor-grid, --entities\n  \
                       --show-barriers, --show-hidden-ores, --fast-leaves, --clear-glass, --no-clear-glass, --old-textures, --black-skybox\n  \
                       --dim overworld|nether|end|ID, --json"
                );
                return Ok(());
            }
            "--json" => json = true,
            flag if flag.starts_with('-') => {
                if !parse_shot_flag(flag, &mut cur, &mut req)? {
                    return Err(format!("unknown flag '{flag}'"));
                }
            }
            other => {
                if world_path.is_some() {
                    return Err(format!("unexpected extra argument '{other}'"));
                }
                world_path = Some(other.to_string());
            }
        }
    }

    let path = world_path.ok_or("missing <world> path (see --help)")?;
    let mut ctx = WorldContext::open(std::path::Path::new(&path))?;
    let mut gpu = HeadlessRenderer::new(
        req.width,
        req.height,
        req.resource_pack.as_deref(),
        req.clear_glass,
        req.barrier_glass_style,
        req.old_textures,
        &mut ctx.registry.write(),
    )?;
    let report = execute_shot(&mut ctx, &mut gpu, &req)?;

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Saved {} ({}x{}, {}, {:.1} ms, {} LOD0 chunks, {} LOD regions)",
            report.outputs.join(", "),
            report.width,
            report.height,
            report.mode,
            report.render_ms,
            report.chunks_lod0,
            report.lod_regions,
        );
    }
    Ok(())
}
