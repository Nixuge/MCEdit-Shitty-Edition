use crate::config::ExternalOpenConfirm;
use crate::editor::{EditorState, relight_dirty_chunks};
use crate::external_api::ExternalOpenKind;
use crate::ui::native_menu::MenuCommand;
use mcedit_render::WorldRenderer;

pub fn draw_file_menu_modal(
    ctx: &egui::Context,
    editor: &mut EditorState,
) -> Option<MenuCommand> {
    if !editor.file_menu_open {
        return None;
    }
    let mut open = editor.file_menu_open;
    let mut cmd = None;
    egui::Window::new("File Menu")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(260.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.vertical_centered_justified(|ui| {
                if ui.button("Open World...").clicked() {
                    cmd = Some(MenuCommand::OpenWorld);
                }
                if ui.button("Open level.dat...").clicked() {
                    cmd = Some(MenuCommand::OpenLevelDat);
                }
                if ui.button("Create New World...").clicked() {
                    cmd = Some(MenuCommand::CreateNewWorld);
                }

                ui.separator();
                let has_world = editor.world.is_some();
                if ui
                    .add_enabled(
                        has_world && !editor.jobs.is_busy(),
                        egui::Button::new("Save World"),
                    )
                    .clicked()
                {
                    cmd = Some(MenuCommand::SaveWorld);
                }
                if ui
                    .add_enabled(has_world, egui::Button::new("World Info..."))
                    .clicked()
                {
                    cmd = Some(MenuCommand::WorldInfo);
                }
                if ui
                    .add_enabled(has_world, egui::Button::new("Close World"))
                    .clicked()
                {
                    cmd = Some(MenuCommand::CloseWorld);
                }

                ui.separator();
                if ui.button("Settings & Keybindings...").clicked() {
                    cmd = Some(MenuCommand::OpenSettings);
                }

                ui.separator();
                if ui.button("Quit MCEdit").clicked() {
                    cmd = Some(MenuCommand::Quit);
                }
            });
        });
    editor.file_menu_open = open && cmd.is_none();
    cmd
}

pub fn draw_analysis_modal(ctx: &egui::Context, editor: &mut EditorState) {
    let Some(modal) = editor.analysis_modal.take() else {
        return;
    };
    let mut keep = true;
    let mut export_toast: Option<String> = None;
    egui::Window::new("Selection Analysis")
        .open(&mut keep)
        .default_width(480.0)
        .default_height(420.0)
        .show(ctx, |ui| {
            let sz = modal.box_.size();
            ui.label(format!(
                "Region: {}x{}x{} ({} blocks)",
                sz.x, sz.y, sz.z, modal.result.total_blocks
            ));
            if ui.button("Export CSV...").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("CSV", &["csv"])
                    .set_file_name("analysis.csv")
                    .save_file()
            {
                let csv = {
                    let reg = editor.registry.read();
                    modal.result.to_csv(&reg)
                };
                match std::fs::write(&path, csv) {
                    Ok(()) => export_toast = Some(format!("Exported CSV to {}", path.display())),
                    Err(e) => export_toast = Some(format!("CSV export failed: {e}")),
                }
            }
            ui.separator();
            let reg = editor.registry.read();
            egui::ScrollArea::vertical()
                .max_height(300.0)
                .show(ui, |ui| {
                    egui::Grid::new("analysis_grid")
                        .striped(true)
                        .show(ui, |ui| {
                            ui.strong("Type");
                            ui.strong("Name");
                            ui.strong("Count");
                            ui.end_row();
                            for &(id, cnt) in &modal.result.block_counts {
                                ui.label("Block");
                                ui.label(format!(
                                    "{} ({})",
                                    reg.get_meta(id).display_name,
                                    reg.get_state(id)
                                ));
                                ui.label(cnt.to_string());
                                ui.end_row();
                            }
                            for (name, cnt) in &modal.result.entity_counts {
                                ui.label("Entity");
                                ui.label(name);
                                ui.label(cnt.to_string());
                                ui.end_row();
                            }
                            for (name, cnt) in &modal.result.block_entity_counts {
                                ui.label("BlockEntity");
                                ui.label(name);
                                ui.label(cnt.to_string());
                                ui.end_row();
                            }
                        });
                });
        });
    if let Some(msg) = export_toast {
        editor.set_toast(msg);
    }
    if keep {
        editor.analysis_modal = Some(modal);
    }
}

pub fn draw_job_modal(ctx: &egui::Context, editor: &mut EditorState) {
    let Some(active) = &editor.jobs.active else {
        return;
    };
    egui::Window::new(&active.progress.title)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            let msg = active.progress.message.lock().clone();
            ui.label(msg);
            if let Some(frac) = active.progress.fraction() {
                ui.add(egui::ProgressBar::new(frac).show_percentage());
            } else {
                ui.spinner();
            }
            if ui.button("Cancel").clicked() {
                active.progress.cancel();
            }
        });
}

pub fn draw_quit_modal(ctx: &egui::Context, editor: &mut EditorState) {
    if !editor.confirm_quit_open {
        return;
    }
    egui::Window::new("Unsaved Changes")
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.label("You have unsaved edits. Save before quitting?");
            ui.horizontal(|ui| {
                if ui.button("Save and Quit").clicked() {
                    editor.confirm_quit_open = false;
                    let save_res = if let Some(w) = &mut editor.world {
                        relight_dirty_chunks(w);
                        w.save_all()
                    } else {
                        Ok(())
                    };
                    match save_res {
                        Ok(()) => editor.should_exit = true,
                        Err(e) => {
                            tracing::error!("Save before quit failed: {e}");
                            editor.set_toast(format!("Save failed (quit cancelled): {e}"));
                        }
                    }
                }
                if ui.button("Quit Without Saving").clicked() {
                    editor.confirm_quit_open = false;
                    editor.should_exit = true;
                }
                if ui.button("Cancel").clicked() {
                    editor.confirm_quit_open = false;
                }
            });
        });
}

