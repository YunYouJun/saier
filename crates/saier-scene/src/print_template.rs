use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::types::SoftProofProfile;

/// Current schema tag for [`PrintTemplateSpec`].
pub const PRINT_TEMPLATE_SCHEMA: &str = "saier.print-template.v1";

/// Millimeters per inch (exact international definition).
pub const MM_PER_INCH: f32 = 25.4;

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

impl PrintTemplateCategory {
    /// Stable wire tag matching `schemas/print-template.v1.json`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Badge => "badge",
            Self::Book => "book",
            Self::Acrylic => "acrylic",
            Self::Paper => "paper",
        }
    }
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

/// Optional circular keychain punch hole measured from the top edge of the trim box.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PunchHoleSpec {
    /// Distance from the top trim edge to the hole center, in millimeters.
    pub offset_top_mm: f32,
    /// Hole diameter in millimeters.
    pub diameter_mm: f32,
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
    pub margin_mm: Option<f32>,
}

/// Optional acrylic standee base insertion slot centered on the bottom trim edge.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StandeeSlotSpec {
    /// Slot width in millimeters.
    pub width_mm: f32,
    /// Slot height/depth in millimeters.
    pub height_mm: f32,
}

/// Document-level non-destructive print/merchandise template metadata.
///
/// Mirrors `schemas/print-template.v1.json`. Guide overlays and trim masks are
/// strictly display-only and are never composited into PNG/JPEG/PSD exports.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrintTemplateSpec {
    #[serde(default = "default_schema")]
    pub schema: String,
    pub id: String,
    pub name_zh: String,
    pub name_en: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note_zh: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note_en: String,
    #[serde(default)]
    pub category: PrintTemplateCategory,
    #[serde(default)]
    pub shape: PrintTemplateShape,
    pub trim_width_mm: f32,
    pub trim_height_mm: f32,
    #[serde(default)]
    pub bleed_mm: f32,
    #[serde(default)]
    pub safe_margin_mm: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub safe_margin_bottom_mm: Option<f32>,
    #[serde(default)]
    pub corner_radius_mm: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spine_width_mm: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub punch_hole_mm: Option<PunchHoleSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standee_slot_mm: Option<StandeeSlotSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut_policy: Option<PrintCutPolicy>,
    #[serde(default = "default_print_dpi")]
    pub dpi: f32,
    #[serde(default)]
    pub transparent_background: bool,
    #[serde(default = "default_recommended_soft_proof")]
    pub recommended_soft_proof: String,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub show_trim_mask: bool,
    #[serde(default = "default_mask_opacity")]
    pub mask_opacity: f32,
}

fn default_schema() -> String {
    PRINT_TEMPLATE_SCHEMA.to_owned()
}

const fn default_print_dpi() -> f32 {
    350.0
}

fn default_recommended_soft_proof() -> String {
    "japan_color_2001_coated".to_owned()
}

const fn default_true() -> bool {
    true
}

const fn default_mask_opacity() -> f32 {
    0.42
}

