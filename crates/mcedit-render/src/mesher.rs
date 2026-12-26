use crate::atlas::{CLEAR_GLASS_BORDER_TILE, LodColorTable, TextureAtlas, should_tint_face};
use bytemuck::{Pod, Zeroable};
use mcedit_core::{
    BlockMeta, BlockRegistry, BlockShape, BlockState, BlockStateId, Chunk, ChunkSection, Face,
    LodChunkSurface, LodChunkVoxels, SchematicVolume,
};
use std::sync::Arc;

#[repr(C)]
#[derive(Debug, Copy, Clone, Pod, Zeroable)]
pub struct TerrainVertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub color: [u8; 4],
}

/// Sodium-style 8-byte packed greedy cube quad for LOD 0 terrain (15x smaller than 4 verts + 6 indices).
/// `lx` and `lz` are 4x4-chunk-batch-local (`0..63`), so merging 16 chunks into a 4x4 super-batch
/// is a zero-fixup `extend_from_slice`.
#[repr(C)]
#[derive(Debug, Copy, Clone, Pod, Zeroable)]
pub struct PackedCubeQuad {
    /// bits 0..6:   lx (0..63, batch-local X)
    /// bits 6..12:  lz (0..63, batch-local Z)
    /// bits 12..24: y + 1024 (supports world Y in -1024..=3071)
    /// bits 24..28: du - 1 (0..15 -> span 1..=16)
    /// bits 28..32: dv - 1 (0..15 -> span 1..=16)
    pub w0: u32,
    /// bits 0..3:   face (0=East, 1=West, 2=Up, 3=Down, 4=South, 5=North)
    /// bits 3..8:   atlas tile col (0..31)
    /// bits 8..13:  atlas tile row (0..31)
    /// bits 13..19: r >> 2 (6-bit red)
    /// bits 19..25: g >> 2 (6-bit green)
    /// bits 25..31: b >> 2 (6-bit blue)
    /// bit  31:     is_liquid (1 = liquid alpha 200/255 & Up face lowered by 0.125)
    pub w1: u32,
}

impl PackedCubeQuad {
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn pack(
        lx: u32,
        lz: u32,
        y: i32,
        du: u32,
        dv: u32,
        face: Face,
        tile: [u8; 2],
        color: [u8; 4],
        is_liquid: bool,
    ) -> Self {
        let y_biased = ((y + 1024).clamp(0, 4095)) as u32;
        let w0 = (lx & 0x3F)
            | ((lz & 0x3F) << 6)
            | ((y_biased & 0xFFF) << 12)
            | (((du.saturating_sub(1)) & 0xF) << 24)
            | (((dv.saturating_sub(1)) & 0xF) << 28);
        let r6 = ((color[0] as u32) >> 2) & 0x3F;
        let g6 = ((color[1] as u32) >> 2) & 0x3F;
        let b6 = ((color[2] as u32) >> 2) & 0x3F;
        let w1 = ((face.index() as u32) & 0x7)
            | (((tile[0] as u32) & 0x1F) << 3)
            | (((tile[1] as u32) & 0x1F) << 8)
            | (r6 << 13)
            | (g6 << 19)
            | (b6 << 25)
            | (if is_liquid { 1u32 << 31 } else { 0 });
        Self { w0, w1 }
    }

    #[inline]
    pub fn y_bounds(&self) -> (f32, f32) {
        let y0 = (((self.w0 >> 12) & 0xFFF) as i32 - 1024) as f32;
        let face = self.w1 & 0x7;
        let height = if face == 2 || face == 3 {
            1.0
        } else {
            (((self.w0 >> 28) & 0xF) + 1) as f32
        };
        (y0, y0 + height)
    }

    #[inline]
    pub fn face(&self) -> u32 {
        self.w1 & 0x7
    }

