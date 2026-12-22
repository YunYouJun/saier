use saier_brush::BrushTextureKind;
use saier_scene::{BlendMode, SemanticRole};
use serde::{Deserialize, Serialize};

use crate::controller::ActiveTool;
use crate::keymap::{KeyCommand, KeymapPreset};

/// Supported UI & studio status display languages.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Locale {
    #[default]
    En,
    ZhCn,
}

impl Locale {
    /// Parses a BCP-47 / POSIX locale tag (e.g. `"zh-CN"`, `"zh_TW.UTF-8"`, `"en-US"`).
    #[must_use]
    pub fn from_tag(tag: &str) -> Option<Self> {
        let lower = tag.trim().to_ascii_lowercase();
        if lower.is_empty() || lower == "c" || lower == "posix" || lower == "c.utf-8" {
            return None;
        }
        if lower.starts_with("zh") {
            Some(Self::ZhCn)
        } else if lower.starts_with("en") {
            Some(Self::En)
        } else {
            None
        }
    }

    /// Detects the active OS/process locale, falling back cleanly to English (`En`).
    #[must_use]
    pub fn detect_system() -> Self {
        if let Ok(override_lang) = std::env::var("SAIER_LANG") {
            if let Some(loc) = Self::from_tag(&override_lang) {
                return loc;
            }
        }

        for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(val) = std::env::var(key) {
                let lower = val.trim().to_ascii_lowercase();
                if lower.is_empty() || lower == "c" || lower == "posix" || lower == "c.utf-8" {
                    continue;
                }
                if lower.starts_with("zh") {
                    return Self::ZhCn;
                }
                return Self::En;
            }
        }

        #[cfg(target_os = "macos")]
        {
            if let Some(loc) = detect_macos_locale() {
                return loc;
            }
        }

        #[cfg(target_os = "windows")]
        {
            if let Some(loc) = detect_windows_locale() {
                return loc;
            }
        }

        Self::En
    }

    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::En => "en-US",
        }
    }

    #[must_use]
    pub const fn short_badge(self) -> &'static str {
        match self {
            Self::ZhCn => "中文",
            Self::En => "EN",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::ZhCn => "简体中文",
            Self::En => "English",
        }
    }

    #[must_use]
    pub const fn toggle(self) -> Self {
        match self {
            Self::ZhCn => Self::En,
            Self::En => Self::ZhCn,
        }
    }

    #[must_use]
    pub const fn app_name(self) -> &'static str {
        match self {
            Self::ZhCn => crate::APP_NAME_ZH,
            Self::En => crate::APP_NAME_EN,
        }
    }

    #[must_use]
    pub const fn pick<'a>(self, zh: &'a str, en: &'a str) -> &'a str {
        match self {
            Self::ZhCn => zh,
            Self::En => en,
        }
    }
}

#[cfg(target_os = "macos")]
fn detect_macos_locale() -> Option<Locale> {
    if let Ok(out) = std::process::Command::new("defaults")
        .args(["read", "-g", "AppleLanguages"])
        .output()
    {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                let trimmed = line.trim().trim_matches(|c| c == ',' || c == '"');
                if trimmed.is_empty() || trimmed == "(" || trimmed == ")" {
                    continue;
                }
                if let Some(loc) = Locale::from_tag(trimmed) {
                    return Some(loc);
                }
                return Some(Locale::En);
            }
        }
    }
    if let Ok(out) = std::process::Command::new("defaults")
        .args(["read", "-g", "AppleLocale"])
        .output()
    {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(loc) = Locale::from_tag(&text) {
                return Some(loc);
            }
        }
    }
    None
}

#[cfg(any(target_os = "windows", test))]
const fn locale_from_windows_lang_id(lang_id: u16) -> Option<Locale> {
    if lang_id == 0 {
        return None;
    }
    // Primary language ID occupies the low 10 bits; LANG_CHINESE = 0x04.
    if (lang_id & 0x03FF) == 0x04 {
        Some(Locale::ZhCn)
    } else {
        Some(Locale::En)
    }
}

#[cfg(target_os = "windows")]
fn detect_windows_locale() -> Option<Locale> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
        fn GetUserDefaultLocaleName(lp_locale_name: *mut u16, cch_locale_name: i32) -> i32;
    }

    // Prioritize Windows Display/UI Language so a regional date/number format
    // does not override the user's chosen UI language.
    let lang_id = unsafe { GetUserDefaultUILanguage() };
    if let Some(loc) = locale_from_windows_lang_id(lang_id) {
        return Some(loc);
    }

    let mut buf = [0u16; 85];
    let len = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    if let Ok(len_usize) = usize::try_from(len) {
        if len_usize > 1 && len_usize <= buf.len() {
            let tag = String::from_utf16_lossy(&buf[..len_usize]);
            let tag = tag.trim_end_matches('\0');
            if let Some(loc) = Locale::from_tag(tag) {
                return Some(loc);
            }
        }
    }

    None
}

