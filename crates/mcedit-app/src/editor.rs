use crate::config::{AppConfig, InvalidWorldBehavior};
use crate::external_api::{ExternalOpenKind, ExternalOpenRequest};
use crate::jobs::{JobManager, JobOutcome};
use crate::streaming::{ChunkStreamer, StreamContext};
use crate::tools::ToolId;
use crate::tools::brush::BrushToolState;
use crate::tools::chunk::ChunkToolState;
use crate::tools::clone::CloneToolState;
use crate::tools::compare::{CompareToolState, CompareWorld};
use crate::tools::fill::FillToolState;
use crate::tools::filter::FilterToolState;
use crate::tools::nbt_explorer::NbtExplorerState;
use crate::tools::player::PlayerToolState;
use crate::tools::select::SelectionState;
use crate::tools::teleport::TeleportToolState;
use crate::ui::block_picker::BlockPickerModal;
use crate::ui::create_world::CreateWorldDraft;
use crate::ui::player_properties::PlayerPropertiesDraft;
use crate::ui::settings_dialog::SettingsTab;
use crate::ui::setup_screen::{AssetDownloadTask, AssetTaskOutcome};
use crate::ui::world_info::WorldInfoDraft;
use crate::uuid_resolver::UuidNameResolver;
use ahash::{AHashMap, AHashSet};
use glam::{IVec3, Vec3};
use mcedit_core::{
    AnalysisResult, BlockRegistry, BlockStateId, BoundingBox, Chunk, ChunkPos, DiffKind,
    DimensionId, EditTransaction, Face, LightingEngine, SchematicVolume, World, analyze_box,
    classify_block_diff, copy_from_format_in_box, extract_volume, read_nbt_pos3,
};
use mcedit_formats::FormatRegistry;
use mcedit_plugins::PluginRegistry;
use mcedit_render::{
    CameraController, InstalledMcAssets, LodColorTable, OverlayMeshBuilder, RaycastHit,
    TextureAtlas, ViewMode, WorldRenderer, clear_mc_assets_cache, default_mc_assets_dir,
    mesh_volume_preview, raycast_or_air, raycast_world_with_lod,
};
use parking_lot::RwLock;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

pub struct ClipboardEntry {
    pub label: String,
    pub volume: SchematicVolume,
}

#[derive(Debug, Clone)]
pub struct BrowserEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_world: bool,
}

/// Active folder-browsing playlist when the current world was opened from a folder.
#[derive(Debug, Clone)]
pub struct FolderWorldNav {
    pub folder_name: String,
    pub worlds: Vec<PathBuf>,
    pub current_index: usize,
}

impl FolderWorldNav {
    pub fn display_prefix(&self) -> String {
        format!(
            "({}/{})  {}/",
            self.current_index + 1,
            self.worlds.len(),
            self.folder_name
        )
    }

    pub fn stepped_index(&self, delta: isize) -> Option<usize> {
        let len = self.worlds.len();
        if len <= 1 {
            return None;
        }
        Some((self.current_index as isize + delta).rem_euclid(len as isize) as usize)
    }
}

pub struct AnalysisModal {
    pub result: AnalysisResult,
    pub box_: BoundingBox,
}

pub struct InvalidWorldPrompt {
    pub attempted_path: PathBuf,
    pub browse_dir: PathBuf,
    pub error: String,
}

pub struct PendingExternalOpen {
    pub request: ExternalOpenRequest,
    pub remember_auto_open: bool,
}

pub struct EditorState {
    pub config: AppConfig,
    pub registry: Arc<RwLock<BlockRegistry>>,
    pub lod_colors: Arc<LodColorTable>,
    pub plugins: PluginRegistry,
    pub world: Option<World>,
    pub camera: CameraController,
    pub active_tool: ToolId,
    pub left_panel_open: bool,

    pub selection: SelectionState,
    pub selected_chunks: AHashSet<ChunkPos>,
    pub copy_stack: Vec<ClipboardEntry>,

    pub fill: FillToolState,
    pub clone: CloneToolState,
    pub brush: BrushToolState,
    pub filter: FilterToolState,
    pub chunk: ChunkToolState,
    pub nbt: NbtExplorerState,
    pub player: PlayerToolState,
    pub teleport: TeleportToolState,
    pub compare: CompareToolState,

    pub hover_hit: Option<RaycastHit>,
    pub cursor_ray: Option<(Vec3, Vec3)>,
    pub tool_reach: f32,

    pub jobs: JobManager,
    pub block_picker: Option<BlockPickerModal>,
    pub world_info: Option<WorldInfoDraft>,
    pub player_props: Option<PlayerPropertiesDraft>,
    pub create_world: Option<CreateWorldDraft>,
    pub uuid_resolver: UuidNameResolver,
    pub analysis_modal: Option<AnalysisModal>,
    pub file_menu_open: bool,
    pub show_profiler_overlay: bool,
    pub settings_open: bool,
    pub settings_tab: SettingsTab,
    pub rebinding_action: Option<crate::config::KeyAction>,
    pub confirm_quit_open: bool,
    pub invalid_world_prompt: Option<InvalidWorldPrompt>,
    pub pending_external_open: Option<PendingExternalOpen>,
    pub external_api_status: Option<String>,
    pub should_exit: bool,

    pub status_toast: Option<(String, Instant)>,
    pub pending_atlas_reload: bool,
    pub mc_assets: InstalledMcAssets,
    pub show_asset_setup: bool,
    pub setup_also_old_1122: bool,
    pub asset_task: Option<AssetDownloadTask>,
    pub latest_remote_version: Option<String>,
    pub asset_error: Option<String>,
    pub atlas_generation: u64,
    pub loaded_old_textures: bool,
    pub preview_dirty: bool,

    streamer: ChunkStreamer,
    last_dim: Option<DimensionId>,
    /// True once at least one world has been loaded during this app session (in-memory only,
    /// never persisted across app relaunches).
    has_loaded_world_in_session: bool,

    // Main-menu & Compare folder browser state
    pub browser_dir: PathBuf,
    pub browser_dir_is_world: bool,
    pub browser_entries: Vec<BrowserEntry>,
    pub browser_dirty: bool,
    /// Present when the open world was opened from a folder, enabling quick prev/next switching.
    pub folder_world_nav: Option<FolderWorldNav>,

    // Lazy cache of 1.17+ separate `entities/r.<x>.<z>.mca` entity lists for nearby chunks
    separate_entities_cache: AHashMap<(DimensionId, ChunkPos), Vec<mcedit_nbt::NbtCompound>>,
}

impl EditorState {
    pub fn new(config: AppConfig) -> Self {
        mcedit_core::set_hide_barriers(!config.show_barriers);
        let assets_dir = default_mc_assets_dir();
        let mc_assets = InstalledMcAssets::load(&assets_dir);
        let show_asset_setup = !mc_assets.has_modern(&assets_dir) && !config.skipped_asset_setup;
        let registry = Arc::new(RwLock::new(BlockRegistry::with_pre113_defaults()));
        let init_old = !config.auto_old_textures && config.use_old_textures;
        let init_pack = config
            .resource_pack_enabled
            .then_some(config.resource_pack_path.as_deref())
            .flatten();
        let lod_colors = {
            let mut reg = registry.write();
            let atlas = TextureAtlas::load_from_default_cache(
                &mut reg,
                init_old,
                init_pack,
                config.clear_glass,
                config.barrier_glass_style,
            );
            Arc::new(atlas.build_lod_colors(&reg))
        };
        let browser_dir = config.resolve_browser_dir();
        let browser_dir_is_world = browser_dir.join("level.dat").is_file();
        let plugins = PluginRegistry::with_stock_plugins();
        let brush = BrushToolState::new(&plugins);
        let filter = FilterToolState::new(&plugins);
        let camera = CameraController {
            fov_deg: config.fov_deg,
            fly_mode: config.fly_mode,
            autobrake: config.autobrake,
            base_speed: config.camera_speed,
            ..Default::default()
        };

        Self {
            config,
            registry,
            lod_colors,
            plugins,
            world: None,
            camera,
            active_tool: ToolId::Select,
            left_panel_open: false,
            selection: SelectionState::default(),
            selected_chunks: AHashSet::new(),
            copy_stack: Vec::new(),
            fill: FillToolState::default(),
            clone: CloneToolState::default(),
            brush,
            filter,
            chunk: ChunkToolState::default(),
            nbt: NbtExplorerState::default(),
            player: PlayerToolState::default(),
            teleport: TeleportToolState::default(),
            compare: CompareToolState::default(),
            hover_hit: None,
            cursor_ray: None,
            tool_reach: 8.0,
            jobs: JobManager::default(),
            block_picker: None,
            world_info: None,
            player_props: None,
            create_world: None,
            uuid_resolver: UuidNameResolver::load(),
            analysis_modal: None,
            file_menu_open: false,
            show_profiler_overlay: false,
            settings_open: false,
            settings_tab: SettingsTab::Graphics,
            rebinding_action: None,
            confirm_quit_open: false,
            invalid_world_prompt: None,
            pending_external_open: None,
            external_api_status: None,
            should_exit: false,
            status_toast: None,
            // Startup GPU init already loads the active atlas directly; don't reload on Frame 1.
            pending_atlas_reload: false,
            mc_assets,
            show_asset_setup,
            setup_also_old_1122: false,
            asset_task: None,
            latest_remote_version: None,
            asset_error: None,
            atlas_generation: 0,
            loaded_old_textures: init_old,
            preview_dirty: true,
            streamer: ChunkStreamer::new(),
            last_dim: None,
            has_loaded_world_in_session: false,
            browser_dir,
            browser_dir_is_world,
            browser_entries: Vec::new(),
            browser_dirty: true,
            folder_world_nav: None,
            separate_entities_cache: AHashMap::new(),
        }
    }

