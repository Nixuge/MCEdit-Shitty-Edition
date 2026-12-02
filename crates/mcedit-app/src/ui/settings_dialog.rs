use crate::config::{
    DEFAULT_ACCENT_COLOR, FileMenuEscapeBehavior, InvalidWorldBehavior, KeyAction, KeyCategory,
    PanelBackgroundStyle,
};
use crate::editor::EditorState;
use crate::keybinds::pretty_keybind;
use egui::{Color32, Context, FontId, RichText, Stroke, Ui, Vec2};
use mcedit_render::WorldRenderer;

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
enum SettingsTab {
    #[default]
    Graphics,
    Display,
    Behavior,
    Keybindings,
}

impl SettingsTab {
    const ALL: [Self; 4] = [
        Self::Graphics,
        Self::Display,
        Self::Behavior,
        Self::Keybindings,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Graphics => "Graphics & Camera",
            Self::Display => "Display & Overlays",
            Self::Behavior => "Behavior",
            Self::Keybindings => "Keybindings",
        }
    }
}

pub fn draw(ctx: &Context, editor: &mut EditorState, renderer: &mut WorldRenderer) {
    if !editor.settings_open {
        editor.rebinding_action = None;
        return;
    }

    let tab_id = egui::Id::unique("settings_active_tab");
    let search_id = egui::Id::unique("settings_keybind_search");
    let mut active_tab = ctx
        .data(|d| d.get_temp::<SettingsTab>(tab_id))
        .unwrap_or_default();
    let mut search_query = ctx
        .data(|d| d.get_temp::<String>(search_id))
        .unwrap_or_default();

    let mut open = editor.settings_open;
    egui::Window::new("Settings & Keybindings")
        .open(&mut open)
        .resizable(true)
        .default_size([680.0, 500.0])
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
    ctx.data_mut(|d| {
        d.insert_temp(tab_id, active_tab);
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
    if accent_checkbox(
        ui,
        &mut editor.config.clear_glass,
        "Clear Glass",
        accent_rgb,
    )
    .changed()
    {
        editor.pending_atlas_reload = Some(editor.config.resource_pack_path.clone());
        changed = true;
    }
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
