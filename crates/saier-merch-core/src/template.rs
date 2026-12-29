//! Cross-platform print & merchandise template specification and deterministic geometry helpers.
//!
//! Mirrors `schemas/print-template.v1.json` and `packages/print/src/printTemplate.ts` using `f64`
//! so outputs match TypeScript IEEE-754 numbers.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::OnceLock;

/// Current schema tag for [`PrintTemplateSpec`].
pub const PRINT_TEMPLATE_SCHEMA: &str = "saier.print-template.v1";

/// Millimeters per inch (exact international definition).
pub const MM_PER_INCH: f64 = 25.4;

/// High-level merchandise/print product category.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PrintTemplateCategory {
    #[default]
    Badge,
    Book,
    Acrylic,
    Paper,
}

/// Outer trim contour shape of a print/merchandise item.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PrintTemplateShape {
    #[default]
    Rect,
    RoundedRect,
    Circle,
    Heart,
}

/// Semantic role of a non-destructive print template guide path.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrintGuideRole {
    Bleed,
    Trim,
    Safe,
    Fold,
    Punch,
    Slot,
}

/// Recommended soft-proof ICC profile identifier.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum PrintSoftProofProfile {
    #[serde(rename = "off")]
    Off,
    #[default]
    #[serde(rename = "japan_color_2001_coated", alias = "japan_color2001_coated")]
    JapanColor2001Coated,
    #[serde(rename = "fogra39_coated")]
    Fogra39Coated,
    #[serde(rename = "swop_v2_coated")]
    SwopV2Coated,
    #[serde(rename = "uncoated_newsprint")]
    UncoatedNewsprint,
}

/// Optional circular keychain punch hole measured from the top edge of the trim box.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PunchHoleSpec {
    pub offset_top_mm: f64,
    pub diameter_mm: f64,
}

/// Outer contour cutting strategy decoupled from product category.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PrintCutMode {
    #[default]
    Fixed,
    Alpha,
}

/// Optional per-template die-cut capability policy persisted on [`PrintTemplateSpec`].
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrintCutPolicy {
    pub default_mode: PrintCutMode,
    pub allow_alpha: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub margin_mm: Option<f64>,
}

/// Optional acrylic standee base insertion slot centered on the bottom trim edge.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StandeeSlotSpec {
    pub width_mm: f64,
    pub height_mm: f64,
}

/// Document-level non-destructive print/merchandise template metadata.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrintTemplateSpec {
    #[serde(default = "default_schema")]
    pub schema: String,
    pub id: String,
    pub name_zh: String,
    pub name_en: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note_zh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note_en: Option<String>,
    #[serde(default)]
    pub category: PrintTemplateCategory,
    #[serde(default)]
    pub shape: PrintTemplateShape,
    pub trim_width_mm: f64,
    pub trim_height_mm: f64,
    #[serde(default)]
    pub bleed_mm: f64,
    #[serde(default)]
    pub safe_margin_mm: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub safe_margin_bottom_mm: Option<f64>,
    #[serde(default)]
    pub corner_radius_mm: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spine_width_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub punch_hole_mm: Option<PunchHoleSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standee_slot_mm: Option<StandeeSlotSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut_policy: Option<PrintCutPolicy>,
    #[serde(default = "default_dpi")]
    pub dpi: f64,
    #[serde(default)]
    pub transparent_background: bool,
    #[serde(default)]
    pub recommended_soft_proof: PrintSoftProofProfile,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub show_trim_mask: bool,
    #[serde(default = "default_mask_opacity")]
    pub mask_opacity: f64,
}

fn default_schema() -> String {
    PRINT_TEMPLATE_SCHEMA.to_owned()
}

const fn default_dpi() -> f64 {
    350.0
}

const fn default_true() -> bool {
    true
}

const fn default_mask_opacity() -> f64 {
    0.42
}

/// Catalog-only UI grouping and synonym search metadata (never persisted inside [`PrintTemplateSpec`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrintTemplateCatalogMeta {
    pub family_id: String,
    pub family_name_zh: String,
    pub family_name_en: String,
    pub variant_label_zh: String,
    pub variant_label_en: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub sort_order: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_family_default: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended_motion: Option<String>,
}

#[derive(Deserialize)]
struct CatalogFile {
    entries: HashMap<String, PrintTemplateCatalogMeta>,
}

fn builtin_catalog_map() -> &'static HashMap<String, PrintTemplateCatalogMeta> {
    static MAP: OnceLock<HashMap<String, PrintTemplateCatalogMeta>> = OnceLock::new();
    MAP.get_or_init(|| {
        let raw = include_str!("../../../schemas/print-template-catalog.v1.json");
        serde_json::from_str::<CatalogFile>(raw)
            .expect("invalid schemas/print-template-catalog.v1.json")
            .entries
    })
}

/// Built-in preset paired with its recommended canvas pixel size and catalog metadata.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrintTemplatePreset {
    pub spec: PrintTemplateSpec,
    pub recommended_width_px: u32,
    pub recommended_height_px: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog: Option<PrintTemplateCatalogMeta>,
}

