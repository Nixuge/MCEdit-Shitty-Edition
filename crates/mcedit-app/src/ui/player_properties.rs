use crate::editor::EditorState;
use crate::tools::ToolId;
use egui::{Color32, Context, RichText, Ui};
use glam::DVec3;
use mcedit_core::{DimensionId, PlayerData, UndoEntry, UndoKind};
use mcedit_nbt::{NbtCompound, NbtList, NbtTag};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum PlayerPropTab {
    #[default]
    General,
    Abilities,
    Respawn,
    Inventory,
}

#[derive(Debug, Clone)]
pub struct ItemSummary {
    pub slot_label: String,
    pub item_id: String,
    pub count: i32,
}

#[derive(Debug, Clone)]
pub struct PlayerPropertiesDraft {
    pub player_id: String,
    pub display_name: String,
    pub uuid: Option<String>,
    pub is_singleplayer: bool,
    pub data_version: Option<i32>,
    active_tab: PlayerPropTab,

    // Location
    pub dimension: DimensionId,
    pub custom_dim_id: i32,
    pub pos: [f64; 3],
    pub rotation: [f32; 2],

    // Game mode & vitals
    pub game_mode: i32, // -1 = inherit/absent, 0..=3 = Survival/Creative/Adventure/Spectator
    pub health: f32,
    pub absorption: f32,
    pub food_level: i32,
    pub food_saturation: f32,
    pub food_exhaustion: f32,
    pub air: i16,
    pub fire: i16,
    pub fall_distance: f64,
    pub xp_level: i32,
    pub xp_p: f32,
    pub xp_total: i32,
    pub score: i32,
    pub selected_slot: i32,
    pub invulnerable: bool,
    pub on_ground: bool,

    // Abilities
    pub ab_invulnerable: bool,
    pub ab_may_fly: bool,
    pub ab_flying: bool,
    pub ab_instabuild: bool,
    pub ab_may_build: bool,
    pub ab_fly_speed: f32,
    pub ab_walk_speed: f32,

    // Respawn / Bed spawn (compatible with pre-1.13 SpawnX/Y/Z, 1.16+ SpawnDimension, & 1.21.5+/26.x `respawn` compound)
    pub uses_modern_respawn: bool,
    pub has_respawn: bool,
    pub respawn_pos: [i32; 3],
    pub respawn_dim: DimensionId,
    pub respawn_forced: bool,

    // Inventory & Ender chest summary + clear toggles
    pub inventory_items: Vec<ItemSummary>,
    pub ender_items: Vec<ItemSummary>,
    pub clear_inventory: bool,
    pub clear_ender_chest: bool,
}

fn read_nbt_f32(comp: &NbtCompound, key: &str) -> Option<f32> {
    match comp.get(key)? {
        NbtTag::Float(v) => Some(*v),
        NbtTag::Double(v) => Some(*v as f32),
        NbtTag::Short(v) => Some(*v as f32),
        NbtTag::Int(v) => Some(*v as f32),
        NbtTag::Byte(v) => Some(*v as f32),
        _ => None,
    }
}

fn read_nbt_f64(comp: &NbtCompound, key: &str) -> Option<f64> {
    match comp.get(key)? {
        NbtTag::Double(v) => Some(*v),
        NbtTag::Float(v) => Some(*v as f64),
        NbtTag::Int(v) => Some(*v as f64),
        NbtTag::Short(v) => Some(*v as f64),
        _ => None,
    }
}

fn read_nbt_i32(comp: &NbtCompound, key: &str) -> Option<i32> {
    match comp.get(key)? {
        NbtTag::Int(v) => Some(*v),
        NbtTag::Short(v) => Some(*v as i32),
        NbtTag::Byte(v) => Some(*v as i32),
        NbtTag::Long(v) => Some(*v as i32),
        _ => None,
    }
}

fn read_nbt_bool(comp: &NbtCompound, key: &str) -> Option<bool> {
    match comp.get(key)? {
        NbtTag::Byte(v) => Some(*v != 0),
        NbtTag::Int(v) => Some(*v != 0),
        _ => None,
    }
}

fn parse_dim_tag(tag: Option<&NbtTag>) -> DimensionId {
    match tag {
        Some(NbtTag::Int(i)) => DimensionId::from_id(*i),
        Some(NbtTag::String(s)) => match s.as_str() {
            "minecraft:overworld" | "overworld" => DimensionId::Overworld,
            "minecraft:the_nether" | "the_nether" => DimensionId::Nether,
            "minecraft:the_end" | "the_end" => DimensionId::End,
            _ => DimensionId::Overworld,
        },
        _ => DimensionId::Overworld,
    }
}

