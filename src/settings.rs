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
