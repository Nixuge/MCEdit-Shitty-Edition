use crate::config::KeyAction;
use crate::editor::EditorState;
use crate::ui::native_menu::MenuCommand;
use egui::Ui;
use mcedit_render::{ViewMode, WorldRenderer};

pub fn draw(
    ui: &mut Ui,
    editor: &mut EditorState,
    renderer: &mut WorldRenderer,
) -> Option<MenuCommand> {
    #[cfg(not(target_os = "macos"))]
    let mut cmd: Option<MenuCommand> = None;
    #[cfg(target_os = "macos")]
    let cmd: Option<MenuCommand> = None;

    egui::Panel::top("top_menu_bar").show(ui, |ui| {
        egui::MenuBar::new().ui(ui, |ui| {
            // On macOS, File / Edit / View navigation lives in the native NSMenu bar.
            #[cfg(not(target_os = "macos"))]
            {
                if let Some(c) = draw_in_window_menus(ui, editor, renderer) {
                    cmd = Some(c);
                }
                ui.separator();
            }

            // Dimension switcher & View mode quick toggle
            let mut next_dim_change = None;
            if let Some(w) = &editor.world {
                let cur_dim = w.active_dim;
                let mut next_dim = cur_dim;
                egui::ComboBox::from_id_salt("dim_select")
                    .selected_text(cur_dim.display_name())
                    .show_ui(ui, |ui| {
                        for &d in &w.dimensions {
                            ui.selectable_value(&mut next_dim, d, d.display_name());
                        }
                    });
                if next_dim != cur_dim {
                    next_dim_change = Some(next_dim);
                }
            }
            if let Some(next_dim) = next_dim_change {
                editor.switch_dimension(next_dim, renderer);
            }

            let mode_label = match editor.camera.mode {
                ViewMode::Perspective3D => "Camera View",
                ViewMode::Chunk2D => "Chunk View (2D)",
            };
            if ui.button(mode_label).clicked() {
                editor.camera.mode = match editor.camera.mode {
                    ViewMode::Perspective3D => ViewMode::Chunk2D,
                    ViewMode::Chunk2D => ViewMode::Perspective3D,
                };
            }

            ui.separator();

            ui.horizontal(|ui| {
                let mut cfg_changed = false;
                ui.label("Render Dist:")
                    .on_hover_text("Max render distance in chunks (2..=1024)");
                cfg_changed |= ui
                    .add(egui::DragValue::new(&mut editor.config.view_distance).range(2..=1024))
                    .changed();

                ui.label("LOD Start:")
                    .on_hover_text("Distance in chunks where distant LOD starts (0 = LOD everywhere)");
                cfg_changed |= ui
                    .add(egui::DragValue::new(&mut editor.config.detail_distance).range(0..=128))
                    .changed();

                ui.label("Speed:")
                    .on_hover_text("Flight speed in blocks/sec (also adjustable with Scroll or [ / ])");
                if ui
                    .add(
                        egui::DragValue::new(&mut editor.config.camera_speed)
                            .range(2.0..=500.0)
                            .speed(1.0)
                            .suffix(" b/s"),
                    )
                    .changed()
                {
                    editor.camera.base_speed = editor.config.camera_speed;
                    cfg_changed = true;
                }

                if cfg_changed {
                    editor.config.save();
                }
            });

            if let Some(w) = &editor.world
                && w.has_unsaved_changes()
            {
                ui.separator();
                ui.colored_label(egui::Color32::from_rgb(255, 190, 60), "* Unsaved Edits");
            }

            if let Some(w) = &editor.world {
                let title = format_world_title_with_folder(
                    &w.metadata.level_name,
                    w.format.root_path(),
                    editor.folder_world_nav.as_ref(),
                );
                let root_path = w.format.root_path();
                let has_folder_nav = editor.folder_world_nav.is_some();
                let prev_key = editor.config.binding_for(KeyAction::PrevWorldInFolder);
                let next_key = editor.config.binding_for(KeyAction::NextWorldInFolder);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(title).strong()).truncate())
                        .on_hover_ui(|ui| {
                            ui.label(root_path.display().to_string());
                            if has_folder_nav {
                                ui.label(format!(
                                    "Switch worlds in folder: {prev_key} (prev) / {next_key} (next)"
                                ));
                            }
                        });
                });
            }
        });
    });

    cmd
}

