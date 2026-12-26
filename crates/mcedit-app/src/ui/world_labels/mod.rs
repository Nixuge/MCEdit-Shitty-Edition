mod entities;
mod entity_icons;
mod mc_text;
mod render;

pub use entities::{EntityDisplay, extract_entity_display};
pub use mc_text::{SignClickCommand, SignDisplay, extract_sign_display};

use self::entities::entity_raw_pos;
use self::entity_icons::EntityIconCache;
use self::render::{
    BadgeIcon, draw_entity_badge, draw_mc_nametag, draw_sign_command_badge, project_world_to_screen,
};
use crate::editor::EditorState;
use ahash::AHashMap;
use egui::{ColorImage, Context, Pos2, TextureHandle, TextureId, TextureOptions};
use glam::{Vec2, Vec3};
use mcedit_core::{Chunk, ChunkPos, DimensionId};
use mcedit_render::{
    MeshBucket, SIGN_FONT_ATLAS_H, SIGN_FONT_ATLAS_W, SignPlacement, TextStyle, WorldRenderer,
    build_sign_font_atlas_rgba, parse_section_codes, push_sign_text_quads, spans_has_obfuscated,
};
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SignMeshBaseKey {
    world_gen: u64,
    chunk_dirty_rev: u64,
    dim: DimensionId,
    cam_cp: ChunkPos,
    loaded_mask: u128,
}

#[derive(Debug, Clone, Copy)]
struct CachedSignMeshState {
    base: SignMeshBaseKey,
    has_obfuscated: bool,
    obfuscate_tick: u64,
}

/// Persistent per-chunk parsed sign cache, dirty-tracked 3D sign-text mesh state,
/// and entity/font texture caches shared across 3D sign rendering, 2D labels, and status bar.
#[derive(Default)]
pub struct WorldLabelsCache {
    cached_world_gen: u64,
    cached_dirty_rev: u64,
    chunk_signs: AHashMap<(DimensionId, ChunkPos), Arc<[SignDisplay]>>,
    sign_mesh_state: Option<CachedSignMeshState>,
    entity_icons: EntityIconCache,
    mc_font_tex: Option<TextureHandle>,
}

impl WorldLabelsCache {
    fn sync_revision(&mut self, editor: &EditorState) {
        let wg = editor.world_gen();
        let rev = editor.chunk_dirty_rev();
        if self.cached_world_gen != wg || self.cached_dirty_rev != rev {
            self.chunk_signs.clear();
            self.cached_world_gen = wg;
            self.cached_dirty_rev = rev;
        }
        if self.chunk_signs.len() > 1024 {
            self.chunk_signs.clear();
        }
    }

    fn signs_for_chunk(
        &mut self,
        dim: DimensionId,
        cp: ChunkPos,
        chunk: &Chunk,
    ) -> Arc<[SignDisplay]> {
        if let Some(cached) = self.chunk_signs.get(&(dim, cp)) {
            return Arc::clone(cached);
        }
        let parsed: Vec<SignDisplay> = chunk
            .block_entities
            .iter()
            .filter_map(extract_sign_display)
            .collect();
        let arc: Arc<[SignDisplay]> = Arc::from(parsed);
        self.chunk_signs.insert((dim, cp), Arc::clone(&arc));
        arc
    }

