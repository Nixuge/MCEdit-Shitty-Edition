use crate::mesher::{MeshBucket, PackedCubeQuad, SectionMeshData};
use bytemuck::Pod;
use glam::Vec3;
use mcedit_core::ChunkPos;
use wgpu::util::DeviceExt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Lod0BatchKey {
    pub bx4: i32,
    pub bz4: i32,
}

impl Lod0BatchKey {
    #[inline]
    pub fn from_chunk(cp: ChunkPos) -> Self {
        Self {
            bx4: cp.cx().div_euclid(4),
            bz4: cp.cz().div_euclid(4),
        }
    }
}

/// Key for an 8x8-chunk distant LOD super-region tile.
/// - `lod == 1`: true 3D 2x2x2 greedy-meshed voxel LOD (mid-range)
/// - `lod == 2`: true 3D 4x4x4 greedy-meshed voxel LOD (far horizon up to 128 chunks)
/// - `lod == 3`: elevation-shaded flat top-down tile for 2D Chunk View
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LodRegionKey {
    pub rx8: i32,
    pub rz8: i32,
    pub lod: u8,
}

/// Persistent grow-only GPU vertex buffer updated via `queue.write_buffer` to avoid
/// per-frame buffer allocation churn for dynamic overlays and 3D sign text.
#[derive(Default)]
pub(crate) struct DynamicVertexBuffer {
    buf: Option<wgpu::Buffer>,
    cap_bytes: usize,
    elem_count: u32,
}

impl DynamicVertexBuffer {
    pub fn upload<T: Pod>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        data: &[T],
        label: &str,
    ) {
        self.elem_count = data.len() as u32;
        if data.is_empty() {
            return;
        }
        let bytes = bytemuck::cast_slice(data);
        if bytes.len() > self.cap_bytes || self.buf.is_none() {
            let new_cap = bytes.len().max(256).next_power_of_two();
            self.buf = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: new_cap as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            self.cap_bytes = new_cap;
        }
        if let Some(buf) = &self.buf {
            queue.write_buffer(buf, 0, bytes);
        }
    }

    pub fn clear(&mut self) {
        self.elem_count = 0;
    }

    #[inline]
    pub fn buffer(&self) -> Option<(&wgpu::Buffer, u32)> {
        self.buf
            .as_ref()
            .filter(|_| self.elem_count > 0)
            .map(|b| (b, self.elem_count))
    }

    #[inline]
    pub fn is_non_empty(&self) -> bool {
        self.elem_count > 0 && self.buf.is_some()
    }
}

pub(crate) struct GpuBucket {
    pub vbuf: wgpu::Buffer,
    pub index_count: u32,
    pub quad_count: usize,
    pub bytes: usize,
}

impl GpuBucket {
    pub fn from_bucket(device: &wgpu::Device, bucket: &MeshBucket, label: &str) -> Option<Self> {
        if bucket.is_empty() {
            return None;
        }
        let vbuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: bytemuck::cast_slice(&bucket.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        Some(Self {
            vbuf,
            index_count: bucket.index_count(),
            quad_count: bucket.quad_count(),
            bytes: bucket.byte_size(),
        })
    }
}

pub(crate) struct GpuPackedBucket {
    pub bind_group: wgpu::BindGroup,
    /// Per-face `(start_index, end_index)` ranges in `shared_quad_ibuf` for directional culling:
    /// `[East=0, West=1, Up=2, Down=3, South=4, North=5]`.
    pub face_ranges: [(u32, u32); 6],
    pub quad_count: usize,
    pub bytes: usize,
}

impl GpuPackedBucket {
    pub fn from_quads(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        origin_xz: [f32; 2],
        quads: &[PackedCubeQuad],
        label: &str,
    ) -> Option<Self> {
        Self::from_slices(device, layout, origin_xz, &[quads], label)
    }

