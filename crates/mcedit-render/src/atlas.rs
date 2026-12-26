use image::{RgbaImage, imageops::FilterType};
use mcedit_core::{BlockMeta, BlockRegistry, BlockStateId, Face, TintKind};
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

pub const DEFAULT_TERRAIN_PNG: &[u8] = include_bytes!("../../../assets/terrain.png");
pub const ATLAS_SIZE: u32 = 512;
pub const TILE_SIZE: u32 = 16;
pub const GRID_DIM: u32 = ATLAS_SIZE / TILE_SIZE; // 32
/// Unused atlas slot filled with pure white when Clear Glass is active, used for connected 1px outer borders.
pub const CLEAR_GLASS_BORDER_TILE: [u8; 2] = [31, 31];

/// Precomputed per-block visual properties for distant LOD meshing,
/// sampled directly from the active `TextureAtlas` so LOD colors match 3D textures.
#[derive(Debug, Clone, Copy)]
pub struct LodBlockVisual {
    /// Average RGBA per `Face::index()` (`[East, West, Up, Down, South, North]`).
    pub face_colors: [[u8; 4]; 6],
    pub is_opaque: bool,
    pub is_translucent: bool,
}

impl Default for LodBlockVisual {
    fn default() -> Self {
        Self {
            face_colors: [[128, 128, 128, 255]; 6],
            is_opaque: true,
            is_translucent: false,
        }
    }
}

/// Fast `BlockStateId`-indexed lookup table of atlas-sampled LOD face colors.
#[derive(Debug, Clone)]
pub struct LodColorTable {
    entries: Vec<LodBlockVisual>,
}

impl LodColorTable {
    #[inline]
    pub fn get(&self, id: BlockStateId) -> LodBlockVisual {
        self.entries
            .get(id.0 as usize)
            .copied()
            .unwrap_or_default()
    }

    /// Resolves visual LOD properties for any `BlockStateId`, including dynamically interned
    /// post-1.13 states whose `visual_base_id` points into the pre-built color table.
    #[inline]
    pub fn get_with_reg(&self, id: BlockStateId, reg: &BlockRegistry) -> LodBlockVisual {
        if let Some(&v) = self.entries.get(id.0 as usize) {
            return v;
        }
        let base = reg.get_meta(id).visual_base_id.unwrap_or(id);
        self.entries
            .get(base.0 as usize)
            .copied()
            .unwrap_or_default()
    }
}

/// Returns true if `meta.tint` should be multiplied onto `face` (avoids tinting
/// already-colored dirt/grass-trim side faces on `minecraft:grass`).
#[inline]
pub fn should_tint_face(meta: &BlockMeta, face: Face) -> bool {
    match meta.tint {
        TintKind::None => false,
        TintKind::Grass => meta.face_tiles[face.index()] == meta.face_tiles[Face::Up.index()],
        _ => true,
    }
}

pub struct TextureAtlas {
    pub rgba: RgbaImage,
    pub clear_glass: bool,
}

impl TextureAtlas {
    pub fn default_atlas() -> Self {
        let img = image::load_from_memory(DEFAULT_TERRAIN_PNG)
            .expect("embedded terrain.png must decode")
            .to_rgba8();
        let rgba = if img.width() == ATLAS_SIZE && img.height() == ATLAS_SIZE {
            img
        } else {
            image::imageops::resize(&img, ATLAS_SIZE, ATLAS_SIZE, FilterType::Nearest)
        };
        Self {
            rgba,
            clear_glass: true,
        }
    }

    /// Loads default atlas and overlays any matching block textures from a Minecraft resource pack (`.zip` or directory).
    pub fn from_resource_pack(path: &Path) -> Self {
        let mut atlas = Self::default_atlas();
        let pack_map = load_pack_block_textures(path);
        if pack_map.is_empty() {
            return atlas;
        }
        for (name, tile_coords) in pack_texture_slots() {
            if let Some(tile_img) = pack_map.get(*name) {
                let px = (tile_coords[0] as u32) * TILE_SIZE;
                let py = (tile_coords[1] as u32) * TILE_SIZE;
                if px + TILE_SIZE <= ATLAS_SIZE && py + TILE_SIZE <= ATLAS_SIZE {
                    let resized =
                        image::imageops::resize(tile_img, TILE_SIZE, TILE_SIZE, FilterType::Nearest);
                    image::imageops::overlay(&mut atlas.rgba, &resized, px as i64, py as i64);
                }
            }
        }
        atlas
    }

