use crate::ui::block_picker::{BlockPickerModal, BlockPickerTarget};
use egui::Ui;
use mcedit_core::BlockState;
use mcedit_plugins::{ParamDef, ParamKind, ParamMap, ParamValue};

/// Builds a `BlockPickerModal` pre-populated with the current value and wildcard setting
/// of parameter `pick_key` in a brush or filter parameter form.
pub fn block_picker_for_param(
    defs: &[ParamDef],
    params: &ParamMap,
    pick_key: &str,
    target: BlockPickerTarget,
) -> BlockPickerModal {
    let (state, wildcard) = match params.get(pick_key) {
        Some(ParamValue::Block {
            state,
            match_base_only,
        }) => (state.clone(), *match_base_only),
        _ => (BlockState::new("minecraft:stone"), false),
    };
    let allow_wild = defs.iter().any(|d| {
        d.key == pick_key
            && matches!(
                d.kind,
                ParamKind::Block {
                    allow_wildcard: true,
                    ..
                }
            )
    });
    BlockPickerModal::new(target, state, allow_wild, wildcard)
}

#[inline]
fn ensure_param<'a>(
    params: &'a mut ParamMap,
    key: &str,
    make_default: impl FnOnce() -> ParamValue,
) -> &'a mut ParamValue {
    if !params.contains_key(key) {
        params.insert(key.to_string(), make_default());
    }
    params.get_mut(key).expect("just inserted")
}

/// Draws an automatic `egui` parameter form and returns `Some(key)` if a Block Picker button was clicked.
pub fn draw_param_form(ui: &mut Ui, defs: &[ParamDef], params: &mut ParamMap) -> Option<String> {
    let mut clicked_block_key = None;

    for def in defs {
        match &def.kind {
            ParamKind::Label(text) => {
                ui.label(text);
            }
            ParamKind::Bool { default } => {
                let entry = ensure_param(params, &def.key, || ParamValue::Bool(*default));
                let val = match entry {
                    ParamValue::Bool(b) => b,
                    other => {
                        *other = ParamValue::Bool(*default);
                        let ParamValue::Bool(b) = other else {
                            unreachable!()
                        };
                        b
                    }
                };
                ui.checkbox(val, &def.label);
            }
            ParamKind::Int {
                default,
                min,
                max,
                step,
            } => {
                let entry = ensure_param(params, &def.key, || ParamValue::Int(*default));
                let val = match entry {
                    ParamValue::Int(i) => i,
                    other => {
                        *other = ParamValue::Int(*default);
                        let ParamValue::Int(i) = other else {
                            unreachable!()
                        };
                        i
                    }
                };
                ui.horizontal(|ui| {
                    ui.label(&def.label);
                    ui.add(
                        egui::DragValue::new(val)
                            .speed(*step as f64 * 0.25)
                            .range(*min..=*max),
                    );
                });
            }
            ParamKind::Float {
                default,
                min,
                max,
                step,
            } => {
                let entry = ensure_param(params, &def.key, || ParamValue::Float(*default));
                let val = match entry {
                    ParamValue::Float(f) => f,
                    other => {
                        *other = ParamValue::Float(*default);
                        let ParamValue::Float(f) = other else {
                            unreachable!()
                        };
                        f
                    }
                };
                ui.horizontal(|ui| {
                    ui.label(&def.label);
                    ui.add(egui::DragValue::new(val).speed(*step).range(*min..=*max));
                });
            }
            ParamKind::String { default } => {
                let entry =
                    ensure_param(params, &def.key, || ParamValue::String(default.clone()));
                let val = match entry {
                    ParamValue::String(s) => s,
                    other => {
                        *other = ParamValue::String(default.clone());
                        let ParamValue::String(s) = other else {
                            unreachable!()
                        };
                        s
                    }
                };
                ui.horizontal(|ui| {
                    ui.label(&def.label);
                    ui.text_edit_singleline(val);
                });
            }
            ParamKind::Choice {
                options,
                default_idx,
            } => {
                let default_id = || {
                    options
                        .get(*default_idx)
                        .or_else(|| options.first())
                        .map(|(id, _)| id.clone())
                        .unwrap_or_default()
                };
                let entry = ensure_param(params, &def.key, || ParamValue::Choice(default_id()));
                let val = match entry {
                    ParamValue::Choice(s) => s,
                    other => {
                        *other = ParamValue::Choice(default_id());
                        let ParamValue::Choice(s) = other else {
                            unreachable!()
                        };
                        s
                    }
                };
                let selected_label = options
                    .iter()
                    .find(|(id, _)| id == val)
                    .map(|(_, lbl)| lbl.as_str())
                    .unwrap_or(val.as_str());
                egui::ComboBox::from_label(&def.label)
                    .selected_text(selected_label)
                    .show_ui(ui, |ui| {
                        for (id, lbl) in options {
                            if ui.selectable_label(val == id, lbl).clicked() {
                                val.clone_from(id);
                            }
                        }
                    });
            }
            ParamKind::Block { default, .. } => {
                let entry = ensure_param(params, &def.key, || ParamValue::Block {
                    state: default.clone(),
                    match_base_only: false,
                });
                let (state, wildcard) = match entry {
                    ParamValue::Block {
                        state,
                        match_base_only,
                    } => (&*state, *match_base_only),
                    other => {
                        *other = ParamValue::Block {
                            state: default.clone(),
                            match_base_only: false,
                        };
                        let ParamValue::Block {
                            state,
                            match_base_only,
                        } = other
                        else {
                            unreachable!()
                        };
                        (&*state, *match_base_only)
                    }
                };
                ui.horizontal(|ui| {
                    ui.label(&def.label);
                    let lbl = if wildcard {
                        format!("{} (Any)", state.name)
                    } else {
                        state.to_string()
                    };
                    if ui.button(lbl).clicked() {
                        clicked_block_key = Some(def.key.clone());
                    }
                });
            }
        }
    }

    clicked_block_key
}