impl PrintTemplateSpec {
    /// Clamps numeric fields to safe physical bounds and normalizes schema/enum strings.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let clamp_pos = |v: f32, min: f32, max: f32, fallback: f32| -> f32 {
            if v.is_finite() {
                v.clamp(min, max)
            } else {
                fallback
            }
        };
        let trim_w = clamp_pos(self.trim_width_mm, 5.0, 2000.0, 58.0);
        let trim_h = clamp_pos(self.trim_height_mm, 5.0, 2000.0, 58.0);
        let bleed = clamp_pos(self.bleed_mm, 0.0, 100.0, 0.0);
        let safe_max = (trim_w.min(trim_h) * 0.45).max(0.0);
        let safe = clamp_pos(self.safe_margin_mm, 0.0, safe_max, 0.0);
        let safe_bottom = self
            .safe_margin_bottom_mm
            .map(|b| clamp_pos(b, 0.0, (trim_h * 0.45).max(0.0), safe));
        let corner_max = (trim_w.min(trim_h) * 0.5).max(0.0);
        let corner = clamp_pos(self.corner_radius_mm, 0.0, corner_max, 0.0);
        let spine = self
            .spine_width_mm
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| v.clamp(0.5, 200.0));
        let punch = self.punch_hole_mm.map(|p| PunchHoleSpec {
            offset_top_mm: clamp_pos(p.offset_top_mm, 0.0, trim_h * 0.5, 4.0),
            diameter_mm: clamp_pos(p.diameter_mm, 0.5, 100.0, 3.0),
        });
        let slot = self.standee_slot_mm.map(|s| StandeeSlotSpec {
            width_mm: clamp_pos(s.width_mm, 1.0, trim_w, 30.0),
            height_mm: clamp_pos(s.height_mm, 0.5, 100.0, 3.0),
        });
        let cut_policy = self.cut_policy.map(|p| PrintCutPolicy {
            default_mode: p.default_mode,
            allow_alpha: p.allow_alpha,
            margin_mm: p
                .margin_mm
                .filter(|v| v.is_finite())
                .map(|v| v.clamp(0.5, 20.0)),
        });
        let dpi = clamp_pos(self.dpi, 72.0, 2400.0, 350.0);
        let mask_opacity = clamp_pos(self.mask_opacity, 0.0, 0.95, 0.42);
        let recommended_soft_proof = match self.recommended_soft_proof.as_str() {
            "off"
            | "japan_color_2001_coated"
            | "fogra39_coated"
            | "swop_v2_coated"
            | "uncoated_newsprint" => self.recommended_soft_proof.clone(),
            "japan_color2001_coated" => "japan_color_2001_coated".to_owned(),
            _ => "japan_color_2001_coated".to_owned(),
        };

        Self {
            schema: PRINT_TEMPLATE_SCHEMA.to_owned(),
            id: if self.id.trim().is_empty() {
                "custom_print".to_owned()
            } else {
                self.id.trim().to_owned()
            },
            name_zh: if self.name_zh.trim().is_empty() {
                "自定义制品".to_owned()
            } else {
                self.name_zh.trim().to_owned()
            },
            name_en: if self.name_en.trim().is_empty() {
                "Custom Print".to_owned()
            } else {
                self.name_en.trim().to_owned()
            },
            note_zh: self.note_zh.trim().to_owned(),
            note_en: self.note_en.trim().to_owned(),
            category: self.category,
            shape: self.shape,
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
            transparent_background: self.transparent_background,
            recommended_soft_proof,
            visible: self.visible,
            show_trim_mask: self.show_trim_mask,
            mask_opacity,
        }
    }

    /// Returns total finished document width in millimeters (including bleed and optional spine spread).
    #[must_use]
    pub fn total_width_mm(&self) -> f32 {
        let content_w = if let Some(spine) = self.spine_width_mm.filter(|v| *v > 0.0) {
            self.trim_width_mm * 2.0 + spine
        } else {
            self.trim_width_mm
        };
        content_w + self.bleed_mm * 2.0
    }

    /// Returns total finished document height in millimeters (including top & bottom bleed).
    #[must_use]
    pub fn total_height_mm(&self) -> f32 {
        self.trim_height_mm + self.bleed_mm * 2.0
    }

    /// Resolves `recommended_soft_proof` to a strongly typed [`SoftProofProfile`].
    #[must_use]
    pub fn recommended_soft_proof_profile(&self) -> SoftProofProfile {
        match self.recommended_soft_proof.as_str() {
            "japan_color_2001_coated" => SoftProofProfile::JapanColor2001Coated,
            "fogra39_coated" => SoftProofProfile::Fogra39Coated,
            "swop_v2_coated" => SoftProofProfile::SwopV2Coated,
            "uncoated_newsprint" => SoftProofProfile::UncoatedNewsprint,
            _ => SoftProofProfile::Off,
        }
    }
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

/// Static definition of a built-in merchandise/print template exposed to UI shells via FFI.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrintTemplatePreset {
    pub spec: PrintTemplateSpec,
    pub recommended_width_px: u32,
    pub recommended_height_px: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog: Option<PrintTemplateCatalogMeta>,
}

/// Single polyline guide in document-space coordinates.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrintGuidePath {
    pub role: PrintGuideRole,
    pub closed: bool,
    pub points_doc: Vec<[f32; 2]>,
}

