use std::fmt;

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use serde::{Deserialize, Serialize};

use crate::input::PressureCurve;
use crate::pigment::DEFAULT_PIGMENT_LUMINANCE_PRESERVE;
use crate::stroke::{
    normalize_support_links, sanitize_https_url, BrushAuthor, BrushDistributionMode, BrushPreset,
    BrushSupportLink, DualBrushBlendMode, MAX_FULL_PACK_LABEL_LEN,
};
use crate::texture::{fnv1a_64_hex, BrushTextureKind, CustomBrushTexture, CustomBrushTip};

pub const SAIER_BRUSH_PACKAGE_FORMAT: &str = "saier.brush-package.v1";
pub const SAIER_BRUSH_PACKAGE_VERSION: u32 = 1;
pub const MAX_BRUSH_ASSET_DIM: u32 = 512;
pub const MAX_BRUSH_ASSETS_PER_KIND: usize = 32;
pub const MAX_BRUSH_PACKAGE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug)]
pub enum BrushPackageError {
    Json(serde_json::Error),
    UnsupportedFormat,
    EmptyPresets,
    InvalidAsset(String),
    Base64(String),
    PackageLimitExceeded(String),
}

impl fmt::Display for BrushPackageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(err) => write!(f, "invalid JSON: {err}"),
            Self::UnsupportedFormat => write!(f, "unsupported brush package format or version"),
            Self::EmptyPresets => write!(f, "brush package must contain at least one preset"),
            Self::InvalidAsset(id) => write!(f, "invalid bitmap asset `{id}`"),
            Self::Base64(id) => write!(f, "base64 decode failed for asset `{id}`"),
            Self::PackageLimitExceeded(msg) => {
                write!(f, "brush package exceeds portable limit: {msg}")
            }
        }
    }
}

impl std::error::Error for BrushPackageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Json(err) => Some(err),
            _ => None,
        }
    }
}

