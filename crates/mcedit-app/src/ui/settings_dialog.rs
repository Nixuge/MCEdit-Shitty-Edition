use crate::config::{
    DEFAULT_ACCENT_COLOR, ExternalOpenConfirm, FileMenuEscapeBehavior, InvalidWorldBehavior,
    KeyAction, KeyCategory, PanelBackgroundStyle,
};
use crate::editor::EditorState;
use crate::external_api::{register_os_url_handler, unregister_os_url_handler};
use crate::keybinds::pretty_keybind;
use crate::ui::setup_screen::{AssetDownloadTask, format_bytes_mb};
use egui::{Color32, Context, FontId, RichText, Stroke, Ui, Vec2};
use mcedit_render::{WorldRenderer, default_mc_assets_dir};

/// Applies the user's configured accent color to egui's dark theme visuals (cached per color value).
pub fn apply_accent_visuals(ctx: &Context, rgb: [u8; 3]) {
    let applied_id = egui::Id::unique("mcedit_applied_accent_rgb");
    if ctx.data(|d| d.get_temp::<[u8; 3]>(applied_id)) == Some(rgb) {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(applied_id, rgb));

    let accent = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
    let vivid_fill = accent_vivid_fill(rgb);
    let contrast_fg = accent_contrast_fg(rgb);
    let hover_stroke = Color32::from_rgb(
        ((rgb[0] as u16 * 3 + 255) / 4) as u8,
        ((rgb[1] as u16 * 3 + 255) / 4) as u8,
        ((rgb[2] as u16 * 3 + 255) / 4) as u8,
    );

    let mut visuals = egui::Visuals::dark();
    visuals.selection.bg_fill = vivid_fill;
    visuals.selection.stroke = Stroke::new(1.2, contrast_fg);
    visuals.hyperlink_color = accent;
    visuals.slider_trailing_fill = true;
    visuals.widgets.active.bg_stroke = Stroke::new(1.5, accent);
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, accent);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, hover_stroke);
    ctx.set_visuals(visuals);
}

#[inline]
fn accent_fill(rgb: [u8; 3]) -> Color32 {
    Color32::from_rgb(
        (rgb[0] as f32 * 0.44) as u8,
        (rgb[1] as f32 * 0.44) as u8,
        (rgb[2] as f32 * 0.44) as u8,
    )
}

#[inline]
fn accent_vivid_fill(rgb: [u8; 3]) -> Color32 {
    Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], 228)
}

#[inline]
fn accent_contrast_fg(rgb: [u8; 3]) -> Color32 {
    let luma = (rgb[0] as u32 * 299 + rgb[1] as u32 * 587 + rgb[2] as u32 * 114) / 1000;
    if luma >= 140 {
        Color32::from_rgb(20, 20, 24)
    } else {
        Color32::WHITE
    }
}

#[inline]
fn accent_keycap_fill(rgb: [u8; 3]) -> Color32 {
    let blend = |c: u8| -> u8 { (26.0 + c as f32 * 0.16).clamp(0.0, 255.0) as u8 };
    Color32::from_rgb(blend(rgb[0]), blend(rgb[1]), blend(rgb[2]))
}

#[inline]
fn accent_keycap_stroke(rgb: [u8; 3]) -> Color32 {
    let scale = |c: u8| -> u8 { (28.0 + c as f32 * 0.58).clamp(0.0, 255.0) as u8 };
    Color32::from_rgb(scale(rgb[0]), scale(rgb[1]), scale(rgb[2]))
}

#[inline]
fn accent_bright(rgb: [u8; 3]) -> Color32 {
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}

/// Checkbox styled with the user's accent color when checked (solid vivid accent fill + high-contrast checkmark).
fn accent_checkbox(
    ui: &mut Ui,
    checked: &mut bool,
    text: &str,
    accent_rgb: [u8; 3],
) -> egui::Response {
    ui.horizontal(|ui| {
        let box_size = Vec2::splat(16.0);
        let (rect, mut box_resp) = ui.allocate_exact_size(box_size, egui::Sense::click());
        let label_resp = ui.add(egui::Label::new(text).sense(egui::Sense::click()));
        box_resp = box_resp.union(label_resp);
        if box_resp.clicked() {
            *checked = !*checked;
            box_resp.mark_changed();
        }

        if ui.is_rect_visible(rect) {
            let visuals = ui.style().interact(&box_resp);
            let painter = ui.painter();
            if *checked {
                let fill = accent_vivid_fill(accent_rgb);
                let stroke = if box_resp.hovered() {
                    Stroke::new(1.2, Color32::WHITE)
                } else {
                    Stroke::new(1.0, accent_bright(accent_rgb))
                };
                painter.rect(rect, 3.0, fill, stroke, egui::StrokeKind::Inside);

                let check_col = accent_contrast_fg(accent_rgb);
                let p0 = egui::pos2(rect.min.x + 3.5, rect.center().y + 0.5);
                let p1 = egui::pos2(rect.min.x + 6.5, rect.max.y - 4.0);
                let p2 = egui::pos2(rect.max.x - 3.5, rect.min.y + 4.0);
                painter.line_segment([p0, p1], Stroke::new(2.0, check_col));
                painter.line_segment([p1, p2], Stroke::new(2.0, check_col));
            } else {
                painter.rect(
                    rect,
                    3.0,
                    visuals.bg_fill,
                    visuals.bg_stroke,
                    egui::StrokeKind::Inside,
                );
            }
        }
        box_resp
    })
    .inner
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Graphics,
    Textures,
    Display,
    Behavior,
    ExternalApi,
    Keybindings,
}