    /// Counting-sorts packed quads directly from up to 16 chunk slices into a single
    /// GPU storage buffer — avoiding intermediate merged `Vec<PackedCubeQuad>` allocations.
    pub fn from_slices(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        origin_xz: [f32; 2],
        slices: &[&[PackedCubeQuad]],
        label: &str,
    ) -> Option<Self> {
        let mut counts = [0usize; 6];
        let mut total = 0usize;
        for &quads in slices {
            total += quads.len();
            for q in quads {
                let f = (q.face() as usize).min(5);
                counts[f] += 1;
            }
        }
        if total == 0 {
            return None;
        }
        let mut offsets = [0usize; 6];
        let mut face_ranges = [(0u32, 0u32); 6];
        let mut cur = 0usize;
        for f in 0..6 {
            offsets[f] = cur;
            face_ranges[f] = ((cur * 6) as u32, ((cur + counts[f]) * 6) as u32);
            cur += counts[f];
        }

        // Header: [origin_x: f32, origin_z: f32] (8 bytes) followed by face-grouped PackedCubeQuads
        let header = PackedCubeQuad {
            w0: origin_xz[0].to_bits(),
            w1: origin_xz[1].to_bits(),
        };
        let mut raw = vec![header; total + 1];
        let mut write_pos = offsets;
        for &quads in slices {
            for &q in quads {
                let f = (q.face() as usize).min(5);
                raw[1 + write_pos[f]] = q;
                write_pos[f] += 1;
            }
        }

        let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: bytemuck::cast_slice(&raw),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buf.as_entire_binding(),
            }],
        });
        Some(Self {
            bind_group,
            face_ranges,
            quad_count: total,
            bytes: std::mem::size_of_val(raw.as_slice()),
        })
    }
}

/// Computes a 6-bit mask of potentially visible face directions for a batch AABB relative to `cam`.
/// Bit 0=East (+X), 1=West (-X), 2=Up (+Y), 3=Down (-Y), 4=South (+Z), 5=North (-Z).
#[inline]
pub(crate) fn batch_visible_face_mask(cam: Vec3, aabb_min: Vec3, aabb_max: Vec3) -> u8 {
    let mut mask = 0u8;
    if cam.x >= aabb_min.x {
        mask |= 1 << 0;
    }
    if cam.x <= aabb_max.x {
        mask |= 1 << 1;
    }
    if cam.y >= aabb_min.y {
        mask |= 1 << 2;
    }
    if cam.y <= aabb_max.y {
        mask |= 1 << 3;
    }
    if cam.z >= aabb_min.z {
        mask |= 1 << 4;
    }
    if cam.z <= aabb_max.z {
        mask |= 1 << 5;
    }
    mask
}

/// Draws only the visible face directions of a `GpuPackedBucket`, coalescing contiguous ranges,
/// and returns exact `(draw_calls, index_count)`.
#[inline]
pub(crate) fn draw_packed_visible_faces<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    b: &'a GpuPackedBucket,
    face_mask: u8,
) -> (u64, u64) {
    let mut bound = false;
    let mut run_start = 0u32;
    let mut run_end = 0u32;
    let mut calls = 0u64;
    let mut indices = 0u64;
    for f in 0..6 {
        let (s, e) = b.face_ranges[f];
        if (face_mask & (1u8 << f)) != 0 && s < e {
            if run_start == run_end {
                run_start = s;
                run_end = e;
            } else if s == run_end {
                run_end = e;
            } else {
                if !bound {
                    pass.set_bind_group(1, &b.bind_group, &[]);
                    bound = true;
                }
                pass.draw_indexed(run_start..run_end, 0, 0..1);
                calls += 1;
                indices += (run_end - run_start) as u64;
                run_start = s;
                run_end = e;
            }
        }
    }
    if run_start < run_end {
        if !bound {
            pass.set_bind_group(1, &b.bind_group, &[]);
        }
        pass.draw_indexed(run_start..run_end, 0, 0..1);
        calls += 1;
        indices += (run_end - run_start) as u64;
    }
    (calls, indices)
}