fn dim_to_mc_string(dim: DimensionId) -> String {
    match dim {
        DimensionId::Overworld => "minecraft:overworld".to_string(),
        DimensionId::Nether => "minecraft:the_nether".to_string(),
        DimensionId::End => "minecraft:the_end".to_string(),
        DimensionId::Custom(id) => format!("minecraft:dim_{id}"),
    }
}

fn extract_item_list(nbt: &NbtCompound, key: &str) -> Vec<ItemSummary> {
    let mut out = Vec::new();
    let Some(list) = nbt.get_list(key) else {
        return out;
    };
    for (idx, item) in list.items().iter().enumerate() {
        let NbtTag::Compound(c) = item else {
            continue;
        };
        let slot_label = read_nbt_i32(c, "Slot")
            .map(|s| format!("Slot {s}"))
            .unwrap_or_else(|| format!("#{idx}"));
        let item_id = match c.get("id") {
            Some(NbtTag::String(s)) => s.clone(),
            Some(NbtTag::Short(id)) => format!("legacy:{id}"),
            Some(NbtTag::Int(id)) => format!("legacy:{id}"),
            _ => "unknown".to_string(),
        };
        let count = read_nbt_i32(c, "count")
            .or_else(|| read_nbt_i32(c, "Count"))
            .unwrap_or(1);
        out.push(ItemSummary {
            slot_label,
            item_id,
            count,
        });
    }
    out
}