impl SettingsTab {
    const ALL: [Self; 6] = [
        Self::Graphics,
        Self::Textures,
        Self::Display,
        Self::Behavior,
        Self::ExternalApi,
        Self::Keybindings,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Graphics => "Graphics & Camera",
            Self::Textures => "Textures",
            Self::Display => "Display & Overlays",
            Self::Behavior => "Behavior",
            Self::ExternalApi => "External API",
            Self::Keybindings => "Keybindings",
        }
    }
}

pub fn draw(ctx: &Context, editor: &mut EditorState, renderer: &mut WorldRenderer) {
    if !editor.settings_open {
        editor.rebinding_action = None;
        return;
    }

    let search_id = egui::Id::unique("settings_keybind_search");
    let mut active_tab = editor.settings_tab;
    let mut search_query = ctx
        .data(|d| d.get_temp::<String>(search_id))
        .unwrap_or_default();

    let mut open = editor.settings_open;
    egui::Window::new("Settings & Keybindings")
        .open(&mut open)
        .resizable(true)
        .default_size([690.0, 520.0])
        .min_size([560.0, 380.0])
        .show(ctx, |ui| {
            ui.horizontal_top(|ui| {
                // Left category rail
                let rail_w = 152.0;
                ui.allocate_ui_with_layout(
                    Vec2::new(rail_w, ui.available_height()),
                    egui::Layout::top_down_justified(egui::Align::LEFT),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        let accent_rgb = editor.config.accent_color;
                        for tab in SettingsTab::ALL {
                            let selected = active_tab == tab;
                            let btn = egui::Button::new(
                                RichText::new(tab.label()).size(13.0).color(if selected {
                                    Color32::WHITE
                                } else {
                                    Color32::from_rgb(190, 198, 212)
                                }),
                            )
                            .fill(if selected {
                                accent_fill(accent_rgb)
                            } else {
                                Color32::TRANSPARENT
                            })
                            .stroke(if selected {
                                Stroke::new(1.2, accent_bright(accent_rgb))
                            } else {
                                Stroke::NONE
                            })
                            .min_size(Vec2::new(rail_w, 28.0));
                            if ui.add(btn).clicked() {
                                if active_tab != tab {
                                    editor.rebinding_action = None;
                                }
                                active_tab = tab;
                            }
                        }
                    },
                );

                ui.separator();

                // Right content area
                ui.vertical(|ui| {
                    ui.set_min_width(ui.available_width());
                    match active_tab {
                        SettingsTab::Graphics => {
                            egui::ScrollArea::vertical()
                                .id_salt("settings_graphics_scroll")
                                .show(ui, |ui| draw_graphics_tab(ui, editor, renderer));
                        }
                        SettingsTab::Textures => {
                            egui::ScrollArea::vertical()
                                .id_salt("settings_textures_scroll")
                                .show(ui, |ui| draw_textures_tab(ui, editor));
                        }
                        SettingsTab::Display => {
                            egui::ScrollArea::vertical()
                                .id_salt("settings_display_scroll")
                                .show(ui, |ui| draw_display_tab(ui, editor, renderer));
                        }
                        SettingsTab::Behavior => {
                            egui::ScrollArea::vertical()
                                .id_salt("settings_behavior_scroll")
                                .show(ui, |ui| draw_behavior_tab(ui, editor));
                        }
                        SettingsTab::ExternalApi => {
                            egui::ScrollArea::vertical()
                                .id_salt("settings_external_api_scroll")
                                .show(ui, |ui| draw_external_api_tab(ui, editor));
                        }
                        SettingsTab::Keybindings => {
                            draw_keybindings_tab(ui, editor, &mut search_query);
                        }
                    }
                });
            });
        });

    if !open {
        editor.rebinding_action = None;
    }
    editor.settings_open = open;
    editor.settings_tab = active_tab;
    ctx.data_mut(|d| {
        d.insert_temp(search_id, search_query);
    });
}