/// Vector guide polyline in document coordinates.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrintGuidePath {
    pub role: PrintGuideRole,
    pub closed: bool,
    pub points_doc: Vec<[f64; 2]>,
}

/// Complete resolved geometry for a template at a given canvas size.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrintTemplateGeometry {
    pub canvas_size: [u32; 2],
    pub trim_mask_loop_doc: Vec<[f64; 2]>,
    pub guides: Vec<PrintGuidePath>,
}

/// Single SVG guide path entry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrintGuideSvgPath {
    pub role: PrintGuideRole,
    pub d: String,
}

/// SVG representation of the trim mask and guide strokes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrintTemplateSvgData {
    pub mask_path: String,
    pub guides: Vec<PrintGuideSvgPath>,
}

fn clamp_finite(value: f64, min: f64, max: f64, fallback: f64) -> f64 {
    if !value.is_finite() {
        fallback
    } else {
        value.clamp(min, max)
    }
}

/// JavaScript-compatible `Math.round(x)` (half rounds toward `+infinity`).
#[inline]
pub(crate) fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// Convert millimeters to pixels at the given DPI.
#[must_use]
pub fn mm_to_px(mm: f64, dpi: f64) -> f64 {
    if !mm.is_finite() || !dpi.is_finite() || dpi <= 0.0 {
        0.0
    } else {
        (mm * dpi) / MM_PER_INCH
    }
}

/// Total physical width of the sheet in millimeters (including bleed and optional spine spread).
#[must_use]
pub fn print_template_total_width_mm(spec: &PrintTemplateSpec) -> f64 {
    let spine = spec.spine_width_mm.filter(|v| *v > 0.0).unwrap_or(0.0);
    let content_w = if spine > 0.0 {
        spec.trim_width_mm * 2.0 + spine
    } else {
        spec.trim_width_mm
    };
    content_w + spec.bleed_mm * 2.0
}

/// Total physical height of the sheet in millimeters (including top and bottom bleed).
#[must_use]
pub fn print_template_total_height_mm(spec: &PrintTemplateSpec) -> f64 {
    spec.trim_height_mm + spec.bleed_mm * 2.0
}

/// Resolve the effective cut policy for `spec`, defaulting legacy acrylic specs to alpha die-cut
/// and all other categories (including `paper_clear_card`) to fixed template trim.
#[must_use]
pub fn effective_cut_policy(spec: &PrintTemplateSpec) -> PrintCutPolicy {
    if let Some(p) = spec.cut_policy {
        return PrintCutPolicy {
            default_mode: p.default_mode,
            allow_alpha: p.allow_alpha,
            margin_mm: p
                .margin_mm
                .filter(|v| v.is_finite())
                .map(|v| v.clamp(0.5, 20.0)),
        };
    }
    if spec.category == PrintTemplateCategory::Acrylic {
        PrintCutPolicy {
            default_mode: PrintCutMode::Alpha,
            allow_alpha: true,
            margin_mm: None,
        }
    } else {
        PrintCutPolicy {
            default_mode: PrintCutMode::Fixed,
            allow_alpha: false,
            margin_mm: None,
        }
    }
}

/// Returns `true` if `spec` permits automatic alpha-silhouette die-cut contour extraction.
#[must_use]
pub fn spec_allows_alpha_die_cut(spec: &PrintTemplateSpec) -> bool {
    effective_cut_policy(spec).allow_alpha
}

/// Returns `true` if `spec` is a white-border die-cut paper sticker.
#[must_use]
pub fn is_die_cut_sticker(spec: &PrintTemplateSpec) -> bool {
    spec.category == PrintTemplateCategory::Paper && spec_allows_alpha_die_cut(spec)
}

