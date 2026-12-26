use crate::LaunchTarget;
use crate::config::{
    AppConfig, ExternalOpenConfirm, FileMenuEscapeBehavior, KeyAction, PanelBackgroundStyle,
};
use crate::editor::{EditorState, PendingExternalOpen};
use crate::external_api::{ExternalIpcServer, parse_external_request};
use crate::keybinds::{
    action_matches, format_captured_keybind, is_action_held, is_modifier_key, keycode_to_name,
};
#[cfg(target_os = "macos")]
use crate::macos_url::MacosUrlHandler;
use crate::tools::{ToolId, brush, chunk, clone, fill, player, select, teleport};
use crate::ui::create_world::CreateWorldDraft;
use crate::ui::native_menu::{MenuCommand, MenuSyncState, NativeMenuBar};
use crate::ui::settings_dialog::SettingsTab;
use crate::ui::world_info::WorldInfoDraft;
use crate::ui::world_labels::WorldLabelsCache;
use crate::ui::{
    block_picker, clipboard_panel, create_world, left_panel, modals, player_properties,
    profiler_overlay, settings_dialog, setup_screen, status_bar, toolbar, top_bar, waila_hud,
    welcome, world_info,
};
use glam::Vec2;
use mcedit_core::TransformOp;
use mcedit_render::{CameraInputs, OverlayMeshBuilder, ViewMode, WorldRenderer};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

#[derive(Debug)]
pub(crate) enum UserEvent {
    ExternalOpen(String),
    #[cfg(target_os = "macos")]
    Menu(muda::MenuEvent),
    #[cfg(target_os = "linux")]
    WaylandHover(bool),
    #[cfg(target_os = "linux")]
    WaylandDrop {
        path: Option<PathBuf>,
        offer_ptr: usize,
    },
}

struct GpuState {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface_config: wgpu::SurfaceConfiguration,
    surface_supports_copy_src: bool,
    renderer: WorldRenderer,
    egui_renderer: egui_wgpu::Renderer,
    egui_state: egui_winit::State,
    atlas_egui_tex: egui::TextureHandle,
}

pub struct McEditApp {
    window: Option<Arc<Window>>,
    gpu: Option<GpuState>,
    native_menu: Option<NativeMenuBar>,
    last_menu_sync: Option<MenuSyncState>,
    editor: EditorState,
    overlays: OverlayMeshBuilder,
    labels_cache: WorldLabelsCache,
    held_keys: HashSet<KeyCode>,
    modifiers: ModifiersState,
    pending_mod_rebind: Option<KeyCode>,
    right_mouse_down: bool,
    left_mouse_down: bool,
    cursor_pos: Vec2,
    last_frame: Instant,
    next_frame_at: Instant,
    fps_ema: f32,
    frame_count: u64,
    applied_vsync: bool,
    initial_world: Option<PathBuf>,
    pending_external_raw: Vec<String>,
    hovered_drop_file: Option<PathBuf>,
    event_proxy: EventLoopProxy<UserEvent>,
    ipc_server: Option<ExternalIpcServer>,
    #[cfg(target_os = "macos")]
    _macos_url_handler: Option<MacosUrlHandler>,
    #[cfg(target_os = "linux")]
    wayland_hovering: bool,
    #[cfg(target_os = "linux")]
    wayland_dnd: Option<crate::wayland_dnd::WaylandDnd>,
}

impl McEditApp {
    pub fn run(initial_launch: Option<LaunchTarget>) -> Result<(), String> {
        let event_loop = EventLoop::<UserEvent>::with_user_event()
            .build()
            .map_err(|e| e.to_string())?;
        event_loop.set_control_flow(ControlFlow::Poll);

        let proxy = event_loop.create_proxy();
        #[cfg(target_os = "macos")]
        {
            let menu_proxy = proxy.clone();
            muda::MenuEvent::set_event_handler(Some(move |event| {
                let _ = menu_proxy.send_event(UserEvent::Menu(event));
            }));
        }
        #[cfg(target_os = "macos")]
        let macos_url_handler = MacosUrlHandler::install(proxy.clone());

        let config = AppConfig::load();
        let vsync = config.vsync;
        let trace_env = std::env::var_os("MCEDIT_TRACE").map(PathBuf::from);
        if trace_env.is_some() {
            mcedit_core::profiler::trace_start();
        }
        mcedit_core::profiler::milestones_reset();

        let (initial_world, pending_external_raw) = match initial_launch {
            Some(LaunchTarget::DirectPath(p)) => (Some(p), Vec::new()),
            Some(LaunchTarget::ExternalUrl(u)) => (None, vec![u]),
            None => (None, Vec::new()),
        };

        let now = Instant::now();

        let mut app = Self {
            window: None,
            gpu: None,
            native_menu: None,
            last_menu_sync: None,
            editor: EditorState::new(config),
            overlays: OverlayMeshBuilder::default(),
            labels_cache: WorldLabelsCache::default(),
            held_keys: HashSet::new(),
            modifiers: ModifiersState::empty(),
            pending_mod_rebind: None,
            right_mouse_down: false,
            left_mouse_down: false,
            cursor_pos: Vec2::ZERO,
            last_frame: now,
            next_frame_at: now,
            fps_ema: 60.0,
            frame_count: 0,
            applied_vsync: vsync,
            initial_world,
            pending_external_raw,
            hovered_drop_file: None,
            event_proxy: proxy,
            ipc_server: None,
            #[cfg(target_os = "macos")]
            _macos_url_handler: macos_url_handler,
            #[cfg(target_os = "linux")]
            wayland_hovering: false,
            #[cfg(target_os = "linux")]
            wayland_dnd: None,
        };
        app.sync_external_ipc();
        let res = event_loop.run_app(&mut app).map_err(|e| e.to_string());
        if let Some(path) = trace_env {
            match mcedit_core::profiler::trace_stop_and_write(&path) {
                Ok(n) => eprintln!("Wrote trace ({n} events) to {}", path.display()),
                Err(e) => eprintln!("Failed to write trace: {e}"),
            }
        }
        res
    }

    fn init_gpu(&mut self, window: Arc<Window>) {
        let size = window.inner_size();
        let w = size.width.max(1);
        let h = size.height.max(1);

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle(
            Box::new(window.clone()),
        ));
        let surface = instance
            .create_surface(window.clone())
            .expect("create wgpu surface");

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .expect("find compatible GPU adapter");

        let (device, queue) = pollster::block_on(
            adapter.request_device(&wgpu::DeviceDescriptor::default()),
        )
        .expect("request wgpu device");

        let caps = surface.get_capabilities(&adapter);
        let surface_format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or(caps.formats[0]);

        let alpha_mode = caps
            .alpha_modes
            .iter()
            .copied()
            .find(|&m| m == wgpu::CompositeAlphaMode::Opaque)
            .unwrap_or(caps.alpha_modes[0]);

