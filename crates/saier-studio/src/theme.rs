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
            panel_bg: [0x1c, 0x1e, 0x22, 255],
            toolbar_bg: [0x21, 0x23, 0x28, 255],
            control_bg: [0x29, 0x2c, 0x33, 255],
            control_hover: [0x34, 0x38, 0x42, 255],
            border: [255, 255, 255, 18],
            text_primary: [0xf0, 0xf2, 0xf6, 255],
            text_muted: [0x9a, 0xa2, 0xb0, 255],
            accent: [0x5b, 0x9b, 0xf8, 255],
            accent_fill: [0x25, 0x63, 0xeb, 68],
            canvas_backdrop: [0x14, 0x15, 0x18, 255],
            shadow_color: [0, 0, 0, 140],
            panel_radius: 12,
            control_radius: 7,
            shadow_blur: 22,
        }
    }

    /// Default bright daylight studio theme (neutral silver-grey + raised white controls).
    #[must_use]
    pub fn saier_light() -> Self {
        Self {
            id: "saier_light".to_owned(),
            name: "素白画板 (默认亮色)".to_owned(),
            is_dark: false,
            panel_bg: [0xf2, 0xf3, 0xf5, 255],
            toolbar_bg: [0xe8, 0xe9, 0xec, 255],
            control_bg: [0xff, 0xff, 0xff, 255],
            control_hover: [0xee, 0xf0, 0xf3, 255],
            border: [24, 26, 32, 34],
            text_primary: [0x1d, 0x1e, 0x22, 255],
            text_muted: [0x62, 0x63, 0x6b, 255],
            accent: [0x25, 0x63, 0xeb, 255],
            accent_fill: [0x25, 0x63, 0xeb, 28],
            canvas_backdrop: [0xd4, 0xd5, 0xd9, 255],
            shadow_color: [18, 20, 26, 36],
            panel_radius: 10,
            control_radius: 6,
            shadow_blur: 20,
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

    /// Opaque divider color for panel seams, toolbar separators, and OS window borders.
    ///
    /// Compositing `self.border` over `self.panel_bg` guarantees panel separators never
    /// bleed underlying swapchain clear colors through 1 px seams.
    #[must_use]
    pub const fn divider_color(&self) -> [u8; 4] {
        blend_over_opaque(self.border, self.panel_bg)
    }

    /// Opaque subtle border color for non-interactive containers, cards, wells, and preview boxes.
    #[must_use]
    pub fn border_subtle_color(&self) -> [u8; 4] {
        let a = if self.is_dark {
            self.border[3]
        } else {
            ((u16::from(self.border[3]) * 4) / 5).clamp(16, 255) as u8
        };
        let fg = [self.border[0], self.border[1], self.border[2], a];
        blend_over_opaque(fg, self.panel_bg)
    }

    /// Opaque static border color shared by all interactive controls (buttons, tabs, inputs, popovers).
    #[must_use]
    pub fn border_control_color(&self) -> [u8; 4] {
        if self.is_dark {
            let a = ((u16::from(self.border[3]) * 135) / 100).clamp(22, 255) as u8;
            let fg = [self.border[0], self.border[1], self.border[2], a];
            blend_over_opaque(fg, self.control_bg)
        } else {
            let a = ((u16::from(self.border[3]) * 115) / 100).clamp(32, 255) as u8;
            let fg = [self.border[0], self.border[1], self.border[2], a];
            blend_over_opaque(fg, self.panel_bg)
        }
    }

    /// Opaque hover border color for interactive controls.
    #[must_use]
    pub fn border_control_hover_color(&self) -> [u8; 4] {
        if self.is_dark {
            let a = ((u16::from(self.border[3]) * 23) / 10).clamp(38, 255) as u8;
            let fg = [self.border[0], self.border[1], self.border[2], a];
            blend_over_opaque(fg, self.control_hover)
        } else {
            let a = (u16::from(self.border[3]) * 2).clamp(56, 255) as u8;
            let fg = [self.border[0], self.border[1], self.border[2], a];
            blend_over_opaque(fg, self.panel_bg)
        }
    }

    /// Swapchain clear color in normalized sRGB `[0.0..=1.0; 4]` matching [`Self::panel_bg`].
    #[must_use]
    pub fn clear_color_srgb_f32(&self) -> [f32; 4] {
        [
            f32::from(self.panel_bg[0]) / 255.0,
            f32::from(self.panel_bg[1]) / 255.0,
            f32::from(self.panel_bg[2]) / 255.0,
            1.0,
        ]
    }
}

/// Composites straight sRGB `fg` over opaque sRGB `bg`, returning an opaque `[r, g, b, 255]`.
#[must_use]
pub const fn blend_over_opaque(fg: [u8; 4], bg: [u8; 4]) -> [u8; 4] {
    let a = fg[3] as u16;
    let inv = 255 - a;
    [
        ((fg[0] as u16 * a + bg[0] as u16 * inv + 127) / 255) as u8,
        ((fg[1] as u16 * a + bg[1] as u16 * inv + 127) / 255) as u8,
        ((fg[2] as u16 * a + bg[2] as u16 * inv + 127) / 255) as u8,
        255,
    ]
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

    /// Removes a non-built-in theme skin by ID. Built-in `"saier_dark"` and `"saier_light"`
    /// are protected. If the active theme is removed, falls back to the built-in skin matching
    /// its `is_dark` polarity.
    pub fn unregister(&mut self, id: &str) -> bool {
        if id == "saier_dark" || id == "saier_light" {
            return false;
        }
        let Some(pos) = self.themes.iter().position(|t| t.id == id) else {
            return false;
        };
        let was_active = self.active_id == id;
        let removed_is_dark = self.themes.remove(pos).is_dark;
        if was_active {
            self.active_id = if removed_is_dark {
                "saier_dark".to_owned()
            } else {
                "saier_light".to_owned()
            };
        }
        true
    }

    /// Removes all non-built-in theme skins whose IDs are listed in `ids`.
    pub fn remove_by_ids(&mut self, ids: &[String]) {
        for id in ids {
            self.unregister(id);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend_over_opaque_endpoints_and_mid_alpha() {
        let bg = [100, 150, 200, 255];
        assert_eq!(blend_over_opaque([10, 20, 30, 0], bg), [100, 150, 200, 255]);
        assert_eq!(blend_over_opaque([10, 20, 30, 255], bg), [10, 20, 30, 255]);
        let mid = blend_over_opaque([200, 50, 100, 128], [100, 150, 200, 255]);
        assert_eq!(mid[3], 255);
        assert!((mid[0] as i16 - 150).abs() <= 1);
        assert!((mid[1] as i16 - 100).abs() <= 1);
        assert!((mid[2] as i16 - 150).abs() <= 1);
    }

    #[test]
    fn derived_borders_are_opaque_and_monotonically_ordered() {
        let light = ThemeSpec::saier_light();
        let l_div = light.divider_color();
        let l_sub = light.border_subtle_color();
        let l_ctl = light.border_control_color();
        let l_hov = light.border_control_hover_color();
        for c in [l_div, l_sub, l_ctl, l_hov] {
            assert_eq!(c[3], 255);
            assert!(
                c[0] >= 170,
                "light border should stay neutral-light, got {c:?}"
            );
        }
        assert!(
            l_sub[0] > l_div[0],
            "subtle border should be softer than divider"
        );
        assert!(
            l_div[0] > l_ctl[0],
            "control border should be slightly crisper than divider"
        );
        assert!(
            l_ctl[0] > l_hov[0],
            "hover border should be darker than static control border"
        );

        let dark = ThemeSpec::saier_dark();
        let d_div = dark.divider_color();
        let d_sub = dark.border_subtle_color();
        let d_ctl = dark.border_control_color();
        let d_hov = dark.border_control_hover_color();
        for c in [d_div, d_sub, d_ctl, d_hov] {
            assert_eq!(c[3], 255);
            assert!(
                c[0] > dark.panel_bg[0],
                "dark border should lift above panel_bg"
            );
        }
        assert!(d_ctl[0] > d_div[0]);
        assert!(d_hov[0] > d_ctl[0]);

        let warm = ThemeSpec {
            id: "warm".to_owned(),
            name: "Warm".to_owned(),
            is_dark: false,
            panel_bg: [0xf4, 0xee, 0xe3, 255],
            toolbar_bg: [0xeb, 0xe3, 0xd5, 255],
            control_bg: [0xff, 0xfd, 0xf9, 255],
            control_hover: [0xf3, 0xec, 0xe0, 255],
            border: [72, 54, 34, 38],
            text_primary: [0x2d, 0x24, 0x1c, 255],
            text_muted: [0x75, 0x67, 0x58, 255],
            accent: [0xd9, 0x6b, 0x38, 255],
            accent_fill: [0xd9, 0x6b, 0x38, 42],
            canvas_backdrop: [0xd5, 0xcc, 0xbd, 255],
            shadow_color: [45, 32, 18, 42],
            panel_radius: 10,
            control_radius: 6,
            shadow_blur: 16,
        };
        assert_eq!(warm.divider_color()[3], 255);
        assert_eq!(warm.border_subtle_color()[3], 255);
        assert_eq!(warm.border_control_color()[3], 255);
        assert_eq!(warm.border_control_hover_color()[3], 255);
    }

    #[test]
    fn theme_spec_json_round_trip_preserves_tokens() {
        let orig = ThemeSpec::saier_light();
        let json = orig.to_json_pretty().expect("serialize theme");
        let parsed = ThemeSpec::from_json(&json).expect("deserialize theme");
        assert_eq!(parsed, orig);
        let clear = orig.clear_color_srgb_f32();
        assert!((clear[0] - (0xf2 as f32 / 255.0)).abs() < 1e-6);
        assert_eq!(clear[3], 1.0);
    }
}