fn format_world_title_with_folder(
    level_name: &str,
    root_path: &std::path::Path,
    folder_nav: Option<&crate::editor::FolderWorldNav>,
) -> String {
    let base = format_world_title(level_name, root_path);
    match folder_nav {
        Some(nav) => format!("{}{base}", nav.display_prefix()),
        None => base,
    }
}

fn format_world_title(level_name: &str, root_path: &std::path::Path) -> String {
    let world_name = level_name.trim();
    let folder_name = root_path
        .file_name()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();
    let folder_name = folder_name.trim();
    match (world_name.is_empty(), folder_name.is_empty()) {
        (false, false) if world_name != folder_name => format!("{world_name} ({folder_name})"),
        (false, _) => world_name.to_string(),
        (true, false) => folder_name.to_string(),
        (true, true) => "Untitled World".to_string(),
    }
}

#[cfg(any(not(target_os = "macos"), test))]
fn menu_label_with_key<'a>(label: &'a str, binding: &str) -> std::borrow::Cow<'a, str> {
    let b = binding.trim();
    if b.is_empty() {
        std::borrow::Cow::Borrowed(label)
    } else {
        std::borrow::Cow::Owned(format!("{label} ({b})"))
    }
}

#[cfg(any(not(target_os = "macos"), test))]
fn menu_toggle(
    ui: &mut Ui,
    checked: bool,
    label: &str,
    toggle_cmd: MenuCommand,
    out: &mut Option<MenuCommand>,
) {
    let mut val = checked;
    if ui.checkbox(&mut val, label).changed() {
        *out = Some(toggle_cmd);
    }
}

