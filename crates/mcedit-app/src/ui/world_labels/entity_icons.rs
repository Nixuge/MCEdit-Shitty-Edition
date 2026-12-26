use ahash::AHashMap;
use egui::{Color32, ColorImage, Context, TextureHandle, TextureId, TextureOptions, Vec2 as EguiVec2};
use mcedit_render::{TextureAtlas, default_mc_assets_dir};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct EntityIconCache {
    pack_path: Option<PathBuf>,
    use_old_textures: bool,
    atlas_generation: u64,
    textures: AHashMap<String, TextureHandle>,
}

impl EntityIconCache {
    pub(super) fn sync_resource_pack(
        &mut self,
        pack_path: Option<&Path>,
        use_old_textures: bool,
        atlas_generation: u64,
    ) {
        if self.pack_path.as_deref() != pack_path
            || self.use_old_textures != use_old_textures
            || self.atlas_generation != atlas_generation
        {
            self.pack_path = pack_path.map(Path::to_path_buf);
            self.use_old_textures = use_old_textures;
            self.atlas_generation = atlas_generation;
            self.textures.clear();
        }
    }

    pub(super) fn get_or_build(&mut self, ctx: &Context, slug: &str) -> TextureId {
        if let Some(h) = self.textures.get(slug) {
            return h.id();
        }
        let assets_dir = default_mc_assets_dir();
        let color_img = if let Some(rgba) = TextureAtlas::load_entity_face(
            self.pack_path.as_deref(),
            &assets_dir,
            self.use_old_textures,
            slug,
        ) {
            let size = [rgba.width() as usize, rgba.height() as usize];
            ColorImage::from_rgba_unmultiplied(size, rgba.as_raw())
        } else {
            build_procedural_entity_icon(slug)
        };
        let handle = ctx.load_texture(
            format!("entity_icon_{slug}"),
            color_img,
            TextureOptions::NEAREST,
        );
        let id = handle.id();
        self.textures.insert(slug.to_string(), handle);
        id
    }
}

