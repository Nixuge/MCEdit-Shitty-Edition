use crate::editor::EditorState;
use egui::{Color32, Context, RichText, Stroke, Vec2};
use mcedit_render::{
    DownloadProgress, InstalledMcAssets, default_mc_assets_dir,
    download_and_install_modern_assets, download_and_install_old_1122_assets, fetch_manifest_info,
};
use parking_lot::Mutex;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone)]
pub enum AssetTaskOutcome {
    Installed {
        installed: InstalledMcAssets,
        auto_enable_old: bool,
    },
    UpdateCheck {
        latest_release: String,
    },
}

pub struct AssetDownloadTask {
    cancel: Arc<AtomicBool>,
    progress: Arc<Mutex<DownloadProgress>>,
    result: Arc<Mutex<Option<Result<AssetTaskOutcome, String>>>>,
}

impl AssetDownloadTask {
    pub fn spawn_download_modern(also_old_1122: bool) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new(DownloadProgress {
            stage: "Connecting to Mojang...".to_string(),
            bytes_done: 0,
            bytes_total: 0,
        }));
        let result = Arc::new(Mutex::new(None));

        let c = cancel.clone();
        let p = progress.clone();
        let r = result.clone();
        std::thread::spawn(move || {
            let dir = default_mc_assets_dir();
            let mut on_prog = |dp: DownloadProgress| {
                *p.lock() = dp;
            };
            let outcome = download_and_install_modern_assets(&dir, &c, &mut on_prog).and_then(
                |mut inst| {
                    if also_old_1122 && !inst.has_old(&dir) {
                        inst = download_and_install_old_1122_assets(&dir, &c, &mut on_prog)?;
                    }
                    Ok(AssetTaskOutcome::Installed {
                        installed: inst,
                        auto_enable_old: false,
                    })
                },
            );
            *r.lock() = Some(outcome);
        });

        Self {
            cancel,
            progress,
            result,
        }
    }

    pub fn spawn_download_old_1122(auto_enable_old: bool) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new(DownloadProgress {
            stage: "Fetching Minecraft 1.12.2 metadata...".to_string(),
            bytes_done: 0,
            bytes_total: 0,
        }));
        let result = Arc::new(Mutex::new(None));

        let c = cancel.clone();
        let p = progress.clone();
        let r = result.clone();
        std::thread::spawn(move || {
            let dir = default_mc_assets_dir();
            let mut on_prog = |dp: DownloadProgress| {
                *p.lock() = dp;
            };
            let outcome = download_and_install_old_1122_assets(&dir, &c, &mut on_prog).map(|inst| {
                AssetTaskOutcome::Installed {
                    installed: inst,
                    auto_enable_old,
                }
            });
            *r.lock() = Some(outcome);
        });

        Self {
            cancel,
            progress,
            result,
        }
    }

    pub fn spawn_check_updates() -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new(DownloadProgress {
            stage: "Checking latest Minecraft version...".to_string(),
            bytes_done: 0,
            bytes_total: 0,
        }));
        let result = Arc::new(Mutex::new(None));

        let r = result.clone();
        std::thread::spawn(move || {
            let outcome = fetch_manifest_info().map(|info| AssetTaskOutcome::UpdateCheck {
                latest_release: info.latest_release,
            });
            *r.lock() = Some(outcome);
        });

        Self {
            cancel,
            progress,
            result,
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn progress_snapshot(&self) -> DownloadProgress {
        self.progress.lock().clone()
    }

    pub fn take_result(&self) -> Option<Result<AssetTaskOutcome, String>> {
        self.result.lock().take()
    }
}

pub fn format_bytes_mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