    /// Loads the default or custom resource pack atlas and optionally applies borderless clear glass.
    pub fn load(resource_pack: Option<&Path>, clear_glass: bool) -> Self {
        let mut atlas = match resource_pack {
            Some(p) => Self::from_resource_pack(p),
            None => Self::default_atlas(),
        };
        if clear_glass {
            atlas.apply_clear_glass();
        }
        atlas
    }

    /// Replaces glass and stained glass atlas tiles with clean borderless translucent textures
    /// plus minimal subtle corner shine ticks (outer connected borders are emitted by the mesher).
    pub fn apply_clear_glass(&mut self) {
        self.clear_glass = true;
        // Pure white tile used by connected 1px border strips in the mesher
        fill_atlas_tile(
            &mut self.rgba,
            CLEAR_GLASS_BORDER_TILE[0] as u32,
            CLEAR_GLASS_BORDER_TILE[1] as u32,
            [255, 255, 255, 255],
        );

        // Regular glass block + pane side ([1, 3]) and pane top rim ([4, 9])
        paint_clear_glass_body_tile(&mut self.rgba, 1, 3, [215, 238, 248, 48], [248, 253, 255, 145]);
        fill_atlas_tile(&mut self.rgba, 4, 9, [215, 238, 248, 120]);

        // All 16 stained glass colors ([0..16, 19]) and stained glass pane top rims ([0..16, 17])
        for col in 0..16u32 {
            let [r, g, b, a] = sample_clean_stained_glass_color(&self.rgba, col, 19);
            let body_a = a.clamp(44, 125);
            let tick = mix_toward_white([r, g, b], 0.65, body_a.saturating_add(70).min(175));
            paint_clear_glass_body_tile(&mut self.rgba, col, 19, [r, g, b, body_a], tick);
            fill_atlas_tile(
                &mut self.rgba,
                col,
                17,
                [r, g, b, body_a.saturating_add(45).min(185)],
            );
        }
    }