#[must_use]
pub const fn tool_label(locale: Locale, tool: ActiveTool) -> &'static str {
    match locale {
        Locale::ZhCn => tool.label_zh(),
        Locale::En => match tool {
            ActiveTool::Pen => "Pen",
            ActiveTool::BinaryPen => "Binary",
            ActiveTool::Pencil => "Pencil",
            ActiveTool::Marker => "Marker",
            ActiveTool::Watercolor => "Watercolor",
            ActiveTool::Airbrush => "Airbrush",
            ActiveTool::Smudge => "Smudge",
            ActiveTool::Blur => "Blur",
            ActiveTool::Liquify => "Liquify",
            ActiveTool::Eraser => "Eraser",
            ActiveTool::FloodFill => "Bucket",
            ActiveTool::LassoFill => "Lasso Fill",
            ActiveTool::VectorIntersectionEraser => "Vec Eraser",
            ActiveTool::VectorCurve => "Curve",
            ActiveTool::VectorLine => "Line",
            ActiveTool::VectorEdit => "Anchor Edit",
            ActiveTool::VectorPressure => "Weight Edit",
            ActiveTool::Gradient => "Gradient",
            ActiveTool::Text => "Text",
            ActiveTool::Eyedropper => "Eyedropper",
            ActiveTool::SelectRect => "Marquee",
            ActiveTool::SelectEllipse => "Ellipse",
            ActiveTool::SelectLasso => "Lasso",
            ActiveTool::MagicWand => "Wand",
            ActiveTool::SelectionPen => "Sel Pen",
            ActiveTool::SelectionEraser => "Sel Erase",
        },
    }
}

#[must_use]
pub const fn texture_label(locale: Locale, kind: BrushTextureKind) -> &'static str {
    match locale {
        Locale::ZhCn => kind.label_zh(),
        Locale::En => kind.label_en(),
    }
}

#[must_use]
pub const fn blend_label(locale: Locale, mode: BlendMode) -> &'static str {
    match locale {
        Locale::ZhCn => match mode {
            BlendMode::Normal => "正常",
            BlendMode::Multiply => "正片叠底",
            BlendMode::Screen => "滤色",
            BlendMode::Overlay => "叠加",
            BlendMode::AddGlow => "发光",
            BlendMode::Erase => "擦除",
            BlendMode::Darken => "变暗",
            BlendMode::Lighten => "变亮",
            BlendMode::ColorDodge => "颜色减淡",
            BlendMode::ColorBurn => "颜色加深",
            BlendMode::LinearBurn => "线性加深",
            BlendMode::SoftLight => "柔光",
            BlendMode::HardLight => "强光",
            BlendMode::ShadeShine => "明暗",
            BlendMode::Shade => "阴影(Shd)",
            BlendMode::Shine => "高光(Shn)",
            BlendMode::BinaryColor => "二值色彩",
            BlendMode::PassThrough => "穿透",
            BlendMode::Hue => "色相",
            BlendMode::Saturation => "饱和度",
            BlendMode::Color => "颜色",
            BlendMode::Luminosity => "明度",
        },
        Locale::En => match mode {
            BlendMode::Normal => "Normal",
            BlendMode::Multiply => "Multiply",
            BlendMode::Screen => "Screen",
            BlendMode::Overlay => "Overlay",
            BlendMode::AddGlow => "Add (Glow)",
            BlendMode::Erase => "Erase",
            BlendMode::Darken => "Darken",
            BlendMode::Lighten => "Lighten",
            BlendMode::ColorDodge => "Color Dodge",
            BlendMode::ColorBurn => "Color Burn",
            BlendMode::LinearBurn => "Linear Burn",
            BlendMode::SoftLight => "Soft Light",
            BlendMode::HardLight => "Hard Light",
            BlendMode::ShadeShine => "Shade/Shine",
            BlendMode::Shade => "Shade",
            BlendMode::Shine => "Shine",
            BlendMode::BinaryColor => "Binary Color",
            BlendMode::PassThrough => "Pass Through",
            BlendMode::Hue => "Hue",
            BlendMode::Saturation => "Saturation",
            BlendMode::Color => "Color",
            BlendMode::Luminosity => "Luminosity",
        },
    }
}