impl PlayerPropertiesDraft {
    pub fn from_player(p: &PlayerData) -> Self {
        let nbt = &p.raw_nbt;
        let data_version = nbt.get_int("DataVersion");
        let custom_dim_id = match p.dimension {
            DimensionId::Custom(id) => id,
            _ => 0,
        };

        let game_mode = nbt.get_int("playerGameType").unwrap_or(-1);
        // Pre-1.9 stores `HealF` (Float) + `Health` (Short); 1.9+ stores `Health` (Float)
        let health = read_nbt_f32(nbt, "HealF")
            .or_else(|| read_nbt_f32(nbt, "Health"))
            .unwrap_or(20.0);
        let absorption = read_nbt_f32(nbt, "AbsorptionAmount").unwrap_or(0.0);
        let food_level = read_nbt_i32(nbt, "foodLevel").unwrap_or(20);
        let food_saturation = read_nbt_f32(nbt, "foodSaturationLevel").unwrap_or(5.0);
        let food_exhaustion = read_nbt_f32(nbt, "foodExhaustionLevel").unwrap_or(0.0);
        let air = read_nbt_i32(nbt, "Air").unwrap_or(300) as i16;
        let fire = read_nbt_i32(nbt, "Fire").unwrap_or(-20) as i16;
        let fall_distance = read_nbt_f64(nbt, "fall_distance")
            .or_else(|| read_nbt_f64(nbt, "FallDistance"))
            .unwrap_or(0.0);
        let xp_level = read_nbt_i32(nbt, "XpLevel").unwrap_or(0);
        let xp_p = read_nbt_f32(nbt, "XpP").unwrap_or(0.0);
        let xp_total = read_nbt_i32(nbt, "XpTotal").unwrap_or(0);
        let score = read_nbt_i32(nbt, "Score").unwrap_or(0);
        let selected_slot = read_nbt_i32(nbt, "SelectedItemSlot").unwrap_or(0);
        let invulnerable = read_nbt_bool(nbt, "Invulnerable").unwrap_or(false);
        let on_ground = read_nbt_bool(nbt, "OnGround").unwrap_or(true);

        let ab = nbt.get_compound("abilities");
        let ab_invulnerable = ab.and_then(|c| read_nbt_bool(c, "invulnerable")).unwrap_or(false);
        let ab_may_fly = ab.and_then(|c| read_nbt_bool(c, "mayfly")).unwrap_or(false);
        let ab_flying = ab.and_then(|c| read_nbt_bool(c, "flying")).unwrap_or(false);
        let ab_instabuild = ab.and_then(|c| read_nbt_bool(c, "instabuild")).unwrap_or(false);
        let ab_may_build = ab.and_then(|c| read_nbt_bool(c, "mayBuild")).unwrap_or(true);
        let ab_fly_speed = ab.and_then(|c| read_nbt_f32(c, "flySpeed")).unwrap_or(0.05);
        let ab_walk_speed = ab.and_then(|c| read_nbt_f32(c, "walkSpeed")).unwrap_or(0.10);

        let uses_modern_respawn = nbt.get_compound("respawn").is_some()
            || data_version.is_some_and(|dv| dv >= 4325);
        let (has_respawn, respawn_pos, respawn_dim, respawn_forced) =
            if let Some(rc) = nbt.get_compound("respawn") {
                let pos = rc
                    .get_int_array("pos")
                    .filter(|a| a.len() >= 3)
                    .map(|a| [a[0], a[1], a[2]])
                    .unwrap_or([0, 64, 0]);
                let dim = parse_dim_tag(rc.get("dimension"));
                let forced = read_nbt_bool(rc, "forced").unwrap_or(false);
                (true, pos, dim, forced)
            } else if let (Some(sx), Some(sy), Some(sz)) = (
                nbt.get_int("SpawnX"),
                nbt.get_int("SpawnY"),
                nbt.get_int("SpawnZ"),
            ) {
                let dim = parse_dim_tag(nbt.get("SpawnDimension"));
                let forced = read_nbt_bool(nbt, "SpawnForced").unwrap_or(false);
                (true, [sx, sy, sz], dim, forced)
            } else {
                (false, [0, 64, 0], DimensionId::Overworld, false)
            };

        let mut inventory_items = extract_item_list(nbt, "Inventory");
        // Minecraft 1.21.5+/26.x stores worn armor/offhand in `equipment` compound
        if let Some(eq) = nbt.get_compound("equipment") {
            for (slot_key, tag) in eq.iter() {
                if let NbtTag::Compound(c) = tag
                    && let Some(item_id) = c.get_string("id")
                {
                    let count = read_nbt_i32(c, "count")
                        .or_else(|| read_nbt_i32(c, "Count"))
                        .unwrap_or(1);
                    inventory_items.push(ItemSummary {
                        slot_label: format!("Equip: {slot_key}"),
                        item_id: item_id.to_string(),
                        count,
                    });
                }
            }
        }
        let ender_items = extract_item_list(nbt, "EnderItems");

        Self {
            player_id: p.id.clone(),
            display_name: p.display_name.clone(),
            uuid: p.uuid_string(),
            is_singleplayer: p.is_singleplayer,
            data_version,
            active_tab: PlayerPropTab::General,
            dimension: p.dimension,
            custom_dim_id,
            pos: [p.pos.x, p.pos.y, p.pos.z],
            rotation: p.rotation,
            game_mode,
            health,
            absorption,
            food_level,
            food_saturation,
            food_exhaustion,
            air,
            fire,
            fall_distance,
            xp_level,
            xp_p,
            xp_total,
            score,
            selected_slot,
            invulnerable,
            on_ground,
            ab_invulnerable,
            ab_may_fly,
            ab_flying,
            ab_instabuild,
            ab_may_build,
            ab_fly_speed,
            ab_walk_speed,
            uses_modern_respawn,
            has_respawn,
            respawn_pos,
            respawn_dim,
            respawn_forced,
            inventory_items,
            ender_items,
            clear_inventory: false,
            clear_ender_chest: false,
        }
    }