    /// Computes exact per-face average colors for every registered `BlockStateId` directly
    /// from the pixels in this `TextureAtlas` multiplied by block tint.
    pub fn build_lod_colors(&self, reg: &BlockRegistry) -> LodColorTable {
        let mut tile_avgs = [[[128u8, 128, 128, 255]; GRID_DIM as usize]; GRID_DIM as usize];

        for ty in 0..GRID_DIM {
            for tx in 0..GRID_DIM {
                let mut r_op = 0u64;
                let mut g_op = 0u64;
                let mut b_op = 0u64;
                let mut cnt_op = 0u64;

                let mut r_tr = 0u64;
                let mut g_tr = 0u64;
                let mut b_tr = 0u64;
                let mut a_tr = 0u64;
                let mut cnt_tr = 0u64;

                let x0 = tx * TILE_SIZE;
                let y0 = ty * TILE_SIZE;
                for py in y0..(y0 + TILE_SIZE) {
                    for px in x0..(x0 + TILE_SIZE) {
                        let p = self.rgba.get_pixel(px, py).0;
                        if p[3] >= 128 {
                            r_op += p[0] as u64;
                            g_op += p[1] as u64;
                            b_op += p[2] as u64;
                            cnt_op += 1;
                        } else if p[3] >= 8 {
                            r_tr += p[0] as u64;
                            g_tr += p[1] as u64;
                            b_tr += p[2] as u64;
                            a_tr += p[3] as u64;
                            cnt_tr += 1;
                        }
                    }
                }

                tile_avgs[ty as usize][tx as usize] = if cnt_tr > cnt_op * 2
                    && let Some(r) = r_tr.checked_div(cnt_tr)
                {
                    let denom = cnt_tr.max(1);
                    [
                        r as u8,
                        (g_tr / denom) as u8,
                        (b_tr / denom) as u8,
                        ((a_tr / denom) as u8).clamp(72, 210),
                    ]
                } else if let Some(r) = r_op.checked_div(cnt_op) {
                    [
                        r as u8,
                        (g_op / cnt_op.max(1)) as u8,
                        (b_op / cnt_op.max(1)) as u8,
                        255,
                    ]
                } else if let Some(r) = r_tr.checked_div(cnt_tr) {
                    let denom = cnt_tr.max(1);
                    [
                        r as u8,
                        (g_tr / denom) as u8,
                        (b_tr / denom) as u8,
                        ((a_tr / denom) as u8).clamp(72, 210),
                    ]
                } else {
                    [128, 128, 128, 255]
                };
            }
        }

        let mut entries = Vec::with_capacity(reg.len());
        for id in reg.all_ids() {
            let meta = reg.get_meta(id);
            let mut face_colors = [[0u8; 4]; 6];
            for face in Face::ALL {
                let tile = meta.face_tiles[face.index()];
                let base = if tile == [0, 21] {
                    // Fallback missing-texture tile: use map_color
                    [meta.map_color[0], meta.map_color[1], meta.map_color[2], 255]
                } else {
                    let tx = (tile[0] as usize).min((GRID_DIM - 1) as usize);
                    let ty = (tile[1] as usize).min((GRID_DIM - 1) as usize);
                    tile_avgs[ty][tx]
                };

                let rgb = if should_tint_face(meta, face) {
                    let t = meta.tint.rgb_multiplier();
                    [
                        (base[0] as f32 * t[0]).clamp(0.0, 255.0) as u8,
                        (base[1] as f32 * t[1]).clamp(0.0, 255.0) as u8,
                        (base[2] as f32 * t[2]).clamp(0.0, 255.0) as u8,
                    ]
                } else {
                    [base[0], base[1], base[2]]
                };

                let is_clear_regular_glass =
                    self.clear_glass && meta.is_glass && !meta.is_translucent;
                let alpha = if meta.is_liquid {
                    195
                } else if is_clear_regular_glass {
                    base[3].clamp(64, 140)
                } else if meta.is_translucent {
                    base[3].clamp(115, 200)
                } else {
                    255
                };
                face_colors[face.index()] = [rgb[0], rgb[1], rgb[2], alpha];
            }

            entries.push(LodBlockVisual {
                face_colors,
                is_opaque: meta.is_full_opaque_cube,
                is_translucent: meta.is_translucent || (self.clear_glass && meta.is_glass),
            });
        }

        LodColorTable { entries }
    }

    #[inline]
    pub fn tile_uv(tile: [u8; 2]) -> [f32; 4] {
        let u0 = (tile[0] as f32) / (GRID_DIM as f32);
        let v0 = (tile[1] as f32) / (GRID_DIM as f32);
        let step = 1.0 / (GRID_DIM as f32);
        let eps = 0.0001;
        [u0 + eps, v0 + eps, u0 + step - eps, v0 + step - eps]
    }

    /// Returns atlas UVs cropped to a block-local sub-rectangle `[su0, sv0, su1, sv1]` in `[0.0..=1.0]`
    /// within `tile`, clamped slightly inside the tile bounds to prevent atlas bleed.
    #[inline]
    pub fn tile_sub_uv(tile: [u8; 2], sub: [f32; 4]) -> [f32; 4] {
        let base_u = (tile[0] as f32) / (GRID_DIM as f32);
        let base_v = (tile[1] as f32) / (GRID_DIM as f32);
        let step = 1.0 / (GRID_DIM as f32);
        let eps = 0.0001;
        let tile_u0 = base_u + eps;
        let tile_v0 = base_v + eps;
        let tile_u1 = base_u + step - eps;
        let tile_v1 = base_v + step - eps;
        let [su0, sv0, su1, sv1] = sub;
        [
            (base_u + su0.clamp(0.0, 1.0) * step).clamp(tile_u0, tile_u1),
            (base_v + sv0.clamp(0.0, 1.0) * step).clamp(tile_v0, tile_v1),
            (base_u + su1.clamp(0.0, 1.0) * step).clamp(tile_u0, tile_u1),
            (base_v + sv1.clamp(0.0, 1.0) * step).clamp(tile_v0, tile_v1),
        ]
    }

