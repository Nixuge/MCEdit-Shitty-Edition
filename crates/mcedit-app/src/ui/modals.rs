use crate::editor::{EditorState, relight_dirty_chunks};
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