    /// Writes all edited properties back into `player` (preserving pre-1.13 & post-1.13 NBT tag types).
    pub fn apply_to_player(&self, p: &mut PlayerData) {
        p.dimension = match self.dimension {
            DimensionId::Custom(_) => DimensionId::Custom(self.custom_dim_id),
            other => other,
        };
        p.pos = DVec3::new(self.pos[0], self.pos[1], self.pos[2]);
        p.rotation = self.rotation;

        let nbt = &mut p.raw_nbt;
        if self.game_mode >= 0 {
            nbt.insert("playerGameType", self.game_mode);
        } else {
            nbt.remove("playerGameType");
        }

        // Preserve 1.8.9 `Short Health` + `Float HealF` when present; otherwise write `Float Health`
        if nbt.contains_key("HealF") || matches!(nbt.get("Health"), Some(NbtTag::Short(_))) {
            nbt.insert("Health", self.health.round().clamp(0.0, i16::MAX as f32) as i16);
            nbt.insert("HealF", self.health);
        } else {
            nbt.insert("Health", self.health);
        }
        nbt.insert("AbsorptionAmount", self.absorption);
        nbt.insert("foodLevel", self.food_level);
        nbt.insert("foodSaturationLevel", self.food_saturation);
        nbt.insert("foodExhaustionLevel", self.food_exhaustion);
        nbt.insert("Air", self.air);
        nbt.insert("Fire", self.fire);
        if nbt.contains_key("fall_distance") {
            nbt.insert("fall_distance", self.fall_distance);
        } else {
            nbt.insert("FallDistance", self.fall_distance as f32);
        }
        nbt.insert("XpLevel", self.xp_level);
        nbt.insert("XpP", self.xp_p.clamp(0.0, 1.0));
        nbt.insert("XpTotal", self.xp_total);
        nbt.insert("Score", self.score);
        nbt.insert("SelectedItemSlot", self.selected_slot.clamp(0, 8));
        nbt.insert("Invulnerable", i8::from(self.invulnerable));
        nbt.insert("OnGround", i8::from(self.on_ground));

        // Abilities compound (same schema from 1.7 through 26.x)
        let mut abilities = nbt
            .get_compound("abilities")
            .cloned()
            .unwrap_or_default();
        abilities.insert("invulnerable", i8::from(self.ab_invulnerable));
        abilities.insert("mayfly", i8::from(self.ab_may_fly));
        abilities.insert("flying", i8::from(self.ab_flying));
        abilities.insert("instabuild", i8::from(self.ab_instabuild));
        abilities.insert("mayBuild", i8::from(self.ab_may_build));
        abilities.insert("flySpeed", self.ab_fly_speed);
        abilities.insert("walkSpeed", self.ab_walk_speed);
        nbt.insert("abilities", abilities);

        // Respawn / Bed spawn
        if self.has_respawn {
            if self.uses_modern_respawn {
                let mut rc = nbt.get_compound("respawn").cloned().unwrap_or_default();
                rc.insert("pos", NbtTag::IntArray(self.respawn_pos.to_vec()));
                rc.insert("dimension", dim_to_mc_string(self.respawn_dim));
                rc.insert("forced", i8::from(self.respawn_forced));
                nbt.insert("respawn", rc);
            } else {
                nbt.insert("SpawnX", self.respawn_pos[0]);
                nbt.insert("SpawnY", self.respawn_pos[1]);
                nbt.insert("SpawnZ", self.respawn_pos[2]);
                nbt.insert("SpawnForced", i8::from(self.respawn_forced));
                if self.data_version.is_some_and(|dv| dv >= 2500)
                    || nbt.contains_key("SpawnDimension")
                {
                    nbt.insert("SpawnDimension", dim_to_mc_string(self.respawn_dim));
                }
            }
        } else {
            nbt.remove("respawn");
            nbt.remove("SpawnX");
            nbt.remove("SpawnY");
            nbt.remove("SpawnZ");
            nbt.remove("SpawnForced");
            nbt.remove("SpawnDimension");
        }

        if self.clear_inventory {
            nbt.insert("Inventory", NbtList::new_empty());
            if nbt.contains_key("equipment") {
                nbt.insert("equipment", NbtCompound::new());
            }
        }
        if self.clear_ender_chest {
            nbt.insert("EnderItems", NbtList::new_empty());
        }

        p.sync_to_nbt();
    }
}

