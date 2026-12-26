use crate::editor::EditorState;
use crate::ui::{prettify_identifier, truncate_chars};
use egui::{Color32, Context, FontId, Pos2, Rect, RichText, Stroke, TextureId, Vec2};
use mcedit_core::{BlockMeta, BlockShape, BlockState, BlockStateId, ChunkPos, Face};
use mcedit_nbt::NbtCompound;
use mcedit_render::{TextureAtlas, should_tint_face};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockHudInfo {
    pub display_name: String,
    pub block_name: String,
    pub block_id_line: String,
    pub properties_line: Option<String>,
    pub extra_line: Option<String>,
    pub mod_name: String,
    pub shape: BlockShape,
    pub tile: [u8; 2],
    pub aux_tile: [u8; 2],
    pub tint: [u8; 3],
    pub world_tag: Option<&'static str>,
}

/// Renders a classic WAILA / HWYLA / WTHIT style HUD at the top-center of the 3D viewport
/// showing the block currently under the cursor (or crosshair during mouse-look).
pub fn draw(ctx: &Context, editor: &EditorState, viewport_rect: Rect, atlas_tex_id: TextureId) {
    if !editor.config.show_block_hud || editor.world.is_none() || editor.jobs.is_busy() {
        return;
    }
    let Some(info) = resolve_hovered_block(editor) else {
        return;
    };

    let center_x = viewport_rect.center().x;
    let top_y = viewport_rect.min.y + 8.0;

    egui::Area::new(egui::Id::unique("waila_block_hud"))
        .pivot(egui::Align2::CENTER_TOP)
        .fixed_pos(Pos2::new(center_x, top_y))
        .order(egui::Order::Middle)
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(Color32::from_rgba_unmultiplied(16, 12, 24, 222))
                .stroke(Stroke::new(
                    1.5,
                    Color32::from_rgba_unmultiplied(88, 56, 165, 220),
                ))
                .corner_radius(4.0)
                .inner_margin(egui::Margin::symmetric(9, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        // Crisp 32x32 shape-aware block icon from the terrain atlas
                        let icon_size = Vec2::splat(32.0);
                        let (icon_rect, _) = ui.allocate_exact_size(icon_size, egui::Sense::hover());
                        draw_block_icon(
                            ui.painter(),
                            icon_rect,
                            atlas_tex_id,
                            info.shape,
                            &info.block_name,
                            info.tile,
                            info.aux_tile,
                            info.tint,
                        );

                        ui.add_space(4.0);

                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.5;

                            // Line 1: Display Name (+ optional Compare World B tag)
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(&info.display_name)
                                        .strong()
                                        .size(13.5)
                                        .color(Color32::from_rgb(248, 248, 252)),
                                );
                                if let Some(tag) = info.world_tag {
                                    ui.label(
                                        RichText::new(tag)
                                            .size(10.5)
                                            .color(Color32::from_rgb(115, 168, 255)),
                                    );
                                }
                            });

                            // Line 2: Registry ID (+ legacy id:data when available)
                            ui.label(
                                RichText::new(&info.block_id_line)
                                    .font(FontId::monospace(10.5))
                                    .color(Color32::from_rgb(168, 174, 192)),
                            );

                            // Line 3: Block state properties (if any)
                            if let Some(props) = &info.properties_line {
                                ui.label(
                                    RichText::new(props)
                                        .font(FontId::monospace(9.5))
                                        .color(Color32::from_rgb(138, 196, 196)),
                                );
                            }

                            // Line 4: Block entity info (command block, spawner, container, etc.)
                            if let Some(extra) = &info.extra_line {
                                ui.label(
                                    RichText::new(extra)
                                        .font(FontId::monospace(9.5))
                                        .color(Color32::from_rgb(255, 200, 100)),
                                );
                            }

                            // Line 5: Mod / Namespace name in classic WAILA italic blue
                            ui.label(
                                RichText::new(&info.mod_name)
                                    .italics()
                                    .size(10.5)
                                    .color(Color32::from_rgb(100, 148, 255)),
                            );
                        });
                    });
                });
        });
}