    /// Encodes a tiled atlas UV rectangle for a greedy-meshed `u_span x v_span` quad (`1..=16`).
    /// For `1x1` quads, returns standard `[0.0, 1.0]` atlas UVs; for merged quads, encodes
    /// `tile * 32.0 + 2.0 + local_span` (`>= 2.0`) which `terrain.wgsl` repeats per block.
    #[inline]
    pub fn tiled_uv(tile: [u8; 2], u_span: usize, v_span: usize) -> [f32; 4] {
        if u_span <= 1 && v_span <= 1 {
            return Self::tile_uv(tile);
        }
        let base_u = (tile[0] as f32) * 32.0 + 2.0;
        let base_v = (tile[1] as f32) * 32.0 + 2.0;
        let eps = 0.001;
        [
            base_u + eps,
            base_v + eps,
            base_u + (u_span as f32) - eps,
            base_v + (v_span as f32) - eps,
        ]
    }

    /// Attempts to extract a 16x16 mob/entity face icon from a loaded Minecraft resource pack
    /// (`.zip` archive or unpacked directory), normalizing UV bounds for any pack resolution.
    pub fn load_entity_face_from_resource_pack(
        pack_path: &Path,
        slug: &str,
    ) -> Option<RgbaImage> {
        let (candidates, uv_box): (&[&str], (f32, f32, f32, f32)) = match slug {
            "creeper" => (&["assets/minecraft/textures/entity/creeper/creeper.png"], (8.0 / 64.0, 8.0 / 32.0, 8.0 / 64.0, 8.0 / 32.0)),
            "zombie" => (&["assets/minecraft/textures/entity/zombie/zombie.png"], (8.0 / 64.0, 8.0 / 64.0, 8.0 / 64.0, 8.0 / 64.0)),
            "husk" => (&["assets/minecraft/textures/entity/zombie/husk.png"], (8.0 / 64.0, 8.0 / 64.0, 8.0 / 64.0, 8.0 / 64.0)),
            "drowned" => (&["assets/minecraft/textures/entity/zombie/drowned.png"], (8.0 / 64.0, 8.0 / 64.0, 8.0 / 64.0, 8.0 / 64.0)),
            "skeleton" => (&["assets/minecraft/textures/entity/skeleton/skeleton.png"], (8.0 / 64.0, 8.0 / 32.0, 8.0 / 64.0, 8.0 / 32.0)),
            "stray" => (&["assets/minecraft/textures/entity/skeleton/stray.png"], (8.0 / 64.0, 8.0 / 32.0, 8.0 / 64.0, 8.0 / 32.0)),
            "wither_skeleton" => (&["assets/minecraft/textures/entity/skeleton/wither_skeleton.png"], (8.0 / 64.0, 8.0 / 32.0, 8.0 / 64.0, 8.0 / 32.0)),
            "enderman" => (&["assets/minecraft/textures/entity/enderman/enderman.png"], (8.0 / 64.0, 8.0 / 32.0, 8.0 / 64.0, 8.0 / 32.0)),
            "spider" => (&["assets/minecraft/textures/entity/spider/spider.png"], (40.0 / 64.0, 12.0 / 32.0, 8.0 / 64.0, 8.0 / 32.0)),
            "cave_spider" => (&["assets/minecraft/textures/entity/spider/cave_spider.png"], (40.0 / 64.0, 12.0 / 32.0, 8.0 / 64.0, 8.0 / 32.0)),
            "villager" => (&["assets/minecraft/textures/entity/villager/villager.png"], (8.0 / 64.0, 8.0 / 64.0, 8.0 / 64.0, 10.0 / 64.0)),
            "wandering_trader" => (&["assets/minecraft/textures/entity/wandering_trader.png"], (8.0 / 64.0, 8.0 / 64.0, 8.0 / 64.0, 10.0 / 64.0)),
            "witch" => (&["assets/minecraft/textures/entity/witch.png"], (8.0 / 64.0, 8.0 / 128.0, 8.0 / 64.0, 10.0 / 128.0)),
            "pig" => (&["assets/minecraft/textures/entity/pig/pig.png", "assets/minecraft/textures/entity/pig/temperate_pig.png"], (8.0 / 64.0, 8.0 / 32.0, 8.0 / 64.0, 8.0 / 32.0)),
            "cow" => (&["assets/minecraft/textures/entity/cow/cow.png", "assets/minecraft/textures/entity/cow/temperate_cow.png"], (6.0 / 64.0, 6.0 / 32.0, 8.0 / 64.0, 8.0 / 32.0)),
            "mooshroom" => (&["assets/minecraft/textures/entity/cow/red_mooshroom.png"], (6.0 / 64.0, 6.0 / 32.0, 8.0 / 64.0, 8.0 / 32.0)),
            "sheep" => (&["assets/minecraft/textures/entity/sheep/sheep.png"], (8.0 / 64.0, 8.0 / 32.0, 6.0 / 64.0, 6.0 / 32.0)),
            "chicken" => (&["assets/minecraft/textures/entity/chicken.png", "assets/minecraft/textures/entity/chicken/temperate_chicken.png"], (3.0 / 64.0, 3.0 / 32.0, 4.0 / 64.0, 6.0 / 32.0)),
            "wolf" => (&["assets/minecraft/textures/entity/wolf/wolf.png"], (4.0 / 64.0, 4.0 / 32.0, 6.0 / 64.0, 6.0 / 32.0)),
            "slime" => (&["assets/minecraft/textures/entity/slime/slime.png"], (8.0 / 64.0, 8.0 / 32.0, 8.0 / 64.0, 8.0 / 32.0)),
            "ghast" => (&["assets/minecraft/textures/entity/ghast/ghast.png"], (16.0 / 64.0, 16.0 / 32.0, 16.0 / 64.0, 16.0 / 32.0)),
            "blaze" => (&["assets/minecraft/textures/entity/blaze.png"], (8.0 / 64.0, 8.0 / 32.0, 8.0 / 64.0, 8.0 / 32.0)),
            "iron_golem" => (&["assets/minecraft/textures/entity/iron_golem/iron_golem.png"], (8.0 / 128.0, 8.0 / 128.0, 8.0 / 128.0, 10.0 / 128.0)),
            "bee" => (&["assets/minecraft/textures/entity/bee/bee.png"], (10.0 / 64.0, 10.0 / 64.0, 7.0 / 64.0, 7.0 / 64.0)),
            "piglin" => (&["assets/minecraft/textures/entity/piglin/piglin.png"], (8.0 / 64.0, 8.0 / 64.0, 10.0 / 64.0, 8.0 / 64.0)),
            "zombified_piglin" | "zombie_pigman" => (&["assets/minecraft/textures/entity/piglin/zombified_piglin.png", "assets/minecraft/textures/entity/zombie_pigman.png"], (8.0 / 64.0, 8.0 / 64.0, 10.0 / 64.0, 8.0 / 64.0)),
            "player" => (&["assets/minecraft/textures/entity/player/wide/steve.png", "assets/minecraft/textures/entity/steve.png"], (8.0 / 64.0, 8.0 / 64.0, 8.0 / 64.0, 8.0 / 64.0)),
            _ => return None,
        };

        let crop_face = |img: image::DynamicImage| -> RgbaImage {
            let rgba = img.to_rgba8();
            let w = rgba.width() as f32;
            let h = rgba.height() as f32;
            let x = (uv_box.0 * w)
                .round()
                .clamp(0.0, rgba.width().saturating_sub(1) as f32) as u32;
            let y = (uv_box.1 * h)
                .round()
                .clamp(0.0, rgba.height().saturating_sub(1) as f32) as u32;
            let cw = (uv_box.2 * w)
                .round()
                .max(1.0)
                .min((rgba.width() - x) as f32) as u32;
            let ch = (uv_box.3 * h)
                .round()
                .max(1.0)
                .min((rgba.height() - y) as f32) as u32;
            let sub = image::imageops::crop_imm(&rgba, x, y, cw, ch).to_image();
            image::imageops::resize(&sub, 16, 16, FilterType::Nearest)
        };

        if pack_path.is_dir() {
            for &rel in candidates {
                let p = pack_path.join(rel);
                if let Ok(img) = image::open(&p) {
                    return Some(crop_face(img));
                }
            }
        } else if pack_path.is_file()
            && let Ok(file) = File::open(pack_path)
            && let Ok(mut archive) = ZipArchive::new(file)
        {
            for &entry_path in candidates {
                if let Ok(mut entry) = archive.by_name(entry_path) {
                    let mut buf = Vec::new();
                    if entry.read_to_end(&mut buf).is_ok()
                        && let Ok(img) = image::load_from_memory(&buf)
                    {
                        return Some(crop_face(img));
                    }
                }
            }
        }
        None
    }
}

