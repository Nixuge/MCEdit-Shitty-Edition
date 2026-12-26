use ahash::AHashSet;
use image::{Rgba, RgbaImage};
use mcedit_core::{BlockRegistry, BoundingBox, ChunkPos, DimensionId};
use mcedit_render::{
    CameraController, LodColorTable, LodRegionKey, OverlayMeshBuilder, SIGN_FONT_ATLAS_H,
    SIGN_FONT_ATLAS_W, TextureAtlas, WorldRenderer, build_sign_font_atlas_rgba,
};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Identifies which mesh cache configuration is currently uploaded to the GPU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneCacheKey {
    pub dim: DimensionId,
    pub fast_leaves: bool,
    pub clear_glass: bool,
    pub barrier_glass_style: bool,
    pub rough_graphics: bool,
    pub show_hidden_ores: bool,
    pub show_barriers: bool,
    pub clip_box: Option<BoundingBox>,
    pub compare_sig: Option<String>,
}

/// Self-contained headless `wgpu` rendering context (no windowing or display server needed).
pub struct HeadlessRenderer {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub renderer: WorldRenderer,
    pub lod_colors: LodColorTable,
    pub uploaded_lod0: AHashSet<(DimensionId, ChunkPos)>,
    pub uploaded_lods: AHashSet<(DimensionId, LodRegionKey)>,
    pub scene_key: Option<SceneCacheKey>,
    loaded_pack: Option<PathBuf>,
    clear_glass: bool,
    barrier_glass_style: bool,
    old_textures: bool,
    target_size: (u32, u32),
}

impl HeadlessRenderer {
    pub fn new(
        width: u32,
        height: u32,
        resource_pack: Option<&Path>,
        clear_glass: bool,
        barrier_glass_style: bool,
        old_textures: bool,
        reg: &mut BlockRegistry,
    ) -> Result<Self, String> {
        let w = width.max(1);
        let h = height.max(1);

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .or_else(|_| {
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: true,
                apply_limit_buckets: false,
            }))
        })
        .map_err(|e| format!("no compatible headless GPU/software adapter found: {e}"))?;

        let (device, queue) = pollster::block_on(
            adapter.request_device(&wgpu::DeviceDescriptor::default()),
        )
        .map_err(|e| format!("failed to create wgpu device: {e}"))?;

        let atlas = TextureAtlas::load_from_default_cache(
            reg,
            old_textures,
            resource_pack,
            clear_glass,
            barrier_glass_style,
        );
        let lod_colors = atlas.build_lod_colors(reg);
        let renderer = WorldRenderer::new(
            &device,
            &queue,
            wgpu::TextureFormat::Rgba8Unorm,
            w,
            h,
            &atlas,
            2048,
        );

        Ok(Self {
            device,
            queue,
            renderer,
            lod_colors,
            uploaded_lod0: AHashSet::new(),
            uploaded_lods: AHashSet::new(),
            scene_key: None,
            loaded_pack: resource_pack.map(Path::to_path_buf),
            clear_glass,
            barrier_glass_style,
            old_textures,
            target_size: (w, h),
        })
    }

    pub fn sync_scene_key(&mut self, key: SceneCacheKey) {
        if self.scene_key.as_ref() != Some(&key) {
            self.renderer.clear_all_meshes();
            self.renderer.set_sign_text_mesh(&self.device, &self.queue, None);
            self.uploaded_lod0.clear();
            self.uploaded_lods.clear();
            self.scene_key = Some(key);
        }
    }

    pub fn sync_atlas(
        &mut self,
        pack: Option<&Path>,
        clear_glass: bool,
        barrier_glass_style: bool,
        old_textures: bool,
        reg: &mut BlockRegistry,
    ) {
        if self.loaded_pack.as_deref() == pack
            && self.clear_glass == clear_glass
            && self.barrier_glass_style == barrier_glass_style
            && self.old_textures == old_textures
        {
            return;
        }
        let atlas = TextureAtlas::load_from_default_cache(
            reg,
            old_textures,
            pack,
            clear_glass,
            barrier_glass_style,
        );
        self.lod_colors = atlas.build_lod_colors(reg);
        self.renderer
            .update_atlas(&self.device, &self.queue, &atlas);
        self.loaded_pack = pack.map(Path::to_path_buf);
        self.clear_glass = clear_glass;
        self.barrier_glass_style = barrier_glass_style;
        self.old_textures = old_textures;
        self.scene_key = None;
    }

    /// Renders a single offscreen frame and reads it back synchronously as an `RgbaImage`.
    pub fn render_to_image(
        &mut self,
        camera: &CameraController,
        width: u32,
        height: u32,
        sky: [f32; 4],
        overlays: &OverlayMeshBuilder,
    ) -> Result<RgbaImage, String> {
        let w = width.max(1);
        let h = height.max(1);
        if self.target_size != (w, h) {
            self.renderer.resize(&self.device, w, h);
            self.target_size = (w, h);
        }

        let target_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cli_offscreen_color"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let target_view = target_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let unpadded_bytes_per_row = w * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = unpadded_bytes_per_row.div_ceil(align) * align;
        let readback_size = (padded_bytes_per_row as u64) * (h as u64);

        let staging_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cli_readback_staging"),
            size: readback_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cli_offscreen_encoder"),
            });

        self.renderer.render(
            &self.device,
            &self.queue,
            &mut encoder,
            &target_view,
            camera,
            (w, h),
            sky,
            overlays,
        );

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging_buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );

        self.queue.submit(std::iter::once(encoder.finish()));

        let slice = staging_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv()
            .map_err(|e| format!("GPU readback channel error: {e}"))?
            .map_err(|e| format!("GPU readback map failed: {e}"))?;

        let mapped = slice
            .get_mapped_range()
            .map_err(|e| format!("GPU readback map range failed: {e}"))?;
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let row_bytes = unpadded_bytes_per_row as usize;
        let stride = padded_bytes_per_row as usize;
        for row in 0..h as usize {
            let src = &mapped[row * stride..row * stride + row_bytes];
            let dst = &mut pixels[row * row_bytes..(row + 1) * row_bytes];
            dst.copy_from_slice(src);
        }
        drop(mapped);
        staging_buf.unmap();

        RgbaImage::from_raw(w, h, pixels)
            .ok_or_else(|| "failed to assemble RGBA image from GPU buffer".to_string())
    }
}

