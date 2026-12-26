use crate::mc_assets::{
    InstalledMcAssets, build_dynamic_atlas_from_archive, default_mc_assets_dir,
    paint_missing_checkerboard, paint_special_block_tile,
};
use image::{RgbaImage, imageops::FilterType};
use mcedit_core::{
    BlockMeta, BlockRegistry, BlockShape, BlockStateId, Face, MODERN_TILE_SPECS, TilePattern,
    TileSynth, TintKind,
};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

pub const ATLAS_SIZE: u32 = 1024;
pub const TILE_SIZE: u32 = 16;
pub const GRID_DIM: u32 = ATLAS_SIZE / TILE_SIZE; // 64 (4,096 tiles)
/// Reserved atlas slot for genuinely unknown/unregistered blocks (`?`).
pub const UNKNOWN_BLOCK_TILE: [u8; 2] = [0, 21];
/// Reserved atlas slot for known special/block-entity blocks without a dedicated texture.
pub const SPECIAL_BLOCK_TILE: [u8; 2] = [1, 21];
/// Reserved atlas slot filled with pure white when Clear Glass is active, used for connected 1px outer borders.
pub const CLEAR_GLASS_BORDER_TILE: [u8; 2] = [63, 63];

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
/// already-colored dirt/grass-trim side faces on `minecraft:grass` / `minecraft:grass_block`).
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
    pub barrier_glass_style: bool,
    /// Installed Mojang version used to build this atlas, or `None` when using offline fallback.
    pub source_version: Option<String>,
    /// True if official 1.12.2 Old Textures were overlaid onto this atlas.
    pub using_old_textures: bool,
}

impl TextureAtlas {
    /// Generates a 100% procedural offline fallback 64x64 atlas from `BlockRegistry` metadata
    /// (zero Mojang textures embedded in the binary).
    pub fn fallback_atlas(reg: &BlockRegistry) -> Self {
        let mut rgba = RgbaImage::new(ATLAS_SIZE, ATLAS_SIZE);
        paint_missing_checkerboard(&mut rgba, 0, 21, TILE_SIZE);
        paint_special_block_tile(&mut rgba, 1, 21, TILE_SIZE);
        fill_atlas_tile(
            &mut rgba,
            CLEAR_GLASS_BORDER_TILE[0] as u32,
            CLEAR_GLASS_BORDER_TILE[1] as u32,
            [255, 255, 255, 255],
        );

        let mut painted = HashSet::<[u8; 2]>::new();
        painted.insert([0, 21]);
        painted.insert(CLEAR_GLASS_BORDER_TILE);

        // 1. Paint procedural tiles for every block face in the registry
        for id in reg.all_ids() {
            let meta = reg.get_meta(id);
            if meta.is_air {
                continue;
            }
            let state = reg.get_state(id);
            for face in Face::ALL {
                let slot = meta.face_tiles[face.index()];
                if slot[0] as u32 >= GRID_DIM || slot[1] as u32 >= GRID_DIM {
                    continue;
                }
                if !painted.insert(slot) {
                    continue;
                }
                paint_fallback_block_tile(&mut rgba, slot, meta, &state.name, face);
            }
        }

        // 2. Paint dedicated procedural patterns for MODERN_TILE_SPECS slots
        synthesize_modern_fallback_tiles(&mut rgba);

        Self {
            rgba,
            clear_glass: false,
            barrier_glass_style: false,
            source_version: None,
            using_old_textures: false,
        }
    }

    /// Loads the active atlas from `mc_assets_dir` (if downloaded), overlaid with optional 1.12.2
    /// Old Textures, optional user custom Resource Pack, optional connected Clear Glass, and
    /// optional glass-like Barrier rendering.
    /// Falls back cleanly to `Self::fallback_atlas(reg)` when no Mojang assets are installed yet.
    pub fn load_with_mc_assets(
        reg: &mut BlockRegistry,
        mc_assets_dir: &Path,
        use_old_textures: bool,
        resource_pack: Option<&Path>,
        clear_glass: bool,
        barrier_glass_style: bool,
    ) -> Self {
        let installed = InstalledMcAssets::load(mc_assets_dir);
        let mut atlas = if let Some(modern_zip) = installed.modern_archive_path(mc_assets_dir) {
            let old_zip = if use_old_textures {
                installed.old_archive_path(mc_assets_dir)
            } else {
                None
            };
            match build_dynamic_atlas_from_archive(
                &modern_zip,
                old_zip.as_deref(),
                resource_pack,
                ATLAS_SIZE,
                TILE_SIZE,
                GRID_DIM,
                CLEAR_GLASS_BORDER_TILE,
            ) {
                Ok(built) => {
                    reg.apply_dynamic_atlas(&built.visuals);
                    Self {
                        rgba: built.rgba,
                        clear_glass: false,
                        barrier_glass_style: false,
                        source_version: installed.modern_version,
                        using_old_textures: old_zip.is_some(),
                    }
                }
                Err(e) => {
                    eprintln!("warning: failed to load cached Mojang assets ({e}); using offline fallback");
                    reg.reset_to_fallback_tiles();
                    Self::fallback_with_optional_pack(reg, resource_pack)
                }
            }
        } else {
            reg.reset_to_fallback_tiles();
            Self::fallback_with_optional_pack(reg, resource_pack)
        };

        if clear_glass {
            atlas.apply_clear_glass(reg);
        }
        if barrier_glass_style {
            atlas.apply_barrier_glass_style(reg);
        }
        atlas
    }

