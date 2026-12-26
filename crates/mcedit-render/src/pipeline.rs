use crate::atlas::{ATLAS_SIZE, TextureAtlas};
use crate::backdrop_blur::BackdropBlur;
use crate::camera::{CameraController, ViewMode};
use crate::frustum::Frustum;
use crate::gpu_mesh::{
    DynamicVertexBuffer, GpuBucket, GpuLodRegionMesh, GpuPackedBucket, GpuSectionMesh,
    Lod0BatchKey, batch_visible_face_mask, create_shared_quad_ibuf, draw_packed_visible_faces,
};
use crate::mesher::{MeshBucket, SectionMeshData, TerrainVertex};
use crate::overlay::{OverlayMeshBuilder, OverlayVertex};
use ahash::AHashMap;
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use mcedit_core::ChunkPos;
use std::num::NonZeroU64;
use std::time::{Duration, Instant};
use wgpu::util::DeviceExt;

pub use crate::gpu_mesh::LodRegionKey;

/// Per-frame header of `CameraUniform` in `terrain.wgsl` (144 bytes).
/// Followed immediately in the uniform buffer by the 8 KB `lod0_mask` array, which is only
/// uploaded when dirty or when the camera crosses a chunk boundary.
#[repr(C)]
#[derive(Debug, Copy, Clone, Pod, Zeroable)]
struct CameraHeaderUniform {
    view_proj: [[f32; 4]; 4],
    diff_params: [f32; 4],
    sel_min: [f32; 4],
    sel_max: [f32; 4],
    sel_color: [f32; 4],
    lod0_origin: [i32; 4],
}

type Lod0MaskArray = [[[u32; 4]; 16]; 32];

const CAM_HEADER_BYTES: u64 = std::mem::size_of::<CameraHeaderUniform>() as u64;
const LOD0_MASK_BYTES: u64 = std::mem::size_of::<Lod0MaskArray>() as u64;
const CAM_UNIFORM_TOTAL_BYTES: u64 = CAM_HEADER_BYTES + LOD0_MASK_BYTES;
const _: () = assert!(CAM_HEADER_BYTES == 144);
const _: () = assert!(LOD0_MASK_BYTES == 8192);

struct TerrainPipelineDesc<'a> {
    fs_entry: &'a str,
    packed: bool,
    depth_write: bool,
    depth_compare: wgpu::CompareFunction,
    cull_mode: Option<wgpu::Face>,
    blend: Option<wgpu::BlendState>,
    write_mask: wgpu::ColorWrites,
    bias: wgpu::DepthBiasState,
}

impl<'a> TerrainPipelineDesc<'a> {
    fn standard(fs_entry: &'a str) -> Self {
        Self {
            fs_entry,
            packed: false,
            depth_write: true,
            depth_compare: wgpu::CompareFunction::Less,
            cull_mode: Some(wgpu::Face::Back),
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
            bias: wgpu::DepthBiasState::default(),
        }
    }

    fn packed(fs_entry: &'a str) -> Self {
        Self {
            packed: true,
            ..Self::standard(fs_entry)
        }
    }
}

pub struct WorldRenderer {
    opaque_pipeline: wgpu::RenderPipeline,
    cutout_pipeline: wgpu::RenderPipeline,
    packed_opaque_pipeline: wgpu::RenderPipeline,
    packed_cutout_pipeline: wgpu::RenderPipeline,
    packed_translucent_pipeline: wgpu::RenderPipeline,
    // Compare diff overlay pipelines
    packed_depth_only_pipeline: wgpu::RenderPipeline,
    depth_only_pipeline: wgpu::RenderPipeline,
    packed_diff_red_pipeline: wgpu::RenderPipeline,
    diff_red_pipeline: wgpu::RenderPipeline,
    packed_diff_gray_a_pipeline: wgpu::RenderPipeline,
    diff_gray_a_pipeline: wgpu::RenderPipeline,
    packed_diff_gray_b_pipeline: wgpu::RenderPipeline,
    diff_gray_b_pipeline: wgpu::RenderPipeline,
    lod_pipeline: wgpu::RenderPipeline,
    lod_translucent_pipeline: wgpu::RenderPipeline,
    translucent_pipeline: wgpu::RenderPipeline,
    sign_text_pipeline: wgpu::RenderPipeline,
    overlay_tri_pipeline: wgpu::RenderPipeline,
    overlay_line_pipeline: wgpu::RenderPipeline,

    terrain_bind_group: wgpu::BindGroup,
    preview_bind_group: wgpu::BindGroup,
    sign_font_bind_group: wgpu::BindGroup,
    terrain_bind_layout: wgpu::BindGroupLayout,
    cam_uniform_buf: wgpu::Buffer,
    preview_uniform_buf: wgpu::Buffer,

    packed_quad_bind_layout: wgpu::BindGroupLayout,

    shared_quad_ibuf: wgpu::Buffer,
    shared_quad_ibuf_quads: usize,

    overlay_bind_group: wgpu::BindGroup,
    ov_tri_buf: DynamicVertexBuffer,
    ov_line_buf: DynamicVertexBuffer,
    sign_text_buf: DynamicVertexBuffer,

    atlas_texture: wgpu::Texture,
    atlas_sampler: wgpu::Sampler,

    depth_view: wgpu::TextureView,
    depth_size: (u32, u32),
    backdrop_blur: BackdropBlur,

    cpu_sections: AHashMap<ChunkPos, SectionMeshData>,
    pending_lod0: AHashMap<ChunkPos, GpuSectionMesh>,
    lod0_batches: AHashMap<Lod0BatchKey, GpuSectionMesh>,
    dirty_batches: AHashMap<Lod0BatchKey, Instant>,
    lod0_region_masks: AHashMap<(i32, i32), u64>,
    cached_lod0_origin: [i32; 4],
    cached_lod0_mask: Box<Lod0MaskArray>,
    lod0_mask_dirty: bool,
    lod0_mask_gpu_dirty: bool,
    lod_regions: AHashMap<LodRegionKey, GpuLodRegionMesh>,
    last_cam_chunk: ChunkPos,
    evicted_lod0: Vec<ChunkPos>,
    evicted_lod_regions: Vec<LodRegionKey>,
    vram_bytes: usize,
    pub vram_limit_bytes: usize,

    grid_tri_buf: Option<(wgpu::Buffer, u32)>,
    grid_line_buf: Option<(wgpu::Buffer, u32)>,

    preview_mesh: Option<GpuSectionMesh>,
    pub preview_origin: Vec3,
    pub diff_params: [f32; 4],
    sel_min: [f32; 4],
    sel_max: [f32; 4],
    sel_color: [f32; 4],
}

