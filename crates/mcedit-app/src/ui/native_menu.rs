use crate::config::AppConfig;
use crate::editor::EditorState;
use mcedit_render::ViewMode;
#[cfg(target_os = "macos")]
use muda::accelerator::{Accelerator, Code, Modifiers};
#[cfg(target_os = "macos")]
use muda::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuCommand {
    OpenWorld,
    OpenLevelDat,
    CreateNewWorld,
    SaveWorld,
    WorldInfo,
    CloseWorld,
    Quit,
    Undo,
    Redo,
    Copy,
    Cut,
    Paste,
    DeleteBlocks,
    Deselect,
    Toggle2DView,
    ToggleFastLeaves,
    ToggleClearGlass,
    ToggleOldTextures,
    ToggleRoughGraphics,
    ToggleHiddenOres,
    ToggleBarriers,
    ToggleEntities,
    ToggleBlockEntities,
    ToggleSignText,
    ToggleSignCommands,
    ToggleEntityLabels,
    ToggleBlockHud,
    ToggleChunkBorders,
    ToggleFloorGrid,
    ToggleBlackSkybox,
    ToggleResourcePack,
    LoadResourcePack,
    ResetDefaultTextures,
    OpenSettings,
    TogglePerfOverlay,
    ToggleTrace,
}

impl MenuCommand {
    #[cfg(any(target_os = "macos", test))]
    pub const fn id(self) -> &'static str {
        match self {
            Self::OpenWorld => "file.open_world",
            Self::OpenLevelDat => "file.open_level_dat",
            Self::CreateNewWorld => "file.new_world",
            Self::SaveWorld => "file.save",
            Self::WorldInfo => "file.world_info",
            Self::CloseWorld => "file.close_world",
            Self::Quit => "app.quit",
            Self::Undo => "edit.undo",
            Self::Redo => "edit.redo",
            Self::Copy => "edit.copy",
            Self::Cut => "edit.cut",
            Self::Paste => "edit.paste",
            Self::DeleteBlocks => "edit.delete",
            Self::Deselect => "edit.deselect",
            Self::Toggle2DView => "view.chunk_2d",
            Self::ToggleFastLeaves => "view.fast_leaves",
            Self::ToggleClearGlass => "view.clear_glass",
            Self::ToggleOldTextures => "view.old_textures",
            Self::ToggleRoughGraphics => "view.rough_graphics",
            Self::ToggleHiddenOres => "view.hidden_ores",
            Self::ToggleBarriers => "view.barriers",
            Self::ToggleEntities => "view.entities",
            Self::ToggleBlockEntities => "view.block_entities",
            Self::ToggleSignText => "view.sign_text",
            Self::ToggleSignCommands => "view.sign_commands",
            Self::ToggleEntityLabels => "view.entity_labels",
            Self::ToggleBlockHud => "view.block_hud",
            Self::ToggleChunkBorders => "view.chunk_borders",
            Self::ToggleFloorGrid => "view.floor_grid",
            Self::ToggleBlackSkybox => "view.black_skybox",
            Self::ToggleResourcePack => "view.toggle_resource_pack",
            Self::LoadResourcePack => "view.load_resource_pack",
            Self::ResetDefaultTextures => "view.reset_textures",
            Self::TogglePerfOverlay => "view.perf_overlay",
            Self::ToggleTrace => "view.trace",
            Self::OpenSettings => "app.settings",
        }
    }

    #[cfg(any(target_os = "macos", test))]
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "file.open_world" => Some(Self::OpenWorld),
            "file.open_level_dat" => Some(Self::OpenLevelDat),
            "file.new_world" => Some(Self::CreateNewWorld),
            "file.save" => Some(Self::SaveWorld),
            "file.world_info" => Some(Self::WorldInfo),
            "file.close_world" => Some(Self::CloseWorld),
            "app.quit" => Some(Self::Quit),
            "edit.undo" => Some(Self::Undo),
            "edit.redo" => Some(Self::Redo),
            "edit.copy" => Some(Self::Copy),
            "edit.cut" => Some(Self::Cut),
            "edit.paste" => Some(Self::Paste),
            "edit.delete" => Some(Self::DeleteBlocks),
            "edit.deselect" => Some(Self::Deselect),
            "view.chunk_2d" => Some(Self::Toggle2DView),
            "view.fast_leaves" => Some(Self::ToggleFastLeaves),
            "view.clear_glass" => Some(Self::ToggleClearGlass),
            "view.old_textures" => Some(Self::ToggleOldTextures),
            "view.rough_graphics" => Some(Self::ToggleRoughGraphics),
            "view.hidden_ores" => Some(Self::ToggleHiddenOres),
            "view.barriers" => Some(Self::ToggleBarriers),
            "view.entities" => Some(Self::ToggleEntities),
            "view.block_entities" => Some(Self::ToggleBlockEntities),
            "view.sign_text" => Some(Self::ToggleSignText),
            "view.sign_commands" => Some(Self::ToggleSignCommands),
            "view.entity_labels" => Some(Self::ToggleEntityLabels),
            "view.block_hud" => Some(Self::ToggleBlockHud),
            "view.chunk_borders" => Some(Self::ToggleChunkBorders),
            "view.floor_grid" => Some(Self::ToggleFloorGrid),
            "view.black_skybox" => Some(Self::ToggleBlackSkybox),
            "view.toggle_resource_pack" => Some(Self::ToggleResourcePack),
            "view.load_resource_pack" => Some(Self::LoadResourcePack),
            "view.reset_textures" => Some(Self::ResetDefaultTextures),
            "view.perf_overlay" => Some(Self::TogglePerfOverlay),
            "view.trace" => Some(Self::ToggleTrace),
            "app.settings" | "file.settings" => Some(Self::OpenSettings),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuSyncState {
    pub is_2d: bool,
    pub has_world: bool,
    pub busy: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub has_selection: bool,
    pub has_clipboard: bool,
    pub fast_leaves: bool,
    pub clear_glass: bool,
    pub use_old_textures: bool,
    pub rough_graphics: bool,
    pub show_hidden_ores: bool,
    pub show_barriers: bool,
    pub show_entities: bool,
    pub show_block_entities: bool,
    pub show_sign_text: bool,
    pub show_sign_commands: bool,
    pub show_entity_labels: bool,
    pub show_block_hud: bool,
    pub show_chunk_borders: bool,
    pub show_floor_grid: bool,
    pub black_skybox: bool,
    pub has_resource_pack: bool,
    pub resource_pack_enabled: bool,
    pub show_perf: bool,
    pub tracing: bool,
}