    /// Rebuilds and uploads the 3D world-space sign text quad mesh ONLY when inputs change
    /// (world/chunk revision, camera chunk, loaded neighborhood mask, or active `§k` tick).
    /// Returns `true` if any visible sign contains `§k` obfuscated text.
    pub fn sync_sign_text_mesh(
        &mut self,
        editor: &EditorState,
        renderer: &mut WorldRenderer,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        obfuscate_tick: u64,
    ) -> bool {
        self.sync_revision(editor);

        if !editor.config.show_sign_text || editor.jobs.is_busy() {
            if self.sign_mesh_state.take().is_some() {
                renderer.set_sign_text_mesh(device, queue, None);
            }
            return false;
        }
        let Some(world) = &editor.world else {
            if self.sign_mesh_state.take().is_some() {
                renderer.set_sign_text_mesh(device, queue, None);
            }
            return false;
        };

        let dim = world.active_dim;
        let cam_cp = editor.camera_chunk_pos();

        // Compute an 81-bit occupancy mask for the 9x9 chunk window around the camera
        // so newly streamed-in or evicted chunks immediately refresh the sign mesh.
        let mut loaded_mask = 0u128;
        let mut bit = 0u32;
        for dz in -4..=4 {
            for dx in -4..=4 {
                let cp = ChunkPos::new(cam_cp.cx() + dx, cam_cp.cz() + dz);
                if world.get_loaded_chunk(dim, cp).is_some() {
                    loaded_mask |= 1u128 << bit;
                }
                bit += 1;
            }
        }

        let base = SignMeshBaseKey {
            world_gen: editor.world_gen(),
            chunk_dirty_rev: editor.chunk_dirty_rev(),
            dim,
            cam_cp,
            loaded_mask,
        };
        if let Some(prev) = self.sign_mesh_state
            && prev.base == base
            && (!prev.has_obfuscated || prev.obfuscate_tick == obfuscate_tick)
        {
            return prev.has_obfuscated;
        }

        let mut bucket = MeshBucket::default();
        let mut has_obfuscated = false;
        let reg = editor.registry.read();

        for dz in -4..=4 {
            for dx in -4..=4 {
                let cp = ChunkPos::new(cam_cp.cx() + dx, cam_cp.cz() + dz);
                let Some(chunk) = world.get_loaded_chunk(dim, cp) else {
                    continue;
                };
                if chunk.block_entities.is_empty() {
                    continue;
                }
                let signs = self.signs_for_chunk(dim, cp, chunk);
                for sign in signs.iter() {
                    if sign.has_obfuscated {
                        has_obfuscated = true;
                    }
                    let lx = sign.block_pos.x.rem_euclid(16) as usize;
                    let lz = sign.block_pos.z.rem_euclid(16) as usize;
                    let bid = chunk.get_block(lx, sign.block_pos.y, lz);
                    let state = reg.get_state(bid);
                    let meta = reg.get_meta(bid);
                    let placement = SignPlacement::from_block(sign.block_pos, state, meta)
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
                        obfuscate_tick,
                    );
                }
            }
        }

