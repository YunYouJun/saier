use std::path::Path;

use serde::{Deserialize, Serialize};

/// Serializable UI skin & theme definition (`RGBA` sRGB bytes `[r, g, b, a]`).
///
/// Built-in Light/Dark palettes plus plugin-registered and user-loaded JSON skins
/// share this exact structure so custom theming stays uniform across shells.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeSpec {
    pub id: String,
    pub name: String,
    pub is_dark: bool,
    pub panel_bg: [u8; 4],
    pub toolbar_bg: [u8; 4],
    pub control_bg: [u8; 4],
    pub control_hover: [u8; 4],
    pub border: [u8; 4],
    pub text_primary: [u8; 4],
    pub text_muted: [u8; 4],
    pub accent: [u8; 4],
    pub accent_fill: [u8; 4],
    pub canvas_backdrop: [u8; 4],
    pub shadow_color: [u8; 4],
    pub panel_radius: u8,
    pub control_radius: u8,
    pub shadow_blur: u8,
}

impl ThemeSpec {
    /// Default dark studio theme (Procreate / YunLeFun dark charcoal tokens).
    #[must_use]
    pub fn saier_dark() -> Self {
        Self {
            id: "saier_dark".to_owned(),
            name: "暗夜墨画 (默认暗色)".to_owned(),
            is_dark: true,
            panel_bg: [0x22, 0x24, 0x29, 248],
            toolbar_bg: [0x2a, 0x2c, 0x32, 250],
            control_bg: [0x2f, 0x32, 0x39, 255],
            control_hover: [0x3b, 0x3f, 0x48, 255],
            border: [255, 255, 255, 22],
            text_primary: [0xee, 0xf0, 0xf4, 255],
            text_muted: [0x9c, 0xa3, 0xaf, 255],
            accent: [0x60, 0xa5, 0xfa, 255],
            accent_fill: [0x25, 0x63, 0xeb, 78],
            canvas_backdrop: [0x17, 0x18, 0x1c, 255],
            shadow_color: [0, 0, 0, 120],
            panel_radius: 10,
            control_radius: 6,
            shadow_blur: 18,
        }
    }

    /// Default bright daylight studio theme (SAI2 / CSP clean light tokens).
    #[must_use]
    pub fn saier_light() -> Self {
        Self {
            id: "saier_light".to_owned(),
            name: "素白画板 (默认亮色)".to_owned(),
            is_dark: false,
            panel_bg: [0xf4, 0xf5, 0xf7, 250],
            toolbar_bg: [0xeb, 0xed, 0xf0, 252],
            control_bg: [0xe5, 0xe7, 0xeb, 255],
            control_hover: [0xd8, 0xdc, 0xe3, 255],
            border: [0, 0, 0, 22],
            text_primary: [0x1f, 0x23, 0x28, 255],
            text_muted: [0x65, 0x6d, 0x76, 255],
            accent: [0x25, 0x63, 0xeb, 255],
            accent_fill: [0x25, 0x63, 0xeb, 38],
            canvas_backdrop: [0xd4, 0xd8, 0xe0, 255],
            shadow_color: [0, 0, 0, 38],
            panel_radius: 10,
            control_radius: 6,
            shadow_blur: 16,
        }
    }

    /// Serializes this theme skin to pretty JSON for user sharing / editing.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Parses a [`ThemeSpec`] from JSON.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}

/// Manages active and registered themes (built-in Light/Dark + custom/plugin themes).
#[derive(Clone, Debug)]
pub struct ThemeRegistry {
    themes: Vec<ThemeSpec>,
    active_id: String,
}

impl Default for ThemeRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ThemeRegistry {
    #[must_use]
    pub fn new() -> Self {
        let dark = ThemeSpec::saier_dark();
        let active_id = dark.id.clone();
        Self {
            themes: vec![dark, ThemeSpec::saier_light()],
            active_id,
        }
    }

    #[must_use]
    pub fn active(&self) -> &ThemeSpec {
        self.themes
            .iter()
            .find(|t| t.id == self.active_id)
            .unwrap_or(&self.themes[0])
    }

    #[must_use]
    pub fn list(&self) -> &[ThemeSpec] {
        &self.themes
    }

    pub fn select(&mut self, id: &str) -> bool {
        if self.themes.iter().any(|t| t.id == id) {
            self.active_id = id.to_owned();
            true
        } else {
            false
        }
    }

    /// Toggles cleanly between default dark (`saier_dark`) and default light (`saier_light`).
    pub fn toggle_light_dark(&mut self) {
        if self.active().is_dark {
            self.select("saier_light");
        } else {
            self.select("saier_dark");
        }
    }

    /// Registers or updates a theme skin by `theme.id`.
    pub fn register(&mut self, theme: ThemeSpec) {
        if let Some(existing) = self.themes.iter_mut().find(|t| t.id == theme.id) {
            *existing = theme;
        } else {
            self.themes.push(theme);
        }
    }

    /// Scans `dir` for `*.json` custom theme skins and registers valid definitions.
    pub fn load_from_dir(&mut self, dir: impl AsRef<Path>) -> usize {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return 0;
        };
        let mut loaded = 0usize;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if let Ok(content) = std::fs::read_to_string(&path) {
                if let Ok(spec) = ThemeSpec::from_json(&content) {
                    self.register(spec);
                    loaded += 1;
                }
            }
        }
        loaded
    }
}