    /// Unpacks the 4 corners `[TL, TR, BR, BL]` in world space given the 4x4 batch origin.
    pub fn unpack_corners(&self, origin_x: f32, origin_z: f32) -> [[f32; 3]; 4] {
        let lx = (self.w0 & 0x3F) as f32;
        let lz = ((self.w0 >> 6) & 0x3F) as f32;
        let y0 = (((self.w0 >> 12) & 0xFFF) as i32 - 1024) as f32;
        let du = (((self.w0 >> 24) & 0xF) + 1) as f32;
        let dv = (((self.w0 >> 28) & 0xF) + 1) as f32;
        let x0 = origin_x + lx;
        let z0 = origin_z + lz;
        match self.w1 & 0x7 {
            0 => unit_face_corners(Face::East, [x0, y0, z0], [x0 + 1.0, y0 + dv, z0 + du]),
            1 => unit_face_corners(Face::West, [x0, y0, z0], [x0 + 1.0, y0 + dv, z0 + du]),
            2 => unit_face_corners(Face::Up, [x0, y0, z0], [x0 + du, y0 + 1.0, z0 + dv]),
            3 => unit_face_corners(Face::Down, [x0, y0, z0], [x0 + du, y0 + 1.0, z0 + dv]),
            4 => unit_face_corners(Face::South, [x0, y0, z0], [x0 + du, y0 + dv, z0 + 1.0]),
            _ => unit_face_corners(Face::North, [x0, y0, z0], [x0 + du, y0 + dv, z0 + 1.0]),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct MeshBucket {
    pub vertices: Vec<TerrainVertex>,
}

impl MeshBucket {
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty()
    }

    #[inline]
    pub fn quad_count(&self) -> usize {
        self.vertices.len() / 4
    }

    #[inline]
    pub fn index_count(&self) -> u32 {
        ((self.vertices.len() / 4) * 6) as u32
    }

    pub fn byte_size(&self) -> usize {
        self.vertices.len() * std::mem::size_of::<TerrainVertex>()
    }

    pub fn append(&mut self, other: &MeshBucket) {
        if other.is_empty() {
            return;
        }
        self.vertices.extend_from_slice(&other.vertices);
    }

    pub fn push_quad(&mut self, corners: [[f32; 3]; 4], uv: [f32; 4], color: [u8; 4]) {
        let [u0, v0, u1, v1] = uv;
        let uvs = [[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
        for i in 0..4 {
            self.vertices.push(TerrainVertex {
                pos: corners[i],
                uv: uvs[i],
                color,
            });
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SectionMeshData {
    pub opaque: MeshBucket,
    pub alpha_cutout: MeshBucket,
    pub translucent: MeshBucket,
    pub packed_opaque: Vec<PackedCubeQuad>,
    pub packed_cutout: Vec<PackedCubeQuad>,
    pub packed_translucent: Vec<PackedCubeQuad>,
    // World-Compare diff buckets (empty = 0 bytes, 0 draw calls when compare is off)
    pub packed_diff_red: Vec<PackedCubeQuad>,
    pub packed_diff_gray_a: Vec<PackedCubeQuad>,
    pub packed_diff_gray_b: Vec<PackedCubeQuad>,
    pub diff_red: MeshBucket,
    pub diff_gray_a: MeshBucket,
    pub diff_gray_b: MeshBucket,
}

impl SectionMeshData {
    pub fn is_empty(&self) -> bool {
        self.opaque.is_empty()
            && self.alpha_cutout.is_empty()
            && self.translucent.is_empty()
            && self.packed_opaque.is_empty()
            && self.packed_cutout.is_empty()
            && self.packed_translucent.is_empty()
            && self.packed_diff_red.is_empty()
            && self.packed_diff_gray_a.is_empty()
            && self.packed_diff_gray_b.is_empty()
            && self.diff_red.is_empty()
            && self.diff_gray_a.is_empty()
            && self.diff_gray_b.is_empty()
    }

    pub fn byte_size(&self) -> usize {
        self.opaque.byte_size()
            + self.alpha_cutout.byte_size()
            + self.translucent.byte_size()
            + self.diff_red.byte_size()
            + self.diff_gray_a.byte_size()
            + self.diff_gray_b.byte_size()
            + (self.packed_opaque.len()
                + self.packed_cutout.len()
                + self.packed_translucent.len()
                + self.packed_diff_red.len()
                + self.packed_diff_gray_a.len()
                + self.packed_diff_gray_b.len())
                * std::mem::size_of::<PackedCubeQuad>()
    }

    pub fn append(&mut self, other: &SectionMeshData) {
        self.opaque.append(&other.opaque);
        self.alpha_cutout.append(&other.alpha_cutout);
        self.translucent.append(&other.translucent);
        self.packed_opaque.extend_from_slice(&other.packed_opaque);
        self.packed_cutout.extend_from_slice(&other.packed_cutout);
        self.packed_translucent
            .extend_from_slice(&other.packed_translucent);
        self.packed_diff_red
            .extend_from_slice(&other.packed_diff_red);
        self.packed_diff_gray_a
            .extend_from_slice(&other.packed_diff_gray_a);
        self.packed_diff_gray_b
            .extend_from_slice(&other.packed_diff_gray_b);
        self.diff_red.append(&other.diff_red);
        self.diff_gray_a.append(&other.diff_gray_a);
        self.diff_gray_b.append(&other.diff_gray_b);
    }

    fn bucket_for(&mut self, meta: &BlockMeta, opts: MeshOptions) -> &mut MeshBucket {
        if meta.is_translucent || (opts.clear_glass && meta.is_glass) {
            &mut self.translucent
        } else if meta.shape == BlockShape::Leaves && opts.fast_leaves {
            &mut self.opaque
        } else if meta.is_alpha_cutout {
            &mut self.alpha_cutout
        } else {
            &mut self.opaque
        }
    }
}

/// Snapshot of a chunk and its 4 cardinal neighbors for lock-free parallel `rayon` meshing.
#[derive(Clone)]
pub struct ChunkNeighborSnapshot {
    pub center: Arc<Chunk>,
    pub east: Option<Arc<Chunk>>,
    pub west: Option<Arc<Chunk>>,
    pub south: Option<Arc<Chunk>>,
    pub north: Option<Arc<Chunk>>,
}

impl ChunkNeighborSnapshot {
    pub fn get_block(&self, wx_local: i32, wy: i32, wz_local: i32) -> BlockStateId {
        if wx_local >= 16 {
            self.east
                .as_ref()
                .map(|c| c.get_block((wx_local - 16) as usize, wy, wz_local as usize))
                .unwrap_or(BlockStateId::AIR)
        } else if wx_local < 0 {
            self.west
                .as_ref()
                .map(|c| c.get_block((wx_local + 16) as usize, wy, wz_local as usize))
                .unwrap_or(BlockStateId::AIR)
        } else if wz_local >= 16 {
            self.south
                .as_ref()
                .map(|c| c.get_block(wx_local as usize, wy, (wz_local - 16) as usize))
                .unwrap_or(BlockStateId::AIR)
        } else if wz_local < 0 {
            self.north
                .as_ref()
                .map(|c| c.get_block(wx_local as usize, wy, (wz_local + 16) as usize))
                .unwrap_or(BlockStateId::AIR)
        } else {
            self.center
                .get_block(wx_local as usize, wy, wz_local as usize)
        }
    }

    /// Like `get_block`, but returns `AIR` for diagonal out-of-chunk coordinates where both X and Z
    /// cross chunk boundaries (safe for connected-texture neighbor queries).
    pub fn get_block_safe(&self, wx_local: i32, wy: i32, wz_local: i32) -> BlockStateId {
        let ox = !(0..16).contains(&wx_local);
        let oz = !(0..16).contains(&wz_local);
        if ox && oz {
            return BlockStateId::AIR;
        }
        if !(-16..32).contains(&wx_local) || !(-16..32).contains(&wz_local) {
            return BlockStateId::AIR;
        }
        self.get_block(wx_local, wy, wz_local)
    }

    pub fn get_light(&self, wx_local: i32, wy: i32, wz_local: i32) -> u8 {
        let min_y = self.center.min_y();
        let max_y = self.center.max_y();
        if wy >= max_y {
            return 15;
        }
        if wy < min_y {
            return 4;
        }
        let chunk = if wx_local >= 16 {
            self.east.as_ref()
        } else if wx_local < 0 {
            self.west.as_ref()
        } else if wz_local >= 16 {
            self.south.as_ref()
        } else if wz_local < 0 {
            self.north.as_ref()
        } else {
            Some(&self.center)
        };
        let Some(c) = chunk else {
            return 15;
        };
        let lx = wx_local.rem_euclid(16) as usize;
        let lz = wz_local.rem_euclid(16) as usize;
        let sl = c.get_sky_light(lx, wy, lz);
        let bl = c.get_block_light(lx, wy, lz);
        sl.max(bl).clamp(4, 15)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct MeshOptions {
    pub fast_leaves: bool,
    pub clear_glass: bool,
    pub rough_graphics: bool,
    pub show_hidden_ores: bool,
    pub hide_barriers: bool,
}

/// Meshes all non-empty sections of a chunk into one merged `SectionMeshData`.
/// Significantly reduces GPU draw calls for LOD 0 rendering compared to per-section draws.
pub fn mesh_chunk_full(
    snap: &ChunkNeighborSnapshot,
    reg: &BlockRegistry,
    opts: MeshOptions,
) -> SectionMeshData {
    let _prof = mcedit_core::profiler::scope(mcedit_core::profiler::Stage::Lod0MeshFull);
    let mut out = SectionMeshData::default();
    for &sy in snap.center.sections.keys() {
        mesh_section_into(snap, sy, reg, opts, &mut out);
    }
    let packed_quads =
        out.packed_opaque.len() + out.packed_cutout.len() + out.packed_translucent.len();
    mcedit_core::profiler::add(mcedit_core::profiler::Counter::Lod0Chunks, 1);
    mcedit_core::profiler::add(
        mcedit_core::profiler::Counter::Lod0Vertices,
        (out.opaque.vertices.len()
            + out.alpha_cutout.vertices.len()
            + out.translucent.vertices.len()
            + packed_quads * 4) as u64,
    );
    mcedit_core::profiler::add(
        mcedit_core::profiler::Counter::Lod0Indices,
        (out.opaque.index_count() as usize
            + out.alpha_cutout.index_count() as usize
            + out.translucent.index_count() as usize
            + packed_quads * 6) as u64,
    );
    out
}

pub fn mesh_section(
    snap: &ChunkNeighborSnapshot,
    sy: i32,
    reg: &BlockRegistry,
    opts: MeshOptions,
) -> SectionMeshData {
    let mut out = SectionMeshData::default();
    mesh_section_into(snap, sy, reg, opts, &mut out);
    out
}

#[derive(Copy, Clone, PartialEq, Eq, Default)]
struct GreedyCubeFace {
    tile: [u8; 2],
    color: [u8; 4],
    bucket_kind: u8, // 0 = empty, 1 = opaque, 2 = alpha_cutout, 3 = translucent, 4 = packed liquid, 5 = surface-side liquid (0.875 height)
}

/// Direct `O(1)` section + 6-cardinal-neighbor accessor that eliminates `BTreeMap`
/// lookups during inner 16x16x16 section meshing loops.
struct SectionNeighborhood<'a> {
    center: &'a ChunkSection,
    east: Option<&'a ChunkSection>,
    west: Option<&'a ChunkSection>,
    up: Option<&'a ChunkSection>,
    down: Option<&'a ChunkSection>,
    south: Option<&'a ChunkSection>,
    north: Option<&'a ChunkSection>,
    east_chunk_loaded: bool,
    west_chunk_loaded: bool,
    south_chunk_loaded: bool,
    north_chunk_loaded: bool,
    base_y: i32,
    min_y: i32,
    max_y: i32,
}

impl<'a> SectionNeighborhood<'a> {
    #[inline]
    fn get_block(&self, lx: i32, ly: i32, lz: i32) -> BlockStateId {
        if (0..16).contains(&lx) && (0..16).contains(&ly) && (0..16).contains(&lz) {
            return self.center.get_block(lx as usize, ly as usize, lz as usize);
        }
        if lx >= 16 {
            return self
                .east
                .map(|s| s.get_block((lx - 16) as usize, ly as usize, lz as usize))
                .unwrap_or(BlockStateId::AIR);
        }
        if lx < 0 {
            return self
                .west
                .map(|s| s.get_block((lx + 16) as usize, ly as usize, lz as usize))
                .unwrap_or(BlockStateId::AIR);
        }
        if lz >= 16 {
            return self
                .south
                .map(|s| s.get_block(lx as usize, ly as usize, (lz - 16) as usize))
                .unwrap_or(BlockStateId::AIR);
        }
        if lz < 0 {
            return self
                .north
                .map(|s| s.get_block(lx as usize, ly as usize, (lz + 16) as usize))
                .unwrap_or(BlockStateId::AIR);
        }
        if ly >= 16 {
            return self
                .up
                .map(|s| s.get_block(lx as usize, (ly - 16) as usize, lz as usize))
                .unwrap_or(BlockStateId::AIR);
        }
        self.down
            .map(|s| s.get_block(lx as usize, (ly + 16) as usize, lz as usize))
            .unwrap_or(BlockStateId::AIR)
    }

    #[inline]
    fn get_light(&self, lx: i32, ly: i32, lz: i32) -> u8 {
        let wy = self.base_y + ly;
        if wy >= self.max_y {
            return 15;
        }
        if wy < self.min_y {
            return 4;
        }
        let (sec_opt, x, y, z) =
            if (0..16).contains(&lx) && (0..16).contains(&ly) && (0..16).contains(&lz) {
                (Some(self.center), lx as usize, ly as usize, lz as usize)
            } else if lx >= 16 {
                if !self.east_chunk_loaded {
                    return 15;
                }
                (self.east, (lx - 16) as usize, ly as usize, lz as usize)
            } else if lx < 0 {
                if !self.west_chunk_loaded {
                    return 15;
                }
                (self.west, (lx + 16) as usize, ly as usize, lz as usize)
            } else if lz >= 16 {
                if !self.south_chunk_loaded {
                    return 15;
                }
                (self.south, lx as usize, ly as usize, (lz - 16) as usize)
            } else if lz < 0 {
                if !self.north_chunk_loaded {
                    return 15;
                }
                (self.north, lx as usize, ly as usize, (lz + 16) as usize)
            } else if ly >= 16 {
                (self.up, lx as usize, (ly - 16) as usize, lz as usize)
            } else {
                (self.down, lx as usize, (ly + 16) as usize, lz as usize)
            };
        let Some(s) = sec_opt else {
            return 15;
        };
        let sl = s.get_sky_light(x, y, z);
        let bl = s.get_block_light(x, y, z);
        sl.max(bl).clamp(4, 15)
    }
}

pub(crate) fn mesh_section_into(
    snap: &ChunkNeighborSnapshot,
    sy: i32,
    reg: &BlockRegistry,
    opts: MeshOptions,
    out: &mut SectionMeshData,
) {
    let Some(sec) = snap.center.sections.get(&sy) else {
        return;
    };
    if sec.is_all_air() {
        return;
    }

    let cx_off = (snap.center.pos.cx() * 16) as f32;
    let cz_off = (snap.center.pos.cz() * 16) as f32;
    let base_y = sy * 16;

    let hood = SectionNeighborhood {
        center: sec,
        east: snap.east.as_ref().and_then(|c| c.sections.get(&sy)),
        west: snap.west.as_ref().and_then(|c| c.sections.get(&sy)),
        up: snap.center.sections.get(&(sy + 1)),
        down: snap.center.sections.get(&(sy - 1)),
        south: snap.south.as_ref().and_then(|c| c.sections.get(&sy)),
        north: snap.north.as_ref().and_then(|c| c.sections.get(&sy)),
        east_chunk_loaded: snap.east.is_some(),
        west_chunk_loaded: snap.west.is_some(),
        south_chunk_loaded: snap.south.is_some(),
        north_chunk_loaded: snap.north.is_some(),
        base_y,
        min_y: snap.center.min_y(),
        max_y: snap.center.max_y(),
    };

    // 1. Fast 2D Greedy Meshing across all 6 faces for full-cube blocks
    //    (merges coplanar faces sharing texture tile + shaded color + bucket into 1 quad)
    let mut has_non_cube = false;
    let mut grid = [GreedyCubeFace::default(); 256];

    for face in Face::ALL {
        let n = face.normal();
        for slice in 0..16usize {
            let mut any_in_slice = false;
            for v in 0..16usize {
                for u in 0..16usize {
                    let (lx, ly, lz) = match face {
                        Face::East | Face::West => (slice, v, u),
                        Face::Up | Face::Down => (u, slice, v),
                        Face::South | Face::North => (u, v, slice),
                    };
                    let cell_idx = (v << 4) | u;
                    let id = sec.get_block(lx, ly, lz);
                    if id == BlockStateId::AIR {
                        grid[cell_idx] = GreedyCubeFace::default();
                        continue;
                    }
                    let meta = reg.get_meta(id);
                    if meta.is_air || (opts.hide_barriers && meta.is_barrier) {
                        grid[cell_idx] = GreedyCubeFace::default();
                        continue;
                    }
                    if !is_cube_shape(meta.shape, opts.rough_graphics) {
                        has_non_cube = true;
                        grid[cell_idx] = GreedyCubeFace::default();
                        continue;
                    }

                    let fast_leaves = opts.fast_leaves;
                    let treat_leaves_opaque =
                        opts.rough_graphics || (fast_leaves && meta.shape == BlockShape::Leaves);
                    let is_trans = !opts.rough_graphics
                        && (meta.is_translucent || (opts.clear_glass && meta.is_glass));

                    let nx = lx as i32 + n.x;
                    let ny = ly as i32 + n.y;
                    let nz = lz as i32 + n.z;
                    let nb = hood.get_block(nx, ny, nz);
                    if nb != BlockStateId::AIR {
                        let nmeta = reg.get_meta(nb);
                        let n_opaque = nmeta.is_full_opaque_cube
                            || (treat_leaves_opaque && nmeta.shape == BlockShape::Leaves);
                        if n_opaque {
                            if !opts.show_hidden_ores || !is_ore(reg, id) {
                                grid[cell_idx] = GreedyCubeFace::default();
                                continue;
                            }
                        } else if (is_trans || meta.is_glass)
                            && (nb == id || (meta.is_liquid && nmeta.is_liquid))
                        {
                            grid[cell_idx] = GreedyCubeFace::default();
                            continue;
                        }
                    }

                    let bucket_kind = if opts.rough_graphics {
                        1
                    } else if meta.is_liquid {
                        // Top face (Up) and submerged faces pack into 8-byte PackedCubeQuad (bit 31 = liquid).
                        // Rare exposed side rim of top-layer water (waterfall edge) uses exact 0.875 height.
                        let is_side = !matches!(face, Face::Up | Face::Down);
                        if is_side {
                            let above = hood.get_block(lx as i32, ly as i32 + 1, lz as i32);
                            if above == BlockStateId::AIR || !reg.get_meta(above).is_liquid {
                                5
                            } else {
                                4
                            }
                        } else {
                            4
                        }
                    } else if is_trans {
                        3
                    } else if meta.shape == BlockShape::Leaves && fast_leaves {
                        1
                    } else if meta.is_alpha_cutout {
                        2
                    } else {
                        1
                    };

                    let light = if meta.is_liquid {
                        hood.get_light(lx as i32, ly as i32, lz as i32).max(10)
                    } else {
                        hood.get_light(nx, ny, nz)
                    };
                    let alpha = if meta.is_liquid { 200 } else { 255 };
                    let color = shaded_color(meta, face, light, alpha);
                    let tile = meta.face_tiles[face.index()];
                    grid[cell_idx] = GreedyCubeFace {
                        tile,
                        color,
                        bucket_kind,
                    };
                    if opts.clear_glass && !opts.rough_graphics && meta.is_glass {
                        let (ua, va) = face_tangent_axes(face);
                        let wy = base_y + ly as i32;
                        emit_connected_glass_borders(
                            &mut out.translucent,
                            face,
                            [cx_off + lx as f32, wy as f32, cz_off + lz as f32],
                            meta,
                            light,
                            |du, dv| {
                                let qx = lx as i32 + ua.0 * du + va.0 * dv;
                                let qy = wy + ua.1 * du + va.1 * dv;
                                let qz = lz as i32 + ua.2 * du + va.2 * dv;
                                snap.get_block_safe(qx, qy, qz) == id
                                    && snap.get_block_safe(qx + n.x, qy + n.y, qz + n.z) != id
                            },
                        );
                    }
                    any_in_slice = true;
                }
            }

            if !any_in_slice {
                continue;
            }

            for v0 in 0..16usize {
                let mut u0 = 0usize;
                while u0 < 16 {
                    let cell = grid[(v0 << 4) | u0];
                    if cell.bucket_kind == 0 {
                        u0 += 1;
                        continue;
                    }
                    let mut du = 1usize;
                    while u0 + du < 16 && grid[(v0 << 4) | (u0 + du)] == cell {
                        du += 1;
                    }
                    let mut dv = 1usize;
                    'extend_v: while v0 + dv < 16 {
                        let row_base = (v0 + dv) << 4;
                        for k in 0..du {
                            if grid[row_base | (u0 + k)] != cell {
                                break 'extend_v;
                            }
                        }
                        dv += 1;
                    }
                    for rv in v0..(v0 + dv) {
                        let row_base = rv << 4;
                        for ru in u0..(u0 + du) {
                            grid[row_base | ru].bucket_kind = 0;
                        }
                    }

                    let (local_x, local_y, local_z) = match face {
                        Face::East | Face::West => (slice, base_y + v0 as i32, u0),
                        Face::Up | Face::Down => (u0, base_y + slice as i32, v0),
                        Face::South | Face::North => (u0, base_y + v0 as i32, slice),
                    };

                    if cell.bucket_kind != 5 && (-1024..=3071).contains(&local_y) {
                        let batch_lx =
                            (snap.center.pos.cx().rem_euclid(4) as u32) * 16 + local_x as u32;
                        let batch_lz =
                            (snap.center.pos.cz().rem_euclid(4) as u32) * 16 + local_z as u32;
                        let packed = PackedCubeQuad::pack(
                            batch_lx,
                            batch_lz,
                            local_y,
                            du as u32,
                            dv as u32,
                            face,
                            cell.tile,
                            cell.color,
                            cell.bucket_kind == 4,
                        );
                        match cell.bucket_kind {
                            2 => out.packed_cutout.push(packed),
                            3 | 4 => out.packed_translucent.push(packed),
                            _ => out.packed_opaque.push(packed),
                        }
                    } else {
                        let top_trim = if cell.bucket_kind == 5 { 0.125f32 } else { 0.0f32 };
                        let bucket = match cell.bucket_kind {
                            2 => &mut out.alpha_cutout,
                            3..=5 => &mut out.translucent,
                            _ => &mut out.opaque,
                        };
                        push_unpacked_greedy_face(
                            bucket,
                            face,
                            [cx_off, base_y as f32, cz_off],
                            GreedySliceQuad {
                                slice,
                                u0,
                                v0,
                                du,
                                dv,
                                top_trim,
                            },
                            cell.tile,
                            cell.color,
                        );
                    }
                    u0 += du;
                }
            }
        }
    }

    if !has_non_cube || opts.rough_graphics {
        return;
    }

    // 2. Non-cube block shapes (Slabs, Stairs, Plants, Torches, Fences, Doors, Signs, etc.)
    let chunk_wx0 = snap.center.pos.cx() * 16;
    let chunk_wz0 = snap.center.pos.cz() * 16;
    for ly in 0..16 {
        let wy = base_y + ly as i32;
        for lz in 0..16 {
            for lx in 0..16 {
                let id = sec.get_block(lx, ly, lz);
                if id == BlockStateId::AIR {
                    continue;
                }
                let meta = reg.get_meta(id);
                if meta.is_air || is_cube_shape(meta.shape, false) || meta.shape == BlockShape::Air
                {
                    continue;
                }
                let fence_mask = if matches!(meta.shape, BlockShape::Fence | BlockShape::FenceGate)
                {
                    let mut mask = 0u8;
                    for (bit, &(dx, dz)) in FENCE_DIRS.iter().enumerate() {
                        let nb = snap.get_block(lx as i32 + dx, wy, lz as i32 + dz);
                        if connects_to_fence(reg.get_meta(nb)) {
                            mask |= 1u8 << bit;
                        }
                    }
                    mask
                } else {
                    0
                };
                let light = snap.get_light(lx as i32, wy, lz as i32);
                let state = reg.get_state(id);
                let world_pos = glam::IVec3::new(chunk_wx0 + lx as i32, wy, chunk_wz0 + lz as i32);
                let bucket = non_cube_bucket(out, meta, opts);
                emit_non_cube_shape(world_pos, light, state, meta, bucket, fence_mask);
            }
        }
    }
}

#[inline]
pub(crate) fn is_cube_shape(shape: BlockShape, rough_graphics: bool) -> bool {
    rough_graphics
        || matches!(
            shape,
            BlockShape::Cube
                | BlockShape::Leaves
                | BlockShape::Glass
                | BlockShape::Chest
                | BlockShape::Liquid
        )
}

#[derive(Copy, Clone)]
pub(crate) struct GreedySliceQuad {
    pub slice: usize,
    pub u0: usize,
    pub v0: usize,
    pub du: usize,
    pub dv: usize,
    pub top_trim: f32,
}

#[inline]
pub(crate) fn push_unpacked_greedy_face(
    bucket: &mut MeshBucket,
    face: Face,
    origin: [f32; 3],
    quad: GreedySliceQuad,
    tile: [u8; 2],
    color: [u8; 4],
) {
    let [cx_off, base_y, cz_off] = origin;
    let GreedySliceQuad {
        slice,
        u0,
        v0,
        du,
        dv,
        top_trim,
    } = quad;
    let (min, max) = match face {
        Face::East | Face::West => (
            [cx_off + slice as f32, base_y + v0 as f32, cz_off + u0 as f32],
            [
                cx_off + (slice + 1) as f32,
                base_y + (v0 + dv) as f32 - top_trim,
                cz_off + (u0 + du) as f32,
            ],
        ),
        Face::Up | Face::Down => (
            [cx_off + u0 as f32, base_y + slice as f32, cz_off + v0 as f32],
            [
                cx_off + (u0 + du) as f32,
                base_y + (slice + 1) as f32 - top_trim,
                cz_off + (v0 + dv) as f32,
            ],
        ),
        Face::South | Face::North => (
            [cx_off + u0 as f32, base_y + v0 as f32, cz_off + slice as f32],
            [
                cx_off + (u0 + du) as f32,
                base_y + (v0 + dv) as f32 - top_trim,
                cz_off + (slice + 1) as f32,
            ],
        ),
    };
    let uv = TextureAtlas::tiled_uv(tile, du, dv);
    let corners = unit_face_corners(face, min, max);
    bucket.push_quad(corners, uv, color);
}

pub(crate) const FENCE_DIRS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

#[inline]
pub(crate) fn connects_to_fence(meta: &BlockMeta) -> bool {
    meta.is_full_opaque_cube || matches!(meta.shape, BlockShape::Fence | BlockShape::FenceGate)
}

#[inline]
pub(crate) fn non_cube_bucket<'a>(
    out: &'a mut SectionMeshData,
    meta: &BlockMeta,
    opts: MeshOptions,
) -> &'a mut MeshBucket {
    match meta.shape {
        BlockShape::Slab | BlockShape::Stairs | BlockShape::Pane => out.bucket_for(meta, opts),
        BlockShape::SnowLayer | BlockShape::WallSign | BlockShape::SignPost => &mut out.opaque,
        _ => &mut out.alpha_cutout,
    }
}

pub(crate) fn emit_non_cube_shape(
    world_pos: glam::IVec3,
    light: u8,
    state: &BlockState,
    meta: &BlockMeta,
    bucket: &mut MeshBucket,
    fence_connect_mask: u8,
) {
    let bx = world_pos.x as f32;
    let by = world_pos.y as f32;
    let bz = world_pos.z as f32;

    let origin = [bx, by, bz];

    match meta.shape {
        BlockShape::Cube
        | BlockShape::Leaves
        | BlockShape::Glass
        | BlockShape::Chest
        | BlockShape::Liquid
        | BlockShape::Air => {}
        BlockShape::Slab => {
            let is_double = state.properties.get("type").is_some_and(|v| v == "double");
            let is_top = state.properties.get("half").is_some_and(|v| v == "top")
                || state.properties.get("type").is_some_and(|v| v == "top")
                || meta.legacy_id.is_some_and(|(_, d)| (d & 8) != 0);
            let (y0, y1) = if is_double {
                (0.0, 1.0)
            } else if is_top {
                (0.5, 1.0)
            } else {
                (0.0, 0.5)
            };
            emit_box_all_faces(light, origin, [0.0, y0, 0.0], [1.0, y1, 1.0], meta, bucket);
        }
        BlockShape::Stairs => {
            let is_top = state.properties.get("half").is_some_and(|v| v == "top")
                || meta.legacy_id.is_some_and(|(_, d)| (d & 4) != 0);
            let facing = state
                .properties
                .get("facing")
                .map(|s| s.as_str())
                .unwrap_or("north");
            let shape = state
                .properties
                .get("shape")
                .map(|s| s.as_str())
                .unwrap_or("straight");
            let (base_y0, base_y1, step_y0, step_y1, hidden_step_face) = if is_top {
                (0.5, 1.0, 0.0, 0.5, Some(Face::Up))
            } else {
                (0.0, 0.5, 0.5, 1.0, Some(Face::Down))
            };
            emit_box_all_faces(
                light,
                origin,
                [0.0, base_y0, 0.0],
                [1.0, base_y1, 1.0],
                meta,
                bucket,
            );
            // Primary half-step on the `facing` side, plus optional corner adjustment for outer/inner shapes.
            let (sx0, sz0, sx1, sz1): (f32, f32, f32, f32) = match facing {
                "east" => (0.5, 0.0, 1.0, 1.0),
                "west" => (0.0, 0.0, 0.5, 1.0),
                "south" => (0.0, 0.5, 1.0, 1.0),
                _ => (0.0, 0.0, 1.0, 0.5),
            };
            // Left/right half perpendicular to `facing` when looking toward `facing`.
            let (lx0, lz0, lx1, lz1): (f32, f32, f32, f32) = match facing {
                "east" => (0.0, 0.0, 1.0, 0.5),
                "west" => (0.0, 0.5, 1.0, 1.0),
                "south" => (0.5, 0.0, 1.0, 1.0),
                _ => (0.0, 0.0, 0.5, 1.0),
            };
            let (rx0, rz0, rx1, rz1): (f32, f32, f32, f32) = match facing {
                "east" => (0.0, 0.5, 1.0, 1.0),
                "west" => (0.0, 0.0, 1.0, 0.5),
                "south" => (0.0, 0.0, 0.5, 1.0),
                _ => (0.5, 0.0, 1.0, 1.0),
            };
            match shape {
                "outer_left" => {
                    emit_box_faces(
                        light,
                        origin,
                        [sx0.max(lx0), step_y0, sz0.max(lz0)],
                        [sx1.min(lx1), step_y1, sz1.min(lz1)],
                        hidden_step_face,
                        meta,
                        bucket,
                    );
                }
                "outer_right" => {
                    emit_box_faces(
                        light,
                        origin,
                        [sx0.max(rx0), step_y0, sz0.max(rz0)],
                        [sx1.min(rx1), step_y1, sz1.min(rz1)],
                        hidden_step_face,
                        meta,
                        bucket,
                    );
                }
                "inner_left" => {
                    emit_box_faces(
                        light,
                        origin,
                        [sx0, step_y0, sz0],
                        [sx1, step_y1, sz1],
                        hidden_step_face,
                        meta,
                        bucket,
                    );
                    let (ox0, oz0, ox1, oz1) = match facing {
                        "east" => (0.0, 0.0, 0.5, 0.5),
                        "west" => (0.5, 0.5, 1.0, 1.0),
                        "south" => (0.5, 0.0, 1.0, 0.5),
                        _ => (0.0, 0.5, 0.5, 1.0),
                    };
                    emit_box_faces(
                        light,
                        origin,
                        [ox0, step_y0, oz0],
                        [ox1, step_y1, oz1],
                        hidden_step_face,
                        meta,
                        bucket,
                    );
                }
                "inner_right" => {
                    emit_box_faces(
                        light,
                        origin,
                        [sx0, step_y0, sz0],
                        [sx1, step_y1, sz1],
                        hidden_step_face,
                        meta,
                        bucket,
                    );
                    let (ox0, oz0, ox1, oz1) = match facing {
                        "east" => (0.0, 0.5, 0.5, 1.0),
                        "west" => (0.5, 0.0, 1.0, 0.5),
                        "south" => (0.0, 0.0, 0.5, 0.5),
                        _ => (0.5, 0.5, 1.0, 1.0),
                    };
                    emit_box_faces(
                        light,
                        origin,
                        [ox0, step_y0, oz0],
                        [ox1, step_y1, oz1],
                        hidden_step_face,
                        meta,
                        bucket,
                    );
                }
                _ => {
                    emit_box_faces(
                        light,
                        origin,
                        [sx0, step_y0, sz0],
                        [sx1, step_y1, sz1],
                        hidden_step_face,
                        meta,
                        bucket,
                    );
                }
            }
        }
        BlockShape::CrossPlant => {
            let col = shaded_color(meta, Face::Up, light, 255);
            let uv = TextureAtlas::tile_uv(meta.face_tiles[0]);
            bucket.push_quad(
                [
                    [bx + 0.15, by + 1.0, bz + 0.15],
                    [bx + 0.85, by + 1.0, bz + 0.85],
                    [bx + 0.85, by, bz + 0.85],
                    [bx + 0.15, by, bz + 0.15],
                ],
                uv,
                col,
            );
            bucket.push_quad(
                [
                    [bx + 0.85, by + 1.0, bz + 0.15],
                    [bx + 0.15, by + 1.0, bz + 0.85],
                    [bx + 0.15, by, bz + 0.85],
                    [bx + 0.85, by, bz + 0.15],
                ],
                uv,
                col,
            );
        }
        BlockShape::Torch => {
            emit_box_all_faces(
                light,
                origin,
                [0.4375, 0.0, 0.4375],
                [0.5625, 0.625, 0.5625],
                meta,
                bucket,
            );
        }
        BlockShape::Fence | BlockShape::FenceGate => {
            emit_box_all_faces(
                light,
                origin,
                [0.375, 0.0, 0.375],
                [0.625, 1.0, 0.625],
                meta,
                bucket,
            );
            const ARM_BOXES: [(f32, f32, f32, f32); 4] = [
                (0.625, 0.4375, 1.0, 0.5625),
                (0.0, 0.4375, 0.375, 0.5625),
                (0.4375, 0.625, 0.5625, 1.0),
                (0.4375, 0.0, 0.5625, 0.375),
            ];
            for (bit, &(min_x, min_z, max_x, max_z)) in ARM_BOXES.iter().enumerate() {
                if (fence_connect_mask & (1u8 << bit)) != 0 {
                    emit_box_all_faces(
                        light,
                        origin,
                        [min_x, 0.375, min_z],
                        [max_x, 0.9375, max_z],
                        meta,
                        bucket,
                    );
                }
            }
        }
        BlockShape::Pane => {
            emit_box_all_faces(
                light,
                origin,
                [0.4375, 0.0, 0.0],
                [0.5625, 1.0, 1.0],
                meta,
                bucket,
            );
        }
        BlockShape::Door => {
            let facing = state
                .properties
                .get("facing")
                .map(|s| s.as_str())
                .unwrap_or("north");
            let (x0, z0, x1, z1) = match facing {
                "east" => (0.0, 0.0, 0.1875, 1.0),
                "west" => (0.8125, 0.0, 1.0, 1.0),
                "south" => (0.0, 0.0, 1.0, 0.1875),
                _ => (0.0, 0.8125, 1.0, 1.0),
            };
            emit_box_all_faces(light, origin, [x0, 0.0, z0], [x1, 1.0, z1], meta, bucket);
        }
        BlockShape::Trapdoor => {
            let is_open = state.properties.get("open").is_some_and(|v| v == "true")
                || meta.legacy_id.is_some_and(|(_, d)| (d & 4) != 0);
            let is_top = state.properties.get("half").is_some_and(|v| v == "top")
                || meta.legacy_id.is_some_and(|(_, d)| (d & 8) != 0);
            let (lmin, lmax) = if is_open {
                let facing = state
                    .properties
                    .get("facing")
                    .map(|s| s.as_str())
                    .unwrap_or("north");
                match facing {
                    "east" => ([0.0, 0.0, 0.0], [0.1875, 1.0, 1.0]),
                    "west" => ([0.8125, 0.0, 0.0], [1.0, 1.0, 1.0]),
                    "south" => ([0.0, 0.0, 0.0], [1.0, 1.0, 0.1875]),
                    _ => ([0.0, 0.0, 0.8125], [1.0, 1.0, 1.0]),
                }
            } else if is_top {
                ([0.0, 0.8125, 0.0], [1.0, 1.0, 1.0])
            } else {
                ([0.0, 0.0, 0.0], [1.0, 0.1875, 1.0])
            };
            emit_box_all_faces(light, origin, lmin, lmax, meta, bucket);
        }
        BlockShape::SnowLayer => {
            let layers = state
                .properties
                .get("layers")
                .and_then(|v| v.parse::<u8>().ok())
                .map(|n| (n.clamp(1, 8) as f32) / 8.0)
                .or_else(|| meta.legacy_id.map(|(_, d)| ((d & 7) + 1) as f32 / 8.0))
                .unwrap_or(0.125);
            emit_box_all_faces(light, origin, [0.0, 0.0, 0.0], [1.0, layers, 1.0], meta, bucket);
        }
        BlockShape::Carpet
        | BlockShape::Rail
        | BlockShape::Redstone
        | BlockShape::PressurePlate => {
            emit_box_all_faces(light, origin, [0.0, 0.0, 0.0], [1.0, 0.0625, 1.0], meta, bucket);
        }
        BlockShape::Bed => {
            emit_box_all_faces(light, origin, [0.0, 0.0, 0.0], [1.0, 0.5625, 1.0], meta, bucket);
        }
        BlockShape::Cactus => {
            emit_box_all_faces(
                light,
                origin,
                [0.0625, 0.0, 0.0625],
                [0.9375, 1.0, 0.9375],
                meta,
                bucket,
            );
        }
        BlockShape::Cake => {
            emit_box_all_faces(
                light,
                origin,
                [0.0625, 0.0, 0.0625],
                [0.9375, 0.5, 0.9375],
                meta,
                bucket,
            );
        }
        BlockShape::EnchantTable => {
            emit_box_all_faces(light, origin, [0.0, 0.0, 0.0], [1.0, 0.75, 1.0], meta, bucket);
        }
        BlockShape::EndPortalFrame => {
            emit_box_all_faces(light, origin, [0.0, 0.0, 0.0], [1.0, 0.8125, 1.0], meta, bucket);
        }
        BlockShape::Ladder | BlockShape::Vine => {
            let facing = state
                .properties
                .get("facing")
                .map(|s| s.as_str())
                .unwrap_or("north");
            let (x0, z0, x1, z1) = match facing {
                "east" => (0.0, 0.0, 0.0625, 1.0),
                "west" => (0.9375, 0.0, 1.0, 1.0),
                "south" => (0.0, 0.0, 1.0, 0.0625),
                _ => (0.0, 0.9375, 1.0, 1.0),
            };
            emit_box_all_faces(light, origin, [x0, 0.0, z0], [x1, 1.0, z1], meta, bucket);
        }
        BlockShape::WallSign | BlockShape::SignPost => {
            let placement = crate::sign_text::SignPlacement::from_block(world_pos, state, meta);
            let board_col = shaded_color(meta, Face::Up, light.max(10), 255);
            let uv = TextureAtlas::tile_uv(meta.face_tiles[Face::North.index()]);
            placement.emit_board_box(bucket, uv, board_col);
            if !placement.is_wall && !placement.is_hanging {
                emit_box_all_faces(
                    light,
                    origin,
                    [0.46, 0.0, 0.46],
                    [0.54, 0.58, 0.54],
                    meta,
                    bucket,
                );
            }
        }
        BlockShape::Button | BlockShape::Lever => {
            emit_box_all_faces(
                light,
                origin,
                [0.35, 0.0, 0.35],
                [0.65, 0.6, 0.65],
                meta,
                bucket,
            );
        }
        BlockShape::PistonBody | BlockShape::PistonHead => {
            emit_box_all_faces(light, origin, [0.0, 0.0, 0.0], [1.0, 1.0, 1.0], meta, bucket);
        }
    }
}

#[inline]
pub(crate) fn emit_box_all_faces(
    light: u8,
    origin: [f32; 3],
    local_min: [f32; 3],
    local_max: [f32; 3],
    meta: &BlockMeta,
    bucket: &mut MeshBucket,
) {
    emit_box_faces(light, origin, local_min, local_max, None, meta, bucket);
}

/// Emits a sub-block axis-aligned box with Minecraft-style block-space auto-UV cropping
/// so partial faces (slabs, stairs, trapdoors, fences, torches, etc.) sample exact 1:1
/// sub-regions of their tile texture without stretching or shrinking.
#[inline]
pub(crate) fn emit_box_faces(
    light: u8,
    origin: [f32; 3],
    local_min: [f32; 3],
    local_max: [f32; 3],
    skip_face: Option<Face>,
    meta: &BlockMeta,
    bucket: &mut MeshBucket,
) {
    let eff_light = light.max(10);
    let [bx, by, bz] = origin;
    let [lx0, ly0, lz0] = local_min;
    let [lx1, ly1, lz1] = local_max;
    let min = [bx + lx0, by + ly0, bz + lz0];
    let max = [bx + lx1, by + ly1, bz + lz1];

    for face in Face::ALL {
        if skip_face == Some(face) {
            continue;
        }
        let color = shaded_color(meta, face, eff_light, 255);
        let sub_uv = match face {
            Face::East => [1.0 - lz1, 1.0 - ly1, 1.0 - lz0, 1.0 - ly0],
            Face::West => [lz0, 1.0 - ly1, lz1, 1.0 - ly0],
            Face::Up => [lx0, lz0, lx1, lz1],
            Face::Down => [lx0, 1.0 - lz1, lx1, 1.0 - lz0],
            Face::South => [lx0, 1.0 - ly1, lx1, 1.0 - ly0],
            Face::North => [1.0 - lx1, 1.0 - ly1, 1.0 - lx0, 1.0 - ly0],
        };
        let uv = TextureAtlas::tile_sub_uv(meta.face_tiles[face.index()], sub_uv);
        let corners = unit_face_corners(face, min, max);
        bucket.push_quad(corners, uv, color);
    }
}

pub(crate) fn is_ore(reg: &BlockRegistry, id: BlockStateId) -> bool {
    let name = &reg.get_state(id).name;
    name.ends_with("_ore")
}

#[inline]
pub(crate) fn face_tangent_axes(face: Face) -> ((i32, i32, i32), (i32, i32, i32)) {
    match face {
        Face::East | Face::West => ((0, 0, 1), (0, 1, 0)),
        Face::Up | Face::Down => ((1, 0, 0), (0, 0, 1)),
        Face::South | Face::North => ((1, 0, 0), (0, 1, 0)),
    }
}

/// Emits crisp 1px connected outer border strips (and concave inner-corner dots) on a Clear Glass
/// face — only along edges where the neighbor is NOT coplanar matching glass.
pub(crate) fn emit_connected_glass_borders(
    bucket: &mut MeshBucket,
    face: Face,
    origin: [f32; 3],
    meta: &BlockMeta,
    light: u8,
    is_connected: impl Fn(i32, i32) -> bool,
) {
    let conn_u_neg = is_connected(-1, 0);
    let conn_u_pos = is_connected(1, 0);
    let conn_v_neg = is_connected(0, -1);
    let conn_v_pos = is_connected(0, 1);

    let dir_shade = match face {
        Face::Up => 1.0,
        Face::North | Face::South => 0.80,
        Face::East | Face::West => 0.68,
        Face::Down => 0.50,
    };
    let f = dir_shade * (light.clamp(4, 15) as f32 / 15.0);
    let (base_rgb, alpha) = if meta.is_translucent {
        let mix = |c: u8| -> f32 { (c as f32) + (255.0 - c as f32) * 0.55 };
        (
            [
                mix(meta.map_color[0]),
                mix(meta.map_color[1]),
                mix(meta.map_color[2]),
            ],
            175u8,
        )
    } else {
        ([242.0, 250.0, 255.0], 190u8)
    };
    let color = [
        (base_rgb[0] * f).clamp(0.0, 255.0) as u8,
        (base_rgb[1] * f).clamp(0.0, 255.0) as u8,
        (base_rgb[2] * f).clamp(0.0, 255.0) as u8,
        alpha,
    ];
    let uv = TextureAtlas::tile_uv(CLEAR_GLASS_BORDER_TILE);
    let [wx, wy, wz] = origin;

    let mut push_rect = |u0: f32, v0: f32, u1: f32, v1: f32| {
        let (min, max) = match face {
            Face::East | Face::West => ([wx, wy + v0, wz + u0], [wx + 1.0, wy + v1, wz + u1]),
            Face::Up | Face::Down => ([wx + u0, wy, wz + v0], [wx + u1, wy + 1.0, wz + v1]),
            Face::South | Face::North => ([wx + u0, wy + v0, wz], [wx + u1, wy + v1, wz + 1.0]),
        };
        bucket.push_quad(unit_face_corners(face, min, max), uv, color);
    };

    const T: f32 = 1.0 / 16.0;
    if !conn_u_neg {
        push_rect(0.0, 0.0, T, 1.0);
    }
    if !conn_u_pos {
        push_rect(1.0 - T, 0.0, 1.0, 1.0);
    }
    let trim_u0 = if !conn_u_neg { T } else { 0.0 };
    let trim_u1 = if !conn_u_pos { 1.0 - T } else { 1.0 };
    if !conn_v_neg && trim_u1 > trim_u0 {
        push_rect(trim_u0, 0.0, trim_u1, T);
    }
    if !conn_v_pos && trim_u1 > trim_u0 {
        push_rect(trim_u0, 1.0 - T, trim_u1, 1.0);
    }

    if conn_u_neg && conn_v_neg && !is_connected(-1, -1) {
        push_rect(0.0, 0.0, T, T);
    }
    if conn_u_pos && conn_v_neg && !is_connected(1, -1) {
        push_rect(1.0 - T, 0.0, 1.0, T);
    }
    if conn_u_neg && conn_v_pos && !is_connected(-1, 1) {
        push_rect(0.0, 1.0 - T, T, 1.0);
    }
    if conn_u_pos && conn_v_pos && !is_connected(1, 1) {
        push_rect(1.0 - T, 1.0 - T, 1.0, 1.0);
    }
}

#[inline]
pub(crate) fn shaded_color(meta: &BlockMeta, face: Face, light: u8, alpha: u8) -> [u8; 4] {
    let dir_shade = match face {
        Face::Up => 1.0,
        Face::North | Face::South => 0.80,
        Face::East | Face::West => 0.68,
        Face::Down => 0.50,
    };
    let light_scale = (light.clamp(4, 15) as f32) / 15.0;
    let tint = if should_tint_face(meta, face) {
        meta.tint.rgb_multiplier()
    } else {
        [1.0, 1.0, 1.0]
    };
    let f = dir_shade * light_scale;
    [
        (tint[0] * f * 255.0).clamp(0.0, 255.0) as u8,
        (tint[1] * f * 255.0).clamp(0.0, 255.0) as u8,
        (tint[2] * f * 255.0).clamp(0.0, 255.0) as u8,
        alpha,
    ]
}

#[inline]
pub(crate) fn unit_face_corners(face: Face, min: [f32; 3], max: [f32; 3]) -> [[f32; 3]; 4] {
    let [x0, y0, z0] = min;
    let [x1, y1, z1] = max;
    // CCW winding viewed from outside face, matching UV [TL, TR, BR, BL]
    match face {
        Face::East => [[x1, y1, z1], [x1, y1, z0], [x1, y0, z0], [x1, y0, z1]],
        Face::West => [[x0, y1, z0], [x0, y1, z1], [x0, y0, z1], [x0, y0, z0]],
        Face::Up => [[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]],
        Face::Down => [[x0, y0, z1], [x1, y0, z1], [x1, y0, z0], [x0, y0, z0]],
        Face::South => [[x0, y1, z1], [x1, y1, z1], [x1, y0, z1], [x0, y0, z1]],
        Face::North => [[x1, y1, z0], [x0, y1, z0], [x0, y0, z0], [x1, y0, z0]],
    }
}

/// Compact 1-bit-per-voxel 3D occupancy grid for an 8x8-chunk LOD tile.
/// Enables instant, zero-disk-I/O 3D raycasting up to 128+ chunks away.
#[derive(Debug, Clone)]
pub struct LodTileOccupancy {
    pub rx8: i32,
    pub rz8: i32,
    pub step: u8,
    pub min_y: i32,
    pub xz_cells: usize,
    pub y_cells: usize,
    bits: Vec<u64>,
}

impl LodTileOccupancy {
    pub fn new_empty(rx8: i32, rz8: i32, step: u8, min_y: i32, y_cells: usize) -> Self {
        let step = if step <= 2 { 2u8 } else { 4u8 };
        let xz_cells = 128 / (step as usize);
        let total_bits = y_cells * xz_cells * xz_cells;
        Self {
            rx8,
            rz8,
            step,
            min_y,
            xz_cells,
            y_cells,
            bits: vec![0u64; total_bits.div_ceil(64)],
        }
    }

    #[inline]
    pub(crate) fn set_bit(&mut self, cx: usize, cy: usize, cz: usize) {
        let idx = (cy * self.xz_cells + cz) * self.xz_cells + cx;
        let word = idx >> 6;
        if let Some(slot) = self.bits.get_mut(word) {
            *slot |= 1u64 << (idx & 63);
        }
    }

    #[inline]
    pub fn is_occupied(&self, cx: usize, cy: usize, cz: usize) -> bool {
        if cx >= self.xz_cells || cz >= self.xz_cells || cy >= self.y_cells {
            return false;
        }
        let idx = (cy * self.xz_cells + cz) * self.xz_cells + cx;
        let word = idx >> 6;
        self.bits
            .get(word)
            .is_some_and(|&w| ((w >> (idx & 63)) & 1) != 0)
    }

    #[inline]
    pub fn is_world_occupied(&self, wx: i32, wy: i32, wz: i32) -> bool {
        let rx = wx - self.rx8 * 128;
        let rz = wz - self.rz8 * 128;
        let ry = wy - self.min_y;
        let s = self.step as i32;
        if !(0..128).contains(&rx) || !(0..128).contains(&rz) || ry < 0 {
            return false;
        }
        let cy = (ry / s) as usize;
        if cy >= self.y_cells {
            return false;
        }
        self.is_occupied((rx / s) as usize, cy, (rz / s) as usize)
    }

    pub fn top_occupied_world_y(&self, wx: i32, wz: i32) -> Option<i32> {
        let rx = wx - self.rx8 * 128;
        let rz = wz - self.rz8 * 128;
        let s = self.step as i32;
        if !(0..128).contains(&rx) || !(0..128).contains(&rz) || self.y_cells == 0 {
            return None;
        }
        let cx = (rx / s) as usize;
        let cz = (rz / s) as usize;
        for cy in (0..self.y_cells).rev() {
            if self.is_occupied(cx, cy, cz) {
                return Some(self.min_y + (cy as i32) * s + s - 1);
            }
        }
        None
    }
}

/// True 3D 6-face greedy-meshed LOD builder for an 8x8-chunk super-region (`128x256x128` blocks).
///
/// - `step`: `2` (LOD 1 mid-range, `64xHx64` grid) or `4` (LOD 2 far horizon, `32xHx32` grid).
/// - Emits all 6 exposed faces (`Up`, `Down`, `East`, `West`, `South`, `North`) so floating blocks
///   stay floating, overhangs/caves stay open, and bedrock/stone undersides & chunk edges remain solid.
/// - Samples exact per-face colors from `palette` (`TextureAtlas` avg RGB * tint).
pub fn mesh_lod_voxel_tile(
    rx8: i32,
    rz8: i32,
    chunks: &[LodChunkVoxels],
    step: u8,
    palette: &LodColorTable,
    min_y: i32,
    reg: &BlockRegistry,
) -> (SectionMeshData, LodTileOccupancy) {
    let _prof = mcedit_core::profiler::scope(mcedit_core::profiler::Stage::LodVoxelMesh);
    let step = if step <= 2 { 2u8 } else { 4u8 };
    let s = step as usize;
    let chunk_xz = 16 / s;
    let grid_xz = 128 / s;

    let max_y_cells = chunks.iter().map(|c| c.populated_y_cells).max().unwrap_or(0);
    let mut occ = LodTileOccupancy::new_empty(rx8, rz8, step, min_y, max_y_cells);
    let mut out = SectionMeshData::default();
    if max_y_cells == 0 || chunks.is_empty() {
        return (out, occ);
    }

    let mut grid = vec![BlockStateId::AIR; max_y_cells * grid_xz * grid_xz];
    let origin_cx = rx8 * 8;
    let origin_cz = rz8 * 8;

    for chunk in chunks {
        let rel_cx = chunk.pos.cx() - origin_cx;
        let rel_cz = chunk.pos.cz() - origin_cz;
        if !(0..8).contains(&rel_cx) || !(0..8).contains(&rel_cz) || chunk.xz_cells != chunk_xz {
            continue;
        }
        let gx_base = (rel_cx as usize) * chunk_xz;
        let gz_base = (rel_cz as usize) * chunk_xz;
        let cy_limit = chunk.populated_y_cells.min(max_y_cells);
        for cy in 0..cy_limit {
            for cz in 0..chunk_xz {
                let gz = gz_base + cz;
                let dst_row = (cy * grid_xz + gz) * grid_xz + gx_base;
                let src_row = (cy * chunk_xz + cz) * chunk_xz;
                for cx in 0..chunk_xz {
                    let b = chunk.cells[src_row + cx];
                    if b != BlockStateId::AIR {
                        grid[dst_row + cx] = b;
                        occ.set_bit(gx_base + cx, cy, gz);
                    }
                }
            }
        }
    }

    let quantize = step >= 4;
    let get_cell = |gx: isize, cy: isize, gz: isize| -> BlockStateId {
        if gx < 0
            || gx >= grid_xz as isize
            || gz < 0
            || gz >= grid_xz as isize
            || cy < 0
            || cy >= max_y_cells as isize
        {
            BlockStateId::AIR
        } else {
            grid[((cy as usize) * grid_xz + (gz as usize)) * grid_xz + (gx as usize)]
        }
    };

    emit_lod_voxel_faces(
        grid_xz,
        max_y_cells,
        [(rx8 * 128) as f32, min_y as f32, (rz8 * 128) as f32],
        s as f32,
        &mut out,
        |gx, cy, gz, dx, dy, dz, face, shade| {
            let id = grid[(cy * grid_xz + gz) * grid_xz + gx];
            if id == BlockStateId::AIR {
                return None;
            }
            let vis = palette.get_with_reg(id, reg);
            let nb = get_cell(gx as isize + dx, cy as isize + dy, gz as isize + dz);
            if nb != BlockStateId::AIR {
                let nvis = palette.get_with_reg(nb, reg);
                if vis.is_opaque && nvis.is_opaque {
                    return None;
                }
                if !vis.is_opaque && (nvis.is_opaque || nb == id) {
                    return None;
                }
            }
            let mut col = scale_rgb(vis.face_colors[face.index()], shade);
            if quantize {
                col[0] &= 0xF8;
                col[1] &= 0xF8;
                col[2] &= 0xF8;
            }
            Some((col, vis.is_translucent))
        },
    );

    (out, occ)
}

/// Shared 6-face 2D greedy-meshing sweep for LOD 1/2 voxel tiles (normal and compare modes).
/// Reuses a single side-face mask buffer across East/West and South/North passes.
pub(crate) fn emit_lod_voxel_faces<F>(
    grid_xz: usize,
    max_y_cells: usize,
    origin: [f32; 3],
    cell: f32,
    out: &mut SectionMeshData,
    mut face_entry: F,
) where
    F: FnMut(usize, usize, usize, isize, isize, isize, Face, f32) -> Option<([u8; 4], bool)>,
{
    let [base_wx, base_wy, base_wz] = origin;

    // 1. Up (+Y) and Down (-Y): slice along cy, 2D greedy merge over (gx, gz)
    let mut mask_xz: Vec<Option<([u8; 4], bool)>> = vec![None; grid_xz * grid_xz];
    for (face, dy, shade) in [(Face::Up, 1isize, 1.0f32), (Face::Down, -1isize, 0.50f32)] {
        for cy in 0..max_y_cells {
            let mut any = false;
            for gz in 0..grid_xz {
                let row_mask = gz * grid_xz;
                for gx in 0..grid_xz {
                    let entry = face_entry(gx, cy, gz, 0, dy, 0, face, shade);
                    if entry.is_some() {
                        any = true;
                    }
                    mask_xz[row_mask + gx] = entry;
                }
            }
            if !any {
                continue;
            }
            greedy_merge_2d(&mut mask_xz, grid_xz, grid_xz, |u0, v0, w, h, (col, is_trans)| {
                let x0 = base_wx + (u0 as f32) * cell;
                let x1 = base_wx + ((u0 + w) as f32) * cell;
                let z0 = base_wz + (v0 as f32) * cell;
                let z1 = base_wz + ((v0 + h) as f32) * cell;
                let y0 = base_wy + (cy as f32) * cell;
                let y1 = y0 + cell;
                let bucket = if is_trans { &mut out.translucent } else { &mut out.opaque };
                bucket.push_quad(
                    unit_face_corners(face, [x0, y0, z0], [x1, y1, z1]),
                    [0.0; 4],
                    col,
                );
            });
        }
    }

    // 2. East/West and South/North share a single `(grid_xz * max_y_cells)` side mask buffer
    let mut mask_side: Vec<Option<([u8; 4], bool)>> = vec![None; grid_xz * max_y_cells];
    for (face, dx, shade, nudge) in [
        (Face::East, 1isize, 0.68f32, [-0.05f32, 0.0f32]),
        (Face::West, -1isize, 0.68f32, [0.05f32, 0.0f32]),
    ] {
        for gx in 0..grid_xz {
            let mut any = false;
            for cy in 0..max_y_cells {
                let row_mask = cy * grid_xz;
                for gz in 0..grid_xz {
                    let entry = face_entry(gx, cy, gz, dx, 0, 0, face, shade);
                    if entry.is_some() {
                        any = true;
                    }
                    mask_side[row_mask + gz] = entry;
                }
            }
            if !any {
                continue;
            }
            greedy_merge_2d(&mut mask_side, grid_xz, max_y_cells, |u0, v0, w, h, (col, is_trans)| {
                let x0 = base_wx + (gx as f32) * cell;
                let x1 = x0 + cell;
                let z0 = base_wz + (u0 as f32) * cell;
                let z1 = base_wz + ((u0 + w) as f32) * cell;
                let y0 = base_wy + (v0 as f32) * cell;
                let y1 = base_wy + ((v0 + h) as f32) * cell;
                let bucket = if is_trans { &mut out.translucent } else { &mut out.opaque };
                bucket.push_quad(
                    unit_face_corners(face, [x0, y0, z0], [x1, y1, z1]),
                    [nudge[0], nudge[1], nudge[0], nudge[1]],
                    col,
                );
            });
        }
    }

    for (face, dz, shade, nudge) in [
        (Face::South, 1isize, 0.80f32, [0.0f32, -0.05f32]),
        (Face::North, -1isize, 0.80f32, [0.0f32, 0.05f32]),
    ] {
        for gz in 0..grid_xz {
            let mut any = false;
            for cy in 0..max_y_cells {
                let row_mask = cy * grid_xz;
                for gx in 0..grid_xz {
                    let entry = face_entry(gx, cy, gz, 0, 0, dz, face, shade);
                    if entry.is_some() {
                        any = true;
                    }
                    mask_side[row_mask + gx] = entry;
                }
            }
            if !any {
                continue;
            }
            greedy_merge_2d(&mut mask_side, grid_xz, max_y_cells, |u0, v0, w, h, (col, is_trans)| {
                let x0 = base_wx + (u0 as f32) * cell;
                let x1 = base_wx + ((u0 + w) as f32) * cell;
                let y0 = base_wy + (v0 as f32) * cell;
                let y1 = base_wy + ((v0 + h) as f32) * cell;
                let z0 = base_wz + (gz as f32) * cell;
                let z1 = z0 + cell;
                let bucket = if is_trans { &mut out.translucent } else { &mut out.opaque };
                bucket.push_quad(
                    unit_face_corners(face, [x0, y0, z0], [x1, y1, z1]),
                    [nudge[0], nudge[1], nudge[0], nudge[1]],
                    col,
                );
            });
        }
    }
}

pub(crate) fn greedy_merge_2d<T, F>(
    mask: &mut [Option<T>],
    u_len: usize,
    v_len: usize,
    mut emit: F,
) where
    T: Copy + PartialEq,
    F: FnMut(usize, usize, usize, usize, T),
{
    for v in 0..v_len {
        let mut u = 0usize;
        while u < u_len {
            let idx = v * u_len + u;
            let Some(val) = mask[idx] else {
                u += 1;
                continue;
            };
            let mut w = 1usize;
            while u + w < u_len && mask[v * u_len + u + w] == Some(val) {
                w += 1;
            }
            let mut h = 1usize;
            'rows: while v + h < v_len {
                let row = (v + h) * u_len + u;
                for du in 0..w {
                    if mask[row + du] != Some(val) {
                        break 'rows;
                    }
                }
                h += 1;
            }
            for dv in 0..h {
                let row = (v + dv) * u_len + u;
                for du in 0..w {
                    mask[row + du] = None;
                }
            }
            emit(u, v, w, h, val);
            u += w;
        }
    }
}

/// Builds a greedy-merged flat elevation-shaded overhead mesh for 2D Chunk View (`8x8` chunks)
/// using exact `LodColorTable` atlas top-face colors.
#[allow(clippy::too_many_arguments)]
pub fn mesh_lod_overhead_tile(
    rx8: i32,
    rz8: i32,
    surfaces: &[LodChunkSurface],
    step: usize,
    palette: &LodColorTable,
    min_y: i32,
    max_y: i32,
    reg: &BlockRegistry,
) -> SectionMeshData {
    let _prof = mcedit_core::profiler::scope(mcedit_core::profiler::Stage::LodSurfaceMesh);
    let mut out = SectionMeshData::default();
    if surfaces.is_empty() {
        return out;
    }

    let step = match step {
        1 => 1usize,
        2 => 2usize,
        _ => 4usize,
    };
    let grid_n = 128 / step;
    let sub_n = 16 / step;
    let mut cells: Vec<Option<(i32, [u8; 4])>> = vec![None; grid_n * grid_n];

    let origin_cx = rx8 * 8;
    let origin_cz = rz8 * 8;

    for surf in surfaces {
        let rel_cx = surf.pos.cx() - origin_cx;
        let rel_cz = surf.pos.cz() - origin_cz;
        if !(0..8).contains(&rel_cx) || !(0..8).contains(&rel_cz) {
            continue;
        }
        let gx_base = (rel_cx as usize) * sub_n;
        let gz_base = (rel_cz as usize) * sub_n;

        if step == 1 {
            for lz in 0..16 {
                let dst_row = (gz_base + lz) * grid_n + gx_base;
                let src_row = lz << 4;
                for lx in 0..16 {
                    let h = surf.heights[src_row + lx];
                    if h != i32::MIN {
                        let b = surf.blocks[src_row + lx];
                        let col = if b != BlockStateId::AIR {
                            let c = palette.get_with_reg(b, reg).face_colors[Face::Up.index()];
                            [c[0], c[1], c[2], 255]
                        } else {
                            surf.colors[src_row + lx]
                        };
                        cells[dst_row + lx] = Some((h, col));
                    }
                }
            }
        } else {
            for sz in 0..sub_n {
                for sx in 0..sub_n {
                    let mut best_h = i32::MIN;
                    for dz in 0..step {
                        let lz = sz * step + dz;
                        for dx in 0..step {
                            let lx = sx * step + dx;
                            let h = surf.heights[(lz << 4) | lx];
                            if h > best_h {
                                best_h = h;
                            }
                        }
                    }
                    if best_h == i32::MIN {
                        continue;
                    }
                    let mut r_sum = 0u32;
                    let mut g_sum = 0u32;
                    let mut b_sum = 0u32;
                    let mut cnt = 0u32;
                    for dz in 0..step {
                        let lz = sz * step + dz;
                        for dx in 0..step {
                            let lx = sx * step + dx;
                            let idx = (lz << 4) | lx;
                            if surf.heights[idx] >= best_h.saturating_sub(2) {
                                let b = surf.blocks[idx];
                                let c = if b != BlockStateId::AIR {
                                    palette.get_with_reg(b, reg).face_colors[Face::Up.index()]
                                } else {
                                    surf.colors[idx]
                                };
                                r_sum += c[0] as u32;
                                g_sum += c[1] as u32;
                                b_sum += c[2] as u32;
                                cnt += 1;
                            }
                        }
                    }
                    let gidx = (gz_base + sz) * grid_n + (gx_base + sx);
                    let denom = cnt.max(1);
                    let col = [
                        ((r_sum / denom) as u8) & 0xF8,
                        ((g_sum / denom) as u8) & 0xF8,
                        ((b_sum / denom) as u8) & 0xF8,
                        255,
                    ];
                    cells[gidx] = Some((best_h, col));
                }
            }
        }
    }

    let base_wx = (rx8 * 128) as f32;
    let base_wz = (rz8 * 128) as f32;
    let cell = step as f32;
    let total_h = (max_y - min_y).max(1) as f32;

    greedy_merge_2d(&mut cells, grid_n, grid_n, |gx, gz, w, d, (h, c)| {
        let shade = 0.55 + ((h - min_y) as f32 / total_h).clamp(0.0, 1.0) * 0.45;
        let top_col = scale_rgb(c, shade);
        let x0 = base_wx + (gx as f32) * cell;
        let x1 = base_wx + ((gx + w) as f32) * cell;
        let z0 = base_wz + (gz as f32) * cell;
        let z1 = base_wz + ((gz + d) as f32) * cell;
        let y1 = (h + 1) as f32;
        out.opaque.push_quad(
            unit_face_corners(Face::Up, [x0, y1 - 1.0, z0], [x1, y1, z1]),
            [0.0; 4],
            top_col,
        );
    });

    out
}

#[inline]
pub(crate) fn scale_rgb(c: [u8; 4], factor: f32) -> [u8; 4] {
    [
        (c[0] as f32 * factor).clamp(0.0, 255.0) as u8,
        (c[1] as f32 * factor).clamp(0.0, 255.0) as u8,
        (c[2] as f32 * factor).clamp(0.0, 255.0) as u8,
        c[3],
    ]
}

/// Builds a translucent 3D ghost mesh for Clone / Import / Brush previews.
pub fn mesh_volume_preview(
    vol: &SchematicVolume,
    reg: &BlockRegistry,
    alpha: u8,
) -> SectionMeshData {
    let mut out = SectionMeshData::default();
    let w = vol.size.x;
    let h = vol.size.y;
    let l = vol.size.z;

    for y in 0..h {
        for z in 0..l {
            for x in 0..w {
                let id = vol.get_block(x, y, z);
                if id == BlockStateId::AIR {
                    continue;
                }
                let meta = reg.get_meta(id);
                if meta.is_air {
                    continue;
                }
                let bx = x as f32;
                let by = y as f32;
                let bz = z as f32;
                for face in Face::ALL {
                    let n = face.normal();
                    let nx = x as i32 + n.x;
                    let ny = y as i32 + n.y;
                    let nz = z as i32 + n.z;
                    if nx >= 0
                        && nx < w as i32
                        && ny >= 0
                        && ny < h as i32
                        && nz >= 0
                        && nz < l as i32
                    {
                        let nb = vol.get_block(nx as u32, ny as u32, nz as u32);
                        if nb != BlockStateId::AIR && reg.get_meta(nb).is_full_opaque_cube {
                            continue;
                        }
                    }
                    let color = shaded_color(meta, face, 15, alpha);
                    let uv = TextureAtlas::tile_uv(meta.face_tiles[face.index()]);
                    out.translucent.push_quad(
                        unit_face_corners(face, [bx, by, bz], [bx + 1.0, by + 1.0, bz + 1.0]),
                        uv,
                        color,
                    );
                }
            }
        }
    }

    out
}