    /// Loads from the default shared Mojang assets cache directory (`default_mc_assets_dir()`).
    pub fn load_from_default_cache(
        reg: &mut BlockRegistry,
        use_old_textures: bool,
        resource_pack: Option<&Path>,
        clear_glass: bool,
        barrier_glass_style: bool,
    ) -> Self {
        let dir = default_mc_assets_dir();
        Self::load_with_mc_assets(
            reg,
            &dir,
            use_old_textures,
            resource_pack,
            clear_glass,
            barrier_glass_style,
        )
    }

    /// Builds a pure offline fallback atlas (with optional custom resource pack overlay & clear glass).
    pub fn load_offline_fallback(
        reg: &BlockRegistry,
        resource_pack: Option<&Path>,
        clear_glass: bool,
    ) -> Self {
        let mut atlas = Self::fallback_with_optional_pack(reg, resource_pack);
        if clear_glass {
            atlas.apply_clear_glass(reg);
        }
        atlas
    }

    fn fallback_with_optional_pack(reg: &BlockRegistry, resource_pack: Option<&Path>) -> Self {
        let mut atlas = Self::fallback_atlas(reg);
        let Some(pack_path) = resource_pack else {
            return atlas;
        };
        let pack_map = load_pack_block_textures(pack_path);
        if pack_map.is_empty() {
            return atlas;
        }
        let mut overlay_slot = |slot: [u8; 2], tile_img: &RgbaImage| {
            let px = (slot[0] as u32) * TILE_SIZE;
            let py = (slot[1] as u32) * TILE_SIZE;
            if px + TILE_SIZE <= ATLAS_SIZE && py + TILE_SIZE <= ATLAS_SIZE {
                let resized =
                    image::imageops::resize(tile_img, TILE_SIZE, TILE_SIZE, FilterType::Nearest);
                image::imageops::replace(&mut atlas.rgba, &resized, px as i64, py as i64);
            }
        };
        // Overlay all registry blocks matching modern block stem (works for pre-1.13 & modern packs)
        for id in reg.all_ids() {
            let meta = reg.get_meta(id);
            if meta.is_air {
                continue;
            }
            let state = reg.get_state(id);
            let canonical = mcedit_core::canonical_modern_block_name(
                state,
                meta.legacy_id.map(|(_, d)| d),
            );
            if let Some(img) = pack_map.get(&canonical) {
                overlay_slot(meta.face_tiles[Face::North.index()], img);
                if meta.face_tiles[Face::Up.index()] == meta.face_tiles[Face::North.index()] {
                    overlay_slot(meta.face_tiles[Face::Up.index()], img);
                }
            }
            let top_key = format!("{canonical}_top");
            if let Some(img) = pack_map.get(&top_key) {
                overlay_slot(meta.face_tiles[Face::Up.index()], img);
            }
            let side_key = format!("{canonical}_side");
            if let Some(img) = pack_map.get(&side_key) {
                overlay_slot(meta.face_tiles[Face::North.index()], img);
            }
        }
        for spec in MODERN_TILE_SPECS {
            if let Some(tile_img) = pack_map.get(spec.pack_stem) {
                overlay_slot(spec.slot, tile_img);
            }
        }
        atlas
    }

    /// Replaces every glass and stained-glass tile referenced in `reg` with clean borderless
    /// translucent textures plus minimal subtle corner shine ticks (connected 1px outer borders
    /// are emitted by the mesher using `CLEAR_GLASS_BORDER_TILE`).
    pub fn apply_clear_glass(&mut self, reg: &BlockRegistry) {
        self.clear_glass = true;
        fill_atlas_tile(
            &mut self.rgba,
            CLEAR_GLASS_BORDER_TILE[0] as u32,
            CLEAR_GLASS_BORDER_TILE[1] as u32,
            [255, 255, 255, 255],
        );

        let mut processed_body = HashSet::<[u8; 2]>::new();
        let mut processed_rim = HashSet::<[u8; 2]>::new();

        for id in reg.all_ids() {
            let meta = reg.get_meta(id);
            if !meta.is_glass {
                continue;
            }
            let name = &reg.get_state(id).name;
            let slug = name.strip_prefix("minecraft:").unwrap_or(name);
            let is_plain = slug == "glass" || slug == "glass_pane";
            let is_pane = meta.shape == BlockShape::Pane;

            let side_tile = meta.face_tiles[Face::North.index()];
            let top_tile = meta.face_tiles[Face::Up.index()];

            if processed_body.insert(side_tile) {
                if is_plain {
                    paint_clear_glass_body_tile(
                        &mut self.rgba,
                        side_tile[0] as u32,
                        side_tile[1] as u32,
                        [215, 238, 248, 48],
                        [248, 253, 255, 145],
                    );
                } else {
                    let [r, g, b, a] = sample_clean_stained_glass_color(
                        &self.rgba,
                        side_tile[0] as u32,
                        side_tile[1] as u32,
                        [meta.map_color[0], meta.map_color[1], meta.map_color[2]],
                    );
                    let body_a = a.clamp(44, 125);
                    let tick = mix_toward_white([r, g, b], 0.65, body_a.saturating_add(70).min(175));
                    paint_clear_glass_body_tile(
                        &mut self.rgba,
                        side_tile[0] as u32,
                        side_tile[1] as u32,
                        [r, g, b, body_a],
                        tick,
                    );
                }
            }

            if is_pane && top_tile != side_tile && processed_rim.insert(top_tile) {
                if is_plain {
                    fill_atlas_tile(
                        &mut self.rgba,
                        top_tile[0] as u32,
                        top_tile[1] as u32,
                        [215, 238, 248, 120],
                    );
                } else {
                    let [r, g, b, a] = sample_clean_stained_glass_color(
                        &self.rgba,
                        side_tile[0] as u32,
                        side_tile[1] as u32,
                        [meta.map_color[0], meta.map_color[1], meta.map_color[2]],
                    );
                    let body_a = a.clamp(44, 125);
                    fill_atlas_tile(
                        &mut self.rgba,
                        top_tile[0] as u32,
                        top_tile[1] as u32,
                        [r, g, b, body_a.saturating_add(45).min(185)],
                    );
                }
            }
        }
    }