fn draw_graphics_tab(ui: &mut Ui, editor: &mut EditorState, renderer: &mut WorldRenderer) {
    let mut changed = false;
    ui.heading("Rendering");
    ui.add_space(6.0);
    changed |= ui
        .add(
            egui::Slider::new(&mut editor.config.view_distance, 2..=1024)
                .logarithmic(true)
                .text("Render Distance (Chunks)"),
        )
        .changed();
    changed |= ui
        .add(
            egui::Slider::new(&mut editor.config.detail_distance, 0..=128)
                .text("LOD Start Distance (Chunks)"),
        )
        .changed();
    if ui
        .add(
            egui::Slider::new(&mut editor.config.vram_limit_mb, 128..=16384)
                .text("VRAM Mesh Limit (MB)"),
        )
        .changed()
    {
        renderer.vram_limit_bytes = editor.config.vram_limit_mb * 1024 * 1024;
        editor.request_reschedule();
        changed = true;
    }
    let accent_rgb = editor.config.accent_color;
    changed |= accent_checkbox(ui, &mut editor.config.vsync, "VSync", accent_rgb).changed();
    changed |= ui
        .add_enabled(
            !editor.config.vsync,
            egui::Slider::new(&mut editor.config.max_fps, 0..=1000)
                .custom_formatter(|n, _| {
                    let fps = n as u32;
                    if fps == 0 {
                        "Unlimited".to_string()
                    } else {
                        format!("{fps} FPS")
                    }
                })
                .text("Max FPS (0 = Unlimited)"),
        )
        .changed();

    ui.add_space(10.0);
    ui.separator();
    ui.add_space(6.0);
    ui.heading("Camera");
    ui.add_space(6.0);
    if ui
        .add(
            egui::Slider::new(&mut editor.config.camera_speed, 2.0..=500.0)
                .logarithmic(true)
                .text("Flight Speed (blocks/s)"),
        )
        .changed()
    {
        editor.camera.base_speed = editor.config.camera_speed;
        changed = true;
    }
    if ui
        .add(egui::Slider::new(&mut editor.config.fov_deg, 30.0..=110.0).text("Field of View"))
        .changed()
    {
        editor.camera.fov_deg = editor.config.fov_deg;
        changed = true;
    }
    changed |= ui
        .add(
            egui::Slider::new(&mut editor.config.mouse_sensitivity, 0.05..=0.6)
                .text("Mouse Sensitivity"),
        )
        .changed();
    if accent_checkbox(
        ui,
        &mut editor.config.fly_mode,
        "Fly Mode (Horizontal Forward)",
        accent_rgb,
    )
    .changed()
    {
        editor.camera.fly_mode = editor.config.fly_mode;
        changed = true;
    }
    if accent_checkbox(ui, &mut editor.config.autobrake, "Autobrake", accent_rgb).changed() {
        editor.camera.autobrake = editor.config.autobrake;
        changed = true;
    }

    if changed {
        editor.config.save();
    }
}