    #[inline]
    pub fn camera_chunk_pos(&self) -> ChunkPos {
        ChunkPos::new(
            (self.camera.pos.x / 16.0).floor() as i32,
            (self.camera.pos.z / 16.0).floor() as i32,
        )
    }

    #[inline]
    pub fn mark_chunk_grid_dirty(&mut self) {
        self.streamer.chunk_grid_dirty = true;
    }

    #[inline]
    pub fn world_gen(&self) -> u64 {
        self.streamer.world_gen()
    }

    #[inline]
    pub fn chunk_dirty_rev(&self) -> u64 {
        self.streamer.chunk_dirty_rev
    }

    /// Returns a human-readable activity string when background chunk/LOD meshing,
    /// spiral scanning, or render-distance grid rebuilding is active.
    pub fn streaming_status(&self) -> Option<String> {
        self.world.as_ref()?;
        self.streamer
            .streaming_status(self.camera.mode, self.config.detail_distance)
    }

    pub fn set_toast(&mut self, msg: impl Into<String>) {
        self.status_toast = Some((msg.into(), Instant::now()));
    }

    /// Returns whether 1.12.2 Old Textures should currently be active:
    /// when `auto_old_textures` is enabled, automatically uses 1.12.2 textures for pre-1.13
    /// (`<= 1.12.2`, `DataVersion < 1451` or missing) worlds and modern textures for `>= 1.13` worlds.
    pub fn effective_use_old_textures(&self) -> bool {
        if self.config.auto_old_textures {
            self.world
                .as_ref()
                .is_some_and(|w| w.metadata.data_version.is_none_or(|dv| dv < 1451))
        } else {
            self.config.use_old_textures
        }
    }

    /// Returns the active custom resource pack path if one is configured AND enabled.
    pub fn effective_resource_pack(&self) -> Option<&Path> {
        if self.config.resource_pack_enabled {
            self.config.resource_pack_path.as_deref()
        } else {
            None
        }
    }

    pub fn request_atlas_reload(&mut self) {
        self.pending_atlas_reload = true;
    }

    /// Loads the active `TextureAtlas` from the shared Mojang assets cache + optional custom pack,
    /// updating `BlockRegistry` dynamic tiles in-place and refreshing `lod_colors`.
    pub fn load_active_atlas(&mut self) -> TextureAtlas {
        let use_old = self.effective_use_old_textures();
        let pack_path = self.effective_resource_pack().map(Path::to_path_buf);
        let mut reg = self.registry.write();
        let atlas = TextureAtlas::load_from_default_cache(
            &mut reg,
            use_old,
            pack_path.as_deref(),
            self.config.clear_glass,
            self.config.barrier_glass_style,
        );
        self.lod_colors = Arc::new(atlas.build_lod_colors(&reg));
        self.loaded_old_textures = use_old;
        self.atlas_generation = self.atlas_generation.wrapping_add(1);
        atlas
    }

    /// Toggles automatic Old Textures selection based on the loaded world's Minecraft version.
    pub fn set_auto_old_textures(&mut self, enable: bool) {
        self.config.auto_old_textures = enable;
        self.config.save();
        if enable {
            let dir = default_mc_assets_dir();
            if self.mc_assets.has_modern(&dir)
                && !self.mc_assets.has_old(&dir)
                && self.asset_task.is_none()
            {
                self.asset_error = None;
                self.asset_task = Some(AssetDownloadTask::spawn_download_old_1122(false));
                self.set_toast("Downloading Old Textures (1.12.2) for Auto mode...");
                return;
            }
        }
        if self.effective_use_old_textures() != self.loaded_old_textures {
            self.pending_atlas_reload = true;
        }
    }

    /// Synchronizes the loaded texture atlas when opening or closing a world under Auto Old Textures.
    pub fn sync_auto_old_textures_for_world(&mut self) {
        if !self.config.auto_old_textures {
            return;
        }
        let want_old = self.effective_use_old_textures();
        if want_old {
            let dir = default_mc_assets_dir();
            if self.mc_assets.has_modern(&dir)
                && !self.mc_assets.has_old(&dir)
                && self.asset_task.is_none()
            {
                self.asset_error = None;
                self.asset_task = Some(AssetDownloadTask::spawn_download_old_1122(false));
                self.set_toast("Auto Old Textures: downloading 1.12.2 assets...");
                return;
            }
        }
        if want_old != self.loaded_old_textures {
            self.pending_atlas_reload = true;
        }
    }

    /// Toggles 1.12.2 Old Textures: hot-swaps immediately if already cached, or downloads 1.12.2 first.
    pub fn set_use_old_textures(&mut self, enable: bool) {
        if enable {
            let dir = default_mc_assets_dir();
            if !self.mc_assets.has_modern(&dir) {
                self.config.use_old_textures = true;
                self.config.save();
                if self.asset_task.is_none() {
                    self.asset_error = None;
                    self.asset_task = Some(AssetDownloadTask::spawn_download_modern(true));
                    self.set_toast("Downloading Minecraft & 1.12.2 Old Textures...");
                }
                return;
            }
            if !self.mc_assets.has_old(&dir) {
                if self.asset_task.is_none() {
                    self.asset_error = None;
                    self.asset_task = Some(AssetDownloadTask::spawn_download_old_1122(true));
                    self.set_toast("Downloading Old Textures (1.12.2)...");
                }
                return;
            }
        }
        self.config.use_old_textures = enable;
        self.config.save();
        self.pending_atlas_reload = true;
    }