impl MenuSyncState {
    pub fn from_editor(editor: &EditorState) -> Self {
        Self {
            is_2d: editor.camera.mode == ViewMode::Chunk2D,
            has_world: editor.world.is_some(),
            busy: editor.jobs.is_busy(),
            can_undo: editor.world.as_ref().is_some_and(|w| w.undo_stack.can_undo()),
            can_redo: editor.world.as_ref().is_some_and(|w| w.undo_stack.can_redo()),
            has_selection: editor.selection.box_.is_some(),
            has_clipboard: !editor.copy_stack.is_empty(),
            fast_leaves: editor.config.fast_leaves,
            clear_glass: editor.config.clear_glass,
            use_old_textures: editor.effective_use_old_textures(),
            rough_graphics: editor.config.rough_graphics,
            show_hidden_ores: editor.config.show_hidden_ores,
            show_barriers: editor.config.show_barriers,
            show_entities: editor.config.show_entities,
            show_block_entities: editor.config.show_block_entities,
            show_sign_text: editor.config.show_sign_text,
            show_sign_commands: editor.config.show_sign_commands,
            show_entity_labels: editor.config.show_entity_labels,
            show_block_hud: editor.config.show_block_hud,
            show_chunk_borders: editor.config.show_chunk_borders,
            show_floor_grid: editor.config.show_floor_grid,
            black_skybox: editor.config.black_skybox,
            has_resource_pack: editor.config.resource_pack_path.is_some(),
            resource_pack_enabled: editor.config.resource_pack_enabled,
            show_perf: editor.show_profiler_overlay,
            tracing: mcedit_core::profiler::trace_enabled(),
        }
    }
}