fn resolve_hovered_block(editor: &EditorState) -> Option<BlockHudInfo> {
    let hit = editor.hover_hit?;
    let world = editor.world.as_ref()?;
    let dim = world.active_dim;
    let bp = hit.block_pos;

    let cp = ChunkPos::new(bp.x.div_euclid(16), bp.z.div_euclid(16));
    let lx = bp.x.rem_euclid(16) as usize;
    let lz = bp.z.rem_euclid(16) as usize;
    let loaded_chunk = world.get_loaded_chunk(dim, cp);
    let mut bid = loaded_chunk
        .map(|c| c.get_block(lx, bp.y, lz))
        .unwrap_or(BlockStateId::AIR);
    let mut world_tag = None;
    if bid == BlockStateId::AIR
        && editor.compare.is_active()
        && let Some((mcedit_core::DiffKind::OnlyInB, _, id_b)) = editor.inspect_compare_block(bp)
        && id_b != BlockStateId::AIR
    {
        bid = id_b;
        world_tag = Some("(World B)");
    }
    if bid == BlockStateId::AIR {
        return None;
    }

    let reg = editor.registry.read();
    let state = reg.get_state(bid);
    let meta = reg.get_meta(bid);
    if meta.is_air {
        return None;
    }

    // Look up block entity at this coordinate if the chunk is loaded (World A)
    let be_extra = if world_tag.is_none() {
        loaded_chunk.and_then(|chunk| {
            chunk
                .block_entities
                .iter()
                .find(|be| {
                    be.get_int("x") == Some(bp.x)
                        && be.get_int("y") == Some(bp.y)
                        && be.get_int("z") == Some(bp.z)
                })
                .and_then(extract_block_entity_summary)
        })
    } else {
        None
    };

    Some(format_block_hud_info(state, meta, be_extra, world_tag))
}

pub fn format_block_hud_info(
    state: &BlockState,
    meta: &BlockMeta,
    extra_line: Option<String>,
    world_tag: Option<&'static str>,
) -> BlockHudInfo {
    let (namespace, slug) = state
        .name
        .split_once(':')
        .unwrap_or(("minecraft", state.name.as_str()));

    let clean_meta_name = {
        let raw = meta.display_name.trim();
        // Strip redundant trailing " (namespace:id[props])" appended by BlockRegistry::intern
        if let Some(paren_idx) = raw.rfind(" (")
            && raw.ends_with(')')
            && (raw[paren_idx..].contains(':') || raw[paren_idx..].contains('['))
        {
            raw[..paren_idx].trim()
        } else {
            raw
        }
    };
    let display_name = if meta.visual_base_id.is_some() && !meta.is_air {
        // Synthesized from a visual fallback base (e.g. cherry_log -> oak_log):
        // derive the true human-readable name from the block's own identifier slug.
        prettify_identifier(slug)
    } else if !clean_meta_name.is_empty()
        && clean_meta_name != "Unknown Block"
        && clean_meta_name != state.name
        && !clean_meta_name.contains(':')
    {
        clean_meta_name.to_string()
    } else {
        prettify_identifier(slug)
    };

    let block_id_line = match meta.legacy_id {
        Some((id, data)) => format!("{} ({id}:{data})", state.name),
        None => state.name.clone(),
    };

    let properties_line = if state.properties.is_empty() {
        None
    } else {
        let mut joined = String::new();
        for (i, (k, v)) in state.properties.iter().enumerate() {
            if i > 0 {
                joined.push_str(", ");
            }
            joined.push_str(k);
            joined.push('=');
            joined.push_str(v);
        }
        Some(truncate_chars(&joined, 60).into_owned())
    };

    let mod_name = if namespace.eq_ignore_ascii_case("minecraft") {
        "Minecraft".to_string()
    } else {
        prettify_identifier(namespace)
    };

    let (icon_face, tint) = block_icon_face_and_tint(meta);
    let tile = meta.face_tiles[icon_face.index()];
    let aux_tile = meta.face_tiles[Face::Up.index()];

    BlockHudInfo {
        display_name,
        block_name: state.name.clone(),
        block_id_line,
        properties_line,
        extra_line,
        mod_name,
        shape: meta.shape,
        tile,
        aux_tile,
        tint,
        world_tag,
    }
}