// ---------------------------------------------------------------------------
// Crisp bitmap font rasterizer (reuses mcedit_render's built-in 5x7 font atlas)
// for contact sheet tile headers and 2D overhead coordinate rulers.
// ---------------------------------------------------------------------------

fn font_atlas_rgba() -> &'static [u8] {
    static FONT: OnceLock<Vec<u8>> = OnceLock::new();
    FONT.get_or_init(build_sign_font_atlas_rgba)
}

pub fn blend_pixel(img: &mut RgbaImage, x: i32, y: i32, color: [u8; 4]) {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
        return;
    }
    let alpha = color[3] as u32;
    if alpha == 0 {
        return;
    }
    let dst = img.get_pixel_mut(x as u32, y as u32);
    if alpha == 255 {
        *dst = Rgba(color);
        return;
    }
    let inv = 255 - alpha;
    dst[0] = ((color[0] as u32 * alpha + dst[0] as u32 * inv) / 255) as u8;
    dst[1] = ((color[1] as u32 * alpha + dst[1] as u32 * inv) / 255) as u8;
    dst[2] = ((color[2] as u32 * alpha + dst[2] as u32 * inv) / 255) as u8;
    dst[3] = 255;
}

pub fn fill_rect(img: &mut RgbaImage, x0: i32, y0: i32, w: i32, h: i32, color: [u8; 4]) {
    let x1 = (x0 + w).min(img.width() as i32);
    let y1 = (y0 + h).min(img.height() as i32);
    let sx = x0.max(0);
    let sy = y0.max(0);
    for y in sy..y1 {
        for x in sx..x1 {
            blend_pixel(img, x, y, color);
        }
    }
}

/// Draws crisp ASCII text using the built-in 5x7 pixel font at integer `scale`.
pub fn draw_bitmap_text(
    img: &mut RgbaImage,
    x: i32,
    y: i32,
    scale: i32,
    text: &str,
    fg: [u8; 4],
    bg: Option<[u8; 4]>,
) {
    let scale = scale.max(1);
    let chars: Vec<u8> = text
        .chars()
        .map(|c| {
            if (0x20..=0x7E).contains(&(c as u32)) {
                c as u8
            } else {
                b'?'
            }
        })
        .collect();
    if chars.is_empty() {
        return;
    }

    let glyph_step = 6 * scale;
    let total_w = chars.len() as i32 * glyph_step - scale;
    let total_h = 7 * scale;
    if let Some(bg_col) = bg {
        let pad = 3 * scale;
        fill_rect(img, x - pad, y - pad, total_w + pad * 2, total_h + pad * 2, bg_col);
    }

    let atlas = font_atlas_rgba();
    for (ci, &code) in chars.iter().enumerate() {
        let idx = (code - 0x20) as u32;
        let col = idx % 16;
        let row = idx / 16;
        let ax0 = col * 8;
        let ay0 = row * 8;
        let gx = x + ci as i32 * glyph_step;

        for py in 0..7u32 {
            for px in 0..5u32 {
                let ax = ax0 + px;
                let ay = ay0 + py;
                if ax < SIGN_FONT_ATLAS_W && ay < SIGN_FONT_ATLAS_H {
                    let a_off = ((ay * SIGN_FONT_ATLAS_W + ax) * 4 + 3) as usize;
                    if atlas[a_off] > 128 {
                        fill_rect(
                            img,
                            gx + px as i32 * scale,
                            y + py as i32 * scale,
                            scale,
                            scale,
                            fg,
                        );
                    }
                }
            }
        }
    }
}