pub(crate) fn create_shared_quad_ibuf(device: &wgpu::Device, quad_capacity: usize) -> wgpu::Buffer {
    let mut indices = Vec::with_capacity(quad_capacity * 6);
    for q in 0..quad_capacity as u32 {
        let base = q * 4;
        indices.extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);
    }
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("shared_quad_ibuf"),
        contents: bytemuck::cast_slice(&indices),
        usage: wgpu::BufferUsages::INDEX,
    })
}

fn mesh_y_bounds(data: &SectionMeshData) -> (f32, f32) {
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for bucket in [
        &data.opaque,
        &data.alpha_cutout,
        &data.translucent,
        &data.diff_red,
        &data.diff_gray_a,
        &data.diff_gray_b,
    ] {
        for v in &bucket.vertices {
            min_y = min_y.min(v.pos[1]);
            max_y = max_y.max(v.pos[1]);
        }
    }
    for quads in [
        &data.packed_opaque,
        &data.packed_cutout,
        &data.packed_translucent,
        &data.packed_diff_red,
        &data.packed_diff_gray_a,
        &data.packed_diff_gray_b,
    ] {
        for q in quads {
            let (qy0, qy1) = q.y_bounds();
            min_y = min_y.min(qy0);
            max_y = max_y.max(qy1);
        }
    }
    if min_y.is_finite() && max_y.is_finite() {
        (min_y, max_y)
    } else {
        (0.0, 256.0)
    }
}

fn mesh_xyz_bounds(
    data: &SectionMeshData,
    origin_x: f32,
    origin_z: f32,
    fallback_min: Vec3,
    fallback_max: Vec3,
) -> (Vec3, Vec3) {
    let mut min_v = Vec3::splat(f32::INFINITY);
    let mut max_v = Vec3::splat(f32::NEG_INFINITY);
    for bucket in [
        &data.opaque,
        &data.alpha_cutout,
        &data.translucent,
        &data.diff_red,
        &data.diff_gray_a,
        &data.diff_gray_b,
    ] {
        for v in &bucket.vertices {
            let p = Vec3::from_array(v.pos);
            min_v = min_v.min(p);
            max_v = max_v.max(p);
        }
    }
    for quads in [
        &data.packed_opaque,
        &data.packed_cutout,
        &data.packed_translucent,
        &data.packed_diff_red,
        &data.packed_diff_gray_a,
        &data.packed_diff_gray_b,
    ] {
        for q in quads {
            let lx = (q.w0 & 0x3F) as f32;
            let lz = ((q.w0 >> 6) & 0x3F) as f32;
            let (qy0, qy1) = q.y_bounds();
            let du = (((q.w0 >> 24) & 0xF) + 1) as f32;
            let dv = (((q.w0 >> 28) & 0xF) + 1) as f32;
            let (sx, sz) = match q.face() {
                0 | 1 => (1.0, du),
                2 | 3 => (du, dv),
                _ => (du, 1.0),
            };
            let p0 = Vec3::new(origin_x + lx, qy0, origin_z + lz);
            let p1 = Vec3::new(origin_x + lx + sx, qy1, origin_z + lz + sz);
            min_v = min_v.min(p0);
            max_v = max_v.max(p1);
        }
    }
    if min_v.is_finite() && max_v.is_finite() {
        (min_v, max_v.max(min_v + Vec3::ONE))
    } else {
        (fallback_min, fallback_max)
    }
}

pub(crate) struct GpuSectionMesh {
    pub aabb_min: Vec3,
    pub aabb_max: Vec3,
    pub opaque: Option<GpuBucket>,
    pub alpha_cutout: Option<GpuBucket>,
    pub translucent: Option<GpuBucket>,
    pub packed_opaque: Option<GpuPackedBucket>,
    pub packed_cutout: Option<GpuPackedBucket>,
    pub packed_translucent: Option<GpuPackedBucket>,
    pub packed_diff_red: Option<GpuPackedBucket>,
    pub packed_diff_gray_a: Option<GpuPackedBucket>,
    pub packed_diff_gray_b: Option<GpuPackedBucket>,
    pub diff_red: Option<GpuBucket>,
    pub diff_gray_a: Option<GpuBucket>,
    pub diff_gray_b: Option<GpuBucket>,
    pub total_bytes: usize,
}

