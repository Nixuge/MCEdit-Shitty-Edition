use super::mc_text::extract_mc_styled_text;
use crate::ui::prettify_identifier;
use glam::Vec3;
use mcedit_core::{BlockRegistry, BlockStateId, Face, read_nbt_pos3};
use mcedit_nbt::NbtCompound;
use mcedit_render::StyledSpan;

#[derive(Debug, Clone)]
pub struct EntityDisplay {
    pub pos: Vec3,
    pub slug: String,
    pub primary_name: Vec<StyledSpan>,
    pub subtitle: Option<String>,
    pub atlas_tile: Option<[u8; 2]>,
    /// True for invisible armor stands (Minecraft holographic floating nametags):
    /// rendered with only the name in crisp MC pixel font on a flat gray background.
    pub mc_nametag_only: bool,
}

/// Fast zero-alloc raw position lookup used to distance/frustum-cull entities before full extraction.
#[inline]
pub(super) fn entity_raw_pos(ent: &NbtCompound) -> Option<Vec3> {
    read_nbt_pos3(ent).map(|c| Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32))
}

/// Extracts display name, icon slug, optional subtitle, and world position from an entity NBT compound.
pub fn extract_entity_display(
    ent: &NbtCompound,
    reg: &BlockRegistry,
) -> Option<EntityDisplay> {
    let raw_pos = entity_raw_pos(ent)?;

    let raw_id = ent.get_string("id").unwrap_or("unknown");
    let slug = normalize_entity_slug(raw_id);
    let pretty_type = prettify_identifier(&slug);

    let custom_name = ent
        .get("CustomName")
        .map(extract_mc_styled_text)
        .filter(|spans| spans.iter().any(|s| !s.text.trim().is_empty()));

    let mut atlas_tile: Option<[u8; 2]> = None;
    let mut text_display_spans: Option<Vec<StyledSpan>> = None;
    let extra_detail = match slug.as_str() {
        "item" => ent.get_compound("Item").and_then(|item| {
            let item_id = item.get_string("id")?;
            let item_slug = item_id.strip_prefix("minecraft:").unwrap_or(item_id);
            atlas_tile = block_tile_for_id(item_id, reg);
            let cnt = item
                .get_byte("Count")
                .map(|b| b as i32)
                .or_else(|| item.get_int("count"))
                .unwrap_or(1);
            if cnt > 1 {
                Some(format!("{} x{}", prettify_identifier(item_slug), cnt))
            } else {
                Some(prettify_identifier(item_slug))
            }
        }),
        "item_frame" | "glow_item_frame" => ent.get_compound("Item").and_then(|item| {
            let item_id = item.get_string("id")?;
            let item_slug = item_id.strip_prefix("minecraft:").unwrap_or(item_id);
            atlas_tile = block_tile_for_id(item_id, reg);
            Some(prettify_identifier(item_slug))
        }),
        "painting" => ent
            .get_string("variant")
            .or_else(|| ent.get_string("Motive"))
            .map(|m| prettify_identifier(m.strip_prefix("minecraft:").unwrap_or(m))),
        "villager" => ent
            .get_compound("VillagerData")
            .and_then(|vd| vd.get_string("profession"))
            .map(|p| p.strip_prefix("minecraft:").unwrap_or(p))
            .filter(|&p| p != "none")
            .map(prettify_identifier),
        "text_display" => {
            if let Some(tag) = ent.get("text") {
                let spans = extract_mc_styled_text(tag);
                if spans.iter().any(|s| !s.text.trim().is_empty()) {
                    text_display_spans = Some(spans);
                }
            }
            None
        }
        "block_display" => ent
            .get_compound("block_state")
            .and_then(|bs| bs.get_string("Name"))
            .map(|name| {
                atlas_tile = block_tile_for_id(name, reg);
                prettify_identifier(name.strip_prefix("minecraft:").unwrap_or(name))
            }),
        "item_display" => ent
            .get_compound("item")
            .and_then(|it| it.get_string("id"))
            .map(|name| {
                atlas_tile = block_tile_for_id(name, reg);
                prettify_identifier(name.strip_prefix("minecraft:").unwrap_or(name))
            }),
        "falling_block" => ent
            .get_compound("BlockState")
            .and_then(|bs| bs.get_string("Name"))
            .or_else(|| ent.get_string("Block"))
            .map(|name| {
                atlas_tile = block_tile_for_id(name, reg);
                prettify_identifier(name.strip_prefix("minecraft:").unwrap_or(name))
            }),
        _ => None,
    };

    let is_invisible_armor_stand =
        slug == "armor_stand" && ent.get_bool("Invisible").unwrap_or(false);

    let (primary_name, subtitle) = if is_invisible_armor_stand {
        let name = custom_name.unwrap_or_else(|| vec![StyledSpan::plain(pretty_type)]);
        (name, None)
    } else if let Some(cn) = custom_name {
        let sub = match extra_detail {
            Some(d) => format!("{pretty_type} • {d}"),
            None => pretty_type,
        };
        (cn, Some(sub))
    } else if slug == "text_display"
        && let Some(txt) = text_display_spans
    {
        (txt, Some("Text Display".to_string()))
    } else {
        (vec![StyledSpan::plain(pretty_type)], extra_detail)
    };

    let y_offset = match slug.as_str() {
        "armor_stand" => {
            if ent.get_bool("Marker").unwrap_or(false) {
                0.25
            } else if ent.get_bool("Small").unwrap_or(false) {
                1.15
            } else {
                2.05
            }
        }
        "item" | "experience_orb" | "arrow" => 0.65,
        "iron_golem" | "enderman" | "warden" => 2.75,
        "villager" | "zombie" | "skeleton" | "creeper" | "witch" | "piglin"
        | "zombified_piglin" => 2.05,
        _ => 1.35,
    };

    Some(EntityDisplay {
        pos: Vec3::new(raw_pos.x, raw_pos.y + y_offset, raw_pos.z),
        slug,
        primary_name,
        subtitle,
        atlas_tile,
        mc_nametag_only: is_invisible_armor_stand,
    })
}