impl WorldRenderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        surface_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        atlas: &TextureAtlas,
        vram_limit_mb: usize,
    ) -> Self {
        let terrain_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("terrain.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/terrain.wgsl").into()),
        });
        let overlay_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("overlay.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/overlay.wgsl").into()),
        });

        let cam_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("camera_uniform"),
            size: CAM_UNIFORM_TOTAL_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let preview_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("preview_cam_uniform"),
            size: CAM_UNIFORM_TOTAL_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let (atlas_texture, atlas_view) = create_atlas_texture(device, queue, atlas);
        let atlas_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("atlas_sampler"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let terrain_bind_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("terrain_bind_layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });

        let terrain_bind_group = Self::make_terrain_bind_group(
            device,
            &terrain_bind_layout,
            &cam_uniform_buf,
            &atlas_view,
            &atlas_sampler,
        );
        let preview_bind_group = Self::make_terrain_bind_group(
            device,
            &terrain_bind_layout,
            &preview_uniform_buf,
            &atlas_view,
            &atlas_sampler,
        );
        let (_sign_font_tex, sign_font_view) = create_sign_font_texture(device, queue);
        let sign_font_bind_group = Self::make_terrain_bind_group(
            device,
            &terrain_bind_layout,
            &cam_uniform_buf,
            &sign_font_view,
            &atlas_sampler,
        );

        let terrain_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("terrain_pipeline_layout"),
                bind_group_layouts: &[Some(&terrain_bind_layout)],
                immediate_size: 0,
            });

        let packed_quad_bind_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("packed_quad_bind_layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });
        let packed_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("packed_pipeline_layout"),
                bind_group_layouts: &[
                    Some(&terrain_bind_layout),
                    Some(&packed_quad_bind_layout),
                ],
                immediate_size: 0,
            });

        let terrain_vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<TerrainVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 20,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Unorm8x4,
                },
            ],
        };

        let make_tp = |desc: TerrainPipelineDesc<'_>| {
            let layout = if desc.packed {
                &packed_pipeline_layout
            } else {
                &terrain_pipeline_layout
            };
            make_terrain_pipeline(
                device,
                layout,
                &terrain_shader,
                surface_format,
                &terrain_vertex_layout,
                &desc,
            )
        };

        let opaque_pipeline = make_tp(TerrainPipelineDesc::standard("fs_opaque"));
        let cutout_pipeline = make_tp(TerrainPipelineDesc {
            cull_mode: None,
            ..TerrainPipelineDesc::standard("fs_cutout")
        });
        let packed_opaque_pipeline = make_tp(TerrainPipelineDesc::packed("fs_packed_opaque"));
        let packed_cutout_pipeline = make_tp(TerrainPipelineDesc::packed("fs_packed_cutout"));
        let packed_translucent_pipeline = make_tp(TerrainPipelineDesc {
            depth_write: false,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            ..TerrainPipelineDesc::packed("fs_packed_translucent")
        });
        let packed_depth_only_pipeline = make_tp(TerrainPipelineDesc {
            write_mask: wgpu::ColorWrites::empty(),
            ..TerrainPipelineDesc::packed("fs_packed_depth_only")
        });
        let depth_only_pipeline = make_tp(TerrainPipelineDesc {
            cull_mode: None,
            write_mask: wgpu::ColorWrites::empty(),
            ..TerrainPipelineDesc::standard("fs_depth_only")
        });
        let packed_diff_red_pipeline = make_tp(TerrainPipelineDesc::packed("fs_packed_diff_red"));
        let diff_red_pipeline = make_tp(TerrainPipelineDesc {
            cull_mode: None,
            ..TerrainPipelineDesc::standard("fs_diff_red")
        });
        let packed_diff_gray_a_pipeline = make_tp(TerrainPipelineDesc {
            depth_write: false,
            depth_compare: wgpu::CompareFunction::Equal,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            ..TerrainPipelineDesc::packed("fs_packed_diff_gray_a")
        });
        let diff_gray_a_pipeline = make_tp(TerrainPipelineDesc {
            depth_write: false,
            depth_compare: wgpu::CompareFunction::Equal,
            cull_mode: None,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            ..TerrainPipelineDesc::standard("fs_diff_gray_a")
        });
        let packed_diff_gray_b_pipeline = make_tp(TerrainPipelineDesc {
            depth_write: false,
            depth_compare: wgpu::CompareFunction::Equal,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            ..TerrainPipelineDesc::packed("fs_packed_diff_gray_b")
        });
        let diff_gray_b_pipeline = make_tp(TerrainPipelineDesc {
            depth_write: false,
            depth_compare: wgpu::CompareFunction::Equal,
            cull_mode: None,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            ..TerrainPipelineDesc::standard("fs_diff_gray_b")
        });
        let lod_pipeline = make_tp(TerrainPipelineDesc {
            bias: wgpu::DepthBiasState {
                constant: 2,
                slope_scale: 1.0,
                clamp: 0.0,
            },
            ..TerrainPipelineDesc::standard("fs_lod")
        });
        let lod_translucent_pipeline = make_tp(TerrainPipelineDesc {
            depth_write: false,
            cull_mode: None,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            bias: wgpu::DepthBiasState {
                constant: 1,
                slope_scale: 0.5,
                clamp: 0.0,
            },
            ..TerrainPipelineDesc::standard("fs_lod_translucent")
        });
        let translucent_pipeline = make_tp(TerrainPipelineDesc {
            depth_write: false,
            cull_mode: None,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            ..TerrainPipelineDesc::standard("fs_translucent")
        });
        let sign_text_pipeline = make_tp(TerrainPipelineDesc {
            depth_write: false,
            depth_compare: wgpu::CompareFunction::LessEqual,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            bias: wgpu::DepthBiasState {
                constant: -2,
                slope_scale: -1.0,
                clamp: 0.0,
            },
            ..TerrainPipelineDesc::standard("fs_sign_text")
        });

        let shared_quad_ibuf_quads = 65536usize;
        let shared_quad_ibuf = create_shared_quad_ibuf(device, shared_quad_ibuf_quads);

        // Overlays reuse the leading 64-byte `view_proj` mat4 of `cam_uniform_buf` directly.
        let overlay_bind_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("overlay_bind_layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(64),
                    },
                    count: None,
                }],
            });
        let overlay_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("overlay_bind_group"),
            layout: &overlay_bind_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &cam_uniform_buf,
                    offset: 0,
                    size: NonZeroU64::new(64),
                }),
            }],
        });
        let overlay_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("overlay_pipeline_layout"),
                bind_group_layouts: &[Some(&overlay_bind_layout)],
                immediate_size: 0,
            });
        let overlay_v_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<OverlayVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        };
        let overlay_tri_pipeline = make_overlay_pipeline(
            device,
            &overlay_pipeline_layout,
            &overlay_shader,
            surface_format,
            &overlay_v_layout,
            wgpu::PrimitiveTopology::TriangleList,
        );
        let overlay_line_pipeline = make_overlay_pipeline(
            device,
            &overlay_pipeline_layout,
            &overlay_shader,
            surface_format,
            &overlay_v_layout,
            wgpu::PrimitiveTopology::LineList,
        );

        let w = width.max(1);
        let h = height.max(1);
        let depth_view = create_depth_view(device, w, h);
        let backdrop_blur = BackdropBlur::new(device, surface_format, w, h);

        Self {
            opaque_pipeline,
            cutout_pipeline,
            packed_opaque_pipeline,
            packed_cutout_pipeline,
            packed_translucent_pipeline,
            packed_depth_only_pipeline,
            depth_only_pipeline,
            packed_diff_red_pipeline,
            diff_red_pipeline,
            packed_diff_gray_a_pipeline,
            diff_gray_a_pipeline,
            packed_diff_gray_b_pipeline,
            diff_gray_b_pipeline,
            lod_pipeline,
            lod_translucent_pipeline,
            translucent_pipeline,
            sign_text_pipeline,
            overlay_tri_pipeline,
            overlay_line_pipeline,
            terrain_bind_group,
            preview_bind_group,
            sign_font_bind_group,
            terrain_bind_layout,
            cam_uniform_buf,
            preview_uniform_buf,
            packed_quad_bind_layout,
            shared_quad_ibuf,
            shared_quad_ibuf_quads,
            overlay_bind_group,
            ov_tri_buf: DynamicVertexBuffer::default(),
            ov_line_buf: DynamicVertexBuffer::default(),
            sign_text_buf: DynamicVertexBuffer::default(),
            atlas_texture,
            atlas_sampler,
            depth_view,
            depth_size: (w, h),
            backdrop_blur,
            cpu_sections: AHashMap::new(),
            pending_lod0: AHashMap::new(),
            lod0_batches: AHashMap::new(),
            dirty_batches: AHashMap::new(),
            lod0_region_masks: AHashMap::new(),
            cached_lod0_origin: [0; 4],
            cached_lod0_mask: Box::new([[[0; 4]; 16]; 32]),
            lod0_mask_dirty: true,
            lod0_mask_gpu_dirty: true,
            lod_regions: AHashMap::new(),
            last_cam_chunk: ChunkPos::new(0, 0),
            evicted_lod0: Vec::new(),
            evicted_lod_regions: Vec::new(),
            vram_bytes: 0,
            vram_limit_bytes: vram_limit_mb.max(64) * 1024 * 1024,
            grid_tri_buf: None,
            grid_line_buf: None,
            preview_mesh: None,
            preview_origin: Vec3::ZERO,
            diff_params: [0.55, 0.85, 0.62, 0.0],
            sel_min: [0.0; 4],
            sel_max: [0.0; 4],
            sel_color: [0.99, 0.63, 0.01, 0.36],
        }
    }

    fn make_terrain_bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        cam_buf: &wgpu::Buffer,
        atlas_view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("terrain_bind_group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: cam_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        })
    }

    fn ensure_shared_quad_ibuf(&mut self, device: &wgpu::Device, required_quads: usize) {
        if required_quads > self.shared_quad_ibuf_quads {
            let new_cap = required_quads.next_power_of_two();
            self.shared_quad_ibuf = create_shared_quad_ibuf(device, new_cap);
            self.shared_quad_ibuf_quads = new_cap;
        }
    }

    /// Highlights all terrain block surfaces strictly inside `[min, max)` with the given accent color
    /// directly in the terrain shader (zero CPU re-meshing, pixel-exact even across greedy-merged quads).
    pub fn set_selection_highlight(
        &mut self,
        bounds: Option<(Vec3, Vec3)>,
        color_rgb: [f32; 3],
        strength: f32,
    ) {
        if let Some((mn, mx)) = bounds {
            self.sel_min = [mn.x, mn.y, mn.z, 1.0];
            self.sel_max = [mx.x, mx.y, mx.z, 0.0];
            self.sel_color = [color_rgb[0], color_rgb[1], color_rgb[2], strength];
        } else {
            self.sel_min = [0.0; 4];
            self.sel_max = [0.0; 4];
        }
    }

    pub fn set_sign_text_mesh(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bucket: Option<&MeshBucket>,
    ) {
        if let Some(b) = bucket
            && !b.is_empty()
        {
            self.ensure_shared_quad_ibuf(device, b.quad_count());
            self.sign_text_buf
                .upload(device, queue, &b.vertices, "sign_text_mesh");
        } else {
            self.sign_text_buf.clear();
        }
    }

    pub fn update_atlas(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, atlas: &TextureAtlas) {
        let (tex, view) = create_atlas_texture(device, queue, atlas);
        self.atlas_texture = tex;
        self.terrain_bind_group = Self::make_terrain_bind_group(
            device,
            &self.terrain_bind_layout,
            &self.cam_uniform_buf,
            &view,
            &self.atlas_sampler,
        );
        self.preview_bind_group = Self::make_terrain_bind_group(
            device,
            &self.terrain_bind_layout,
            &self.preview_uniform_buf,
            &view,
            &self.atlas_sampler,
        );
    }

    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if self.depth_size != (w, h) {
            self.depth_view = create_depth_view(device, w, h);
            self.backdrop_blur.resize(device, w, h);
            self.depth_size = (w, h);
        }
    }

    /// Applies a 2-pass quarter-resolution separable Gaussian backdrop blur to the
    /// physical pixel rectangle `rect_px = [x, y, width, height]` on `target_view`.
    pub fn apply_panel_backdrop_blur(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        surface_tex: &wgpu::Texture,
        target_view: &wgpu::TextureView,
        rect_px: [u32; 4],
    ) {
        self.backdrop_blur
            .apply(encoder, surface_tex, target_view, self.depth_size, rect_px);
    }

    pub fn upload_section(
        &mut self,
        device: &wgpu::Device,
        chunk: ChunkPos,
        data: SectionMeshData,
    ) {
        self.remove_chunk_lod0_only(chunk);
        if data.is_empty() {
            return;
        }
        // Upload a lightweight single-chunk GPU buffer immediately (~40 us) so the chunk appears
        // on screen right away, and coalesce the 4x4 super-batch merge so we only merge ONCE
        // when the 4x4 batch fills up or settles (eliminating 37-112 ms main-thread freezes!).
        let gpu_chunk =
            GpuSectionMesh::from_chunk(device, &self.packed_quad_bind_layout, chunk, &data);
        self.ensure_shared_quad_ibuf(device, gpu_chunk.max_quads());
        self.vram_bytes += gpu_chunk.total_bytes;
        if let Some(old) = self.pending_lod0.insert(chunk, gpu_chunk) {
            self.vram_bytes = self.vram_bytes.saturating_sub(old.total_bytes);
        }
        self.cpu_sections.insert(chunk, data);
        let rx8 = chunk.cx().div_euclid(8);
        let rz8 = chunk.cz().div_euclid(8);
        let lx = chunk.cx().rem_euclid(8) as u32;
        let lz = chunk.cz().rem_euclid(8) as u32;
        *self.lod0_region_masks.entry((rx8, rz8)).or_insert(0) |= 1u64 << (lz * 8 + lx);

        let bkey = Lod0BatchKey::from_chunk(chunk);
        let now = Instant::now();
        // Preserve any past immediate-flush timestamp set by `remove_chunk_lod0_only` so edited
        // chunks inside an existing 4x4 batch flush immediately instead of z-fighting for 180ms.
        self.dirty_batches
            .entry(bkey)
            .and_modify(|touched| {
                if now.saturating_duration_since(*touched) < Duration::from_millis(500) {
                    *touched = now;
                }
            })
            .or_insert(now);
        self.lod0_mask_dirty = true;
        self.enforce_vram_budget();
    }

    pub fn flush_dirty_batches(&mut self, device: &wgpu::Device) {
        if self.dirty_batches.is_empty() {
            return;
        }
        let now = Instant::now();
        let coalesce_delay = Duration::from_millis(180);

        // Select batches that are ready: either all 16 chunks in the 4x4 are loaded,
        // or the batch has settled for >= 180 ms since its last chunk arrival (or was invalidated).
        let ready: Vec<Lod0BatchKey> = self
            .dirty_batches
            .iter()
            .filter_map(|(&bkey, &touched_at)| {
                if now.duration_since(touched_at) >= coalesce_delay {
                    return Some(bkey);
                }
                let base_cx = bkey.bx4 * 4;
                let base_cz = bkey.bz4 * 4;
                let mut count = 0usize;
                for dz in 0..4 {
                    for dx in 0..4 {
                        if self
                            .cpu_sections
                            .contains_key(&ChunkPos::new(base_cx + dx, base_cz + dz))
                        {
                            count += 1;
                        }
                    }
                }
                (count == 16).then_some(bkey)
            })
            .collect();

        if ready.is_empty() {
            return;
        }

        let _prof = mcedit_core::profiler::scope(mcedit_core::profiler::Stage::BatchMerge);
        let budget = Duration::from_micros(2500);
        let mut rebuilt = 0u64;

        for bkey in ready {
            if rebuilt > 0 && now.elapsed() >= budget {
                break;
            }
            self.dirty_batches.remove(&bkey);
            rebuilt += 1;

            if let Some(old) = self.lod0_batches.remove(&bkey) {
                self.vram_bytes = self.vram_bytes.saturating_sub(old.total_bytes);
            }
            let base_cx = bkey.bx4 * 4;
            let base_cz = bkey.bz4 * 4;
            let mut batch_sections: Vec<&SectionMeshData> = Vec::with_capacity(16);
            for dz in 0..4 {
                for dx in 0..4 {
                    let cp = ChunkPos::new(base_cx + dx, base_cz + dz);
                    if let Some(old_p) = self.pending_lod0.remove(&cp) {
                        self.vram_bytes = self.vram_bytes.saturating_sub(old_p.total_bytes);
                    }
                    if let Some(sec_data) = self.cpu_sections.get(&cp)
                        && !sec_data.is_empty()
                    {
                        batch_sections.push(sec_data);
                    }
                }
            }
            if !batch_sections.is_empty() {
                let gpu_batch = GpuSectionMesh::from_batch_sections(
                    device,
                    &self.packed_quad_bind_layout,
                    bkey,
                    &batch_sections,
                );
                let batch_max_quads = gpu_batch.max_quads();
                self.vram_bytes += gpu_batch.total_bytes;
                self.lod0_batches.insert(bkey, gpu_batch);
                self.ensure_shared_quad_ibuf(device, batch_max_quads);
            }
        }
        mcedit_core::profiler::add(mcedit_core::profiler::Counter::BatchesRebuilt, rebuilt);
        self.enforce_vram_budget();
    }

    pub fn upload_lod_region(
        &mut self,
        device: &wgpu::Device,
        key: LodRegionKey,
        data: &SectionMeshData,
    ) {
        self.remove_lod_region(&key);
        let Some(mesh) = GpuLodRegionMesh::from_data(device, key, data) else {
            return;
        };
        self.ensure_shared_quad_ibuf(device, mesh.max_quads());
        self.vram_bytes += mesh.total_bytes;
        self.lod_regions.insert(key, mesh);
        self.enforce_vram_budget();
    }

    pub fn set_camera_chunk(&mut self, cam_cp: ChunkPos) {
        self.last_cam_chunk = cam_cp;
        if self.vram_bytes > self.vram_limit_bytes {
            self.enforce_vram_budget();
        }
    }

    pub fn take_evictions(&mut self) -> (Vec<ChunkPos>, Vec<LodRegionKey>) {
        (
            std::mem::take(&mut self.evicted_lod0),
            std::mem::take(&mut self.evicted_lod_regions),
        )
    }

    pub fn is_vram_near_limit(&self) -> bool {
        self.vram_bytes >= (self.vram_limit_bytes * 95) / 100
    }

    pub fn has_lod_regions(&self) -> bool {
        !self.lod_regions.is_empty()
    }

    pub fn furthest_lod_dist_sq(&self, is_2d: bool) -> Option<i64> {
        let cam_cx = self.last_cam_chunk.cx() as i64;
        let cam_cz = self.last_cam_chunk.cz() as i64;
        self.lod_regions
            .keys()
            .filter(|k| (k.lod == 3) == is_2d)
            .map(|k| {
                let dx = k.rx8 as i64 * 8 + 4 - cam_cx;
                let dz = k.rz8 as i64 * 8 + 4 - cam_cz;
                dx * dx + dz * dz
            })
            .max()
    }

    pub fn furthest_lod0_dist_sq(&self) -> Option<i64> {
        let cam_cx = self.last_cam_chunk.cx() as i64;
        let cam_cz = self.last_cam_chunk.cz() as i64;
        self.cpu_sections
            .keys()
            .map(|cp| {
                let dx = cp.cx() as i64 - cam_cx;
                let dz = cp.cz() as i64 - cam_cz;
                dx * dx + dz * dz
            })
            .max()
    }

    fn clear_lod0_region_bit(&mut self, pos: ChunkPos) {
        let rx8 = pos.cx().div_euclid(8);
        let rz8 = pos.cz().div_euclid(8);
        let lx = pos.cx().rem_euclid(8) as u32;
        let lz = pos.cz().rem_euclid(8) as u32;
        if let Some(mask) = self.lod0_region_masks.get_mut(&(rx8, rz8)) {
            *mask &= !(1u64 << (lz * 8 + lx));
            if *mask == 0 {
                self.lod0_region_masks.remove(&(rx8, rz8));
            }
        }
    }

    fn enforce_vram_budget(&mut self) {
        if self.vram_bytes <= self.vram_limit_bytes {
            return;
        }
        let cam_cx = self.last_cam_chunk.cx() as i64;
        let cam_cz = self.last_cam_chunk.cz() as i64;

        // 1. Evict furthest LOD super-regions first in O(N log N)
        if !self.lod_regions.is_empty() {
            let mut lod_order: Vec<(i64, LodRegionKey)> = self
                .lod_regions
                .keys()
                .map(|&k| {
                    let dx = k.rx8 as i64 * 8 + 4 - cam_cx;
                    let dz = k.rz8 as i64 * 8 + 4 - cam_cz;
                    (dx * dx + dz * dz, k)
                })
                .collect();
            lod_order.sort_unstable_by_key(|&(d, _)| d);
            while self.vram_bytes > self.vram_limit_bytes {
                let Some((_, evict)) = lod_order.pop() else {
                    break;
                };
                if let Some(m) = self.lod_regions.remove(&evict) {
                    self.vram_bytes = self.vram_bytes.saturating_sub(m.total_bytes);
                    self.evicted_lod_regions.push(evict);
                }
            }
        }

        // 2. Evict furthest pending single-chunk LOD 0 meshes (no batch rebuilds)
        if self.vram_bytes > self.vram_limit_bytes && !self.pending_lod0.is_empty() {
            let mut pending_order: Vec<(i64, ChunkPos)> = self
                .pending_lod0
                .keys()
                .map(|&cp| {
                    let dx = cp.cx() as i64 - cam_cx;
                    let dz = cp.cz() as i64 - cam_cz;
                    (dx * dx + dz * dz, cp)
                })
                .collect();
            pending_order.sort_unstable_by_key(|&(d, _)| d);
            while self.vram_bytes > self.vram_limit_bytes {
                let Some((_, cp)) = pending_order.pop() else {
                    break;
                };
                if let Some(m) = self.pending_lod0.remove(&cp) {
                    self.vram_bytes = self.vram_bytes.saturating_sub(m.total_bytes);
                }
                if self.cpu_sections.remove(&cp).is_some() {
                    self.clear_lod0_region_bit(cp);
                    self.lod0_mask_dirty = true;
                    self.evicted_lod0.push(cp);
                }
            }
        }

        // 3. Evict whole furthest 4x4 LOD 0 batches atomically so remaining chunks don't
        //    immediately re-merge and thrash right back over the VRAM limit.
        if self.vram_bytes > self.vram_limit_bytes && !self.lod0_batches.is_empty() {
            let mut batch_order: Vec<(i64, Lod0BatchKey)> = self
                .lod0_batches
                .keys()
                .map(|&bkey| {
                    let dx = bkey.bx4 as i64 * 4 + 2 - cam_cx;
                    let dz = bkey.bz4 as i64 * 4 + 2 - cam_cz;
                    (dx * dx + dz * dz, bkey)
                })
                .collect();
            batch_order.sort_unstable_by_key(|&(d, _)| d);
            while self.vram_bytes > self.vram_limit_bytes {
                let Some((_, bkey)) = batch_order.pop() else {
                    break;
                };
                if let Some(m) = self.lod0_batches.remove(&bkey) {
                    self.vram_bytes = self.vram_bytes.saturating_sub(m.total_bytes);
                }
                self.dirty_batches.remove(&bkey);
                let base_cx = bkey.bx4 * 4;
                let base_cz = bkey.bz4 * 4;
                for dz in 0..4 {
                    for dx in 0..4 {
                        let cp = ChunkPos::new(base_cx + dx, base_cz + dz);
                        if let Some(old_p) = self.pending_lod0.remove(&cp) {
                            self.vram_bytes = self.vram_bytes.saturating_sub(old_p.total_bytes);
                        }
                        if self.cpu_sections.remove(&cp).is_some() {
                            self.clear_lod0_region_bit(cp);
                            self.lod0_mask_dirty = true;
                            self.evicted_lod0.push(cp);
                        }
                    }
                }
            }
        }
    }

    pub fn remove_lod_region(&mut self, key: &LodRegionKey) {
        if let Some(old) = self.lod_regions.remove(key) {
            self.vram_bytes = self.vram_bytes.saturating_sub(old.total_bytes);
        }
    }

    pub fn remove_chunk_lod0_only(&mut self, pos: ChunkPos) {
        if let Some(old_p) = self.pending_lod0.remove(&pos) {
            self.vram_bytes = self.vram_bytes.saturating_sub(old_p.total_bytes);
        }
        if self.cpu_sections.remove(&pos).is_some() {
            self.clear_lod0_region_bit(pos);
            let bkey = Lod0BatchKey::from_chunk(pos);
            if self.lod0_batches.contains_key(&bkey) {
                self.dirty_batches
                    .insert(bkey, Instant::now() - Duration::from_secs(1));
            } else {
                self.dirty_batches.insert(bkey, Instant::now());
            }
            self.lod0_mask_dirty = true;
        }
    }

    pub fn invalidate_chunk(&mut self, pos: ChunkPos) {
        self.remove_chunk_lod0_only(pos);
        let rx8 = pos.cx().div_euclid(8);
        let rz8 = pos.cz().div_euclid(8);
        for lod in [1u8, 2u8, 3u8] {
            self.remove_lod_region(&LodRegionKey { rx8, rz8, lod });
        }
    }

    pub fn clear_all_meshes(&mut self) {
        self.cpu_sections.clear();
        self.pending_lod0.clear();
        self.lod0_batches.clear();
        self.dirty_batches.clear();
        self.lod0_region_masks.clear();
        self.lod0_mask_dirty = true;
        self.lod0_mask_gpu_dirty = true;
        self.lod_regions.clear();
        self.evicted_lod0.clear();
        self.evicted_lod_regions.clear();
        self.vram_bytes = 0;
        self.grid_tri_buf = None;
        self.grid_line_buf = None;
    }

    pub fn set_chunk_grid(&mut self, device: &wgpu::Device, grid: Option<&OverlayMeshBuilder>) {
        let Some(grid) = grid else {
            self.grid_tri_buf = None;
            self.grid_line_buf = None;
            return;
        };
        self.grid_tri_buf = if !grid.tri_verts.is_empty() {
            let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("static_chunk_grid_tris"),
                contents: bytemuck::cast_slice(&grid.tri_verts),
                usage: wgpu::BufferUsages::VERTEX,
            });
            Some((buf, grid.tri_verts.len() as u32))
        } else {
            None
        };
        self.grid_line_buf = if !grid.line_verts.is_empty() {
            let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("static_chunk_grid_lines"),
                contents: bytemuck::cast_slice(&grid.line_verts),
                usage: wgpu::BufferUsages::VERTEX,
            });
            Some((buf, grid.line_verts.len() as u32))
        } else {
            None
        };
    }

    pub fn set_preview_mesh(
        &mut self,
        device: &wgpu::Device,
        origin: Vec3,
        data: Option<&SectionMeshData>,
    ) {
        self.preview_origin = origin;
        self.preview_mesh = data.filter(|d| !d.is_empty()).map(|d| {
            GpuSectionMesh::from_chunk(
                device,
                &self.packed_quad_bind_layout,
                ChunkPos::new(0, 0),
                d,
            )
        });
        if let Some(pm) = &self.preview_mesh {
            let max_q = pm.max_quads();
            self.ensure_shared_quad_ibuf(device, max_q);
        }
    }

    /// Returns `(lod0_chunk_meshes, lod_region_meshes, total_vram_bytes)`.
    pub fn stats(&self) -> (usize, usize, usize) {
        (
            self.cpu_sections.len(),
            self.lod_regions.len(),
            self.vram_bytes,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        camera: &CameraController,
        viewport_size: (u32, u32),
        sky_color: [f32; 4],
        overlays: &OverlayMeshBuilder,
    ) {
        self.last_cam_chunk = ChunkPos::new(
            (camera.pos.x / 16.0).floor() as i32,
            (camera.pos.z / 16.0).floor() as i32,
        );

        let vp = camera.view_proj(viewport_size.0 as f32, viewport_size.1 as f32);
        let frustum = Frustum::from_view_proj(vp);
        let is_2d = camera.mode == ViewMode::Chunk2D;

        if is_2d || self.cpu_sections.is_empty() {
            self.cached_lod0_origin = [0i32; 4];
        } else {
            let origin_cx = self.last_cam_chunk.cx() - 128;
            let origin_cz = self.last_cam_chunk.cz() - 128;
            let desired_origin = [origin_cx, origin_cz, 1, 0];
            if self.lod0_mask_dirty || self.cached_lod0_origin != desired_origin {
                self.cached_lod0_origin = desired_origin;
                self.cached_lod0_mask.fill([[0u32; 4]; 16]);
                for cp in self.cpu_sections.keys() {
                    let rx = cp.cx() - origin_cx;
                    let rz = cp.cz() - origin_cz;
                    if (0..256).contains(&rx) && (0..256).contains(&rz) {
                        let bit = ((rz as u32) << 8) | (rx as u32);
                        let word_idx = (bit >> 5) as usize;
                        let vec_idx = word_idx >> 2;
                        let comp_idx = word_idx & 3;
                        let bit_idx = bit & 31;
                        self.cached_lod0_mask[vec_idx >> 4][vec_idx & 15][comp_idx] |=
                            1u32 << bit_idx;
                    }
                }
                self.lod0_mask_dirty = false;
                self.lod0_mask_gpu_dirty = true;
            }
        }

        // Write 144-byte camera header every frame; only upload the 8 KB lod0_mask when dirty.
        let cam_header = CameraHeaderUniform {
            view_proj: vp.to_cols_array_2d(),
            diff_params: self.diff_params,
            sel_min: self.sel_min,
            sel_max: self.sel_max,
            sel_color: self.sel_color,
            lod0_origin: self.cached_lod0_origin,
        };
        queue.write_buffer(&self.cam_uniform_buf, 0, bytemuck::bytes_of(&cam_header));
        if self.lod0_mask_gpu_dirty {
            queue.write_buffer(
                &self.cam_uniform_buf,
                CAM_HEADER_BYTES,
                bytemuck::bytes_of(&*self.cached_lod0_mask),
            );
            self.lod0_mask_gpu_dirty = false;
        }

        if self.preview_mesh.is_some() {
            let preview_vp = vp * Mat4::from_translation(self.preview_origin);
            let preview_header = CameraHeaderUniform {
                view_proj: preview_vp.to_cols_array_2d(),
                diff_params: self.diff_params,
                sel_min: [0.0; 4],
                sel_max: [0.0; 4],
                sel_color: [0.0; 4],
                lod0_origin: [0; 4],
            };
            queue.write_buffer(
                &self.preview_uniform_buf,
                0,
                bytemuck::bytes_of(&preview_header),
            );
        }

        self.ov_tri_buf
            .upload(device, queue, &overlays.tri_verts, "overlay_tris");
        self.ov_line_buf
            .upload(device, queue, &overlays.line_verts, "overlay_lines");

        let cam_pos = camera.pos;
        let mut visible_sections: Vec<(&GpuSectionMesh, f32, u8)> = if !is_2d {
            self.lod0_batches
                .values()
                .chain(self.pending_lod0.values())
                .filter(|s| frustum.intersects_aabb(s.aabb_min, s.aabb_max))
                .map(|s| {
                    let center = (s.aabb_min + s.aabb_max) * 0.5;
                    let mask = batch_visible_face_mask(cam_pos, s.aabb_min, s.aabb_max);
                    (s, center.distance_squared(cam_pos), mask)
                })
                .collect()
        } else {
            Vec::new()
        };
        // Front-to-back sort for hardware Early-Z rejection of occluded hills and underground terrain
        visible_sections.sort_unstable_by(|a, b| a.1.total_cmp(&b.1));

        let mut visible_lods: Vec<(&GpuLodRegionMesh, f32)> = self
            .lod_regions
            .iter()
            .filter(|(k, r)| {
                let lod_matches = if is_2d {
                    k.lod == 3
                } else {
                    if r.present_mask != 0 {
                        let cov = self
                            .lod0_region_masks
                            .get(&(k.rx8, k.rz8))
                            .copied()
                            .unwrap_or(0);
                        if (cov & r.present_mask) == r.present_mask {
                            return false;
                        }
                    }
                    k.lod == 1 || k.lod == 2
                };
                lod_matches && frustum.intersects_aabb(r.aabb_min, r.aabb_max)
            })
            .map(|(_, r)| {
                let center = (r.aabb_min + r.aabb_max) * 0.5;
                (r, center.distance_squared(cam_pos))
            })
            .collect();
        if !is_2d {
            visible_lods.sort_unstable_by(|a, b| a.1.total_cmp(&b.1));
        }

        let mut calls = 0u64;
        let mut indices = 0u64;

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("world_render_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: sky_color[0] as f64,
                            g: sky_color[1] as f64,
                            b: sky_color[2] as f64,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            pass.set_bind_group(0, &self.terrain_bind_group, &[]);
            pass.set_index_buffer(self.shared_quad_ibuf.slice(..), wgpu::IndexFormat::Uint32);

            if !is_2d {
                // 1. LOD 0 Opaque (packed cube quads + non-cube shapes)
                draw_packed_pass(
                    &mut pass,
                    &self.packed_opaque_pipeline,
                    &visible_sections,
                    |s| s.packed_opaque.as_ref(),
                    &mut calls,
                    &mut indices,
                );
                draw_vertex_pass(
                    &mut pass,
                    &self.opaque_pipeline,
                    &visible_sections,
                    |(s, _, _)| s.opaque.as_ref(),
                    &mut calls,
                    &mut indices,
                );

                // 2. LOD 0 Alpha Cutout
                draw_packed_pass(
                    &mut pass,
                    &self.packed_cutout_pipeline,
                    &visible_sections,
                    |s| s.packed_cutout.as_ref(),
                    &mut calls,
                    &mut indices,
                );
                draw_vertex_pass(
                    &mut pass,
                    &self.cutout_pipeline,
                    &visible_sections,
                    |(s, _, _)| s.alpha_cutout.as_ref(),
                    &mut calls,
                    &mut indices,
                );

                // 2c. World Compare Mismatched Blocks (depth-writing red tint)
                draw_packed_pass(
                    &mut pass,
                    &self.packed_diff_red_pipeline,
                    &visible_sections,
                    |s| s.packed_diff_red.as_ref(),
                    &mut calls,
                    &mut indices,
                );
                draw_vertex_pass(
                    &mut pass,
                    &self.diff_red_pipeline,
                    &visible_sections,
                    |(s, _, _)| s.diff_red.as_ref(),
                    &mut calls,
                    &mut indices,
                );

                // 3. Distant True-3D LOD 1/2 Opaque (LOD 0 chunks masked cleanly in fs_lod)
                draw_vertex_pass(
                    &mut pass,
                    &self.lod_pipeline,
                    &visible_lods,
                    |(r, _)| r.opaque.as_ref(),
                    &mut calls,
                    &mut indices,
                );

                // 3b. World Compare Only-in-A Blocks (2-pass depth prepass + alpha blend)
                draw_packed_pass(
                    &mut pass,
                    &self.packed_depth_only_pipeline,
                    &visible_sections,
                    |s| s.packed_diff_gray_a.as_ref(),
                    &mut calls,
                    &mut indices,
                );
                draw_vertex_pass(
                    &mut pass,
                    &self.depth_only_pipeline,
                    &visible_sections,
                    |(s, _, _)| s.diff_gray_a.as_ref(),
                    &mut calls,
                    &mut indices,
                );
                draw_packed_pass(
                    &mut pass,
                    &self.packed_diff_gray_a_pipeline,
                    &visible_sections,
                    |s| s.packed_diff_gray_a.as_ref(),
                    &mut calls,
                    &mut indices,
                );
                draw_vertex_pass(
                    &mut pass,
                    &self.diff_gray_a_pipeline,
                    &visible_sections,
                    |(s, _, _)| s.diff_gray_a.as_ref(),
                    &mut calls,
                    &mut indices,
                );

                // 3c. World Compare Only-in-B Blocks (2-pass depth prepass + alpha blend)
                draw_packed_pass(
                    &mut pass,
                    &self.packed_depth_only_pipeline,
                    &visible_sections,
                    |s| s.packed_diff_gray_b.as_ref(),
                    &mut calls,
                    &mut indices,
                );
                draw_vertex_pass(
                    &mut pass,
                    &self.depth_only_pipeline,
                    &visible_sections,
                    |(s, _, _)| s.diff_gray_b.as_ref(),
                    &mut calls,
                    &mut indices,
                );
                draw_packed_pass(
                    &mut pass,
                    &self.packed_diff_gray_b_pipeline,
                    &visible_sections,
                    |s| s.packed_diff_gray_b.as_ref(),
                    &mut calls,
                    &mut indices,
                );
                draw_vertex_pass(
                    &mut pass,
                    &self.diff_gray_b_pipeline,
                    &visible_sections,
                    |(s, _, _)| s.diff_gray_b.as_ref(),
                    &mut calls,
                    &mut indices,
                );

                // 4. Distant True-3D LOD 1/2 Translucent
                draw_vertex_pass(
                    &mut pass,
                    &self.lod_translucent_pipeline,
                    &visible_lods,
                    |(r, _)| r.translucent.as_ref(),
                    &mut calls,
                    &mut indices,
                );

                // 5a-b. LOD 0 Translucent
                draw_packed_pass(
                    &mut pass,
                    &self.packed_translucent_pipeline,
                    &visible_sections,
                    |s| s.packed_translucent.as_ref(),
                    &mut calls,
                    &mut indices,
                );
                draw_vertex_pass(
                    &mut pass,
                    &self.translucent_pipeline,
                    &visible_sections,
                    |(s, _, _)| s.translucent.as_ref(),
                    &mut calls,
                    &mut indices,
                );

                // 5c. 3D In-World Sign Text (rendered flush on sign faces, depth-tested against world)
                if let Some((buf, vert_count)) = self.sign_text_buf.buffer() {
                    let idx_count = (vert_count / 4) * 6;
                    pass.set_pipeline(&self.sign_text_pipeline);
                    pass.set_bind_group(0, &self.sign_font_bind_group, &[]);
                    pass.set_vertex_buffer(0, buf.slice(..));
                    pass.draw_indexed(0..idx_count, 0, 0..1);
                    pass.set_bind_group(0, &self.terrain_bind_group, &[]);
                    calls += 1;
                    indices += idx_count as u64;
                }
            } else {
                // 2D Chunk View overhead super-regions
                draw_vertex_pass(
                    &mut pass,
                    &self.lod_pipeline,
                    &visible_lods,
                    |(r, _)| r.opaque.as_ref(),
                    &mut calls,
                    &mut indices,
                );
            }

            // 6. Optional Clone/Brush Preview Mesh
            if let Some(pm) = &self.preview_mesh
                && let Some(b) = &pm.translucent
            {
                pass.set_pipeline(&self.translucent_pipeline);
                pass.set_bind_group(0, &self.preview_bind_group, &[]);
                pass.set_vertex_buffer(0, b.vbuf.slice(..));
                pass.draw_indexed(0..b.index_count, 0, 0..1);
                calls += 1;
                indices += b.index_count as u64;
            }

            // 7. Cached Static World Chunk Grid + Dynamic Overlays
            pass.set_bind_group(0, &self.overlay_bind_group, &[]);
            if self.grid_tri_buf.is_some() || self.ov_tri_buf.is_non_empty() {
                pass.set_pipeline(&self.overlay_tri_pipeline);
                if let Some((gb, cnt)) = &self.grid_tri_buf {
                    pass.set_vertex_buffer(0, gb.slice(..));
                    pass.draw(0..*cnt, 0..1);
                }
                if let Some((tb, cnt)) = self.ov_tri_buf.buffer() {
                    pass.set_vertex_buffer(0, tb.slice(..));
                    pass.draw(0..cnt, 0..1);
                }
            }
            if self.grid_line_buf.is_some() || self.ov_line_buf.is_non_empty() {
                pass.set_pipeline(&self.overlay_line_pipeline);
                if let Some((gb, cnt)) = &self.grid_line_buf {
                    pass.set_vertex_buffer(0, gb.slice(..));
                    pass.draw(0..*cnt, 0..1);
                }
                if let Some((lb, cnt)) = self.ov_line_buf.buffer() {
                    pass.set_vertex_buffer(0, lb.slice(..));
                    pass.draw(0..cnt, 0..1);
                }
            }
        }

        mcedit_core::profiler::add(mcedit_core::profiler::Counter::DrawCalls, calls);
        mcedit_core::profiler::add(mcedit_core::profiler::Counter::Triangles, indices / 3);
    }
}