impl GpuSectionMesh {
    pub fn max_quads(&self) -> usize {
        let mut m = 0usize;
        for b in [
            &self.opaque,
            &self.alpha_cutout,
            &self.translucent,
            &self.diff_red,
            &self.diff_gray_a,
            &self.diff_gray_b,
        ]
        .into_iter()
        .flatten()
        {
            m = m.max(b.quad_count);
        }
        for b in [
            &self.packed_opaque,
            &self.packed_cutout,
            &self.packed_translucent,
            &self.packed_diff_red,
            &self.packed_diff_gray_a,
            &self.packed_diff_gray_b,
        ]
        .into_iter()
        .flatten()
        {
            m = m.max(b.quad_count);
        }
        m
    }

    pub fn from_chunk(
        device: &wgpu::Device,
        packed_layout: &wgpu::BindGroupLayout,
        chunk: ChunkPos,
        data: &SectionMeshData,
    ) -> Self {
        let bkey = Lod0BatchKey::from_chunk(chunk);
        let origin_xz = [(bkey.bx4 * 64) as f32, (bkey.bz4 * 64) as f32];
        let (min_y, max_y) = mesh_y_bounds(data);
        let aabb_min = Vec3::new((chunk.cx() * 16) as f32, min_y, (chunk.cz() * 16) as f32);
        let aabb_max = Vec3::new(aabb_min.x + 16.0, max_y.max(min_y + 1.0), aabb_min.z + 16.0);
        let opaque = GpuBucket::from_bucket(device, &data.opaque, "section_opaque");
        let alpha_cutout = GpuBucket::from_bucket(device, &data.alpha_cutout, "section_cutout");
        let translucent = GpuBucket::from_bucket(device, &data.translucent, "section_trans");
        let packed_opaque = GpuPackedBucket::from_quads(
            device,
            packed_layout,
            origin_xz,
            &data.packed_opaque,
            "section_packed_opaque",
        );
        let packed_cutout = GpuPackedBucket::from_quads(
            device,
            packed_layout,
            origin_xz,
            &data.packed_cutout,
            "section_packed_cutout",
        );
        let packed_translucent = GpuPackedBucket::from_quads(
            device,
            packed_layout,
            origin_xz,
            &data.packed_translucent,
            "section_packed_trans",
        );
        let packed_diff_red = GpuPackedBucket::from_quads(
            device,
            packed_layout,
            origin_xz,
            &data.packed_diff_red,
            "section_packed_diff_red",
        );
        let packed_diff_gray_a = GpuPackedBucket::from_quads(
            device,
            packed_layout,
            origin_xz,
            &data.packed_diff_gray_a,
            "section_packed_diff_gray_a",
        );
        let packed_diff_gray_b = GpuPackedBucket::from_quads(
            device,
            packed_layout,
            origin_xz,
            &data.packed_diff_gray_b,
            "section_packed_diff_gray_b",
        );
        let diff_red = GpuBucket::from_bucket(device, &data.diff_red, "section_diff_red");
        let diff_gray_a = GpuBucket::from_bucket(device, &data.diff_gray_a, "section_diff_gray_a");
        let diff_gray_b = GpuBucket::from_bucket(device, &data.diff_gray_b, "section_diff_gray_b");
        let total_bytes = Self::sum_bytes(
            [
                &opaque,
                &alpha_cutout,
                &translucent,
                &diff_red,
                &diff_gray_a,
                &diff_gray_b,
            ],
            [
                &packed_opaque,
                &packed_cutout,
                &packed_translucent,
                &packed_diff_red,
                &packed_diff_gray_a,
                &packed_diff_gray_b,
            ],
        );
        Self {
            aabb_min,
            aabb_max,
            opaque,
            alpha_cutout,
            translucent,
            packed_opaque,
            packed_cutout,
            packed_translucent,
            packed_diff_red,
            packed_diff_gray_a,
            packed_diff_gray_b,
            diff_red,
            diff_gray_a,
            diff_gray_b,
            total_bytes,
        }
    }