/// First-run Minecraft Assets Setup modal (shown when no Mojang assets are cached and user hasn't skipped).
pub fn draw(ctx: &Context, editor: &mut EditorState) {
    if !editor.show_asset_setup {
        return;
    }

    let accent_rgb = editor.config.accent_color;
    let accent = Color32::from_rgb(accent_rgb[0], accent_rgb[1], accent_rgb[2]);
    let contrast_fg = {
        let luma = (accent_rgb[0] as u32 * 299 + accent_rgb[1] as u32 * 587 + accent_rgb[2] as u32 * 114) / 1000;
        if luma >= 140 {
            Color32::from_rgb(20, 20, 24)
        } else {
            Color32::WHITE
        }
    };

    // Dimmed backdrop covering the window so clicks stay on the setup dialog
    let screen = ctx.viewport_rect();
    egui::Area::new(egui::Id::unique("mc_asset_setup_backdrop"))
        .fixed_pos(screen.min)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let (_rect, _resp) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter()
                .rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(8, 10, 14, 185));
        });

    egui::Window::new("Minecraft Textures Setup")
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .fixed_size([470.0, 260.0])
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            ui.add_space(4.0);
            ui.label(
                RichText::new("Download Official Minecraft Textures")
                    .size(16.0)
                    .strong()
                    .color(Color32::WHITE),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "MCEdit-rs does not bundle copyrighted Mojang textures. \
                     Download the latest official Minecraft client assets from Mojang to render \
                     all blocks (1.7 through the latest release), or skip to use basic offline colors.",
                )
                .size(12.5)
                .color(Color32::from_rgb(198, 204, 216)),
            );
            ui.add_space(10.0);

            if let Some(task) = &editor.asset_task {
                let prog = task.progress_snapshot();
                ui.label(
                    RichText::new(&prog.stage)
                        .size(13.0)
                        .color(Color32::from_rgb(230, 236, 246)),
                );
                ui.add_space(4.0);
                let frac = prog.fraction();
                let bar_text = if prog.bytes_total > 1024 {
                    format!(
                        "{} / {} ({:.0}%)",
                        format_bytes_mb(prog.bytes_done),
                        format_bytes_mb(prog.bytes_total),
                        frac * 100.0
                    )
                } else {
                    "Working...".to_string()
                };
                ui.add(
                    egui::ProgressBar::new(frac)
                        .text(bar_text)
                        .animate(true)
                        .desired_width(ui.available_width()),
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        task.cancel();
                    }
                });
                ctx.request_repaint();
            } else {
                ui.checkbox(
                    &mut editor.setup_also_old_1122,
                    "Also download Old Textures (1.12.2 classic look, ~10 MB)",
                );
                ui.add_space(8.0);

                if let Some(err) = &editor.asset_error {
                    ui.label(
                        RichText::new(format!("Error: {err}"))
                            .size(12.0)
                            .color(Color32::from_rgb(245, 110, 110)),
                    );
                    ui.add_space(6.0);
                }

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let dl_btn = egui::Button::new(
                        RichText::new("Download Latest Minecraft Textures")
                            .strong()
                            .color(contrast_fg),
                    )
                    .fill(accent)
                    .stroke(Stroke::new(1.0, accent))
                    .min_size(Vec2::new(240.0, 32.0));
                    if ui.add(dl_btn).clicked() {
                        editor.asset_error = None;
                        editor.asset_task = Some(AssetDownloadTask::spawn_download_modern(
                            editor.setup_also_old_1122,
                        ));
                    }

                    ui.add_space(8.0);
                    let skip_btn = egui::Button::new("Skip (Offline Colors)")
                        .min_size(Vec2::new(150.0, 32.0));
                    if ui.add(skip_btn).clicked() {
                        editor.config.skipped_asset_setup = true;
                        editor.config.save();
                        editor.show_asset_setup = false;
                        editor.asset_error = None;
                    }
                });

                ui.add_space(8.0);
                ui.label(
                    RichText::new(
                        "You can download, update, or toggle Old Textures anytime in Settings > Textures.",
                    )
                    .size(11.0)
                    .color(Color32::from_rgb(148, 156, 170)),
                );
            }
        });
}