#[cfg(target_os = "macos")]
pub struct NativeMenuBar {
    _menu: Menu,
    save_item: MenuItem,
    world_info_item: MenuItem,
    close_world_item: MenuItem,
    undo_item: MenuItem,
    redo_item: MenuItem,
    copy_item: MenuItem,
    cut_item: MenuItem,
    paste_item: MenuItem,
    delete_item: MenuItem,
    view_2d_item: CheckMenuItem,
    fast_leaves_item: CheckMenuItem,
    clear_glass_item: CheckMenuItem,
    old_textures_item: CheckMenuItem,
    rough_graphics_item: CheckMenuItem,
    hidden_ores_item: CheckMenuItem,
    barriers_item: CheckMenuItem,
    entities_item: CheckMenuItem,
    block_entities_item: CheckMenuItem,
    sign_text_item: CheckMenuItem,
    sign_commands_item: CheckMenuItem,
    entity_labels_item: CheckMenuItem,
    block_hud_item: CheckMenuItem,
    chunk_borders_item: CheckMenuItem,
    floor_grid_item: CheckMenuItem,
    black_skybox_item: CheckMenuItem,
    toggle_pack_item: CheckMenuItem,
    reset_textures_item: MenuItem,
    perf_overlay_item: CheckMenuItem,
    trace_item: CheckMenuItem,
}

#[cfg(not(target_os = "macos"))]
pub struct NativeMenuBar;