    /// Replaces barrier block tiles with a clean glass-like translucent red tint + subtle ticks
    /// (connected red outer borders are emitted by the mesher when `barrier_glass_style` is enabled).
    pub fn apply_barrier_glass_style(&mut self, reg: &BlockRegistry) {
        self.barrier_glass_style = true;
        fill_atlas_tile(
            &mut self.rgba,
            CLEAR_GLASS_BORDER_TILE[0] as u32,
            CLEAR_GLASS_BORDER_TILE[1] as u32,
            [255, 255, 255, 255],
        );
        let mut done = HashSet::<[u8; 2]>::new();
        for id in reg.all_ids() {
            let meta = reg.get_meta(id);
            if !meta.is_barrier {
                continue;
            }
            for tile in meta.face_tiles {
                if done.insert(tile) {
                    paint_clear_glass_body_tile(
                        &mut self.rgba,
                        tile[0] as u32,
                        tile[1] as u32,
                        [220, 48, 48, 62],
                        [255, 130, 130, 175],
                    );
                }
            }
        }
    }

    /// Computes exact per-face average colors for every registered `BlockStateId` directly
    /// from the pixels in this `TextureAtlas` multiplied by block tint.
    pub fn build_lod_colors(&self, reg: &BlockRegistry) -> LodColorTable {
        let mut tile_avgs = vec![[128u8, 128, 128, 255]; (GRID_DIM * GRID_DIM) as usize];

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

                tile_avgs[(ty * GRID_DIM + tx) as usize] = if cnt_tr > cnt_op * 2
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
                    [meta.map_color[0], meta.map_color[1], meta.map_color[2], 255]
                } else {
                    let tx = (tile[0] as u32).min(GRID_DIM - 1);
                    let ty = (tile[1] as u32).min(GRID_DIM - 1);
                    tile_avgs[(ty * GRID_DIM + tx) as usize]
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
                    (self.clear_glass && meta.is_glass && !meta.is_translucent)
                        || (self.barrier_glass_style && meta.is_barrier);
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
                is_translucent: meta.is_translucent
                    || (self.clear_glass && meta.is_glass)
                    || (self.barrier_glass_style && meta.is_barrier),
            });
        }

        LodColorTable { entries }
    }

    #[inline]
    pub fn tile_uv(tile: [u8; 2]) -> [f32; 4] {
        let u0 = (tile[0] as f32) / (GRID_DIM as f32);
        let v0 = (tile[1] as f32) / (GRID_DIM as f32);
        let step = 1.0 / (GRID_DIM as f32);
        let eps = 0.00005;
        [u0 + eps, v0 + eps, u0 + step - eps, v0 + step - eps]
    }

    /// Returns atlas UVs cropped to a block-local sub-rectangle `[su0, sv0, su1, sv1]` in `[0.0..=1.0]`
    /// within `tile`, clamped slightly inside the tile bounds to prevent atlas bleed.
    #[inline]
    pub fn tile_sub_uv(tile: [u8; 2], sub: [f32; 4]) -> [f32; 4] {
        let base_u = (tile[0] as f32) / (GRID_DIM as f32);
        let base_v = (tile[1] as f32) / (GRID_DIM as f32);
        let step = 1.0 / (GRID_DIM as f32);
        let eps = 0.00005;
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
    /// `tile * 32.0 + 2.0 + local_span` (`>= 2.0`) which `terrain.wgsl` repeats per block on the 64x64 grid.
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

    /// Loads a 16x16 mob/entity face icon from (in priority order):
    /// 1. User custom resource pack (if provided)
    /// 2. Cached 1.12.2 Old Textures archive (if `use_old_textures`)
    /// 3. Cached modern Mojang assets archive
    pub fn load_entity_face(
        pack_path: Option<&Path>,
        mc_assets_dir: &Path,
        use_old_textures: bool,
        slug: &str,
    ) -> Option<RgbaImage> {
        if let Some(pp) = pack_path
            && let Some(img) = Self::load_entity_face_from_resource_pack(pp, slug)
        {
            return Some(img);
        }
        let installed = InstalledMcAssets::load(mc_assets_dir);
        if use_old_textures
            && let Some(old_zip) = installed.old_archive_path(mc_assets_dir)
            && let Some(img) = Self::load_entity_face_from_resource_pack(&old_zip, slug)
        {
            return Some(img);
        }
        if let Some(modern_zip) = installed.modern_archive_path(mc_assets_dir) {
            return Self::load_entity_face_from_resource_pack(&modern_zip, slug);
        }
        None
    }

    /// Attempts to extract a 16x16 mob/entity face icon from a loaded Minecraft resource pack
    /// or asset archive (`.zip` or unpacked directory), normalizing UV bounds for any resolution.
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
    let mut insert_img = |stem: &str, is_legacy: bool, mut rgba: RgbaImage| {
        if rgba.height() > rgba.width() && rgba.width() > 0 {
            rgba = image::imageops::crop_imm(&rgba, 0, 0, rgba.width(), rgba.width()).to_image();
        }
        if is_legacy {
            for modern in crate::mc_assets::map_1122_stem_to_modern(stem) {
                out.insert(modern, rgba.clone());
            }
        }
        out.insert(stem.to_string(), rgba);
    };
    if path.is_dir() {
        for (sub, is_legacy) in [
            ("assets/minecraft/textures/blocks", true),
            ("assets/minecraft/textures/block", false),
        ] {
            let dir = path.join(sub);
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension().and_then(|e| e.to_str()) == Some("png")
                        && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
                        && let Ok(img) = image::open(&p)
                    {
                        insert_img(stem, is_legacy, img.to_rgba8());
                    }
                }
            }
        }
    } else if path.is_file()
        && let Ok(file) = File::open(path)
        && let Ok(mut archive) = ZipArchive::new(file)
    {
        let mut buf = Vec::new();
        for pass_legacy in [true, false] {
            let marker = if pass_legacy {
                "assets/minecraft/textures/blocks/"
            } else {
                "assets/minecraft/textures/block/"
            };
            for i in 0..archive.len() {
                let Ok(mut entry) = archive.by_index(i) else {
                    continue;
                };
                if entry.is_dir() {
                    continue;
                }
                let name = entry.name().to_string();
                let Some(pos) = name.find(marker) else {
                    continue;
                };
                let rest = &name[pos + marker.len()..];
                let Some(stem) = rest.strip_suffix(".png") else {
                    continue;
                };
                if !stem.contains('/') {
                    buf.clear();
                    if entry.read_to_end(&mut buf).is_ok()
                        && let Ok(img) = image::load_from_memory(&buf)
                    {
                        insert_img(stem, pass_legacy, img.to_rgba8());
                    }
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 100% Procedural Offline Fallback Tile Generator (Zero Embedded Mojang Art)
// ---------------------------------------------------------------------------

#[inline]
fn hash_noise(x: u32, y: u32, seed: u32) -> f32 {
    let mut h = x
        .wrapping_mul(374_761_393)
        .wrapping_add(y.wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(2_246_822_519));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    ((h & 0xFF) as f32 / 255.0) * 2.0 - 1.0
}

#[inline]
fn shade_rgb(rgb: [u8; 3], delta: f32) -> [u8; 3] {
    let k = 1.0 + delta;
    [
        ((rgb[0] as f32) * k).clamp(0.0, 255.0) as u8,
        ((rgb[1] as f32) * k).clamp(0.0, 255.0) as u8,
        ((rgb[2] as f32) * k).clamp(0.0, 255.0) as u8,
    ]
}

fn paint_fallback_block_tile(
    rgba: &mut RgbaImage,
    slot: [u8; 2],
    meta: &BlockMeta,
    name: &str,
    face: Face,
) {
    let x0 = (slot[0] as u32) * TILE_SIZE;
    let y0 = (slot[1] as u32) * TILE_SIZE;
    let seed = (slot[0] as u32) * 73 + (slot[1] as u32) * 197;
    let slug = name.strip_prefix("minecraft:").unwrap_or(name);

    // Classic red circle-slash icon for original-style Barrier blocks in offline fallback
    if meta.is_barrier {
        for dy in 0..TILE_SIZE {
            for dx in 0..TILE_SIZE {
                let cx = dx as f32 - 7.5;
                let cy = dy as f32 - 7.5;
                let r = (cx * cx + cy * cy).sqrt();
                let ring = (5.0..=7.2).contains(&r);
                let slash = r <= 6.2 && (cx - cy).abs() <= 1.35;
                let px = if ring || slash {
                    [232, 36, 36, 255]
                } else {
                    [0, 0, 0, 0]
                };
                rgba.put_pixel(x0 + dx, y0 + dy, image::Rgba(px));
            }
        }
        return;
    }

    // Tinted grass top / leaves / vines use neutral grayscale so mesher tint produces the right color
    let is_tinted = should_tint_face(meta, face);
    let base = if is_tinted {
        [152, 152, 152]
    } else if slug == "grass" || slug == "grass_block" {
        [134, 96, 67]
    } else {
        [meta.map_color[0], meta.map_color[1], meta.map_color[2]]
    };

    let is_grass_side = (slug == "grass" || slug == "grass_block")
        && !matches!(face, Face::Up | Face::Down);

    for dy in 0..TILE_SIZE {
        for dx in 0..TILE_SIZE {
            let n = hash_noise(dx, dy, seed) * 0.11;
            let on_edge = dx == 0 || dx == 15 || dy == 0 || dy == 15;

            let px: [u8; 4] = if meta.is_glass {
                let is_plain = slug == "glass" || slug == "glass_pane";
                let col = if is_plain { [215, 238, 248] } else { base };
                if on_edge {
                    let c = shade_rgb(col, 0.12);
                    [c[0], c[1], c[2], 220]
                } else if matches!((dx, dy), (2, 3) | (3, 2) | (12, 13) | (13, 12)) {
                    [245, 250, 255, 175]
                } else {
                    [col[0], col[1], col[2], if is_plain { 28 } else { 110 }]
                }
            } else if meta.is_liquid {
                let wave = (((dx + dy * 2) % 6) == 0) as i32 as f32 * 0.08;
                let c = shade_rgb(base, n * 0.5 + wave);
                [c[0], c[1], c[2], 195]
            } else if meta.shape == BlockShape::Leaves {
                let hole = (dx * 5 + dy * 7 + seed).is_multiple_of(7);
                if hole {
                    [0, 0, 0, 0]
                } else {
                    let c = shade_rgb(base, n * 1.4);
                    [c[0], c[1], c[2], 255]
                }
            } else if matches!(meta.shape, BlockShape::CrossPlant | BlockShape::Torch) {
                let cx = (dx as i32 - 7).abs();
                let stem = dy >= 8 && cx <= 1;
                let crown = (3..=10).contains(&dy) && cx <= (11 - dy as i32).min(4);
                if stem || crown {
                    let c = shade_rgb(base, n);
                    [c[0], c[1], c[2], 255]
                } else {
                    [0, 0, 0, 0]
                }
            } else if is_grass_side {
                let fringe = 3 + ((dx * 5 + 3) % 3);
                let col = if dy < fringe { [98, 152, 62] } else { base };
                let c = shade_rgb(col, n);
                [c[0], c[1], c[2], 255]
            } else if slug.contains("brick") {
                let mortar = dy % 4 == 0 || ((dx + (dy / 4) * 4) % 8 == 0);
                let c = shade_rgb(base, if mortar { -0.22 } else { n });
                [c[0], c[1], c[2], 255]
            } else if slug.contains("plank") || slug.contains("wood") {
                let seam = dy % 4 == 0 || (dx == 0 && (dy / 4) % 2 == 0) || (dx == 8 && (dy / 4) % 2 == 1);
                let c = shade_rgb(base, if seam { -0.18 } else { n * 0.7 });
                [c[0], c[1], c[2], 255]
            } else if slug.contains("log") && !matches!(face, Face::Up | Face::Down) {
                let bark = dx % 3 == 0;
                let c = shade_rgb(base, if bark { -0.15 } else { n });
                [c[0], c[1], c[2], 255]
            } else {
                let edge_bump = if on_edge { -0.05 } else { 0.0 };
                let c = shade_rgb(base, n + edge_bump);
                [c[0], c[1], c[2], 255]
            };

            rgba.put_pixel(x0 + dx, y0 + dy, image::Rgba(px));
        }
    }
}

fn synthesize_modern_fallback_tiles(rgba: &mut RgbaImage) {
    for spec in MODERN_TILE_SPECS {
        let dst_x = (spec.slot[0] as u32) * TILE_SIZE;
        let dst_y = (spec.slot[1] as u32) * TILE_SIZE;
        if dst_x + TILE_SIZE > ATLAS_SIZE || dst_y + TILE_SIZE > ATLAS_SIZE {
            continue;
        }
        let seed = (spec.slot[0] as u32) * 31 + (spec.slot[1] as u32) * 131;
        match spec.synth {
            TileSynth::Recolor { tint, .. } => {
                paint_procedural_grain(rgba, dst_x, dst_y, tint, seed);
            }
            TileSynth::Ore {
                base_tint,
                ore_color,
                ..
            } => {
                for dy in 0..TILE_SIZE {
                    for dx in 0..TILE_SIZE {
                        let n = hash_noise(dx, dy, seed) * 0.1;
                        let ore_spot = ((dx * 7 + dy * 13 + seed) % 17) < 3
                            && (2..14).contains(&dx)
                            && (2..14).contains(&dy);
                        let rgb = shade_rgb(if ore_spot { ore_color } else { base_tint }, n);
                        rgba.put_pixel(dst_x + dx, dst_y + dy, image::Rgba([rgb[0], rgb[1], rgb[2], 255]));
                    }
                }
            }
            TileSynth::TopBand {
                base_tint,
                top_tint,
                rows,
                ..
            } => {
                for dy in 0..TILE_SIZE {
                    for dx in 0..TILE_SIZE {
                        let n = hash_noise(dx, dy, seed) * 0.1;
                        let wavy = rows as u32 + ((dx * 3 + seed) % 3);
                        let col = if dy < wavy { top_tint } else { base_tint };
                        let rgb = shade_rgb(col, n);
                        rgba.put_pixel(dst_x + dx, dst_y + dy, image::Rgba([rgb[0], rgb[1], rgb[2], 255]));
                    }
                }
            }
            TileSynth::Pattern {
                base,
                accent,
                detail,
                kind,
            } => {
                paint_pattern_tile(rgba, dst_x, dst_y, base, accent, detail, kind, seed);
            }
        }
    }
}

fn paint_procedural_grain(rgba: &mut RgbaImage, dst_x: u32, dst_y: u32, base: [u8; 3], seed: u32) {
    for dy in 0..TILE_SIZE {
        for dx in 0..TILE_SIZE {
            let n = hash_noise(dx, dy, seed) * 0.11;
            let rim = if dx == 0 || dx == 15 || dy == 0 || dy == 15 {
                -0.05
            } else {
                0.0
            };
            let rgb = shade_rgb(base, n + rim);
            rgba.put_pixel(dst_x + dx, dst_y + dy, image::Rgba([rgb[0], rgb[1], rgb[2], 255]));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_pattern_tile(
    rgba: &mut RgbaImage,
    dst_x: u32,
    dst_y: u32,
    base: [u8; 3],
    accent: [u8; 3],
    detail: [u8; 3],
    kind: TilePattern,
    seed: u32,
) {
    for dy in 0..TILE_SIZE {
        for dx in 0..TILE_SIZE {
            let n = hash_noise(dx, dy, seed) * 0.08;
            let on_rim2 = dx <= 1 || dx >= 14 || dy <= 1 || dy >= 14;
            let px: [u8; 4] = match kind {
                TilePattern::CutGrid => {
                    let seam = dx == 0 || dx == 8 || dy == 0 || dy == 8;
                    let hi = dx == 1 || dx == 9 || dy == 1 || dy == 9;
                    let col = if seam { accent } else if hi { detail } else { base };
                    let rgb = shade_rgb(col, n);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
                TilePattern::Grate => {
                    let bar = on_rim2 || dx == 7 || dx == 8 || dy == 7 || dy == 8;
                    if bar {
                        let col = if dx == 0 || dy == 0 || dx == 7 || dy == 7 {
                            detail
                        } else if dx == 15 || dy == 15 || dx == 8 || dy == 8 {
                            accent
                        } else {
                            base
                        };
                        let rgb = shade_rgb(col, n);
                        [rgb[0], rgb[1], rgb[2], 255]
                    } else {
                        [0, 0, 0, 0]
                    }
                }
                TilePattern::Bulb => {
                    let lamp = (5..11).contains(&dx) && (5..11).contains(&dy);
                    let rivet = (dx == 2 || dx == 13) && (dy == 2 || dy == 13);
                    let col = if lamp {
                        detail
                    } else if rivet || on_rim2 {
                        accent
                    } else {
                        base
                    };
                    let rgb = shade_rgb(col, n);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
                TilePattern::Chiseled => {
                    let d = dx.min(15 - dx).min(dy.min(15 - dy));
                    let col = match d {
                        0 | 3 | 6 => accent,
                        1 | 4 => detail,
                        _ => base,
                    };
                    let rgb = shade_rgb(col, n);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
                TilePattern::Mosaic => {
                    let qx = dx / 8;
                    let qy = dy / 8;
                    let horiz = (qx + qy) % 2 == 0;
                    let seam = if horiz { dy % 4 == 0 } else { dx % 4 == 0 };
                    let col = if seam { accent } else if dx % 8 == 0 || dy % 8 == 0 { detail } else { base };
                    let rgb = shade_rgb(col, n);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
                TilePattern::Honeycomb => {
                    let cell = (dx + (dy / 4) * 2) % 4 == 0 || dy % 4 == 0;
                    let hi = (dx + (dy / 4) * 2) % 4 == 1 && dy % 4 == 1;
                    let col = if cell { accent } else if hi { detail } else { base };
                    let rgb = shade_rgb(col, n);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
                TilePattern::Honey => {
                    let col = if on_rim2 { accent } else if dx == 2 || dy == 2 { detail } else { base };
                    let rgb = shade_rgb(col, n * 0.5);
                    [rgb[0], rgb[1], rgb[2], if on_rim2 { 235 } else { 195 }]
                }
                TilePattern::BeehiveFront => {
                    let slit = (dy == 4 || dy == 10) && (2..14).contains(&dx);
                    let seam = dy % 4 == 0;
                    let col = if slit { accent } else if seam { detail } else { base };
                    let rgb = shade_rgb(col, n);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
                TilePattern::BarrelSide => {
                    let hoop = dy == 2 || dy == 3 || dy == 12 || dy == 13;
                    let stave = dx % 4 == 0;
                    let col = if hoop { accent } else if stave { detail } else { base };
                    let rgb = shade_rgb(col, n);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
                TilePattern::BarrelTop => {
                    let rim = dx == 0 || dx == 15 || dy == 0 || dy == 15;
                    let handle = dy == 7 && (6..10).contains(&dx);
                    let col = if rim || handle { accent } else if dx % 4 == 0 { detail } else { base };
                    let rgb = shade_rgb(col, n);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
                TilePattern::MachineFront => {
                    let vent = (4..12).contains(&dx) && (9..13).contains(&dy);
                    let slot = (4..12).contains(&dx) && (4..7).contains(&dy);
                    let col = if vent {
                        accent
                    } else if slot || (on_rim2 && (dx == 1 || dy == 1)) {
                        detail
                    } else if on_rim2 {
                        accent
                    } else {
                        base
                    };
                    let rgb = shade_rgb(col, n);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
                TilePattern::WorkstationTop => {
                    let grid = (dx == 5 || dx == 10 || dy == 5 || dy == 10) && !on_rim2;
                    let col = if on_rim2 { accent } else if grid { detail } else { base };
                    let rgb = shade_rgb(col, n);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
                TilePattern::BookshelfSlots => {
                    let shelf = dy == 0 || dy == 7 || dy == 8 || dy == 15 || dx == 0 || dx == 15;
                    let divider = dx == 5 || dx == 10;
                    let col = if shelf { base } else if divider { detail } else { accent };
                    let rgb = shade_rgb(col, n);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
                TilePattern::Target => {
                    let d = (dx as i32 * 2 - 15).abs().max((dy as i32 * 2 - 15).abs());
                    let col = if d <= 2 || (7..=10).contains(&d) {
                        accent
                    } else if d >= 14 {
                        detail
                    } else {
                        base
                    };
                    let rgb = shade_rgb(col, n);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
                TilePattern::GlowBlock => {
                    let d = dx.min(15 - dx).min(dy.min(15 - dy));
                    let col = if d <= 1 { accent } else if d >= 4 { detail } else { base };
                    let rgb = shade_rgb(col, n);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
                TilePattern::DebrisSide => {
                    let band = dy == 3 || dy == 7 || dy == 11;
                    let hi = dy == 4 || dy == 8 || dy == 12;
                    let col = if band { accent } else if hi { detail } else { base };
                    let rgb = shade_rgb(col, n);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
                TilePattern::DebrisTop => {
                    let d = dx.min(15 - dx).min(dy.min(15 - dy));
                    let col = match d % 3 {
                        0 => accent,
                        1 => base,
                        _ => detail,
                    };
                    let rgb = shade_rgb(col, n);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
                TilePattern::Vein => {
                    let v = ((dx * 5 + dy * 7) ^ (dx * 3)) % 11;
                    if v < 4 {
                        let col = if v == 0 { detail } else if v == 1 { accent } else { base };
                        let rgb = shade_rgb(col, n);
                        [rgb[0], rgb[1], rgb[2], 255]
                    } else {
                        [0, 0, 0, 0]
                    }
                }
                TilePattern::PortalCore => {
                    let swirl = ((dx + dy) & 3) == 0;
                    let col = if on_rim2 { base } else if swirl { detail } else { accent };
                    let rgb = shade_rgb(col, n);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
                TilePattern::Lodestone => {
                    let d = dx.min(15 - dx).min(dy.min(15 - dy));
                    let col = if d == 0 || d == 4 {
                        accent
                    } else if d <= 3 {
                        detail
                    } else {
                        base
                    };
                    let rgb = shade_rgb(col, n);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
                TilePattern::Lantern => {
                    // Mojang `lantern.png` sprite layout:
                    // body sides (0..6, 2..9), top cap sides (1..5, 0..2), top/bottom (0..6, 9..15), chain (11..14, 1..5)
                    let in_body = dx < 6 && (2..9).contains(&dy);
                    let in_cap = (1..5).contains(&dx) && dy < 2;
                    let in_end = dx < 6 && (9..15).contains(&dy);
                    let in_chain = (11..14).contains(&dx) && (1..5).contains(&dy);
                    if in_body {
                        let frame = dx == 0 || dx == 5 || dy == 2 || dy == 8;
                        let core = (2..4).contains(&dx) && (4..7).contains(&dy);
                        let col = if frame { base } else if core { detail } else { accent };
                        let rgb = shade_rgb(col, n);
                        [rgb[0], rgb[1], rgb[2], 255]
                    } else if in_cap || in_end || in_chain {
                        let rgb = shade_rgb(base, n);
                        [rgb[0], rgb[1], rgb[2], 255]
                    } else {
                        [0, 0, 0, 0]
                    }
                }
                TilePattern::Chain => {
                    // Mojang `iron_chain.png` sprite layout: Plane A in cols 0..3, Plane B in cols 3..6
                    if dx < 6 {
                        let lx = dx % 3;
                        let link = lx == 0 || lx == 2 || (dy % 4 == 0);
                        if link {
                            let col = if lx == 0 { detail } else if lx == 2 { accent } else { base };
                            [col[0], col[1], col[2], 255]
                        } else {
                            [0, 0, 0, 0]
                        }
                    } else {
                        [0, 0, 0, 0]
                    }
                }
                TilePattern::TrialCage => {
                    let bar = on_rim2 || dx == 7 || dx == 8 || dy == 7 || dy == 8;
                    let core = (5..11).contains(&dx) && (5..11).contains(&dy);
                    let col = if core && !bar {
                        detail
                    } else if bar {
                        base
                    } else {
                        accent
                    };
                    let rgb = shade_rgb(col, n);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
                TilePattern::Shulker => {
                    let seam = dy == 10;
                    let edge = dx == 0 || dx == 15 || dy == 0 || dy == 15;
                    let col = if seam || edge { accent } else if dy < 4 { detail } else { base };
                    let rgb = shade_rgb(col, n);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
                TilePattern::CreakingHeart => {
                    let eye = (dx == 5 || dx == 6 || dx == 9 || dx == 10) && (5..11).contains(&dy);
                    let bark = dx % 3 == 0;
                    let col = if eye { detail } else if bark { accent } else { base };
                    let rgb = shade_rgb(col, n);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
                TilePattern::Door => {
                    let win = (3..7).contains(&dx) && (3..7).contains(&dy)
                        || (9..13).contains(&dx) && (3..7).contains(&dy);
                    if win {
                        [0, 0, 0, 0]
                    } else {
                        let frame = on_rim2 || dy == 8;
                        let col = if frame { accent } else if dx == 2 || dy == 2 { detail } else { base };
                        let rgb = shade_rgb(col, n);
                        [rgb[0], rgb[1], rgb[2], 255]
                    }
                }
                TilePattern::Trapdoor => {
                    let hole = ((3..7).contains(&dx) || (9..13).contains(&dx))
                        && ((3..7).contains(&dy) || (9..13).contains(&dy));
                    if hole {
                        [0, 0, 0, 0]
                    } else {
                        let col = if on_rim2 { accent } else if dx == 2 || dy == 2 { detail } else { base };
                        let rgb = shade_rgb(col, n);
                        [rgb[0], rgb[1], rgb[2], 255]
                    }
                }
                TilePattern::Plant => {
                    let cx = (dx as i32 - 7).abs();
                    let in_stem = dy >= 8 && cx <= 1;
                    let in_crown = (2..=10).contains(&dy) && cx <= (11 - dy as i32).min(5);
                    if in_crown || in_stem {
                        let col = if dy <= 5 && cx <= 2 {
                            detail
                        } else if in_stem {
                            accent
                        } else {
                            base
                        };
                        let rgb = shade_rgb(col, n);
                        [rgb[0], rgb[1], rgb[2], 255]
                    } else {
                        [0, 0, 0, 0]
                    }
                }
                TilePattern::Candle => {
                    // Mojang `candle.png` sprite layout: wick (0..1, 5..6), top (0..2, 6..8), body (0..2, 8..16)
                    if dx == 0 && dy == 5 {
                        [detail[0], detail[1], detail[2], 255]
                    } else if dx < 2 && dy >= 6 {
                        let col = if dx == 0 { base } else { accent };
                        let rgb = shade_rgb(col, n);
                        [rgb[0], rgb[1], rgb[2], 255]
                    } else {
                        [0, 0, 0, 0]
                    }
                }
                TilePattern::Pot => {
                    let rim = dy <= 2 || dy >= 14;
                    let band = dy == 5 || dy == 10;
                    let col = if rim { accent } else if band { detail } else { base };
                    let rgb = shade_rgb(col, n);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
                TilePattern::HeavyCore => {
                    let d = dx.min(15 - dx).min(dy.min(15 - dy));
                    let col = if d == 0 || d == 2 {
                        accent
                    } else if d == 1 || d == 5 {
                        detail
                    } else {
                        base
                    };
                    let rgb = shade_rgb(col, n);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
                TilePattern::MobHead => {
                    // Recognizable 16x16 Minecraft humanoid/mob face (hair/brow, eyes, nose, mouth)
                    let hair = dy < 4 || (!(2..14).contains(&dx) && dy < 6);
                    let eye_l = (2..6).contains(&dx) && (8..10).contains(&dy);
                    let eye_r = (10..14).contains(&dx) && (8..10).contains(&dy);
                    let pupil = ((4..6).contains(&dx) || (10..12).contains(&dx)) && (8..10).contains(&dy);
                    let mouth = (5..11).contains(&dx) && (12..14).contains(&dy);
                    let col = if pupil {
                        detail
                    } else if eye_l || eye_r {
                        [242, 242, 246]
                    } else if hair || mouth {
                        accent
                    } else {
                        base
                    };
                    let rgb = shade_rgb(col, n * 0.5);
                    [rgb[0], rgb[1], rgb[2], 255]
                }
            };
            rgba.put_pixel(dst_x + dx, dst_y + dy, image::Rgba(px));
        }
    }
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
    let blend = |c: u8| -> u8 {
        ((c as f32) + (255.0 - c as f32) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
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
fn sample_clean_stained_glass_color(
    rgba: &RgbaImage,
    tx: u32,
    ty: u32,
    fallback_rgb: [u8; 3],
) -> [u8; 4] {
    let x0 = tx * TILE_SIZE;
    let y0 = ty * TILE_SIZE;
    if x0 + TILE_SIZE > rgba.width() || y0 + TILE_SIZE > rgba.height() {
        return [fallback_rgb[0], fallback_rgb[1], fallback_rgb[2], 96];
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
                [fallback_rgb[0], fallback_rgb[1], fallback_rgb[2], 96]
            }
        });

    let alpha = if (32..=170).contains(&best[3]) {
        best[3]
    } else {
        96
    };
    [best[0], best[1], best[2], alpha]
}