#[cfg(any(not(target_os = "macos"), test))]
fn draw_in_window_menus(
    ui: &mut Ui,
    editor: &mut EditorState,
    renderer: &mut WorldRenderer,
) -> Option<MenuCommand> {
    let mut cmd = None;
    let mut open_recent: Option<std::path::PathBuf> = None;

    ui.menu_button("File", |ui| {
        if ui.button("Open World...").clicked() {
            ui.close();
            cmd = Some(MenuCommand::OpenWorld);
        }
        if ui.button("Open level.dat...").clicked() {
            ui.close();
            cmd = Some(MenuCommand::OpenLevelDat);
        }
        if ui.button("Create New World...").clicked() {
            ui.close();
            cmd = Some(MenuCommand::CreateNewWorld);
        }

        ui.menu_button("Recent Worlds", |ui| {
            if editor.config.recent_worlds.is_empty() {
                ui.label("(None)");
            } else {
                for p in &editor.config.recent_worlds {
                    if ui.button(p.display().to_string()).clicked() {
                        ui.close();
                        open_recent = Some(p.clone());
                    }
                }
            }
        });

        ui.separator();
        let has_world = editor.world.is_some();
        let save_lbl = menu_label_with_key("Save", editor.config.binding_for(KeyAction::Save));
        if ui
            .add_enabled(
                has_world && !editor.jobs.is_busy(),
                egui::Button::new(save_lbl.as_ref()),
            )
            .clicked()
        {
            ui.close();
            cmd = Some(MenuCommand::SaveWorld);
        }
        if ui
            .add_enabled(has_world, egui::Button::new("World Info..."))
            .clicked()
        {
            ui.close();
            cmd = Some(MenuCommand::WorldInfo);
        }
        if ui
            .add_enabled(has_world, egui::Button::new("Close World"))
            .clicked()
        {
            ui.close();
            cmd = Some(MenuCommand::CloseWorld);
        }
        ui.separator();
        if ui.button("Settings & Keybindings...").clicked() {
            ui.close();
            cmd = Some(MenuCommand::OpenSettings);
        }
        ui.separator();
        if ui.button("Quit").clicked() {
            ui.close();
            cmd = Some(MenuCommand::Quit);
        }
    });

    if let Some(path) = open_recent {
        editor.open_world(&path, renderer);
    }

    ui.menu_button("Edit", |ui| {
        let can_undo = editor.world.as_ref().is_some_and(|w| w.undo_stack.can_undo());
        let can_redo = editor.world.as_ref().is_some_and(|w| w.undo_stack.can_redo());
        let undo_lbl = menu_label_with_key("Undo", editor.config.binding_for(KeyAction::Undo));
        if ui
            .add_enabled(can_undo, egui::Button::new(undo_lbl.as_ref()))
            .clicked()
        {
            ui.close();
            cmd = Some(MenuCommand::Undo);
        }
        let redo_lbl = menu_label_with_key("Redo", editor.config.binding_for(KeyAction::Redo));
        if ui
            .add_enabled(can_redo, egui::Button::new(redo_lbl.as_ref()))
            .clicked()
        {
            ui.close();
            cmd = Some(MenuCommand::Redo);
        }
        ui.separator();
        let has_sel = editor.selection.box_.is_some();
        let copy_lbl = menu_label_with_key("Copy", editor.config.binding_for(KeyAction::Copy));
        if ui
            .add_enabled(has_sel, egui::Button::new(copy_lbl.as_ref()))
            .clicked()
        {
            ui.close();
            cmd = Some(MenuCommand::Copy);
        }
        let cut_lbl = menu_label_with_key("Cut", editor.config.binding_for(KeyAction::Cut));
        if ui
            .add_enabled(has_sel, egui::Button::new(cut_lbl.as_ref()))
            .clicked()
        {
            ui.close();
            cmd = Some(MenuCommand::Cut);
        }
        let paste_lbl = menu_label_with_key("Paste", editor.config.binding_for(KeyAction::Paste));
        if ui
            .add_enabled(
                !editor.copy_stack.is_empty(),
                egui::Button::new(paste_lbl.as_ref()),
            )
            .clicked()
        {
            ui.close();
            cmd = Some(MenuCommand::Paste);
        }
        if ui
            .add_enabled(has_sel, egui::Button::new("Delete Blocks"))
            .clicked()
        {
            ui.close();
            cmd = Some(MenuCommand::DeleteBlocks);
        }
        let desel_lbl =
            menu_label_with_key("Deselect", editor.config.binding_for(KeyAction::Deselect));
        if ui.button(desel_lbl.as_ref()).clicked() {
            ui.close();
            cmd = Some(MenuCommand::Deselect);
        }
    });

    ui.menu_button("View", |ui| {
        let view_2d_lbl = menu_label_with_key(
            "2D Chunk View",
            editor.config.binding_for(KeyAction::ToggleViewMode),
        );
        menu_toggle(
            ui,
            editor.camera.mode == ViewMode::Chunk2D,
            view_2d_lbl.as_ref(),
            MenuCommand::Toggle2DView,
            &mut cmd,
        );
        ui.separator();
        menu_toggle(
            ui,
            editor.config.fast_leaves,
            "Fast Leaves",
            MenuCommand::ToggleFastLeaves,
            &mut cmd,
        );
        menu_toggle(
            ui,
            editor.config.clear_glass,
            "Clear Glass",
            MenuCommand::ToggleClearGlass,
            &mut cmd,
        );
        menu_toggle(
            ui,
            editor.effective_use_old_textures(),
            "Old Textures (1.12.2)",
            MenuCommand::ToggleOldTextures,
            &mut cmd,
        );
        menu_toggle(
            ui,
            editor.config.rough_graphics,
            "Rough Graphics",
            MenuCommand::ToggleRoughGraphics,
            &mut cmd,
        );
        menu_toggle(
            ui,
            editor.config.show_hidden_ores,
            "Show Hidden Ores",
            MenuCommand::ToggleHiddenOres,
            &mut cmd,
        );
        let barriers_lbl = menu_label_with_key(
            "Show Barrier Blocks",
            editor.config.binding_for(KeyAction::ToggleBarriers),
        );
        menu_toggle(
            ui,
            editor.config.show_barriers,
            barriers_lbl.as_ref(),
            MenuCommand::ToggleBarriers,
            &mut cmd,
        );
        ui.separator();
        menu_toggle(
            ui,
            editor.config.show_entities,
            "Show Entities",
            MenuCommand::ToggleEntities,
            &mut cmd,
        );
        menu_toggle(
            ui,
            editor.config.show_block_entities,
            "Show Block Entities",
            MenuCommand::ToggleBlockEntities,
            &mut cmd,
        );
        menu_toggle(
            ui,
            editor.config.show_sign_text,
            "Show Sign Text",
            MenuCommand::ToggleSignText,
            &mut cmd,
        );
        menu_toggle(
            ui,
            editor.config.show_sign_commands,
            "Show Sign Commands",
            MenuCommand::ToggleSignCommands,
            &mut cmd,
        );
        menu_toggle(
            ui,
            editor.config.show_entity_labels,
            "Show Entity Names & Textures",
            MenuCommand::ToggleEntityLabels,
            &mut cmd,
        );
        menu_toggle(
            ui,
            editor.config.show_block_hud,
            "Show Looked-At Block HUD (WAILA)",
            MenuCommand::ToggleBlockHud,
            &mut cmd,
        );
        menu_toggle(
            ui,
            editor.config.show_chunk_borders,
            "Show Chunk Borders",
            MenuCommand::ToggleChunkBorders,
            &mut cmd,
        );
        menu_toggle(
            ui,
            editor.config.show_floor_grid,
            "Show World Chunk Grid",
            MenuCommand::ToggleFloorGrid,
            &mut cmd,
        );
        menu_toggle(
            ui,
            editor.config.black_skybox,
            "Black Skybox",
            MenuCommand::ToggleBlackSkybox,
            &mut cmd,
        );
        ui.separator();
        menu_toggle(
            ui,
            editor.show_profiler_overlay,
            "Performance Overlay (F3)",
            MenuCommand::TogglePerfOverlay,
            &mut cmd,
        );
        menu_toggle(
            ui,
            mcedit_core::profiler::trace_enabled(),
            "Record Trace (F4)",
            MenuCommand::ToggleTrace,
            &mut cmd,
        );
        ui.separator();
        if editor.config.resource_pack_path.is_some() {
            let toggle_pack_lbl = menu_label_with_key(
                "Enable Texture Pack",
                editor.config.binding_for(KeyAction::ToggleResourcePack),
            );
            menu_toggle(
                ui,
                editor.config.resource_pack_enabled,
                toggle_pack_lbl.as_ref(),
                MenuCommand::ToggleResourcePack,
                &mut cmd,
            );
        }
        if ui.button("Load Resource Pack...").clicked() {
            ui.close();
            cmd = Some(MenuCommand::LoadResourcePack);
        }
        if editor.config.resource_pack_path.is_some()
            && ui.button("Reset to Default Textures").clicked()
        {
            ui.close();
            cmd = Some(MenuCommand::ResetDefaultTextures);
        }
    });

    cmd
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn formats_world_title_with_optional_folder_name() {
        assert_eq!(
            format_world_title("Survival", Path::new("/saves/Survival")),
            "Survival"
        );
        assert_eq!(
            format_world_title("Survival World", Path::new("/saves/survival_v2")),
            "Survival World (survival_v2)"
        );
        assert_eq!(
            format_world_title("", Path::new("/saves/my_map")),
            "my_map"
        );
        let nav = crate::editor::FolderWorldNav {
            folder_name: "Backups".to_string(),
            worlds: vec![
                std::path::PathBuf::from("/Backups/w1"),
                std::path::PathBuf::from("/Backups/survival_v2"),
                std::path::PathBuf::from("/Backups/w3"),
            ],
            current_index: 1,
        };
        assert_eq!(
            format_world_title_with_folder(
                "Survival World",
                Path::new("/Backups/survival_v2"),
                Some(&nav),
            ),
            "(2/3)  Backups/Survival World (survival_v2)"
        );
        assert_eq!(
            format_world_title_with_folder(
                "survival_v2",
                Path::new("/Backups/survival_v2"),
                Some(&nav),
            ),
            "(2/3)  Backups/survival_v2"
        );
        assert_eq!(nav.stepped_index(1), Some(2));
        assert_eq!(nav.stepped_index(-2), Some(2));
        assert_eq!(nav.stepped_index(2), Some(0));
    }

    #[test]
    fn in_window_menu_helpers_compile_on_all_platforms() {
        assert_eq!(menu_label_with_key("Save", "Ctrl+S").as_ref(), "Save (Ctrl+S)");
        assert_eq!(menu_label_with_key("Save", "  ").as_ref(), "Save");
        let _fn_ptr: fn(&mut Ui, &mut EditorState, &mut WorldRenderer) -> Option<MenuCommand> =
            draw_in_window_menus;
    }
}