#[cfg(target_os = "macos")]
impl NativeMenuBar {
    pub fn init(config: &AppConfig, is_2d: bool) -> Option<Self> {
        let menu = Menu::new();

        // macOS Application Menu ("MCEdit")
        let settings_app = MenuItem::with_id(
            MenuCommand::OpenSettings.id(),
            "Settings...",
            true,
            Some(Accelerator::new(Some(Modifiers::META), Code::Comma)),
        );
        let quit_app = MenuItem::with_id(
            MenuCommand::Quit.id(),
            "Quit MCEdit",
            true,
            Some(Accelerator::new(Some(Modifiers::META), Code::KeyQ)),
        );
        let app_menu = Submenu::with_items(
            "MCEdit",
            true,
            &[
                &PredefinedMenuItem::about(None, None),
                &PredefinedMenuItem::separator(),
                &settings_app,
                &PredefinedMenuItem::separator(),
                &PredefinedMenuItem::services(None),
                &PredefinedMenuItem::separator(),
                &PredefinedMenuItem::hide(None),
                &PredefinedMenuItem::hide_others(None),
                &PredefinedMenuItem::show_all(None),
                &PredefinedMenuItem::separator(),
                &quit_app,
            ],
        )
        .ok()?;

        // File Menu
        let open_world = MenuItem::with_id(
            MenuCommand::OpenWorld.id(),
            "Open World...",
            true,
            Some(Accelerator::new(Some(Modifiers::META), Code::KeyO)),
        );
        let open_level_dat = MenuItem::with_id(
            MenuCommand::OpenLevelDat.id(),
            "Open level.dat...",
            true,
            None,
        );
        let new_world = MenuItem::with_id(
            MenuCommand::CreateNewWorld.id(),
            "Create New World...",
            true,
            Some(Accelerator::new(Some(Modifiers::META), Code::KeyN)),
        );
        let save_item = MenuItem::with_id(
            MenuCommand::SaveWorld.id(),
            "Save World",
            false,
            Some(Accelerator::new(Some(Modifiers::META), Code::KeyS)),
        );
        let world_info_item = MenuItem::with_id(
            MenuCommand::WorldInfo.id(),
            "World Info...",
            false,
            Some(Accelerator::new(Some(Modifiers::META), Code::KeyI)),
        );
        let close_world_item = MenuItem::with_id(
            MenuCommand::CloseWorld.id(),
            "Close World",
            false,
            Some(Accelerator::new(Some(Modifiers::META), Code::KeyW)),
        );
        let file_settings = MenuItem::with_id(
            "file.settings",
            "Settings && Keybindings...",
            true,
            None,
        );
        let file_menu = Submenu::with_items(
            "File",
            true,
            &[
                &open_world,
                &open_level_dat,
                &new_world,
                &PredefinedMenuItem::separator(),
                &save_item,
                &world_info_item,
                &close_world_item,
                &PredefinedMenuItem::separator(),
                &file_settings,
            ],
        )
        .ok()?;

        // Edit Menu (accelerators handled cleanly via winit/egui when typing in inputs;
        // File & App accelerators work natively via NSMenu)
        let undo_item = MenuItem::with_id(MenuCommand::Undo.id(), "Undo", false, None);
        let redo_item = MenuItem::with_id(MenuCommand::Redo.id(), "Redo", false, None);
        let copy_item = MenuItem::with_id(MenuCommand::Copy.id(), "Copy Selection", false, None);
        let cut_item = MenuItem::with_id(MenuCommand::Cut.id(), "Cut Selection", false, None);
        let paste_item = MenuItem::with_id(MenuCommand::Paste.id(), "Paste Clipboard", false, None);
        let delete_item = MenuItem::with_id(
            MenuCommand::DeleteBlocks.id(),
            "Delete Selected Blocks",
            false,
            None,
        );
        let deselect_item = MenuItem::with_id(MenuCommand::Deselect.id(), "Deselect", true, None);
        let edit_menu = Submenu::with_items(
            "Edit",
            true,
            &[
                &undo_item,
                &redo_item,
                &PredefinedMenuItem::separator(),
                &cut_item,
                &copy_item,
                &paste_item,
                &delete_item,
                &deselect_item,
            ],
        )
        .ok()?;

        // View Menu
        let view_2d_item = CheckMenuItem::with_id(
            MenuCommand::Toggle2DView.id(),
            "2D Chunk View (Tab)",
            true,
            is_2d,
            None,
        );
        let fast_leaves_item = CheckMenuItem::with_id(
            MenuCommand::ToggleFastLeaves.id(),
            "Fast Leaves",
            true,
            config.fast_leaves,
            None,
        );
        let clear_glass_item = CheckMenuItem::with_id(
            MenuCommand::ToggleClearGlass.id(),
            "Clear Glass",
            true,
            config.clear_glass,
            None,
        );
        let old_textures_item = CheckMenuItem::with_id(
            MenuCommand::ToggleOldTextures.id(),
            "Old Textures (1.12.2)",
            true,
            config.use_old_textures,
            None,
        );
        let rough_graphics_item = CheckMenuItem::with_id(
            MenuCommand::ToggleRoughGraphics.id(),
            "Rough Graphics",
            true,
            config.rough_graphics,
            None,
        );
        let hidden_ores_item = CheckMenuItem::with_id(
            MenuCommand::ToggleHiddenOres.id(),
            "Show Hidden Ores",
            true,
            config.show_hidden_ores,
            None,
        );
        let barriers_item = CheckMenuItem::with_id(
            MenuCommand::ToggleBarriers.id(),
            "Show Barrier Blocks",
            true,
            config.show_barriers,
            None,
        );
        let entities_item = CheckMenuItem::with_id(
            MenuCommand::ToggleEntities.id(),
            "Show Entities",
            true,
            config.show_entities,
            None,
        );
        let block_entities_item = CheckMenuItem::with_id(
            MenuCommand::ToggleBlockEntities.id(),
            "Show Block Entities",
            true,
            config.show_block_entities,
            None,
        );
        let sign_text_item = CheckMenuItem::with_id(
            MenuCommand::ToggleSignText.id(),
            "Show Sign Text",
            true,
            config.show_sign_text,
            None,
        );
        let sign_commands_item = CheckMenuItem::with_id(
            MenuCommand::ToggleSignCommands.id(),
            "Show Sign Commands",
            true,
            config.show_sign_commands,
            None,
        );
        let entity_labels_item = CheckMenuItem::with_id(
            MenuCommand::ToggleEntityLabels.id(),
            "Show Entity Names & Textures",
            true,
            config.show_entity_labels,
            None,
        );
        let block_hud_item = CheckMenuItem::with_id(
            MenuCommand::ToggleBlockHud.id(),
            "Show Looked-At Block HUD (WAILA)",
            true,
            config.show_block_hud,
            None,
        );
        let chunk_borders_item = CheckMenuItem::with_id(
            MenuCommand::ToggleChunkBorders.id(),
            "Show Chunk Borders",
            true,
            config.show_chunk_borders,
            None,
        );
        let floor_grid_item = CheckMenuItem::with_id(
            MenuCommand::ToggleFloorGrid.id(),
            "Show World Chunk Grid",
            true,
            config.show_floor_grid,
            None,
        );
        let black_skybox_item = CheckMenuItem::with_id(
            MenuCommand::ToggleBlackSkybox.id(),
            "Black Skybox",
            true,
            config.black_skybox,
            None,
        );
        let perf_overlay_item = CheckMenuItem::with_id(
            MenuCommand::TogglePerfOverlay.id(),
            "Performance Overlay (F3)",
            true,
            false,
            None,
        );
        let trace_item = CheckMenuItem::with_id(
            MenuCommand::ToggleTrace.id(),
            "Record Trace (F4)",
            true,
            false,
            None,
        );
        let toggle_pack_item = CheckMenuItem::with_id(
            MenuCommand::ToggleResourcePack.id(),
            "Enable Texture Pack",
            config.resource_pack_path.is_some(),
            config.resource_pack_path.is_some() && config.resource_pack_enabled,
            None,
        );
        let load_pack = MenuItem::with_id(
            MenuCommand::LoadResourcePack.id(),
            "Load Resource Pack...",
            true,
            None,
        );
        let reset_textures_item = MenuItem::with_id(
            MenuCommand::ResetDefaultTextures.id(),
            "Reset to Default Textures",
            config.resource_pack_path.is_some(),
            None,
        );
        let view_menu = Submenu::with_items(
            "View",
            true,
            &[
                &view_2d_item,
                &PredefinedMenuItem::separator(),
                &fast_leaves_item,
                &clear_glass_item,
                &old_textures_item,
                &rough_graphics_item,
                &hidden_ores_item,
                &barriers_item,
                &PredefinedMenuItem::separator(),
                &entities_item,
                &block_entities_item,
                &sign_text_item,
                &sign_commands_item,
                &entity_labels_item,
                &block_hud_item,
                &chunk_borders_item,
                &floor_grid_item,
                &black_skybox_item,
                &PredefinedMenuItem::separator(),
                &perf_overlay_item,
                &trace_item,
                &PredefinedMenuItem::separator(),
                &toggle_pack_item,
                &load_pack,
                &reset_textures_item,
            ],
        )
        .ok()?;

        // Standard macOS Window Menu
        let window_menu = Submenu::with_items(
            "Window",
            true,
            &[
                &PredefinedMenuItem::minimize(None),
                &PredefinedMenuItem::maximize(None),
                &PredefinedMenuItem::separator(),
                &PredefinedMenuItem::fullscreen(None),
            ],
        )
        .ok()?;

        menu.append_items(&[&app_menu, &file_menu, &edit_menu, &view_menu, &window_menu])
            .ok()?;
        menu.init_for_nsapp();

        Some(Self {
            _menu: menu,
            save_item,
            world_info_item,
            close_world_item,
            undo_item,
            redo_item,
            copy_item,
            cut_item,
            paste_item,
            delete_item,
            view_2d_item,
            fast_leaves_item,
            clear_glass_item,
            old_textures_item,
            rough_graphics_item,
            hidden_ores_item,
            barriers_item,
            entities_item,
            block_entities_item,
            sign_text_item,
            sign_commands_item,
            entity_labels_item,
            block_hud_item,
            chunk_borders_item,
            floor_grid_item,
            black_skybox_item,
            toggle_pack_item,
            reset_textures_item,
            perf_overlay_item,
            trace_item,
        })
    }