/// Document-space geometry generated deterministically from a [`PrintTemplateSpec`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrintTemplateGeometry {
    pub canvas_size: (u32, u32),
    /// Closed outer trim loop in document pixel space for even-odd mask dimming.
    pub trim_mask_loop_doc: Vec<[f32; 2]>,
    pub guides: Vec<PrintGuidePath>,
}

/// Converts millimeters to pixels at the given DPI.
#[must_use]
pub fn mm_to_px(mm: f32, dpi: f32) -> f32 {
    if !mm.is_finite() || !dpi.is_finite() || dpi <= 0.0 {
        return 0.0;
    }
    mm * dpi / MM_PER_INCH
}

/// Resolves exact pixel canvas dimensions `(width, height)` for `spec`, clamped to `[64, max_dim]`.
#[must_use]
pub fn resolve_canvas_size(spec: &PrintTemplateSpec, max_dim: u32) -> (u32, u32) {
    let s = spec.sanitized();
    let max_d = max_dim.max(64);
    let w = mm_to_px(s.total_width_mm(), s.dpi)
        .round()
        .clamp(64.0, max_d as f32) as u32;
    let h = mm_to_px(s.total_height_mm(), s.dpi)
        .round()
        .clamp(64.0, max_d as f32) as u32;
    (w, h)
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
    trim_width_mm: f32,
    trim_height_mm: f32,
    bleed_mm: f32,
    safe_margin_mm: f32,
    safe_margin_bottom_mm: Option<f32>,
    corner_radius_mm: f32,
    spine_width_mm: Option<f32>,
    punch_hole_mm: Option<PunchHoleSpec>,
    standee_slot_mm: Option<StandeeSlotSpec>,
    dpi: f32,
    transparent_background: bool,
    recommended_soft_proof: &str,
    show_trim_mask: bool,
) -> PrintTemplatePreset {
    let spec = PrintTemplateSpec {
        schema: PRINT_TEMPLATE_SCHEMA.to_owned(),
        id: id.to_owned(),
        name_zh: name_zh.to_owned(),
        name_en: name_en.to_owned(),
        note_zh: note_zh.to_owned(),
        note_en: note_en.to_owned(),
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
        recommended_soft_proof: recommended_soft_proof.to_owned(),
        visible: true,
        show_trim_mask,
        mask_opacity: 0.42,
    }
    .sanitized();
    let (recommended_width_px, recommended_height_px) = resolve_canvas_size(&spec, 16384);
    let catalog = builtin_catalog_map().get(&spec.id).cloned();
    PrintTemplatePreset {
        spec,
        recommended_width_px,
        recommended_height_px,
        catalog,
    }
}