#[must_use]
pub const fn role_label(locale: Locale, role: SemanticRole) -> &'static str {
    match locale {
        Locale::ZhCn => match role {
            SemanticRole::LineArt => "线稿",
            SemanticRole::BaseColor => "底色",
            SemanticRole::Shadow => "阴影",
            SemanticRole::Highlight => "高光",
            SemanticRole::Background => "背景",
            SemanticRole::AiDraft => "AI草稿",
            SemanticRole::Reference => "参考",
            SemanticRole::Unspecified => "",
        },
        Locale::En => match role {
            SemanticRole::LineArt => "Line Art",
            SemanticRole::BaseColor => "Base",
            SemanticRole::Shadow => "Shadow",
            SemanticRole::Highlight => "Highlight",
            SemanticRole::Background => "BG",
            SemanticRole::AiDraft => "AI Draft",
            SemanticRole::Reference => "Ref",
            SemanticRole::Unspecified => "",
        },
    }
}

#[must_use]
pub const fn keymap_preset_label(locale: Locale, preset: KeymapPreset) -> &'static str {
    match locale {
        Locale::ZhCn => preset.label_zh(),
        Locale::En => preset.label_en(),
    }
}

#[must_use]
pub const fn key_command_label(locale: Locale, cmd: KeyCommand) -> &'static str {
    match locale {
        Locale::ZhCn => cmd.label_zh(),
        Locale::En => cmd.label_en(),
    }
}

#[must_use]
pub fn theme_display_name(locale: Locale, id: &str, fallback: &str) -> String {
    match (locale, id) {
        (Locale::ZhCn, "saier_dark") => "暗夜墨画 (默认暗色)".to_owned(),
        (Locale::ZhCn, "saier_light") => "素白画板 (默认亮色)".to_owned(),
        (Locale::ZhCn, "saier_atelier_warm") => "暖色画室 (扩展皮肤)".to_owned(),
        (Locale::En, "saier_dark") => "Studio Dark (Default)".to_owned(),
        (Locale::En, "saier_light") => "Daylight Paper (Light)".to_owned(),
        (Locale::En, "saier_atelier_warm") => "Warm Atelier (Plugin)".to_owned(),
        _ => fallback.to_owned(),
    }
}

#[must_use]
pub fn plugin_name(locale: Locale, plugin_id: &str, fallback: &str) -> String {
    match (locale, plugin_id) {
        (Locale::En, "sai2_line_extract") => "SAI2 Line Art Extractor".to_owned(),
        (Locale::En, "saier_studio_pack") => "Watercolor & Atelier Pack".to_owned(),
        (Locale::En, "saier_workflow_macros") => "Illustration Macros & Finishing".to_owned(),
        (Locale::En, "saier_print_mockup") => "3D Print Mockup & Foil (Blender)".to_owned(),
        (Locale::En, "saier_watermark") => "One-Click & Invisible Watermark".to_owned(),
        _ => fallback.to_owned(),
    }
}

#[must_use]
pub fn plugin_description(locale: Locale, plugin_id: &str, fallback: &str) -> String {
    match (locale, plugin_id) {
        (Locale::En, "sai2_line_extract") => {
            "Converts white paper background into clean transparent alpha for coloring".to_owned()
        }
        (Locale::En, "saier_studio_pack") => {
            "Adds Cold Press / Charcoal paper presets and the Warm Atelier theme skin".to_owned()
        }
        (Locale::En, "saier_workflow_macros") => {
            "One-click lineart/base/shadow layer stack macro, cinematic finishing, and manga screentone".to_owned()
        }
        (Locale::En, "saier_print_mockup") => {
            "Render folded flyers, double-sided cards, and acrylic stands with metallic foil & spot UV via local Blender (zero app bloat)".to_owned()
        }
        (Locale::En, "saier_watermark") => {
            "Add undoable visible text watermarks (corners, center, diagonal tile) and cross-platform SWM1 invisible blind watermarks".to_owned()
        }
        _ => fallback.to_owned(),
    }
}

#[must_use]
pub fn plugin_action_label(
    locale: Locale,
    plugin_id: &str,
    action_id: &str,
    fallback: &str,
) -> String {
    match (locale, plugin_id, action_id) {
        (Locale::En, "sai2_line_extract", "luminance_to_alpha") => {
            "Luminance to Opacity".to_owned()
        }
        (Locale::En, "sai2_line_extract", "auto_contrast_ink") => "Deepen Ink Contrast".to_owned(),
        (Locale::En, "saier_studio_pack", "preset_cold_press_watercolor") => {
            "Cold Press Watercolor".to_owned()
        }
        (Locale::En, "saier_studio_pack", "preset_charcoal_sketch") => "Charcoal Sketch".to_owned(),
        (Locale::En, "saier_workflow_macros", "setup_lineart_color_stack") => {
            "Lineart + Base + Shadow Stack".to_owned()
        }
        (Locale::En, "saier_workflow_macros", "cinematic_finishing") => {
            "Cinematic Finishing".to_owned()
        }
        (Locale::En, "saier_workflow_macros", "manga_screentone") => "Manga Screentone".to_owned(),
        (Locale::En, "saier_print_mockup", "setup_print_mockup_stack") => {
            "Create Front/Back + Foil Layer Stack".to_owned()
        }
        (Locale::En, "saier_print_mockup", "render_blender_mockup") => {
            "Render 3D Mockup in Blender".to_owned()
        }
        (Locale::En, "saier_print_mockup", "install_blender_lts") => {
            "One-Click Install Blender LTS".to_owned()
        }
        (Locale::En, "saier_print_mockup", "open_blender_bridge") => {
            "Launch Blender Live Bridge".to_owned()
        }
        (Locale::En, "saier_watermark", "quick_visible_watermark") => {
            "Quick Visible Watermark".to_owned()
        }
        (Locale::En, "saier_watermark", "embed_invisible_watermark") => {
            "Embed Invisible Watermark (SWM1)".to_owned()
        }
        (Locale::En, "saier_watermark", "extract_invisible_watermark") => {
            "Detect / Extract Invisible Watermark".to_owned()
        }
        _ => fallback.to_owned(),
    }
}