fn draw_display_tab(ui: &mut Ui, editor: &mut EditorState, renderer: &mut WorldRenderer) {
    let accent_rgb = editor.config.accent_color;
    let mut changed = false;
    ui.heading("In-World Overlays");
    ui.add_space(6.0);
    changed |= accent_checkbox(
        ui,
        &mut editor.config.show_sign_text,
        "Show Sign Text",
        accent_rgb,
    )
    .changed();
    changed |= accent_checkbox(
        ui,
        &mut editor.config.show_sign_commands,
        "Show Sign Commands",
        accent_rgb,
    )
    .changed();
    changed |= accent_checkbox(
        ui,
        &mut editor.config.show_entity_labels,
        "Show Entity Names & Textures",
        accent_rgb,
    )
    .changed();
    ui.horizontal(|ui| {
        ui.add_space(20.0);
        changed |= ui
            .add_enabled(
                editor.config.show_entity_labels,
                egui::Slider::new(&mut editor.config.entity_label_distance, 8.0..=256.0)
                    .step_by(4.0)
                    .suffix(" blocks")
                    .text("Mob / Entity Tag Distance"),
            )
            .changed();
    });
    changed |= accent_checkbox(
        ui,
        &mut editor.config.show_block_hud,
        "Show Looked-At Block HUD (WAILA)",
        accent_rgb,
    )
    .changed();
    changed |= accent_checkbox(
        ui,
        &mut editor.config.show_entities,
        "Show Entity Boxes",
        accent_rgb,
    )
    .changed();
    changed |= accent_checkbox(
        ui,
        &mut editor.config.show_block_entities,
        "Show Block Entity Boxes",
        accent_rgb,
    )
    .changed();
    changed |= accent_checkbox(
        ui,
        &mut editor.config.show_chunk_borders,
        "Show Chunk Borders",
        accent_rgb,
    )
    .changed();
    if accent_checkbox(
        ui,
        &mut editor.config.show_floor_grid,
        "Show World Chunk Grid",
        accent_rgb,
    )
    .changed()
    {
        editor.mark_chunk_grid_dirty();
        changed = true;
    }
    changed |= accent_checkbox(
        ui,
        &mut editor.config.black_skybox,
        "Black Skybox",
        accent_rgb,
    )
    .changed();

    ui.add_space(10.0);
    ui.separator();
    ui.add_space(6.0);
    ui.heading("Block Visibility & Interface");
    ui.add_space(6.0);
    let mut mesh_changed = false;
    mesh_changed |= accent_checkbox(
        ui,
        &mut editor.config.show_barriers,
        "Show Barrier Blocks",
        accent_rgb,
    )
    .changed();
    mesh_changed |= accent_checkbox(
        ui,
        &mut editor.config.fast_leaves,
        "Fast Leaves",
        accent_rgb,
    )
    .changed();
    mesh_changed |= accent_checkbox(
        ui,
        &mut editor.config.rough_graphics,
        "Rough Graphics",
        accent_rgb,
    )
    .changed();
    mesh_changed |= accent_checkbox(
        ui,
        &mut editor.config.show_hidden_ores,
        "Show Hidden Ores",
        accent_rgb,
    )
    .changed();
    if mesh_changed {
        mcedit_core::set_hide_barriers(!editor.config.show_barriers);
        editor.invalidate_all_meshes(renderer);
        changed = true;
    }

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label("Accent Color:");
        changed |= ui
            .color_edit_button_srgb(&mut editor.config.accent_color)
            .changed();
        let [r, g, b] = editor.config.accent_color;
        ui.label(
            RichText::new(format!("#{r:02x}{g:02x}{b:02x}"))
                .font(FontId::monospace(11.0))
                .color(Color32::from_rgb(170, 178, 192)),
        );
        ui.add_space(6.0);
        const PRESETS: [(&str, [u8; 3]); 6] = [
            ("Orange (Default)", DEFAULT_ACCENT_COLOR),
            ("Blue", [0x3B, 0x82, 0xF6]),
            ("Emerald", [0x22, 0xC5, 0x5E]),
            ("Purple", [0xA8, 0x55, 0xF7]),
            ("Red", [0xEF, 0x44, 0x44]),
            ("Cyan", [0x06, 0xB6, 0xD4]),
        ];
        for (name, rgb) in PRESETS {
            let is_cur = editor.config.accent_color == rgb;
            let swatch = egui::Button::new("")
                .fill(Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
                .stroke(if is_cur {
                    Stroke::new(2.0, Color32::WHITE)
                } else {
                    Stroke::new(1.0, Color32::from_gray(60))
                })
                .min_size(Vec2::splat(16.0));
            if ui.add(swatch).on_hover_text(name).clicked() {
                editor.config.accent_color = rgb;
                changed = true;
            }
        }
        if editor.config.accent_color != DEFAULT_ACCENT_COLOR
            && ui.small_button("Reset").clicked()
        {
            editor.config.accent_color = DEFAULT_ACCENT_COLOR;
            changed = true;
        }
    });

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label("Left Panel Background:");
        let mut style = editor.config.left_panel_style;
        egui::ComboBox::from_id_salt("left_panel_bg_style")
            .selected_text(style.label())
            .show_ui(ui, |ui| {
                for s in PanelBackgroundStyle::ALL {
                    ui.selectable_value(&mut style, s, s.label());
                }
            });
        if style != editor.config.left_panel_style {
            editor.config.left_panel_style = style;
            changed = true;
        }
    });

    if changed {
        editor.config.save();
    }
}