/// Picks the primary icon face and RGB tint for a block in WAILA and Block Picker.
pub fn block_icon_face_and_tint(meta: &BlockMeta) -> (Face, [u8; 3]) {
    let icon_face = match meta.shape {
        BlockShape::Liquid
        | BlockShape::Rail
        | BlockShape::Redstone
        | BlockShape::Carpet
        | BlockShape::SnowLayer
        | BlockShape::PressurePlate => Face::Up,
        _ => Face::North,
    };
    let tint = if should_tint_face(meta, icon_face) {
        let m = meta.tint.rgb_multiplier();
        [
            (m[0] * 255.0).clamp(0.0, 255.0) as u8,
            (m[1] * 255.0).clamp(0.0, 255.0) as u8,
            (m[2] * 255.0).clamp(0.0, 255.0) as u8,
        ]
    } else {
        [255, 255, 255]
    };
    (icon_face, tint)
}

/// Draws a crisp shape-aware block icon directly from the active terrain atlas.
/// Sprite-sheet and non-cube models (lanterns, chains, rods, candles, campfires, banners,
/// heads, stairs, slabs, torches, fences, etc.) are composed from their exact Mojang sub-UVs
/// instead of dumping raw unwrapped sprite sheets.
#[allow(clippy::too_many_arguments)]
pub fn draw_block_icon(
    painter: &egui::Painter,
    rect: Rect,
    atlas_tex_id: TextureId,
    shape: BlockShape,
    block_name: &str,
    tile: [u8; 2],
    aux_tile: [u8; 2],
    tint_rgb: [u8; 3],
) {
    let tint = Color32::from_rgb(tint_rgb[0], tint_rgb[1], tint_rgb[2]);
    let w = rect.width();
    let h = rect.height();

    // Helper: draw a sub-rectangle of `tile` (in 0..16 pixel coordinates) at logical 0..16 icon coords
    let draw_part = |t: [u8; 2], src_px: [f32; 4], dst_px: [f32; 4], col: Color32| {
        let eps = 0.04;
        let su0 = if src_px[2] - src_px[0] > eps * 2.0 { src_px[0] + eps } else { src_px[0] };
        let su1 = if src_px[2] - src_px[0] > eps * 2.0 { src_px[2] - eps } else { src_px[2] };
        let sv0 = if src_px[3] - src_px[1] > eps * 2.0 { src_px[1] + eps } else { src_px[1] };
        let sv1 = if src_px[3] - src_px[1] > eps * 2.0 { src_px[3] - eps } else { src_px[3] };
        let [u0, v0, u1, v1] =
            TextureAtlas::tile_sub_uv(t, [su0 / 16.0, sv0 / 16.0, su1 / 16.0, sv1 / 16.0]);
        let uv = Rect::from_min_max(Pos2::new(u0, v0), Pos2::new(u1, v1));
        let dst = Rect::from_min_max(
            Pos2::new(rect.min.x + (dst_px[0] / 16.0) * w, rect.min.y + (dst_px[1] / 16.0) * h),
            Pos2::new(rect.min.x + (dst_px[2] / 16.0) * w, rect.min.y + (dst_px[3] / 16.0) * h),
        );
        painter.image(atlas_tex_id, dst, uv, col);
    };

    match shape {
        BlockShape::Lantern => {
            // Top chain loop + cap + glowing lantern body centered cleanly
            draw_part(tile, [11.0, 1.0, 14.0, 5.0], [5.5, 0.0, 10.5, 4.5], tint);
            draw_part(tile, [1.0, 0.0, 5.0, 2.0], [4.5, 4.0, 11.5, 7.0], tint);
            draw_part(tile, [0.0, 2.0, 6.0, 9.0], [3.0, 7.0, 13.0, 16.0], tint);
        }
        BlockShape::Chain => {
            draw_part(tile, [0.0, 0.0, 3.0, 16.0], [6.0, 0.0, 10.0, 16.0], tint);
        }
        BlockShape::Rod => {
            if block_name.contains("lightning_rod") {
                draw_part(tile, [0.0, 0.0, 4.0, 4.0], [5.0, 1.0, 11.0, 6.0], tint);
                draw_part(tile, [0.0, 4.0, 2.0, 16.0], [6.5, 6.0, 9.5, 16.0], tint);
            } else if block_name.contains("end_rod") {
                draw_part(tile, [0.0, 0.0, 2.0, 15.0], [6.5, 0.5, 9.5, 13.5], tint);
                draw_part(tile, [2.0, 6.0, 6.0, 7.0], [5.0, 13.5, 11.0, 15.5], tint);
            } else {
                draw_part(tile, [4.0, 0.0, 12.0, 16.0], [5.0, 0.0, 11.0, 16.0], tint);
            }
        }
        BlockShape::Candle => {
            if block_name.contains("sea_pickle") {
                draw_part(tile, [4.0, 1.0, 8.0, 5.0], [5.5, 2.0, 10.5, 5.5], tint);
                draw_part(tile, [0.0, 5.0, 4.0, 11.0], [4.0, 5.0, 12.0, 15.0], tint);
            } else {
                draw_part(tile, [0.0, 5.0, 1.0, 6.0], [7.2, 2.0, 8.8, 4.5], tint);
                draw_part(tile, [0.0, 8.0, 2.0, 14.0], [5.5, 4.5, 10.5, 15.5], tint);
            }
        }
        BlockShape::Campfire => {
            draw_part(tile, [0.0, 0.0, 16.0, 4.0], [1.0, 10.5, 15.0, 15.0], tint);
            draw_part(tile, [0.0, 0.0, 16.0, 4.0], [2.0, 6.5, 14.0, 10.5], tint);
        }
        BlockShape::StandingBanner | BlockShape::WallBanner => {
            // Wooden pole + top crossbar + tall colored wool banner cloth
            draw_part(aux_tile, [6.0, 0.0, 10.0, 16.0], [7.0, 1.0, 9.0, 16.0], Color32::WHITE);
            draw_part(aux_tile, [0.0, 0.0, 16.0, 4.0], [3.0, 1.0, 13.0, 3.0], Color32::WHITE);
            draw_part(tile, [0.0, 0.0, 16.0, 16.0], [3.5, 3.0, 12.5, 14.0], tint);
        }
        BlockShape::SignPost | BlockShape::WallSign => {
            draw_part(tile, [6.0, 0.0, 10.0, 16.0], [7.0, 10.0, 9.0, 15.5], tint);
            draw_part(tile, [0.0, 0.0, 16.0, 10.0], [1.0, 2.0, 15.0, 10.5], tint);
        }
        BlockShape::Head | BlockShape::WallHead => {
            let head_dst = Rect::from_min_max(
                Pos2::new(rect.min.x + w * 0.125, rect.min.y + h * 0.125),
                Pos2::new(rect.max.x - w * 0.125, rect.max.y - h * 0.125),
            );
            let [u0, v0, u1, v1] = TextureAtlas::tile_uv(tile);
            painter.image(
                atlas_tex_id,
                head_dst,
                Rect::from_min_max(Pos2::new(u0, v0), Pos2::new(u1, v1)),
                tint,
            );
            painter.rect_stroke(
                head_dst,
                1.0,
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(0, 0, 0, 120)),
                egui::StrokeKind::Outside,
            );
        }
        BlockShape::Torch => {
            draw_part(tile, [7.0, 6.0, 9.0, 16.0], [6.0, 1.5, 10.0, 15.5], tint);
        }
        BlockShape::Lever => {
            draw_part(tile, [7.0, 6.0, 9.0, 16.0], [6.0, 2.0, 10.0, 14.5], tint);
        }
        BlockShape::Slab => {
            draw_part(tile, [0.0, 8.0, 16.0, 16.0], [0.0, 8.0, 16.0, 16.0], tint);
        }
        BlockShape::Stairs => {
            draw_part(tile, [0.0, 8.0, 16.0, 16.0], [0.0, 8.0, 16.0, 16.0], tint);
            draw_part(tile, [8.0, 0.0, 16.0, 8.0], [8.0, 0.0, 16.0, 8.0], tint);
        }
        BlockShape::Carpet | BlockShape::PressurePlate => {
            draw_part(tile, [0.0, 12.0, 16.0, 16.0], [0.0, 12.0, 16.0, 16.0], tint);
        }
        BlockShape::SnowLayer => {
            draw_part(tile, [0.0, 11.0, 16.0, 16.0], [0.0, 11.0, 16.0, 16.0], tint);
        }
        BlockShape::Fence | BlockShape::FenceGate => {
            draw_part(tile, [0.0, 4.0, 16.0, 6.5], [1.0, 4.5, 15.0, 6.5], tint);
            draw_part(tile, [0.0, 10.0, 16.0, 12.5], [1.0, 10.0, 15.0, 12.0], tint);
            draw_part(tile, [6.0, 0.0, 10.0, 16.0], [2.0, 1.0, 5.5, 15.5], tint);
            draw_part(tile, [6.0, 0.0, 10.0, 16.0], [10.5, 1.0, 14.0, 15.5], tint);
        }
        BlockShape::Wall => {
            draw_part(tile, [0.0, 4.0, 16.0, 16.0], [0.5, 5.0, 15.5, 15.5], tint);
            draw_part(tile, [4.0, 0.0, 12.0, 16.0], [4.5, 1.5, 11.5, 15.5], tint);
        }
        BlockShape::Button => {
            draw_part(tile, [4.0, 6.0, 12.0, 10.0], [4.0, 10.0, 12.0, 14.0], tint);
        }
        BlockShape::Bed => {
            draw_part(tile, [0.0, 7.0, 16.0, 16.0], [0.0, 7.0, 16.0, 16.0], tint);
        }
        _ => {
            let [u0, v0, u1, v1] = TextureAtlas::tile_uv(tile);
            let uv_rect = Rect::from_min_max(Pos2::new(u0, v0), Pos2::new(u1, v1));
            painter.image(atlas_tex_id, rect, uv_rect, tint);
        }
    }
}