impl From<serde_json::Error> for BrushPackageError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrushBitmapAssetV1 {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub width: u32,
    pub height: u32,
    pub sha256: String,
    pub encoding: String,
    pub data: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrushPackageAssetsV1 {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tips: Vec<BrushBitmapAssetV1>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub textures: Vec<BrushBitmapAssetV1>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrushPackageCurvePointV1 {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum BrushPackagePressureCurveV1 {
    Gamma {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<String>,
        gamma: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<f32>,
    },
    Named(String),
    Points(Vec<BrushPackageCurvePointV1>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrushPackagePresetV1 {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort_order: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_hint: Option<String>,
    #[serde(default = "default_engine")]
    pub engine: String,
    #[serde(default = "default_tip")]
    pub tip_id: String,
    pub size: f32,
    pub opacity: f32,
    pub spacing: f32,
    pub hardness: f32,
    #[serde(default = "default_one")]
    pub roundness: f32,
    #[serde(default)]
    pub rotation: f32,
    #[serde(default)]
    pub angle_follow: bool,
    #[serde(default)]
    pub scatter: f32,
    #[serde(default)]
    pub size_jitter: f32,
    #[serde(default)]
    pub opacity_jitter: f32,
    #[serde(default)]
    pub angle_jitter: f32,
    #[serde(default)]
    pub seed: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed_hex: Option<String>,
    #[serde(default)]
    pub smudge: Option<f32>,
    #[serde(default)]
    pub color_amount: Option<f32>,
    #[serde(default)]
    pub dilution: Option<f32>,
    #[serde(default)]
    pub persistence: Option<f32>,
    #[serde(default)]
    pub wet_edge: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blending: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mix_pressure_floor: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressure_color_load: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressure_blending: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressure_dilution: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_opacity: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary_mode: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pigment_mix: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_mix_space: Option<crate::pigment::ColorMixSpace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pigment_luminance_preserve: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water_amount: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water_diffusion: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub granulation: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backrun_strength: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impasto_depth: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impasto_gloss: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt_size: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt_roundness: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt_angle_follow: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt_scatter: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt_texture_density: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hue_jitter: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saturation_jitter: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lightness_jitter: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fg_bg_jitter: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_pressure_shift: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_velocity_shift: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dual_tip_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dual_tip_scale: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dual_tip_scatter: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dual_tip_rotation: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dual_tip_strength: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dual_tip_blend: Option<DualBrushBlendMode>,
    #[serde(default)]
    pub paper_texture_id: Option<String>,
    #[serde(default)]
    pub paper_texture_strength: Option<f32>,
    #[serde(default)]
    pub paper_texture_scale: Option<f32>,
    #[serde(default)]
    pub min_size_ratio: Option<f32>,
    #[serde(default)]
    pub max_size_ratio: Option<f32>,
    #[serde(default)]
    pub min_opacity: Option<f32>,
    #[serde(default)]
    pub max_opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_curve: Option<BrushPackagePressureCurveV1>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity_curve: Option<BrushPackagePressureCurveV1>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressure_curve: Option<BrushPackagePressureCurveV1>,
    #[serde(default)]
    pub author: Option<BrushAuthor>,
    #[serde(default)]
    pub license: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrushPackageIntegrityV1 {
    pub algorithm: String,
    pub digest: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrushPackageV1 {
    pub format: String,
    pub version: u32,
    pub package_id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<BrushAuthor>,
    #[serde(default = "default_license")]
    pub license: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distribution: Option<BrushDistributionMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_pack_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_pack_label: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub support_links: Vec<BrushSupportLink>,
    pub presets: Vec<BrushPackagePresetV1>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets: Option<BrushPackageAssetsV1>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integrity: Option<BrushPackageIntegrityV1>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DecodedBrushPackage {
    pub package: BrushPackageV1,
    pub presets: Vec<BrushPreset>,
    pub tips: Vec<CustomBrushTip>,
    pub textures: Vec<CustomBrushTexture>,
    pub texture_ids: Vec<String>,
}

const fn default_one() -> f32 {
    1.0
}

fn default_engine() -> String {
    "simple".to_owned()
}

fn default_tip() -> String {
    "round-hard".to_owned()
}

fn default_license() -> String {
    "custom".to_owned()
}

fn map_paper_id_to_kind(id: Option<&str>) -> BrushTextureKind {
    match id.unwrap_or("") {
        "cold-press" | "watercolor_cold_press" | "watercolor-cotton" => {
            BrushTextureKind::WatercolorColdPress
        }
        "linen" | "canvas-weave" | "canvas_weave" => BrushTextureKind::CanvasWeave,
        "rough" | "charcoal_grain" => BrushTextureKind::CharcoalGrain,
        "paper_grain" | "pencil" => BrushTextureKind::PaperGrain,
        _ => BrushTextureKind::None,
    }
}

#[derive(Default)]
struct ParsedPackageCurve {
    gamma: Option<f32>,
    s_curve: Option<bool>,
    ease_out: Option<bool>,
    points: Option<Vec<[f32; 2]>>,
    min: Option<f32>,
    max: Option<f32>,
}

const MAX_PACKAGE_CURVE_POINTS: usize = 256;

fn curve_shape_and_bounds(curve: &BrushPackagePressureCurveV1) -> ParsedPackageCurve {
    match curve {
        BrushPackagePressureCurveV1::Gamma {
            kind,
            gamma,
            min,
            max,
        } => ParsedPackageCurve {
            gamma: gamma.is_finite().then(|| gamma.clamp(0.05, 8.0)),
            s_curve: Some(kind.as_deref().is_some_and(|k| {
                matches!(
                    k.trim().to_ascii_lowercase().as_str(),
                    "s-curve" | "ease-in-out"
                )
            })),
            ease_out: Some(
                kind.as_deref()
                    .is_some_and(|k| k.trim().eq_ignore_ascii_case("ease-out")),
            ),
            points: None,
            min: min.filter(|v| v.is_finite()),
            max: max.filter(|v| v.is_finite()),
        },
        BrushPackagePressureCurveV1::Named(name) => {
            let (g, s_curve, ease_out) = match name.trim().to_ascii_lowercase().as_str() {
                "soft" => (0.65, false, false),
                "firm" => (1.6, false, false),
                "ease-in" => (2.0, false, false),
                "ease-out" => (1.0, false, true),
                "cubic" => (3.0, false, false),
                "s-curve" | "ease-in-out" => (1.0, true, false),
                _ => (1.0, false, false),
            };
            ParsedPackageCurve {
                gamma: Some(g),
                s_curve: Some(s_curve),
                ease_out: Some(ease_out),
                points: None,
                min: None,
                max: None,
            }
        }
        BrushPackagePressureCurveV1::Points(pts) => {
            let mut sorted: Vec<[f32; 2]> = pts
                .iter()
                .filter(|pt| pt.x.is_finite() && pt.y.is_finite())
                .map(|pt| [pt.x.clamp(0.0, 1.0), pt.y.clamp(0.0, 1.0)])
                .collect();
            if sorted.is_empty() {
                return ParsedPackageCurve::default();
            }
            sorted.sort_by(|a, b| a[0].total_cmp(&b[0]));
            let sorted =
                crate::input::resample_sorted_curve_points(sorted, MAX_PACKAGE_CURVE_POINTS);
            ParsedPackageCurve {
                gamma: Some(1.0),
                s_curve: Some(false),
                ease_out: Some(false),
                points: Some(sorted),
                min: None,
                max: None,
            }
        }
    }
}

fn bake_gamma_into_piecewise_curve(
    sorted: &[[f32; 2]],
    gamma: f32,
    max_points: usize,
) -> Vec<[f32; 2]> {
    if max_points < 2 || sorted.is_empty() {
        return sorted.to_vec();
    }
    let inv_gamma = 1.0 / gamma;
    let mut knot_xs: Vec<f32> = sorted
        .iter()
        .map(|pt| pt[0].clamp(0.0, 1.0).powf(inv_gamma))
        .filter(|&x| x.is_finite() && x > 1e-6 && x < 1.0 - 1e-6)
        .collect();
    knot_xs.sort_by(f32::total_cmp);
    knot_xs.dedup_by(|a, b| (*a - *b).abs() <= 1e-6);

    let max_knots = max_points / 2;
    if knot_xs.len() > max_knots && max_knots > 0 {
        let stride = knot_xs.len() as f32 / max_knots as f32;
        let mut thinned = Vec::with_capacity(max_knots);
        for i in 0..max_knots {
            let idx = ((i as f32 * stride) as usize).min(knot_xs.len() - 1);
            thinned.push(knot_xs[idx]);
        }
        knot_xs = thinned;
    } else if max_knots == 0 {
        knot_xs.clear();
    }

    let remaining = max_points.saturating_sub(2 + knot_xs.len());
    let nx = remaining / 2;
    let nu = remaining - nx;

    let mut xs = Vec::with_capacity(max_points);
    xs.push(0.0);
    xs.extend(knot_xs);
    for i in 1..=nx {
        let x = i as f32 / (nx + 1) as f32;
        if x > 1e-6 && x < 1.0 - 1e-6 {
            xs.push(x);
        }
    }
    for j in 1..=nu {
        let u = j as f32 / (nu + 1) as f32;
        let x = u.powf(inv_gamma).clamp(0.0, 1.0);
        if x > 1e-6 && x < 1.0 - 1e-6 {
            xs.push(x);
        }
    }
    xs.push(1.0);
    xs.sort_by(f32::total_cmp);
    xs.dedup_by(|a, b| (*a - *b).abs() <= 1e-6);
    if xs.len() > max_points {
        xs.truncate(max_points);
        if let Some(last) = xs.last_mut() {
            *last = 1.0;
        }
    }

    xs.into_iter()
        .map(|x| {
            let shaped = if x <= 0.0 {
                0.0
            } else if x >= 1.0 {
                1.0
            } else {
                x.powf(gamma)
            };
            [x, crate::input::evaluate_piecewise_points(sorted, shaped)]
        })
        .collect()
}

fn encode_package_curve(curve: &PressureCurve) -> Option<BrushPackagePressureCurveV1> {
    if let Some(ref pts) = curve.points {
        let mut sorted: Vec<[f32; 2]> = pts
            .iter()
            .filter(|pt| pt[0].is_finite() && pt[1].is_finite())
            .map(|pt| [pt[0].clamp(0.0, 1.0), pt[1].clamp(0.0, 1.0)])
            .collect();
        if !sorted.is_empty() {
            sorted.sort_by(|a, b| a[0].total_cmp(&b[0]));
            let gamma = curve.gamma.clamp(0.05, 8.0);
            let exported = if (gamma - 1.0).abs() <= 1e-4 {
                crate::input::resample_sorted_curve_points(sorted, MAX_PACKAGE_CURVE_POINTS)
            } else {
                bake_gamma_into_piecewise_curve(&sorted, gamma, MAX_PACKAGE_CURVE_POINTS)
            };
            return Some(BrushPackagePressureCurveV1::Points(
                exported
                    .into_iter()
                    .map(|[x, y]| BrushPackageCurvePointV1 { x, y })
                    .collect(),
            ));
        }
    }
    let gamma = curve.gamma.clamp(0.05, 8.0);
    if curve.s_curve {
        if (gamma - 1.0).abs() <= 1e-4 {
            Some(BrushPackagePressureCurveV1::Named("s-curve".to_owned()))
        } else {
            Some(BrushPackagePressureCurveV1::Gamma {
                kind: Some("s-curve".to_owned()),
                gamma,
                min: Some(curve.min),
                max: Some(curve.max),
            })
        }
    } else if curve.ease_out {
        if (gamma - 1.0).abs() <= 1e-4 {
            Some(BrushPackagePressureCurveV1::Named("ease-out".to_owned()))
        } else {
            Some(BrushPackagePressureCurveV1::Gamma {
                kind: Some("ease-out".to_owned()),
                gamma,
                min: Some(curve.min),
                max: Some(curve.max),
            })
        }
    } else if (gamma - 1.0).abs() > 1e-4 {
        Some(BrushPackagePressureCurveV1::Gamma {
            kind: Some("gamma".to_owned()),
            gamma,
            min: Some(curve.min),
            max: Some(curve.max),
        })
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_package_curve(
    specific: Option<&BrushPackagePressureCurveV1>,
    shared_fallback: Option<&BrushPackagePressureCurveV1>,
    explicit_min: Option<f32>,
    explicit_max: Option<f32>,
    default_min: f32,
    default_max: f32,
    max_floor: f32,
    max_cap: f32,
) -> PressureCurve {
    let spec = specific.map(curve_shape_and_bounds).unwrap_or_default();
    let shared = shared_fallback
        .map(curve_shape_and_bounds)
        .unwrap_or_default();
    let use_spec =
        spec.points.is_some() || spec.gamma.is_some() || spec.min.is_some() || spec.max.is_some();
    let active = if use_spec { spec } else { shared };
    let gamma = active.gamma.unwrap_or(1.0).clamp(0.05, 8.0);
    let points = active.points;
    let s_curve = if points.is_some() {
        false
    } else {
        active.s_curve.unwrap_or(false)
    };
    let ease_out = if points.is_some() || s_curve {
        false
    } else {
        active.ease_out.unwrap_or(false)
    };
    let effective_default_min = if points.is_some() { 0.0 } else { default_min };
    let effective_default_max = if points.is_some() { 1.0 } else { default_max };
    let max = explicit_max
        .filter(|v| v.is_finite())
        .or(active.max)
        .unwrap_or(effective_default_max)
        .clamp(max_floor, max_cap);
    let min = explicit_min
        .filter(|v| v.is_finite())
        .or(active.min)
        .unwrap_or_else(|| effective_default_min.min(max))
        .clamp(0.0, 1.0);
    PressureCurve {
        gamma,
        min,
        max,
        s_curve,
        ease_out,
        points,
    }
}

fn id_implies_binary_mode(id: &str) -> bool {
    matches!(id, "binary" | "binary_pen" | "binary-pen")
}

fn skip_json_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    i
}

fn scan_json_string_end(bytes: &[u8], start: usize) -> Option<usize> {
    if bytes.get(start) != Some(&b'"') {
        return None;
    }
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i = i.checked_add(2)?,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

fn scan_json_value_end(bytes: &[u8], start: usize) -> Option<usize> {
    let i = skip_json_ws(bytes, start);
    let first = *bytes.get(i)?;
    match first {
        b'"' => scan_json_string_end(bytes, i),
        b'{' | b'[' => {
            let mut depth = 0usize;
            let mut pos = i;
            while pos < bytes.len() {
                match bytes[pos] {
                    b'"' => pos = scan_json_string_end(bytes, pos)?,
                    b'{' | b'[' => {
                        depth += 1;
                        pos += 1;
                    }
                    b'}' | b']' => {
                        depth = depth.checked_sub(1)?;
                        pos += 1;
                        if depth == 0 {
                            return Some(pos);
                        }
                    }
                    _ => pos += 1,
                }
            }
            None
        }
        _ => {
            let mut pos = i;
            while pos < bytes.len()
                && !matches!(
                    bytes[pos],
                    b',' | b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n'
                )
            {
                pos += 1;
            }
            (pos > i).then_some(pos)
        }
    }
}

/// Extracts top-level `(key, raw_value_slice)` pairs from a JSON object string
/// while preserving exact nested key ordering and number formatting.
#[must_use]
pub fn extract_json_object_field_slices(raw_json: &str) -> Option<Vec<(String, &str)>> {
    let bytes = raw_json.as_bytes();
    let mut i = skip_json_ws(bytes, 0);
    if bytes.get(i) != Some(&b'{') {
        return None;
    }
    i = skip_json_ws(bytes, i + 1);
    let mut fields = Vec::new();
    if bytes.get(i) == Some(&b'}') {
        return Some(fields);
    }
    loop {
        i = skip_json_ws(bytes, i);
        let key_end = scan_json_string_end(bytes, i)?;
        let key: String = serde_json::from_str(&raw_json[i..key_end]).ok()?;
        i = skip_json_ws(bytes, key_end);
        if bytes.get(i) != Some(&b':') {
            return None;
        }
        let val_start = skip_json_ws(bytes, i + 1);
        let val_end = scan_json_value_end(bytes, val_start)?;
        fields.push((key, &raw_json[val_start..val_end]));
        i = skip_json_ws(bytes, val_end);
        match bytes.get(i) {
            Some(b',') => i += 1,
            Some(b'}') => return Some(fields),
            _ => return None,
        }
    }
}

/// Extracts raw JSON element slices from a JSON array string while preserving
/// exact nested key ordering and number formatting.
#[must_use]
pub fn extract_json_array_element_slices(raw_json: &str) -> Option<Vec<&str>> {
    let bytes = raw_json.as_bytes();
    let mut i = skip_json_ws(bytes, 0);
    if bytes.get(i) != Some(&b'[') {
        return None;
    }
    i = skip_json_ws(bytes, i + 1);
    let mut items = Vec::new();
    if bytes.get(i) == Some(&b']') {
        return Some(items);
    }
    loop {
        let el_start = skip_json_ws(bytes, i);
        let el_end = scan_json_value_end(bytes, el_start)?;
        items.push(&raw_json[el_start..el_end]);
        i = skip_json_ws(bytes, el_end);
        match bytes.get(i) {
            Some(b',') => i += 1,
            Some(b']') => return Some(items),
            _ => return None,
        }
    }
}

fn append_compact_json_slice(out: &mut Vec<u8>, raw: &str) -> Option<()> {
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                let end = scan_json_string_end(bytes, i)?;
                out.extend_from_slice(&bytes[i..end]);
                i = end;
            }
            b' ' | b'\t' | b'\r' | b'\n' => i += 1,
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    Some(())
}

/// Computes the exact FNV-1a 64-bit digest compatible with `@saier/core`'s
/// `computeBrushPackageDigest` and `api.yunle.fun`'s `fingerprint(pkg)` over
/// `{ format, version, packageId, presets, assets }` (omitting `assets` when absent/null),
/// preserving exact wire key order and number formatting.
#[must_use]
pub fn compute_brush_package_digest_from_raw_json(raw_pkg_json: &str) -> Option<String> {
    let fields = extract_json_object_field_slices(raw_pkg_json)?;
    let find = |name: &str| fields.iter().find(|(k, _)| k == name).map(|(_, v)| *v);
    let format = find("format")?;
    let version = find("version")?;
    let package_id = find("packageId")?;
    let presets = find("presets")?;
    let mut out = Vec::with_capacity(raw_pkg_json.len());
    out.extend_from_slice(br#"{"format":"#);
    append_compact_json_slice(&mut out, format)?;
    out.extend_from_slice(br#","version":"#);
    append_compact_json_slice(&mut out, version)?;
    out.extend_from_slice(br#","packageId":"#);
    append_compact_json_slice(&mut out, package_id)?;
    out.extend_from_slice(br#","presets":"#);
    append_compact_json_slice(&mut out, presets)?;
    if let Some(assets) = find("assets") {
        if assets.trim() != "null" {
            out.extend_from_slice(br#","assets":"#);
            append_compact_json_slice(&mut out, assets)?;
        }
    }
    out.push(b'}');
    Some(fnv1a_64_hex(&out))
}

/// Parses a `saier.brush-package.v1` JSON string (shared with Web `@saier/core`) into Rust presets & bitmap assets.
pub fn parse_brush_package_json(json: &str) -> Result<DecodedBrushPackage, BrushPackageError> {
    let mut pkg: BrushPackageV1 = serde_json::from_str(json)?;
    if pkg.format != SAIER_BRUSH_PACKAGE_FORMAT || pkg.version != SAIER_BRUSH_PACKAGE_VERSION {
        return Err(BrushPackageError::UnsupportedFormat);
    }
    if pkg.presets.is_empty() {
        return Err(BrushPackageError::EmptyPresets);
    }
    pkg.full_pack_url = pkg.full_pack_url.as_deref().and_then(sanitize_https_url);
    pkg.full_pack_label = if pkg.full_pack_url.is_some() {
        pkg.full_pack_label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(MAX_FULL_PACK_LABEL_LEN).collect())
    } else {
        None
    };
    if pkg.full_pack_url.is_some() {
        pkg.distribution = Some(BrushDistributionMode::Sample);
    }
    pkg.support_links = normalize_support_links(&pkg.support_links);
    if let Some(author) = pkg.author.as_mut() {
        author.url = author.url.as_deref().and_then(sanitize_https_url);
        author.support_links = normalize_support_links(&author.support_links);
    }

    let mut tips = Vec::new();
    let mut textures = Vec::new();
    let mut texture_ids = Vec::new();

    if let Some(assets) = &pkg.assets {
        if assets.tips.len() > MAX_BRUSH_ASSETS_PER_KIND {
            return Err(BrushPackageError::PackageLimitExceeded(format!(
                "more than {MAX_BRUSH_ASSETS_PER_KIND} tip assets"
            )));
        }
        if assets.textures.len() > MAX_BRUSH_ASSETS_PER_KIND {
            return Err(BrushPackageError::PackageLimitExceeded(format!(
                "more than {MAX_BRUSH_ASSETS_PER_KIND} texture assets"
            )));
        }
        for raw_tip in &assets.tips {
            if raw_tip.encoding != "raw-gray8-base64" {
                continue;
            }
            if raw_tip.width == 0
                || raw_tip.height == 0
                || raw_tip.width > MAX_BRUSH_ASSET_DIM
                || raw_tip.height > MAX_BRUSH_ASSET_DIM
            {
                return Err(BrushPackageError::InvalidAsset(raw_tip.id.clone()));
            }
            let alpha = BASE64_STANDARD
                .decode(&raw_tip.data)
                .map_err(|_| BrushPackageError::Base64(raw_tip.id.clone()))?;
            let tip = CustomBrushTip::new(
                raw_tip.id.clone(),
                raw_tip.name.clone(),
                raw_tip.width,
                raw_tip.height,
                alpha,
            )
            .ok_or_else(|| BrushPackageError::InvalidAsset(raw_tip.id.clone()))?;
            tips.push(tip);
        }

        for raw_tex in &assets.textures {
            if raw_tex.encoding != "raw-gray8-base64" {
                continue;
            }
            if raw_tex.width == 0
                || raw_tex.height == 0
                || raw_tex.width > MAX_BRUSH_ASSET_DIM
                || raw_tex.height > MAX_BRUSH_ASSET_DIM
            {
                return Err(BrushPackageError::InvalidAsset(raw_tex.id.clone()));
            }
            let alpha = BASE64_STANDARD
                .decode(&raw_tex.data)
                .map_err(|_| BrushPackageError::Base64(raw_tex.id.clone()))?;
            let tex =
                CustomBrushTexture::new(raw_tex.name.clone(), raw_tex.width, raw_tex.height, alpha)
                    .ok_or_else(|| BrushPackageError::InvalidAsset(raw_tex.id.clone()))?;
            texture_ids.push(raw_tex.id.clone());
            textures.push(tex);
        }
    }

    let presets = pkg
        .presets
        .iter()
        .enumerate()
        .map(|(idx, p)| {
            let custom_tex_id = p
                .paper_texture_id
                .as_ref()
                .filter(|id| texture_ids.contains(id))
                .cloned();
            let texture_kind = if custom_tex_id.is_some() {
                BrushTextureKind::None
            } else {
                map_paper_id_to_kind(p.paper_texture_id.as_deref())
            };
            let engine_lc = p.engine.trim().to_ascii_lowercase();
            let tool_hint = p
                .tool_hint
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_ascii_lowercase)
                .or_else(|| match engine_lc.as_str() {
                    "blur" => Some("blur".to_owned()),
                    "airbrush" => Some("airbrush".to_owned()),
                    "calligraphy" => Some("calligraphy".to_owned()),
                    "smudge" => {
                        let color_amount = p.color_amount.unwrap_or(0.0);
                        let wet_edge = p.wet_edge.unwrap_or(0.0);
                        let water_amount = p.water_amount.unwrap_or(0.0);
                        if color_amount <= 0.05 && wet_edge <= 0.05 && water_amount <= 0.05 {
                            Some("smudge".to_owned())
                        } else {
                            Some("watercolor".to_owned())
                        }
                    }
                    "watercolor" => Some("watercolor".to_owned()),
                    "pencil" => Some("pencil".to_owned()),
                    "marker" => Some("marker".to_owned()),
                    "pen" => Some("pen".to_owned()),
                    _ => None,
                });
            let smudge_default_blending = if (engine_lc == "smudge"
                && tool_hint.as_deref() != Some("blur"))
                || tool_hint.as_deref() == Some("smudge")
            {
                1.0
            } else {
                0.0
            };
            let default_color_amount = if engine_lc == "smudge"
                || engine_lc == "blur"
                || matches!(tool_hint.as_deref(), Some("smudge" | "blur"))
            {
                0.0
            } else {
                1.0
            };
            BrushPreset {
                id: p.id.clone(),
                name: p.name.clone(),
                icon: p.icon.clone(),
                group: p
                    .group
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
                sort_order: p.sort_order.unwrap_or(idx as i32),
                texture_id: custom_tex_id,
                base_radius: (p.size * 0.5).max(0.5),
                spacing: p.spacing.clamp(0.01, 4.0),
                hardness: p.hardness.clamp(0.0, 1.0),
                opacity: p.opacity.clamp(0.0, 1.0),
                pressure_size: resolve_package_curve(
                    p.size_curve.as_ref(),
                    p.pressure_curve.as_ref(),
                    p.min_size_ratio,
                    p.max_size_ratio,
                    0.2,
                    1.0,
                    0.1,
                    4.0,
                ),
                pressure_opacity: resolve_package_curve(
                    p.opacity_curve.as_ref(),
                    p.pressure_curve.as_ref(),
                    p.min_opacity,
                    p.max_opacity,
                    0.5,
                    1.0,
                    0.0,
                    1.0,
                ),
                texture_kind,
                texture_strength: p.paper_texture_strength.unwrap_or(0.0).clamp(0.0, 1.0),
                texture_scale: p.paper_texture_scale.unwrap_or(1.0).clamp(0.1, 16.0),
                texture_edge_only: 0.0,
                tip_id: p.tip_id.clone(),
                roundness: p.roundness.clamp(0.05, 1.0),
                rotation: p.rotation,
                angle_follow: p.angle_follow,
                scatter: p.scatter.clamp(0.0, 4.0),
                size_jitter: p.size_jitter.clamp(0.0, 1.0),
                opacity_jitter: p.opacity_jitter.clamp(0.0, 1.0),
                angle_jitter: p.angle_jitter.clamp(0.0, 1.0),
                seed: p
                    .seed_hex
                    .as_deref()
                    .and_then(|s| u64::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok())
                    .or(p.seed)
                    .unwrap_or(0x9e37_79b9_7f4a_7c15),
                smudge: p.smudge.unwrap_or(0.0).clamp(0.0, 1.0),
                color_amount: p
                    .color_amount
                    .unwrap_or(default_color_amount)
                    .clamp(0.0, 1.0),
                dilution: p.dilution.unwrap_or(0.0).clamp(0.0, 1.0),
                persistence: p.persistence.unwrap_or(0.0).clamp(0.0, 1.0),
                wet_edge: p.wet_edge.unwrap_or(0.0).clamp(0.0, 1.0),
                mix_pressure_floor: p.mix_pressure_floor.unwrap_or(0.0).clamp(0.0, 0.99),
                pressure_color_load: p.pressure_color_load.unwrap_or(0.0).clamp(0.0, 1.0),
                pressure_blending: p.pressure_blending.unwrap_or(0.0).clamp(0.0, 1.0),
                pressure_dilution: p.pressure_dilution.unwrap_or(0.0).clamp(0.0, 1.0),
                blending: p
                    .blending
                    .or(p.smudge)
                    .unwrap_or(smudge_default_blending)
                    .clamp(0.0, 1.0),
                keep_opacity: p.keep_opacity.unwrap_or(false),
                binary_mode: p.binary_mode.unwrap_or_else(|| {
                    id_implies_binary_mode(&p.id)
                        || tool_hint.as_deref().is_some_and(id_implies_binary_mode)
                }),
                pigment_mix: p.pigment_mix.unwrap_or(0.0).clamp(0.0, 1.0),
                color_mix_space: p.color_mix_space.unwrap_or_default(),
                pigment_luminance_preserve: p
                    .pigment_luminance_preserve
                    .unwrap_or(DEFAULT_PIGMENT_LUMINANCE_PRESERVE)
                    .clamp(0.0, 1.0),
                water_amount: p.water_amount.unwrap_or(0.0).clamp(0.0, 1.0),
                water_diffusion: p.water_diffusion.unwrap_or(0.0).clamp(0.0, 1.0),
                granulation: p.granulation.unwrap_or(0.0).clamp(0.0, 1.0),
                backrun_strength: p.backrun_strength.unwrap_or(0.0).clamp(0.0, 1.0),
                impasto_depth: p.impasto_depth.unwrap_or(0.0).clamp(0.0, 1.0),
                impasto_gloss: p.impasto_gloss.unwrap_or(0.0).clamp(0.0, 1.0),
                tilt_size: p.tilt_size.unwrap_or(0.0).clamp(0.0, 2.0),
                tilt_roundness: p.tilt_roundness.unwrap_or(0.0).clamp(0.0, 1.0),
                tilt_angle_follow: p.tilt_angle_follow.unwrap_or(0.0).clamp(0.0, 1.0),
                tilt_scatter: p.tilt_scatter.unwrap_or(0.0).clamp(0.0, 2.0),
                tilt_texture_density: p.tilt_texture_density.unwrap_or(0.0).clamp(0.0, 1.0),
                hue_jitter: p.hue_jitter.unwrap_or(0.0).clamp(0.0, 1.0),
                saturation_jitter: p.saturation_jitter.unwrap_or(0.0).clamp(0.0, 1.0),
                lightness_jitter: p.lightness_jitter.unwrap_or(0.0).clamp(0.0, 1.0),
                fg_bg_jitter: p.fg_bg_jitter.unwrap_or(0.0).clamp(0.0, 1.0),
                color_pressure_shift: p.color_pressure_shift.unwrap_or(0.0).clamp(-1.0, 1.0),
                color_velocity_shift: p.color_velocity_shift.unwrap_or(0.0).clamp(-1.0, 1.0),
                dual_tip_id: p.dual_tip_id.clone().filter(|s| !s.is_empty()),
                dual_tip_scale: p.dual_tip_scale.unwrap_or(1.0).clamp(0.1, 4.0),
                dual_tip_scatter: p.dual_tip_scatter.unwrap_or(0.0).clamp(0.0, 2.0),
                dual_tip_rotation: p.dual_tip_rotation.unwrap_or(0.0),
                dual_tip_strength: p.dual_tip_strength.unwrap_or(0.0).clamp(0.0, 1.0),
                dual_tip_blend: p.dual_tip_blend.unwrap_or(DualBrushBlendMode::Multiply),
                tool_hint,
                legacy_tilt: false,
                legacy_dab_radius: false,
                author: p.author.clone().or_else(|| pkg.author.clone()),
                license: p
                    .license
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| {
                        let pkg_lic = pkg.license.trim();
                        Some(if pkg_lic.is_empty() {
                            "custom".to_owned()
                        } else {
                            pkg_lic.to_owned()
                        })
                    }),
            }
        })
        .collect();

    Ok(DecodedBrushPackage {
        package: pkg,
        presets,
        tips,
        textures,
        texture_ids,
    })
}

/// Serializes a Rust [`BrushPreset`] (plus optional custom tip) into a cross-platform `.saierbrush` JSON package.
pub fn export_single_preset_package(
    preset: &BrushPreset,
    tip: Option<&CustomBrushTip>,
) -> Result<String, BrushPackageError> {
    export_single_preset_package_with_assets(preset, tip, None, None)
}

/// Serializes a Rust [`BrushPreset`] (plus optional primary and secondary dual-brush custom tips)
/// into a cross-platform `.saierbrush` JSON package.
pub fn export_single_preset_package_with_tips(
    preset: &BrushPreset,
    tip: Option<&CustomBrushTip>,
    dual_tip: Option<&CustomBrushTip>,
) -> Result<String, BrushPackageError> {
    export_single_preset_package_with_assets(preset, tip, dual_tip, None)
}

/// Serializes a single [`BrushPreset`] plus optional primary/dual tips and custom paper texture.
pub fn export_single_preset_package_with_assets(
    preset: &BrushPreset,
    tip: Option<&CustomBrushTip>,
    dual_tip: Option<&CustomBrushTip>,
    custom_texture: Option<(&str, &CustomBrushTexture)>,
) -> Result<String, BrushPackageError> {
    let mut tips_vec = Vec::new();
    for t in [tip, dual_tip].into_iter().flatten() {
        tips_vec.push(t);
    }
    let textures_vec: Vec<(&str, &CustomBrushTexture)> = custom_texture.into_iter().collect();
    export_brush_package_with_assets(
        &preset.name,
        std::slice::from_ref(preset),
        &tips_vec,
        &textures_vec,
    )
}

fn preset_to_package_v1(preset: &BrushPreset) -> BrushPackagePresetV1 {
    let is_blur_hint = preset.tool_hint.as_deref() == Some("blur");
    let is_smudge_engine = is_blur_hint
        || preset.tool_hint.as_deref() == Some("smudge")
        || preset.smudge > 0.05
        || preset.blending > 0.05
        || preset.pressure_blending > 0.001;
    let uses_web_blur_fallback = is_blur_hint && preset.blending <= 0.05 && preset.smudge <= 0.05;
    let explicit_wet_zeros = is_smudge_engine && !uses_web_blur_fallback;

    BrushPackagePresetV1 {
        id: preset.id.clone(),
        name: preset.name.clone(),
        icon: preset.icon.clone(),
        group: preset
            .group
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        sort_order: Some(preset.sort_order),
        tool_hint: preset.tool_hint.clone(),
        engine: if is_smudge_engine {
            "smudge".to_owned()
        } else if preset.tool_hint.as_deref() == Some("airbrush") {
            "airbrush".to_owned()
        } else if preset.tool_hint.as_deref() == Some("calligraphy") {
            "calligraphy".to_owned()
        } else {
            "simple".to_owned()
        },
        tip_id: preset.tip_id.clone(),
        size: (preset.base_radius * 2.0).max(1.0),
        opacity: preset.opacity,
        spacing: preset.spacing,
        hardness: preset.hardness,
        roundness: preset.roundness,
        rotation: preset.rotation,
        angle_follow: preset.angle_follow,
        scatter: preset.scatter,
        size_jitter: preset.size_jitter,
        opacity_jitter: preset.opacity_jitter,
        angle_jitter: preset.angle_jitter,
        seed: Some(preset.seed & 0xffff_ffff),
        seed_hex: Some(format!("{:016x}", preset.seed)),
        smudge: (preset.smudge > 0.0).then_some(preset.smudge),
        color_amount: Some(preset.color_amount),
        dilution: (preset.dilution > 0.0 || explicit_wet_zeros)
            .then_some(preset.dilution.clamp(0.0, 1.0)),
        persistence: (preset.persistence > 0.0 || explicit_wet_zeros)
            .then_some(preset.persistence.clamp(0.0, 1.0)),
        wet_edge: (preset.wet_edge > 0.0).then_some(preset.wet_edge),
        mix_pressure_floor: (preset.mix_pressure_floor > 0.0)
            .then_some(preset.mix_pressure_floor.clamp(0.0, 0.99)),
        pressure_color_load: (preset.pressure_color_load > 0.0)
            .then_some(preset.pressure_color_load.clamp(0.0, 1.0)),
        pressure_blending: (preset.pressure_blending > 0.0)
            .then_some(preset.pressure_blending.clamp(0.0, 1.0)),
        pressure_dilution: (preset.pressure_dilution > 0.0)
            .then_some(preset.pressure_dilution.clamp(0.0, 1.0)),
        blending: (preset.blending > 0.0 || explicit_wet_zeros || preset.smudge > 0.0)
            .then_some(preset.blending.clamp(0.0, 1.0)),
        keep_opacity: preset.keep_opacity.then_some(true),
        binary_mode: if preset.binary_mode {
            Some(true)
        } else if id_implies_binary_mode(&preset.id)
            || preset
                .tool_hint
                .as_deref()
                .is_some_and(id_implies_binary_mode)
        {
            Some(false)
        } else {
            None
        },
        pigment_mix: (preset.pigment_mix > 0.0).then_some(preset.pigment_mix.clamp(0.0, 1.0)),
        color_mix_space: (preset.color_mix_space != crate::pigment::ColorMixSpace::Linear)
            .then_some(preset.color_mix_space),
        pigment_luminance_preserve: (preset.pigment_mix > 0.0
            || (preset.pigment_luminance_preserve - DEFAULT_PIGMENT_LUMINANCE_PRESERVE).abs()
                > 1e-4)
            .then_some(preset.pigment_luminance_preserve.clamp(0.0, 1.0)),
        water_amount: (preset.water_amount > 1e-4).then_some(preset.water_amount.clamp(0.0, 1.0)),
        water_diffusion: (preset.water_diffusion > 1e-4)
            .then_some(preset.water_diffusion.clamp(0.0, 1.0)),
        granulation: (preset.granulation > 1e-4).then_some(preset.granulation.clamp(0.0, 1.0)),
        backrun_strength: (preset.backrun_strength > 1e-4)
            .then_some(preset.backrun_strength.clamp(0.0, 1.0)),
        impasto_depth: (preset.impasto_depth > 1e-4)
            .then_some(preset.impasto_depth.clamp(0.0, 1.0)),
        impasto_gloss: (preset.impasto_gloss > 1e-4)
            .then_some(preset.impasto_gloss.clamp(0.0, 1.0)),
        tilt_size: (preset.tilt_size > 0.0).then_some(preset.tilt_size),
        tilt_roundness: (preset.tilt_roundness > 0.0).then_some(preset.tilt_roundness),
        tilt_angle_follow: (preset.tilt_angle_follow > 0.0).then_some(preset.tilt_angle_follow),
        tilt_scatter: (preset.tilt_scatter > 0.0).then_some(preset.tilt_scatter),
        tilt_texture_density: (preset.tilt_texture_density > 0.0)
            .then_some(preset.tilt_texture_density),
        hue_jitter: (preset.hue_jitter > 1e-4).then_some(preset.hue_jitter.clamp(0.0, 1.0)),
        saturation_jitter: (preset.saturation_jitter > 1e-4)
            .then_some(preset.saturation_jitter.clamp(0.0, 1.0)),
        lightness_jitter: (preset.lightness_jitter > 1e-4)
            .then_some(preset.lightness_jitter.clamp(0.0, 1.0)),
        fg_bg_jitter: (preset.fg_bg_jitter > 1e-4).then_some(preset.fg_bg_jitter.clamp(0.0, 1.0)),
        color_pressure_shift: (preset.color_pressure_shift.abs() > 1e-4)
            .then_some(preset.color_pressure_shift.clamp(-1.0, 1.0)),
        color_velocity_shift: (preset.color_velocity_shift.abs() > 1e-4)
            .then_some(preset.color_velocity_shift.clamp(-1.0, 1.0)),
        dual_tip_id: preset.dual_tip_id.clone().filter(|s| !s.is_empty()),
        dual_tip_scale: ((preset.dual_tip_scale - 1.0).abs() > 1e-4
            || preset.dual_tip_strength > 1e-4)
            .then_some(preset.dual_tip_scale.clamp(0.1, 4.0)),
        dual_tip_scatter: (preset.dual_tip_scatter > 1e-4)
            .then_some(preset.dual_tip_scatter.clamp(0.0, 2.0)),
        dual_tip_rotation: (preset.dual_tip_rotation.abs() > 1e-4)
            .then_some(preset.dual_tip_rotation),
        dual_tip_strength: (preset.dual_tip_strength > 1e-4)
            .then_some(preset.dual_tip_strength.clamp(0.0, 1.0)),
        dual_tip_blend: (preset.dual_tip_strength > 1e-4
            || preset.dual_tip_blend != DualBrushBlendMode::Multiply)
            .then_some(preset.dual_tip_blend),
        paper_texture_id: preset.texture_id.clone().or_else(|| {
            (preset.texture_kind != BrushTextureKind::None)
                .then(|| preset.texture_kind.id().to_owned())
        }),
        paper_texture_strength: (preset.texture_strength > 0.0).then_some(preset.texture_strength),
        paper_texture_scale: Some(preset.texture_scale),
        min_size_ratio: Some(preset.pressure_size.min),
        max_size_ratio: Some(preset.pressure_size.max),
        min_opacity: Some(preset.pressure_opacity.min),
        max_opacity: Some(preset.pressure_opacity.max),
        size_curve: encode_package_curve(&preset.pressure_size),
        opacity_curve: encode_package_curve(&preset.pressure_opacity),
        pressure_curve: None,
        author: preset.author.clone(),
        license: preset
            .license
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
    }
}

/// Serializes one or more [`BrushPreset`] items alongside referenced tip and texture bitmap assets
/// into a `.saierbrush` JSON package.
pub fn export_brush_package_with_assets(
    package_name: &str,
    presets: &[BrushPreset],
    tips: &[&CustomBrushTip],
    textures: &[(&str, &CustomBrushTexture)],
) -> Result<String, BrushPackageError> {
    let Some(first) = presets.first() else {
        return Err(BrushPackageError::EmptyPresets);
    };

    let mut tip_assets = Vec::new();
    for t in tips {
        if tip_assets.iter().any(|a: &BrushBitmapAssetV1| a.id == t.id) {
            continue;
        }
        let expected_len = (t.width as usize).saturating_mul(t.height as usize);
        if t.width == 0
            || t.height == 0
            || t.width > MAX_BRUSH_ASSET_DIM
            || t.height > MAX_BRUSH_ASSET_DIM
            || t.alpha.len() != expected_len
        {
            return Err(BrushPackageError::InvalidAsset(t.id.clone()));
        }
        if tip_assets.len() >= MAX_BRUSH_ASSETS_PER_KIND {
            return Err(BrushPackageError::PackageLimitExceeded(format!(
                "more than {MAX_BRUSH_ASSETS_PER_KIND} tip assets"
            )));
        }
        tip_assets.push(BrushBitmapAssetV1 {
            id: t.id.clone(),
            name: t.name.clone(),
            kind: "tip".to_owned(),
            width: t.width,
            height: t.height,
            sha256: fnv1a_64_hex(&t.alpha),
            encoding: "raw-gray8-base64".to_owned(),
            data: BASE64_STANDARD.encode(&t.alpha),
        });
    }

    let mut texture_assets = Vec::new();
    for &(tex_id, tex) in textures {
        if texture_assets
            .iter()
            .any(|a: &BrushBitmapAssetV1| a.id == tex_id)
        {
            continue;
        }
        let expected_len = (tex.width as usize).saturating_mul(tex.height as usize);
        if tex.width == 0
            || tex.height == 0
            || tex.width > MAX_BRUSH_ASSET_DIM
            || tex.height > MAX_BRUSH_ASSET_DIM
            || tex.alpha.len() != expected_len
        {
            return Err(BrushPackageError::InvalidAsset(tex_id.to_owned()));
        }
        if texture_assets.len() >= MAX_BRUSH_ASSETS_PER_KIND {
            return Err(BrushPackageError::PackageLimitExceeded(format!(
                "more than {MAX_BRUSH_ASSETS_PER_KIND} texture assets"
            )));
        }
        texture_assets.push(BrushBitmapAssetV1 {
            id: tex_id.to_owned(),
            name: tex.name.clone(),
            kind: "paper".to_owned(),
            width: tex.width,
            height: tex.height,
            sha256: fnv1a_64_hex(&tex.alpha),
            encoding: "raw-gray8-base64".to_owned(),
            data: BASE64_STANDARD.encode(&tex.alpha),
        });
    }

    let pkg_name = if package_name.trim().is_empty() {
        first.name.clone()
    } else {
        package_name.trim().to_owned()
    };

    fn norm_license(p: &BrushPreset) -> Option<&str> {
        p.license
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }
    let pkg_license = match norm_license(first) {
        Some(lic) if presets.iter().all(|p| norm_license(p) == Some(lic)) => lic.to_owned(),
        _ => "custom".to_owned(),
    };

    let support_links = first
        .author
        .as_ref()
        .map(|a| normalize_support_links(&a.support_links))
        .unwrap_or_default();
    let pkg = BrushPackageV1 {
        format: SAIER_BRUSH_PACKAGE_FORMAT.to_owned(),
        version: SAIER_BRUSH_PACKAGE_VERSION,
        package_id: first.id.clone(),
        name: pkg_name,
        description: None,
        author: first.author.clone(),
        license: pkg_license,
        distribution: None,
        full_pack_url: None,
        full_pack_label: None,
        support_links,
        presets: presets.iter().map(preset_to_package_v1).collect(),
        assets: (!tip_assets.is_empty() || !texture_assets.is_empty()).then_some(
            BrushPackageAssetsV1 {
                tips: tip_assets,
                textures: texture_assets,
            },
        ),
        integrity: None,
    };

    let pretty = serde_json::to_string_pretty(&pkg)?;
    if pretty.len() <= MAX_BRUSH_PACKAGE_BYTES {
        return Ok(pretty);
    }
    let compact = serde_json::to_string(&pkg)?;
    if compact.len() <= MAX_BRUSH_PACKAGE_BYTES {
        return Ok(compact);
    }
    Err(BrushPackageError::PackageLimitExceeded(format!(
        "serialized size ({} bytes) exceeds {MAX_BRUSH_PACKAGE_BYTES}-byte limit",
        compact.len()
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stroke::{classify_support_platform, BrushSupportPlatform};

    #[test]
    fn url_sanitization_and_support_links_match_ts_rules() {
        assert_eq!(
            sanitize_https_url("https://afdian.com/a/saier").as_deref(),
            Some("https://afdian.com/a/saier")
        );
        assert!(sanitize_https_url("http://afdian.com/a/saier").is_none());
        assert!(sanitize_https_url("javascript:alert(1)").is_none());
        assert!(sanitize_https_url("https://user:pass@ko-fi.com/a").is_none());
        assert_eq!(
            classify_support_platform("https://afdian.net/a/foo"),
            BrushSupportPlatform::Afdian
        );
        assert_eq!(
            classify_support_platform("https://foo.booth.pm/items/1"),
            BrushSupportPlatform::Booth
        );
        assert_eq!(
            classify_support_platform("https://github.com/sponsors/foo"),
            BrushSupportPlatform::GithubSponsors
        );
        assert_eq!(
            classify_support_platform("https://github.com/foo/bar"),
            BrushSupportPlatform::Website
        );
        assert_eq!(
            BrushSupportPlatform::Website.display_label(false, "https://www.example.org/pack"),
            "example.org"
        );
    }

    #[test]
    fn roundtrips_sample_edition_and_support_links() {
        let raw = r#"{
          "format": "saier.brush-package.v1",
          "version": 1,
          "packageId": "sample-pack",
          "name": "Sample Pack",
          "license": "CC0-1.0",
          "distribution": "sample",
          "fullPackUrl": "https://booth.pm/en/items/99",
          "fullPackLabel": "Full 18-brush set",
          "supportLinks": [
            { "platform": "afdian", "url": "https://afdian.com/a/demo" },
            { "platform": "website", "url": "http://insecure.example/bad" }
          ],
          "presets": [{
            "id": "p1",
            "name": "P1",
            "engine": "simple",
            "tipId": "round-hard",
            "size": 12,
            "opacity": 1,
            "spacing": 0.2,
            "hardness": 0.1
          }]
        }"#;
        let decoded = parse_brush_package_json(raw).expect("sample package parses");
        assert_eq!(
            decoded.package.distribution,
            Some(BrushDistributionMode::Sample)
        );
        assert_eq!(
            decoded.package.full_pack_url.as_deref(),
            Some("https://booth.pm/en/items/99")
        );
        assert_eq!(
            decoded.package.full_pack_label.as_deref(),
            Some("Full 18-brush set")
        );
        assert_eq!(decoded.package.support_links.len(), 1);
        assert_eq!(
            decoded.package.support_links[0].platform,
            BrushSupportPlatform::Afdian
        );
    }

    #[test]
    fn raw_json_digest_matches_every_curated_catalog_entry() {
        let catalog = include_str!("../../../site/public/brushes/catalog.json");
        let fields = extract_json_object_field_slices(catalog).expect("catalog root object");
        let entries_raw = fields
            .iter()
            .find(|(k, _)| k == "entries")
            .map(|(_, v)| *v)
            .expect("entries field");
        let entries = extract_json_array_element_slices(entries_raw).expect("entries array");
        assert_eq!(entries.len(), 10);
        for entry_raw in entries {
            let ef = extract_json_object_field_slices(entry_raw).expect("entry object");
            let slug = ef
                .iter()
                .find(|(k, _)| k == "slug")
                .map(|(_, v)| *v)
                .unwrap_or("?");
            let pkg_raw = ef
                .iter()
                .find(|(k, _)| k == "package")
                .map(|(_, v)| *v)
                .expect("package field");
            let pkg_val: serde_json::Value = serde_json::from_str(pkg_raw).expect("valid pkg json");
            let expected = pkg_val["integrity"]["digest"]
                .as_str()
                .expect("integrity digest");
            let computed =
                compute_brush_package_digest_from_raw_json(pkg_raw).expect("computed raw digest");
            assert_eq!(computed, expected, "digest mismatch for {slug}");
        }
    }
}