fn draw_textures_tab(ui: &mut Ui, editor: &mut EditorState) {
    let accent_rgb = editor.config.accent_color;
    let assets_dir = default_mc_assets_dir();
    let has_modern = editor.mc_assets.has_modern(&assets_dir);
    let has_old = editor.mc_assets.has_old(&assets_dir);
    let busy = editor.asset_task.is_some();

    ui.heading("Minecraft Base Assets");
    ui.add_space(6.0);

    ui.horizontal_wrapped(|ui| {
        ui.label("Installed Textures:");
        if let Some(ver) = &editor.mc_assets.modern_version
            && has_modern
        {
            ui.label(
                RichText::new(format!("Minecraft {ver}"))
                    .strong()
                    .color(Color32::from_rgb(110, 225, 145)),
            );
        } else {
            ui.label(
                RichText::new("Offline fallback colors (not downloaded)")
                    .color(Color32::from_rgb(240, 185, 85)),
            );
        }
        if let Some(latest) = &editor.latest_remote_version {
            if editor.mc_assets.modern_version.as_deref() == Some(latest.as_str()) {
                ui.label(
                    RichText::new("(Up to date)")
                        .size(11.5)
                        .color(Color32::from_rgb(145, 170, 155)),
                );
            } else {
                ui.label(
                    RichText::new(format!("(Update available: {latest})"))
                        .size(11.5)
                        .strong()
                        .color(accent_bright(accent_rgb)),
                );
            }
        }
    });

    if let Some(task) = &editor.asset_task {
        ui.add_space(6.0);
        let prog = task.progress_snapshot();
        let bar_text = if prog.bytes_total > 1024 {
            format!(
                "{} — {} / {} ({:.0}%)",
                prog.stage,
                format_bytes_mb(prog.bytes_done),
                format_bytes_mb(prog.bytes_total),
                prog.fraction() * 100.0
            )
        } else {
            prog.stage.clone()
        };
        ui.horizontal(|ui| {
            ui.add(
                egui::ProgressBar::new(prog.fraction())
                    .text(bar_text)
                    .animate(true)
                    .desired_width((ui.available_width() - 72.0).max(120.0)),
            );
            if ui.button("Cancel").clicked() {
                task.cancel();
            }
        });
        ui.ctx().request_repaint();
    } else {
        if let Some(err) = &editor.asset_error {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("Error: {err}"))
                    .size(11.5)
                    .color(Color32::from_rgb(245, 110, 110)),
            );
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            let dl_label = if has_modern {
                "Update / Re-download Latest"
            } else {
                "Download Latest Minecraft Textures"
            };
            if ui.button(dl_label).clicked() {
                editor.asset_error = None;
                editor.asset_task = Some(AssetDownloadTask::spawn_download_modern(
                    (editor.config.use_old_textures || editor.config.auto_old_textures) && !has_old,
                ));
            }
            if ui.button("Check for Updates").clicked() {
                editor.asset_error = None;
                editor.asset_task = Some(AssetDownloadTask::spawn_check_updates());
            }
            if (has_modern || has_old) && ui.button("Clear Cache").clicked() {
                editor.clear_cached_mc_assets();
            }
            if ui.button("Setup Wizard...").clicked() {
                editor.show_asset_setup = true;
            }
        });
    }

    ui.add_space(10.0);
    ui.separator();
    ui.add_space(6.0);
    ui.heading("Old Textures (1.12.2)");
    ui.add_space(6.0);

    let mut auto_old = editor.config.auto_old_textures;
    if ui
        .add_enabled(!busy, |ui: &mut Ui| {
            accent_checkbox(
                ui,
                &mut auto_old,
                "Auto (use 1.12.2 textures for <=1.12 worlds, modern for >=1.13)",
                accent_rgb,
            )
        })
        .changed()
    {
        editor.set_auto_old_textures(auto_old);
    }
    if editor.config.auto_old_textures {
        let active_str = if editor.world.is_none() {
            "No world loaded (defaulting to modern textures)"
        } else if editor.effective_use_old_textures() {
            "Active for current world: Old Textures (<=1.12 world)"
        } else {
            "Active for current world: Modern Textures (>=1.13 world)"
        };
        ui.horizontal(|ui| {
            ui.add_space(22.0);
            ui.label(
                RichText::new(active_str)
                    .size(11.5)
                    .color(Color32::from_rgb(155, 168, 185)),
            );
        });
    }

    ui.add_space(2.0);
    let mut use_old = if editor.config.auto_old_textures {
        editor.effective_use_old_textures()
    } else {
        editor.config.use_old_textures
    };
    let old_label = if has_old {
        "Use Old Textures (1.12.2 classic look)"
    } else {
        "Use Old Textures (1.12.2 classic look — downloads ~10 MB)"
    };
    if ui
        .add_enabled(!busy && !editor.config.auto_old_textures, |ui: &mut Ui| {
            accent_checkbox(ui, &mut use_old, old_label, accent_rgb)
        })
        .changed()
    {
        editor.set_use_old_textures(use_old);
    }

    ui.add_space(10.0);
    ui.separator();
    ui.add_space(6.0);
    ui.heading("Texture / Resource Pack");
    ui.add_space(6.0);

    ui.horizontal_wrapped(|ui| {
        ui.label("Loaded Pack:");
        if let Some(p) = &editor.config.resource_pack_path {
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Custom Pack");
            let col = if editor.config.resource_pack_enabled {
                accent_bright(accent_rgb)
            } else {
                Color32::from_rgb(150, 156, 168)
            };
            ui.label(RichText::new(name).strong().color(col))
                .on_hover_text(p.display().to_string());
            if !editor.config.resource_pack_enabled {
                ui.label(
                    RichText::new("(Disabled)")
                        .size(11.5)
                        .color(Color32::from_rgb(185, 145, 100)),
                );
            }
        } else {
            ui.label(
                RichText::new("None (Vanilla Minecraft textures)")
                    .color(Color32::from_rgb(155, 162, 175)),
            );
        }
    });

    if editor.config.resource_pack_path.is_some() {
        ui.add_space(4.0);
        let toggle_key = pretty_keybind(editor.config.binding_for(KeyAction::ToggleResourcePack));
        let mut pack_on = editor.config.resource_pack_enabled;
        if accent_checkbox(
            ui,
            &mut pack_on,
            &format!("Enable Texture Pack (Keybind: {toggle_key})"),
            accent_rgb,
        )
        .changed()
        {
            editor.toggle_resource_pack_enabled();
        }
    }

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        if ui.button("Load Pack (.zip)...").clicked()
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("Resource / Texture Pack", &["zip"])
                .pick_file()
        {
            editor.load_resource_pack_from_drop(path);
        }
        if ui.button("Load Pack Folder...").clicked()
            && let Some(dir) = rfd::FileDialog::new().pick_folder()
        {
            editor.load_resource_pack_from_drop(dir);
        }
        if editor.config.resource_pack_path.is_some() && ui.button("Clear Pack").clicked() {
            editor.config.resource_pack_path = None;
            editor.config.resource_pack_enabled = true;
            editor.config.save();
            editor.request_atlas_reload();
        }
    });

    ui.add_space(6.0);
    egui::Frame::NONE
        .fill(Color32::from_rgba_unmultiplied(30, 34, 44, 165))
        .stroke(Stroke::new(1.0, Color32::from_rgb(76, 86, 104)))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 4.0).max(160.0));
            ui.label(
                RichText::new("Tip: Drag & drop a texture pack (.zip or folder) anywhere onto the window while this tab is open to load it.")
                    .size(11.5)
                    .color(Color32::from_rgb(175, 186, 204)),
            );
        });

    ui.add_space(10.0);
    ui.separator();
    ui.add_space(6.0);
    ui.heading("Block Texture Styles");
    ui.add_space(6.0);

    let mut style_changed = false;
    if accent_checkbox(
        ui,
        &mut editor.config.clear_glass,
        "Clear Glass (translucent glass with connected outer borders)",
        accent_rgb,
    )
    .changed()
    {
        style_changed = true;
    }

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label("Barrier Block Style:");
        let mut glass_barrier = editor.config.barrier_glass_style;
        ui.selectable_value(&mut glass_barrier, false, "Original (Red Icon)");
        ui.selectable_value(&mut glass_barrier, true, "Glass-like (Translucent Red)");
        if glass_barrier != editor.config.barrier_glass_style {
            editor.config.barrier_glass_style = glass_barrier;
            style_changed = true;
        }
    });

    if style_changed {
        editor.config.save();
        editor.request_atlas_reload();
    }
}

