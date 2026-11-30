use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Debug, Copy, Clone, Pod, Zeroable)]
struct BlurUniform {
    step_uv: [f32; 4],
}

struct BackdropBlurResources {
    capture_tex: wgpu::Texture,
    ping_view: wgpu::TextureView,
    pong_view: wgpu::TextureView,
    h_bind_group: wgpu::BindGroup,
    v_bind_group: wgpu::BindGroup,
    blit_bind_group: wgpu::BindGroup,
    quarter_size: (u32, u32),
}

/// 2-pass quarter-resolution separable Gaussian blur + composite pass for the frosted glass left panel.
pub(crate) struct BackdropBlur {
    blur_pipeline: wgpu::RenderPipeline,
    blit_pipeline: wgpu::RenderPipeline,
    bind_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    surface_format: wgpu::TextureFormat,
    res: BackdropBlurResources,
}

impl BackdropBlur {
    pub fn new(
        device: &wgpu::Device,
        surface_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("blur.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/blur.wgsl").into()),
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("blur_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blur_bind_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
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
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("blur_pipeline_layout"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
        let blur_pipeline =
            make_blur_pipeline(device, &pipeline_layout, &shader, "fs_blur", surface_format);
        let blit_pipeline =
            make_blur_pipeline(device, &pipeline_layout, &shader, "fs_blit", surface_format);
        let res = create_resources(
            device,
            &bind_layout,
            &sampler,
            surface_format,
            width.max(1),
            height.max(1),
        );
        Self {
            blur_pipeline,
            blit_pipeline,
            bind_layout,
            sampler,
            surface_format,
            res,
        }
    }

    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        self.res = create_resources(
            device,
            &self.bind_layout,
            &self.sampler,
            self.surface_format,
            width,
            height,
        );
    }

    /// Applies the 2-pass quarter-res separable Gaussian backdrop blur to `rect_px = [x, y, w, h]`.
    pub fn apply(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        surface_tex: &wgpu::Texture,
        target_view: &wgpu::TextureView,
        full_size: (u32, u32),
        rect_px: [u32; 4],
    ) {
        let (full_w, full_h) = full_size;
        let x0 = rect_px[0].min(full_w);
        let y0 = rect_px[1].min(full_h);
        let rw = rect_px[2].min(full_w.saturating_sub(x0));
        let rh = rect_px[3].min(full_h.saturating_sub(y0));
        if rw == 0 || rh == 0 {
            return;
        }

        // Copy only the left panel rectangle (+16px margin for filter taps) from the rendered 3D surface
        let copy_w = (rw + 16).min(full_w.saturating_sub(x0));
        let copy_h = (rh + 16).min(full_h.saturating_sub(y0));
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: surface_tex,
                mip_level: 0,
                origin: wgpu::Origin3d { x: x0, y: y0, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &self.res.capture_tex,
                mip_level: 0,
                origin: wgpu::Origin3d { x: x0, y: y0, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: copy_w,
                height: copy_h,
                depth_or_array_layers: 1,
            },
        );

        let (qw_total, qh_total) = self.res.quarter_size;
        let qx0 = (x0 / 4).min(qw_total.saturating_sub(1));
        let qy0 = (y0 / 4).min(qh_total.saturating_sub(1));
        let qw = ((rw + 19) / 4).clamp(1, qw_total.saturating_sub(qx0));
        let qh = ((rh + 19) / 4).clamp(1, qh_total.saturating_sub(qy0));

        // Pass 1: Horizontal 9-tap Gaussian downsample + blur (Clear avoids TBDR tile readback)
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("backdrop_blur_h"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.res.ping_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.blur_pipeline);
            pass.set_bind_group(0, &self.res.h_bind_group, &[]);
            pass.set_scissor_rect(qx0, qy0, qw, qh);
            pass.draw(0..3, 0..1);
        }

        // Pass 2: Vertical 9-tap Gaussian blur (Clear avoids TBDR tile readback)
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("backdrop_blur_v"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.res.pong_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.blur_pipeline);
            pass.set_bind_group(0, &self.res.v_bind_group, &[]);
            pass.set_scissor_rect(qx0, qy0, qw, qh);
            pass.draw(0..3, 0..1);
        }

        // Pass 3: Composite blurred backdrop strictly inside the left panel rectangle on target_view
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("backdrop_blur_composite"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.blit_pipeline);
            pass.set_bind_group(0, &self.res.blit_bind_group, &[]);
            pass.set_scissor_rect(x0, y0, rw, rh);
            pass.draw(0..3, 0..1);
        }
    }
}

fn create_resources(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
) -> BackdropBlurResources {
    let qw = (width / 4).max(1);
    let qh = (height / 4).max(1);

    let capture_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("backdrop_capture_tex"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let capture_view = capture_tex.create_view(&wgpu::TextureViewDescriptor::default());

    let make_quarter_tex = |label: &str| {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: qw,
                height: qh,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        tex.create_view(&wgpu::TextureViewDescriptor::default())
    };
    let ping_view = make_quarter_tex("backdrop_blur_ping");
    let pong_view = make_quarter_tex("backdrop_blur_pong");

    let h_u = BlurUniform {
        step_uv: [1.0 / (qw as f32), 0.0, 0.0, 0.0],
    };
    let v_u = BlurUniform {
        step_uv: [0.0, 1.0 / (qh as f32), 0.0, 0.0],
    };
    let h_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("blur_h_uniform"),
        contents: bytemuck::bytes_of(&h_u),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let v_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("blur_v_uniform"),
        contents: bytemuck::bytes_of(&v_u),
        usage: wgpu::BufferUsages::UNIFORM,
    });

    let make_bg = |label: &str, ubuf: &wgpu::Buffer, view: &wgpu::TextureView| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        })
    };

    let h_bind_group = make_bg("blur_h_bg", &h_buf, &capture_view);
    let v_bind_group = make_bg("blur_v_bg", &v_buf, &ping_view);
    let blit_bind_group = make_bg("blur_blit_bg", &h_buf, &pong_view);

    BackdropBlurResources {
        capture_tex,
        ping_view,
        pong_view,
        h_bind_group,
        v_bind_group,
        blit_bind_group,
        quarter_size: (qw, qh),
    }
}

fn make_blur_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    fs_entry: &str,
    surface_format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(fs_entry),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fs_entry),
            targets: &[Some(wgpu::ColorTargetState {
                format: surface_format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
