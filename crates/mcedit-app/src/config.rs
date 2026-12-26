use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum KeyAction {
    MoveForward,
    MoveBackward,
    MoveLeft,
    MoveRight,
    MoveUp,
    MoveDown,
    Sprint,
    ToggleViewMode,
    Undo,
    Redo,
    Save,
    Copy,
    Cut,
    Paste,
    Delete,
    Deselect,
    RotateCW,
    Roll,
    FlipX,
    MirrorZ,
    ToggleBarriers,
    ToggleResourcePack,
    PrevWorldInFolder,
    NextWorldInFolder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyCategory {
    Movement,
    Editing,
    ViewAndWorlds,
}

impl KeyCategory {
    pub const ALL: [Self; 3] = [Self::Movement, Self::Editing, Self::ViewAndWorlds];

    pub fn label(self) -> &'static str {
        match self {
            Self::Movement => "Movement & Camera",
            Self::Editing => "Editing & Transforms",
            Self::ViewAndWorlds => "View & Worlds",
        }
    }
}

impl KeyAction {
    pub const ALL: [Self; 24] = [
        Self::MoveForward,
        Self::MoveBackward,
        Self::MoveLeft,
        Self::MoveRight,
        Self::MoveUp,
        Self::MoveDown,
        Self::Sprint,
        Self::ToggleViewMode,
        Self::Undo,
        Self::Redo,
        Self::Save,
        Self::Copy,
        Self::Cut,
        Self::Paste,
        Self::Delete,
        Self::Deselect,
        Self::RotateCW,
        Self::Roll,
        Self::FlipX,
        Self::MirrorZ,
        Self::ToggleBarriers,
        Self::ToggleResourcePack,
        Self::PrevWorldInFolder,
        Self::NextWorldInFolder,
    ];

    pub fn category(self) -> KeyCategory {
        match self {
            Self::MoveForward
            | Self::MoveBackward
            | Self::MoveLeft
            | Self::MoveRight
            | Self::MoveUp
            | Self::MoveDown
            | Self::Sprint
            | Self::ToggleViewMode => KeyCategory::Movement,
            Self::Undo
            | Self::Redo
            | Self::Save
            | Self::Copy
            | Self::Cut
            | Self::Paste
            | Self::Delete
            | Self::Deselect
            | Self::RotateCW
            | Self::Roll
            | Self::FlipX
            | Self::MirrorZ => KeyCategory::Editing,
            Self::ToggleBarriers
            | Self::ToggleResourcePack
            | Self::PrevWorldInFolder
            | Self::NextWorldInFolder => KeyCategory::ViewAndWorlds,
        }
    }

    /// True for held movement keys that bind to a single physical key (no Ctrl/Alt chord).
    pub fn is_single_key(self) -> bool {
        matches!(
            self,
            Self::MoveForward
                | Self::MoveBackward
                | Self::MoveLeft
                | Self::MoveRight
                | Self::MoveUp
                | Self::MoveDown
                | Self::Sprint
        )
    }