/// Generates crisp 8x8 pixel-art Minecraft-style face/entity icons rendered with NEAREST filtering.
fn build_procedural_entity_icon(slug: &str) -> ColorImage {
    let p = |r: u8, g: u8, b: u8| Color32::from_rgb(r, g, b);
    let mut px = [Color32::TRANSPARENT; 64];

    let fill = |px: &mut [Color32; 64], c: Color32| {
        px.fill(c);
    };
    let set = |px: &mut [Color32; 64], x: usize, y: usize, c: Color32| {
        if x < 8 && y < 8 {
            px[y * 8 + x] = c;
        }
    };
    let rect = |px: &mut [Color32; 64], x0: usize, y0: usize, w: usize, h: usize, c: Color32| {
        for y in y0..(y0 + h).min(8) {
            for x in x0..(x0 + w).min(8) {
                px[y * 8 + x] = c;
            }
        }
    };

    match slug {
        "creeper" => {
            fill(&mut px, p(78, 175, 72));
            for i in [0, 3, 6, 9, 14, 21, 31, 40, 48, 55, 60] {
                px[i] = p(60, 148, 56);
            }
            rect(&mut px, 1, 2, 2, 2, p(18, 22, 18));
            rect(&mut px, 5, 2, 2, 2, p(18, 22, 18));
            rect(&mut px, 3, 4, 2, 2, p(18, 22, 18));
            rect(&mut px, 2, 5, 4, 2, p(18, 22, 18));
            set(&mut px, 2, 7, p(18, 22, 18));
            set(&mut px, 5, 7, p(18, 22, 18));
        }
        "zombie" | "husk" | "drowned" => {
            let (skin, dark, eye) = match slug {
                "husk" => (p(178, 156, 114), p(145, 124, 86), p(36, 30, 22)),
                "drowned" => (p(116, 185, 170), p(70, 125, 116), p(110, 245, 235)),
                _ => (p(84, 134, 72), p(62, 102, 52), p(20, 28, 20)),
            };
            fill(&mut px, skin);
            rect(&mut px, 0, 0, 8, 2, dark);
            rect(&mut px, 1, 3, 2, 1, eye);
            rect(&mut px, 5, 3, 2, 1, eye);
            rect(&mut px, 3, 5, 2, 1, dark);
            rect(&mut px, 2, 6, 4, 1, dark);
        }
        "skeleton" | "stray" | "wither_skeleton" => {
            let (bone, shade, eye) = match slug {
                "wither_skeleton" => (p(52, 52, 56), p(36, 36, 40), p(18, 18, 20)),
                "stray" => (p(155, 175, 182), p(115, 135, 145), p(215, 248, 255)),
                _ => (p(212, 212, 206), p(175, 175, 168), p(38, 38, 42)),
            };
            fill(&mut px, bone);
            rect(&mut px, 0, 7, 8, 1, shade);
            rect(&mut px, 1, 3, 2, 1, eye);
            rect(&mut px, 5, 3, 2, 1, eye);
            rect(&mut px, 3, 4, 2, 1, shade);
            rect(&mut px, 1, 6, 6, 1, eye);
        }
        "enderman" => {
            fill(&mut px, p(22, 22, 26));
            rect(&mut px, 0, 3, 3, 1, p(225, 125, 255));
            set(&mut px, 1, 3, p(255, 205, 255));
            rect(&mut px, 5, 3, 3, 1, p(225, 125, 255));
            set(&mut px, 6, 3, p(255, 205, 255));
        }
        "spider" | "cave_spider" => {
            let body = if slug == "cave_spider" {
                p(24, 52, 56)
            } else {
                p(46, 40, 38)
            };
            fill(&mut px, body);
            rect(&mut px, 0, 2, 2, 1, p(220, 28, 28));
            rect(&mut px, 6, 2, 2, 1, p(220, 28, 28));
            rect(&mut px, 2, 3, 1, 2, p(240, 42, 42));
            rect(&mut px, 5, 3, 1, 2, p(240, 42, 42));
            rect(&mut px, 2, 6, 4, 1, p(20, 18, 18));
        }
        "villager" | "wandering_trader" | "witch" | "pillager" | "vindicator" | "evoker" => {
            let (skin, brow, eye) = match slug {
                "pillager" | "vindicator" | "evoker" => {
                    (p(148, 156, 156), p(56, 54, 52), p(62, 125, 92))
                }
                "witch" => (p(185, 148, 124), p(64, 42, 92), p(120, 48, 165)),
                _ => (p(189, 139, 108), p(96, 62, 42), p(45, 138, 62)),
            };
            fill(&mut px, skin);
            rect(&mut px, 0, 2, 8, 1, brow);
            set(&mut px, 1, 3, p(245, 245, 245));
            set(&mut px, 2, 3, eye);
            set(&mut px, 5, 3, eye);
            set(&mut px, 6, 3, p(245, 245, 245));
            rect(&mut px, 3, 4, 2, 3, p(165, 114, 86)); // iconic nose
        }
        "pig" | "piglin" | "zombified_piglin" => {
            let base = if slug == "zombified_piglin" {
                p(215, 150, 152)
            } else {
                p(240, 160, 164)
            };
            fill(&mut px, base);
            if slug == "zombified_piglin" {
                rect(&mut px, 4, 0, 4, 4, p(94, 145, 76));
            }
            set(&mut px, 0, 3, p(250, 250, 250));
            set(&mut px, 1, 3, p(30, 26, 26));
            set(&mut px, 6, 3, p(30, 26, 26));
            set(&mut px, 7, 3, p(250, 250, 250));
            rect(&mut px, 2, 4, 4, 3, p(228, 134, 142));
            set(&mut px, 2, 5, p(120, 56, 60));
            set(&mut px, 5, 5, p(120, 56, 60));
        }
        "cow" | "mooshroom" => {
            let base = if slug == "mooshroom" {
                p(168, 32, 32)
            } else {
                p(76, 56, 42)
            };
            fill(&mut px, base);
            rect(&mut px, 0, 0, 1, 2, p(175, 170, 162)); // horns
            rect(&mut px, 7, 0, 1, 2, p(175, 170, 162));
            rect(&mut px, 2, 0, 3, 2, p(225, 220, 215));
            set(&mut px, 1, 3, p(22, 18, 18));
            set(&mut px, 6, 3, p(22, 18, 18));
            rect(&mut px, 1, 5, 6, 3, p(185, 176, 170));
            set(&mut px, 2, 6, p(55, 48, 46));
            set(&mut px, 5, 6, p(55, 48, 46));
        }
        "sheep" => {
            fill(&mut px, p(238, 236, 232));
            rect(&mut px, 1, 2, 6, 5, p(224, 182, 158));
            set(&mut px, 1, 3, p(250, 250, 250));
            set(&mut px, 2, 3, p(28, 24, 24));
            set(&mut px, 5, 3, p(28, 24, 24));
            set(&mut px, 6, 3, p(250, 250, 250));
            rect(&mut px, 3, 5, 2, 2, p(235, 160, 160));
        }
        "chicken" => {
            fill(&mut px, p(245, 245, 242));
            set(&mut px, 1, 2, p(24, 24, 24));
            set(&mut px, 6, 2, p(24, 24, 24));
            rect(&mut px, 2, 4, 4, 2, p(228, 178, 56)); // beak
            rect(&mut px, 3, 6, 2, 2, p(210, 42, 42)); // wattle
        }
        "wolf" | "fox" | "cat" | "ocelot" => {
            let (fur, nose) = match slug {
                "fox" => (p(225, 118, 36), p(245, 240, 235)),
                "cat" | "ocelot" => (p(235, 185, 86), p(240, 150, 155)),
                _ => (p(205, 202, 198), p(165, 160, 155)),
            };
            fill(&mut px, fur);
            set(&mut px, 1, 3, p(250, 250, 250));
            set(&mut px, 2, 3, p(30, 26, 24));
            set(&mut px, 5, 3, p(30, 26, 24));
            set(&mut px, 6, 3, p(250, 250, 250));
            rect(&mut px, 2, 5, 4, 3, nose);
            rect(&mut px, 3, 5, 2, 1, p(30, 26, 26));
        }
        "bee" => {
            fill(&mut px, p(242, 196, 48));
            rect(&mut px, 0, 0, 8, 1, p(58, 42, 24));
            rect(&mut px, 1, 2, 2, 3, p(28, 24, 24));
            rect(&mut px, 5, 2, 2, 3, p(28, 24, 24));
            set(&mut px, 1, 2, p(120, 225, 245));
            set(&mut px, 6, 2, p(120, 225, 245));
        }
        "slime" | "magma_cube" => {
            let (bg, eye) = if slug == "magma_cube" {
                (p(64, 24, 20), p(255, 185, 35))
            } else {
                (p(114, 198, 92), p(38, 72, 32))
            };
            fill(&mut px, bg);
            rect(&mut px, 1, 2, 2, 2, eye);
            rect(&mut px, 5, 2, 2, 2, eye);
            set(&mut px, 3, 5, eye);
        }
        "ghast" => {
            fill(&mut px, p(242, 242, 242));
            rect(&mut px, 1, 3, 2, 1, p(48, 48, 52));
            rect(&mut px, 5, 3, 2, 1, p(48, 48, 52));
            rect(&mut px, 3, 5, 2, 2, p(138, 48, 48));
        }
        "blaze" => {
            fill(&mut px, p(240, 178, 36));
            rect(&mut px, 0, 0, 8, 2, p(215, 128, 24));
            rect(&mut px, 1, 3, 2, 1, p(40, 22, 12));
            rect(&mut px, 5, 3, 2, 1, p(40, 22, 12));
            set(&mut px, 2, 3, p(255, 245, 180));
            set(&mut px, 5, 3, p(255, 245, 180));
        }
        "iron_golem" | "snow_golem" => {
            let (bg, eye) = if slug == "snow_golem" {
                (p(220, 125, 32), p(38, 22, 10))
            } else {
                (p(208, 202, 195), p(185, 42, 42))
            };
            fill(&mut px, bg);
            rect(&mut px, 1, 3, 2, 1, eye);
            rect(&mut px, 5, 3, 2, 1, eye);
            rect(&mut px, 3, 4, 2, 3, p(165, 158, 150));
        }
        "player" => {
            fill(&mut px, p(198, 152, 122));
            rect(&mut px, 0, 0, 8, 2, p(68, 46, 30)); // hair
            set(&mut px, 0, 2, p(68, 46, 30));
            set(&mut px, 7, 2, p(68, 46, 30));
            set(&mut px, 1, 3, p(248, 248, 248));
            set(&mut px, 2, 3, p(78, 70, 158));
            set(&mut px, 5, 3, p(78, 70, 158));
            set(&mut px, 6, 3, p(248, 248, 248));
            rect(&mut px, 2, 6, 4, 1, p(118, 72, 54));
        }
        "armor_stand" => {
            fill(&mut px, p(45, 48, 56));
            rect(&mut px, 3, 1, 2, 6, p(196, 158, 104));
            rect(&mut px, 1, 3, 6, 1, p(196, 158, 104));
            rect(&mut px, 1, 7, 6, 1, p(155, 155, 160));
        }
        "minecart" | "chest_minecart" | "hopper_minecart" | "tnt_minecart" | "furnace_minecart" => {
            fill(&mut px, p(38, 42, 50));
            rect(&mut px, 1, 3, 6, 4, p(138, 144, 152));
            rect(&mut px, 2, 4, 4, 2, p(72, 76, 84));
            if slug == "tnt_minecart" {
                rect(&mut px, 2, 2, 4, 2, p(215, 48, 42));
            } else if slug == "chest_minecart" {
                rect(&mut px, 2, 2, 4, 2, p(188, 134, 58));
            }
        }
        "boat" | "chest_boat" => {
            fill(&mut px, p(42, 92, 155));
            rect(&mut px, 1, 4, 6, 3, p(168, 126, 74));
            rect(&mut px, 2, 3, 4, 1, p(122, 88, 48));
        }
        "item_frame" | "glow_item_frame" => {
            let rim = if slug == "glow_item_frame" {
                p(95, 235, 225)
            } else {
                p(178, 134, 82)
            };
            fill(&mut px, rim);
            rect(&mut px, 1, 1, 6, 6, p(132, 76, 48));
            rect(&mut px, 3, 3, 2, 2, p(235, 215, 120));
        }
        "painting" => {
            fill(&mut px, p(165, 122, 72));
            rect(&mut px, 1, 1, 6, 3, p(105, 175, 235));
            rect(&mut px, 1, 4, 6, 3, p(88, 165, 76));
            rect(&mut px, 5, 2, 1, 1, p(250, 230, 85));
        }
        "item" => {
            fill(&mut px, p(42, 48, 60));
            rect(&mut px, 2, 2, 4, 4, p(86, 220, 235));
            rect(&mut px, 3, 3, 2, 2, p(195, 250, 255));
        }
        "experience_orb" => {
            fill(&mut px, p(28, 40, 28));
            rect(&mut px, 2, 2, 4, 4, p(145, 245, 68));
            rect(&mut px, 3, 3, 2, 2, p(245, 255, 120));
        }
        "tnt" => {
            fill(&mut px, p(215, 48, 38));
            rect(&mut px, 0, 3, 8, 2, p(242, 242, 242));
            set(&mut px, 1, 3, p(30, 30, 30));
            set(&mut px, 4, 3, p(30, 30, 30));
            set(&mut px, 6, 3, p(30, 30, 30));
        }
        "text_display" | "block_display" | "item_display" => {
            fill(&mut px, p(48, 64, 96));
            rect(&mut px, 1, 2, 6, 1, p(220, 235, 255));
            rect(&mut px, 2, 4, 4, 1, p(170, 205, 255));
            rect(&mut px, 1, 6, 5, 1, p(170, 205, 255));
        }
        _ => {
            // Deterministic color-coded mob badge for any other / modded entity
            let mut hash: u32 = 2166136261;
            for b in slug.bytes() {
                hash ^= b as u32;
                hash = hash.wrapping_mul(16777619);
            }
            let r = 90 + ((hash & 0x7F) as u8);
            let g = 90 + (((hash >> 8) & 0x7F) as u8);
            let b = 90 + (((hash >> 16) & 0x7F) as u8);
            fill(&mut px, p(r, g, b));
            let dark = p(r / 2, g / 2, b / 2);
            rect(&mut px, 0, 0, 8, 1, dark);
            rect(&mut px, 0, 7, 8, 1, dark);
            set(&mut px, 2, 3, p(24, 24, 28));
            set(&mut px, 5, 3, p(24, 24, 28));
            rect(&mut px, 3, 5, 2, 1, dark);
        }
    }

    ColorImage {
        size: [8, 8],
        source_size: EguiVec2::new(8.0, 8.0),
        pixels: px.to_vec(),
    }
}