fn draw_behavior_tab(ui: &mut Ui, editor: &mut EditorState) {
    let accent_rgb = editor.config.accent_color;
    let mut changed = false;
    ui.heading("World & Editor Behavior");
    ui.add_space(6.0);
    changed |= accent_checkbox(
        ui,
        &mut editor.config.keep_position_on_reload,
        "Keep position between map reloads",
        accent_rgb,
    )
    .on_hover_text(
        "Preserves camera position, angle, and dimension when reloading or switching worlds while the app stays open (resets on app relaunch).",
    )
    .changed();
    if accent_checkbox(
        ui,
        &mut editor.config.resolve_player_names,
        "Resolve player names from UUID (Mojang API)",
        accent_rgb,
    )
    .on_hover_text(
        "Vanilla saves only store player UUIDs. When enabled, queries Mojang's public sessionserver API (and caches results locally) to display usernames in the Player Tool.",
    )
    .changed()
    {
        editor.sync_player_names_from_uuids();
        changed = true;
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label("Behavior on Open Invalid World:");
        let mut behavior = editor.config.invalid_world_behavior;
        egui::ComboBox::from_id_salt("invalid_world_behavior")
            .selected_text(behavior.label())
            .show_ui(ui, |ui| {
                for b in InvalidWorldBehavior::ALL {
                    ui.selectable_value(&mut behavior, b, b.label());
                }
            });
        if behavior != editor.config.invalid_world_behavior {
            editor.config.invalid_world_behavior = behavior;
            changed = true;
        }
    });
    ui.horizontal(|ui| {
        ui.label("Escape on File Menu:");
        let mut behavior = editor.config.file_menu_escape_behavior;
        egui::ComboBox::from_id_salt("file_menu_escape_behavior")
            .selected_text(behavior.label())
            .show_ui(ui, |ui| {
                for b in FileMenuEscapeBehavior::ALL {
                    ui.selectable_value(&mut behavior, b, b.label());
                }
            });
        if behavior != editor.config.file_menu_escape_behavior {
            editor.config.file_menu_escape_behavior = behavior;
            changed = true;
        }
    });
    ui.horizontal(|ui| {
        ui.label("Undo History Limit:");
        if ui
            .add(egui::DragValue::new(&mut editor.config.undo_limit).range(1..=100))
            .changed()
        {
            if let Some(w) = &mut editor.world {
                w.undo_stack.set_limit(editor.config.undo_limit);
            }
            changed = true;
        }
    });

    if changed {
        editor.config.save();
    }
}