/// Clamp and normalize a template spec to safe physical bounds.
#[must_use]
pub fn sanitize_print_template_spec(spec: &PrintTemplateSpec) -> PrintTemplateSpec {
    let trim_w = clamp_finite(spec.trim_width_mm, 5.0, 2000.0, 58.0);
    let trim_h = clamp_finite(spec.trim_height_mm, 5.0, 2000.0, 58.0);
    let bleed = clamp_finite(spec.bleed_mm, 0.0, 100.0, 0.0);
    let safe_max = (trim_w.min(trim_h) * 0.45).max(0.0);
    let safe = clamp_finite(spec.safe_margin_mm, 0.0, safe_max, 0.0);
    let safe_bottom = spec
        .safe_margin_bottom_mm
        .map(|b| clamp_finite(b, 0.0, (trim_h * 0.45).max(0.0), safe));
    let corner_max = (trim_w.min(trim_h) * 0.5).max(0.0);
    let corner = clamp_finite(spec.corner_radius_mm, 0.0, corner_max, 0.0);
    let spine = spec
        .spine_width_mm
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| clamp_finite(v, 0.5, 200.0, 5.0));
    let punch = spec.punch_hole_mm.map(|p| PunchHoleSpec {
        offset_top_mm: clamp_finite(p.offset_top_mm, 0.0, trim_h * 0.5, 4.0),
        diameter_mm: clamp_finite(p.diameter_mm, 0.5, 100.0, 3.0),
    });
    let slot = spec.standee_slot_mm.map(|s| StandeeSlotSpec {
        width_mm: clamp_finite(s.width_mm, 1.0, trim_w, 30.0),
        height_mm: clamp_finite(s.height_mm, 0.5, 100.0, 3.0),
    });
    let cut_policy = spec.cut_policy.map(|p| PrintCutPolicy {
        default_mode: p.default_mode,
        allow_alpha: p.allow_alpha,
        margin_mm: p
            .margin_mm
            .filter(|v| v.is_finite())
            .map(|v| clamp_finite(v, 0.5, 20.0, 2.0)),
    });
    let dpi = clamp_finite(spec.dpi, 72.0, 2400.0, 350.0);
    let mask_opacity = clamp_finite(spec.mask_opacity, 0.0, 0.95, 0.42);

    let trim_opt = |v: &Option<String>| {
        v.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };

    let id = spec.id.trim();
    let name_zh = spec.name_zh.trim();
    let name_en = spec.name_en.trim();

    PrintTemplateSpec {
        schema: PRINT_TEMPLATE_SCHEMA.to_owned(),
        id: if id.is_empty() {
            "custom_print".to_owned()
        } else {
            id.to_owned()
        },
        name_zh: if name_zh.is_empty() {
            "自定义制品".to_owned()
        } else {
            name_zh.to_owned()
        },
        name_en: if name_en.is_empty() {
            "Custom Print".to_owned()
        } else {
            name_en.to_owned()
        },
        note_zh: trim_opt(&spec.note_zh),
        note_en: trim_opt(&spec.note_en),
        category: spec.category,
        shape: spec.shape,
        trim_width_mm: trim_w,
        trim_height_mm: trim_h,
        bleed_mm: bleed,
        safe_margin_mm: safe,
        safe_margin_bottom_mm: safe_bottom,
        corner_radius_mm: corner,
        spine_width_mm: spine,
        punch_hole_mm: punch,
        standee_slot_mm: slot,
        cut_policy,
        dpi,
        transparent_background: spec.transparent_background,
        recommended_soft_proof: spec.recommended_soft_proof,
        visible: spec.visible,
        show_trim_mask: spec.show_trim_mask,
        mask_opacity,
    }
}

/// Resolve a clamped canvas pixel size suitable for interactive editing buffers.
#[must_use]
pub fn resolve_print_template_canvas_size(spec: &PrintTemplateSpec, max_dim: u32) -> [u32; 2] {
    let s = sanitize_print_template_spec(spec);
    let limit = max_dim.max(64) as f64;
    let w = js_round(clamp_finite(
        mm_to_px(print_template_total_width_mm(&s), s.dpi),
        64.0,
        limit,
        1024.0,
    )) as u32;
    let h = js_round(clamp_finite(
        mm_to_px(print_template_total_height_mm(&s), s.dpi),
        64.0,
        limit,
        1024.0,
    )) as u32;
    [w, h]
}

#[allow(clippy::too_many_arguments)]
fn make_preset(
    id: &str,
    name_zh: &str,
    name_en: &str,
    note_zh: &str,
    note_en: &str,
    category: PrintTemplateCategory,
    shape: PrintTemplateShape,
    trim_width_mm: f64,
    trim_height_mm: f64,
    bleed_mm: f64,
    safe_margin_mm: f64,
    safe_margin_bottom_mm: Option<f64>,
    corner_radius_mm: f64,
    spine_width_mm: Option<f64>,
    punch_hole_mm: Option<PunchHoleSpec>,
    standee_slot_mm: Option<StandeeSlotSpec>,
    dpi: f64,
    transparent_background: bool,
    recommended_soft_proof: PrintSoftProofProfile,
    show_trim_mask: bool,
) -> PrintTemplatePreset {
    let spec = sanitize_print_template_spec(&PrintTemplateSpec {
        schema: PRINT_TEMPLATE_SCHEMA.to_owned(),
        id: id.to_owned(),
        name_zh: name_zh.to_owned(),
        name_en: name_en.to_owned(),
        note_zh: Some(note_zh.to_owned()),
        note_en: Some(note_en.to_owned()),
        category,
        shape,
        trim_width_mm,
        trim_height_mm,
        bleed_mm,
        safe_margin_mm,
        safe_margin_bottom_mm,
        corner_radius_mm,
        spine_width_mm,
        punch_hole_mm,
        standee_slot_mm,
        cut_policy: None,
        dpi,
        transparent_background,
        recommended_soft_proof,
        visible: true,
        show_trim_mask,
        mask_opacity: 0.42,
    });
    let [recommended_width_px, recommended_height_px] =
        resolve_print_template_canvas_size(&spec, 16_384);
    let catalog = builtin_catalog_map().get(&spec.id).cloned();
    PrintTemplatePreset {
        spec,
        recommended_width_px,
        recommended_height_px,
        catalog,
    }
}