/// Composites multiple rendered views into a single labeled contact-sheet PNG.
pub fn compose_contact_sheet(tiles: &[(String, RgbaImage)]) -> Result<RgbaImage, String> {
    if tiles.is_empty() {
        return Err("cannot compose empty contact sheet".into());
    }
    if tiles.len() == 1 {
        let mut img = tiles[0].1.clone();
        draw_bitmap_text(
            &mut img,
            12,
            12,
            2,
            &tiles[0].0,
            [255, 255, 255, 255],
            Some([14, 16, 22, 210]),
        );
        return Ok(img);
    }

    let tw = tiles[0].1.width();
    let th = tiles[0].1.height();
    let cols = match tiles.len() {
        2 => 2,
        3..=4 => 2,
        5..=6 => 3,
        7..=9 => 3,
        n => (n as f32).sqrt().ceil() as u32,
    };
    let rows = (tiles.len() as u32).div_ceil(cols);
    let pad = 4u32;
    let out_w = cols * tw + (cols + 1) * pad;
    let out_h = rows * th + (rows + 1) * pad;

    let mut out = RgbaImage::from_pixel(out_w, out_h, Rgba([22, 24, 30, 255]));
    for (idx, (label, tile)) in tiles.iter().enumerate() {
        let c = (idx as u32) % cols;
        let r = (idx as u32) / cols;
        let ox = pad + c * (tw + pad);
        let oy = pad + r * (th + pad);
        for y in 0..tile.height().min(th) {
            for x in 0..tile.width().min(tw) {
                out.put_pixel(ox + x, oy + y, *tile.get_pixel(x, y));
            }
        }
        draw_bitmap_text(
            &mut out,
            (ox + 10) as i32,
            (oy + 10) as i32,
            2,
            label,
            [255, 255, 255, 255],
            Some([14, 16, 22, 215]),
        );
    }
    Ok(out)
}

/// Draws clean world-space X (top edge) and Z (left edge) coordinate rulers onto a 2D map PNG
/// so an AI agent can read exact `(X, Z)` coordinates directly from the rendered image.
pub fn draw_2d_coordinate_ruler(img: &mut RgbaImage, cam: &CameraController) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let scale = cam.chunk_scale.max(0.05);
    let bar_h = 22i32;
    let bar_w = 56i32;

    fill_rect(img, 0, 0, w, bar_h, [14, 16, 22, 210]);
    fill_rect(img, 0, bar_h, bar_w, h - bar_h, [14, 16, 22, 210]);
    draw_bitmap_text(img, 6, 7, 1, "X\\Z", [255, 195, 85, 255], None);

    // Choose a clean power-of-2 or nice decimal tick spacing targeting ~90-140 pixels between ticks
    let target_blocks = (110.0 / scale).max(1.0);
    let candidates = [4, 8, 16, 32, 64, 128, 256, 512, 1024, 2048, 4096];
    let step = candidates
        .iter()
        .copied()
        .find(|&s| s as f32 >= target_blocks)
        .unwrap_or(4096);

    let min_wx = cam.pos.x - (w as f32 * 0.5) / scale;
    let max_wx = cam.pos.x + (w as f32 * 0.5) / scale;
    let first_x = (min_wx / step as f32).ceil() as i32 * step;
    let mut wx = first_x;
    while (wx as f32) <= max_wx {
        let sx = ((wx as f32 - cam.pos.x) * scale + w as f32 * 0.5).round() as i32;
        if sx > bar_w + 4 && sx < w - 36 {
            fill_rect(img, sx, bar_h - 5, 1, 5, [255, 200, 95, 255]);
            draw_bitmap_text(img, sx + 3, 7, 1, &wx.to_string(), [235, 240, 248, 255], None);
        }
        wx += step;
    }

    let min_wz = cam.pos.z - (h as f32 * 0.5) / scale;
    let max_wz = cam.pos.z + (h as f32 * 0.5) / scale;
    let first_z = (min_wz / step as f32).ceil() as i32 * step;
    let mut wz = first_z;
    while (wz as f32) <= max_wz {
        let sy = ((wz as f32 - cam.pos.z) * scale + h as f32 * 0.5).round() as i32;
        if sy > bar_h + 4 && sy < h - 14 {
            fill_rect(img, bar_w - 5, sy, 5, 1, [255, 200, 95, 255]);
            draw_bitmap_text(img, 5, sy - 3, 1, &wz.to_string(), [235, 240, 248, 255], None);
        }
        wz += step;
    }

    // North compass indicator in top-right corner
    draw_bitmap_text(
        img,
        w - 22,
        7,
        1,
        "N^",
        [120, 220, 255, 255],
        None,
    );
}