fn load_pack_block_textures(path: &Path) -> HashMap<String, RgbaImage> {
    let mut out = HashMap::new();
    if path.is_dir() {
        for sub in ["assets/minecraft/textures/blocks", "assets/minecraft/textures/block"] {
            let dir = path.join(sub);
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension().and_then(|e| e.to_str()) == Some("png")
                        && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
                        && let Ok(img) = image::open(&p)
                    {
                        let mut rgba = img.to_rgba8();
                        if rgba.height() > rgba.width() && rgba.width() > 0 {
                            rgba = image::imageops::crop_imm(&rgba, 0, 0, rgba.width(), rgba.width())
                                .to_image();
                        }
                        out.insert(stem.to_string(), rgba);
                    }
                }
            }
        }
    } else if path.is_file()
        && let Ok(file) = File::open(path)
        && let Ok(mut archive) = ZipArchive::new(file)
    {
        for i in 0..archive.len() {
            if let Ok(mut entry) = archive.by_index(i) {
                let name = entry.name().to_string();
                let stem = name
                    .strip_prefix("assets/minecraft/textures/blocks/")
                    .or_else(|| name.strip_prefix("assets/minecraft/textures/block/"))
                    .and_then(|s| s.strip_suffix(".png"));
                if let Some(stem) = stem
                    && !stem.contains('/')
                {
                    let mut buf = Vec::new();
                    if entry.read_to_end(&mut buf).is_ok()
                        && let Ok(img) = image::load_from_memory(&buf)
                    {
                        let mut rgba = img.to_rgba8();
                        if rgba.height() > rgba.width() && rgba.width() > 0 {
                            rgba = image::imageops::crop_imm(&rgba, 0, 0, rgba.width(), rgba.width())
                                .to_image();
                        }
                        out.insert(stem.to_string(), rgba);
                    }
                }
            }
        }
    }
    out
}