fn draw_external_api_tab(ui: &mut Ui, editor: &mut EditorState) {
    let accent_rgb = editor.config.accent_color;
    let mut changed = false;

    ui.heading("External Open & URL API (mcedit://)");
    ui.add_space(6.0);
    ui.label(
        RichText::new(
            "Allows external apps, launchers, and scripts to open Minecraft worlds in MCEdit via mcedit:// URLs or single-instance CLI forwarding. Disabled by default for safety.",
        )
        .size(12.0)
        .color(Color32::from_rgb(175, 184, 198)),
    );
    ui.add_space(8.0);

    if accent_checkbox(
        ui,
        &mut editor.config.external_open_enabled,
        "Enable External Open / URL API (mcedit://)",
        accent_rgb,
    )
    .changed()
    {
        changed = true;
    }

    let enabled = editor.config.external_open_enabled;
    ui.add_space(10.0);
    ui.separator();
    ui.add_space(6.0);
    ui.heading("Confirmation Guardrail");
    ui.add_space(6.0);

    ui.add_enabled_ui(enabled, |ui| {
        for mode in ExternalOpenConfirm::ALL {
            if ui
                .radio_value(&mut editor.config.external_open_confirm, mode, mode.label())
                .changed()
            {
                changed = true;
            }
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Guardrails always active: only valid Minecraft worlds (containing level.dat) are accepted, paths are canonicalized before display, and unsaved edits always trigger a warning.",
            )
            .size(11.5)
            .color(Color32::from_rgb(155, 166, 182)),
        );
    });

    ui.add_space(10.0);
    ui.separator();
    ui.add_space(6.0);
    ui.heading("OS URL Scheme Registration");
    ui.add_space(6.0);

    ui.add_enabled_ui(enabled, |ui| {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Register mcedit:// Handler").clicked() {
                match register_os_url_handler() {
                    Ok(msg) => {
                        editor.external_api_status = Some(msg.clone());
                        editor.set_toast(msg);
                    }
                    Err(err) => {
                        editor.external_api_status = Some(format!("Error: {err}"));
                        editor.set_toast(format!("Registration failed: {err}"));
                    }
                }
            }
            if ui.button("Unregister Handler").clicked() {
                match unregister_os_url_handler() {
                    Ok(msg) => {
                        editor.external_api_status = Some(msg.clone());
                        editor.set_toast(msg);
                    }
                    Err(err) => {
                        editor.external_api_status = Some(format!("Error: {err}"));
                    }
                }
            }
        });
    });

    if let Some(status) = &editor.external_api_status {
        ui.add_space(4.0);
        let col = if status.starts_with("Error:") {
            Color32::from_rgb(245, 115, 115)
        } else {
            Color32::from_rgb(120, 225, 150)
        };
        ui.label(RichText::new(status).size(11.5).color(col));
    }

    ui.add_space(10.0);
    ui.separator();
    ui.add_space(6.0);
    ui.heading("Quick URL Reference");
    ui.add_space(4.0);

    let example_url = "mcedit://open?path=/path/to/world&dim=overworld&pos=0,80,0";
    egui::Frame::NONE
        .fill(Color32::from_rgba_unmultiplied(24, 28, 36, 200))
        .stroke(Stroke::new(1.0, Color32::from_rgb(66, 76, 94)))
        .corner_radius(5.0)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.label(
                RichText::new(
                    "mcedit://open?path=<url_encoded_world>[&dim=...&pos=x,y,z&yaw=deg&pitch=deg]\n\
                     mcedit://compare?a=<world_a>&b=<world_b>[&offset=x,y,z&dim=...&pos=x,y,z]",
                )
                .font(FontId::monospace(10.5))
                .color(Color32::from_rgb(210, 220, 236)),
            );
        });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.small_button("Copy Example URL").clicked() {
            ui.ctx().copy_text(example_url.to_string());
            editor.set_toast("Copied example mcedit:// URL");
        }
        ui.label(
            RichText::new("See URL_API.txt for full documentation.")
                .size(11.0)
                .color(Color32::from_rgb(148, 156, 170)),
        );
    });

    if changed {
        editor.config.save();
    }
}