#[must_use]
pub fn plugin_action_description(
    locale: Locale,
    plugin_id: &str,
    action_id: &str,
    fallback: &str,
) -> String {
    match (locale, plugin_id, action_id) {
        (Locale::En, "sai2_line_extract", "luminance_to_alpha") => {
            "Classic SAI filter: removes white background while keeping dark ink opaque".to_owned()
        }
        (Locale::En, "sai2_line_extract", "auto_contrast_ink") => {
            "Boosts gray line contrast and ink density".to_owned()
        }
        (Locale::En, "saier_studio_pack", "preset_cold_press_watercolor") => {
            "Selects Watercolor + Cold Press Paper texture (55%)".to_owned()
        }
        (Locale::En, "saier_studio_pack", "preset_charcoal_sketch") => {
            "Selects Pencil + Charcoal Grain texture (72%)".to_owned()
        }
        (Locale::En, "saier_workflow_macros", "setup_lineart_color_stack") => {
            "Creates Base Color, clipped Multiply Shadow, and Multiply Lineart layers in one undo step".to_owned()
        }
        (Locale::En, "saier_workflow_macros", "cinematic_finishing") => {
            "Applies tunable chromatic aberration, film grain, and contrast in one undo step".to_owned()
        }
        (Locale::En, "saier_workflow_macros", "manga_screentone") => {
            "Converts the active raster layer into angled halftone screentone dots".to_owned()
        }
        (Locale::En, "saier_print_mockup", "setup_print_mockup_stack") => {
            "Creates Front, Back (hidden), Foil Mask, and Spot UV Mask layers in one undo step".to_owned()
        }
        (Locale::En, "saier_print_mockup", "render_blender_mockup") => {
            "Exports artwork and foil/UV masks to headless Blender for PNG, turntable MP4, USDZ, or .blend output".to_owned()
        }
        (Locale::En, "saier_print_mockup", "install_blender_lts") => {
            "Downloads standalone Blender LTS into the app folder (no admin needed) and installs the bridge add-on".to_owned()
        }
        (Locale::En, "saier_print_mockup", "open_blender_bridge") => {
            "Launches external Blender pre-wired to Saier's local live bridge server".to_owned()
        }
        (Locale::En, "saier_watermark", "quick_visible_watermark") => {
            "Creates an undoable top watermark layer without modifying the original artwork".to_owned()
        }
        (Locale::En, "saier_watermark", "embed_invisible_watermark") => {
            "Embeds a blind copyright payload into 8x8 mid-frequency DCT blocks (interoperable with Web PNG exports)".to_owned()
        }
        (Locale::En, "saier_watermark", "extract_invisible_watermark") => {
            "Scans the composited canvas for an SWM1 blind watermark (survives 8px-aligned crops)".to_owned()
        }
        _ => fallback.to_owned(),
    }
}

#[must_use]
pub fn component_description(locale: Locale, component_id: &str, fallback: &str) -> String {
    match (locale, component_id) {
        (Locale::En, "ffmpeg") => {
            "Optional H.264/HEVC timelapse video encoder (falls back to OS encoder when removed)"
                .to_owned()
        }
        (Locale::En, "blender") => {
            "Optional external 3D clay & camera live bridge engine (on-demand, keeps app lightweight)"
                .to_owned()
        }
        _ => fallback.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_lang_id_maps_chinese_and_fallbacks() {
        assert_eq!(locale_from_windows_lang_id(0x0804), Some(Locale::ZhCn));
        assert_eq!(locale_from_windows_lang_id(0x0404), Some(Locale::ZhCn));
        assert_eq!(locale_from_windows_lang_id(0x0409), Some(Locale::En));
        assert_eq!(locale_from_windows_lang_id(0x0411), Some(Locale::En));
        assert_eq!(locale_from_windows_lang_id(0), None);
    }
}