pub fn draw(ctx: &Context, editor: &mut EditorState) {
    let Some(mut draft) = editor.player_props.take() else {
        return;
    };

    let mut close = false;
    let mut apply = false;
    let mut open_raw_nbt = false;
    let cam_pos = editor.camera.pos;

    egui::Window::new(format!("Player Properties — {}", draft.display_name))
        .id(egui::Id::unique("player_properties_modal"))
        .collapsible(false)
        .resizable(true)
        .default_size([480.0, 440.0])
        .min_size([420.0, 340.0])
        .show(ctx, |ui| {
            // Header identity summary
            ui.horizontal_wrapped(|ui| {
                if let Some(uuid) = &draft.uuid {
                    ui.label(
                        RichText::new(format!("UUID: {uuid}"))
                            .monospace()
                            .size(11.5)
                            .color(Color32::from_rgb(175, 185, 200)),
                    );
                    if ui.small_button("Copy UUID").clicked() {
                        ctx.copy_text(uuid.clone());
                    }
                } else {
                    ui.label(
                        RichText::new(format!("ID: {}", draft.player_id))
                            .monospace()
                            .size(11.5)
                            .color(Color32::from_rgb(175, 185, 200)),
                    );
                }
                if draft.is_singleplayer {
                    ui.label(
                        RichText::new("[level.dat Singleplayer]")
                            .size(11.5)
                            .color(Color32::from_rgb(120, 210, 145)),
                    );
                }
                if let Some(dv) = draft.data_version {
                    ui.label(
                        RichText::new(format!("DataVersion: {dv}"))
                            .size(11.5)
                            .color(Color32::from_rgb(140, 150, 165)),
                    );
                }
            });
            ui.separator();

            // Tab bar
            ui.horizontal(|ui| {
                ui.selectable_value(&mut draft.active_tab, PlayerPropTab::General, "General & Location");
                ui.selectable_value(&mut draft.active_tab, PlayerPropTab::Abilities, "Abilities");
                ui.selectable_value(&mut draft.active_tab, PlayerPropTab::Respawn, "Respawn");
                ui.selectable_value(
                    &mut draft.active_tab,
                    PlayerPropTab::Inventory,
                    format!(
                        "Inventory ({} / {})",
                        draft.inventory_items.len(),
                        draft.ender_items.len()
                    ),
                );
            });
            ui.separator();

            egui::ScrollArea::vertical()
                .max_height(310.0)
                .show(ui, |ui| match draft.active_tab {
                    PlayerPropTab::General => draw_general_tab(ui, &mut draft, cam_pos),
                    PlayerPropTab::Abilities => draw_abilities_tab(ui, &mut draft),
                    PlayerPropTab::Respawn => draw_respawn_tab(ui, &mut draft),
                    PlayerPropTab::Inventory => draw_inventory_tab(ui, &mut draft),
                });

            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Apply (Undoable)").clicked() {
                    apply = true;
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Open Raw NBT...").clicked() {
                        open_raw_nbt = true;
                    }
                });
            });
        });

    if open_raw_nbt {
        if let Some(w) = &editor.world {
            editor.nbt.load_player(w, &draft.player_id);
            editor.active_tool = ToolId::NbtExplorer;
        }
        return;
    }

    if apply {
        if let Some(w) = &mut editor.world {
            let before = w.players.clone();
            if let Some(p) = w.players.iter_mut().find(|p| p.id == draft.player_id) {
                draft.apply_to_player(p);
            }
            let after = w.players.clone();
            w.undo_stack.push(UndoEntry {
                label: format!("Edit Player Properties ({})", draft.display_name),
                dirty_box: None,
                kind: UndoKind::Players { before, after },
            });
            editor.set_toast(format!("Updated player properties for {}.", draft.display_name));
        }
    } else if !close {
        editor.player_props = Some(draft);
    }
}