/// Canonical 28 built-in merchandise/print templates mirroring `@saier/print`.
#[must_use]
pub fn builtin_print_templates() -> Vec<PrintTemplatePreset> {
    use PrintSoftProofProfile::{JapanColor2001Coated as JpCoated, Off};
    use PrintTemplateCategory::{Acrylic, Badge, Book, Paper};
    use PrintTemplateShape::{Circle, Heart, Rect, RoundedRect};

    vec![
        // === 1. Badge / Can Badge (6) ===
        make_preset(
            "badge_58_circle",
            "58mm 圆形吧唧",
            "58mm Round Badge",
            "含 6mm 卷边出血与 5mm 安全区，适合头像/半身",
            "6mm wrap bleed + 5mm inner safe zone",
            Badge,
            Circle,
            58.0,
            58.0,
            6.0,
            5.0,
            None,
            0.0,
            None,
            None,
            None,
            350.0,
            false,
            JpCoated,
            true,
        ),
        make_preset(
            "badge_44_circle",
            "44mm 小圆吧唧",
            "44mm Mini Round Badge",
            "小巧马口铁圆章，含 5.5mm 卷边出血与 4mm 安全区",
            "Compact round badge, 5.5mm wrap bleed + 4mm safe zone",
            Badge,
            Circle,
            44.0,
            44.0,
            5.5,
            4.0,
            None,
            0.0,
            None,
            None,
            None,
            350.0,
            false,
            JpCoated,
            true,
        ),
        make_preset(
            "badge_75_circle",
            "75mm 大圆吧唧",
            "75mm Round Badge",
            "含 6.5mm 卷边出血与 6mm 安全区，大尺寸双人/精致柄",
            "6.5mm wrap bleed + 6mm inner safe zone",
            Badge,
            Circle,
            75.0,
            75.0,
            6.5,
            6.0,
            None,
            0.0,
            None,
            None,
            None,
            350.0,
            false,
            JpCoated,
            true,
        ),
        make_preset(
            "badge_65x40_rect",
            "65×40mm 长方吧唧",
            "65×40mm Rect Badge",
            "圆角矩形徽章，含 6mm 包边出血与 4mm 安全区",
            "Rounded rectangle badge, 6mm wrap + 4mm safe",
            Badge,
            RoundedRect,
            65.0,
            40.0,
            6.0,
            4.0,
            None,
            4.0,
            None,
            None,
            None,
            350.0,
            false,
            JpCoated,
            true,
        ),
        make_preset(
            "badge_58_square",
            "58×58mm 方形吧唧",
            "58×58mm Square Badge",
            "圆角方形徽章，含 6mm 包边出血与 5mm 安全区",
            "Rounded square badge, 6mm wrap + 5mm safe",
            Badge,
            RoundedRect,
            58.0,
            58.0,
            6.0,
            5.0,
            None,
            5.0,
            None,
            None,
            None,
            350.0,
            false,
            JpCoated,
            true,
        ),
        make_preset(
            "badge_57x52_heart",
            "57×52mm 心形吧唧",
            "57×52mm Heart Badge",
            "含 6mm 包边出血与 5mm 内缩安全区，建议居中构图",
            "Heart wrap bleed 6mm + 5mm safe contour",
            Badge,
            Heart,
            57.0,
            52.0,
            6.0,
            5.0,
            None,
            0.0,
            None,
            None,
            None,
            350.0,
            false,
            JpCoated,
            true,
        ),
        // === 2. Book / Doujinshi (7) ===
        make_preset(
            "book_b5_color_page",
            "B5 彩页单页",
            "B5 Color Page",
            "JIS B5 182×257mm + 3mm 出血，350 DPI 彩印",
            "JIS B5 182×257mm + 3mm bleed at 350 DPI",
            Book,
            Rect,
            182.0,
            257.0,
            3.0,
            12.0,
            None,
            0.0,
            None,
            None,
            None,
            350.0,
            false,
            JpCoated,
            false,
        ),
        make_preset(
            "book_b5_manga_600",
            "B5 漫画黑白内页",
            "B5 Manga Page (600 DPI)",
            "JIS B5 600 DPI 线稿/网点规格，含 15mm 版心安全区",
            "JIS B5 600 DPI for crisp inks & screentones",
            Book,
            Rect,
            182.0,
            257.0,
            3.0,
            15.0,
            None,
            0.0,
            None,
            None,
            None,
            600.0,
            false,
            Off,
            false,
        ),
        make_preset(
            "book_b5_cover_spread",
            "B5 封面展开（含书脊）",
            "B5 Cover Spread",
            "封底 + 可调书脊(默认 5mm) + 封面 + 3mm 出血",
            "Back + adjustable spine (5mm) + Front + 3mm bleed",
            Book,
            Rect,
            182.0,
            257.0,
            3.0,
            10.0,
            None,
            0.0,
            Some(5.0),
            None,
            None,
            350.0,
            false,
            JpCoated,
            false,
        ),
        make_preset(
            "book_a5_page",
            "A5 内页单页",
            "A5 Inner Page",
            "ISO A5 148×210mm + 3mm 出血，轻小说/小册子常用",
            "ISO A5 148×210mm + 3mm bleed at 350 DPI",
            Book,
            Rect,
            148.0,
            210.0,
            3.0,
            10.0,
            None,
            0.0,
            None,
            None,
            None,
            350.0,
            false,
            JpCoated,
            false,
        ),
        make_preset(
            "book_a5_cover_spread",
            "A5 封面展开（含书脊）",
            "A5 Cover Spread",
            "封底 + 可调书脊(默认 5mm) + 封面 + 3mm 出血",
            "Back + adjustable spine (5mm) + Front + 3mm bleed",
            Book,
            Rect,
            148.0,
            210.0,
            3.0,
            10.0,
            None,
            0.0,
            Some(5.0),
            None,
            None,
            350.0,
            false,
            JpCoated,
            false,
        ),
        make_preset(
            "book_a4_artbook",
            "A4 画集单页",
            "A4 Artbook Page",
            "ISO A4 210×297mm + 3mm 出血，350 DPI 高清画册",
            "ISO A4 210×297mm + 3mm bleed at 350 DPI",
            Book,
            Rect,
            210.0,
            297.0,
            3.0,
            12.0,
            None,
            0.0,
            None,
            None,
            None,
            350.0,
            false,
            JpCoated,
            false,
        ),
        make_preset(
            "book_16k_page",
            "16开 内页单页",
            "16K Inner Page",
            "国内常见 16开 185×260mm + 3mm 出血",
            "16K 185×260mm + 3mm bleed at 350 DPI",
            Book,
            Rect,
            185.0,
            260.0,
            3.0,
            12.0,
            None,
            0.0,
            None,
            None,
            None,
            350.0,
            false,
            JpCoated,
            false,
        ),
        // === 3. Acrylic Standees & Keychains (4) ===
        make_preset(
            "acrylic_standee_10cm",
            "10cm 亚克力立牌",
            "10cm Acrylic Standee",
            "默认透明底，70×100mm 比例框 + 底部插槽参考",
            "Transparent BG, 70×100mm + bottom slot guide",
            Acrylic,
            Rect,
            70.0,
            100.0,
            4.0,
            3.0,
            None,
            0.0,
            None,
            None,
            Some(StandeeSlotSpec {
                width_mm: 24.0,
                height_mm: 3.0,
            }),
            350.0,
            true,
            JpCoated,
            false,
        ),
        make_preset(
            "acrylic_standee_15cm",
            "15cm 亚克力立牌",
            "15cm Acrylic Standee",
            "默认透明底，100×150mm 比例框 + 底部插槽参考",
            "Transparent BG, 100×150mm + bottom slot guide",
            Acrylic,
            Rect,
            100.0,
            150.0,
            5.0,
            4.0,
            None,
            0.0,
            None,
            None,
            Some(StandeeSlotSpec {
                width_mm: 30.0,
                height_mm: 3.5,
            }),
            350.0,
            true,
            JpCoated,
            false,
        ),
        make_preset(
            "acrylic_standee_18cm",
            "18cm 大立牌",
            "18cm Acrylic Standee",
            "默认透明底，120×180mm 大尺寸比例框 + 底部插槽",
            "Transparent BG, 120×180mm + bottom slot guide",
            Acrylic,
            Rect,
            120.0,
            180.0,
            5.0,
            5.0,
            None,
            0.0,
            None,
            None,
            Some(StandeeSlotSpec {
                width_mm: 36.0,
                height_mm: 4.0,
            }),
            350.0,
            true,
            JpCoated,
            false,
        ),
        make_preset(
            "acrylic_keychain_5cm",
            "5cm 亚克力挂件",
            "5cm Acrylic Keychain",
            "默认透明底，45×50mm + 顶部 Ø3mm 挂孔参考（适配自动刀模）",
            "Transparent BG, 45×50mm + top Ø3mm punch hole",
            Acrylic,
            RoundedRect,
            45.0,
            50.0,
            3.0,
            3.0,
            None,
            4.0,
            None,
            Some(PunchHoleSpec {
                offset_top_mm: 6.5,
                diameter_mm: 3.0,
            }),
            None,
            350.0,
            true,
            JpCoated,
            false,
        ),
        make_preset(
            "acrylic_keychain_6cm",
            "6cm 亚克力挂件",
            "6cm Acrylic Keychain",
            "默认透明底，50×60mm + 顶部 Ø3mm 挂孔参考",
            "Transparent BG, 50×60mm + top Ø3mm punch hole",
            Acrylic,
            RoundedRect,
            50.0,
            60.0,
            4.0,
            3.0,
            None,
            4.0,
            None,
            Some(PunchHoleSpec {
                offset_top_mm: 4.5,
                diameter_mm: 3.0,
            }),
            None,
            350.0,
            true,
            JpCoated,
            false,
        ),
        make_preset(
            "acrylic_keychain_8cm",
            "8cm 大亚克力挂件",
            "8cm Large Acrylic Keychain",
            "默认透明底，65×80mm + 顶部 Ø3mm 挂孔参考（适配自动刀模）",
            "Transparent BG, 65×80mm + top Ø3mm punch hole",
            Acrylic,
            RoundedRect,
            65.0,
            80.0,
            4.0,
            4.0,
            None,
            5.0,
            None,
            Some(PunchHoleSpec {
                offset_top_mm: 8.0,
                diameter_mm: 3.0,
            }),
            None,
            350.0,
            true,
            JpCoated,
            false,
        ),
        // === 4. Paper Goods / Cards / Tickets / Stickers (9) ===
        make_preset(
            "paper_postcard",
            "明信片 (100×148mm)",
            "Postcard (100×148mm)",
            "标准日规/常见明信片，3mm 出血 + 5mm 安全区",
            "Standard 100×148mm postcard, 3mm bleed",
            Paper,
            Rect,
            100.0,
            148.0,
            3.0,
            5.0,
            None,
            0.0,
            None,
            None,
            None,
            350.0,
            false,
            JpCoated,
            false,
        ),
        make_preset(
            "paper_shikishi_small",
            "小色纸 (120×135mm)",
            "Mini Shikishi (120×135mm)",
            "常见包边色纸尺寸，含 3mm 出血与 6mm 安全区",
            "Mini shikishi board, 3mm bleed + 6mm safe",
            Paper,
            Rect,
            120.0,
            135.0,
            3.0,
            6.0,
            None,
            0.0,
            None,
            None,
            None,
            350.0,
            false,
            JpCoated,
            false,
        ),
        make_preset(
            "paper_shikishi_long",
            "长条色纸 (140×210mm)",
            "Long Shikishi (140×210mm)",
            "竖幅展示色纸，含 3mm 出血与 6mm 安全区",
            "Long shikishi board, 3mm bleed + 6mm safe",
            Paper,
            Rect,
            140.0,
            210.0,
            3.0,
            6.0,
            None,
            0.0,
            None,
            None,
            None,
            350.0,
            false,
            JpCoated,
            false,
        ),
        make_preset(
            "paper_polaroid",
            "拍立得相卡 (54×86mm)",
            "Polaroid Card (54×86mm)",
            "圆角拍立得比例，含底部 16mm 宽白边安全参考",
            "54×86mm with 16mm Polaroid bottom border guide",
            Paper,
            RoundedRect,
            54.0,
            86.0,
            2.0,
            4.0,
            Some(16.0),
            2.0,
            None,
            None,
            None,
            350.0,
            false,
            JpCoated,
            false,
        ),
        make_preset(
            "paper_photocard_55x85",
            "饭制小卡 (55×85mm)",
            "Photocard (55×85mm)",
            "标准圆角饭制小卡，含 2mm 出血与 4mm 安全区",
            "55×85mm rounded photocard, 2mm bleed + 4mm safe",
            Paper,
            RoundedRect,
            55.0,
            85.0,
            2.0,
            4.0,
            None,
            3.0,
            None,
            None,
            None,
            350.0,
            false,
            JpCoated,
            false,
        ),
        make_preset(
            "paper_clear_card",
            "圆角透卡 (63×88mm)",
            "Clear Card (63×88mm)",
            "默认透明底，标准圆角卡牌比例 + 外围裁切遮罩",
            "Transparent BG, 63×88mm rounded card + mask",
            Paper,
            RoundedRect,
            63.0,
            88.0,
            2.0,
            4.0,
            None,
            3.0,
            None,
            None,
            None,
            350.0,
            true,
            JpCoated,
            true,
        ),
        make_preset(
            "paper_laser_ticket",
            "镭射票 / 票根 (70×200mm)",
            "Laser Ticket (70×200mm)",
            "长条票根规格，含 3mm 出血与 5mm 安全区",
            "Long ticket 70×200mm, 3mm bleed + 5mm safe",
            Paper,
            Rect,
            70.0,
            200.0,
            3.0,
            5.0,
            None,
            0.0,
            None,
            None,
            None,
            350.0,
            false,
            JpCoated,
            false,
        ),
        {
            let mut p = make_preset(
                "paper_sticker_5cm",
                "5cm 模切贴纸",
                "5cm Die-Cut Sticker",
                "白底随形模切贴纸，50×50mm，默认 2mm 等宽白边（支持 1/2/3mm）",
                "White vinyl die-cut sticker, 50×50mm, uniform 2mm border",
                Paper,
                RoundedRect,
                50.0,
                50.0,
                2.0,
                3.0,
                None,
                4.0,
                None,
                None,
                None,
                350.0,
                false,
                JpCoated,
                false,
            );
            p.spec.cut_policy = Some(PrintCutPolicy {
                default_mode: PrintCutMode::Alpha,
                allow_alpha: true,
                margin_mm: Some(2.0),
            });
            p
        },
        {
            let mut p = make_preset(
                "paper_sticker_7cm",
                "7cm 模切贴纸",
                "7cm Die-Cut Sticker",
                "白底随形模切贴纸，70×70mm，默认 2mm 等宽白边（支持 1/2/3mm）",
                "White vinyl die-cut sticker, 70×70mm, uniform 2mm border",
                Paper,
                RoundedRect,
                70.0,
                70.0,
                2.0,
                4.0,
                None,
                5.0,
                None,
                None,
                None,
                350.0,
                false,
                JpCoated,
                false,
            );
            p.spec.cut_policy = Some(PrintCutPolicy {
                default_mode: PrintCutMode::Alpha,
                allow_alpha: true,
                margin_mm: Some(2.0),
            });
            p
        },
    ]
}