fn block_tile_for_id(id: &str, reg: &BlockRegistry) -> Option<[u8; 2]> {
    let bid = reg.resolve_name_readonly(id)?;
    if bid == BlockStateId::AIR {
        return None;
    }
    Some(reg.get_meta(bid).face_tiles[Face::North.index()])
}

pub(super) fn normalize_entity_slug(raw: &str) -> String {
    let stripped = raw.strip_prefix("minecraft:").unwrap_or(raw);
    match stripped {
        "PigZombie" => "zombified_piglin".to_string(),
        "MinecartRideable" => "minecart".to_string(),
        "MinecartChest" => "chest_minecart".to_string(),
        "MinecartHopper" => "hopper_minecart".to_string(),
        "MinecartTNT" => "tnt_minecart".to_string(),
        "MinecartFurnace" => "furnace_minecart".to_string(),
        "PrimedTnt" => "tnt".to_string(),
        "XPOrb" => "experience_orb".to_string(),
        "VillagerGolem" => "iron_golem".to_string(),
        "SnowMan" => "snow_golem".to_string(),
        "Ozelot" => "ocelot".to_string(),
        "EntityHorse" => "horse".to_string(),
        "LavaSlime" => "magma_cube".to_string(),
        "MushroomCow" => "mooshroom".to_string(),
        "FallingSand" => "falling_block".to_string(),
        "EnderCrystal" => "end_crystal".to_string(),
        other => {
            // Convert legacy CamelCase (e.g. "ArmorStand", "ItemFrame", "CaveSpider") -> snake_case
            let mut out = String::with_capacity(other.len() + 4);
            for (i, ch) in other.chars().enumerate() {
                if ch.is_ascii_uppercase() {
                    if i > 0 && !out.ends_with('_') {
                        out.push('_');
                    }
                    out.push(ch.to_ascii_lowercase());
                } else {
                    out.push(ch);
                }
            }
            out
        }
    }
}