fn draw_general_tab(ui: &mut Ui, d: &mut PlayerPropertiesDraft, cam_pos: glam::Vec3) {
    ui.strong("Location & Orientation");
    ui.add_space(4.0);
    egui::Grid::new("player_loc_grid")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("Dimension:");
            ui.horizontal(|ui| {
                let dim_lbl = d.dimension.display_name();
                egui::ComboBox::from_id_salt("player_prop_dim")
                    .selected_text(dim_lbl)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut d.dimension, DimensionId::Overworld, "Overworld (0)");
                        ui.selectable_value(&mut d.dimension, DimensionId::Nether, "Nether (-1)");
                        ui.selectable_value(&mut d.dimension, DimensionId::End, "The End (1)");
                        ui.selectable_value(
                            &mut d.dimension,
                            DimensionId::Custom(d.custom_dim_id),
                            "Custom Dimension",
                        );
                    });
                if matches!(d.dimension, DimensionId::Custom(_)) {
                    ui.add(egui::DragValue::new(&mut d.custom_dim_id).prefix("ID: "));
                    d.dimension = DimensionId::Custom(d.custom_dim_id);
                }
            });
            ui.end_row();

            ui.label("Position (X, Y, Z):");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut d.pos[0]).speed(0.25).prefix("X: "));
                ui.add(egui::DragValue::new(&mut d.pos[1]).speed(0.25).prefix("Y: "));
                ui.add(egui::DragValue::new(&mut d.pos[2]).speed(0.25).prefix("Z: "));
                if ui.small_button("Camera").on_hover_text("Copy camera position").clicked() {
                    d.pos = [cam_pos.x as f64, cam_pos.y as f64, cam_pos.z as f64];
                }
            });
            ui.end_row();

            ui.label("Rotation (Yaw, Pitch):");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut d.rotation[0]).speed(1.0).prefix("Yaw: ").suffix("°"));
                ui.add(
                    egui::DragValue::new(&mut d.rotation[1])
                        .speed(1.0)
                        .range(-90.0..=90.0)
                        .prefix("Pitch: ")
                        .suffix("°"),
                );
            });
            ui.end_row();
        });

    ui.add_space(8.0);
    ui.separator();
    ui.strong("Game Mode & Vitals");
    ui.add_space(4.0);

    egui::Grid::new("player_vitals_grid")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("Game Mode:");
            let modes = [
                (-1, "Inherit World Default"),
                (0, "Survival (0)"),
                (1, "Creative (1)"),
                (2, "Adventure (2)"),
                (3, "Spectator (3)"),
            ];
            let mode_lbl = modes
                .iter()
                .find(|(id, _)| *id == d.game_mode)
                .map(|(_, n)| *n)
                .unwrap_or("Custom");
            egui::ComboBox::from_id_salt("player_prop_gamemode")
                .selected_text(mode_lbl)
                .show_ui(ui, |ui| {
                    for (id, lbl) in modes {
                        ui.selectable_value(&mut d.game_mode, id, lbl);
                    }
                });
            ui.end_row();

            ui.label("Health / Absorption:");
            ui.horizontal(|ui| {
                ui.add(
                    egui::DragValue::new(&mut d.health)
                        .speed(0.5)
                        .range(0.0..=1024.0)
                        .prefix("HP: "),
                );
                ui.add(
                    egui::DragValue::new(&mut d.absorption)
                        .speed(0.5)
                        .range(0.0..=1024.0)
                        .prefix("Absorb: "),
                );
                if ui.small_button("Full").clicked() {
                    d.health = 20.0;
                    d.food_level = 20;
                    d.food_saturation = 5.0;
                    d.air = 300;
                    d.fire = -20;
                }
            });
            ui.end_row();

            ui.label("Hunger / Saturation:");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut d.food_level).range(0..=20).prefix("Food: "));
                ui.add(
                    egui::DragValue::new(&mut d.food_saturation)
                        .speed(0.25)
                        .range(0.0..=20.0)
                        .prefix("Sat: "),
                );
                ui.add(
                    egui::DragValue::new(&mut d.food_exhaustion)
                        .speed(0.1)
                        .range(0.0..=40.0)
                        .prefix("Exh: "),
                );
            });
            ui.end_row();

            ui.label("XP Level / Progress / Total:");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut d.xp_level).range(0..=100_000).prefix("Lv: "));
                ui.add(
                    egui::DragValue::new(&mut d.xp_p)
                        .speed(0.02)
                        .range(0.0..=1.0)
                        .prefix("Bar: "),
                );
                ui.add(egui::DragValue::new(&mut d.xp_total).range(0..=i32::MAX).prefix("Total: "));
            });
            ui.end_row();

            ui.label("Air / Fire / Fall Dist:");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut d.air).range(0..=300).prefix("Air: "));
                ui.add(egui::DragValue::new(&mut d.fire).prefix("Fire: "));
                ui.add(
                    egui::DragValue::new(&mut d.fall_distance)
                        .speed(0.25)
                        .range(0.0..=100_000.0)
                        .prefix("Fall: "),
                );
            });
            ui.end_row();

            ui.label("Hotbar Slot / Score:");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut d.selected_slot).range(0..=8).prefix("Slot: "));
                ui.add(egui::DragValue::new(&mut d.score).prefix("Score: "));
            });
            ui.end_row();

            ui.label("State Flags:");
            ui.horizontal(|ui| {
                ui.checkbox(&mut d.invulnerable, "Invulnerable");
                ui.checkbox(&mut d.on_ground, "On Ground");
            });
            ui.end_row();
        });
}