    /// Loads a dragged-and-dropped `.zip` archive or folder as the active custom texture pack.
    pub fn load_resource_pack_from_drop(&mut self, path: PathBuf) {
        let is_zip = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
        if !path.is_dir() && !is_zip {
            self.set_toast("Drop a texture pack (.zip file or unpacked folder) to load it.");
            return;
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Texture Pack")
            .to_string();
        self.config.resource_pack_path = Some(path);
        self.config.resource_pack_enabled = true;
        self.config.save();
        self.pending_atlas_reload = true;
        self.set_toast(format!("Loaded texture pack: {name}"));
    }

    /// Toggles the configured custom texture pack on or off without removing its path.
    pub fn toggle_resource_pack_enabled(&mut self) {
        let Some(path) = &self.config.resource_pack_path else {
            self.set_toast("No texture pack loaded (configure one in Settings > Textures)");
            return;
        };
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Texture Pack")
            .to_string();
        self.config.resource_pack_enabled = !self.config.resource_pack_enabled;
        self.config.save();
        self.pending_atlas_reload = true;
        if self.config.resource_pack_enabled {
            self.set_toast(format!("Texture pack enabled: {name}"));
        } else {
            self.set_toast(format!("Texture pack disabled: {name}"));
        }
    }

    /// Deletes cached Mojang asset archives and resets the atlas back to offline fallback colors.
    pub fn clear_cached_mc_assets(&mut self) {
        let dir = default_mc_assets_dir();
        match clear_mc_assets_cache(&dir) {
            Ok(()) => {
                self.mc_assets = InstalledMcAssets::default();
                self.latest_remote_version = None;
                self.asset_error = None;
                self.pending_atlas_reload = true;
                self.set_toast("Cleared cached Minecraft textures (using offline fallback)");
            }
            Err(e) => {
                self.asset_error = Some(e);
            }
        }
    }

    /// Polls any active background Mojang asset download or update check.
    pub fn poll_asset_task(&mut self) {
        let outcome = match &self.asset_task {
            Some(t) => t.take_result(),
            None => None,
        };
        let Some(res) = outcome else {
            return;
        };
        self.asset_task = None;
        match res {
            Ok(AssetTaskOutcome::Installed {
                installed,
                auto_enable_old,
            }) => {
                let ver = installed
                    .modern_version
                    .clone()
                    .unwrap_or_else(|| "1.12.2".to_string());
                self.mc_assets = installed;
                self.asset_error = None;
                self.show_asset_setup = false;
                self.config.skipped_asset_setup = false;
                if auto_enable_old && !self.config.auto_old_textures {
                    self.config.use_old_textures = true;
                }
                self.config.save();
                self.pending_atlas_reload = true;
                if auto_enable_old {
                    self.set_toast("Installed & enabled Old Textures (1.12.2)!");
                } else {
                    self.set_toast(format!("Installed Minecraft {ver} textures!"));
                }
            }
            Ok(AssetTaskOutcome::UpdateCheck { latest_release }) => {
                self.asset_error = None;
                let up_to_date =
                    self.mc_assets.modern_version.as_deref() == Some(latest_release.as_str());
                self.latest_remote_version = Some(latest_release.clone());
                if up_to_date {
                    self.set_toast(format!("Textures are up to date (Minecraft {latest_release})"));
                } else {
                    self.set_toast(format!("Update available: Minecraft {latest_release}"));
                }
            }
            Err(e) => {
                if e == "Download cancelled" {
                    self.set_toast("Asset download cancelled");
                } else {
                    self.asset_error = Some(e.clone());
                    self.set_toast(format!("Asset download failed: {e}"));
                }
            }
        }
    }

    /// Starts a Chrome Trace / Perfetto recording, or stops it and saves it to the traces dir.
    pub fn toggle_trace(&mut self) {
        use mcedit_core::profiler;
        if profiler::trace_enabled() {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let path = AppConfig::traces_dir().join(format!("mcedit-trace-{secs}.json"));
            match profiler::trace_stop_and_write(&path) {
                Ok(n) => self.set_toast(format!("Saved trace ({n} events): {}", path.display())),
                Err(e) => self.set_toast(format!("Trace save failed: {e}")),
            }
        } else {
            profiler::trace_start();
            self.set_toast("Trace recording started (F4 to stop & save)");
        }
    }

    pub fn adjust_camera_speed(&mut self, factor: f32) {
        let next = (self.config.camera_speed * factor).clamp(2.0, 500.0);
        if (next - self.config.camera_speed).abs() > 0.05 {
            self.config.camera_speed = (next * 10.0).round() / 10.0;
            self.camera.base_speed = self.config.camera_speed;
            self.config.save();
            self.set_toast(format!("Flight speed: {:.0} blocks/s", self.config.camera_speed));
        }
    }

    /// Returns the active world's valid half-open block Y bounds `(min_y, max_y)`
    /// (e.g., `(0, 256)` for pre-1.18 worlds, `(-64, 320)` for 1.18+ worlds).
    #[inline]
    pub fn world_y_bounds(&self) -> (i32, i32) {
        self.world
            .as_ref()
            .map(|w| (w.min_y(), w.max_y()))
            .unwrap_or((0, 256))
    }

    /// Clamps an inclusive block coordinate's Y to `[min_y, max_y - 1]`.
    #[inline]
    pub fn clamp_block_pos_y(&self, mut pos: IVec3) -> IVec3 {
        let (min_y, max_y) = self.world_y_bounds();
        pos.y = pos.y.clamp(min_y, (max_y - 1).max(min_y));
        pos
    }

    /// Clamps a half-open selection `BoundingBox`'s vertical span `[min.y, max.y)` to `[min_y, max_y]`.
    #[inline]
    pub fn clamp_selection_box(&self, mut b: BoundingBox) -> BoundingBox {
        let (min_y, max_y) = self.world_y_bounds();
        b.min.y = b.min.y.clamp(min_y, (max_y - 1).max(min_y));
        b.max.y = b.max.y.clamp((b.min.y + 1).min(max_y), max_y);
        b.max = b.max.max(b.min + IVec3::ONE);
        b
    }

    /// Resolves a world block coordinate for the Selection tool from ANY distance:
    /// LOD 0 block -> distant LOD 1/2 3D voxel -> unlimited Y=0 floor -> midair ray fallback.
    pub fn selection_target_pos(&self, ray_origin: Vec3, ray_dir: Vec3) -> IVec3 {
        if let Some(hit) = self.hover_hit {
            return self.clamp_block_pos_y(hit.block_pos);
        }
        if let Some(world) = &self.world {
            let max_d = ((self.config.view_distance.clamp(2, 1024) * 16).max(2048)) as f32;
            let pos = raycast_or_air(
                world,
                world.active_dim,
                Some(&self.streamer.lod_raycast),
                ray_origin,
                ray_dir,
                max_d,
                32.0,
                self.camera.mode,
            )
            .block_pos;
            return self.clamp_block_pos_y(pos);
        }
        let dir = ray_dir.normalize_or(Vec3::NEG_Z);
        let p = ray_origin + dir * 32.0;
        self.clamp_block_pos_y(IVec3::new(
            p.x.floor() as i32,
            p.y.floor() as i32,
            p.z.floor() as i32,
        ))
    }

    /// Resolves the live opposite corner while drag-creating a selection box.
    /// Uses live terrain/LOD/Y=0 hit when available, or smoothly tracks on the horizontal
    /// plane `y = start.y` (or matching distance in open sky) so midair drags never jump.
    pub fn selection_drag_target_pos(&self, ray_origin: Vec3, ray_dir: Vec3, start: IVec3) -> IVec3 {
        if let Some(hit) = self.hover_hit {
            return self.clamp_block_pos_y(hit.block_pos);
        }
        let dir = ray_dir.normalize_or(Vec3::NEG_Z);
        let (min_y, max_y) = self.world_y_bounds();

        let plane_y = start.y as f32 + 0.5;
        if dir.y.abs() > 0.05 {
            let t = (plane_y - ray_origin.y) / dir.y;
            if t > 0.0 && t <= 1024.0 {
                let p = ray_origin + dir * t;
                return IVec3::new(
                    p.x.floor() as i32,
                    start.y.clamp(min_y, max_y - 1),
                    p.z.floor() as i32,
                );
            }
        }

        let anchor_dist = (start.as_vec3() + Vec3::splat(0.5) - ray_origin)
            .length()
            .clamp(8.0, 256.0);
        let p = ray_origin + dir * anchor_dist;
        IVec3::new(
            p.x.floor() as i32,
            (p.y.floor() as i32).clamp(min_y, max_y - 1),
            p.z.floor() as i32,
        )
    }

    pub fn set_browser_dir(&mut self, dir: PathBuf) {
        if dir.is_dir() {
            self.browser_dir = dir.clone();
            self.config.last_browser_dir = Some(dir);
            self.config.save();
            self.browser_dirty = true;
        }
    }

    pub fn refresh_browser_entries(&mut self) {
        if !self.browser_dir.is_dir() {
            self.browser_dir = self.config.resolve_browser_dir();
        }
        self.browser_dir_is_world = self.browser_dir.join("level.dat").is_file();
        let mut entries = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&self.browser_dir) {
            for item in rd.flatten() {
                let path = item.path();
                if !path.is_dir() {
                    continue;
                }
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if name.starts_with('.') {
                    continue;
                }
                let is_world = path.join("level.dat").is_file();
                entries.push(BrowserEntry {
                    name: name.to_string(),
                    path,
                    is_world,
                });
            }
        }
        entries.sort_by(|a, b| {
            b.is_world
                .cmp(&a.is_world)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        self.browser_entries = entries;
        self.browser_dirty = false;
    }

    pub fn open_folder_in_browser(&mut self, dir: PathBuf, renderer: &mut WorldRenderer) {
        if !dir.is_dir() {
            self.set_toast(format!("Folder does not exist: {}", dir.display()));
            return;
        }
        if self.world.is_some() {
            self.close_world(renderer);
        }
        self.set_browser_dir(dir.clone());
        self.set_toast(format!("Browsing folder: {}", dir.display()));
    }

    fn handle_invalid_world(&mut self, path: &Path, error: String, renderer: &mut WorldRenderer) {
        let browse_dir = if path.is_dir() {
            Some(path.to_path_buf())
        } else {
            path.parent().filter(|p| p.is_dir()).map(|p| p.to_path_buf())
        };

        match (self.config.invalid_world_behavior, browse_dir) {
            (InvalidWorldBehavior::OpenInBrowser, Some(dir)) => {
                self.open_folder_in_browser(dir, renderer);
            }
            (InvalidWorldBehavior::AskOpenInBrowser, Some(dir)) => {
                self.invalid_world_prompt = Some(InvalidWorldPrompt {
                    attempted_path: path.to_path_buf(),
                    browse_dir: dir,
                    error,
                });
            }
            _ => {
                self.set_toast(error);
            }
        }
    }

    pub fn open_world(&mut self, path: &Path, renderer: &mut WorldRenderer) {
        self.folder_world_nav = None;
        self.open_world_internal(path, renderer);
    }

    /// Executes an already-validated and user-approved external open or compare request.
    pub fn execute_external_open(
        &mut self,
        req: &ExternalOpenRequest,
        renderer: &mut WorldRenderer,
    ) {
        match &req.kind {
            ExternalOpenKind::OpenWorld { path } => {
                self.open_world(path, renderer);
            }
            ExternalOpenKind::CompareWorlds {
                world_a,
                world_b,
                offset,
            } => {
                self.open_world(world_a, renderer);
                if self.world.is_some() {
                    if let Some(off) = offset {
                        self.compare.config.block_offset = *off;
                    }
                    self.open_compare_world(world_b, renderer);
                    self.active_tool = ToolId::Compare;
                    self.left_panel_open = true;
                }
            }
        }
        if let Some(dim) = req.dimension
            && self
                .world
                .as_ref()
                .is_some_and(|w| w.dimensions.contains(&dim))
        {
            self.switch_dimension(dim, renderer);
        }
        if let Some(pos) = req.pos {
            self.teleport_camera_to(Vec3::from_array(pos));
        }
        if let Some(yaw) = req.yaw_deg {
            self.camera.yaw_deg = yaw;
        }
        if let Some(pitch) = req.pitch_deg {
            self.camera.pitch_deg = pitch;
        }
    }

    /// Opens a world that was selected from a browsed folder, enabling quick cycling across
    /// all worlds in that folder via `PrevWorldInFolder` / `NextWorldInFolder` keybinds.
    pub fn open_world_from_folder(
        &mut self,
        folder: &Path,
        worlds: Vec<PathBuf>,
        index: usize,
        renderer: &mut WorldRenderer,
    ) {
        let Some(target) = worlds.get(index).cloned() else {
            return;
        };
        let folder_name = folder
            .file_name()
            .map(|s| s.to_string_lossy().trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| folder.display().to_string());
        if self.open_world_internal(&target, renderer) {
            self.folder_world_nav = Some(FolderWorldNav {
                folder_name,
                worlds,
                current_index: index,
            });
        }
    }

    /// Cycles to the previous (`delta = -1`) or next (`delta = 1`) world in the active folder.
    pub fn step_folder_world(&mut self, delta: isize, renderer: &mut WorldRenderer) {
        let Some(nav) = self.folder_world_nav.clone() else {
            return;
        };
        let Some(next_idx) = nav.stepped_index(delta) else {
            self.set_toast(format!("Only 1 world in folder '{}'", nav.folder_name));
            return;
        };
        let target = nav.worlds[next_idx].clone();
        if self.open_world_internal(&target, renderer) {
            let label = target
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| target.display().to_string());
            let total = nav.worlds.len();
            self.folder_world_nav = Some(FolderWorldNav {
                current_index: next_idx,
                ..nav
            });
            self.set_toast(format!("[{}/{total}] {label}", next_idx + 1));
        }
    }

    fn open_world_internal(&mut self, path: &Path, renderer: &mut WorldRenderer) -> bool {
        let open_res = {
            let reg = self.registry.read();
            FormatRegistry::open_world(path, &reg)
        };
        match open_res {
            Ok(fmt) => match World::open(fmt, self.registry.clone(), self.config.undo_limit) {
                Ok(world) => {
                    let browse_parent = if path.is_file() {
                        path.parent().and_then(|p| p.parent())
                    } else {
                        path.parent()
                    };
                    if let Some(parent) = browse_parent
                        && parent.is_dir()
                    {
                        self.browser_dir = parent.to_path_buf();
                        self.config.last_browser_dir = Some(parent.to_path_buf());
                        self.browser_dirty = true;
                    }
                    self.install_world(world, Some(path.to_path_buf()), renderer);
                    true
                }
                Err(e) => {
                    self.handle_invalid_world(path, format!("Failed to load world: {e}"), renderer);
                    false
                }
            },
            Err(e) => {
                self.handle_invalid_world(path, format!("Unsupported world: {e}"), renderer);
                false
            }
        }
    }

    pub fn teleport_camera_to(&mut self, pos: Vec3) {
        self.camera.pos = pos;
        self.camera.velocity = Vec3::ZERO;
        self.streamer.on_camera_teleported();
    }

    fn apply_initial_camera_for_world(&mut self, world: &mut World) {
        let keep_pos = self.config.keep_position_on_reload && self.has_loaded_world_in_session;
        if keep_pos {
            self.camera.velocity = Vec3::ZERO;
            if let Some(prev_dim) = self.last_dim
                && world.known_chunks.contains_key(&prev_dim)
            {
                world.active_dim = prev_dim;
            }
            return;
        }

        if let Some(p) = world.players.first() {
            self.camera.pos = Vec3::new(p.pos.x as f32, p.pos.y as f32 + 2.0, p.pos.z as f32);
            self.camera.yaw_deg = -p.rotation[0] + 180.0;
            self.camera.pitch_deg = -p.rotation[1];
        } else {
            let sp = world.metadata.spawn_pos;
            self.camera.pos = Vec3::new(sp.x as f32 + 0.5, sp.y as f32 + 12.0, sp.z as f32 + 0.5);
        }

        // If the initial camera position is far outside any generated chunks in the active dimension,
        // snap to the generated chunk closest to the initial camera / spawn position!
        let active_dim = world.active_dim;
        if let Some(chunk_set) = world.known_chunks.get(&active_dim)
            && !chunk_set.is_empty()
        {
            let cam_cp = self.camera_chunk_pos();
            let vd = self.config.view_distance.clamp(16, 1024) as i64;
            let has_nearby = chunk_set.iter().any(|cp| {
                let dx = (cp.cx() - cam_cp.cx()).abs() as i64;
                let dz = (cp.cz() - cam_cp.cz()).abs() as i64;
                dx <= vd && dz <= vd
            });
            if !has_nearby
                && let Some(nearest) = chunk_set.iter().copied().min_by_key(|cp| {
                    let dx = (cp.cx() - cam_cp.cx()).abs() as i64;
                    let dz = (cp.cz() - cam_cp.cz()).abs() as i64;
                    dx * dx + dz * dz
                })
            {
                self.camera.pos = Vec3::new(
                    (nearest.cx() * 16 + 8) as f32,
                    self.camera.pos.y.max(80.0),
                    (nearest.cz() * 16 + 8) as f32,
                );
            }
        }
    }

    pub fn install_world(
        &mut self,
        mut world: World,
        recent_path: Option<PathBuf>,
        renderer: &mut WorldRenderer,
    ) {
        if let Some(p) = recent_path {
            self.config.push_recent_world(p);
        }
        self.apply_initial_camera_for_world(&mut world);

        self.teleport = TeleportToolState::default();
        self.selection = SelectionState::default();
        self.selected_chunks.clear();
        self.clone.active_volume = None;
        self.clone.placement_origin = None;
        self.world_info = None;
        self.player_props = None;
        self.analysis_modal = None;
        self.hover_hit = None;
        self.chunk.confirm_prune = false;
        self.nbt.reset_to_world(&world);
        self.last_dim = Some(world.active_dim);
        self.has_loaded_world_in_session = true;
        self.world = Some(world);
        self.sync_player_names_from_uuids();
        self.sync_auto_old_textures_for_world();
        self.invalidate_all_meshes(renderer);
        self.set_toast("World opened.");
    }

    /// Applies cached UUID→username mappings and, if enabled in Settings, spawns background
    /// Mojang API lookups for any uncached player UUIDs in the open world.
    pub fn sync_player_names_from_uuids(&mut self) {
        let Some(w) = &mut self.world else {
            return;
        };
        if self.config.resolve_player_names {
            self.uuid_resolver.resolve_players(&mut w.players);
        } else {
            // Still apply any names already cached locally (zero network calls)
            self.uuid_resolver.apply_cached_to_players(&mut w.players);
        }
    }

    pub fn poll_uuid_resolver(&mut self) {
        if let Some(w) = &mut self.world {
            self.uuid_resolver.poll_and_apply(&mut w.players);
        }
    }

    pub fn close_world(&mut self, renderer: &mut WorldRenderer) {
        self.world = None;
        self.folder_world_nav = None;
        self.compare.world_b = None;
        self.compare.last_error = None;
        self.selection = SelectionState::default();
        self.selected_chunks.clear();
        self.clone.active_volume = None;
        self.clone.placement_origin = None;
        self.nbt = NbtExplorerState::default();
        self.teleport = TeleportToolState::default();
        self.world_info = None;
        self.player_props = None;
        self.analysis_modal = None;
        self.hover_hit = None;
        self.chunk.confirm_prune = false;
        self.sync_auto_old_textures_for_world();
        self.invalidate_all_meshes(renderer);
    }

    pub fn open_compare_world(&mut self, path: &Path, renderer: &mut WorldRenderer) {
        match CompareWorld::open_readonly(path, &self.registry) {
            Ok(wb) => {
                let name = wb.display_name.clone();
                self.compare.world_b = Some(wb);
                self.compare.config.enabled = true;
                self.compare.last_error = None;
                self.sync_compare_uniform(renderer);
                self.invalidate_all_meshes(renderer);
                self.set_toast(format!("Comparing against: {name}"));
            }
            Err(e) => {
                self.compare.last_error = Some(format!("Failed to open World B: {e}"));
            }
        }
    }

    pub fn close_compare_world(&mut self, renderer: &mut WorldRenderer) {
        self.compare.world_b = None;
        self.compare.last_error = None;
        self.invalidate_all_meshes(renderer);
        self.set_toast("Closed comparison world.");
    }

    pub fn sync_compare_uniform(&self, renderer: &mut WorldRenderer) {
        renderer.diff_params = self.compare.config.shader_params();
    }

    /// Invalidates distant LOD 1/2/2D tiles only (preserving LOD 0 chunks), used when
    /// transparency sliders finish dragging so distant LOD colors match the updated sliders.
    pub fn invalidate_lod_meshes_only(&mut self, renderer: &mut WorldRenderer) {
        self.streamer.invalidate_lod_meshes_only(renderer);
    }

    /// Returns `(DiffKind, block_a, block_b)` at world coordinate `pos` using only in-memory
    /// cached chunks (zero disk I/O). Returns `None` if either chunk is still streaming.
    pub fn inspect_compare_block(
        &self,
        pos: IVec3,
    ) -> Option<(DiffKind, BlockStateId, BlockStateId)> {
        let world = self.world.as_ref()?;
        let wb = self.compare.world_b.as_ref()?;
        let dim = world.active_dim;
        let cp_a = ChunkPos::new(pos.x.div_euclid(16), pos.z.div_euclid(16));
        let lx = pos.x.rem_euclid(16) as usize;
        let lz = pos.z.rem_euclid(16) as usize;

        let id_a =
            if pos.y < world.min_y() || pos.y >= world.max_y() || !world.chunk_exists(dim, cp_a) {
                BlockStateId::AIR
            } else if let Some(c) = world.get_loaded_chunk(dim, cp_a) {
                c.get_block(lx, pos.y, lz)
            } else {
                let cache = self.streamer.mesh_chunk_cache.read();
                let c = cache.get(&(dim, cp_a))?;
                c.get_block(lx, pos.y, lz)
            };

        let off = self.compare.config.block_offset;
        let pos_b = IVec3::new(pos.x + off[0], pos.y + off[1], pos.z + off[2]);
        let id_b = wb.get_cached_block(dim, pos_b)?;

        let reg = self.registry.read();
        let kind = classify_block_diff(
            id_a,
            id_b,
            &reg,
            self.compare.config.ignore_properties,
            !self.config.show_barriers,
        );
        Some((kind, id_a, id_b))
    }

    /// Raycasts the active world (and cached World B chunks when Compare mode is active)
    /// so cursor hover works seamlessly on B-only ghost blocks as well as World A blocks.
    pub fn raycast_cursor(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<RaycastHit> {
        let world = self.world.as_ref()?;
        let dim = world.active_dim;
        if self.compare.is_active()
            && self.compare.config.view_mode == mcedit_core::CompareViewMode::OnlyWorldB
        {
            return self
                .compare
                .world_b
                .as_ref()
                .and_then(|wb| self.raycast_compare_world_b(wb, dim, origin, dir, max_dist));
        }
        let hit_a = raycast_world_with_lod(
            world,
            dim,
            Some(&self.streamer.lod_raycast),
            origin,
            dir,
            max_dist,
            self.camera.mode,
        );
        if !self.compare.is_active()
            || self.compare.config.view_mode == mcedit_core::CompareViewMode::OnlyWorldA
            || !self.compare.config.show_only_b
        {
            return hit_a;
        }
        let Some(wb) = &self.compare.world_b else {
            return hit_a;
        };
        let hit_b = self.raycast_compare_world_b(wb, dim, origin, dir, max_dist);
        match (hit_a, hit_b) {
            (Some(a), Some(b)) => Some(if b.distance < a.distance { b } else { a }),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }

    fn raycast_compare_world_b(
        &self,
        wb: &CompareWorld,
        dim: DimensionId,
        origin: Vec3,
        dir: Vec3,
        max_distance: f32,
    ) -> Option<RaycastHit> {
        if dir.length_squared() < 1e-10 {
            return None;
        }
        let dir = dir.normalize();
        let [off_x, off_y, off_z] = self.compare.config.block_offset;
        let min_y_b = wb.min_y;
        let max_y_b = wb.max_y;
        let min_y_a = min_y_b - off_y;
        let max_y_a = max_y_b - off_y;
        let cache = wb.chunk_cache.read();

        if self.camera.mode == ViewMode::Chunk2D {
            let wx = origin.x.floor() as i32;
            let wz = origin.z.floor() as i32;
            let wx_b = wx + off_x;
            let wz_b = wz + off_z;
            let cp_b = ChunkPos::new(wx_b.div_euclid(16), wz_b.div_euclid(16));
            if let Some(chunk) = cache.get(&(dim, cp_b)) {
                let lx = wx_b.rem_euclid(16) as usize;
                let lz = wz_b.rem_euclid(16) as usize;
                let h = chunk.heightmap[(lz << 4) | lx];
                for y_b in (min_y_b..=h.min(max_y_b - 1)).rev() {
                    if chunk.get_block(lx, y_b, lz) != BlockStateId::AIR {
                        let y_a = y_b - off_y;
                        let pos = IVec3::new(wx, y_a, wz);
                        return Some(RaycastHit {
                            block_pos: pos,
                            adjacent_pos: pos + IVec3::Y,
                            face: Face::Up,
                            distance: (origin.y - y_a as f32).abs(),
                        });
                    }
                }
            }
            return None;
        }

        let mut t = 0.0f32;
        if origin.y >= max_y_a as f32 {
            if dir.y >= -1e-6 {
                return None;
            }
            let dt = (max_y_a as f32 - 0.001 - origin.y) / dir.y;
            if dt > max_distance {
                return None;
            }
            t = dt.max(0.0);
        } else if origin.y < min_y_a as f32 {
            if dir.y <= 1e-6 {
                return None;
            }
            let dt = (min_y_a as f32 + 0.001 - origin.y) / dir.y;
            if dt > max_distance {
                return None;
            }
            t = dt.max(0.0);
        }

        let step_sign = IVec3::new(
            if dir.x >= 0.0 { 1 } else { -1 },
            if dir.y >= 0.0 { 1 } else { -1 },
            if dir.z >= 0.0 { 1 } else { -1 },
        );
        let inv_dir = Vec3::new(
            if dir.x.abs() > 1e-8 { 1.0 / dir.x } else { f32::INFINITY },
            if dir.y.abs() > 1e-8 { 1.0 / dir.y } else { f32::INFINITY },
            if dir.z.abs() > 1e-8 { 1.0 / dir.z } else { f32::INFINITY },
        );

        let step_box = |box_min: IVec3, size: IVec3| -> (f32, Face) {
            let bx = (box_min.x + if step_sign.x > 0 { size.x } else { 0 }) as f32;
            let by = (box_min.y + if step_sign.y > 0 { size.y } else { 0 }) as f32;
            let bz = (box_min.z + if step_sign.z > 0 { size.z } else { 0 }) as f32;
            let tx = if inv_dir.x.is_finite() { (bx - origin.x) * inv_dir.x } else { f32::INFINITY };
            let ty = if inv_dir.y.is_finite() { (by - origin.y) * inv_dir.y } else { f32::INFINITY };
            let tz = if inv_dir.z.is_finite() { (bz - origin.z) * inv_dir.z } else { f32::INFINITY };
            if tx <= ty && tx <= tz {
                (tx, if step_sign.x > 0 { Face::West } else { Face::East })
            } else if ty <= tz {
                (ty, if step_sign.y > 0 { Face::Down } else { Face::Up })
            } else {
                (tz, if step_sign.z > 0 { Face::North } else { Face::South })
            }
        };

        let mut hit_face = Face::Up;
        let mut cached_cp_b: Option<ChunkPos> = None;
        let mut cached_chunk: Option<&Chunk> = None;
        let mut cached_sy: Option<i32> = None;
        let mut cached_sec: Option<&mcedit_core::ChunkSection> = None;
        let max_steps = (max_distance.min(512.0) * 2.0) as usize;

        for _ in 0..max_steps {
            if t > max_distance {
                break;
            }
            let p = origin + dir * (t + 1e-4);
            let voxel = IVec3::new(
                p.x.floor() as i32,
                p.y.floor() as i32,
                p.z.floor() as i32,
            );
            if (voxel.y < min_y_a && step_sign.y < 0) || (voxel.y >= max_y_a && step_sign.y > 0) {
                break;
            }
            let bx = voxel.x + off_x;
            let by = voxel.y + off_y;
            let bz = voxel.z + off_z;
            let cp_b = ChunkPos::new(bx.div_euclid(16), bz.div_euclid(16));
            if cached_cp_b != Some(cp_b) {
                cached_cp_b = Some(cp_b);
                cached_chunk = cache.get(&(dim, cp_b)).map(Arc::as_ref);
                cached_sy = None;
                cached_sec = None;
            }

            let Some(chunk) = cached_chunk else {
                // Skip the entire unloaded 16x16 World B chunk column in one step
                let col_min_a = IVec3::new(cp_b.cx() * 16 - off_x, min_y_a, cp_b.cz() * 16 - off_z);
                let (next_t, next_face) =
                    step_box(col_min_a, IVec3::new(16, max_y_a - min_y_a, 16));
                t = next_t.max(t + 1e-3);
                hit_face = next_face;
                continue;
            };

            if by >= min_y_b && by < max_y_b {
                let sy = by.div_euclid(16);
                if cached_sy != Some(sy) {
                    cached_sy = Some(sy);
                    cached_sec = chunk.sections.get(&sy).filter(|s| !s.is_all_air());
                }
                if let Some(sec) = cached_sec {
                    let b = sec.get_block(
                        bx.rem_euclid(16) as usize,
                        by.rem_euclid(16) as usize,
                        bz.rem_euclid(16) as usize,
                    );
                    if b != BlockStateId::AIR {
                        return Some(RaycastHit {
                            block_pos: voxel,
                            adjacent_pos: voxel + hit_face.normal(),
                            face: hit_face,
                            distance: t,
                        });
                    }
                    let (next_t, next_face) = step_box(voxel, IVec3::ONE);
                    t = next_t.max(t + 1e-4);
                    hit_face = next_face;
                    continue;
                } else {
                    // Empty 16x16x16 air section: jump across the entire section cell at once
                    let sec_min_a = IVec3::new(
                        cp_b.cx() * 16 - off_x,
                        sy * 16 - off_y,
                        cp_b.cz() * 16 - off_z,
                    );
                    let (next_t, next_face) = step_box(sec_min_a, IVec3::splat(16));
                    t = next_t.max(t + 1e-4);
                    hit_face = next_face;
                    continue;
                }
            }

            let (next_t, next_face) = step_box(voxel, IVec3::ONE);
            t = next_t.max(t + 1e-4);
            hit_face = next_face;
        }
        None
    }

    pub fn copy_compare_b_to_a_in_selection(&mut self, renderer: &mut WorldRenderer) {
        let Some(box_) = self.selection.box_ else {
            return;
        };
        let Some(format_b) = self.compare.world_b.as_ref().map(|wb| wb.format.clone()) else {
            return;
        };
        let block_offset = self.compare.config.block_offset;
        let only_differing = self.compare.copy_only_differing;
        let ignore_properties = self.compare.config.ignore_properties;

        let Some(world) = &mut self.world else {
            return;
        };
        let dim = world.active_dim;
        let mut tx = EditTransaction::new("Copy from World B", dim, Some(box_));
        let copy_opts = mcedit_core::CopyFromFormatOptions {
            block_offset,
            only_differing,
            ignore_properties,
        };
        match copy_from_format_in_box(world, dim, format_b.as_ref(), box_, copy_opts, &mut tx) {
            Ok(changed) if changed > 0 => {
                tx.commit(world);
                self.invalidate_box(box_, renderer);
                self.set_toast(format!("Copied {changed} blocks from World B (Ctrl+Z to undo)."));
            }
            Ok(_) => {
                self.set_toast("No differing blocks found in selection.");
            }
            Err(err) => {
                self.set_toast(format!("Copy from World B failed: {err}"));
            }
        }
    }

    pub fn switch_dimension(&mut self, new_dim: DimensionId, renderer: &mut WorldRenderer) {
        let Some(world) = &mut self.world else {
            return;
        };
        let old_dim = world.active_dim;
        if old_dim == new_dim {
            return;
        }
        match (old_dim, new_dim) {
            (DimensionId::Overworld, DimensionId::Nether) => {
                self.camera.pos.x *= 0.125;
                self.camera.pos.z *= 0.125;
            }
            (DimensionId::Nether, DimensionId::Overworld) => {
                self.camera.pos.x *= 8.0;
                self.camera.pos.z *= 8.0;
            }
            (_, DimensionId::End) => {
                self.camera.pos = Vec3::new(0.0, 96.0, 0.0);
            }
            _ => {}
        }
        world.active_dim = new_dim;
        self.last_dim = Some(new_dim);
        self.invalidate_all_meshes(renderer);
        self.set_toast(format!("Switched to {}", new_dim.display_name()));
    }

    pub fn should_show_left_panel(&self) -> bool {
        self.left_panel_open
            || self.active_tool != ToolId::Select
            || self.selection.box_.is_some()
            || self.selection.corner_a.is_some()
            || self.selection.click_selecting
    }

    pub fn switch_tool(&mut self, tool: ToolId) {
        if tool == ToolId::Import {
            self.open_import_dialog();
            return;
        }
        self.active_tool = tool;
        self.left_panel_open = true;
        self.preview_dirty = true;
    }

    pub fn open_import_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("MCEdit Schematic", &["schematic"])
            .pick_file()
        {
            let res = {
                let mut reg = self.registry.write();
                FormatRegistry::open_schematic(&path, &mut reg)
            };
            match res {
                Ok(vol) => {
                    let label = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Imported")
                        .to_string();
                    self.push_clipboard(label, vol.clone());
                    self.clone.load_volume(
                        vol,
                        self.hover_hit
                            .map(|h| h.adjacent_pos)
                            .unwrap_or_else(|| self.camera.pos.as_ivec3()),
                    );
                    self.active_tool = ToolId::Clone;
                    self.preview_dirty = true;
                    self.set_toast("Schematic loaded into Clone placement.");
                }
                Err(e) => self.set_toast(format!("Import failed: {e}")),
            }
        }
    }

    pub fn push_clipboard(&mut self, label: String, volume: SchematicVolume) {
        self.copy_stack.insert(0, ClipboardEntry { label, volume });
        self.copy_stack.truncate(self.config.max_copies.max(1));
    }

    pub fn save_world_async(&mut self) {
        if self.jobs.is_busy() {
            return;
        }
        let Some(world) = self.world.take() else {
            return;
        };
        self.jobs.spawn_world_job("Saving World", world, move |mut w, prog| {
            prog.set(0, 2, "Relighting modified chunks...");
            relight_dirty_chunks(&mut w);
            prog.set(1, 2, "Writing region files and metadata...");
            let res = w.save_all().map_err(|e| e.to_string());
            JobOutcome::WorldSaved { world: w, result: res }
        });
    }

    pub fn undo(&mut self, renderer: &mut WorldRenderer) {
        let Some(world) = &mut self.world else {
            return;
        };
        if let Some(action) = world.undo() {
            self.invalidate_undo_action(&action, renderer);
            self.set_toast(format!("Undid: {}", action.label));
        }
    }

    pub fn redo(&mut self, renderer: &mut WorldRenderer) {
        let Some(world) = &mut self.world else {
            return;
        };
        if let Some(action) = world.redo() {
            self.invalidate_undo_action(&action, renderer);
            self.set_toast(format!("Redid: {}", action.label));
        }
    }

    fn invalidate_undo_action(
        &mut self,
        action: &mcedit_core::UndoAction,
        renderer: &mut WorldRenderer,
    ) {
        if let Some(b) = action.dirty_box {
            self.invalidate_box(b, renderer);
        } else if let Some((dim, chunks)) = &action.dirty_chunks
            && self.world.as_ref().is_some_and(|w| w.active_dim == *dim)
        {
            if chunks.len() > 256 {
                self.invalidate_all_meshes(renderer);
            } else {
                self.invalidate_chunks_with_neighbors(chunks, renderer);
            }
        }
    }

    pub fn copy_selection(&mut self) {
        let Some(box_) = self.selection.box_ else {
            return;
        };
        let Some(world) = &mut self.world else {
            return;
        };
        let dim = world.active_dim;
        let vol = extract_volume(world, dim, box_);
        let sz = vol.size;
        self.push_clipboard(format!("Copy {}x{}x{}", sz.x, sz.y, sz.z), vol);
        self.set_toast("Copied selection to clipboard.");
    }

    pub fn cut_selection(&mut self, renderer: &mut WorldRenderer) {
        let Some(box_) = self.selection.box_ else {
            return;
        };
        let Some(world) = &mut self.world else {
            return;
        };
        let dim = world.active_dim;
        let vol = extract_volume(world, dim, box_);
        let sz = vol.size;
        let mut tx = EditTransaction::new("Cut Selection", dim, Some(box_));
        mcedit_core::fill_blocks(
            world,
            dim,
            box_,
            mcedit_core::BlockStateId::AIR,
            None,
            false,
            &mut tx,
        );
        tx.commit(world);
        self.push_clipboard(format!("Cut {}x{}x{}", sz.x, sz.y, sz.z), vol);
        self.invalidate_box(box_, renderer);
        self.set_toast("Cut selection to clipboard.");
    }

    pub fn paste_from_clipboard(&mut self) {
        if let Some(top) = self.copy_stack.first().map(|e| e.volume.clone()) {
            let origin = self
                .hover_hit
                .map(|h| h.adjacent_pos)
                .unwrap_or_else(|| self.camera.pos.as_ivec3());
            self.clone.load_volume(top, origin);
            self.active_tool = ToolId::Clone;
            self.preview_dirty = true;
        }
    }

    pub fn delete_selected_blocks(&mut self, renderer: &mut WorldRenderer) {
        let Some(box_) = self.selection.box_ else {
            return;
        };
        let Some(world) = &mut self.world else {
            return;
        };
        let dim = world.active_dim;
        let mut tx = EditTransaction::new("Delete Blocks", dim, Some(box_));
        let count = mcedit_core::fill_blocks(
            world,
            dim,
            box_,
            mcedit_core::BlockStateId::AIR,
            None,
            false,
            &mut tx,
        );
        tx.commit(world);
        self.invalidate_box(box_, renderer);
        self.set_toast(format!("Deleted {count} blocks."));
    }

    pub fn analyze_selection_async(&mut self) {
        let Some(box_) = self.selection.box_ else {
            return;
        };
        let Some(world) = self.world.take() else {
            return;
        };
        self.jobs.spawn_world_job("Analyzing Selection", world, move |mut w, prog| {
            prog.set(1, 2, "Scanning chunks...");
            let dim = w.active_dim;
            let result = analyze_box(&mut w, dim, box_);
            JobOutcome::AnalysisDone { world: w, result }
        });
    }

    pub fn export_selection_schematic(&mut self) {
        let Some(box_) = self.selection.box_ else {
            return;
        };
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("MCEdit Schematic", &["schematic"])
            .set_file_name("export.schematic")
            .save_file()
        {
            let Some(world) = &mut self.world else {
                return;
            };
            let dim = world.active_dim;
            let vol = extract_volume(world, dim, box_);
            let res = {
                let reg = self.registry.read();
                FormatRegistry::save_schematic(&path, &vol, &reg)
            };
            match res {
                Ok(()) => self.set_toast(format!("Exported {}", path.display())),
                Err(e) => self.set_toast(format!("Export failed: {e}")),
            }
        }
    }

    pub fn invalidate_box(&mut self, box_: BoundingBox, renderer: &mut WorldRenderer) {
        let chunks: Vec<ChunkPos> = box_.expand(1).iter_chunks().collect();
        self.invalidate_chunks(&chunks, renderer);
    }

    pub fn invalidate_chunks(&mut self, chunks: &[ChunkPos], renderer: &mut WorldRenderer) {
        if let Some(dim) = self.world.as_ref().map(|w| w.active_dim) {
            for &cp in chunks {
                self.separate_entities_cache.remove(&(dim, cp));
            }
        }
        self.streamer
            .invalidate_chunks(self.world.as_ref(), chunks, renderer);
    }

    pub fn invalidate_chunks_with_neighbors(
        &mut self,
        chunks: &[ChunkPos],
        renderer: &mut WorldRenderer,
    ) {
        let mut expanded: AHashSet<ChunkPos> = AHashSet::with_capacity(chunks.len() * 5);
        for &cp in chunks {
            for (dx, dz) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
                expanded.insert(ChunkPos::new(cp.cx() + dx, cp.cz() + dz));
            }
        }
        let list: Vec<ChunkPos> = expanded.into_iter().collect();
        self.invalidate_chunks(&list, renderer);
    }

    pub fn invalidate_all_meshes(&mut self, renderer: &mut WorldRenderer) {
        self.separate_entities_cache.clear();
        self.streamer.invalidate_all_meshes(renderer);
    }

    pub fn poll_background_jobs(&mut self, renderer: &mut WorldRenderer) {
        if let Some(outcome) = self.jobs.poll() {
            match outcome {
                JobOutcome::WorldUpdated {
                    world,
                    status,
                    invalidate_all,
                    dirty_box,
                } => {
                    self.world = Some(world);
                    if invalidate_all {
                        self.invalidate_all_meshes(renderer);
                    } else if let Some(b) = dirty_box {
                        self.invalidate_box(b, renderer);
                    }
                    self.set_toast(status);
                }
                JobOutcome::WorldSaved { world, result } => {
                    self.world = Some(world);
                    match result {
                        Ok(()) => self.set_toast("World saved successfully."),
                        Err(e) => self.set_toast(format!("Save failed: {e}")),
                    }
                }
                JobOutcome::AnalysisDone { world, result } => {
                    self.world = Some(world);
                    if let Some(box_) = self.selection.box_ {
                        self.analysis_modal = Some(AnalysisModal { result, box_ });
                    }
                }
                JobOutcome::Error { world, error } => {
                    if let Some(w) = world {
                        self.world = Some(w);
                    }
                    self.set_toast(format!("Error: {error}"));
                }
            }
        }
    }

    pub fn request_reschedule(&mut self) {
        self.streamer.request_reschedule();
    }

    pub fn pump_chunk_meshing(&mut self, device: &wgpu::Device, renderer: &mut WorldRenderer) {
        let ctx = StreamContext {
            config: &self.config,
            camera: &self.camera,
            compare: &self.compare,
            registry: &self.registry,
            lod_colors: &self.lod_colors,
        };
        let jobs_busy = self.jobs.is_busy();
        self.streamer.pump(
            device,
            renderer,
            &mut self.world,
            &ctx,
            jobs_busy,
            &mut self.last_dim,
        );

        // Update 3D Clone/Brush Preview Mesh if dirty, or translate brush preview origin in O(1)
        if self.preview_dirty {
            self.preview_dirty = false;
            self.rebuild_preview_mesh(device, renderer);
        } else if self.active_tool == ToolId::Brush {
            let center = self.brush_target_pos();
            renderer.preview_origin = (center + self.brush.preview_offset).as_vec3();
        }
    }

    pub fn rebuild_preview_mesh(&mut self, device: &wgpu::Device, renderer: &mut WorldRenderer) {
        let reg = self.registry.read();
        match self.active_tool {
            ToolId::Clone => {
                if let (Some(vol), Some(origin)) =
                    (&self.clone.active_volume, self.clone.placement_origin)
                {
                    let mesh = mesh_volume_preview(vol, &reg, 180);
                    renderer.set_preview_mesh(device, origin.as_vec3(), Some(&mesh));
                    return;
                }
            }
            ToolId::Brush => {
                let center = self.brush_target_pos();
                if let Some((vol, off)) = self.brush.build_preview_volume(&self.plugins, &reg) {
                    self.brush.preview_offset = off;
                    let mesh = mesh_volume_preview(&vol, &reg, 160);
                    renderer.set_preview_mesh(device, (center + off).as_vec3(), Some(&mesh));
                    return;
                }
            }
            _ => {}
        }
        renderer.set_preview_mesh(device, Vec3::ZERO, None);
    }

    pub fn brush_target_pos(&self) -> IVec3 {
        if let Some(hit) = self.hover_hit {
            if self.brush.is_surface_mode(&self.plugins) {
                hit.adjacent_pos
            } else {
                hit.block_pos
            }
        } else {
            let dir = self.camera.forward_vec();
            (self.camera.pos + dir * self.tool_reach).floor().as_ivec3()
        }
    }

    /// Returns the world-space `[min, max)` bounds of the active selection (or live two-click
    /// preview) so the terrain shader can highlight exact blocks inside the selection.
    pub fn active_selection_highlight_bounds(&self) -> Option<(Vec3, Vec3)> {
        if let Some(b) = self.selection.box_ {
            return Some((b.min.as_vec3(), b.max.as_vec3()));
        }
        if let Some(ca) = self.selection.corner_a {
            if self.selection.click_selecting
                && let Some((ro, rd)) = self.cursor_ray
            {
                let target = self.selection_target_pos(ro, rd);
                let preview = BoundingBox::from_corners_inclusive(ca, target);
                return Some((preview.min.as_vec3(), preview.max.as_vec3()));
            }
            return Some((ca.as_vec3(), (ca + IVec3::ONE).as_vec3()));
        }
        None
    }

    pub fn build_overlays(&self, overlays: &mut OverlayMeshBuilder) {
        overlays.clear();

        let mut hovering_selection_face = false;
        let [ar, ag, ab] = self.config.accent_color;
        let acc = |a: f32| [ar as f32 / 255.0, ag as f32 / 255.0, ab as f32 / 255.0, a];
        let acc_bright = |a: f32| {
            [
                ((ar as f32 / 255.0) * 0.72 + 0.28).min(1.0),
                ((ag as f32 / 255.0) * 0.72 + 0.28).min(1.0),
                ((ab as f32 / 255.0) * 0.72 + 0.28).min(1.0),
                a,
            ]
        };

        // Selection Box & Face Hover Highlight (works from ANY distance using cursor_ray directly!)
        if let Some(b) = self.selection.box_ {
            let min = b.min.as_vec3();
            let max = b.max.as_vec3();
            let is_dragging = self.selection.creating_drag_start.is_some();
            overlays.push_filled_box(min, max, acc(0.16));
            let wire_col = if is_dragging {
                acc_bright(0.98)
            } else {
                acc(0.95)
            };
            overlays.push_wire_box(min, max, wire_col);

            if self.active_tool == ToolId::Select && !is_dragging {
                let cam_fwd = self.camera.forward_vec();
                if let Some(drag) = &self.selection.dragging_face {
                    hovering_selection_face = true;
                    overlays.push_mcedit_face_highlight(
                        b,
                        drag.active_face,
                        acc(0.38),
                        acc_bright(0.95),
                    );
                } else if !self.selection.click_selecting
                    && let Some((ro, rd)) = self.cursor_ray
                    && let Some((face, _)) = b.box_face_under_cursor(
                        ro,
                        rd,
                        cam_fwd,
                        crate::tools::select::EDGE_CLICKTHROUGH_FACTOR,
                    )
                {
                    hovering_selection_face = true;
                    overlays.push_mcedit_face_highlight(
                        b,
                        face,
                        acc(0.30),
                        acc_bright(0.95),
                    );
                }
            }
        } else if let Some(ca) = self.selection.corner_a {
            // Two-click mode: highlight corner 1 + live preview box to current cursor target
            overlays.push_filled_box(ca.as_vec3(), (ca + IVec3::ONE).as_vec3(), acc(0.35));
            overlays.push_wire_box(
                ca.as_vec3(),
                (ca + IVec3::ONE).as_vec3(),
                acc_bright(0.95),
            );
            if self.selection.click_selecting
                && let Some((ro, rd)) = self.cursor_ray
            {
                let target = self.selection_target_pos(ro, rd);
                let preview = BoundingBox::from_corners_inclusive(ca, target);
                overlays.push_filled_box(preview.min.as_vec3(), preview.max.as_vec3(), acc(0.12));
                overlays.push_wire_box(
                    preview.min.as_vec3(),
                    preview.max.as_vec3(),
                    acc_bright(0.90),
                );
            }
        }

        // Hover Block Reticle (suppressed while hovering/resizing a selection wall, matching MCEdit)
        if !hovering_selection_face {
            if let Some(hit) = self.hover_hit {
                let p = match self.active_tool {
                    ToolId::Brush if self.brush.is_surface_mode(&self.plugins) => hit.adjacent_pos,
                    _ => hit.block_pos,
                };
                let mn = p.as_vec3();
                overlays.push_wire_box(mn, mn + Vec3::ONE, acc_bright(0.95));
            } else if self.active_tool == ToolId::Select
                && self.selection.dragging_face.is_none()
                && let Some((ro, rd)) = self.cursor_ray
            {
                let p = self.selection_target_pos(ro, rd).as_vec3();
                overlays.push_wire_box(p, p + Vec3::ONE, acc(0.80));
            }
        }

        // Clone Bounding Box
        if self.active_tool == ToolId::Clone
            && let (Some(vol), Some(origin)) =
                (&self.clone.active_volume, self.clone.placement_origin)
        {
            let mn = origin.as_vec3();
            let mx = mn + vol.size.as_vec3();
            overlays.push_wire_box(mn, mx, [0.3, 1.0, 0.4, 0.95]);
        }

        // Chunk selection, borders, markers & entities
        if let Some(world) = &self.world {
            let dim = world.active_dim;
            let min_y = world.min_y() as f32;
            let max_y = world.max_y() as f32;
            let cam_cp = self.camera_chunk_pos();

            for &cp in &self.selected_chunks {
                overlays.push_chunk_marker(cp, min_y, max_y, acc(0.20));
            }

            if self.config.show_chunk_borders {
                for dz in -4..=4 {
                    for dx in -4..=4 {
                        let cp = ChunkPos::new(cam_cp.cx() + dx, cam_cp.cz() + dz);
                        let x = (cp.cx() * 16) as f32;
                        let z = (cp.cz() * 16) as f32;
                        overlays.push_line(
                            Vec3::new(x, min_y, z),
                            Vec3::new(x, max_y, z),
                            [1.0, 1.0, 0.0, 0.4],
                        );
                    }
                }
            }

            if dim == DimensionId::Overworld {
                let sp = world.metadata.spawn_pos.as_vec3();
                overlays.push_filled_box(sp, sp + Vec3::new(1.0, 2.0, 1.0), [0.2, 1.0, 0.3, 0.35]);
                overlays.push_wire_box(sp, sp + Vec3::new(1.0, 2.0, 1.0), [0.2, 1.0, 0.3, 0.95]);
            }

            for p in &world.players {
                if p.dimension == dim {
                    let pos = Vec3::new(p.pos.x as f32, p.pos.y as f32, p.pos.z as f32);
                    let mn = pos - Vec3::new(0.4, 0.0, 0.4);
                    let mx = pos + Vec3::new(0.4, 1.8, 0.4);
                    overlays.push_filled_box(mn, mx, [1.0, 0.5, 0.15, 0.4]);
                    overlays.push_wire_box(mn, mx, [1.0, 0.7, 0.2, 0.95]);
                }
            }

            if self.config.show_entities || self.config.show_block_entities {
                for dz in -4..=4 {
                    for dx in -4..=4 {
                        let cp = ChunkPos::new(cam_cp.cx() + dx, cam_cp.cz() + dz);
                        if let Some(chunk) = world.get_loaded_chunk(dim, cp) {
                            if self.config.show_block_entities {
                                for be in &chunk.block_entities {
                                    if let (Some(x), Some(y), Some(z)) =
                                        (be.get_int("x"), be.get_int("y"), be.get_int("z"))
                                    {
                                        let mn = Vec3::new(x as f32, y as f32, z as f32);
                                        overlays.push_wire_box(
                                            mn,
                                            mn + Vec3::ONE,
                                            [1.0, 0.9, 0.2, 0.75],
                                        );
                                    }
                                }
                            }
                            if self.config.show_entities {
                                for ent in self.chunk_entities_for_display(dim, cp, chunk) {
                                    if let Some([ex, ey, ez]) = read_nbt_pos3(ent) {
                                        let c = Vec3::new(ex as f32, ey as f32, ez as f32);
                                        overlays.push_wire_box(
                                            c - Vec3::new(0.3, 0.0, 0.3),
                                            c + Vec3::new(0.3, 0.8, 0.3),
                                            [1.0, 0.25, 0.25, 0.8],
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Lazily loads 1.17+ separate `entities/r.<x>.<z>.mca` entities for loaded chunks
    /// within the configured entity label radius around the camera, budgeted to at most
    /// 8 disk loads per frame so fast camera flight never stalls UI rendering.
    pub fn ensure_nearby_separate_entities(&mut self) {
        if (!self.config.show_entities && !self.config.show_entity_labels) || self.jobs.is_busy() {
            return;
        }
        let cam_cp = self.camera_chunk_pos();
        let Some(world) = &self.world else {
            return;
        };
        let dim = world.active_dim;
        let scan_r = if self.config.show_entity_labels {
            ((self.config.entity_label_distance.clamp(8.0, 256.0) / 16.0).ceil() as i32)
                .clamp(4, 16)
        } else {
            4
        };
        let retain_r = (scan_r + 6).max(12);
        if self.separate_entities_cache.len() > 2048 {
            self.separate_entities_cache.retain(|&(d, cp), _| {
                d == dim
                    && (cp.cx() - cam_cp.cx()).abs() <= retain_r
                    && (cp.cz() - cam_cp.cz()).abs() <= retain_r
            });
        }
        const MAX_LOADS_PER_FRAME: usize = 8;
        let mut loaded_this_frame = 0usize;
        for dz in -scan_r..=scan_r {
            for dx in -scan_r..=scan_r {
                if loaded_this_frame >= MAX_LOADS_PER_FRAME {
                    return;
                }
                let cp = ChunkPos::new(cam_cp.cx() + dx, cam_cp.cz() + dz);
                if self.separate_entities_cache.contains_key(&(dim, cp)) {
                    continue;
                }
                let Some(chunk) = world.get_loaded_chunk(dim, cp) else {
                    continue;
                };
                if !chunk.entities.is_empty() {
                    continue;
                }
                let loaded = world
                    .format
                    .load_chunk_entities(dim, cp)
                    .unwrap_or_default();
                self.separate_entities_cache.insert((dim, cp), loaded);
                loaded_this_frame += 1;
            }
        }
    }

    pub fn chunk_entities_for_display<'a>(
        &'a self,
        dim: DimensionId,
        cp: ChunkPos,
        chunk: &'a Chunk,
    ) -> &'a [mcedit_nbt::NbtCompound] {
        if !chunk.entities.is_empty() {
            &chunk.entities
        } else if let Some(cached) = self.separate_entities_cache.get(&(dim, cp)) {
            cached
        } else {
            &[]
        }
    }

    pub fn sky_color(&self) -> [f32; 4] {
        if self.config.black_skybox {
            return [0.0, 0.0, 0.0, 1.0];
        }
        match self.world.as_ref().map(|w| w.active_dim).or(self.last_dim) {
            Some(DimensionId::Nether) => [0.22, 0.04, 0.04, 1.0],
            Some(DimensionId::End) => [0.08, 0.09, 0.11, 1.0],
            _ => [0.48, 0.68, 0.95, 1.0],
        }
    }
}

/// Relights all dirty chunks marked `needs_lighting` across every dimension of `world`.
pub fn relight_dirty_chunks(world: &mut World) {
    let mut by_dim: AHashMap<DimensionId, Vec<ChunkPos>> = AHashMap::new();
    for (&(dim, pos), oc) in &world.dirty_chunks {
        if oc.as_ref().is_some_and(|c| c.needs_lighting) {
            by_dim.entry(dim).or_default().push(pos);
        }
    }
    for (dim, chunks) in by_dim {
        LightingEngine::relight_chunks(world, dim, &chunks);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcedit_formats::AnvilPost113Format;

    #[test]
    fn keep_position_on_reload_only_applies_within_same_session() {
        let dir = std::env::temp_dir().join(format!(
            "mcedit_keep_pos_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = AppConfig {
            keep_position_on_reload: true,
            ..Default::default()
        };
        let mut ed = EditorState::new(cfg);
        let fmt = AnvilPost113Format::create_new(
            &dir,
            "KeepPosTest",
            0,
            1,
            IVec3::new(10, 64, 20),
            3953,
            &ed.registry.read(),
        )
        .unwrap();

        // 1. Fresh app session (has_loaded_world_in_session == false):
        //    even with keep_position_on_reload=true, first load goes to spawn.
        ed.camera.pos = Vec3::new(999.0, 200.0, -999.0);
        let mut w1 = World::open(Box::new(fmt), ed.registry.clone(), 10).unwrap();
        w1.metadata.spawn_pos = IVec3::new(10, 64, 20);
        ed.apply_initial_camera_for_world(&mut w1);
        assert!((ed.camera.pos - Vec3::new(10.5, 76.0, 20.5)).length() < 1e-3);
        ed.has_loaded_world_in_session = true;
        ed.last_dim = Some(DimensionId::Nether);

        // 2. User flies somewhere and reloads while app stays open -> position, angles & dim preserved!
        let saved_pos = Vec3::new(123.5, 88.25, -456.75);
        ed.camera.pos = saved_pos;
        ed.camera.yaw_deg = 42.0;
        ed.camera.pitch_deg = -15.0;
        let fmt2 = AnvilPost113Format::open(&dir, &ed.registry.read()).unwrap();
        let mut w2 = World::open(Box::new(fmt2), ed.registry.clone(), 10).unwrap();
        w2.metadata.spawn_pos = IVec3::new(10, 64, 20);
        w2.known_chunks.entry(DimensionId::Nether).or_default();
        ed.apply_initial_camera_for_world(&mut w2);
        assert_eq!(ed.camera.pos, saved_pos);
        assert_eq!(ed.camera.yaw_deg, 42.0);
        assert_eq!(ed.camera.pitch_deg, -15.0);
        assert_eq!(w2.active_dim, DimensionId::Nether);

        // 3. Option disabled -> reload resets camera back to spawn
        ed.config.keep_position_on_reload = false;
        let fmt3 = AnvilPost113Format::open(&dir, &ed.registry.read()).unwrap();
        let mut w3 = World::open(Box::new(fmt3), ed.registry.clone(), 10).unwrap();
        w3.metadata.spawn_pos = IVec3::new(10, 64, 20);
        ed.apply_initial_camera_for_world(&mut w3);
        assert!((ed.camera.pos - Vec3::new(10.5, 76.0, 20.5)).length() < 1e-3);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