    pub fn default_binding(self) -> &'static str {
        match self {
            Self::MoveForward => "W",
            Self::MoveBackward => "S",
            Self::MoveLeft => "A",
            Self::MoveRight => "D",
            Self::MoveUp => "Space",
            Self::MoveDown => "LShift",
            Self::Sprint => "LControl",
            Self::ToggleViewMode => "Tab",
            Self::Undo => "Ctrl+Z",
            Self::Redo => "Ctrl+Y",
            Self::Save => "Ctrl+S",
            Self::Copy => "Ctrl+C",
            Self::Cut => "Ctrl+X",
            Self::Paste => "Ctrl+V",
            Self::Delete => "Delete",
            Self::Deselect => "Ctrl+D",
            Self::RotateCW => "E",
            Self::Roll => "R",
            Self::FlipX => "F",
            Self::MirrorZ => "G",
            Self::ToggleBarriers => "B",
            Self::ToggleResourcePack => "P",
            Self::PrevWorldInFolder => ",",
            Self::NextWorldInFolder => ".",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            KeyAction::MoveForward => "Move Forward",
            KeyAction::MoveBackward => "Move Backward",
            KeyAction::MoveLeft => "Strafe Left",
            KeyAction::MoveRight => "Strafe Right",
            KeyAction::MoveUp => "Fly Up",
            KeyAction::MoveDown => "Fly Down",
            KeyAction::Sprint => "Sprint",
            KeyAction::ToggleViewMode => "Toggle 3D / 2D Chunk View",
            KeyAction::Undo => "Undo",
            KeyAction::Redo => "Redo",
            KeyAction::Save => "Save World",
            KeyAction::Copy => "Copy Selection",
            KeyAction::Cut => "Cut Selection",
            KeyAction::Paste => "Paste Clipboard",
            KeyAction::Delete => "Delete Selected Blocks",
            KeyAction::Deselect => "Deselect",
            KeyAction::RotateCW => "Rotate 90°",
            KeyAction::Roll => "Roll 90°",
            KeyAction::FlipX => "Flip Vertical / X",
            KeyAction::MirrorZ => "Mirror Z",
            KeyAction::ToggleBarriers => "Show / Hide Barrier Blocks",
            KeyAction::ToggleResourcePack => "Toggle Texture Pack On / Off",
            KeyAction::PrevWorldInFolder => "Previous World in Folder",
            KeyAction::NextWorldInFolder => "Next World in Folder",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PanelBackgroundStyle {
    #[default]
    BlurredGlass,
    Transparent,
    Solid,
}

impl PanelBackgroundStyle {
    pub const ALL: [Self; 3] = [Self::BlurredGlass, Self::Transparent, Self::Solid];

    pub fn label(self) -> &'static str {
        match self {
            Self::BlurredGlass => "Blurred Glass",
            Self::Transparent => "Transparent",
            Self::Solid => "Solid",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum InvalidWorldBehavior {
    #[default]
    ShowToast,
    AskOpenInBrowser,
    OpenInBrowser,
}

impl InvalidWorldBehavior {
    pub const ALL: [Self; 3] = [
        Self::ShowToast,
        Self::AskOpenInBrowser,
        Self::OpenInBrowser,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ShowToast => "Show Error Toast",
            Self::AskOpenInBrowser => "Ask to Open in Browse Worlds",
            Self::OpenInBrowser => "Open in Browse Worlds",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum FileMenuEscapeBehavior {
    #[default]
    HideMenu,
    CloseWorld,
}

impl FileMenuEscapeBehavior {
    pub const ALL: [Self; 2] = [Self::HideMenu, Self::CloseWorld];

    pub fn label(self) -> &'static str {
        match self {
            Self::HideMenu => "Hide File Menu",
            Self::CloseWorld => "Close Current World",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ExternalOpenConfirm {
    #[default]
    AlwaysAsk,
    AutoOpen,
}

impl ExternalOpenConfirm {
    pub const ALL: [Self; 2] = [Self::AlwaysAsk, Self::AutoOpen];

    pub fn label(self) -> &'static str {
        match self {
            Self::AlwaysAsk => "Always ask before opening (\"Are you sure?\" popup)",
            Self::AutoOpen => "Auto-open without asking (still asks on unsaved edits)",
        }
    }
}

pub const DEFAULT_ACCENT_COLOR: [u8; 3] = [0xFC, 0xA0, 0x02]; // #fca002

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub view_distance: i32,
    pub detail_distance: i32,
    pub camera_speed: f32,
    pub fov_deg: f32,
    pub vram_limit_mb: usize,
    pub undo_limit: usize,
    pub max_copies: usize,
    pub fast_leaves: bool,
    pub clear_glass: bool,
    pub barrier_glass_style: bool,
    pub auto_old_textures: bool,
    pub use_old_textures: bool,
    pub skipped_asset_setup: bool,
    pub rough_graphics: bool,
    pub show_hidden_ores: bool,
    pub show_barriers: bool,
    pub show_entities: bool,
    pub show_block_entities: bool,
    pub show_sign_text: bool,
    pub show_sign_commands: bool,
    pub show_entity_labels: bool,
    pub entity_label_distance: f32,
    pub show_block_hud: bool,
    pub show_chunk_borders: bool,
    pub show_floor_grid: bool,
    pub black_skybox: bool,
    pub left_panel_style: PanelBackgroundStyle,
    pub accent_color: [u8; 3],
    pub invalid_world_behavior: InvalidWorldBehavior,
    pub file_menu_escape_behavior: FileMenuEscapeBehavior,
    pub vsync: bool,
    pub max_fps: u32,
    pub mouse_sensitivity: f32,
    pub fly_mode: bool,
    pub autobrake: bool,
    pub keep_position_on_reload: bool,
    pub resolve_player_names: bool,
    pub external_open_enabled: bool,
    pub external_open_confirm: ExternalOpenConfirm,
    pub resource_pack_path: Option<PathBuf>,
    pub resource_pack_enabled: bool,
    pub recent_worlds: Vec<PathBuf>,
    pub last_browser_dir: Option<PathBuf>,
    pub keybinds: BTreeMap<KeyAction, String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut keybinds = BTreeMap::new();
        for act in KeyAction::ALL {
            keybinds.insert(act, act.default_binding().to_string());
        }

        Self {
            view_distance: 64,
            detail_distance: 12,
            camera_speed: 35.0,
            fov_deg: 70.0,
            vram_limit_mb: 4096,
            undo_limit: 25,
            max_copies: 32,
            fast_leaves: false,
            clear_glass: true,
            barrier_glass_style: false,
            auto_old_textures: false,
            use_old_textures: false,
            skipped_asset_setup: false,
            rough_graphics: false,
            show_hidden_ores: false,
            show_barriers: true,
            show_entities: true,
            show_block_entities: true,
            show_sign_text: true,
            show_sign_commands: true,
            show_entity_labels: true,
            entity_label_distance: 64.0,
            show_block_hud: true,
            show_chunk_borders: false,
            show_floor_grid: true,
            black_skybox: false,
            left_panel_style: PanelBackgroundStyle::BlurredGlass,
            accent_color: DEFAULT_ACCENT_COLOR,
            invalid_world_behavior: InvalidWorldBehavior::AskOpenInBrowser,
            file_menu_escape_behavior: FileMenuEscapeBehavior::HideMenu,
            vsync: true,
            max_fps: 240,
            mouse_sensitivity: 0.18,
            fly_mode: false,
            autobrake: true,
            keep_position_on_reload: false,
            resolve_player_names: false,
            external_open_enabled: false,
            external_open_confirm: ExternalOpenConfirm::AlwaysAsk,
            resource_pack_path: None,
            resource_pack_enabled: true,
            recent_worlds: Vec::new(),
            last_browser_dir: None,
            keybinds,
        }
    }
}

impl AppConfig {
    pub fn config_path() -> Option<PathBuf> {
        ProjectDirs::from("net", "mcedit-unified", "mcedit-rs")
            .map(|p| p.config_dir().join("config.toml"))
    }

    pub fn traces_dir() -> PathBuf {
        ProjectDirs::from("net", "mcedit-unified", "mcedit-rs")
            .map(|p| p.config_dir().join("traces"))
            .unwrap_or_else(|| std::env::temp_dir().join("mcedit-traces"))
    }

    pub fn binding_for(&self, action: KeyAction) -> &str {
        self.keybinds
            .get(&action)
            .map(String::as_str)
            .unwrap_or_else(|| action.default_binding())
    }

    pub fn load() -> Self {
        let defaults = Self::default();
        let Some(path) = Self::config_path() else {
            return defaults;
        };
        match fs::read_to_string(&path) {
            Ok(text) => match toml::from_str::<Self>(&text) {
                Ok(mut cfg) => {
                    for (action, bind) in defaults.keybinds {
                        cfg.keybinds.entry(action).or_insert(bind);
                    }
                    return cfg;
                }
                Err(e) => {
                    tracing::warn!(
                        "Failed to parse config at {}: {e}; using defaults",
                        path.display()
                    );
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                tracing::warn!(
                    "Failed to read config at {}: {e}; using defaults",
                    path.display()
                );
            }
        }
        defaults
    }

    pub fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent()
            && let Err(e) = fs::create_dir_all(parent)
        {
            tracing::warn!(
                "Failed to create config directory {}: {e}",
                parent.display()
            );
            return;
        }
        match toml::to_string_pretty(self) {
            Ok(text) => {
                if let Err(e) = fs::write(&path, text) {
                    tracing::warn!("Failed to write config at {}: {e}", path.display());
                }
            }
            Err(e) => {
                tracing::warn!("Failed to serialize config: {e}");
            }
        }
    }

    pub fn push_recent_world(&mut self, path: PathBuf) {
        self.recent_worlds.retain(|p| p != &path);
        self.recent_worlds.insert(0, path);
        self.recent_worlds.truncate(8);
        self.save();
    }

    /// Returns the default Minecraft `saves` directory if it exists on this OS.
    pub fn minecraft_saves_dir() -> Option<PathBuf> {
        let base = directories::BaseDirs::new()?;
        #[cfg(target_os = "macos")]
        let p = base.data_dir().join("minecraft").join("saves");
        #[cfg(target_os = "windows")]
        let p = base.data_dir().join(".minecraft").join("saves");
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let p = base.home_dir().join(".minecraft").join("saves");
        p.is_dir().then_some(p)
    }

    /// Process-cached `minecraft_saves_dir()` lookup for zero-syscall per-frame UI checks.
    pub fn cached_minecraft_saves_dir() -> Option<&'static PathBuf> {
        static CACHE: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
        CACHE.get_or_init(Self::minecraft_saves_dir).as_ref()
    }

    /// Process-cached user home directory for zero-syscall per-frame UI checks.
    pub fn cached_home_dir() -> Option<&'static PathBuf> {
        static CACHE: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
        CACHE
            .get_or_init(|| {
                directories::BaseDirs::new()
                    .map(|b| b.home_dir().to_path_buf())
                    .filter(|p| p.is_dir())
            })
            .as_ref()
    }

    /// Resolves the initial folder for the main-menu browser:
    /// uses `last_browser_dir` if it still exists, otherwise Minecraft `saves`, home, or cwd.
    pub fn resolve_browser_dir(&self) -> PathBuf {
        if let Some(p) = &self.last_browser_dir
            && p.is_dir()
        {
            return p.clone();
        }
        if let Some(saves) = Self::minecraft_saves_dir() {
            return saves;
        }
        if let Some(base) = directories::BaseDirs::new()
            && base.home_dir().is_dir()
        {
            return base.home_dir().to_path_buf();
        }
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_dir_persists_when_valid_and_falls_back_when_deleted() {
        let valid_dir = std::env::temp_dir().join(format!("mcedit_browser_test_{}", std::process::id()));
        std::fs::create_dir_all(&valid_dir).unwrap();

        let cfg = AppConfig {
            last_browser_dir: Some(valid_dir.clone()),
            ..Default::default()
        };
        assert_eq!(cfg.resolve_browser_dir(), valid_dir);

        // Remove the folder and verify it falls back cleanly to an existing directory
        std::fs::remove_dir_all(&valid_dir).unwrap();
        let fallback = cfg.resolve_browser_dir();
        assert_ne!(fallback, valid_dir);
        assert!(fallback.is_dir());
    }
}