fn draw_abilities_tab(ui: &mut Ui, d: &mut PlayerPropertiesDraft) {
    ui.strong("Player Abilities");
    ui.add_space(6.0);
    ui.checkbox(&mut d.ab_may_fly, "May Fly (allow flight toggle)");
    ui.checkbox(&mut d.ab_flying, "Currently Flying");
    ui.checkbox(&mut d.ab_instabuild, "Instant Build (Creative block break/place)");
    ui.checkbox(&mut d.ab_may_build, "May Build (place/break blocks)");
    ui.checkbox(&mut d.ab_invulnerable, "Invulnerable (Creative/God mode)");

    ui.add_space(8.0);
    egui::Grid::new("player_ab_speeds")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("Fly Speed (default 0.05):");
            ui.add(
                egui::DragValue::new(&mut d.ab_fly_speed)
                    .speed(0.005)
                    .range(0.0..=1.0),
            );
            ui.end_row();

            ui.label("Walk Speed (default 0.10):");
            ui.add(
                egui::DragValue::new(&mut d.ab_walk_speed)
                    .speed(0.005)
                    .range(0.0..=1.0),
            );
            ui.end_row();
        });

    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if ui.button("Preset: Survival").clicked() {
            d.ab_invulnerable = false;
            d.ab_may_fly = false;
            d.ab_flying = false;
            d.ab_instabuild = false;
            d.ab_may_build = true;
            d.ab_fly_speed = 0.05;
            d.ab_walk_speed = 0.10;
        }
        if ui.button("Preset: Creative").clicked() {
            d.ab_invulnerable = true;
            d.ab_may_fly = true;
            d.ab_instabuild = true;
            d.ab_may_build = true;
            d.ab_fly_speed = 0.05;
            d.ab_walk_speed = 0.10;
        }
    });
}

fn draw_respawn_tab(ui: &mut Ui, d: &mut PlayerPropertiesDraft) {
    ui.strong("Respawn / Bed Spawn Point");
    ui.add_space(4.0);
    ui.label(
        RichText::new(if d.uses_modern_respawn {
            "Format: Modern `respawn` compound (1.21.5+ / 26.x)"
        } else {
            "Format: Classic `SpawnX/Y/Z` tags (pre-1.21.5 & 1.8.9)"
        })
        .size(11.5)
        .color(Color32::from_rgb(155, 162, 175)),
    );
    ui.add_space(6.0);
    ui.checkbox(&mut d.has_respawn, "Has Custom Respawn Point");
    if d.has_respawn {
        ui.add_space(4.0);
        egui::Grid::new("player_respawn_grid")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label("Respawn XYZ:");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut d.respawn_pos[0]).prefix("X: "));
                    ui.add(egui::DragValue::new(&mut d.respawn_pos[1]).prefix("Y: "));
                    ui.add(egui::DragValue::new(&mut d.respawn_pos[2]).prefix("Z: "));
                });
                ui.end_row();

                ui.label("Dimension:");
                egui::ComboBox::from_id_salt("player_respawn_dim")
                    .selected_text(d.respawn_dim.display_name())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut d.respawn_dim, DimensionId::Overworld, "Overworld (0)");
                        ui.selectable_value(&mut d.respawn_dim, DimensionId::Nether, "Nether (-1)");
                        ui.selectable_value(&mut d.respawn_dim, DimensionId::End, "The End (1)");
                    });
                ui.end_row();

                ui.label("Forced:");
                ui.checkbox(&mut d.respawn_forced, "Force respawn even without bed/anchor");
                ui.end_row();
            });
    }
}