/// Core subset of `terrain.png` 32x32 grid tile slots for Java Resource Pack overlays.
fn pack_texture_slots() -> &'static [(&'static str, [u8; 2])] {
    &[
        ("grass_top", [0, 0]),
        ("stone", [1, 0]),
        ("dirt", [2, 0]),
        ("grass_side", [3, 0]),
        ("planks_oak", [4, 0]),
        ("stone_slab_side", [5, 0]),
        ("stone_slab_top", [6, 0]),
        ("brick", [7, 0]),
        ("tnt_side", [8, 0]),
        ("tnt_top", [9, 0]),
        ("tnt_bottom", [10, 0]),
        ("cobblestone", [0, 1]),
        ("bedrock", [1, 1]),
        ("sand", [2, 1]),
        ("gravel", [3, 1]),
        ("log_oak", [4, 1]),
        ("log_oak_top", [5, 1]),
        ("iron_block", [6, 1]),
        ("gold_block", [7, 1]),
        ("diamond_block", [8, 1]),
        ("emerald_block", [9, 1]),
        ("redstone_block", [10, 1]),
        ("gold_ore", [0, 2]),
        ("iron_ore", [1, 2]),
        ("coal_ore", [2, 2]),
        ("bookshelf", [3, 2]),
        ("cobblestone_mossy", [4, 2]),
        ("obsidian", [5, 2]),
        ("sponge", [0, 3]),
        ("glass", [1, 3]),
        ("diamond_ore", [2, 3]),
        ("redstone_ore", [3, 3]),
        ("leaves_oak", [4, 3]),
        ("stonebrick", [6, 3]),
        ("wool_colored_white", [0, 4]),
        ("snow", [2, 4]),
        ("ice", [3, 4]),
        ("netherrack", [7, 6]),
        ("soul_sand", [8, 6]),
        ("glowstone", [9, 6]),
        ("water_still", [13, 12]),
        ("lava_still", [13, 14]),
    ]
}