    pub fn sync_state(&self, state: &MenuSyncState) {
        self.save_item.set_enabled(state.has_world && !state.busy);
        self.world_info_item.set_enabled(state.has_world);
        self.close_world_item.set_enabled(state.has_world);
        self.undo_item.set_enabled(state.can_undo);
        self.redo_item.set_enabled(state.can_redo);
        self.copy_item.set_enabled(state.has_selection);
        self.cut_item.set_enabled(state.has_selection);
        self.paste_item.set_enabled(state.has_clipboard);
        self.delete_item.set_enabled(state.has_selection);

        self.perf_overlay_item.set_checked(state.show_perf);
        self.trace_item.set_checked(state.tracing);
        self.view_2d_item.set_checked(state.is_2d);
        self.fast_leaves_item.set_checked(state.fast_leaves);
        self.clear_glass_item.set_checked(state.clear_glass);
        self.old_textures_item.set_checked(state.use_old_textures);
        self.rough_graphics_item.set_checked(state.rough_graphics);
        self.hidden_ores_item.set_checked(state.show_hidden_ores);
        self.barriers_item.set_checked(state.show_barriers);
        self.entities_item.set_checked(state.show_entities);
        self.block_entities_item.set_checked(state.show_block_entities);
        self.sign_text_item.set_checked(state.show_sign_text);
        self.sign_commands_item.set_checked(state.show_sign_commands);
        self.entity_labels_item.set_checked(state.show_entity_labels);
        self.block_hud_item.set_checked(state.show_block_hud);
        self.chunk_borders_item.set_checked(state.show_chunk_borders);
        self.floor_grid_item.set_checked(state.show_floor_grid);
        self.black_skybox_item.set_checked(state.black_skybox);
        self.toggle_pack_item.set_enabled(state.has_resource_pack);
        self.toggle_pack_item
            .set_checked(state.has_resource_pack && state.resource_pack_enabled);
        self.reset_textures_item.set_enabled(state.has_resource_pack);
    }
}