fn draw_inventory_tab(ui: &mut Ui, d: &mut PlayerPropertiesDraft) {
    ui.horizontal(|ui| {
        ui.strong(format!("Inventory & Equipment ({} stacks)", d.inventory_items.len()));
        ui.checkbox(&mut d.clear_inventory, "Clear on Apply");
    });
    if d.inventory_items.is_empty() {
        ui.label(RichText::new("Empty").color(Color32::from_rgb(145, 152, 165)));
    } else {
        egui::Grid::new("player_inv_list")
            .num_columns(3)
            .striped(true)
            .spacing([14.0, 3.0])
            .show(ui, |ui| {
                for item in &d.inventory_items {
                    ui.label(RichText::new(&item.slot_label).monospace().size(11.5));
                    ui.label(&item.item_id);
                    ui.label(format!("×{}", item.count));
                    ui.end_row();
                }
            });
    }

    ui.add_space(10.0);
    ui.separator();
    ui.horizontal(|ui| {
        ui.strong(format!("Ender Chest ({} stacks)", d.ender_items.len()));
        ui.checkbox(&mut d.clear_ender_chest, "Clear on Apply");
    });
    if d.ender_items.is_empty() {
        ui.label(RichText::new("Empty").color(Color32::from_rgb(145, 152, 165)));
    } else {
        egui::Grid::new("player_ender_list")
            .num_columns(3)
            .striped(true)
            .spacing([14.0, 3.0])
            .show(ui, |ui| {
                for item in &d.ender_items {
                    ui.label(RichText::new(&item.slot_label).monospace().size(11.5));
                    ui.label(&item.item_id);
                    ui.label(format!("×{}", item.count));
                    ui.end_row();
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_properties_roundtrip_pre113_and_26x() {
        // 1. Pre-1.13 (1.8.9 style): Short Health + Float HealF + Int Dimension + SpawnX/Y/Z + UUIDMost/Least
        let mut raw_18 = NbtCompound::new();
        raw_18.insert("Health", 18i16);
        raw_18.insert("HealF", 18.5f32);
        raw_18.insert("Dimension", 0i32);
        raw_18.insert("UUIDMost", 6622037308060879868i64);
        raw_18.insert("UUIDLeast", -9023522951709309025i64);
        raw_18.insert("playerGameType", 1i32);
        raw_18.insert("SpawnX", 10i32);
        raw_18.insert("SpawnY", 65i32);
        raw_18.insert("SpawnZ", -20i32);
        let mut p18 = PlayerData {
            id: "Player".into(),
            display_name: "Player (Singleplayer)".into(),
            is_singleplayer: true,
            dimension: DimensionId::Overworld,
            pos: DVec3::new(1.0, 64.0, 2.0),
            rotation: [45.0, -10.0],
            raw_nbt: raw_18,
            dirty: false,
        };
        let mut d18 = PlayerPropertiesDraft::from_player(&p18);
        assert_eq!(d18.uuid.as_deref(), Some("5be633d8-bc5a-4bfc-82c6-01af20c8479f"));
        assert!((d18.health - 18.5).abs() < 1e-4);
        assert!(d18.has_respawn && !d18.uses_modern_respawn);
        d18.health = 15.0;
        d18.ab_may_fly = true;
        d18.apply_to_player(&mut p18);
        assert_eq!(p18.raw_nbt.get("Health"), Some(&NbtTag::Short(15)));
        assert_eq!(p18.raw_nbt.get("HealF"), Some(&NbtTag::Float(15.0)));
        assert_eq!(p18.raw_nbt.get("Dimension"), Some(&NbtTag::Int(0)));
        assert_eq!(p18.raw_nbt.get_compound("abilities").unwrap().get_byte("mayfly"), Some(1));

        // 2. Post-1.13 / 26.3 style: Float Health + String Dimension + fall_distance Double + UUID IntArray[4]
        let mut raw_26 = NbtCompound::new();
        raw_26.insert("DataVersion", 5023i32);
        raw_26.insert("Health", 20.0f32);
        raw_26.insert("Dimension", "minecraft:overworld");
        raw_26.insert("fall_distance", 3.5f64);
        raw_26.insert("UUID", NbtTag::IntArray(vec![-1770733226, -346010548, -1676309790, 309686852]));
        let mut p26 = PlayerData {
            id: "9674c156-eb60-4c4c-9c15-8ae212757244".into(),
            display_name: "9674c156-eb60-4c4c-9c15-8ae212757244".into(),
            is_singleplayer: false,
            dimension: DimensionId::Overworld,
            pos: DVec3::new(258.0, 71.0, 318.0),
            rotation: [-37.6, -15.9],
            raw_nbt: raw_26,
            dirty: false,
        };
        let mut d26 = PlayerPropertiesDraft::from_player(&p26);
        assert_eq!(d26.uuid.as_deref(), Some("9674c156-eb60-4c4c-9c15-8ae212757244"));
        assert!(d26.uses_modern_respawn);
        assert_eq!(d26.game_mode, -1);
        d26.has_respawn = true;
        d26.respawn_pos = [100, 70, 200];
        d26.dimension = DimensionId::Nether;
        d26.apply_to_player(&mut p26);
        assert_eq!(p26.raw_nbt.get("Health"), Some(&NbtTag::Float(20.0)));
        assert_eq!(p26.raw_nbt.get_string("Dimension"), Some("minecraft:the_nether"));
        assert_eq!(p26.raw_nbt.get("fall_distance"), Some(&NbtTag::Double(3.5)));
        assert_eq!(
            p26.raw_nbt.get_compound("respawn").unwrap().get_int_array("pos"),
            Some(&[100, 70, 200][..])
        );
    }
}