pub fn draw_invalid_world_modal(
    ctx: &egui::Context,
    editor: &mut EditorState,
    renderer: &mut WorldRenderer,
) {
    let Some(prompt) = editor.invalid_world_prompt.take() else {
        return;
    };
    let mut keep = true;
    let mut close_now = false;
    let mut open_in_browser = false;
    egui::Window::new("Invalid World")
        .open(&mut keep)
        .collapsible(false)
        .resizable(false)
        .default_width(380.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.label(&prompt.error);
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(prompt.attempted_path.display().to_string())
                    .small()
                    .color(egui::Color32::GRAY),
            );
            ui.add_space(8.0);
            ui.label("Open this folder in Browse Worlds instead?");
            if editor
                .world
                .as_ref()
                .is_some_and(|w| w.has_unsaved_changes())
            {
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "Warning: Your currently open world has unsaved changes.",
                    )
                    .small()
                    .color(egui::Color32::from_rgb(240, 190, 90)),
                );
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("Open in Browse Worlds").clicked() {
                    open_in_browser = true;
                    close_now = true;
                }
                if ui.button("Cancel").clicked() {
                    close_now = true;
                }
            });
        });

    if open_in_browser {
        editor.open_folder_in_browser(prompt.browse_dir, renderer);
    } else if keep && !close_now {
        editor.invalid_world_prompt = Some(prompt);
    }
}

pub fn draw_external_open_modal(
    ctx: &egui::Context,
    editor: &mut EditorState,
    renderer: &mut WorldRenderer,
) {
    let Some(mut pending) = editor.pending_external_open.take() else {
        return;
    };
    let has_unsaved = editor
        .world
        .as_ref()
        .is_some_and(|w| w.has_unsaved_changes());
    let mut keep = true;
    let mut approve = false;
    let mut cancel = false;

    egui::Window::new("External Open Request")
        .open(&mut keep)
        .collapsible(false)
        .resizable(false)
        .default_width(470.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.label(
                egui::RichText::new("Are you sure you want to open this?")
                    .strong()
                    .size(15.0),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new("An external application requested MCEdit to open:")
                    .color(egui::Color32::from_rgb(185, 192, 206)),
            );
            ui.add_space(6.0);

            egui::Frame::NONE
                .fill(egui::Color32::from_rgba_unmultiplied(22, 26, 34, 220))
                .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(70, 80, 98)))
                .corner_radius(5.0)
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.set_min_width(430.0);
                    match &pending.request.kind {
                        ExternalOpenKind::OpenWorld { path } => {
                            ui.strong("Action: Open World");
                            ui.add_space(2.0);
                            ui.label(
                                egui::RichText::new(path.display().to_string())
                                    .font(egui::FontId::monospace(11.5))
                                    .color(egui::Color32::from_rgb(235, 240, 248)),
                            );
                        }
                        ExternalOpenKind::CompareWorlds {
                            world_a,
                            world_b,
                            offset,
                        } => {
                            ui.strong("Action: Compare Two Worlds");
                            ui.add_space(2.0);
                            ui.label(
                                egui::RichText::new(format!("World A: {}", world_a.display()))
                                    .font(egui::FontId::monospace(11.0))
                                    .color(egui::Color32::from_rgb(235, 240, 248)),
                            );
                            ui.label(
                                egui::RichText::new(format!("World B: {}", world_b.display()))
                                    .font(egui::FontId::monospace(11.0))
                                    .color(egui::Color32::from_rgb(235, 240, 248)),
                            );
                            if let Some([ox, oy, oz]) = offset {
                                ui.label(
                                    egui::RichText::new(format!("Block Offset: ({ox}, {oy}, {oz})"))
                                        .small()
                                        .color(egui::Color32::from_rgb(160, 195, 235)),
                                );
                            }
                        }
                    }
                    if let Some(dim) = pending.request.dimension {
                        ui.label(
                            egui::RichText::new(format!("Dimension: {}", dim.display_name()))
                                .small()
                                .color(egui::Color32::from_rgb(160, 195, 235)),
                        );
                    }
                    if let Some([x, y, z]) = pending.request.pos {
                        ui.label(
                            egui::RichText::new(format!("Camera Position: ({x:.1}, {y:.1}, {z:.1})"))
                                .small()
                                .color(egui::Color32::from_rgb(160, 195, 235)),
                        );
                    }
                });

            if has_unsaved {
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(
                        "Warning: Your currently open world has unsaved edits that will be discarded!",
                    )
                    .strong()
                    .color(egui::Color32::from_rgb(245, 165, 75)),
                );
            }

            if editor.config.external_open_confirm == ExternalOpenConfirm::AlwaysAsk && !has_unsaved
            {
                ui.add_space(8.0);
                ui.checkbox(
                    &mut pending.remember_auto_open,
                    "Auto-open future external requests without asking (Settings > External API)",
                );
            }

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let open_lbl = if has_unsaved {
                    "Discard Edits & Open"
                } else {
                    "Open"
                };
                if ui.button(open_lbl).clicked() {
                    approve = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });

    if approve {
        if pending.remember_auto_open {
            editor.config.external_open_confirm = ExternalOpenConfirm::AutoOpen;
            editor.config.save();
        }
        editor.execute_external_open(&pending.request, renderer);
    } else if keep && !cancel {
        editor.pending_external_open = Some(pending);
    }
}