/// Returns the canonical list of 28 built-in merchandise/print templates shared across platforms.
#[must_use]
pub fn builtin_print_templates() -> &'static [PrintTemplatePreset] {
    static PRESETS: std::sync::OnceLock<Vec<PrintTemplatePreset>> = std::sync::OnceLock::new();
    PRESETS.get_or_init(|| {
        vec![
            // === 1. Badge / Can Badge (6) ===
            make_preset(
                "badge_58_circle",
                "58mm 圆形吧唧",
                "58mm Round Badge",
                "含 6mm 卷边出血与 5mm 安全区，适合头像/半身",
                "6mm wrap bleed + 5mm inner safe zone",
                PrintTemplateCategory::Badge,
                PrintTemplateShape::Circle,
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
                "japan_color_2001_coated",
                true,
            ),
            make_preset(
                "badge_44_circle",
                "44mm 小圆吧唧",
                "44mm Mini Round Badge",
                "小巧马口铁圆章，含 5.5mm 卷边出血与 4mm 安全区",
                "Compact round badge, 5.5mm wrap bleed + 4mm safe zone",
                PrintTemplateCategory::Badge,
                PrintTemplateShape::Circle,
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
                "japan_color_2001_coated",
                true,
            ),
            make_preset(
                "badge_75_circle",
                "75mm 大圆吧唧",
                "75mm Round Badge",
                "含 6.5mm 卷边出血与 6mm 安全区，大尺寸双人/精致柄",
                "6.5mm wrap bleed + 6mm inner safe zone",
                PrintTemplateCategory::Badge,
                PrintTemplateShape::Circle,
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
                "japan_color_2001_coated",
                true,
            ),
            make_preset(
                "badge_65x40_rect",
                "65×40mm 长方吧唧",
                "65×40mm Rect Badge",
                "圆角矩形徽章，含 6mm 包边出血与 4mm 安全区",
                "Rounded rectangle badge, 6mm wrap + 4mm safe",
                PrintTemplateCategory::Badge,
                PrintTemplateShape::RoundedRect,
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
                "japan_color_2001_coated",
                true,
            ),
            make_preset(
                "badge_58_square",
                "58×58mm 方形吧唧",
                "58×58mm Square Badge",
                "圆角方形徽章，含 6mm 包边出血与 5mm 安全区",
                "Rounded square badge, 6mm wrap + 5mm safe",
                PrintTemplateCategory::Badge,
                PrintTemplateShape::RoundedRect,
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
                "japan_color_2001_coated",
                true,
            ),
            make_preset(
                "badge_57x52_heart",
                "57×52mm 心形吧唧",
                "57×52mm Heart Badge",
                "含 6mm 包边出血与 5mm 内缩安全区，建议居中构图",
                "Heart wrap bleed 6mm + 5mm safe contour",
                PrintTemplateCategory::Badge,
                PrintTemplateShape::Heart,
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
                "japan_color_2001_coated",
                true,
            ),
            // === 2. Book / Doujinshi (7) ===
            make_preset(
                "book_b5_color_page",
                "B5 彩页单页",
                "B5 Color Page",
                "JIS B5 182×257mm + 3mm 出血，350 DPI 彩印",
                "JIS B5 182×257mm + 3mm bleed at 350 DPI",
                PrintTemplateCategory::Book,
                PrintTemplateShape::Rect,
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
                "japan_color_2001_coated",
                false,
            ),
            make_preset(
                "book_b5_manga_600",
                "B5 漫画黑白内页",
                "B5 Manga Page (600 DPI)",
                "JIS B5 600 DPI 线稿/网点规格，含 15mm 版心安全区",
                "JIS B5 600 DPI for crisp inks & screentones",
                PrintTemplateCategory::Book,
                PrintTemplateShape::Rect,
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
                "off",
                false,
            ),
            make_preset(
                "book_b5_cover_spread",
                "B5 封面展开（含书脊）",
                "B5 Cover Spread",
                "封底 + 可调书脊(默认 5mm) + 封面 + 3mm 出血",
                "Back + adjustable spine (5mm) + Front + 3mm bleed",
                PrintTemplateCategory::Book,
                PrintTemplateShape::Rect,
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
                "japan_color_2001_coated",
                false,
            ),
            make_preset(
                "book_a5_page",
                "A5 内页单页",
                "A5 Inner Page",
                "ISO A5 148×210mm + 3mm 出血，轻小说/小册子常用",
                "ISO A5 148×210mm + 3mm bleed at 350 DPI",
                PrintTemplateCategory::Book,
                PrintTemplateShape::Rect,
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
                "japan_color_2001_coated",
                false,
            ),
            make_preset(
                "book_a5_cover_spread",
                "A5 封面展开（含书脊）",
                "A5 Cover Spread",
                "封底 + 可调书脊(默认 5mm) + 封面 + 3mm 出血",
                "Back + adjustable spine (5mm) + Front + 3mm bleed",
                PrintTemplateCategory::Book,
                PrintTemplateShape::Rect,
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
                "japan_color_2001_coated",
                false,
            ),
            make_preset(
                "book_a4_artbook",
                "A4 画集单页",
                "A4 Artbook Page",
                "ISO A4 210×297mm + 3mm 出血，350 DPI 高清画册",
                "ISO A4 210×297mm + 3mm bleed at 350 DPI",
                PrintTemplateCategory::Book,
                PrintTemplateShape::Rect,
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
                "japan_color_2001_coated",
                false,
            ),
            make_preset(
                "book_16k_page",
                "16开 内页单页",
                "16K Inner Page",
                "国内常见 16开 185×260mm + 3mm 出血",
                "16K 185×260mm + 3mm bleed at 350 DPI",
                PrintTemplateCategory::Book,
                PrintTemplateShape::Rect,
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
                "japan_color_2001_coated",
                false,
            ),
            // === 3. Acrylic Standees & Keychains (4) ===
            make_preset(
                "acrylic_standee_10cm",
                "10cm 亚克力立牌",
                "10cm Acrylic Standee",
                "默认透明底，70×100mm 比例框 + 底部插槽参考",
                "Transparent BG, 70×100mm + bottom slot guide",
                PrintTemplateCategory::Acrylic,
                PrintTemplateShape::Rect,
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
                "japan_color_2001_coated",
                false,
            ),
            make_preset(
                "acrylic_standee_15cm",
                "15cm 亚克力立牌",
                "15cm Acrylic Standee",
                "默认透明底，100×150mm 比例框 + 底部插槽参考",
                "Transparent BG, 100×150mm + bottom slot guide",
                PrintTemplateCategory::Acrylic,
                PrintTemplateShape::Rect,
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
                "japan_color_2001_coated",
                false,
            ),
            make_preset(
                "acrylic_standee_18cm",
                "18cm 大立牌",
                "18cm Acrylic Standee",
                "默认透明底，120×180mm 大尺寸比例框 + 底部插槽",
                "Transparent BG, 120×180mm + bottom slot guide",
                PrintTemplateCategory::Acrylic,
                PrintTemplateShape::Rect,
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
                "japan_color_2001_coated",
                false,
            ),
            make_preset(
                "acrylic_keychain_5cm",
                "5cm 亚克力挂件",
                "5cm Acrylic Keychain",
                "默认透明底，45×50mm + 顶部 Ø3mm 挂孔参考（适配自动刀模）",
                "Transparent BG, 45×50mm + top Ø3mm punch hole",
                PrintTemplateCategory::Acrylic,
                PrintTemplateShape::RoundedRect,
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
                "japan_color_2001_coated",
                false,
            ),
            make_preset(
                "acrylic_keychain_6cm",
                "6cm 亚克力挂件",
                "6cm Acrylic Keychain",
                "默认透明底，50×60mm + 顶部 Ø3mm 挂孔参考",
                "Transparent BG, 50×60mm + top Ø3mm punch hole",
                PrintTemplateCategory::Acrylic,
                PrintTemplateShape::RoundedRect,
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
                "japan_color_2001_coated",
                false,
            ),
            make_preset(
                "acrylic_keychain_8cm",
                "8cm 大亚克力挂件",
                "8cm Large Acrylic Keychain",
                "默认透明底，65×80mm + 顶部 Ø3mm 挂孔参考（适配自动刀模）",
                "Transparent BG, 65×80mm + top Ø3mm punch hole",
                PrintTemplateCategory::Acrylic,
                PrintTemplateShape::RoundedRect,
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
                "japan_color_2001_coated",
                false,
            ),
            // === 4. Paper Goods / Cards / Tickets (7) ===
            make_preset(
                "paper_postcard",
                "明信片 (100×148mm)",
                "Postcard (100×148mm)",
                "标准日规/常见明信片，3mm 出血 + 5mm 安全区",
                "Standard 100×148mm postcard, 3mm bleed",
                PrintTemplateCategory::Paper,
                PrintTemplateShape::Rect,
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
                "japan_color_2001_coated",
                false,
            ),
            make_preset(
                "paper_shikishi_small",
                "小色纸 (120×135mm)",
                "Mini Shikishi (120×135mm)",
                "常见包边色纸尺寸，含 3mm 出血与 6mm 安全区",
                "Mini shikishi board, 3mm bleed + 6mm safe",
                PrintTemplateCategory::Paper,
                PrintTemplateShape::Rect,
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
                "japan_color_2001_coated",
                false,
            ),
            make_preset(
                "paper_shikishi_long",
                "长条色纸 (140×210mm)",
                "Long Shikishi (140×210mm)",
                "竖幅展示色纸，含 3mm 出血与 6mm 安全区",
                "Long shikishi board, 3mm bleed + 6mm safe",
                PrintTemplateCategory::Paper,
                PrintTemplateShape::Rect,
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
                "japan_color_2001_coated",
                false,
            ),
            make_preset(
                "paper_polaroid",
                "拍立得相卡 (54×86mm)",
                "Polaroid Card (54×86mm)",
                "圆角拍立得比例，含底部 16mm 宽白边安全参考",
                "54×86mm with 16mm Polaroid bottom border guide",
                PrintTemplateCategory::Paper,
                PrintTemplateShape::RoundedRect,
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
                "japan_color_2001_coated",
                false,
            ),
            make_preset(
                "paper_photocard_55x85",
                "饭制小卡 (55×85mm)",
                "Photocard (55×85mm)",
                "标准圆角饭制小卡，含 2mm 出血与 4mm 安全区",
                "55×85mm rounded photocard, 2mm bleed + 4mm safe",
                PrintTemplateCategory::Paper,
                PrintTemplateShape::RoundedRect,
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
                "japan_color_2001_coated",
                false,
            ),
            make_preset(
                "paper_clear_card",
                "圆角透卡 (63×88mm)",
                "Clear Card (63×88mm)",
                "默认透明底，标准圆角卡牌比例 + 外围裁切遮罩",
                "Transparent BG, 63×88mm rounded card + mask",
                PrintTemplateCategory::Paper,
                PrintTemplateShape::RoundedRect,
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
                "japan_color_2001_coated",
                true,
            ),
            make_preset(
                "paper_laser_ticket",
                "镭射票 / 票根 (70×200mm)",
                "Laser Ticket (70×200mm)",
                "长条票根规格，含 3mm 出血与 5mm 安全区",
                "Long ticket 70×200mm, 3mm bleed + 5mm safe",
                PrintTemplateCategory::Paper,
                PrintTemplateShape::Rect,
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
                "japan_color_2001_coated",
                false,
            ),
            {
                let mut p = make_preset(
                    "paper_sticker_5cm",
                    "5cm 模切贴纸",
                    "5cm Die-Cut Sticker",
                    "白底随形模切贴纸，50×50mm，默认 2mm 等宽白边（支持 1/2/3mm）",
                    "White vinyl die-cut sticker, 50×50mm, uniform 2mm border",
                    PrintTemplateCategory::Paper,
                    PrintTemplateShape::RoundedRect,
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
                    "japan_color_2001_coated",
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
                    PrintTemplateCategory::Paper,
                    PrintTemplateShape::RoundedRect,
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
                    "japan_color_2001_coated",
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
    })
}

/// Builds deterministic document-space guide polylines and trim-mask loop for a template.
#[must_use]
pub fn build_print_template_geometry(
    spec: &PrintTemplateSpec,
    canvas_size: (u32, u32),
) -> PrintTemplateGeometry {
    let s = spec.sanitized();
    let w = canvas_size.0.max(1) as f32;
    let h = canvas_size.1.max(1) as f32;
    let total_w_mm = s.total_width_mm().max(1.0);
    let total_h_mm = s.total_height_mm().max(1.0);
    // Map millimeter coordinates proportionally to actual canvas pixels so resizing doesn't drift.
    let sx = w / total_w_mm;
    let sy = h / total_h_mm;
    let px = |mm: f32| mm * sx;
    let py = |mm: f32| mm * sy;

    let bleed_x = px(s.bleed_mm);
    let bleed_y = py(s.bleed_mm);
    let trim_x = bleed_x;
    let trim_y = bleed_y;
    let trim_w = (w - bleed_x * 2.0).max(1.0);
    let trim_h = (h - bleed_y * 2.0).max(1.0);
    let corner_rx = px(s.corner_radius_mm);
    let corner_ry = py(s.corner_radius_mm);

    let shape_loop = |x: f32, y: f32, rw: f32, rh: f32, rx: f32, ry: f32| -> Vec<[f32; 2]> {
        match s.shape {
            PrintTemplateShape::Rect => rect_loop(x, y, rw, rh),
            PrintTemplateShape::RoundedRect => rounded_rect_loop(x, y, rw, rh, rx, ry, 12),
            PrintTemplateShape::Circle => {
                ellipse_loop(x + rw * 0.5, y + rh * 0.5, rw * 0.5, rh * 0.5, 64)
            }
            PrintTemplateShape::Heart => heart_loop(x, y, rw, rh, 96),
        }
    };

    let mut guides = Vec::with_capacity(6);
    let bleed_loop = shape_loop(0.0, 0.0, w, h, corner_rx + bleed_x, corner_ry + bleed_y);
    guides.push(PrintGuidePath {
        role: PrintGuideRole::Bleed,
        closed: true,
        points_doc: bleed_loop,
    });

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

        // Spine left/right fold lines & centerline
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

        // Separate safe area rectangles for back cover (left) and front cover (right)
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
    } else if s.safe_margin_mm > 0.0 || s.safe_margin_bottom_mm.is_some_and(|b| b > 0.0) {
        let safe_x = px(s.safe_margin_mm);
        let safe_top = py(s.safe_margin_mm);
        let safe_bottom = py(s.safe_margin_bottom_mm.unwrap_or(s.safe_margin_mm));
        let safe_w = trim_w - safe_x * 2.0;
        let safe_h = trim_h - safe_top - safe_bottom;
        if safe_w > 2.0 && safe_h > 2.0 {
            let safe_rx = (corner_rx - safe_x).max(0.0);
            let safe_ry = (corner_ry - safe_top).max(0.0);
            guides.push(PrintGuidePath {
                role: PrintGuideRole::Safe,
                closed: true,
                points_doc: shape_loop(
                    trim_x + safe_x,
                    trim_y + safe_top,
                    safe_w,
                    safe_h,
                    safe_rx,
                    safe_ry,
                ),
            });
        }
    }

    if let Some(punch) = s.punch_hole_mm {
        let cx = trim_x + trim_w * 0.5;
        let cy = trim_y + py(punch.offset_top_mm);
        let rx = px(punch.diameter_mm * 0.5).max(1.0);
        let ry = py(punch.diameter_mm * 0.5).max(1.0);
        guides.push(PrintGuidePath {
            role: PrintGuideRole::Punch,
            closed: true,
            points_doc: ellipse_loop(cx, cy, rx, ry, 32),
        });
    }

    if let Some(slot) = s.standee_slot_mm {
        let sw = px(slot.width_mm).max(2.0);
        let sh = py(slot.height_mm).max(2.0);
        let sx0 = trim_x + (trim_w - sw) * 0.5;
        let sy0 = trim_y + trim_h - sh;
        guides.push(PrintGuidePath {
            role: PrintGuideRole::Slot,
            closed: true,
            points_doc: rect_loop(sx0, sy0, sw, sh),
        });
    }

    PrintTemplateGeometry {
        canvas_size,
        trim_mask_loop_doc: trim_loop,
        guides,
    }
}

fn rect_loop(x: f32, y: f32, w: f32, h: f32) -> Vec<[f32; 2]> {
    vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]]
}