fn extract_block_entity_summary(be: &NbtCompound) -> Option<String> {
    if let Some(cmd) = be.get_string("Command") {
        let t = cmd.trim();
        if !t.is_empty() {
            return Some(format!("Command: {}", truncate_chars(t, 52)));
        }
    }
    if let Some(spawn_data) = be.get_compound("SpawnData") {
        let entity_id = spawn_data
            .get_compound("entity")
            .and_then(|e| e.get_string("id"))
            .or_else(|| spawn_data.get_string("id"));
        if let Some(eid) = entity_id {
            let slug = eid.strip_prefix("minecraft:").unwrap_or(eid);
            return Some(format!("Spawner: {}", prettify_identifier(slug)));
        }
    } else if let Some(eid) = be.get_string("EntityId") {
        let slug = eid.strip_prefix("minecraft:").unwrap_or(eid);
        return Some(format!("Spawner: {}", prettify_identifier(slug)));
    }
    if let Some(items) = be.get_list("Items") {
        let n = items.len();
        if n > 0 {
            return Some(format!(
                "Container: {n} {}",
                if n == 1 { "stack" } else { "stacks" }
            ));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcedit_core::BlockRegistry;
    use mcedit_nbt::{NbtList, NbtTag};

    #[test]
    fn formats_vanilla_modded_and_block_entity_waila_info() {
        let mut reg = BlockRegistry::with_pre113_defaults();

        // 1. Grass block
        let grass_id = reg.intern(BlockState::new("minecraft:grass_block").with_prop("snowy", "false"));
        let grass = format_block_hud_info(reg.get_state(grass_id), reg.get_meta(grass_id), None, None);
        assert_eq!(grass.display_name, "Grass Block");
        assert_eq!(grass.mod_name, "Minecraft");
        assert_eq!(grass.properties_line.as_deref(), Some("snowy=false"));

        // 2. Modded block fallback prettifies both block name and mod namespace
        let mod_id = reg.intern(BlockState::new("biomes_o_plenty:cherry_log").with_prop("axis", "y"));
        let modded = format_block_hud_info(reg.get_state(mod_id), reg.get_meta(mod_id), None, None);
        assert_eq!(modded.display_name, "Cherry Log");
        assert_eq!(modded.mod_name, "Biomes O Plenty");
        assert_eq!(modded.properties_line.as_deref(), Some("axis=y"));

        // 3. Block entity extras: command block & chest
        let mut cb = NbtCompound::new();
        cb.insert("Command", "/tp @a 0 64 0");
        assert_eq!(
            extract_block_entity_summary(&cb).as_deref(),
            Some("Command: /tp @a 0 64 0")
        );

        let mut chest = NbtCompound::new();
        chest.insert(
            "Items",
            NbtList::from_items(vec![NbtTag::Compound(NbtCompound::new())]).unwrap(),
        );
        assert_eq!(
            extract_block_entity_summary(&chest).as_deref(),
            Some("Container: 1 stack")
        );
    }
}