fn fill_atlas_tile(rgba: &mut RgbaImage, tx: u32, ty: u32, color: [u8; 4]) {
    let x0 = tx * TILE_SIZE;
    let y0 = ty * TILE_SIZE;
    if x0 + TILE_SIZE > rgba.width() || y0 + TILE_SIZE > rgba.height() {
        return;
    }
    let px = image::Rgba(color);
    for py in y0..(y0 + TILE_SIZE) {
        for pxx in x0..(x0 + TILE_SIZE) {
            rgba.put_pixel(pxx, py, px);
        }
    }
}

fn mix_toward_white(rgb: [u8; 3], t: f32, alpha: u8) -> [u8; 4] {
    let blend = |c: u8| -> u8 { ((c as f32) + (255.0 - c as f32) * t).round().clamp(0.0, 255.0) as u8 };
    [blend(rgb[0]), blend(rgb[1]), blend(rgb[2]), alpha]
}

fn paint_clear_glass_body_tile(
    rgba: &mut RgbaImage,
    tx: u32,
    ty: u32,
    body: [u8; 4],
    tick: [u8; 4],
) {
    let x0 = tx * TILE_SIZE;
    let y0 = ty * TILE_SIZE;
    if x0 + TILE_SIZE > rgba.width() || y0 + TILE_SIZE > rgba.height() {
        return;
    }
    for dy in 0..TILE_SIZE {
        for dx in 0..TILE_SIZE {
            let color = if matches!((dx, dy), (2, 3) | (3, 2) | (12, 13) | (13, 12)) {
                tick
            } else {
                body
            };
            rgba.put_pixel(x0 + dx, y0 + dy, image::Rgba(color));
        }
    }
}

/// Samples the pure interior tint color of a stained glass tile, ignoring border pixels
/// and bright diagonal reflection streaks.
fn sample_clean_stained_glass_color(rgba: &RgbaImage, tx: u32, ty: u32) -> [u8; 4] {
    let x0 = tx * TILE_SIZE;
    let y0 = ty * TILE_SIZE;
    if x0 + TILE_SIZE > rgba.width() || y0 + TILE_SIZE > rgba.height() {
        return [215, 238, 248, 88];
    }

    let mut counts: Vec<([u8; 4], u32)> = Vec::new();
    let mut sum_r = 0u64;
    let mut sum_g = 0u64;
    let mut sum_b = 0u64;
    let mut sum_a = 0u64;
    let mut sum_n = 0u64;

    for dy in 2..14 {
        for dx in 2..14 {
            let p = rgba.get_pixel(x0 + dx, y0 + dy).0;
            if p[3] == 0 {
                continue;
            }
            if let Some((_, cnt)) = counts.iter_mut().find(|(c, _)| *c == p) {
                *cnt += 1;
            } else {
                counts.push((p, 1));
            }
            sum_r += p[0] as u64;
            sum_g += p[1] as u64;
            sum_b += p[2] as u64;
            sum_a += p[3] as u64;
            sum_n += 1;
        }
    }

    let best = counts
        .into_iter()
        .max_by_key(|&(_, cnt)| cnt)
        .filter(|&(_, cnt)| cnt >= 8)
        .map(|(p, _)| p)
        .unwrap_or_else(|| {
            if let Some(r) = sum_r.checked_div(sum_n) {
                [
                    r as u8,
                    (sum_g / sum_n.max(1)) as u8,
                    (sum_b / sum_n.max(1)) as u8,
                    (sum_a / sum_n.max(1)) as u8,
                ]
            } else {
                [215, 238, 248, 88]
            }
        });

    let alpha = if (32..=170).contains(&best[3]) {
        best[3]
    } else {
        96
    };
    [best[0], best[1], best[2], alpha]
}