fn rounded_rect_loop(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    rx_in: f32,
    ry_in: f32,
    segs_per_corner: usize,
) -> Vec<[f32; 2]> {
    let rx = rx_in.clamp(0.0, w * 0.5);
    let ry = ry_in.clamp(0.0, h * 0.5);
    if rx <= 0.1 || ry <= 0.1 {
        return rect_loop(x, y, w, h);
    }
    let corners = [
        (x + w - rx, y + ry, -PI * 0.5, 0.0),
        (x + w - rx, y + h - ry, 0.0, PI * 0.5),
        (x + rx, y + h - ry, PI * 0.5, PI),
        (x + rx, y + ry, PI, PI * 1.5),
    ];
    let mut pts = Vec::with_capacity(corners.len() * (segs_per_corner + 1));
    for (cx, cy, a0, a1) in corners {
        for i in 0..=segs_per_corner {
            let t = i as f32 / segs_per_corner as f32;
            let a = a0 + (a1 - a0) * t;
            pts.push([cx + rx * a.cos(), cy + ry * a.sin()]);
        }
    }
    pts
}

fn ellipse_loop(cx: f32, cy: f32, rx: f32, ry: f32, segs: usize) -> Vec<[f32; 2]> {
    let n = segs.max(8);
    (0..n)
        .map(|i| {
            let a = (i as f32 / n as f32) * TAU - PI * 0.5;
            [cx + rx * a.cos(), cy + ry * a.sin()]
        })
        .collect()
}