    pub fn from_batch_sections(
        device: &wgpu::Device,
        packed_layout: &wgpu::BindGroupLayout,
        bkey: Lod0BatchKey,
        sections: &[&SectionMeshData],
    ) -> Self {
        let origin_xz = [(bkey.bx4 * 64) as f32, (bkey.bz4 * 64) as f32];
        let fb_min = Vec3::new(origin_xz[0], 0.0, origin_xz[1]);
        let fb_max = fb_min + Vec3::new(64.0, 256.0, 64.0);

        let mut min_v = Vec3::splat(f32::INFINITY);
        let mut max_v = Vec3::splat(f32::NEG_INFINITY);
        let (mut ov, mut cv, mut tv, mut drv, mut dgav, mut dgbv) = (0, 0, 0, 0, 0, 0);
        for &sec in sections {
            ov += sec.opaque.vertices.len();
            cv += sec.alpha_cutout.vertices.len();
            tv += sec.translucent.vertices.len();
            drv += sec.diff_red.vertices.len();
            dgav += sec.diff_gray_a.vertices.len();
            dgbv += sec.diff_gray_b.vertices.len();
            if !sec.is_empty() {
                let (smin, smax) = mesh_xyz_bounds(sec, origin_xz[0], origin_xz[1], fb_min, fb_max);
                min_v = min_v.min(smin);
                max_v = max_v.max(smax);
            }
        }
        let (aabb_min, aabb_max) = if min_v.is_finite() && max_v.is_finite() {
            (min_v, max_v.max(min_v + Vec3::ONE))
        } else {
            (fb_min, fb_max)
        };

        let mut merged_o = MeshBucket::default();
        let mut merged_c = MeshBucket::default();
        let mut merged_t = MeshBucket::default();
        let mut merged_dr = MeshBucket::default();
        let mut merged_dga = MeshBucket::default();
        let mut merged_dgb = MeshBucket::default();
        merged_o.vertices.reserve(ov);
        merged_c.vertices.reserve(cv);
        merged_t.vertices.reserve(tv);
        merged_dr.vertices.reserve(drv);
        merged_dga.vertices.reserve(dgav);
        merged_dgb.vertices.reserve(dgbv);

        let mut po_slices: Vec<&[PackedCubeQuad]> = Vec::with_capacity(sections.len());
        let mut pc_slices: Vec<&[PackedCubeQuad]> = Vec::with_capacity(sections.len());
        let mut pt_slices: Vec<&[PackedCubeQuad]> = Vec::with_capacity(sections.len());
        let mut pdr_slices: Vec<&[PackedCubeQuad]> = Vec::new();
        let mut pdga_slices: Vec<&[PackedCubeQuad]> = Vec::new();
        let mut pdgb_slices: Vec<&[PackedCubeQuad]> = Vec::new();
        for &sec in sections {
            merged_o.append(&sec.opaque);
            merged_c.append(&sec.alpha_cutout);
            merged_t.append(&sec.translucent);
            merged_dr.append(&sec.diff_red);
            merged_dga.append(&sec.diff_gray_a);
            merged_dgb.append(&sec.diff_gray_b);
            if !sec.packed_opaque.is_empty() {
                po_slices.push(&sec.packed_opaque);
            }
            if !sec.packed_cutout.is_empty() {
                pc_slices.push(&sec.packed_cutout);
            }
            if !sec.packed_translucent.is_empty() {
                pt_slices.push(&sec.packed_translucent);
            }
            if !sec.packed_diff_red.is_empty() {
                pdr_slices.push(&sec.packed_diff_red);
            }
            if !sec.packed_diff_gray_a.is_empty() {
                pdga_slices.push(&sec.packed_diff_gray_a);
            }
            if !sec.packed_diff_gray_b.is_empty() {
                pdgb_slices.push(&sec.packed_diff_gray_b);
            }
        }

        let opaque = GpuBucket::from_bucket(device, &merged_o, "batch4x4_opaque");
        let alpha_cutout = GpuBucket::from_bucket(device, &merged_c, "batch4x4_cutout");
        let translucent = GpuBucket::from_bucket(device, &merged_t, "batch4x4_trans");
        let diff_red = GpuBucket::from_bucket(device, &merged_dr, "batch4x4_diff_red");
        let diff_gray_a = GpuBucket::from_bucket(device, &merged_dga, "batch4x4_diff_gray_a");
        let diff_gray_b = GpuBucket::from_bucket(device, &merged_dgb, "batch4x4_diff_gray_b");
        let packed_opaque = GpuPackedBucket::from_slices(
            device,
            packed_layout,
            origin_xz,
            &po_slices,
            "batch4x4_packed_opaque",
        );
        let packed_cutout = GpuPackedBucket::from_slices(
            device,
            packed_layout,
            origin_xz,
            &pc_slices,
            "batch4x4_packed_cutout",
        );
        let packed_translucent = GpuPackedBucket::from_slices(
            device,
            packed_layout,
            origin_xz,
            &pt_slices,
            "batch4x4_packed_trans",
        );
        let packed_diff_red = GpuPackedBucket::from_slices(
            device,
            packed_layout,
            origin_xz,
            &pdr_slices,
            "batch4x4_packed_diff_red",
        );
        let packed_diff_gray_a = GpuPackedBucket::from_slices(
            device,
            packed_layout,
            origin_xz,
            &pdga_slices,
            "batch4x4_packed_diff_gray_a",
        );
        let packed_diff_gray_b = GpuPackedBucket::from_slices(
            device,
            packed_layout,
            origin_xz,
            &pdgb_slices,
            "batch4x4_packed_diff_gray_b",
        );
        let total_bytes = Self::sum_bytes(
            [
                &opaque,
                &alpha_cutout,
                &translucent,
                &diff_red,
                &diff_gray_a,
                &diff_gray_b,
            ],
            [
                &packed_opaque,
                &packed_cutout,
                &packed_translucent,
                &packed_diff_red,
                &packed_diff_gray_a,
                &packed_diff_gray_b,
            ],
        );

        Self {
            aabb_min,
            aabb_max,
            opaque,
            alpha_cutout,
            translucent,
            packed_opaque,
            packed_cutout,
            packed_translucent,
            packed_diff_red,
            packed_diff_gray_a,
            packed_diff_gray_b,
            diff_red,
            diff_gray_a,
            diff_gray_b,
            total_bytes,
        }
    }