/// Find a built-in template specification by ID.
#[must_use]
pub fn find_builtin_template(id: &str) -> Option<PrintTemplateSpec> {
    builtin_print_templates()
        .into_iter()
        .find(|p| p.spec.id == id)
        .map(|p| p.spec)
}

/// Find catalog metadata for a built-in template ID.
#[must_use]
pub fn find_builtin_template_catalog(id: &str) -> Option<PrintTemplateCatalogMeta> {
    builtin_catalog_map().get(id).cloned()
}

/// Build non-destructive bleed/trim/safe/fold/punch/slot geometry at the target canvas size.
#[must_use]
pub fn build_print_template_geometry(
    spec: &PrintTemplateSpec,
    canvas_size: [u32; 2],
) -> PrintTemplateGeometry {
    let s = sanitize_print_template_spec(spec);
    let w_u32 = canvas_size[0].max(1);
    let h_u32 = canvas_size[1].max(1);
    let w = w_u32 as f64;
    let h = h_u32 as f64;
    let total_w = print_template_total_width_mm(&s).max(1.0);
    let total_h = print_template_total_height_mm(&s).max(1.0);
    let sx = w / total_w;
    let sy = h / total_h;
    let px = |mm: f64| mm * sx;
    let py = |mm: f64| mm * sy;

    let bleed_x = px(s.bleed_mm);
    let bleed_y = py(s.bleed_mm);
    let trim_x = bleed_x;
    let trim_y = bleed_y;
    let trim_w = (w - bleed_x * 2.0).max(1.0);
    let trim_h = (h - bleed_y * 2.0).max(1.0);
    let corner_rx = px(s.corner_radius_mm);
    let corner_ry = py(s.corner_radius_mm);

    let shape_loop = |x: f64, y: f64, rw: f64, rh: f64, rx: f64, ry: f64| match s.shape {
        PrintTemplateShape::Rect => rect_loop(x, y, rw, rh),
        PrintTemplateShape::RoundedRect => rounded_rect_loop(x, y, rw, rh, rx, ry, 12),
        PrintTemplateShape::Circle => {
            ellipse_loop(x + rw * 0.5, y + rh * 0.5, rw * 0.5, rh * 0.5, 64)
        }
        PrintTemplateShape::Heart => heart_loop(x, y, rw, rh, 96),
    };

    let mut guides = vec![PrintGuidePath {
        role: PrintGuideRole::Bleed,
        closed: true,
        points_doc: shape_loop(0.0, 0.0, w, h, corner_rx + bleed_x, corner_ry + bleed_y),
    }];

    let trim_loop = shape_loop(trim_x, trim_y, trim_w, trim_h, corner_rx, corner_ry);
    guides.push(PrintGuidePath {
        role: PrintGuideRole::Trim,
        closed: true,
        points_doc: trim_loop.clone(),
    });

    if let Some(spine_mm) = s.spine_width_mm.filter(|v| *v > 0.0) {
        let single_page_w = px(s.trim_width_mm);
        let spine_w = px(spine_mm);
        let fold_left = trim_x + single_page_w;
        let fold_right = fold_left + spine_w;
        let fold_center = (fold_left + fold_right) * 0.5;

        guides.push(PrintGuidePath {
            role: PrintGuideRole::Fold,
            closed: false,
            points_doc: vec![[fold_left, 0.0], [fold_left, h]],
        });
        guides.push(PrintGuidePath {
            role: PrintGuideRole::Fold,
            closed: false,
            points_doc: vec![[fold_right, 0.0], [fold_right, h]],
        });
        guides.push(PrintGuidePath {
            role: PrintGuideRole::Fold,
            closed: false,
            points_doc: vec![[fold_center, 0.0], [fold_center, h]],
        });

        let safe_x = px(s.safe_margin_mm);
        let safe_top = py(s.safe_margin_mm);
        let safe_bottom = py(s.safe_margin_bottom_mm.unwrap_or(s.safe_margin_mm));
        let left_w = (single_page_w - safe_x * 2.0).max(1.0);
        let safe_h = (trim_h - safe_top - safe_bottom).max(1.0);
        if left_w > 2.0 && safe_h > 2.0 {
            guides.push(PrintGuidePath {
                role: PrintGuideRole::Safe,
                closed: true,
                points_doc: rect_loop(trim_x + safe_x, trim_y + safe_top, left_w, safe_h),
            });
            guides.push(PrintGuidePath {
                role: PrintGuideRole::Safe,
                closed: true,
                points_doc: rect_loop(fold_right + safe_x, trim_y + safe_top, left_w, safe_h),
            });
        }
    } else if s.safe_margin_mm > 0.0 || s.safe_margin_bottom_mm.unwrap_or(0.0) > 0.0 {
        let safe_x = px(s.safe_margin_mm);
        let safe_top = py(s.safe_margin_mm);
        let safe_bottom = py(s.safe_margin_bottom_mm.unwrap_or(s.safe_margin_mm));
        let safe_w = trim_w - safe_x * 2.0;
        let safe_h = trim_h - safe_top - safe_bottom;
        if safe_w > 2.0 && safe_h > 2.0 {
            guides.push(PrintGuidePath {
                role: PrintGuideRole::Safe,
                closed: true,
                points_doc: shape_loop(
                    trim_x + safe_x,
                    trim_y + safe_top,
                    safe_w,
                    safe_h,
                    (corner_rx - safe_x).max(0.0),
                    (corner_ry - safe_top).max(0.0),
                ),
            });
        }
    }

    if let Some(hole) = s.punch_hole_mm {
        let cx = trim_x + trim_w * 0.5;
        let cy = trim_y + py(hole.offset_top_mm);
        guides.push(PrintGuidePath {
            role: PrintGuideRole::Punch,
            closed: true,
            points_doc: ellipse_loop(
                cx,
                cy,
                px(hole.diameter_mm * 0.5).max(1.0),
                py(hole.diameter_mm * 0.5).max(1.0),
                32,
            ),
        });
    }

    if let Some(slot) = s.standee_slot_mm {
        let sw = px(slot.width_mm).max(2.0);
        let sh = py(slot.height_mm).max(2.0);
        guides.push(PrintGuidePath {
            role: PrintGuideRole::Slot,
            closed: true,
            points_doc: rect_loop(trim_x + (trim_w - sw) * 0.5, trim_y + trim_h - sh, sw, sh),
        });
    }

    PrintTemplateGeometry {
        canvas_size: [w_u32, h_u32],
        trim_mask_loop_doc: trim_loop,
        guides,
    }
}

