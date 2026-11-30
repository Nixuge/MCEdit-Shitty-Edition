use crate::config::PanelBackgroundStyle;
use crate::editor::EditorState;
use crate::tools::{
    ToolId, brush, chunk, clone, compare, fill, filter, nbt_explorer, player, select, teleport,
};
use mcedit_render::WorldRenderer;

pub fn draw(
    ui: &mut egui::Ui,
    editor: &mut EditorState,
    renderer: &mut WorldRenderer,
) -> Option<egui::Rect> {
    if (editor.world.is_none() && !editor.jobs.is_busy()) || !editor.should_show_left_panel() {
        return None;
    }

    let panel_frame = match editor.config.left_panel_style {
        PanelBackgroundStyle::BlurredGlass => egui::Frame::side_top_panel(ui.style())
            .fill(egui::Color32::from_rgba_unmultiplied(16, 18, 24, 138)),
        PanelBackgroundStyle::Transparent => egui::Frame::side_top_panel(ui.style())
            .fill(egui::Color32::from_rgba_unmultiplied(16, 18, 24, 175)),
        PanelBackgroundStyle::Solid => egui::Frame::side_top_panel(ui.style()),
    };

    let panel_resp = egui::Panel::left("tool_panel")
        .default_size(250.0)
        .frame(panel_frame)
        .show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| match editor.active_tool {
                ToolId::Select => select::draw_panel(ui, editor, renderer),
                ToolId::Fill => fill::draw_panel(ui, editor, renderer),
                ToolId::Clone | ToolId::Import => clone::draw_panel(ui, editor, renderer),
                ToolId::Brush => brush::draw_panel(ui, editor),
                ToolId::Chunk => chunk::draw_panel(ui, editor, renderer),
                ToolId::NbtExplorer => nbt_explorer::draw_panel(ui, editor),
                ToolId::Player => player::draw_player_panel(ui, editor),
                ToolId::Spawn => player::draw_spawn_panel(ui, editor),
                ToolId::Filter => filter::draw_panel(ui, editor),
                ToolId::Teleport => teleport::draw_panel(ui, editor),
                ToolId::Compare => compare::draw_panel(ui, editor, renderer),
            });
        });

    Some(panel_resp.response.rect)
}