        let surface_supports_copy_src = caps.usages.contains(wgpu::TextureUsages::COPY_SRC);
        let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        if surface_supports_copy_src {
            usage |= wgpu::TextureUsages::COPY_SRC;
        }

        let surface_config = wgpu::SurfaceConfiguration {
            usage,
            format: surface_format,
            width: w,
            height: h,
            present_mode: if self.editor.config.vsync {
                wgpu::PresentMode::AutoVsync
            } else {
                wgpu::PresentMode::AutoNoVsync
            },
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&device, &surface_config);
        tracing::info!(
            "Initialized wgpu surface {}x{} format={:?} alpha={:?} scale={}",
            w,
            h,
            surface_format,
            alpha_mode,
            window.scale_factor()
        );

        let atlas = self.editor.load_active_atlas();
        let mut renderer = WorldRenderer::new(
            &device,
            &queue,
            surface_format,
            w,
            h,
            &atlas,
            self.editor.config.vram_limit_mb,
        );

        let egui_ctx = egui::Context::default();
        let atlas_img = egui::ColorImage::from_rgba_unmultiplied(
            [atlas.rgba.width() as usize, atlas.rgba.height() as usize],
            atlas.rgba.as_raw(),
        );
        let atlas_egui_tex =
            egui_ctx.load_texture("terrain_atlas", atlas_img, egui::TextureOptions::NEAREST);

        let egui_state = egui_winit::State::new(
            egui_ctx,
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            None,
        );
        let egui_renderer = egui_wgpu::Renderer::new(
            &device,
            surface_format,
            egui_wgpu::RendererOptions::default(),
        );

        if let Some(world_path) = self.initial_world.take() {
            self.editor.open_world(&world_path, &mut renderer);
        }

        window.request_redraw();
        self.window = Some(window);
        self.gpu = Some(GpuState {
            surface,
            device,
            queue,
            surface_config,
            surface_supports_copy_src,
            renderer,
            egui_renderer,
            egui_state,
            atlas_egui_tex,
        });