fn draw_packed_pass<'a, F>(
    pass: &mut wgpu::RenderPass<'a>,
    pipeline: &'a wgpu::RenderPipeline,
    sections: &[(&'a GpuSectionMesh, f32, u8)],
    get: F,
    calls: &mut u64,
    indices: &mut u64,
) where
    F: Fn(&'a GpuSectionMesh) -> Option<&'a GpuPackedBucket>,
{
    let mut pipeline_bound = false;
    for &(s, _, face_mask) in sections {
        if let Some(b) = get(s) {
            if !pipeline_bound {
                pass.set_pipeline(pipeline);
                pipeline_bound = true;
            }
            let (c, idx) = draw_packed_visible_faces(pass, b, face_mask);
            *calls += c;
            *indices += idx;
        }
    }
}

fn draw_vertex_pass<'a, T, F>(
    pass: &mut wgpu::RenderPass<'a>,
    pipeline: &'a wgpu::RenderPipeline,
    items: &[T],
    get: F,
    calls: &mut u64,
    indices: &mut u64,
) where
    F: Fn(&T) -> Option<&'a GpuBucket>,
{
    let mut pipeline_bound = false;
    for item in items {
        if let Some(b) = get(item) {
            if !pipeline_bound {
                pass.set_pipeline(pipeline);
                pipeline_bound = true;
            }
            pass.set_vertex_buffer(0, b.vbuf.slice(..));
            pass.draw_indexed(0..b.index_count, 0, 0..1);
            *calls += 1;
            *indices += b.index_count as u64;
        }
    }
}

fn create_sign_font_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> (wgpu::Texture, wgpu::TextureView) {
    let w = crate::sign_text::SIGN_FONT_ATLAS_W;
    let h = crate::sign_text::SIGN_FONT_ATLAS_H;
    let rgba = crate::sign_text::build_sign_font_atlas_rgba();
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("sign_font_atlas"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * w),
            rows_per_image: Some(h),
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

fn create_atlas_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    atlas: &TextureAtlas,
) -> (wgpu::Texture, wgpu::TextureView) {
    // 5 mip levels: 1024 -> 512 -> 256 -> 128 -> 64 (16x16 -> 8x8 -> 4x4 -> 2x2 -> 1x1 per tile).
    // Stopping at mip 4 guarantees neighboring atlas tiles NEVER bleed into each other!
    const MIP_LEVELS: u32 = 5;
    let size = wgpu::Extent3d {
        width: ATLAS_SIZE,
        height: ATLAS_SIZE,
        depth_or_array_layers: 1,
    };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("terrain_atlas"),
        size,
        mip_level_count: MIP_LEVELS,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });

    let mut cur_w = ATLAS_SIZE;
    let mut cur_data: Vec<u8> = atlas.rgba.as_raw().to_vec();
    for mip in 0..MIP_LEVELS {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: mip,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &cur_data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * cur_w),
                rows_per_image: Some(cur_w),
            },
            wgpu::Extent3d {
                width: cur_w,
                height: cur_w,
                depth_or_array_layers: 1,
            },
        );
        if mip + 1 < MIP_LEVELS {
            let next_w = (cur_w / 2).max(1);
            let mut next_data = vec![0u8; (next_w * next_w * 4) as usize];
            for y in 0..next_w {
                for x in 0..next_w {
                    let sx = x * 2;
                    let sy = y * 2;
                    let mut r_acc = 0u32;
                    let mut g_acc = 0u32;
                    let mut b_acc = 0u32;
                    let mut a_acc = 0u32;
                    for dy in 0..2 {
                        for dx in 0..2 {
                            let idx = (((sy + dy) * cur_w + (sx + dx)) * 4) as usize;
                            let a = cur_data[idx + 3] as u32;
                            // Alpha-weighted RGB prevents transparent cutout margins from darkening distant mips
                            r_acc += (cur_data[idx] as u32) * a;
                            g_acc += (cur_data[idx + 1] as u32) * a;
                            b_acc += (cur_data[idx + 2] as u32) * a;
                            a_acc += a;
                        }
                    }
                    let dst = ((y * next_w + x) * 4) as usize;
                    if let Some(a_nz) = std::num::NonZeroU32::new(a_acc) {
                        next_data[dst] = (r_acc / a_nz).min(255) as u8;
                        next_data[dst + 1] = (g_acc / a_nz).min(255) as u8;
                        next_data[dst + 2] = (b_acc / a_nz).min(255) as u8;
                        next_data[dst + 3] = ((a_acc + 2) / 4).min(255) as u8;
                    }
                }
            }
            cur_w = next_w;
            cur_data = next_data;
        }
    }

    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