        renderer.set_sign_text_mesh(device, queue, (!bucket.is_empty()).then_some(&bucket));
        self.sign_mesh_state = Some(CachedSignMeshState {
            base,
            has_obfuscated,
            obfuscate_tick,
        });
        has_obfuscated
    }

    /// Returns click commands attached to the sign block currently under the cursor, if any,
    /// reusing the per-chunk parsed sign cache.
    pub fn hovered_sign_commands(&mut self, editor: &EditorState) -> Option<Vec<SignClickCommand>> {
        self.sync_revision(editor);
        let hit = editor.hover_hit?;
        let world = editor.world.as_ref()?;
        let dim = world.active_dim;
        let bp = hit.block_pos;
        let cp = ChunkPos::new(bp.x.div_euclid(16), bp.z.div_euclid(16));
        let chunk = world.get_loaded_chunk(dim, cp)?;
        if chunk.block_entities.is_empty() {
            return None;
        }
        let signs = self.signs_for_chunk(dim, cp, chunk);
        signs
            .iter()
            .find(|s| s.block_pos == bp && !s.click_commands.is_empty())
            .map(|s| s.click_commands.clone())
    }

    /// Renders floating 3D-projected Entity icon + name badges and Sign click-command strips onto
    /// the background egui layer (above 3D terrain, behind all menus & panels). Sign text itself
    /// is rendered directly in 3D on the wooden sign face.
    pub fn draw(
        &mut self,
        ctx: &Context,
        editor: &EditorState,
        vp_size: Vec2,
        atlas_tex_id: TextureId,
    ) {
        self.sync_revision(editor);
        let show_entities = editor.config.show_entity_labels;
        let show_sign_cmds = editor.config.show_sign_commands;
        if (!show_entities && !show_sign_cmds) || editor.world.is_none() || editor.jobs.is_busy() {
            return;
        }
        let Some(world) = &editor.world else {
            return;
        };
        if vp_size.x <= 1.0 || vp_size.y <= 1.0 {
            return;
        }

        let dim = world.active_dim;
        let vp = editor.camera.view_proj(vp_size.x, vp_size.y);
        let cam_pos = editor.camera.pos;
        let cam_cp = editor.camera_chunk_pos();
        let screen_rect = ctx.content_rect();
        let reg = editor.registry.read();
        let hovered_bp = editor.hover_hit.map(|h| h.block_pos);

        let max_entity_dist = editor.config.entity_label_distance.clamp(8.0, 256.0);
        let max_entity_pre_dist_sq = (max_entity_dist + 4.0) * (max_entity_dist + 4.0);
        let entity_scan_r = if show_entities {
            ((max_entity_dist / 16.0).ceil() as i32).clamp(2, 16)
        } else {
            0
        };
        let scan_r = entity_scan_r.max(if show_sign_cmds { 4 } else { 0 });
        const MAX_ENTITIES: usize = 120;
        const MAX_SIGN_CMD_DIST: f32 = 40.0;
        const MAX_SIGN_CMDS: usize = 64;

        let mut entities: Vec<(f32, Pos2, EntityDisplay)> = Vec::new();
        let mut sign_cmds: Vec<(f32, bool, Pos2, Vec<SignClickCommand>)> = Vec::new();

        // 1. Players in the active dimension
        if show_entities {
            for p in &world.players {
                if p.dimension == dim {
                    let world_p = Vec3::new(p.pos.x as f32, p.pos.y as f32 + 2.15, p.pos.z as f32);
                    let dist = cam_pos.distance(world_p);
                    if dist <= max_entity_dist
                        && let Some(screen_p) = project_world_to_screen(vp, world_p, screen_rect)
                    {
                        let mut player_spans = Vec::new();
                        parse_section_codes(&p.display_name, TextStyle::default(), &mut player_spans);
                        entities.push((
                            dist,
                            screen_p,
                            EntityDisplay {
                                pos: world_p,
                                slug: "player".to_string(),
                                primary_name: player_spans,
                                subtitle: Some("Player".to_string()),
                                atlas_tile: None,
                                mc_nametag_only: false,
                            },
                        ));
                    }
                }
            }
        }

        // 2. Scan loaded chunks in configured radius around camera
        for dz in -scan_r..=scan_r {
            for dx in -scan_r..=scan_r {
                let cp = ChunkPos::new(cam_cp.cx() + dx, cam_cp.cz() + dz);
                let Some(chunk) = world.get_loaded_chunk(dim, cp) else {
                    continue;
                };
                if show_entities {
                    for ent in editor.chunk_entities_for_display(dim, cp, chunk) {
                        let Some(raw_pos) = entity_raw_pos(ent) else {
                            continue;
                        };
                        if cam_pos.distance_squared(raw_pos) > max_entity_pre_dist_sq {
                            continue;
                        }
                        // Conservative frustum pre-cull before NBT string/JSON extraction
                        let approx_clip = vp * (raw_pos + Vec3::Y * 1.35).extend(1.0);
                        if approx_clip.w < -3.0 {
                            continue;
                        }
                        if approx_clip.w > 2.0 {
                            let inv_w = 1.0 / approx_clip.w;
                            if (approx_clip.x * inv_w).abs() > 1.5
                                || (approx_clip.y * inv_w).abs() > 1.5
                            {
                                continue;
                            }
                        }
                        if let Some(ed) = extract_entity_display(ent, &reg) {
                            let dist = cam_pos.distance(ed.pos);
                            if dist <= max_entity_dist
                                && let Some(screen_p) =
                                    project_world_to_screen(vp, ed.pos, screen_rect)
                            {
                                entities.push((dist, screen_p, ed));
                            }
                        }
                    }
                }
                if show_sign_cmds
                    && dx.abs() <= 4
                    && dz.abs() <= 4
                    && !chunk.block_entities.is_empty()
                {
                    let signs = self.signs_for_chunk(dim, cp, chunk);
                    for sign in signs.iter() {
                        if sign.click_commands.is_empty() {
                            continue;
                        }
                        let is_hovered = hovered_bp == Some(sign.block_pos);
                        let lx = sign.block_pos.x.rem_euclid(16) as usize;
                        let lz = sign.block_pos.z.rem_euclid(16) as usize;
                        let bid = chunk.get_block(lx, sign.block_pos.y, lz);
                        let state = reg.get_state(bid);
                        let meta = reg.get_meta(bid);
                        let placement = SignPlacement::from_block(sign.block_pos, state, meta);
                        let anchor_y = if placement.is_hanging || sign.is_hanging {
                            sign.block_pos.y as f32 + 0.72
                        } else if placement.is_wall {
                            sign.block_pos.y as f32 + 0.86
                        } else {
                            sign.block_pos.y as f32 + 1.15
                        };
                        let world_p = Vec3::new(placement.center.x, anchor_y, placement.center.z);
                        let dist = cam_pos.distance(world_p);
                        if (is_hovered || dist <= MAX_SIGN_CMD_DIST)
                            && let Some(screen_p) =
                                project_world_to_screen(vp, world_p, screen_rect)
                        {
                            sign_cmds.push((
                                dist,
                                is_hovered,
                                screen_p,
                                sign.click_commands.clone(),
                            ));
                        }
                    }
                }
            }
        }

        if entities.is_empty() && sign_cmds.is_empty() {
            return;
        }

        // Keep nearest N, then sort back-to-front so closer badges draw on top
        entities.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        entities.truncate(MAX_ENTITIES);
        entities.reverse();

        sign_cmds.sort_unstable_by(|a, b| {
            // Keep hovered sign first before truncation, then nearest
            b.1.cmp(&a.1).then_with(|| a.0.total_cmp(&b.0))
        });
        sign_cmds.truncate(MAX_SIGN_CMDS);
        // Draw furthest first, and hovered sign last (always on top)
        sign_cmds.sort_unstable_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.total_cmp(&a.0)));

        self.entity_icons.sync_resource_pack(
            editor.effective_resource_pack(),
            editor.effective_use_old_textures(),
            editor.atlas_generation,
        );

        let layer_id =
            egui::LayerId::new(egui::Order::Background, egui::Id::unique("world_labels"));
        let painter = ctx.layer_painter(layer_id);
        let obfuscate_tick = (ctx.input(|i| i.time) * 14.0) as u64;
        let mut any_obfuscated = false;

        // Lazy-init crisp NEAREST Minecraft bitmap font texture if any invisible armor stand is visible
        let mc_font_tex_id = if entities.iter().any(|(_, _, e)| e.mc_nametag_only) {
            let handle = self.mc_font_tex.get_or_insert_with(|| {
                let rgba = build_sign_font_atlas_rgba();
                let img = ColorImage::from_rgba_unmultiplied(
                    [SIGN_FONT_ATLAS_W as usize, SIGN_FONT_ATLAS_H as usize],
                    &rgba,
                );
                ctx.load_texture("mc_nametag_pixel_font", img, TextureOptions::NEAREST)
            });
            Some(handle.id())
        } else {
            None
        };

        for (dist, screen_p, ent) in entities {
            if spans_has_obfuscated(&ent.primary_name) {
                any_obfuscated = true;
            }
            let fade = ((max_entity_dist - dist) / 12.0).clamp(0.0, 1.0);
            if ent.mc_nametag_only
                && let Some(font_tex_id) = mc_font_tex_id
            {
                draw_mc_nametag(&painter, screen_p, &ent, font_tex_id, fade, obfuscate_tick);
                continue;
            }
            let icon = match ent.atlas_tile {
                Some(tile) => BadgeIcon::AtlasTile(tile),
                None => BadgeIcon::Texture(self.entity_icons.get_or_build(ctx, &ent.slug)),
            };
            draw_entity_badge(
                &painter,
                screen_p,
                &ent,
                icon,
                atlas_tex_id,
                fade,
                obfuscate_tick,
            );
        }

        for (dist, is_hovered, screen_p, cmds) in sign_cmds {
            let fade = if is_hovered {
                1.0
            } else {
                ((MAX_SIGN_CMD_DIST - dist) / 10.0).clamp(0.0, 1.0)
            };
            draw_sign_command_badge(&painter, screen_p, &cmds, is_hovered, fade);
        }

        if any_obfuscated {
            ctx.request_repaint_after(Duration::from_millis(75));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::entities::normalize_entity_slug;
    use super::*;
    use mcedit_core::BlockRegistry;
    use mcedit_nbt::{NbtCompound, NbtList, NbtTag};
    use mcedit_render::spans_plain_text;

    #[test]
    fn extracts_pre120_and_post120_sign_text() {
        // 1. Pre-1.20 JSON Text1..Text4 sign
        let mut old_sign = NbtCompound::new();
        old_sign.insert("id", "minecraft:sign");
        old_sign.insert("x", 10i32);
        old_sign.insert("y", 64i32);
        old_sign.insert("z", -5i32);
        old_sign.insert("Text1", r#"{"text":"Welcome"}"#);
        old_sign.insert("Text2", r#"{"extra":[{"text":"§aBase"}],"text":"To "}"#);
        old_sign.insert("Text3", r#"{"text":""}"#);
        old_sign.insert("Text4", r#"{"text":""}"#);

        let parsed_old = extract_sign_display(&old_sign).expect("old sign must parse");
        let old_plain: Vec<String> = parsed_old
            .front_lines
            .iter()
            .map(|l| spans_plain_text(l))
            .collect();
        assert_eq!(old_plain, vec!["Welcome", "To Base"]);
        // Second line has "To " (default) + "Base" (§a green #55FF55)
        assert_eq!(parsed_old.front_lines[1].len(), 2);
        assert_eq!(parsed_old.front_lines[1][0].style.color, None);
        assert_eq!(parsed_old.front_lines[1][1].text, "Base");
        assert_eq!(
            parsed_old.front_lines[1][1].style.color,
            Some([0x55, 0xFF, 0x55])
        );
        assert!(parsed_old.back_lines.is_empty());

        // 2. 1.20+/1.21.5+ front_text + back_text hanging sign (homogeneous Compound list)
        let mut msg1 = NbtCompound::new();
        msg1.insert("", "§6§lFront Header");
        let mut msg2 = NbtCompound::new();
        msg2.insert("text", "Second Line");
        msg2.insert("color", "#FF8800");
        msg2.insert("italic", 1i8);
        let mut front = NbtCompound::new();
        front.insert(
            "messages",
            NbtList::from_items(vec![
                NbtTag::Compound(msg1),
                NbtTag::Compound(msg2),
                NbtTag::Compound(NbtCompound::new()),
                NbtTag::Compound(NbtCompound::new()),
            ])
            .unwrap(),
        );
        front.insert("color", "white");
        front.insert("has_glowing_text", 1i8);

        let mut back = NbtCompound::new();
        back.insert(
            "messages",
            NbtList::from_items(vec![
                NbtTag::String("§b§nBack Note".to_string()),
                NbtTag::String(String::new()),
            ])
            .unwrap(),
        );

        let mut new_sign = NbtCompound::new();
        new_sign.insert("id", "minecraft:hanging_sign");
        new_sign.insert("x", 0i32);
        new_sign.insert("y", 70i32);
        new_sign.insert("z", 0i32);
        new_sign.insert("front_text", front);
        new_sign.insert("back_text", back);

        let parsed_new = extract_sign_display(&new_sign).expect("1.20+ sign must parse");
        assert!(parsed_new.is_hanging);
        assert!(parsed_new.front_glowing);
        let new_front_plain: Vec<String> = parsed_new
            .front_lines
            .iter()
            .map(|l| spans_plain_text(l))
            .collect();
        let new_back_plain: Vec<String> = parsed_new
            .back_lines
            .iter()
            .map(|l| spans_plain_text(l))
            .collect();
        assert_eq!(new_front_plain, vec!["Front Header", "Second Line"]);
        assert_eq!(
            parsed_new.front_lines[0][0].style.color,
            Some([0xFF, 0xAA, 0x00])
        );
        assert!(parsed_new.front_lines[0][0].style.bold);
        assert_eq!(
            parsed_new.front_lines[1][0].style.color,
            Some([0xFF, 0x88, 0x00])
        );
        assert!(parsed_new.front_lines[1][0].style.italic);
        assert_eq!(new_back_plain, vec!["Back Note"]);
        assert_eq!(
            parsed_new.back_lines[0][0].style.color,
            Some([0x55, 0xFF, 0xFF])
        );
        assert!(parsed_new.back_lines[0][0].style.underlined);
    }

    #[test]
    fn extracts_entity_custom_names_and_item_details() {
        let reg = BlockRegistry::with_pre113_defaults();

        // Named zombie with Java formatting codes + JSON color
        let mut z = NbtCompound::new();
        z.insert("id", "minecraft:zombie");
        z.insert(
            "Pos",
            NbtList::from_items(vec![
                NbtTag::Double(1.0),
                NbtTag::Double(64.0),
                NbtTag::Double(2.0),
            ])
            .unwrap(),
        );
        z.insert("CustomName", r#"{"text":"§c§lBob §rthe Zombie"}"#);
        let ez = extract_entity_display(&z, &reg).unwrap();
        assert_eq!(ez.slug, "zombie");
        assert_eq!(spans_plain_text(&ez.primary_name), "Bob the Zombie");
        assert_eq!(ez.primary_name[0].style.color, Some([0xFF, 0x55, 0x55]));
        assert!(ez.primary_name[0].style.bold);
        assert_eq!(ez.primary_name[1].style, TextStyle::default());
        assert_eq!(ez.subtitle.as_deref(), Some("Zombie"));

        // Dropped stone item stack
        let mut it_stack = NbtCompound::new();
        it_stack.insert("id", "minecraft:stone");
        it_stack.insert("Count", 12i8);
        let mut item_ent = NbtCompound::new();
        item_ent.insert("id", "minecraft:item");
        item_ent.insert(
            "Pos",
            NbtList::from_items(vec![
                NbtTag::Double(4.0),
                NbtTag::Double(65.0),
                NbtTag::Double(4.0),
            ])
            .unwrap(),
        );
        item_ent.insert("Item", it_stack);
        let ei = extract_entity_display(&item_ent, &reg).unwrap();
        assert_eq!(ei.slug, "item");
        assert_eq!(ei.subtitle.as_deref(), Some("Stone x12"));
        assert!(ei.atlas_tile.is_some());

        // Legacy pre-1.11 PigZombie
        assert_eq!(normalize_entity_slug("PigZombie"), "zombified_piglin");
        assert_eq!(normalize_entity_slug("ArmorStand"), "armor_stand");

        // Invisible armor stand -> MC nametag-only mode, no subtitle; visible armor stand -> normal
        let mut holo = NbtCompound::new();
        holo.insert("id", "minecraft:armor_stand");
        holo.insert(
            "Pos",
            NbtList::from_items(vec![
                NbtTag::Double(0.0),
                NbtTag::Double(70.0),
                NbtTag::Double(0.0),
            ])
            .unwrap(),
        );
        holo.insert("Invisible", 1i8);
        holo.insert("Marker", 1i8);
        holo.insert("CustomName", r#"{"text":"§e§lSpawn Hub"}"#);
        let eh = extract_entity_display(&holo, &reg).unwrap();
        assert!(eh.mc_nametag_only);
        assert!(eh.subtitle.is_none());
        assert_eq!(spans_plain_text(&eh.primary_name), "Spawn Hub");
        assert!((eh.pos.y - 70.25).abs() < 1e-4);

        holo.insert("Invisible", 0i8);
        let ev = extract_entity_display(&holo, &reg).unwrap();
        assert!(!ev.mc_nametag_only);
        assert_eq!(ev.subtitle.as_deref(), Some("Armor Stand"));
    }

    #[test]
    fn extracts_sign_click_commands_across_json_and_1215_nbt() {
        // 1. Pre-1.20 JSON clickEvent (including nested inside `extra` and on blank line)
        let mut old_sign = NbtCompound::new();
        old_sign.insert("id", "minecraft:sign");
        old_sign.insert("x", 1i32);
        old_sign.insert("y", 64i32);
        old_sign.insert("z", 2i32);
        old_sign.insert(
            "Text1",
            r#"{"text":"Teleport","clickEvent":{"action":"run_command","value":"/tp @p 10 64 20"}}"#,
        );
        old_sign.insert(
            "Text2",
            r#"{"text":"","extra":[{"text":"Wiki","clickEvent":{"action":"open_url","value":"https://minecraft.wiki"}}]}"#,
        );
        let parsed = extract_sign_display(&old_sign).unwrap();
        assert_eq!(parsed.click_commands.len(), 2);
        assert_eq!(parsed.click_commands[0].line, 1);
        assert!(!parsed.click_commands[0].is_back);
        assert_eq!(
            parsed.click_commands[0].formatted_value(),
            "/tp @p 10 64 20"
        );
        assert_eq!(parsed.click_commands[1].line, 2);
        assert_eq!(
            parsed.click_commands[1].formatted_value(),
            "[url] https://minecraft.wiki"
        );

        // 2. 1.21.5+ native NBT click_event (`command` without leading slash) on front + back
        let mut click_front = NbtCompound::new();
        click_front.insert("action", "run_command");
        click_front.insert("command", "say Hello from 1.21.5");
        let mut msg_front = NbtCompound::new();
        msg_front.insert("text", "");
        msg_front.insert("click_event", click_front);

        let mut front = NbtCompound::new();
        front.insert(
            "messages",
            NbtList::from_items(vec![NbtTag::Compound(msg_front)]).unwrap(),
        );

        let mut click_back = NbtCompound::new();
        click_back.insert("action", "copy_to_clipboard");
        click_back.insert("value", "play.example.com");
        let mut msg_back = NbtCompound::new();
        msg_back.insert("text", "Copy IP");
        msg_back.insert("click_event", click_back);
        let mut back = NbtCompound::new();
        back.insert(
            "messages",
            NbtList::from_items(vec![NbtTag::Compound(msg_back)]).unwrap(),
        );

        let mut modern = NbtCompound::new();
        modern.insert("id", "minecraft:sign");
        modern.insert("x", 0i32);
        modern.insert("y", 70i32);
        modern.insert("z", 0i32);
        modern.insert("front_text", front);
        modern.insert("back_text", back);

        let pm = extract_sign_display(&modern).unwrap();
        assert_eq!(pm.click_commands.len(), 2);
        assert_eq!(
            pm.click_commands[0].formatted_value(),
            "/say Hello from 1.21.5"
        );
        assert!(!pm.click_commands[0].is_back);
        assert_eq!(
            pm.click_commands[1].formatted_value(),
            "[copy] play.example.com"
        );
        assert!(pm.click_commands[1].is_back);
    }
}