fn draw_keybindings_tab(ui: &mut Ui, editor: &mut EditorState, search_query: &mut String) {
    // Top bar: search + reset all
    ui.horizontal(|ui| {
        ui.label("Filter:");
        let filter_resp = ui.add(
            egui::TextEdit::singleline(search_query)
                .desired_width(210.0)
                .hint_text("Search actions or keys..."),
        );
        if filter_resp.gained_focus() {
            editor.rebinding_action = None;
        }
        if !search_query.is_empty() && ui.small_button("×").on_hover_text("Clear filter").clicked() {
            search_query.clear();
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let any_modified = KeyAction::ALL
                .iter()
                .any(|&a| editor.config.binding_for(a) != a.default_binding());
            if ui
                .add_enabled(any_modified, egui::Button::new("Reset All Defaults"))
                .clicked()
            {
                for act in KeyAction::ALL {
                    editor
                        .config
                        .keybinds
                        .insert(act, act.default_binding().to_string());
                }
                editor.rebinding_action = None;
                editor.config.save();
            }
        });
    });

    ui.add_space(6.0);
    let q = search_query.trim().to_ascii_lowercase();
    let accent_rgb = editor.config.accent_color;

    enum KeybindUiAction {
        Reset(KeyAction),
        Clear(KeyAction),
        ToggleCapture(KeyAction),
    }
    let mut pending_action: Option<KeybindUiAction> = None;

    egui::ScrollArea::vertical()
        .id_salt("settings_keybinds_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut shown_any_cat = false;
            for cat in KeyCategory::ALL {
                let mut cat_header_drawn = false;

                for act in KeyAction::ALL {
                    if act.category() != cat {
                        continue;
                    }
                    let cur_binding = editor.config.binding_for(act);
                    if !q.is_empty()
                        && !act.label().to_ascii_lowercase().contains(&q)
                        && !cur_binding.to_ascii_lowercase().contains(&q)
                        && !pretty_keybind(cur_binding).to_ascii_lowercase().contains(&q)
                    {
                        continue;
                    }

                    if !cat_header_drawn {
                        if shown_any_cat {
                            ui.add_space(8.0);
                        }
                        ui.label(
                            RichText::new(cat.label())
                                .strong()
                                .size(13.0)
                                .color(accent_bright(accent_rgb)),
                        );
                        ui.separator();
                        cat_header_drawn = true;
                        shown_any_cat = true;
                    }

                    let is_capturing = editor.rebinding_action == Some(act);
                    let is_default = cur_binding == act.default_binding();

                    // Detect duplicate bindings across actions without cloning strings
                    let cur_trimmed = cur_binding.trim();
                    let has_conflict = !cur_trimmed.is_empty()
                        && KeyAction::ALL.iter().any(|&other| {
                            other != act
                                && editor
                                    .config
                                    .binding_for(other)
                                    .eq_ignore_ascii_case(cur_binding)
                        });

                    ui.horizontal(|ui| {
                        ui.set_min_height(26.0);
                        ui.label(act.label());

                        if has_conflict {
                            ui.label(
                                RichText::new("!")
                                    .strong()
                                    .color(Color32::from_rgb(255, 190, 75)),
                            )
                            .on_hover_ui(|ui| {
                                let conflicts: Vec<&'static str> = KeyAction::ALL
                                    .iter()
                                    .copied()
                                    .filter(|&other| {
                                        other != act
                                            && editor
                                                .config
                                                .binding_for(other)
                                                .eq_ignore_ascii_case(cur_binding)
                                    })
                                    .map(KeyAction::label)
                                    .collect();
                                ui.label(format!("Also bound to: {}", conflicts.join(", ")));
                            });
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            // Reset single binding to default
                            if ui
                                .add_enabled(
                                    !is_default,
                                    egui::Button::new("Reset").min_size(Vec2::new(46.0, 22.0)),
                                )
                                .on_hover_ui(|ui| {
                                    ui.label(format!(
                                        "Reset to default ({})",
                                        pretty_keybind(act.default_binding())
                                    ));
                                })
                                .clicked()
                            {
                                pending_action = Some(KeybindUiAction::Reset(act));
                            }

                            // Clear / unbind
                            if ui
                                .add_enabled(
                                    !cur_binding.is_empty(),
                                    egui::Button::new("x").min_size(Vec2::new(22.0, 22.0)),
                                )
                                .on_hover_text("Unbind key")
                                .clicked()
                            {
                                pending_action = Some(KeybindUiAction::Clear(act));
                            }

                            // Styled click-to-capture keycap button
                            let (cap_text, fill, stroke, text_col) = if is_capturing {
                                (
                                    "Press a key...".to_string(),
                                    accent_vivid_fill(accent_rgb),
                                    Stroke::new(1.5, accent_bright(accent_rgb)),
                                    accent_contrast_fg(accent_rgb),
                                )
                            } else if cur_trimmed.is_empty() {
                                (
                                    "Unbound".to_string(),
                                    Color32::from_rgba_unmultiplied(32, 32, 34, 185),
                                    Stroke::new(1.0, Color32::from_rgb(68, 68, 72)),
                                    Color32::from_rgb(135, 135, 142),
                                )
                            } else if has_conflict {
                                (
                                    pretty_keybind(cur_binding),
                                    Color32::from_rgba_unmultiplied(74, 28, 28, 225),
                                    Stroke::new(1.3, Color32::from_rgb(235, 95, 95)),
                                    Color32::from_rgb(255, 200, 200),
                                )
                            } else {
                                (
                                    pretty_keybind(cur_binding),
                                    accent_keycap_fill(accent_rgb),
                                    Stroke::new(1.0, accent_keycap_stroke(accent_rgb)),
                                    Color32::from_rgb(244, 244, 246),
                                )
                            };

                            let cap_btn = egui::Button::new(
                                RichText::new(cap_text)
                                    .font(FontId::monospace(11.5))
                                    .color(text_col),
                            )
                            .fill(fill)
                            .stroke(stroke)
                            .corner_radius(4.0)
                            .min_size(Vec2::new(132.0, 22.0));

                            if ui
                                .add(cap_btn)
                                .on_hover_text("Click to capture a new keybind (Esc to cancel)")
                                .clicked()
                            {
                                pending_action = Some(KeybindUiAction::ToggleCapture(act));
                            }
                        });
                    });
                }
            }
        });

    if let Some(act) = pending_action {
        match act {
            KeybindUiAction::Reset(a) => {
                editor
                    .config
                    .keybinds
                    .insert(a, a.default_binding().to_string());
                if editor.rebinding_action == Some(a) {
                    editor.rebinding_action = None;
                }
                editor.config.save();
            }
            KeybindUiAction::Clear(a) => {
                editor.config.keybinds.insert(a, String::new());
                if editor.rebinding_action == Some(a) {
                    editor.rebinding_action = None;
                }
                editor.config.save();
            }
            KeybindUiAction::ToggleCapture(a) => {
                editor.rebinding_action = if editor.rebinding_action == Some(a) {
                    None
                } else {
                    Some(a)
                };
            }
        }
    }
}