        let queued = std::mem::take(&mut self.pending_external_raw);
        for raw in queued {
            self.handle_external_open_raw(raw);
        }
    }

    fn sync_external_ipc(&mut self) {
        if self.editor.config.external_open_enabled {
            if self.ipc_server.is_none() {
                let proxy = self.event_proxy.clone();
                match ExternalIpcServer::start(move |raw| {
                    let _ = proxy.send_event(UserEvent::ExternalOpen(raw));
                }) {
                    Ok(srv) => self.ipc_server = Some(srv),
                    Err(e) => tracing::warn!("Failed to start external API IPC server: {e}"),
                }
            }
        } else if self.ipc_server.is_some() {
            self.ipc_server = None;
        }
    }

    fn handle_external_open_raw(&mut self, raw: String) {
        if self.gpu.is_none() {
            self.pending_external_raw.push(raw);
            return;
        }
        if let Some(win) = &self.window {
            win.focus_window();
            win.request_redraw();
        }
        if !self.editor.config.external_open_enabled {
            self.editor.set_toast(
                "Blocked external open request (enable in Settings > External API)",
            );
            return;
        }
        if self.editor.jobs.is_busy() {
            self.editor
                .set_toast("Ignored external open request while an operation is running.");
            return;
        }
        let req = match parse_external_request(&raw) {
            Ok(r) => r,
            Err(e) => {
                self.editor
                    .set_toast(format!("Rejected external open request: {e}"));
                return;
            }
        };
        let has_unsaved = self
            .editor
            .world
            .as_ref()
            .is_some_and(|w| w.has_unsaved_changes());
        if self.editor.config.external_open_confirm == ExternalOpenConfirm::AlwaysAsk
            || has_unsaved
        {
            self.editor.pending_external_open = Some(PendingExternalOpen {
                request: req,
                remember_auto_open: false,
            });
        } else if let Some(gpu) = &mut self.gpu {
            self.editor.execute_external_open(&req, &mut gpu.renderer);
            self.sync_native_menu();
        }
    }

    fn sync_native_menu(&mut self) {
        let Some(menu) = &self.native_menu else {
            return;
        };
        let state = MenuSyncState::from_editor(&self.editor);
        if self.last_menu_sync == Some(state) {
            return;
        }
        self.last_menu_sync = Some(state);
        menu.sync_state(&state);
    }

    fn request_quit(&mut self, event_loop: &ActiveEventLoop) {
        if self
            .editor
            .world
            .as_ref()
            .is_some_and(|w| w.has_unsaved_changes())
        {
            self.editor.confirm_quit_open = true;
        } else {
            event_loop.exit();
        }
    }

    fn is_texture_pack_drop_active(&self) -> bool {
        self.editor.settings_open && self.editor.settings_tab == SettingsTab::Textures
    }

    fn handle_dropped_path(&mut self, path: PathBuf) {
        if self.is_texture_pack_drop_active() {
            self.editor.load_resource_pack_from_drop(path);
            self.sync_native_menu();
            return;
        }
        if self.editor.jobs.is_busy() {
            self.editor
                .set_toast("Wait for current operation to finish before opening a world.");
        } else if let Some(gpu) = &mut self.gpu {
            let drop_to_compare = self.editor.world.is_some()
                && self.editor.active_tool == ToolId::Compare
                && self.editor.should_show_left_panel();
            if drop_to_compare {
                self.editor.open_compare_world(&path, &mut gpu.renderer);
            } else {
                self.editor.open_world(&path, &mut gpu.renderer);
                self.sync_native_menu();
            }
        } else {
            self.initial_world = Some(path);
        }
    }

    fn handle_menu_command(&mut self, cmd: MenuCommand, event_loop: &ActiveEventLoop) {
        if cmd == MenuCommand::Quit {
            self.request_quit(event_loop);
            return;
        }
        let Some(gpu) = &mut self.gpu else {
            return;
        };
        match cmd {
            MenuCommand::OpenWorld => {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    self.editor.open_world(&dir, &mut gpu.renderer);
                }
            }
            MenuCommand::OpenLevelDat => {
                if let Some(file) = rfd::FileDialog::new()
                    .add_filter("level.dat", &["dat"])
                    .pick_file()
                {
                    self.editor.open_world(&file, &mut gpu.renderer);
                }
            }
            MenuCommand::CreateNewWorld => {
                self.editor.create_world = Some(CreateWorldDraft::default());
            }
            MenuCommand::SaveWorld => {
                self.editor.save_world_async();
            }
            MenuCommand::WorldInfo => {
                if let Some(w) = &self.editor.world {
                    self.editor.world_info = Some(WorldInfoDraft::from_world(w));
                }
            }
            MenuCommand::CloseWorld => {
                self.editor.close_world(&mut gpu.renderer);
            }
            MenuCommand::Quit => unreachable!(),
            MenuCommand::Undo => self.editor.undo(&mut gpu.renderer),
            MenuCommand::Redo => self.editor.redo(&mut gpu.renderer),
            MenuCommand::Copy => self.editor.copy_selection(),
            MenuCommand::Cut => self.editor.cut_selection(&mut gpu.renderer),
            MenuCommand::Paste => self.editor.paste_from_clipboard(),
            MenuCommand::DeleteBlocks => self.editor.delete_selected_blocks(&mut gpu.renderer),
            MenuCommand::Deselect => {
                self.editor.selection.clear();
            }
            MenuCommand::Toggle2DView => {
                self.editor.camera.mode = match self.editor.camera.mode {
                    ViewMode::Perspective3D => ViewMode::Chunk2D,
                    ViewMode::Chunk2D => ViewMode::Perspective3D,
                };
            }
            MenuCommand::ToggleFastLeaves => {
                self.editor.config.fast_leaves = !self.editor.config.fast_leaves;
                self.editor.config.save();
                self.editor.invalidate_all_meshes(&mut gpu.renderer);
            }
            MenuCommand::ToggleClearGlass => {
                self.editor.config.clear_glass = !self.editor.config.clear_glass;
                self.editor.config.save();
                self.editor.request_atlas_reload();
            }
            MenuCommand::ToggleOldTextures => {
                let next = !self.editor.effective_use_old_textures();
                self.editor.config.auto_old_textures = false;
                self.editor.set_use_old_textures(next);
            }
            MenuCommand::ToggleRoughGraphics => {
                self.editor.config.rough_graphics = !self.editor.config.rough_graphics;
                self.editor.config.save();
                self.editor.invalidate_all_meshes(&mut gpu.renderer);
            }
            MenuCommand::ToggleHiddenOres => {
                self.editor.config.show_hidden_ores = !self.editor.config.show_hidden_ores;
                self.editor.config.save();
                self.editor.invalidate_all_meshes(&mut gpu.renderer);
            }
            MenuCommand::ToggleBarriers => {
                self.editor.config.show_barriers = !self.editor.config.show_barriers;
                mcedit_core::set_hide_barriers(!self.editor.config.show_barriers);
                self.editor.config.save();
                self.editor.invalidate_all_meshes(&mut gpu.renderer);
                let state = if self.editor.config.show_barriers {
                    "Shown"
                } else {
                    "Hidden"
                };
                self.editor.set_toast(format!("Barrier blocks: {state}"));
            }
            MenuCommand::ToggleEntities => {
                self.editor.config.show_entities = !self.editor.config.show_entities;
                self.editor.config.save();
            }
            MenuCommand::ToggleBlockEntities => {
                self.editor.config.show_block_entities = !self.editor.config.show_block_entities;
                self.editor.config.save();
            }
            MenuCommand::ToggleSignText => {
                self.editor.config.show_sign_text = !self.editor.config.show_sign_text;
                self.editor.config.save();
            }
            MenuCommand::ToggleSignCommands => {
                self.editor.config.show_sign_commands = !self.editor.config.show_sign_commands;
                self.editor.config.save();
            }
            MenuCommand::ToggleEntityLabels => {
                self.editor.config.show_entity_labels = !self.editor.config.show_entity_labels;
                self.editor.config.save();
            }
            MenuCommand::ToggleBlockHud => {
                self.editor.config.show_block_hud = !self.editor.config.show_block_hud;
                self.editor.config.save();
            }
            MenuCommand::ToggleChunkBorders => {
                self.editor.config.show_chunk_borders = !self.editor.config.show_chunk_borders;
                self.editor.config.save();
            }
            MenuCommand::ToggleFloorGrid => {
                self.editor.config.show_floor_grid = !self.editor.config.show_floor_grid;
                self.editor.mark_chunk_grid_dirty();
                self.editor.config.save();
            }
            MenuCommand::ToggleBlackSkybox => {
                self.editor.config.black_skybox = !self.editor.config.black_skybox;
                self.editor.config.save();
            }
            MenuCommand::ToggleResourcePack => {
                self.editor.toggle_resource_pack_enabled();
            }
            MenuCommand::LoadResourcePack => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Resource Pack", &["zip"])
                    .pick_file()
                {
                    self.editor.load_resource_pack_from_drop(path);
                }
            }
            MenuCommand::ResetDefaultTextures => {
                self.editor.config.resource_pack_path = None;
                self.editor.config.resource_pack_enabled = true;
                self.editor.config.save();
                self.editor.request_atlas_reload();
            }
            MenuCommand::OpenSettings => {
                self.editor.settings_open = true;
            }
            MenuCommand::TogglePerfOverlay => {
                self.editor.show_profiler_overlay = !self.editor.show_profiler_overlay;
            }
            MenuCommand::ToggleTrace => self.editor.toggle_trace(),
        }
        self.sync_native_menu();
    }

    fn set_mouse_look(&mut self, active: bool) {
        self.right_mouse_down = active;
        if let Some(win) = &self.window
            && self.editor.camera.mode == ViewMode::Perspective3D
        {
            if active {
                let _ = win
                    .set_cursor_grab(CursorGrabMode::Locked)
                    .or_else(|_| win.set_cursor_grab(CursorGrabMode::Confined));
                win.set_cursor_visible(false);
            } else {
                let _ = win.set_cursor_grab(CursorGrabMode::None);
                win.set_cursor_visible(true);
            }
        }
    }

    fn handle_shortcut(&mut self, code: KeyCode, event_loop: &ActiveEventLoop) -> bool {
        if self.gpu.is_none() {
            return false;
        }
        let mods = self.modifiers;

        // Configurable editing & global shortcuts mapped onto MenuCommand
        let cmd = mods.control_key() || mods.super_key();
        if cmd && mods.shift_key() && code == KeyCode::KeyZ {
            self.handle_menu_command(MenuCommand::Redo, event_loop);
            return true;
        }
        const SHORTCUT_MENU_MAP: [(KeyAction, MenuCommand); 10] = [
            (KeyAction::Undo, MenuCommand::Undo),
            (KeyAction::Redo, MenuCommand::Redo),
            (KeyAction::Save, MenuCommand::SaveWorld),
            (KeyAction::Copy, MenuCommand::Copy),
            (KeyAction::Cut, MenuCommand::Cut),
            (KeyAction::Paste, MenuCommand::Paste),
            (KeyAction::Deselect, MenuCommand::Deselect),
            (KeyAction::ToggleViewMode, MenuCommand::Toggle2DView),
            (KeyAction::ToggleBarriers, MenuCommand::ToggleBarriers),
            (KeyAction::ToggleResourcePack, MenuCommand::ToggleResourcePack),
        ];
        for (action, menu_cmd) in SHORTCUT_MENU_MAP {
            if action_matches(&self.editor.config, action, code, mods) {
                self.handle_menu_command(menu_cmd, event_loop);
                return true;
            }
        }

        if self.editor.world.is_some()
            && !self.editor.jobs.is_busy()
            && self.editor.folder_world_nav.is_some()
        {
            if action_matches(
                &self.editor.config,
                KeyAction::PrevWorldInFolder,
                code,
                mods,
            ) {
                if let Some(gpu) = &mut self.gpu {
                    self.editor.step_folder_world(-1, &mut gpu.renderer);
                }
                return true;
            }
            if action_matches(
                &self.editor.config,
                KeyAction::NextWorldInFolder,
                code,
                mods,
            ) {
                if let Some(gpu) = &mut self.gpu {
                    self.editor.step_folder_world(1, &mut gpu.renderer);
                }
                return true;
            }
        }

        if self.editor.active_tool == ToolId::Select
            && (action_matches(&self.editor.config, KeyAction::Delete, code, mods)
                || (self.editor.config.binding_for(KeyAction::Delete) == "Delete"
                    && code == KeyCode::Backspace
                    && mods.is_empty()))
        {
            self.handle_menu_command(MenuCommand::DeleteBlocks, event_loop);
            return true;
        }

        if action_matches(&self.editor.config, KeyAction::RotateCW, code, mods) {
            match self.editor.active_tool {
                ToolId::Clone => {
                    clone::apply_transform(&mut self.editor, TransformOp::RotateCW);
                    return true;
                }
                ToolId::Fill => {
                    fill::apply_transform(&mut self.editor, TransformOp::RotateCW);
                    return true;
                }
                _ => {}
            }
        }
        if action_matches(&self.editor.config, KeyAction::Roll, code, mods) {
            match self.editor.active_tool {
                ToolId::Clone => {
                    clone::apply_transform(&mut self.editor, TransformOp::Roll);
                    return true;
                }
                ToolId::Fill => {
                    fill::apply_transform(&mut self.editor, TransformOp::Roll);
                    return true;
                }
                _ => {}
            }
        }
        if action_matches(&self.editor.config, KeyAction::FlipX, code, mods) {
            match self.editor.active_tool {
                ToolId::Clone => {
                    clone::apply_transform(&mut self.editor, TransformOp::FlipX);
                    return true;
                }
                ToolId::Fill => {
                    fill::apply_transform(&mut self.editor, TransformOp::FlipY);
                    return true;
                }
                _ => {}
            }
        }
        if action_matches(&self.editor.config, KeyAction::MirrorZ, code, mods)
            && self.editor.active_tool == ToolId::Clone
        {
            clone::apply_transform(&mut self.editor, TransformOp::FlipZ);
            return true;
        }

        match code {
            KeyCode::F3 => {
                self.handle_menu_command(MenuCommand::TogglePerfOverlay, event_loop);
                true
            }
            KeyCode::F4 => {
                self.handle_menu_command(MenuCommand::ToggleTrace, event_loop);
                true
            }
            KeyCode::F11 => {
                if let Some(win) = &self.window {
                    if win.fullscreen().is_some() {
                        win.set_fullscreen(None);
                    } else {
                        win.set_fullscreen(Some(Fullscreen::Borderless(None)));
                    }
                }
                true
            }
            KeyCode::BracketLeft => {
                self.editor.adjust_camera_speed(0.8);
                true
            }
            KeyCode::BracketRight => {
                self.editor.adjust_camera_speed(1.25);
                true
            }
            KeyCode::Digit1 => {
                self.editor.switch_tool(ToolId::Select);
                true
            }
            KeyCode::Digit2 => {
                self.editor.switch_tool(ToolId::Brush);
                true
            }
            KeyCode::Digit3 => {
                self.editor.switch_tool(ToolId::Clone);
                true
            }
            KeyCode::Digit4 => {
                self.editor.switch_tool(ToolId::Fill);
                true
            }
            KeyCode::Digit5 => {
                self.editor.switch_tool(ToolId::Filter);
                true
            }
            KeyCode::Digit6 => {
                self.editor.switch_tool(ToolId::Import);
                true
            }
            KeyCode::Digit7 => {
                self.editor.switch_tool(ToolId::Player);
                true
            }
            KeyCode::Digit8 => {
                self.editor.switch_tool(ToolId::Spawn);
                true
            }
            KeyCode::Digit9 => {
                self.editor.switch_tool(ToolId::Chunk);
                true
            }
            KeyCode::Digit0 => {
                self.editor.switch_tool(ToolId::NbtExplorer);
                true
            }
            KeyCode::KeyT => {
                self.editor.switch_tool(ToolId::Teleport);
                true
            }
            KeyCode::KeyC => {
                self.editor.switch_tool(ToolId::Compare);
                true
            }
            KeyCode::Enter => {
                if self.editor.active_tool == ToolId::Clone
                    && let Some(gpu) = &mut self.gpu
                {
                    clone::commit_clone(&mut self.editor, &mut gpu.renderer);
                    return true;
                }
                false
            }
            KeyCode::Escape => {
                if self.editor.pending_external_open.is_some() {
                    self.editor.pending_external_open = None;
                } else if self.editor.invalid_world_prompt.is_some() {
                    self.editor.invalid_world_prompt = None;
                } else if self.editor.file_menu_open {
                    self.editor.file_menu_open = false;
                    if self.editor.config.file_menu_escape_behavior
                        == FileMenuEscapeBehavior::CloseWorld
                        && self.editor.world.is_some()
                        && let Some(gpu) = &mut self.gpu
                    {
                        self.editor.close_world(&mut gpu.renderer);
                    }
                } else if self.editor.settings_open {
                    self.editor.settings_open = false;
                    self.editor.rebinding_action = None;
                } else if self.editor.selection.box_.is_some()
                    || self.editor.selection.corner_a.is_some()
                    || self.editor.selection.click_selecting
                {
                    self.editor.selection.clear();
                    self.editor.left_panel_open = false;
                } else if self.editor.active_tool != ToolId::Select {
                    if self.editor.active_tool == ToolId::Compare
                        && let Some(gpu) = &mut self.gpu
                    {
                        self.editor.close_compare_world(&mut gpu.renderer);
                    }
                    self.editor.active_tool = ToolId::Select;
                    self.editor.left_panel_open = false;
                    self.editor.preview_dirty = true;
                } else if self.editor.left_panel_open {
                    self.editor.left_panel_open = false;
                } else {
                    self.editor.file_menu_open = true;
                }
                true
            }
            _ => false,
        }
    }

    fn handle_viewport_left_down(&mut self) {
        let Some(gpu) = &mut self.gpu else {
            return;
        };
        if self.editor.world.is_none() || self.editor.jobs.is_busy() {
            return;
        }
        let vp_size = Vec2::new(
            gpu.surface_config.width as f32,
            gpu.surface_config.height as f32,
        );
        let (ray_origin, ray_dir) = self.editor.camera.screen_ray(self.cursor_pos, vp_size);
        let hit_pos = self.editor.hover_hit.map(|h| h.block_pos);

        match self.editor.active_tool {
            ToolId::Select => {
                // Always run selection click even with no block under cursor (supports
                // grabbing selection walls from any distance and selecting in midair!)
                select::handle_left_click(&mut self.editor, ray_origin, ray_dir);
            }
            ToolId::Brush => {
                self.editor.brush.is_painting = true;
                let center = self.editor.brush_target_pos();
                brush::handle_paint_at(&mut self.editor, center, false, &mut gpu.renderer);
            }
            ToolId::Clone => {
                if let Some(bp) = hit_pos {
                    clone::handle_left_click(&mut self.editor, bp);
                }
            }
            ToolId::Chunk => {
                if let Some(bp) = hit_pos {
                    chunk::handle_left_click(&mut self.editor, bp, self.modifiers.shift_key());
                }
            }
            ToolId::Player => {
                if let Some(bp) = hit_pos {
                    player::handle_player_move_click(&mut self.editor, bp);
                }
            }
            ToolId::Spawn => {
                if let Some(bp) = hit_pos {
                    player::handle_spawn_move_click(&mut self.editor, bp);
                }
            }
            ToolId::Teleport => {
                let bp = hit_pos
                    .unwrap_or_else(|| self.editor.selection_target_pos(ray_origin, ray_dir));
                teleport::handle_left_click(&mut self.editor, bp);
            }
            _ => {}
        }
    }

    fn render_frame(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32();
        self.last_frame = now;
        if !self.editor.config.vsync && self.editor.config.max_fps > 0 {
            let frame_dur = Duration::from_secs_f64(1.0 / self.editor.config.max_fps as f64);
            let next = self.next_frame_at + frame_dur;
            self.next_frame_at = if next <= now { now + frame_dur } else { next };
        } else {
            self.next_frame_at = now;
        }
        if dt > 0.0001 {
            self.fps_ema = self.fps_ema * 0.9 + (1.0 / dt).min(10_000.0) * 0.1;
        }

        if self.editor.should_exit {
            event_loop.exit();
            return;
        }

        self.editor.camera.base_speed = self.editor.config.camera_speed;
        self.sync_external_ipc();
        self.editor.poll_asset_task();
        self.editor.poll_uuid_resolver();

        // Reload resource pack / clear-glass / barrier style / Mojang assets atlas if requested
        if self.editor.pending_atlas_reload
            && let Some(gpu) = &mut self.gpu
        {
            self.editor.pending_atlas_reload = false;
            let atlas = self.editor.load_active_atlas();
            gpu.renderer.update_atlas(&gpu.device, &gpu.queue, &atlas);
            self.editor.invalidate_all_meshes(&mut gpu.renderer);
            let atlas_img = egui::ColorImage::from_rgba_unmultiplied(
                [atlas.rgba.width() as usize, atlas.rgba.height() as usize],
                atlas.rgba.as_raw(),
            );
            gpu.atlas_egui_tex
                .set(atlas_img, egui::TextureOptions::NEAREST);
        }

        // Poll background jobs & chunk meshing
        let Some(gpu) = &mut self.gpu else {
            return;
        };
        self.editor.poll_background_jobs(&mut gpu.renderer);

        let want_vsync = self.editor.config.vsync;
        if self.applied_vsync != want_vsync {
            gpu.surface_config.present_mode = if want_vsync {
                wgpu::PresentMode::AutoVsync
            } else {
                wgpu::PresentMode::AutoNoVsync
            };
            gpu.surface.configure(&gpu.device, &gpu.surface_config);
            self.applied_vsync = want_vsync;
        }

        // Update camera movement when egui doesn't own keyboard focus
        let egui_wants_kb = gpu.egui_state.egui_ctx().egui_wants_keyboard_input();
        if self.editor.world.is_some()
            && !egui_wants_kb
            && !self.editor.jobs.is_busy()
            && !self.editor.show_asset_setup
            && self.editor.rebinding_action.is_none()
        {
            let cfg = &self.editor.config;
            let cam_in = CameraInputs {
                forward: is_action_held(cfg, &self.held_keys, KeyAction::MoveForward)
                    || self.held_keys.contains(&KeyCode::ArrowUp),
                backward: is_action_held(cfg, &self.held_keys, KeyAction::MoveBackward)
                    || self.held_keys.contains(&KeyCode::ArrowDown),
                left: is_action_held(cfg, &self.held_keys, KeyAction::MoveLeft)
                    || self.held_keys.contains(&KeyCode::ArrowLeft),
                right: is_action_held(cfg, &self.held_keys, KeyAction::MoveRight)
                    || self.held_keys.contains(&KeyCode::ArrowRight),
                up: is_action_held(cfg, &self.held_keys, KeyAction::MoveUp),
                down: is_action_held(cfg, &self.held_keys, KeyAction::MoveDown)
                    || (cfg.binding_for(KeyAction::MoveDown) == "LShift"
                        && self.held_keys.contains(&KeyCode::ShiftRight)),
                sprint: is_action_held(cfg, &self.held_keys, KeyAction::Sprint),
                brake: false,
            };
            self.editor.camera.update(dt, &cam_in);
        }

        // Non-blocking multi-tier raycast (LOD 0 + distant 3D LOD + unlimited Y=0 floor)
        let t_ray = Instant::now();
        let vp_size = Vec2::new(
            gpu.surface_config.width as f32,
            gpu.surface_config.height as f32,
        );
        let max_ray_dist =
            ((self.editor.config.view_distance.clamp(2, 1024) * 16).max(2048)) as f32;
        let egui_wants_ptr = gpu.egui_state.egui_ctx().is_pointer_over_egui();
        if !egui_wants_ptr && !self.right_mouse_down {
            let (origin, dir) = self.editor.camera.screen_ray(self.cursor_pos, vp_size);
            self.editor.cursor_ray = Some((origin, dir));
            self.editor.hover_hit = self.editor.raycast_cursor(origin, dir, max_ray_dist);
        } else if self.right_mouse_down {
            let (origin, dir) = (self.editor.camera.pos, self.editor.camera.forward_vec());
            self.editor.cursor_ray = Some((origin, dir));
            self.editor.hover_hit = self.editor.raycast_cursor(origin, dir, max_ray_dist);
        } else {
            self.editor.cursor_ray = None;
        }

        let raycast_dur = t_ray.elapsed();
        mcedit_core::profiler::record(mcedit_core::profiler::Stage::FrameRaycast, raycast_dur);

        // Handle active left drag for Select / Brush
        if self.left_mouse_down && !egui_wants_ptr && !self.right_mouse_down {
            if self.editor.active_tool == ToolId::Select {
                if let Some((origin, dir)) = self.editor.cursor_ray {
                    select::handle_left_drag(&mut self.editor, origin, dir);
                }
            } else if self.editor.active_tool == ToolId::Brush && self.editor.brush.is_painting {
                let center = self.editor.brush_target_pos();
                brush::handle_paint_at(&mut self.editor, center, true, &mut gpu.renderer);
            }
        }

        let t_pump = Instant::now();
        self.editor.pump_chunk_meshing(&gpu.device, &mut gpu.renderer);
        let pump_dur = t_pump.elapsed();
        mcedit_core::profiler::record(mcedit_core::profiler::Stage::FramePump, pump_dur);
        self.editor.ensure_nearby_separate_entities();
        self.editor.build_overlays(&mut self.overlays);
        let [ar, ag, ab] = self.editor.config.accent_color;
        gpu.renderer.set_selection_highlight(
            self.editor.active_selection_highlight_bounds(),
            [ar as f32 / 255.0, ag as f32 / 255.0, ab as f32 / 255.0],
            0.22,
        );
        let egui_ctx = gpu.egui_state.egui_ctx();
        let obfuscate_tick = (egui_ctx.input(|i| i.time) * 14.0) as u64;
        if self.labels_cache.sync_sign_text_mesh(
            &self.editor,
            &mut gpu.renderer,
            &gpu.device,
            &gpu.queue,
            obfuscate_tick,
        ) {
            egui_ctx.request_repaint_after(Duration::from_millis(75));
        }

        let Some(win) = &self.window else {
            return;
        };
        let t_acq = Instant::now();
        let output = match gpu.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                gpu.surface.configure(&gpu.device, &gpu.surface_config);
                win.request_redraw();
                return;
            }
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded
            | wgpu::CurrentSurfaceTexture::Validation => {
                win.request_redraw();
                return;
            }
        };
        let acquire_dur = t_acq.elapsed();
        let target_view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("mcedit_frame"),
            });

        // 1. Render 3D world + LODs + cached static grid + dynamic overlays (no distance fog)
        let t_render = Instant::now();
        let sky = self.editor.sky_color();
        gpu.renderer.render(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            &target_view,
            &self.editor.camera,
            (gpu.surface_config.width, gpu.surface_config.height),
            sky,
            &self.overlays,
        );

        let render_dur = t_render.elapsed();
        mcedit_core::profiler::record(mcedit_core::profiler::Stage::FrameRender, render_dur);

        // 2. Build egui UI
        let t_egui = Instant::now();
        let raw_input = gpu.egui_state.take_egui_input(win);
        let atlas_tex_id = gpu.atlas_egui_tex.id();
        let fps = self.fps_ema;
        let mut left_panel_rect: Option<egui::Rect> = None;
        let mut pending_menu_cmd: Option<MenuCommand> = None;
        let mut full_output = gpu.egui_state.egui_ctx().run_ui(raw_input, |ui| {
            let ctx = ui.ctx().clone();
            settings_dialog::apply_accent_visuals(&ctx, self.editor.config.accent_color);
            self.labels_cache
                .draw(&ctx, &self.editor, vp_size, atlas_tex_id);
            if let Some(cmd) = top_bar::draw(ui, &mut self.editor, &mut gpu.renderer) {
                pending_menu_cmd = Some(cmd);
            }
            toolbar::draw(ui, &mut self.editor);
            status_bar::draw(ui, &self.editor, &gpu.renderer, &mut self.labels_cache, fps);
            clipboard_panel::draw(ui, &mut self.editor);
            welcome::draw(ui, &mut self.editor, &mut gpu.renderer);
            left_panel_rect = left_panel::draw(ui, &mut self.editor, &mut gpu.renderer);

            let viewport_rect = ui.available_rect_before_wrap();
            waila_hud::draw(&ctx, &self.editor, viewport_rect, atlas_tex_id);

            block_picker::draw(&ctx, &mut self.editor, atlas_tex_id);
            world_info::draw(&ctx, &mut self.editor, &mut gpu.renderer);
            player_properties::draw(&ctx, &mut self.editor);
            create_world::draw(&ctx, &mut self.editor, &mut gpu.renderer);
            settings_dialog::draw(&ctx, &mut self.editor, &mut gpu.renderer);
            if let Some(cmd) = modals::draw_file_menu_modal(&ctx, &mut self.editor) {
                pending_menu_cmd = Some(cmd);
            }
            modals::draw_analysis_modal(&ctx, &mut self.editor);
            modals::draw_job_modal(&ctx, &mut self.editor);
            modals::draw_quit_modal(&ctx, &mut self.editor);
            modals::draw_invalid_world_modal(&ctx, &mut self.editor, &mut gpu.renderer);
            modals::draw_external_open_modal(&ctx, &mut self.editor, &mut gpu.renderer);
            setup_screen::draw(&ctx, &mut self.editor);
            profiler_overlay::draw(&ctx, &mut self.editor, &gpu.renderer);
            #[cfg(target_os = "linux")]
            let wayland_hover = self.wayland_hovering;
            #[cfg(not(target_os = "linux"))]
            let wayland_hover = false;
            if self.hovered_drop_file.is_some() || wayland_hover {
                let drop_to_textures = self.editor.settings_open
                    && self.editor.settings_tab == SettingsTab::Textures;
                let default_label = if drop_to_textures {
                    "texture pack"
                } else {
                    "world"
                };
                let label = self
                    .hovered_drop_file
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or(default_label);
                let drop_to_compare = !drop_to_textures
                    && self.editor.world.is_some()
                    && self.editor.active_tool == ToolId::Compare
                    && self.editor.should_show_left_panel();
                let banner_text = if drop_to_textures {
                    format!("Drop to load Texture Pack: {label}")
                } else if drop_to_compare {
                    format!("Drop to compare (World B): {label}")
                } else {
                    format!("Drop to open: {label}")
                };
                let [ar, ag, ab] = self.editor.config.accent_color;
                let border_color = if drop_to_textures {
                    egui::Color32::from_rgb(ar, ag, ab)
                } else if drop_to_compare {
                    egui::Color32::from_rgb(80, 185, 255)
                } else {
                    egui::Color32::from_rgb(90, 175, 255)
                };
                egui::Area::new(egui::Id::unique("file_drop_overlay"))
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .order(egui::Order::Foreground)
                    .interactable(false)
                    .show(&ctx, |ui| {
                        egui::Frame::NONE
                            .fill(egui::Color32::from_rgba_unmultiplied(18, 22, 30, 225))
                            .stroke(egui::Stroke::new(2.0, border_color))
                            .corner_radius(8.0)
                            .inner_margin(egui::Margin::symmetric(28, 18))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(banner_text)
                                        .size(20.0)
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                );
                            });
                    });
            }
        });
        let egui_dur = t_egui.elapsed();
        mcedit_core::profiler::record(mcedit_core::profiler::Stage::FrameEgui, egui_dur);

        // 2b. Apply real-time frosted-glass backdrop blur behind the left panel before rendering egui
        let t_blur = Instant::now();
        if self.editor.config.left_panel_style == PanelBackgroundStyle::BlurredGlass
            && gpu.surface_supports_copy_src
            && let Some(rect) = left_panel_rect
        {
            let ppp = full_output.pixels_per_point;
            let x0 = (rect.min.x * ppp).floor().max(0.0) as u32;
            let y0 = (rect.min.y * ppp).floor().max(0.0) as u32;
            let x1 = (rect.max.x * ppp).ceil().max(x0 as f32) as u32;
            let y1 = (rect.max.y * ppp).ceil().max(y0 as f32) as u32;
            gpu.renderer.apply_panel_backdrop_blur(
                &mut encoder,
                &output.texture,
                &target_view,
                [x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0)],
            );
        }

        let blur_dur = t_blur.elapsed();
        mcedit_core::profiler::record(mcedit_core::profiler::Stage::FrameBlur, blur_dur);

        gpu.egui_state
            .handle_platform_output(win, full_output.platform_output);

        let tris = gpu
            .egui_state
            .egui_ctx()
            .tessellate(full_output.shapes, full_output.pixels_per_point);

        for (id, deltas) in full_output.textures_delta.set.drain() {
            for delta in deltas {
                gpu.egui_renderer
                    .update_texture(&gpu.device, &gpu.queue, id, &delta);
            }
        }

        let screen_desc = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [gpu.surface_config.width, gpu.surface_config.height],
            pixels_per_point: full_output.pixels_per_point,
        };
        let egui_cmd_bufs = gpu.egui_renderer.update_buffers(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            &tris,
            &screen_desc,
        );

        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("egui_render_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            gpu.egui_renderer
                .render(&mut pass.forget_lifetime(), &tris, &screen_desc);
        }

        let t_present = Instant::now();
        gpu.queue
            .submit(egui_cmd_bufs.into_iter().chain(std::iter::once(encoder.finish())));
        if self.editor.config.vsync {
            win.pre_present_notify();
        }
        gpu.queue.present(output);
        let present_dur = acquire_dur + t_present.elapsed();
        {
            use mcedit_core::profiler::{self, Counter, FrameSample, Stage};
            profiler::record(Stage::FramePresent, present_dur);
            let ms = |d: Duration| d.as_secs_f32() * 1000.0;
            profiler::push_frame(FrameSample {
                total_ms: dt * 1000.0,
                pump_ms: ms(pump_dur),
                raycast_ms: ms(raycast_dur),
                render_ms: ms(render_dur),
                blur_ms: ms(blur_dur),
                egui_ms: ms(egui_dur),
                present_ms: ms(present_dur),
                draw_calls: profiler::take(Counter::DrawCalls) as u32,
                triangles: profiler::take(Counter::Triangles),
            });
        }

        for id in full_output.textures_delta.free.drain() {
            gpu.egui_renderer.free_texture(&id);
        }

        self.frame_count += 1;
        if self.frame_count <= 3 {
            tracing::info!(
                "Rendered frame {}: {}x{} egui_tris={} ppp={}",
                self.frame_count,
                gpu.surface_config.width,
                gpu.surface_config.height,
                tris.len(),
                full_output.pixels_per_point
            );
        }

        if let Some(cmd) = pending_menu_cmd {
            self.handle_menu_command(cmd, event_loop);
        } else {
            self.sync_native_menu();
        }
    }
}