/// Format a polyline as an SVG path `d` attribute with two decimal places.
#[must_use]
pub fn points_to_svg_path(points: &[[f64; 2]], closed: bool) -> String {
    let Some((first, rest)) = points.split_first() else {
        return String::new();
    };
    let mut cmds = Vec::with_capacity(points.len() + usize::from(closed));
    cmds.push(format!("M {:.2} {:.2}", first[0], first[1]));
    for pt in rest {
        cmds.push(format!("L {:.2} {:.2}", pt[0], pt[1]));
    }
    if closed {
        cmds.push("Z".to_owned());
    }
    cmds.join(" ")
}

/// Build SVG path strings for the outer trim mask and all template guide lines.
#[must_use]
pub fn build_print_template_svg_data(
    spec: &PrintTemplateSpec,
    canvas_size: [u32; 2],
) -> PrintTemplateSvgData {
    let geom = build_print_template_geometry(spec, canvas_size);
    let [w, h] = geom.canvas_size;
    let outer = points_to_svg_path(&rect_loop(0.0, 0.0, w as f64, h as f64), true);
    let inner = points_to_svg_path(&geom.trim_mask_loop_doc, true);
    PrintTemplateSvgData {
        mask_path: format!("{outer} {inner}"),
        guides: geom
            .guides
            .into_iter()
            .map(|g| PrintGuideSvgPath {
                role: g.role,
                d: points_to_svg_path(&g.points_doc, g.closed),
            })
            .collect(),
    }
}

