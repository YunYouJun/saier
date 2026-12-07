use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::i18n::Locale;
use crate::keymap::KeymapPreset;

/// Returns the user-writable configuration & recovery directory for Saier Studio.
#[must_use]
pub fn app_data_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("SAIER_APP_DATA_DIR") {
        let p = PathBuf::from(custom);
        if !p.as_os_str().is_empty() {
            return p;
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("Saier");
    }
    #[cfg(target_os = "windows")]
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("Saier");
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            return PathBuf::from(xdg).join("saier");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".config").join("saier");
        }
    }
    PathBuf::from(".saier-config")
}

/// Location of the crash-recovery autosave `.saier` project container.
#[must_use]
pub fn autosave_project_path() -> PathBuf {
    app_data_dir().join("autosave.saier")
}

/// Location of the serialized user preferences file.
#[must_use]
pub fn preferences_file_path() -> PathBuf {
    app_data_dir().join("preferences.json")
}

fn prefs_disabled() -> bool {
    std::env::var_os("SAIER_DISABLE_PREFS").is_some()
}

const fn default_true() -> bool {
    true
}

/// Persistent desktop user preferences (locale, theme, keymap, custom swatches, recent files).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StudioPreferences {
    #[serde(default)]
    pub locale: Option<Locale>,
    #[serde(default)]
    pub theme_id: Option<String>,
    #[serde(default)]
    pub keymap_preset: Option<KeymapPreset>,
    #[serde(default)]
    pub user_swatches: Vec<[f32; 4]>,
    #[serde(default)]
    pub recent_files: Vec<String>,
    #[serde(default = "default_true")]
    pub show_left_dock: bool,
    #[serde(default = "default_true")]
    pub show_right_dock: bool,
}

impl Default for StudioPreferences {
    fn default() -> Self {
        Self {
            locale: None,
            theme_id: None,
            keymap_preset: None,
            user_swatches: Vec::new(),
            recent_files: Vec::new(),
            show_left_dock: true,
            show_right_dock: true,
        }
    }
}

impl StudioPreferences {
    /// Loads preferences from the OS config directory, returning `Default` if absent or unreadable.
    #[must_use]
    pub fn load() -> Self {
        if prefs_disabled() {
            return Self::default();
        }
        Self::load_from_path(&preferences_file_path())
    }

    /// Loads preferences from an explicit JSON file path (used in tests and recovery).
    #[must_use]
    pub fn load_from_path(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    /// Persists preferences to the OS config directory unless `SAIER_DISABLE_PREFS` is set.
    pub fn save(&self) {
        if prefs_disabled() {
            return;
        }
        let _ = self.save_to_path(&preferences_file_path());
    }

    /// Persists preferences to an explicit JSON file path.
    pub fn save_to_path(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        fs::write(path, json)
    }
}