/// Smooth parametric heart curve normalized to fit tightly inside `(x, y, w, h)`.
fn heart_loop(x: f32, y: f32, w: f32, h: f32, segs: usize) -> Vec<[f32; 2]> {
    let n = segs.max(24);
    let mut raw = Vec::with_capacity(n);
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for i in 0..n {
        let t = (i as f32 / n as f32) * TAU;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_templates_have_28_valid_unique_entries() {
        let presets = builtin_print_templates();
        assert_eq!(presets.len(), 28);
        assert_eq!(presets[0].spec.id, "badge_58_circle");
        let mut ids = std::collections::HashSet::new();
        for p in presets {
            assert!(ids.insert(p.spec.id.clone()), "duplicate id {}", p.spec.id);
            assert!(p.catalog.is_some(), "missing catalog for {}", p.spec.id);
            assert!(p.recommended_width_px >= 64);
            assert!(p.recommended_height_px >= 64);
            assert_eq!(p.spec.schema, PRINT_TEMPLATE_SCHEMA);
            let geom = build_print_template_geometry(
                &p.spec,
                (p.recommended_width_px, p.recommended_height_px),
            );
            assert!(geom.trim_mask_loop_doc.len() >= 4);
            assert!(geom.guides.iter().any(|g| g.role == PrintGuideRole::Bleed));
            assert!(geom.guides.iter().any(|g| g.role == PrintGuideRole::Trim));
            assert!(geom.guides.iter().any(|g| g.role == PrintGuideRole::Safe));
        }
    }

    #[test]
    fn mm_to_px_and_b5_cover_spread_math_are_exact() {
        let b5_px = mm_to_px(188.0, 350.0);
        assert!((b5_px - 2590.5513).abs() < 0.05);

        let cover = builtin_print_templates()
            .iter()
            .find(|p| p.spec.id == "book_b5_cover_spread")
            .unwrap();
        let mut spec = cover.spec.clone();
        spec.spine_width_mm = Some(8.0);
        assert!((spec.total_width_mm() - (182.0 * 2.0 + 8.0 + 6.0)).abs() < 1e-4);
        let size = resolve_canvas_size(&spec, 16384);
        let geom = build_print_template_geometry(&spec, size);
        let folds = geom
            .guides
            .iter()
            .filter(|g| g.role == PrintGuideRole::Fold)
            .count();
        let safes = geom
            .guides
            .iter()
            .filter(|g| g.role == PrintGuideRole::Safe)
            .count();
        assert_eq!(folds, 3);
        assert_eq!(safes, 2);
    }

    #[test]
    fn heart_and_circle_trim_loops_fit_inside_bleed_bounds() {
        for id in ["badge_58_circle", "badge_57x52_heart"] {
            let preset = builtin_print_templates()
                .iter()
                .find(|p| p.spec.id == id)
                .unwrap();
            let size = (preset.recommended_width_px, preset.recommended_height_px);
            let geom = build_print_template_geometry(&preset.spec, size);
            let bleed_x = mm_to_px(preset.spec.bleed_mm, preset.spec.dpi);
            let bleed_y = mm_to_px(preset.spec.bleed_mm, preset.spec.dpi);
            let min_x = geom
                .trim_mask_loop_doc
                .iter()
                .map(|p| p[0])
                .fold(f32::INFINITY, f32::min);
            let max_x = geom
                .trim_mask_loop_doc
                .iter()
                .map(|p| p[0])
                .fold(f32::NEG_INFINITY, f32::max);
            let min_y = geom
                .trim_mask_loop_doc
                .iter()
                .map(|p| p[1])
                .fold(f32::INFINITY, f32::min);
            let max_y = geom
                .trim_mask_loop_doc
                .iter()
                .map(|p| p[1])
                .fold(f32::NEG_INFINITY, f32::max);
            assert!(
                (min_x - bleed_x).abs() < 2.0,
                "{id} min_x={min_x} vs {bleed_x}"
            );
            assert!(
                (min_y - bleed_y).abs() < 2.0,
                "{id} min_y={min_y} vs {bleed_y}"
            );
            assert!((max_x - (size.0 as f32 - bleed_x)).abs() < 2.0);
            assert!((max_y - (size.1 as f32 - bleed_y)).abs() < 2.0);
        }
    }
}