#[cfg(not(target_os = "macos"))]
impl NativeMenuBar {
    pub fn init(_config: &AppConfig, _is_2d: bool) -> Option<Self> {
        None
    }

    pub fn sync_state(&self, _state: &MenuSyncState) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_command_ids_roundtrip() {
        let all = [
            MenuCommand::OpenWorld,
            MenuCommand::OpenLevelDat,
            MenuCommand::CreateNewWorld,
            MenuCommand::SaveWorld,
            MenuCommand::WorldInfo,
            MenuCommand::CloseWorld,
            MenuCommand::Quit,
            MenuCommand::Undo,
            MenuCommand::Redo,
            MenuCommand::Copy,
            MenuCommand::Cut,
            MenuCommand::Paste,
            MenuCommand::DeleteBlocks,
            MenuCommand::Deselect,
            MenuCommand::Toggle2DView,
            MenuCommand::ToggleFastLeaves,
            MenuCommand::ToggleClearGlass,
            MenuCommand::ToggleOldTextures,
            MenuCommand::ToggleRoughGraphics,
            MenuCommand::ToggleHiddenOres,
            MenuCommand::ToggleBarriers,
            MenuCommand::ToggleEntities,
            MenuCommand::ToggleBlockEntities,
            MenuCommand::ToggleSignText,
            MenuCommand::ToggleSignCommands,
            MenuCommand::ToggleEntityLabels,
            MenuCommand::ToggleBlockHud,
            MenuCommand::ToggleChunkBorders,
            MenuCommand::ToggleFloorGrid,
            MenuCommand::ToggleBlackSkybox,
            MenuCommand::ToggleResourcePack,
            MenuCommand::LoadResourcePack,
            MenuCommand::ResetDefaultTextures,
            MenuCommand::OpenSettings,
            MenuCommand::TogglePerfOverlay,
            MenuCommand::ToggleTrace,
        ];
        for cmd in all {
            assert_eq!(MenuCommand::from_id(cmd.id()), Some(cmd));
        }
        assert_eq!(MenuCommand::from_id("file.settings"), Some(MenuCommand::OpenSettings));
        assert_eq!(MenuCommand::from_id("view.settings"), None);
    }
}