fn rect_loop(x: f64, y: f64, w: f64, h: f64) -> Vec<[f64; 2]> {
    vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]]
}

fn rounded_rect_loop(
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    rx_in: f64,
    ry_in: f64,
    segs_per_corner: usize,
) -> Vec<[f64; 2]> {
    let rx = rx_in.max(0.0).min(w * 0.5);
    let ry = ry_in.max(0.0).min(h * 0.5);
    if rx <= 0.1 || ry <= 0.1 {
        return rect_loop(x, y, w, h);
    }
    let corners = [
        (x + w - rx, y + ry, -PI * 0.5, 0.0),
        (x + w - rx, y + h - ry, 0.0, PI * 0.5),
        (x + rx, y + h - ry, PI * 0.5, PI),
        (x + rx, y + ry, PI, PI * 1.5),
    ];
    let mut pts = Vec::with_capacity(4 * (segs_per_corner + 1));
    for (cx, cy, a0, a1) in corners {
        for i in 0..=segs_per_corner {
            let a = a0 + ((a1 - a0) * i as f64) / segs_per_corner as f64;
            pts.push([cx + rx * a.cos(), cy + ry * a.sin()]);
        }
    }
    pts
}

fn ellipse_loop(cx: f64, cy: f64, rx: f64, ry: f64, segs: usize) -> Vec<[f64; 2]> {
    let n = segs.max(8);
    let mut pts = Vec::with_capacity(n);
    for i in 0..n {
        let a = (i as f64 / n as f64) * PI * 2.0 - PI * 0.5;
        pts.push([cx + rx * a.cos(), cy + ry * a.sin()]);
    }
    pts
}

fn heart_loop(x: f64, y: f64, w: f64, h: f64, segs: usize) -> Vec<[f64; 2]> {
    let n = segs.max(24);
    let mut raw = Vec::with_capacity(n);
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for i in 0..n {
        let t = (i as f64 / n as f64) * PI * 2.0;
        let rx = 16.0 * t.sin().powi(3);
        let ry =
            -(13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos());
        min_x = min_x.min(rx);
        max_x = max_x.max(rx);
        min_y = min_y.min(ry);
        max_y = max_y.max(ry);
        raw.push([rx, ry]);
    }
    let rw = (max_x - min_x).max(1e-4);
    let rh = (max_y - min_y).max(1e-4);
    raw.into_iter()
        .map(|[rx, ry]| [x + ((rx - min_x) / rw) * w, y + ((ry - min_y) / rh) * h])
        .collect()
}