    fn sum_bytes(buckets: [&Option<GpuBucket>; 6], packed: [&Option<GpuPackedBucket>; 6]) -> usize {
        buckets
            .into_iter()
            .flatten()
            .map(|b| b.bytes)
            .sum::<usize>()
            + packed
                .into_iter()
                .flatten()
                .map(|b| b.bytes)
                .sum::<usize>()
    }
}

pub(crate) struct GpuLodRegionMesh {
    pub aabb_min: Vec3,
    pub aabb_max: Vec3,
    pub opaque: Option<GpuBucket>,
    pub translucent: Option<GpuBucket>,
    pub total_bytes: usize,
    /// 64-bit mask of which chunks inside this 8x8 super-region contain geometry.
    /// Allows skipping the entire LOD draw call on the CPU when all present chunks are in LOD 0.
    pub present_mask: u64,
}

impl GpuLodRegionMesh {
    pub fn from_data(
        device: &wgpu::Device,
        key: LodRegionKey,
        data: &SectionMeshData,
    ) -> Option<Self> {
        let opaque = GpuBucket::from_bucket(device, &data.opaque, "lod_region_opaque");
        let translucent = GpuBucket::from_bucket(device, &data.translucent, "lod_region_trans");
        if opaque.is_none() && translucent.is_none() {
            return None;
        }
        let present_mask = compute_lod_present_mask(key, data);
        let (min_y, max_y) = mesh_y_bounds(data);
        let aabb_min = Vec3::new((key.rx8 * 128) as f32, min_y, (key.rz8 * 128) as f32);
        let aabb_max = Vec3::new(
            aabb_min.x + 128.0,
            max_y.max(min_y + 1.0),
            aabb_min.z + 128.0,
        );
        let total_bytes = opaque.as_ref().map_or(0, |b| b.bytes)
            + translucent.as_ref().map_or(0, |b| b.bytes);
        Some(Self {
            aabb_min,
            aabb_max,
            opaque,
            translucent,
            total_bytes,
            present_mask,
        })
    }