impl ApplicationHandler<UserEvent> for McEditApp {
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(target_os = "linux")]
        if let Some(dnd) = &self.wayland_dnd {
            dnd.dispatch_pending();
        }
        if let Some(win) = &self.window {
            let max_fps = if self.editor.config.vsync {
                0
            } else {
                self.editor.config.max_fps
            };
            if max_fps == 0 {
                event_loop.set_control_flow(ControlFlow::Poll);
                win.request_redraw();
            } else {
                let frame_dur = Duration::from_secs_f64(1.0 / max_fps as f64);
                let target = self.next_frame_at.min(self.last_frame + frame_dur);
                if Instant::now() >= target {
                    event_loop.set_control_flow(ControlFlow::Poll);
                    win.request_redraw();
                } else {
                    event_loop.set_control_flow(ControlFlow::WaitUntil(target));
                }
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        let _ = event_loop;
        match event {
            UserEvent::ExternalOpen(raw) => {
                self.handle_external_open_raw(raw);
            }
            #[cfg(target_os = "macos")]
            UserEvent::Menu(menu_ev) => {
                if let Some(cmd) = MenuCommand::from_id(menu_ev.id.as_ref()) {
                    self.handle_menu_command(cmd, event_loop);
                }
            }
            #[cfg(target_os = "linux")]
            UserEvent::WaylandHover(hovering) => {
                self.wayland_hovering = hovering;
            }
            #[cfg(target_os = "linux")]
            UserEvent::WaylandDrop { path, offer_ptr } => {
                self.wayland_hovering = false;
                if let Some(dnd) = &self.wayland_dnd {
                    dnd.finish_offer(offer_ptr);
                }
                if let Some(p) = path {
                    self.handle_dropped_path(p);
                }
            }
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.native_menu.is_none() {
            self.native_menu = NativeMenuBar::init(
                &self.editor.config,
                self.editor.camera.mode == ViewMode::Chunk2D,
            );
        }
        if self.window.is_none() {
            let default_size = event_loop
                .primary_monitor()
                .or_else(|| event_loop.available_monitors().next())
                .map(|m| m.size())
                .unwrap_or(PhysicalSize::new(1360, 820));
            let attrs = Window::default_attributes()
                .with_title("MCEdit")
                .with_window_icon(load_window_icon())
                .with_inner_size(default_size)
                .with_min_inner_size(PhysicalSize::new(960, 620))
                .with_maximized(true);
            let win = Arc::new(
                event_loop
                    .create_window(attrs)
                    .expect("create main window"),
            );
            win.set_maximized(true);
            #[cfg(target_os = "linux")]
            {
                self.wayland_dnd =
                    crate::wayland_dnd::WaylandDnd::attach(&win, self.event_proxy.clone());
            }
            self.init_gpu(win);
            self.sync_native_menu();
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event
            && self.right_mouse_down
        {
            if self.editor.camera.mode == ViewMode::Perspective3D {
                self.editor.camera.apply_mouse_delta(
                    dx as f32,
                    dy as f32,
                    self.editor.config.mouse_sensitivity,
                );
            } else {
                self.editor.camera.pan_2d(dx as f32, dy as f32);
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        if let WindowEvent::ModifiersChanged(mods) = &event {
            self.modifiers = mods.state();
        }

        // Intercept physical keys while capturing a keybind in Settings -> Keybindings
        if let Some(target_act) = self.editor.rebinding_action
            && let WindowEvent::KeyboardInput { event: key_ev, .. } = &event
        {
            if let PhysicalKey::Code(code) = key_ev.physical_key {
                match key_ev.state {
                    ElementState::Pressed => {
                        if code == KeyCode::Escape {
                            self.editor.rebinding_action = None;
                            self.pending_mod_rebind = None;
                        } else if is_modifier_key(code) {
                            if target_act.is_single_key() {
                                if let Some(name) = keycode_to_name(code) {
                                    self.editor
                                        .config
                                        .keybinds
                                        .insert(target_act, name.to_string());
                                    self.editor.config.save();
                                    self.editor.rebinding_action = None;
                                    self.pending_mod_rebind = None;
                                }
                            } else {
                                self.pending_mod_rebind = Some(code);
                            }
                        } else if let Some(formatted) =
                            format_captured_keybind(target_act, code, self.modifiers)
                        {
                            self.editor.config.keybinds.insert(target_act, formatted);
                            self.editor.config.save();
                            self.editor.rebinding_action = None;
                            self.pending_mod_rebind = None;
                        }
                    }
                    ElementState::Released => {
                        if self.pending_mod_rebind == Some(code) {
                            if let Some(name) = keycode_to_name(code) {
                                self.editor
                                    .config
                                    .keybinds
                                    .insert(target_act, name.to_string());
                                self.editor.config.save();
                            }
                            self.editor.rebinding_action = None;
                            self.pending_mod_rebind = None;
                        }
                    }
                }
            }
            return;
        } else if self.editor.rebinding_action.is_none() {
            self.pending_mod_rebind = None;
        }

        if let Some(gpu) = &mut self.gpu
            && let Some(win) = &self.window
        {
            let resp = gpu.egui_state.on_window_event(win, &event);
            if resp.consumed
                && !matches!(
                    event,
                    WindowEvent::RedrawRequested
                        | WindowEvent::Resized(_)
                        | WindowEvent::DroppedFile(_)
                        | WindowEvent::HoveredFile(_)
                        | WindowEvent::HoveredFileCancelled
                )
            {
                return;
            }
        }

        match event {
            WindowEvent::HoveredFile(path) => {
                self.hovered_drop_file = Some(path);
            }
            WindowEvent::HoveredFileCancelled => {
                self.hovered_drop_file = None;
            }
            WindowEvent::DroppedFile(path) => {
                self.hovered_drop_file = None;
                self.handle_dropped_path(path);
            }
            WindowEvent::CloseRequested => {
                self.request_quit(event_loop);
            }
            WindowEvent::Resized(new_size) => {
                if let Some(gpu) = &mut self.gpu
                    && new_size.width > 0
                    && new_size.height > 0
                {
                    gpu.surface_config.width = new_size.width;
                    gpu.surface_config.height = new_size.height;
                    gpu.surface.configure(&gpu.device, &gpu.surface_config);
                    gpu.renderer
                        .resize(&gpu.device, new_size.width, new_size.height);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_pos = Vec2::new(position.x as f32, position.y as f32);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let scroll_y = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => (p.y as f32) / 20.0,
                };
                if scroll_y.abs() < 1e-4 {
                    return;
                }
                if self.editor.camera.mode == ViewMode::Chunk2D {
                    if let Some(gpu) = &self.gpu {
                        let vp = Vec2::new(
                            gpu.surface_config.width as f32,
                            gpu.surface_config.height as f32,
                        );
                        self.editor.camera.zoom_2d(scroll_y, self.cursor_pos, vp);
                    }
                } else if self.right_mouse_down || self.editor.active_tool != ToolId::Brush {
                    let factor = if scroll_y > 0.0 { 1.15 } else { 1.0 / 1.15 };
                    self.editor.adjust_camera_speed(factor);
                } else {
                    self.editor.tool_reach = (self.editor.tool_reach + scroll_y).clamp(2.0, 64.0);
                    self.editor.preview_dirty = true;
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let over_ui = self
                    .gpu
                    .as_ref()
                    .is_some_and(|g| g.egui_state.egui_ctx().is_pointer_over_egui());
                match button {
                    MouseButton::Right => {
                        if state == ElementState::Pressed && !over_ui && self.editor.world.is_some()
                        {
                            self.set_mouse_look(true);
                        } else if state == ElementState::Released {
                            self.set_mouse_look(false);
                        }
                    }
                    MouseButton::Left => {
                        if state == ElementState::Pressed && !over_ui {
                            self.left_mouse_down = true;
                            self.handle_viewport_left_down();
                        } else if state == ElementState::Released {
                            self.left_mouse_down = false;
                            select::handle_left_release(&mut self.editor);
                            brush::end_stroke(&mut self.editor);
                        }
                    }
                    MouseButton::Middle => {
                        if state == ElementState::Pressed
                            && !over_ui
                            && let Some(hit) = self.editor.hover_hit
                            && let Some(w) = &mut self.editor.world
                        {
                            let dim = w.active_dim;
                            let id = w.get_block(dim, hit.block_pos);
                            let st = w.registry.read().get_state(id).clone();
                            match self.editor.active_tool {
                                ToolId::Fill => self.editor.fill.fill_block = st,
                                ToolId::Brush => {
                                    let bid = self
                                        .editor
                                        .brush
                                        .selected_mode_id(&self.editor.plugins)
                                        .to_string();
                                    if let Some(map) = self.editor.brush.params_by_id.get_mut(&bid)
                                    {
                                        map.insert(
                                            "block".into(),
                                            mcedit_plugins::ParamValue::Block {
                                                state: st,
                                                match_base_only: false,
                                            },
                                        );
                                        self.editor.preview_dirty = true;
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    let egui_kb = self
                        .gpu
                        .as_ref()
                        .is_some_and(|g| g.egui_state.egui_ctx().egui_wants_keyboard_input());
                    match event.state {
                        ElementState::Pressed => {
                            if !egui_kb && !self.handle_shortcut(code, event_loop) {
                                self.held_keys.insert(code);
                            }
                        }
                        ElementState::Released => {
                            self.held_keys.remove(&code);
                        }
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                self.render_frame(event_loop);
            }
            _ => {}
        }
    }
}

fn load_window_icon() -> Option<winit::window::Icon> {
    const ICON_PNG: &[u8] = include_bytes!("../../../assets/mcedit_icon.png");
    let img = image::load_from_memory(ICON_PNG).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    winit::window::Icon::from_rgba(img.into_raw(), w, h).ok()
}