fn create_depth_view(device: &wgpu::Device, width: u32, height: u32) -> wgpu::TextureView {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("world_depth"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    tex.create_view(&wgpu::TextureViewDescriptor::default())
}

fn make_terrain_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    surface_format: wgpu::TextureFormat,
    v_layout: &wgpu::VertexBufferLayout<'_>,
    desc: &TerrainPipelineDesc<'_>,
) -> wgpu::RenderPipeline {
    let vs_entry = if desc.packed {
        "vs_packed_quad"
    } else {
        "vs_main"
    };
    let buffers: [Option<wgpu::VertexBufferLayout<'_>>; 1] = [Some(v_layout.clone())];
    let buffer_slice: &[Option<wgpu::VertexBufferLayout<'_>>] = if desc.packed {
        &[]
    } else {
        &buffers
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(desc.fs_entry),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vs_entry),
            buffers: buffer_slice,
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(desc.fs_entry),
            targets: &[Some(wgpu::ColorTargetState {
                format: surface_format,
                blend: desc.blend,
                write_mask: desc.write_mask,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: desc.cull_mode,
            front_face: wgpu::FrontFace::Ccw,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(desc.depth_write),
            depth_compare: Some(desc.depth_compare),
            stencil: Default::default(),
            bias: desc.bias,
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn make_overlay_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    surface_format: wgpu::TextureFormat,
    v_layout: &wgpu::VertexBufferLayout<'_>,
    topology: wgpu::PrimitiveTopology,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("overlay_pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            buffers: &[Some(v_layout.clone())],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: surface_format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: if topology == wgpu::PrimitiveTopology::TriangleList {
                wgpu::DepthBiasState {
                    constant: -2,
                    slope_scale: -1.0,
                    clamp: 0.0,
                }
            } else {
                wgpu::DepthBiasState::default()
            },
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