    pub fn max_quads(&self) -> usize {
        self.opaque
            .as_ref()
            .map_or(0, |b| b.quad_count)
            .max(self.translucent.as_ref().map_or(0, |b| b.quad_count))
    }
}

/// Computes the exact 64-bit chunk occupancy mask for an 8x8 LOD super-region from its quad spans.
/// Handles both single-chunk quads ending on chunk boundaries (`16.0`) and multi-chunk greedy quads
/// spanning 3+ chunks (e.g. oceans) without marking neighbors or missing middle chunks.
pub(crate) fn compute_lod_present_mask(key: LodRegionKey, data: &SectionMeshData) -> u64 {
    let mut present_mask = 0u64;
    let base_cx = key.rx8 * 8;
    let base_cz = key.rz8 * 8;
    for bucket in [&data.opaque, &data.translucent] {
        for quad in bucket.vertices.as_chunks::<4>().0 {
            let mut min_x = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            let mut min_z = f32::INFINITY;
            let mut max_z = f32::NEG_INFINITY;
            for v in quad {
                min_x = min_x.min(v.pos[0]);
                max_x = max_x.max(v.pos[0]);
                min_z = min_z.min(v.pos[2]);
                max_z = max_z.max(v.pos[2]);
            }
            let nudge_x = quad[0].uv[0];
            let nudge_z = quad[0].uv[1];
            let (x_lo, x_hi) = if max_x - min_x < 0.05 {
                (min_x + nudge_x, max_x + nudge_x)
            } else {
                (min_x + 0.01, max_x - 0.01)
            };
            let (z_lo, z_hi) = if max_z - min_z < 0.05 {
                (min_z + nudge_z, max_z + nudge_z)
            } else {
                (min_z + 0.01, max_z - 0.01)
            };
            let raw_cx0 = (x_lo / 16.0).floor() as i32 - base_cx;
            let raw_cx1 = (x_hi / 16.0).floor() as i32 - base_cx;
            let raw_cz0 = (z_lo / 16.0).floor() as i32 - base_cz;
            let raw_cz1 = (z_hi / 16.0).floor() as i32 - base_cz;
            if raw_cx1 < 0 || raw_cx0 > 7 || raw_cz1 < 0 || raw_cz0 > 7 {
                continue;
            }
            let cx0 = raw_cx0.clamp(0, 7);
            let cx1 = raw_cx1.clamp(0, 7);
            let cz0 = raw_cz0.clamp(0, 7);
            let cz1 = raw_cz1.clamp(0, 7);
            let row_bits = ((1u64 << (cx1 - cx0 + 1)) - 1) << (cx0 as u32);
            for cz in cz0..=cz1 {
                present_mask |= row_bits << ((cz * 8) as u32);
            }
        }
    }
    present_mask
}
