//! App settings in `%APPDATA%\Kept\settings.json`: which library to open, the last layout.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub library: Option<PathBuf>,
    pub recent_libraries: Vec<PathBuf>,
    pub thumb_size: f32,
    pub layout: String,
    pub show_inspector: bool,
    pub sort: String,
    pub sort_desc: bool,
    /// Names under tiles in the grid.
    pub show_names: bool,
    /// Closing the window leaves Kept running in the tray, so the extension and agents can save.
    pub close_to_tray: bool,
    /// System-wide shortcuts: capture an area or the screen, save the clipboard, show Kept.
    pub global_shortcuts: bool,
    /// Adding a file that's already in the library files the existing item instead.
    pub skip_duplicates: bool,
    /// Look for a new release at start and every few hours.
    pub check_updates: bool,
    /// When Kept last looked, in ms since the epoch.
    pub last_update_check: i64,
    /// A release the user put off with "Later": its card doesn't pop up again (the dot stays).
    pub skipped_update: String,
    /// Describing and tagging with a model (Settings › AI).
    pub ai: AiSettings,
    /// Videos in Quick Look play with their sound (M); off, they start muted.
    pub video_sound: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettings {
    /// The provider's id (`claude-code`, `codex`, `anthropic`, `openai`, `gemini`, `local`);
    /// empty until the user picks one, and nothing is sent anywhere before that.
    pub provider: String,
    /// The model chosen for each provider; a missing or empty one means the provider's default.
    pub models: std::collections::BTreeMap<String, String>,
    /// How hard each provider's model thinks; missing means low (labelling is a light task),
    /// empty means the provider's own choice.
    pub efforts: std::collections::BTreeMap<String, String>,
    /// Where a local model server answers (OpenAI-compatible), e.g. Ollama's.
    pub local_url: String,
    /// Describe and tag what's saved from now on, without being asked.
    pub auto: bool,
    /// When `auto` was turned on: only items added since then are tagged by themselves.
    pub auto_since: i64,
    /// Rename items whose names say nothing (IMG_2041.jpg, a page title shared by many).
    pub rename: bool,
}

impl Default for AiSettings {
    fn default() -> Self {
        AiSettings { provider: String::new(), models: Default::default(), efforts: Default::default(), local_url: String::new(), auto: false, auto_since: 0, rename: true }
    }
}

impl AiSettings {
    pub fn model(&self, p: crate::ai::Provider) -> String {
        self.models.get(p.id()).cloned().unwrap_or_default()
    }

    pub fn effort(&self, p: crate::ai::Provider) -> String {
        use crate::ai::Provider;
        match self.efforts.get(p.id()) {
            Some(e) => e.clone(),
            None if matches!(p, Provider::ClaudeCode | Provider::Codex | Provider::Anthropic) => "low".into(),
            None => String::new(),
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            library: None,
            recent_libraries: Vec::new(),
            thumb_size: 240.0,
            layout: "justified".into(),
            show_inspector: true,
            sort: "added".into(),
            sort_desc: true,
            show_names: false,
            close_to_tray: true,
            global_shortcuts: true,
            skip_duplicates: true,
            check_updates: true,
            last_update_check: 0,
            skipped_update: String::new(),
            ai: AiSettings::default(),
            video_sound: false,
        }
    }
}

pub fn config_dir() -> PathBuf {
    if let Ok(d) = std::env::var("KEPT_CONFIG_DIR") {
        return PathBuf::from(d);
    }
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| home().join(".config"));
    base.join("Kept")
}

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_else(|| ".".into())
}

pub fn default_library() -> PathBuf {
    home().join("Documents").join("Kept Library")
}

impl Settings {
    pub fn load() -> Settings {
        std::fs::read(config_dir().join("settings.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let dir = config_dir();
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(b) = serde_json::to_vec_pretty(self) {
            let _ = crate::library::write_atomic(&dir.join("settings.json"), &b);
        }
    }

    /// The library to open: `KEPT_LIBRARY`, then the saved choice, then `Documents\Kept Library`.
    pub fn library_path(&self) -> PathBuf {
        if let Ok(p) = std::env::var("KEPT_LIBRARY") {
            let p = PathBuf::from(p);
            return std::path::absolute(&p).unwrap_or(p);
        }
        self.library.clone().unwrap_or_else(default_library)
    }
}
