use serde::{Deserialize, Serialize};

use saier_scene::{
    f32_to_u16, linear_to_srgb_f32, srgb_to_linear_f32, u16_to_f32, SelectionMask, TileBuffer,
    TileCoord, TILE_SIZE,
};

use crate::input::{PressureCurve, StrokePoint};
use crate::pigment::{
    composite_pigment_over_premul, composite_srgb_over_premul_with_src_srgb, linear_rgb_to_srgb,
    mix_linear_rgb_with_pigment, ColorMixSpace, DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
};
use crate::rng::SplitMix64;
use crate::texture::{sample_brush_texture, BrushTextureKind, CustomBrushTexture, CustomBrushTip};

const fn default_pigment_luminance_preserve() -> f32 {
    DEFAULT_PIGMENT_LUMINANCE_PRESERVE
}

const fn default_dual_tip_scale() -> f32 {
    1.0
}

const fn default_texture_scale() -> f32 {
    1.0
}

const fn default_roundness() -> f32 {
    1.0
}

const fn default_seed() -> u64 {
    0x9e37_79b9_7f4a_7c15
}

fn default_tip_id() -> String {
    "round-hard".to_owned()
}

pub const TILT_DEADZONE: f32 = 0.05;

/// Evaluated stylus tilt state derived from normalized `(tilt_x, tilt_y)` in `[-1.0, 1.0]`.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct TiltSample {
    /// Clamped normalized tilt magnitude in `[0.0, 1.0]` (`0` = upright perpendicular to tablet).
    pub magnitude: f32,
    /// Stylus altitude angle above the tablet plane in radians (`PI/2` = upright, `0` = flat).
    pub altitude_rad: f32,
    /// Stylus azimuth angle in radians (`atan2(tilt_y, tilt_x)`); `0.0` inside deadzone.
    pub azimuth_rad: f32,
    /// Effective normalized tilt factor `[0.0, 1.0]` after [`TILT_DEADZONE`] remapping.
    pub effective: f32,
}

#[inline]
fn wrap_angle_pi(rad: f32) -> f32 {
    (rad + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

#[inline]
fn blend_angle_circular(base: f32, target: f32, weight: f32) -> f32 {
    let w = weight.clamp(0.0, 1.0);
    if w <= 0.0 {
        return base;
    }
    if w >= 1.0 {
        return target;
    }
    let (sb, cb) = base.sin_cos();
    let (st, ct) = target.sin_cos();
    let vx = (1.0 - w) * cb + w * ct;
    let vy = (1.0 - w) * sb + w * st;
    if vx * vx + vy * vy < 1e-6 {
        base + wrap_angle_pi(target - base) * w
    } else {
        vy.atan2(vx)
    }
}

/// Rotates projected 3D stylus tilt vectors from viewport space into document space
/// so canvas rotation and horizontal flip preserve azimuth and altitude accurately.
#[must_use]
pub fn transform_tilt_to_doc(
    tilt_x: f32,
    tilt_y: f32,
    view_rotation_rad: f32,
    flip_h: bool,
) -> (f32, f32) {
    let tx = if tilt_x.is_finite() {
        tilt_x.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let ty = if tilt_y.is_finite() {
        tilt_y.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    if tx == 0.0 && ty == 0.0 {
        return (0.0, 0.0);
    }
    let max_rad = 89.95_f32.to_radians();
    let px = (tx * std::f32::consts::FRAC_PI_2)
        .clamp(-max_rad, max_rad)
        .tan();
    let py = (ty * std::f32::consts::FRAC_PI_2)
        .clamp(-max_rad, max_rad)
        .tan();
    let (s, c) = view_rotation_rad.sin_cos();
    let mut ux = px * c + py * s;
    let uy = -px * s + py * c;
    if flip_h {
        ux = -ux;
    }
    (
        (ux.atan() / std::f32::consts::FRAC_PI_2).clamp(-1.0, 1.0),
        (uy.atan() / std::f32::consts::FRAC_PI_2).clamp(-1.0, 1.0),
    )
}

/// Evaluates stylus tilt magnitude, altitude, azimuth, and deadzone-remapped factor
/// using spherical planar projection of `(tilt_x, tilt_y)` axis angles.
#[must_use]
pub fn evaluate_tilt(tilt_x: f32, tilt_y: f32) -> TiltSample {
    let tx = if tilt_x.is_finite() {
        tilt_x.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let ty = if tilt_y.is_finite() {
        tilt_y.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let max_rad = 89.95_f32.to_radians();
    let theta_x = (tx * std::f32::consts::FRAC_PI_2).clamp(-max_rad, max_rad);
    let theta_y = (ty * std::f32::consts::FRAC_PI_2).clamp(-max_rad, max_rad);
    let px = theta_x.tan();
    let py = theta_y.tan();
    let r = px.hypot(py);
    let at_horizon = tx.abs() >= 1.0 || ty.abs() >= 1.0;
    let (magnitude, altitude_rad) = if at_horizon {
        (1.0, 0.0)
    } else {
        let zenith = r.atan().clamp(0.0, std::f32::consts::FRAC_PI_2);
        let mag = (zenith / std::f32::consts::FRAC_PI_2).clamp(0.0, 1.0);
        let alt = (std::f32::consts::FRAC_PI_2 - zenith).clamp(0.0, std::f32::consts::FRAC_PI_2);
        (mag, alt)
    };
    if magnitude <= TILT_DEADZONE {
        TiltSample {
            magnitude,
            altitude_rad,
            azimuth_rad: 0.0,
            effective: 0.0,
        }
    } else {
        let effective = ((magnitude - TILT_DEADZONE) / (1.0 - TILT_DEADZONE)).clamp(0.0, 1.0);
        let azimuth_rad = py.atan2(px);
        TiltSample {
            magnitude,
            altitude_rad,
            azimuth_rad,
            effective,
        }
    }
}

/// Known creator support / store platforms recognized by strict HTTPS hostname matching.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BrushSupportPlatform {
    Afdian,
    Kofi,
    Gumroad,
    Booth,
    Patreon,
    GithubSponsors,
    Website,
}

impl BrushSupportPlatform {
    /// Returns a human-readable platform label (or explicit hostname for generic websites).
    #[must_use]
    pub fn display_label(self, is_zh: bool, url: &str) -> String {
        match self {
            Self::Afdian => {
                if is_zh {
                    "爱发电".to_owned()
                } else {
                    "Afdian".to_owned()
                }
            }
            Self::Kofi => "Ko-fi".to_owned(),
            Self::Gumroad => "Gumroad".to_owned(),
            Self::Booth => "BOOTH".to_owned(),
            Self::Patreon => "Patreon".to_owned(),
            Self::GithubSponsors => "GitHub Sponsors".to_owned(),
            Self::Website => {
                if let Some(host) = extract_https_host(url) {
                    host.strip_prefix("www.").unwrap_or(&host).to_owned()
                } else if is_zh {
                    "外链".to_owned()
                } else {
                    "Website".to_owned()
                }
            }
        }
    }
}

/// Optional validated HTTPS creator support or external store link.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrushSupportLink {
    pub platform: BrushSupportPlatform,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Distribution edition for portable brush packages and marketplace entries.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BrushDistributionMode {
    #[default]
    Free,
    Sample,
}

/// Maximum allowed length for external HTTPS URLs in brush metadata.
pub const MAX_EXTERNAL_URL_LEN: usize = 512;
/// Maximum number of deduplicated creator support links per package/author.
pub const MAX_SUPPORT_LINKS: usize = 4;
/// Maximum allowed length for optional full-pack store button labels.
pub const MAX_FULL_PACK_LABEL_LEN: usize = 80;

/// Extracts the lowercased hostname from a syntactically safe `https://` URL without userinfo.
#[must_use]
pub fn extract_https_host(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_EXTERNAL_URL_LEN {
        return None;
    }
    if trimmed.bytes().any(|b| b <= 32 || b == 127) {
        return None;
    }
    let rest = trimmed.strip_prefix("https://").or_else(|| {
        if trimmed.len() >= 8 && trimmed[..8].eq_ignore_ascii_case("https://") {
            Some(&trimmed[8..])
        } else {
            None
        }
    })?;
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let close = after_open.find(']')?;
        let h = &authority[..=close + 1];
        let rem = &after_open[close + 1..];
        let p = if rem.is_empty() {
            None
        } else {
            Some(rem.strip_prefix(':')?)
        };
        (h, p)
    } else if let Some(colon) = authority.rfind(':') {
        let h = &authority[..colon];
        let p = &authority[colon + 1..];
        (h, Some(p))
    } else {
        (authority, None)
    };
    if host.is_empty() || host.contains(':') && !host.starts_with('[') {
        return None;
    }
    if let Some(p) = port {
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let Ok(port_num) = p.parse::<u16>() else {
            return None;
        };
        if port_num == 0 {
            return None;
        }
    }
    Some(host.to_ascii_lowercase())
}

/// Validates an external HTTPS URL, rejecting non-HTTPS schemes, userinfo, whitespace/control chars,
/// and strings exceeding [`MAX_EXTERNAL_URL_LEN`].
#[must_use]
pub fn sanitize_https_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let _host = extract_https_host(trimmed)?;
    let rest = &trimmed[8..];
    let normalized = if !rest.contains('/') {
        format!("https://{rest}/")
    } else {
        format!("https://{rest}")
    };
    (normalized.len() <= MAX_EXTERNAL_URL_LEN).then_some(normalized)
}

/// Classifies a sanitized HTTPS URL into a known creator support/store platform.
#[must_use]
pub fn classify_support_platform(url: &str) -> BrushSupportPlatform {
    let Some(host) = extract_https_host(url) else {
        return BrushSupportPlatform::Website;
    };
    let is_host = |domain: &str| host == domain || host.ends_with(&format!(".{domain}"));
    if is_host("afdian.com") || is_host("afdian.net") {
        BrushSupportPlatform::Afdian
    } else if is_host("ko-fi.com") {
        BrushSupportPlatform::Kofi
    } else if is_host("gumroad.com") {
        BrushSupportPlatform::Gumroad
    } else if is_host("booth.pm") {
        BrushSupportPlatform::Booth
    } else if is_host("patreon.com") {
        BrushSupportPlatform::Patreon
    } else if is_host("github.com") {
        let rest = &url.trim()[8..];
        let path = rest.find('/').map(|i| &rest[i..]).unwrap_or("");
        if path.len() >= 10 && path[..10].eq_ignore_ascii_case("/sponsors/") {
            BrushSupportPlatform::GithubSponsors
        } else {
            BrushSupportPlatform::Website
        }
    } else {
        BrushSupportPlatform::Website
    }
}

/// Sanitizes, classifies, deduplicates, and caps creator support links at [`MAX_SUPPORT_LINKS`].
#[must_use]
pub fn normalize_support_links(links: &[BrushSupportLink]) -> Vec<BrushSupportLink> {
    let mut out = Vec::with_capacity(links.len().min(MAX_SUPPORT_LINKS));
    for link in links {
        if out.len() >= MAX_SUPPORT_LINKS {
            break;
        }
        let Some(url) = sanitize_https_url(&link.url) else {
            continue;
        };
        if out
            .iter()
            .any(|existing: &BrushSupportLink| existing.url == url)
        {
            continue;
        }
        let platform = classify_support_platform(&url);
        let label = link
            .label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(64).collect::<String>());
        out.push(BrushSupportLink {
            platform,
            url,
            label,
        });
    }
    out
}

/// Optional author metadata for shared/marketplace presets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrushAuthor {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        rename = "supportLinks"
    )]
    pub support_links: Vec<BrushSupportLink>,
}

/// Alpha blend mode combining a primary brush tip mask with a tiled secondary dual-brush tip mask.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DualBrushBlendMode {
    #[default]
    Multiply,
    Subtract,
    Min,
    Overlay,
}

impl DualBrushBlendMode {
    /// Encodes the blend mode into a GPU-friendly integer discriminant (`0..=3`).
    #[must_use]
    pub const fn to_u32(self) -> u32 {
        match self {
            Self::Multiply => 0,
            Self::Subtract => 1,
            Self::Min => 2,
            Self::Overlay => 3,
        }
    }

    /// Decodes a GPU-friendly integer discriminant (`0..=3`) into [`DualBrushBlendMode`].
    #[must_use]
    pub const fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::Subtract,
            2 => Self::Min,
            3 => Self::Overlay,
            _ => Self::Multiply,
        }
    }
}

/// Quantizes a dual-tip strength identically to `GpuLiveDab::from_brush_dab` (`unorm8`)
/// so CPU and GPU evaluate the exact same dual-brush blend threshold (no binary flips).
#[inline]
#[must_use]
pub const fn canonical_dual_tip_strength(strength: f32) -> f32 {
    if strength > 1e-4 {
        let c = if strength > 1.0 { 1.0 } else { strength };
        let mut q = (c * 255.0 + 0.5) as u32;
        if q < 1 {
            q = 1;
        } else if q > 255 {
            q = 255;
        }
        q as f32 / 255.0
    } else {
        0.0
    }
}

/// Combines primary tip alpha with a secondary dual-brush tip sample in `[0, 1]`.
#[inline]
#[must_use]
pub fn combine_dual_brush_alpha(
    primary: f32,
    secondary: f32,
    strength: f32,
    mode: DualBrushBlendMode,
) -> f32 {
    let s = canonical_dual_tip_strength(strength);
    if s <= 1e-4 {
        return primary;
    }
    match mode {
        DualBrushBlendMode::Multiply => primary * (1.0 - s + s * secondary),
        DualBrushBlendMode::Subtract => (primary - secondary * s).clamp(0.0, 1.0),
        DualBrushBlendMode::Min => primary + (primary.min(secondary) - primary) * s,
        DualBrushBlendMode::Overlay => {
            let ov = if primary < 0.5 {
                2.0 * primary * secondary
            } else {
                1.0 - 2.0 * (1.0 - primary) * (1.0 - secondary)
            };
            (primary + (ov - primary) * s).clamp(0.0, 1.0)
        }
    }
}

/// Brush preset configuration evaluated purely in document space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrushPreset {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default)]
    pub sort_order: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture_id: Option<String>,
    pub base_radius: f32,
    pub spacing: f32,
    pub hardness: f32,
    pub opacity: f32,
    pub pressure_size: PressureCurve,
    pub pressure_opacity: PressureCurve,
    #[serde(default)]
    pub texture_kind: BrushTextureKind,
    #[serde(default)]
    pub texture_strength: f32,
    #[serde(default = "default_texture_scale")]
    pub texture_scale: f32,
    #[serde(default)]
    pub texture_edge_only: f32,
    #[serde(default = "default_tip_id")]
    pub tip_id: String,
    #[serde(default = "default_roundness")]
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
    #[serde(default = "default_seed")]
    pub seed: u64,
    #[serde(default)]
    pub smudge: f32,
    #[serde(default)]
    pub color_amount: f32,
    #[serde(default)]
    pub dilution: f32,
    #[serde(default)]
    pub persistence: f32,
    #[serde(default)]
    pub wet_edge: f32,
    #[serde(default)]
    pub blending: f32,
    /// Lower bound for wet mixing pressure. Below it, a full pressure-load
    /// response picks up existing paint without adding fresh pigment.
    #[serde(default)]
    pub mix_pressure_floor: f32,
    /// Reduce fresh pigment at light pressure (0 disables the response).
    #[serde(default)]
    pub pressure_color_load: f32,
    /// Increase canvas pickup at light pressure.
    #[serde(default)]
    pub pressure_blending: f32,
    /// Increase dilution at light pressure.
    #[serde(default)]
    pub pressure_dilution: f32,
    #[serde(default)]
    pub keep_opacity: bool,
    #[serde(default)]
    pub binary_mode: bool,
    #[serde(default)]
    pub pigment_mix: f32,
    #[serde(default)]
    pub color_mix_space: ColorMixSpace,
    #[serde(default = "default_pigment_luminance_preserve")]
    pub pigment_luminance_preserve: f32,
    #[serde(default)]
    pub water_amount: f32,
    #[serde(default)]
    pub water_diffusion: f32,
    #[serde(default)]
    pub granulation: f32,
    #[serde(default)]
    pub backrun_strength: f32,
    #[serde(default)]
    pub impasto_depth: f32,
    #[serde(default)]
    pub impasto_gloss: f32,
    #[serde(default)]
    pub tilt_size: f32,
    #[serde(default)]
    pub tilt_roundness: f32,
    #[serde(default)]
    pub tilt_angle_follow: f32,
    #[serde(default)]
    pub tilt_scatter: f32,
    #[serde(default)]
    pub tilt_texture_density: f32,
    #[serde(default)]
    pub hue_jitter: f32,
    #[serde(default)]
    pub saturation_jitter: f32,
    #[serde(default)]
    pub lightness_jitter: f32,
    #[serde(default)]
    pub fg_bg_jitter: f32,
    #[serde(default)]
    pub color_pressure_shift: f32,
    #[serde(default)]
    pub color_velocity_shift: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dual_tip_id: Option<String>,
    #[serde(default = "default_dual_tip_scale")]
    pub dual_tip_scale: f32,
    #[serde(default)]
    pub dual_tip_scatter: f32,
    #[serde(default)]
    pub dual_tip_rotation: f32,
    #[serde(default)]
    pub dual_tip_strength: f32,
    #[serde(default)]
    pub dual_tip_blend: DualBrushBlendMode,
    /// Optional tool role hint (`"blur"`, `"smudge"`, `"watercolor"`, etc.) preserved across
    /// `.saierbrush` and SAI2 `.ini` imports so presets activate the matching tool engine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_hint: Option<String>,
    /// Pre-M5-03 legacy tilt evaluator toggle for unversioned vector/trajectory replay.
    #[serde(default, skip)]
    pub legacy_tilt: bool,
    /// Pre-M12-04 legacy dab radius floor (`>= 0.5px`) for unversioned (`!stamp_v2`) replay.
    #[serde(default, skip)]
    pub legacy_dab_radius: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<BrushAuthor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
}

impl BrushPreset {
    /// Pressure-mixed brushes adjust spacing at each stamp during a pressure ramp.
    #[must_use]
    pub fn uses_pressure_spacing(&self) -> bool {
        self.pressure_color_load > 0.0
            || self.pressure_blending > 0.0
            || self.pressure_dilution > 0.0
    }

    /// Standard crisp ink pen preset.
    #[must_use]
    pub fn default_pen(radius: f32) -> Self {
        Self {
            id: "pen".to_owned(),
            name: "Ink Pen".to_owned(),
            icon: None,
            group: None,
            sort_order: 0,
            texture_id: None,
            base_radius: radius.max(0.5),
            spacing: 0.10,
            hardness: 0.9,
            opacity: 1.0,
            pressure_size: PressureCurve::with_gamma(1.0, 0.05, 1.0),
            pressure_opacity: PressureCurve::with_gamma(1.0, 0.65, 1.0),
            texture_kind: BrushTextureKind::None,
            texture_strength: 0.0,
            texture_scale: 1.0,
            texture_edge_only: 0.0,
            tip_id: "round-hard".to_owned(),
            roundness: 1.0,
            rotation: 0.0,
            angle_follow: false,
            scatter: 0.0,
            size_jitter: 0.0,
            opacity_jitter: 0.0,
            angle_jitter: 0.0,
            seed: default_seed(),
            smudge: 0.0,
            color_amount: 1.0,
            dilution: 0.0,
            persistence: 0.0,
            wet_edge: 0.0,
            blending: 0.0,
            mix_pressure_floor: 0.0,
            pressure_color_load: 0.0,
            pressure_blending: 0.0,
            pressure_dilution: 0.0,
            keep_opacity: false,
            binary_mode: false,
            pigment_mix: 0.0,
            color_mix_space: ColorMixSpace::Linear,
            pigment_luminance_preserve: DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
            water_amount: 0.0,
            water_diffusion: 0.0,
            granulation: 0.0,
            backrun_strength: 0.0,
            impasto_depth: 0.0,
            impasto_gloss: 0.0,
            tilt_size: 0.0,
            tilt_roundness: 0.0,
            tilt_angle_follow: 0.0,
            tilt_scatter: 0.0,
            tilt_texture_density: 0.0,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            lightness_jitter: 0.0,
            fg_bg_jitter: 0.0,
            color_pressure_shift: 0.0,
            color_velocity_shift: 0.0,
            dual_tip_id: None,
            dual_tip_scale: 1.0,
            dual_tip_scatter: 0.0,
            dual_tip_rotation: 0.0,
            dual_tip_strength: 0.0,
            dual_tip_blend: DualBrushBlendMode::Multiply,
            tool_hint: None,
            legacy_tilt: false,
            legacy_dab_radius: false,
            author: None,
            license: None,
        }
    }

    /// Soft-edged shading / airbrush preset.
    #[must_use]
    pub fn default_airbrush(radius: f32) -> Self {
        Self {
            id: "airbrush".to_owned(),
            name: "Soft Airbrush".to_owned(),
            base_radius: radius.max(1.0),
            spacing: 0.12,
            hardness: 0.15,
            opacity: 0.35,
            pressure_size: PressureCurve::with_gamma(1.0, 0.5, 1.0),
            pressure_opacity: PressureCurve::with_gamma(1.2, 0.05, 1.0),
            tip_id: "airbrush-soft".to_owned(),
            tilt_size: 0.35,
            tilt_roundness: 0.30,
            tilt_angle_follow: 0.85,
            tilt_scatter: 0.0,
            tilt_texture_density: 0.0,
            ..Self::default_pen(radius)
        }
    }

    /// Strict zero-antialiasing pixel/binary pen preset (SAI2 Binary Pen).
    #[must_use]
    pub fn default_binary_pen(radius: f32) -> Self {
        Self {
            id: "binary_pen".to_owned(),
            name: "Binary Pen".to_owned(),
            base_radius: radius.max(0.5),
            spacing: 0.12,
            hardness: 1.0,
            opacity: 1.0,
            pressure_size: PressureCurve::with_gamma(1.0, 0.10, 1.0),
            pressure_opacity: PressureCurve::with_gamma(1.0, 1.0, 1.0),
            texture_kind: BrushTextureKind::None,
            texture_strength: 0.0,
            binary_mode: true,
            tool_hint: Some("binary_pen".to_owned()),
            ..Self::default_pen(radius)
        }
    }

    /// Calibrated SAI2-style sketching pencil with soft paper grain taper.
    #[must_use]
    pub fn default_sai2_pencil(radius: f32) -> Self {
        Self {
            id: "sai2_pencil".to_owned(),
            name: "SAI2 Pencil".to_owned(),
            base_radius: radius.max(0.5),
            spacing: 0.10,
            hardness: 0.68,
            opacity: 0.82,
            pressure_size: PressureCurve::with_gamma(1.0, 0.25, 1.0),
            pressure_opacity: PressureCurve::with_gamma(1.08, 0.12, 0.96),
            texture_kind: BrushTextureKind::PaperGrain,
            texture_strength: 0.38,
            texture_scale: 0.95,
            texture_edge_only: 0.25,
            tip_id: "pencil-grain".to_owned(),
            tool_hint: Some("pencil".to_owned()),
            ..Self::default_pencil(radius)
        }
    }

    /// Calibrated SAI2-style marker with subtle canvas blending and dilution.
    #[must_use]
    pub fn default_sai2_marker(radius: f32) -> Self {
        Self {
            id: "sai2_marker".to_owned(),
            name: "SAI2 Marker".to_owned(),
            base_radius: radius.max(0.8),
            spacing: 0.09,
            hardness: 0.74,
            opacity: 0.88,
            roundness: 0.92,
            rotation: 0.0,
            pressure_size: PressureCurve::with_gamma(0.95, 0.55, 1.0),
            pressure_opacity: PressureCurve::with_gamma(1.0, 0.35, 1.0),
            blending: 0.28,
            dilution: 0.12,
            persistence: 0.55,
            color_amount: 0.88,
            tip_id: "round-hard".to_owned(),
            tool_hint: Some("marker".to_owned()),
            ..Self::default_pen(radius)
        }
    }

    /// Calibrated SAI2-style ultra-soft shading airbrush.
    #[must_use]
    pub fn default_sai2_airbrush(radius: f32) -> Self {
        Self {
            id: "sai2_airbrush".to_owned(),
            name: "SAI2 Airbrush".to_owned(),
            base_radius: radius.max(1.0),
            spacing: 0.10,
            hardness: 0.05,
            opacity: 0.32,
            pressure_size: PressureCurve::with_gamma(1.0, 0.55, 1.0),
            pressure_opacity: PressureCurve::with_gamma(1.25, 0.04, 1.0),
            tip_id: "airbrush-soft".to_owned(),
            tool_hint: Some("airbrush".to_owned()),
            ..Self::default_airbrush(radius)
        }
    }

    /// Calibrated SAI2-style pressure-responsive blur brush.
    #[must_use]
    pub fn default_sai2_blur(radius: f32) -> Self {
        Self {
            id: "sai2_blur".to_owned(),
            name: "SAI2 Blur".to_owned(),
            base_radius: radius.max(1.0),
            spacing: 0.12,
            hardness: 0.25,
            opacity: 0.72,
            pressure_size: PressureCurve::with_gamma(1.0, 0.35, 1.0),
            pressure_opacity: PressureCurve::with_gamma(1.15, 0.12, 1.0),
            tip_id: "round-soft".to_owned(),
            tool_hint: Some("blur".to_owned()),
            ..Self::default_pen(radius)
        }
    }

    /// Calibrated SAI2-style pressure-responsive pure smudge blender.
    #[must_use]
    pub fn default_sai2_smudge(radius: f32) -> Self {
        Self {
            id: "sai2_smudge".to_owned(),
            name: "SAI2 Smudge".to_owned(),
            base_radius: radius.max(1.0),
            spacing: 0.10,
            hardness: 0.40,
            opacity: 0.75,
            pressure_size: PressureCurve::with_gamma(1.0, 0.25, 1.0),
            pressure_opacity: PressureCurve::with_gamma(1.10, 0.15, 1.0),
            blending: 1.0,
            persistence: 0.78,
            color_amount: 0.0,
            tip_id: "round-soft".to_owned(),
            tool_hint: Some("smudge".to_owned()),
            ..Self::default_pen(radius)
        }
    }

    /// Returns the 8-brush calibrated SAI2 Classic Migration Pack with signature default radii.
    #[must_use]
    pub fn sai2_classic_pack() -> [Self; 8] {
        [
            Self::default_sai_gpen(2.0),
            Self::default_sai2_pencil(3.0),
            Self::default_sai2_watercolor(18.0),
            Self::default_sai_watercolor_blend(18.0),
            Self::default_sai2_marker(14.0),
            Self::default_sai2_airbrush(28.0),
            Self::default_sai2_blur(16.0),
            Self::default_binary_pen(1.5),
        ]
    }

    /// Textured sketching pencil preset (SAI2 Pencil).
    #[must_use]
    pub fn default_pencil(radius: f32) -> Self {
        Self {
            id: "pencil".to_owned(),
            name: "Pencil".to_owned(),
            base_radius: radius.max(0.5),
            spacing: 0.14,
            hardness: 0.62,
            opacity: 0.68,
            pressure_size: PressureCurve::with_gamma(1.0, 0.35, 1.0),
            pressure_opacity: PressureCurve::with_gamma(1.1, 0.15, 0.95),
            texture_kind: BrushTextureKind::PaperGrain,
            texture_strength: 0.45,
            texture_scale: 1.0,
            tip_id: "pencil-grain".to_owned(),
            tilt_size: 0.90,
            tilt_roundness: 0.65,
            tilt_angle_follow: 1.0,
            tilt_scatter: 0.25,
            tilt_texture_density: 0.70,
            ..Self::default_pen(radius)
        }
    }

    /// Gritty charcoal stick preset with strong paper tooth and micro-edge jitter.
    #[must_use]
    pub fn default_charcoal(radius: f32) -> Self {
        Self {
            id: "charcoal".to_owned(),
            name: "Charcoal".to_owned(),
            base_radius: radius.max(0.8),
            spacing: 0.14,
            hardness: 0.38,
            opacity: 0.92,
            pressure_size: PressureCurve::with_gamma(1.0, 0.35, 1.0),
            pressure_opacity: PressureCurve::with_gamma(1.05, 0.30, 1.0),
            texture_kind: BrushTextureKind::CharcoalGrain,
            texture_strength: 0.92,
            texture_scale: 1.0,
            texture_edge_only: 0.20,
            tip_id: "charcoal-rough".to_owned(),
            roundness: 0.72,
            angle_follow: true,
            scatter: 0.16,
            size_jitter: 0.22,
            opacity_jitter: 0.12,
            angle_jitter: 0.35,
            tilt_size: 1.15,
            tilt_roundness: 0.72,
            tilt_angle_follow: 1.0,
            tilt_scatter: 0.40,
            tilt_texture_density: 0.85,
            ..Self::default_pen(radius)
        }
    }

    /// Rough crayon / dry marker outline preset with fuzzy tooth and organic edge bite.
    #[must_use]
    pub fn default_crayon(radius: f32) -> Self {
        Self {
            id: "crayon".to_owned(),
            name: "Rough Crayon".to_owned(),
            base_radius: radius.max(0.8),
            spacing: 0.15,
            hardness: 0.50,
            opacity: 0.96,
            pressure_size: PressureCurve::with_gamma(0.95, 0.40, 1.0),
            pressure_opacity: PressureCurve::with_gamma(1.0, 0.45, 1.0),
            texture_kind: BrushTextureKind::CharcoalGrain,
            texture_strength: 0.88,
            texture_scale: 1.15,
            texture_edge_only: 0.65,
            tip_id: "crayon-rough".to_owned(),
            roundness: 0.76,
            angle_follow: true,
            scatter: 0.14,
            size_jitter: 0.20,
            opacity_jitter: 0.08,
            angle_jitter: 0.30,
            tilt_size: 0.75,
            tilt_roundness: 0.55,
            tilt_angle_follow: 0.90,
            tilt_scatter: 0.25,
            tilt_texture_density: 0.65,
            ..Self::default_pen(radius)
        }
    }

    /// Smooth felt-tip / copic marker preset (SAI2 Marker).
    #[must_use]
    pub fn default_marker(radius: f32) -> Self {
        Self {
            id: "marker".to_owned(),
            name: "Marker".to_owned(),
            base_radius: radius.max(0.8),
            spacing: 0.10,
            hardness: 0.78,
            opacity: 0.85,
            pressure_size: PressureCurve::with_gamma(0.9, 0.65, 1.0),
            pressure_opacity: PressureCurve::with_gamma(1.0, 0.45, 1.0),
            tip_id: "marker-chisel".to_owned(),
            roundness: 0.45,
            rotation: -0.45,
            tilt_size: 0.35,
            tilt_roundness: 0.35,
            tilt_angle_follow: 0.90,
            tilt_scatter: 0.0,
            tilt_texture_density: 0.0,
            ..Self::default_pen(radius)
        }
    }

    /// Wet-edge cold-press watercolor wash preset.
    #[must_use]
    pub fn default_watercolor(radius: f32) -> Self {
        Self {
            id: "watercolor".to_owned(),
            name: "Watercolor".to_owned(),
            base_radius: radius.max(1.0),
            spacing: 0.11,
            hardness: 0.35,
            opacity: 0.42,
            pressure_size: PressureCurve::with_gamma(1.0, 0.45, 1.0),
            pressure_opacity: PressureCurve::with_gamma(1.15, 0.15, 1.0),
            texture_kind: BrushTextureKind::WatercolorColdPress,
            texture_strength: 0.48,
            texture_scale: 1.25,
            texture_edge_only: 0.0,
            wet_edge: 0.55,
            dilution: 0.25,
            blending: 0.65,
            size_jitter: 0.04,
            tip_id: "watercolor-wet".to_owned(),
            tilt_size: 0.45,
            tilt_roundness: 0.40,
            tilt_angle_follow: 0.75,
            tilt_scatter: 0.0,
            tilt_texture_density: 0.35,
            ..Self::default_pen(radius)
        }
    }

    /// Natural clustered bristle brush preset.
    #[must_use]
    pub fn default_bristle(radius: f32) -> Self {
        Self {
            id: "bristle".to_owned(),
            name: "Bristle".to_owned(),
            base_radius: radius.max(1.0),
            spacing: 0.10,
            hardness: 0.72,
            opacity: 0.90,
            tip_id: "bristle".to_owned(),
            roundness: 0.85,
            angle_follow: true,
            blending: 0.35,
            persistence: 0.65,
            tilt_size: 0.65,
            tilt_roundness: 0.55,
            tilt_angle_follow: 0.85,
            tilt_scatter: 0.0,
            tilt_texture_density: 0.20,
            ..Self::default_pen(radius)
        }
    }

    /// Wide flat multi-filament bristle rake brush preset.
    #[must_use]
    pub fn default_flat_bristle(radius: f32) -> Self {
        Self {
            id: "flat_bristle".to_owned(),
            name: "Flat Bristle".to_owned(),
            base_radius: radius.max(1.5),
            spacing: 0.09,
            hardness: 0.80,
            opacity: 0.92,
            tip_id: "flat_bristle".to_owned(),
            roundness: 0.65,
            angle_follow: true,
            blending: 0.40,
            persistence: 0.70,
            tilt_size: 0.80,
            tilt_roundness: 0.60,
            tilt_angle_follow: 1.0,
            tilt_scatter: 0.0,
            tilt_texture_density: 0.25,
            ..Self::default_pen(radius)
        }
    }

    /// Spectral Kubelka-Munk pigment-mixing watercolor wash preset.
    #[must_use]
    pub fn default_pigment_watercolor(radius: f32) -> Self {
        Self {
            id: "pigment_watercolor".to_owned(),
            name: "Pigment Watercolor".to_owned(),
            pigment_mix: 1.0,
            pigment_luminance_preserve: DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
            ..Self::default_watercolor(radius)
        }
    }

    /// Spectral Kubelka-Munk pigment-mixing thick oil / bristle brush preset.
    #[must_use]
    pub fn default_pigment_oil(radius: f32) -> Self {
        Self {
            id: "pigment_oil".to_owned(),
            name: "Pigment Oil".to_owned(),
            tip_id: "bristle".to_owned(),
            blending: 0.55,
            persistence: 0.72,
            pigment_mix: 1.0,
            pigment_luminance_preserve: 0.30,
            ..Self::default_bristle(radius)
        }
    }

    /// Wet cold-press watercolor wash preset with anisotropic diffusion, granulation, and backruns.
    #[must_use]
    pub fn default_wet_watercolor(radius: f32) -> Self {
        Self {
            id: "wet_watercolor".to_owned(),
            name: "Wet Watercolor".to_owned(),
            water_amount: 0.78,
            water_diffusion: 0.65,
            granulation: 0.55,
            backrun_strength: 0.60,
            texture_kind: BrushTextureKind::WatercolorColdPress,
            texture_strength: 0.35,
            wet_edge: 0.35,
            dilution: 0.45,
            ..Self::default_pigment_watercolor(radius)
        }
    }

    /// Thick impasto oil preset with 3D paint height ridge, bristle grooves, and specular gloss.
    #[must_use]
    pub fn default_impasto_oil(radius: f32) -> Self {
        Self {
            id: "impasto_oil".to_owned(),
            name: "Impasto Oil".to_owned(),
            tip_id: "flat_bristle".to_owned(),
            roundness: 0.62,
            angle_follow: true,
            impasto_depth: 0.78,
            impasto_gloss: 0.55,
            blending: 0.52,
            persistence: 0.74,
            ..Self::default_pigment_oil(radius)
        }
    }

    /// Palette knife preset that flattens impasto interiors and pushes raised paint ridges to edges.
    #[must_use]
    pub fn default_palette_knife(radius: f32) -> Self {
        Self {
            id: "palette_knife".to_owned(),
            name: "Palette Knife".to_owned(),
            smudge: 0.88,
            blending: 0.92,
            color_amount: 0.08,
            persistence: 0.84,
            pigment_mix: 0.85,
            impasto_depth: 0.65,
            impasto_gloss: 0.65,
            roundness: 0.38,
            angle_follow: true,
            ..Self::default_flat_bristle(radius)
        }
    }

    /// Organic foliage/spatter preset with color jitter, scatter, and pressure/velocity color shifts.
    #[must_use]
    pub fn default_foliage_dynamics(radius: f32) -> Self {
        Self {
            id: "foliage_dynamics".to_owned(),
            name: "Foliage Dynamics".to_owned(),
            base_radius: radius.max(1.0),
            tip_id: "speckle".to_owned(),
            spacing: 0.28,
            scatter: 0.72,
            size_jitter: 0.34,
            angle_jitter: 0.85,
            hue_jitter: 0.12,
            saturation_jitter: 0.18,
            lightness_jitter: 0.16,
            fg_bg_jitter: 0.22,
            color_pressure_shift: 0.25,
            color_velocity_shift: 0.15,
            ..Self::default_pen(radius)
        }
    }

    /// Dual-tip dry chalk preset combining a flat bristle primary tip with a tiled charcoal grain cutout.
    #[must_use]
    pub fn default_dual_chalk(radius: f32) -> Self {
        Self {
            id: "dual_chalk".to_owned(),
            name: "Dual Chalk".to_owned(),
            base_radius: radius.max(1.0),
            tip_id: "flat_bristle".to_owned(),
            roundness: 0.68,
            angle_follow: true,
            spacing: 0.12,
            dual_tip_id: Some("charcoal_rough".to_owned()),
            dual_tip_scale: 0.85,
            dual_tip_scatter: 0.45,
            dual_tip_strength: 0.78,
            dual_tip_blend: DualBrushBlendMode::Multiply,
            lightness_jitter: 0.08,
            color_pressure_shift: 0.20,
            ..Self::default_pen(radius)
        }
    }

    /// Snappy anime / manga Cel G-Pen preset tuned for crisp tapered linework.
    #[must_use]
    pub fn default_sai_gpen(radius: f32) -> Self {
        Self {
            id: "sai_gpen".to_owned(),
            name: "Cel G-Pen".to_owned(),
            base_radius: radius.max(0.5),
            spacing: 0.07,
            hardness: 0.95,
            opacity: 1.0,
            pressure_size: PressureCurve::with_gamma(0.85, 0.04, 1.0),
            pressure_opacity: PressureCurve::with_gamma(0.9, 0.88, 1.0),
            tip_id: "round-hard".to_owned(),
            ..Self::default_pen(radius)
        }
    }

    /// Soft watercolor preset for blending skin tones and shading.
    #[must_use]
    pub fn default_sai_watercolor_blend(radius: f32) -> Self {
        Self {
            id: "sai_watercolor_blend".to_owned(),
            name: "Soft Watercolor Blend".to_owned(),
            base_radius: radius.max(1.5),
            spacing: 0.11,
            hardness: 0.38,
            opacity: 0.82,
            pressure_size: PressureCurve::with_gamma(1.0, 0.45, 1.0),
            pressure_opacity: PressureCurve::with_gamma(1.15, 0.12, 0.95),
            tip_id: "round-soft".to_owned(),
            blending: 0.72,
            pressure_color_load: 0.65,
            pressure_blending: 0.65 * 0.75,
            pressure_dilution: 0.65 * 0.45,
            color_amount: 0.65,
            dilution: 0.42,
            persistence: 0.58,
            wet_edge: 0.0,
            pigment_mix: 0.0,
            color_mix_space: ColorMixSpace::Srgb,
            tool_hint: Some("watercolor".to_owned()),
            ..Self::default_pen(radius)
        }
    }

    /// Tablet watercolor. Light contact carries canvas color, firm strokes reload pigment.
    #[must_use]
    pub fn default_sai2_watercolor(radius: f32) -> Self {
        Self {
            id: "sai2_watercolor".to_owned(),
            name: "Pressure Watercolor".to_owned(),
            spacing: 0.065,
            hardness: 0.76,
            opacity: 0.62,
            tip_id: "round-hard".to_owned(),
            pressure_size: PressureCurve::with_gamma(0.9, 0.30, 1.0),
            pressure_opacity: PressureCurve::with_gamma(1.1, 0.16, 1.0),
            mix_pressure_floor: 0.10,
            pressure_color_load: 1.0,
            pressure_blending: 0.75,
            pressure_dilution: 0.45,
            blending: 0.62,
            dilution: 0.40,
            color_amount: 0.8,
            persistence: 0.74,
            wet_edge: 0.0,
            ..Self::default_sai_watercolor_blend(radius)
        }
    }

    /// Light graphite sketching pencil for loose thumbnails, gestures, and clean underdrawings.
    #[must_use]
    pub fn default_sketch_pencil(radius: f32) -> Self {
        Self {
            id: "sketch_pencil".to_owned(),
            name: "Soft Sketch Pencil".to_owned(),
            base_radius: radius.max(0.8),
            spacing: 0.13,
            hardness: 0.52,
            opacity: 0.55,
            pressure_size: PressureCurve::with_gamma(1.05, 0.30, 1.0),
            pressure_opacity: PressureCurve::with_gamma(1.25, 0.10, 0.88),
            texture_kind: BrushTextureKind::PaperGrain,
            texture_strength: 0.55,
            texture_scale: 0.9,
            tip_id: "pencil-grain".to_owned(),
            roundness: 0.78,
            angle_follow: true,
            tilt_size: 1.10,
            tilt_roundness: 0.70,
            tilt_angle_follow: 1.0,
            tilt_scatter: 0.20,
            tilt_texture_density: 0.75,
            ..Self::default_pen(radius)
        }
    }

    /// Painterly flat-edge gouache / concept-art square brush with subtle optical mixing.
    #[must_use]
    pub fn default_square_gouache(radius: f32) -> Self {
        Self {
            id: "square_gouache".to_owned(),
            name: "Square Gouache".to_owned(),
            base_radius: radius.max(2.0),
            spacing: 0.10,
            hardness: 0.86,
            opacity: 0.92,
            pressure_size: PressureCurve::with_gamma(1.0, 0.45, 1.0),
            pressure_opacity: PressureCurve::with_gamma(1.1, 0.25, 1.0),
            texture_kind: BrushTextureKind::CanvasWeave,
            texture_strength: 0.24,
            texture_scale: 1.1,
            tip_id: "flat_bristle".to_owned(),
            roundness: 0.42,
            angle_follow: true,
            blending: 0.45,
            color_amount: 0.85,
            dilution: 0.12,
            persistence: 0.42,
            pigment_mix: 0.55,
            tilt_roundness: 0.45,
            tilt_angle_follow: 1.0,
            ..Self::default_pen(radius)
        }
    }

    /// Expressive dry bristle ink brush with dual-tip paper break texture.
    #[must_use]
    pub fn default_dry_ink_brush(radius: f32) -> Self {
        Self {
            id: "dry_ink_brush".to_owned(),
            name: "Dry Ink Brush".to_owned(),
            base_radius: radius.max(1.5),
            spacing: 0.10,
            hardness: 0.82,
            opacity: 0.90,
            pressure_size: PressureCurve::with_gamma(0.9, 0.18, 1.0),
            pressure_opacity: PressureCurve::with_gamma(1.1, 0.30, 1.0),
            texture_kind: BrushTextureKind::CharcoalGrain,
            texture_strength: 0.58,
            texture_scale: 1.0,
            tip_id: "bristle".to_owned(),
            roundness: 0.58,
            angle_follow: true,
            size_jitter: 0.10,
            dual_tip_id: Some("speckle".to_owned()),
            dual_tip_scale: 0.95,
            dual_tip_scatter: 0.25,
            dual_tip_strength: 0.45,
            dual_tip_blend: DualBrushBlendMode::Multiply,
            ..Self::default_pen(radius)
        }
    }

    /// Resolves a preset by identifier with fallback to a default pen.
    #[must_use]
    pub fn from_id(id: &str, radius: f32) -> Self {
        match id {
            "binary" | "binary_pen" | "binary-pen" => Self::default_binary_pen(radius),
            "sai_gpen" | "sai-gpen" | "gpen" => Self::default_sai_gpen(radius),
            "sai2_pencil" | "sai2-pencil" => Self::default_sai2_pencil(radius),
            "sai2_marker" | "sai2-marker" => Self::default_sai2_marker(radius),
            "sai2_airbrush" | "sai2-airbrush" => Self::default_sai2_airbrush(radius),
            "blur" | "sai2_blur" | "sai2-blur" => Self::default_sai2_blur(radius),
            "smudge" | "sai2_smudge" | "sai2-smudge" => Self::default_sai2_smudge(radius),
            "sai2_watercolor" | "sai2-watercolor" => Self::default_sai2_watercolor(radius),
            "sai_watercolor_blend" | "sai-watercolor-blend" | "sai_blend" => {
                Self::default_sai_watercolor_blend(radius)
            }
            "sketch_pencil" | "sketch-pencil" => Self::default_sketch_pencil(radius),
            "square_gouache" | "square-gouache" | "gouache" => Self::default_square_gouache(radius),
            "dry_ink_brush" | "dry-ink-brush" | "dry_ink" => Self::default_dry_ink_brush(radius),
            "airbrush" | "soft" => Self::default_airbrush(radius),
            "pencil" => Self::default_pencil(radius),
            "charcoal" => Self::default_charcoal(radius),
            "crayon" | "rough_pen" | "rough" => Self::default_crayon(radius),
            "marker" => Self::default_marker(radius),
            "watercolor" | "wash" => Self::default_watercolor(radius),
            "pigment_watercolor" | "pigment-watercolor" => Self::default_pigment_watercolor(radius),
            "wet_watercolor" | "wet-watercolor" => Self::default_wet_watercolor(radius),
            "bristle" => Self::default_bristle(radius),
            "flat_bristle" | "flat-bristle" => Self::default_flat_bristle(radius),
            "pigment_oil" | "pigment-oil" => Self::default_pigment_oil(radius),
            "impasto_oil" | "impasto-oil" => Self::default_impasto_oil(radius),
            "palette_knife" | "palette-knife" => Self::default_palette_knife(radius),
            "foliage_dynamics" | "foliage-dynamics" | "foliage_scatter" | "foliage-scatter" => {
                Self::default_foliage_dynamics(radius)
            }
            "dual_chalk" | "dual-chalk" => Self::default_dual_chalk(radius),
            _ => {
                let mut pen = Self::default_pen(radius);
                if !id.is_empty() {
                    pen.id = id.to_owned();
                }
                pen
            }
        }
    }
}

const fn default_dab_pressure() -> f32 {
    1.0
}

/// Single brush stamp in document coordinates.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrushDab {
    /// Wet mixing pressure after the pickup threshold, independent of size and opacity.
    #[serde(default = "default_dab_pressure")]
    pub pressure: f32,
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub opacity: f32,
    pub hardness: f32,
    pub color: [f32; 4],
    #[serde(default)]
    pub texture_kind: BrushTextureKind,
    #[serde(default)]
    pub texture_strength: f32,
    #[serde(default = "default_texture_scale")]
    pub texture_scale: f32,
    #[serde(default)]
    pub texture_edge_only: f32,
    #[serde(default = "default_roundness")]
    pub roundness: f32,
    #[serde(default)]
    pub rotation: f32,
    #[serde(default)]
    pub wet_edge: f32,
    #[serde(default)]
    pub dilution: f32,
    #[serde(default)]
    pub binary_mode: bool,
    #[serde(default)]
    pub pigment_mix: f32,
    #[serde(default)]
    pub color_mix_space: ColorMixSpace,
    #[serde(default = "default_pigment_luminance_preserve")]
    pub pigment_luminance_preserve: f32,
    #[serde(default)]
    pub water_amount: f32,
    #[serde(default)]
    pub water_diffusion: f32,
    #[serde(default)]
    pub granulation: f32,
    #[serde(default)]
    pub backrun_strength: f32,
    #[serde(default)]
    pub impasto_depth: f32,
    #[serde(default)]
    pub impasto_gloss: f32,
    #[serde(default)]
    pub dual_tip_strength: f32,
    #[serde(default = "default_dual_tip_scale")]
    pub dual_tip_scale: f32,
    #[serde(default)]
    pub dual_tip_rotation: f32,
    #[serde(default)]
    pub dual_tip_offset: [f32; 2],
    #[serde(default)]
    pub dual_tip_blend: DualBrushBlendMode,
}

impl Default for BrushDab {
    fn default() -> Self {
        Self {
            pressure: default_dab_pressure(),
            x: 0.0,
            y: 0.0,
            radius: 4.0,
            opacity: 1.0,
            hardness: 0.9,
            color: [0.0, 0.0, 0.0, 1.0],
            texture_kind: BrushTextureKind::None,
            texture_strength: 0.0,
            texture_scale: 1.0,
            texture_edge_only: 0.0,
            roundness: 1.0,
            rotation: 0.0,
            wet_edge: 0.0,
            dilution: 0.0,
            binary_mode: false,
            pigment_mix: 0.0,
            color_mix_space: ColorMixSpace::Linear,
            pigment_luminance_preserve: DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
            water_amount: 0.0,
            water_diffusion: 0.0,
            granulation: 0.0,
            backrun_strength: 0.0,
            impasto_depth: 0.0,
            impasto_gloss: 0.0,
            dual_tip_strength: 0.0,
            dual_tip_scale: 1.0,
            dual_tip_rotation: 0.0,
            dual_tip_offset: [0.0, 0.0],
            dual_tip_blend: DualBrushBlendMode::Multiply,
        }
    }
}

const COLOR_RNG_SALT: u64 = 0x517c_c1b7_2722_0a95;
const DUAL_RNG_SALT: u64 = 0x94d0_49bb_1331_11eb;

/// Generates evenly spaced [`BrushDab`] stamps along a stream of [`StrokePoint`]s.
#[derive(Clone, Debug)]
pub struct DabGenerator {
    p0: Option<StrokePoint>,
    p1: Option<StrokePoint>,
    p2: Option<StrokePoint>,
    carry_dist: f32,
    next_wet_dab: Option<f32>,
    contact_peak: f32,
    recorded_spacing: Option<bool>,
    last_angle: f32,
    last_velocity_px_per_ms: f32,
    explicit_seed: bool,
    rng: SplitMix64,
    color_rng: SplitMix64,
    dual_rng: SplitMix64,
}

impl Default for DabGenerator {
    fn default() -> Self {
        let seed = default_seed();
        Self {
            p0: None,
            p1: None,
            p2: None,
            carry_dist: 0.0,
            next_wet_dab: None,
            contact_peak: 0.0,
            recorded_spacing: None,
            last_angle: 0.0,
            last_velocity_px_per_ms: 0.0,
            explicit_seed: false,
            rng: SplitMix64::new(seed),
            color_rng: SplitMix64::new(seed ^ COLOR_RNG_SALT),
            dual_rng: SplitMix64::new(seed ^ DUAL_RNG_SALT),
        }
    }
}

impl DabGenerator {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Honor the recorded sampling mode even when preset defaults have changed.
    #[must_use]
    pub fn for_replay(pressure_spacing: bool) -> Self {
        Self {
            recorded_spacing: Some(pressure_spacing),
            ..Self::default()
        }
    }

    fn reset_stroke_with_seed(&mut self, seed: u64, explicit: bool) {
        self.p0 = None;
        self.p1 = None;
        self.p2 = None;
        self.carry_dist = 0.0;
        self.next_wet_dab = None;
        self.contact_peak = 0.0;
        self.last_angle = 0.0;
        self.last_velocity_px_per_ms = 0.0;
        self.explicit_seed = explicit;
        self.rng = SplitMix64::new(seed);
        self.color_rng = SplitMix64::new(seed ^ COLOR_RNG_SALT);
        self.dual_rng = SplitMix64::new(seed ^ DUAL_RNG_SALT);
    }

    /// Resets stroke interpolation state.
    pub fn begin_stroke(&mut self) {
        self.reset_stroke_with_seed(default_seed(), false);
    }

    /// Resets stroke interpolation and deterministic PRNG with an explicit seed.
    pub fn begin_stroke_with_seed(&mut self, seed: u64) {
        self.reset_stroke_with_seed(seed, true);
    }

    /// Emits spaced dabs along a C1-continuous centripetal Catmull-Rom spline
    /// with 1-point lookahead and adaptive flatness subdivision.
    pub fn add_point(
        &mut self,
        preset: &BrushPreset,
        color: [f32; 4],
        point: StrokePoint,
    ) -> Vec<BrushDab> {
        self.add_point_with_secondary(preset, color, None, point)
    }

    /// Emits spaced dabs along a C1-continuous centripetal Catmull-Rom spline,
    /// using an optional `secondary_color` (background color) for color dynamics.
    pub fn add_point_with_secondary(
        &mut self,
        preset: &BrushPreset,
        color: [f32; 4],
        secondary_color: Option<[f32; 4]>,
        point: StrokePoint,
    ) -> Vec<BrushDab> {
        let mut dabs = Vec::new();
        if !point.x.is_finite() || !point.y.is_finite() || !point.pressure.is_finite() {
            return dabs;
        }
        let Some(p1) = self.p1 else {
            if !self.explicit_seed {
                self.rng = SplitMix64::new(preset.seed);
                self.color_rng = SplitMix64::new(preset.seed ^ COLOR_RNG_SALT);
                self.dual_rng = SplitMix64::new(preset.seed ^ DUAL_RNG_SALT);
            }
            self.last_velocity_px_per_ms = 0.0;
            dabs.push(make_dab(
                preset,
                color,
                secondary_color,
                point,
                self.last_angle,
                self.last_velocity_px_per_ms,
                &mut self.rng,
                &mut self.color_rng,
                &mut self.dual_rng,
            ));
            self.p0 = None;
            self.p1 = Some(point);
            self.contact_peak = point.pressure;
            self.p2 = None;
            self.carry_dist = 0.0;
            self.next_wet_dab = None;
            return dabs;
        };

        let Some(p2) = self.p2 else {
            if (point.x - p1.x).hypot(point.y - p1.y) <= 1e-4 {
                // A tablet can report contact before pressure rises. Stamp on
                // crossing the pickup boundary, then only on substantial new
                // peaks. A held pen must not pool paint at the report rate.
                if self
                    .recorded_spacing
                    .unwrap_or_else(|| preset.uses_pressure_spacing())
                {
                    let floor = preset.mix_pressure_floor;
                    let crossed = self.contact_peak <= floor && point.pressure > floor;
                    if crossed
                        || (point.pressure > floor && point.pressure - self.contact_peak >= 0.125)
                    {
                        self.contact_peak = point.pressure;
                        dabs.push(make_dab(
                            preset,
                            color,
                            secondary_color,
                            point,
                            self.last_angle,
                            0.0,
                            &mut self.rng,
                            &mut self.color_rng,
                            &mut self.dual_rng,
                        ));
                    }
                    self.p1 = Some(point);
                }
                return dabs;
            }
            self.p2 = Some(point);
            return dabs;
        };

        if (point.x - p2.x).hypot(point.y - p2.y) <= 1e-4 {
            return dabs;
        }

        let q0 = self.p0.unwrap_or_else(|| reflect_stroke_point(p1, p2));
        self.emit_spline_segment(preset, color, secondary_color, q0, p1, p2, point, &mut dabs);
        self.p0 = Some(p1);
        self.p1 = Some(p2);
        self.p2 = Some(point);
        dabs
    }

    /// Flushes the remaining 1-point-lag tail segment (`p1 -> p2`) at stroke end
    /// and resets interpolation state.
    pub fn finish_stroke(&mut self, preset: &BrushPreset, color: [f32; 4]) -> Vec<BrushDab> {
        self.finish_stroke_with_secondary(preset, color, None)
    }

    /// Flushes the remaining 1-point-lag tail segment (`p1 -> p2`) at stroke end
    /// with an optional `secondary_color` for color dynamics, then resets interpolation state.
    pub fn finish_stroke_with_secondary(
        &mut self,
        preset: &BrushPreset,
        color: [f32; 4],
        secondary_color: Option<[f32; 4]>,
    ) -> Vec<BrushDab> {
        let mut dabs = Vec::new();
        if let (Some(p1), Some(p2)) = (self.p1, self.p2) {
            let q0 = self.p0.unwrap_or_else(|| reflect_stroke_point(p1, p2));
            let q3 = reflect_stroke_point(p2, p1);
            self.emit_spline_segment(preset, color, secondary_color, q0, p1, p2, q3, &mut dabs);
        }
        self.end_stroke();
        dabs
    }

    /// Read-only preview points `[p1, ...subdivided(p1 -> p2)]` for bridging
    /// the 1-point lookahead lag in live overlays without mutating generator state.
    #[must_use]
    pub fn pending_tail_points(&self) -> Vec<[f32; 2]> {
        let (Some(p1), Some(p2)) = (self.p1, self.p2) else {
            return Vec::new();
        };
        let q0 = self.p0.unwrap_or_else(|| reflect_stroke_point(p1, p2));
        let q3 = reflect_stroke_point(p2, p1);
        let seg = subdivide_catmull_rom_segment(q0, p1, p2, q3);
        let mut out = Vec::with_capacity(seg.len() + 1);
        out.push([p1.x, p1.y]);
        for pt in seg {
            out.push([pt.x, pt.y]);
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_spline_segment(
        &mut self,
        preset: &BrushPreset,
        color: [f32; 4],
        secondary_color: Option<[f32; 4]>,
        q0: StrokePoint,
        q1: StrokePoint,
        q2: StrokePoint,
        q3: StrokePoint,
        out: &mut Vec<BrushDab>,
    ) {
        let mut sub_prev = q1;
        for sub_next in subdivide_catmull_rom_segment(q0, q1, q2, q3) {
            self.emit_segment_dabs(preset, color, secondary_color, sub_prev, sub_next, out);
            sub_prev = sub_next;
        }
    }

    fn emit_segment_dabs(
        &mut self,
        preset: &BrushPreset,
        color: [f32; 4],
        secondary_color: Option<[f32; 4]>,
        prev: StrokePoint,
        point: StrokePoint,
        out: &mut Vec<BrushDab>,
    ) {
        const MAX_DABS_PER_SEGMENT: usize = 100_000;
        let dx = point.x - prev.x;
        let dy = point.y - prev.y;
        let seg_len = dx.hypot(dy);
        if !dx.is_finite() || !dy.is_finite() || !seg_len.is_finite() || seg_len <= 1e-4 {
            return;
        }
        let stroke_angle = dy.atan2(dx);
        self.last_angle = stroke_angle;
        let dt_ms = ((point.time_ms - prev.time_ms) as f32).max(0.5);
        let vel = seg_len / dt_ms;
        self.last_velocity_px_per_ms = vel;

        let spacing = preset.spacing.clamp(0.05, 2.0);
        let step_at = |pressure| {
            let radius = (preset.base_radius * preset.pressure_size.evaluate(pressure)).max(0.5);
            (radius * 2.0 * spacing).max(0.5)
        };
        // Anchor the next wet stamp to the last emitted pressure. Recomputing a
        // shorter interval from the next packet can put stamps behind its start.
        let dynamic = self
            .recorded_spacing
            .unwrap_or_else(|| preset.uses_pressure_spacing());
        let mut step = if dynamic {
            self.next_wet_dab.unwrap_or_else(|| step_at(prev.pressure))
        } else {
            step_at(0.5 * (prev.pressure + point.pressure))
        };
        let mut dist = if dynamic {
            step
        } else {
            step - self.carry_dist
        };
        let mut emitted = 0usize;
        while dist <= seg_len && emitted < MAX_DABS_PER_SEGMENT {
            let t = (dist / seg_len).clamp(0.0, 1.0);
            let interp = StrokePoint {
                x: prev.x + dx * t,
                y: prev.y + dy * t,
                pressure: prev.pressure + (point.pressure - prev.pressure) * t,
                tilt_x: prev.tilt_x + (point.tilt_x - prev.tilt_x) * t,
                tilt_y: prev.tilt_y + (point.tilt_y - prev.tilt_y) * t,
                time_ms: prev.time_ms + (point.time_ms - prev.time_ms) * f64::from(t),
            };
            out.push(make_dab(
                preset,
                color,
                secondary_color,
                interp,
                stroke_angle,
                vel,
                &mut self.rng,
                &mut self.color_rng,
                &mut self.dual_rng,
            ));
            if dynamic {
                step = step_at(interp.pressure);
            }
            dist += step;
            emitted += 1;
        }

        self.next_wet_dab = (dynamic && dist > seg_len).then_some(dist - seg_len);
        self.carry_dist = if dynamic || dist <= seg_len {
            0.0
        } else {
            seg_len - (dist - step)
        };
    }

    /// Ends the active stroke.
    pub fn end_stroke(&mut self) {
        self.reset_stroke_with_seed(default_seed(), false);
    }
}

fn reflect_stroke_point(anchor: StrokePoint, other: StrokePoint) -> StrokePoint {
    StrokePoint {
        x: 2.0 * anchor.x - other.x,
        y: 2.0 * anchor.y - other.y,
        pressure: 2.0 * anchor.pressure - other.pressure,
        tilt_x: 2.0 * anchor.tilt_x - other.tilt_x,
        tilt_y: 2.0 * anchor.tilt_y - other.tilt_y,
        time_ms: 2.0 * anchor.time_ms - other.time_ms,
    }
}

/// Subdivides `q1 -> q2` along a C1-continuous centripetal Catmull-Rom spline segment
/// bounded by Wang's flatness criterion, returning points excluding `q1` and ending at `q2`.
#[must_use]
pub fn subdivide_catmull_rom_segment(
    q0: StrokePoint,
    q1: StrokePoint,
    q2: StrokePoint,
    q3: StrokePoint,
) -> Vec<StrokePoint> {
    const EPSILON: f32 = 1e-4;
    const TOLERANCE_PX: f32 = 0.25;
    const MAX_SUBSTEPS: usize = 64;

    let d01 = (q1.x - q0.x).hypot(q1.y - q0.y);
    let d12 = (q2.x - q1.x).hypot(q2.y - q1.y);
    let d23 = (q3.x - q2.x).hypot(q3.y - q2.y);
    if !d01.is_finite() || !d12.is_finite() || !d23.is_finite() || d12 <= EPSILON {
        return Vec::new();
    }

    let dt0 = d01.max(EPSILON).sqrt();
    let dt1 = d12.max(EPSILON).sqrt();
    let dt2 = d23.max(EPSILON).sqrt();

    let t1x = ((q1.x - q0.x) / dt0 - (q2.x - q0.x) / (dt0 + dt1) + (q2.x - q1.x) / dt1) * dt1;
    let t1y = ((q1.y - q0.y) / dt0 - (q2.y - q0.y) / (dt0 + dt1) + (q2.y - q1.y) / dt1) * dt1;
    let t2x = ((q2.x - q1.x) / dt1 - (q3.x - q1.x) / (dt1 + dt2) + (q3.x - q2.x) / dt2) * dt1;
    let t2y = ((q2.y - q1.y) / dt1 - (q3.y - q1.y) / (dt1 + dt2) + (q3.y - q2.y) / dt2) * dt1;

    let b0x = q1.x;
    let b0y = q1.y;
    let b1x = q1.x + t1x / 3.0;
    let b1y = q1.y + t1y / 3.0;
    let b2x = q2.x - t2x / 3.0;
    let b2y = q2.y - t2y / 3.0;
    let b3x = q2.x;
    let b3y = q2.y;

    let span_x = q2.x - q1.x;
    let span_y = q2.y - q1.y;
    let dd1 = (span_x - (2.0 * t1x + t2x) / 3.0).hypot(span_y - (2.0 * t1y + t2y) / 3.0);
    let dd2 = ((t1x + 2.0 * t2x) / 3.0 - span_x).hypot((t1y + 2.0 * t2y) / 3.0 - span_y);
    let max_dd = dd1.max(dd2);

    if max_dd <= 1e-5 {
        return vec![q2];
    }

    let n_flat = ((0.75 * max_dd) / TOLERANCE_PX).sqrt().ceil() as usize;
    let n_len = (d12 / 8.0).ceil() as usize;
    let sub_steps = n_flat.max(n_len).clamp(2, MAX_SUBSTEPS);

    let mut out = Vec::with_capacity(sub_steps);
    for i in 1..=sub_steps {
        if i == sub_steps {
            out.push(q2);
            break;
        }
        let u = (i as f32) / (sub_steps as f32);
        let inv = 1.0 - u;
        let w0 = inv * inv * inv;
        let w1 = 3.0 * inv * inv * u;
        let w2 = 3.0 * inv * u * u;
        let w3 = u * u * u;

        out.push(StrokePoint {
            x: w0 * b0x + w1 * b1x + w2 * b2x + w3 * b3x,
            y: w0 * b0y + w1 * b1y + w2 * b2y + w3 * b3y,
            pressure: q1.pressure + (q2.pressure - q1.pressure) * u,
            tilt_x: q1.tilt_x + (q2.tilt_x - q1.tilt_x) * u,
            tilt_y: q1.tilt_y + (q2.tilt_y - q1.tilt_y) * u,
            time_ms: q1.time_ms + (q2.time_ms - q1.time_ms) * f64::from(u),
        });
    }
    out
}

#[inline]
fn linear_to_srgb_channel(c: f32) -> f32 {
    linear_to_srgb_f32(c)
}

#[inline]
fn srgb_to_linear_channel(c: f32) -> f32 {
    srgb_to_linear_f32(c)
}

#[inline]
fn srgb_to_hsl(rgb: [f32; 3]) -> [f32; 3] {
    let r = rgb[0].clamp(0.0, 1.0);
    let g = rgb[1].clamp(0.0, 1.0);
    let b = rgb[2].clamp(0.0, 1.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = 0.5 * (max + min);
    let d = max - min;
    if d <= 1e-6 {
        return [0.0, 0.0, l];
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min).max(1e-6)
    } else {
        d / (max + min).max(1e-6)
    };
    let mut h = if (max - r).abs() <= 1e-6 {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if (max - g).abs() <= 1e-6 {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h /= 6.0;
    [h.rem_euclid(1.0), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0)]
}

#[inline]
fn hue_to_rgb(p: f32, q: f32, mut t: f32) -> f32 {
    if t < 0.0 {
        t += 1.0;
    }
    if t > 1.0 {
        t -= 1.0;
    }
    if t < 1.0 / 6.0 {
        return p + (q - p) * 6.0 * t;
    }
    if t < 0.5 {
        return q;
    }
    if t < 2.0 / 3.0 {
        return p + (q - p) * (2.0 / 3.0 - t) * 6.0;
    }
    p
}

#[inline]
fn hsl_to_srgb(hsl: [f32; 3]) -> [f32; 3] {
    let h = hsl[0].rem_euclid(1.0);
    let s = hsl[1].clamp(0.0, 1.0);
    let l = hsl[2].clamp(0.0, 1.0);
    if s <= 1e-6 {
        return [l, l, l];
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    [
        hue_to_rgb(p, q, h + 1.0 / 3.0).clamp(0.0, 1.0),
        hue_to_rgb(p, q, h).clamp(0.0, 1.0),
        hue_to_rgb(p, q, h - 1.0 / 3.0).clamp(0.0, 1.0),
    ]
}

/// Deterministically evaluates per-dab color dynamics (foreground/background mix,
/// HSL jitter, and pressure/velocity color shifts) in linear RGBA.
///
/// When all 6 color-dynamics fields on `preset` are inactive (`abs <= 1e-4`), returns
/// `fg_linear` unchanged without advancing `rng`.
#[must_use]
pub fn apply_color_dynamics(
    fg_linear: [f32; 4],
    bg_linear: Option<[f32; 4]>,
    pressure: f32,
    velocity_px_per_ms: f32,
    preset: &BrushPreset,
    rng: &mut SplitMix64,
) -> [f32; 4] {
    if preset.hue_jitter.abs() <= 1e-4
        && preset.saturation_jitter.abs() <= 1e-4
        && preset.lightness_jitter.abs() <= 1e-4
        && preset.fg_bg_jitter.abs() <= 1e-4
        && preset.color_pressure_shift.abs() <= 1e-4
        && preset.color_velocity_shift.abs() <= 1e-4
    {
        return fg_linear;
    }

    let mut rgb = [
        fg_linear[0].clamp(0.0, 1.0),
        fg_linear[1].clamp(0.0, 1.0),
        fg_linear[2].clamp(0.0, 1.0),
    ];
    let p = pressure.clamp(0.0, 1.0);
    let v_norm = (velocity_px_per_ms / 2.5).clamp(0.0, 1.0);
    let cp = preset.color_pressure_shift.clamp(-1.0, 1.0);
    let cv = preset.color_velocity_shift.clamp(-1.0, 1.0);

    if let Some(bg) = bg_linear {
        let fg_bg = preset.fg_bg_jitter.clamp(0.0, 1.0);
        if fg_bg > 1e-4 || cp.abs() > 1e-4 || cv.abs() > 1e-4 {
            let t_rand = if fg_bg > 1e-4 {
                rng.next_f32() * fg_bg
            } else {
                0.0
            };
            let t_press = if cp > 0.0 {
                (1.0 - p) * cp * 0.45
            } else if cp < 0.0 {
                p * (-cp) * 0.45
            } else {
                0.0
            };
            let t_vel = if cv > 0.0 {
                v_norm * cv * 0.45
            } else if cv < 0.0 {
                (1.0 - v_norm) * (-cv) * 0.45
            } else {
                0.0
            };
            let t = (t_rand + t_press + t_vel).clamp(0.0, 1.0);
            if t > 1e-6 {
                let bg_rgb = [
                    bg[0].clamp(0.0, 1.0),
                    bg[1].clamp(0.0, 1.0),
                    bg[2].clamp(0.0, 1.0),
                ];
                if preset.pigment_mix > 1e-4 {
                    rgb = mix_linear_rgb_with_pigment(
                        rgb,
                        bg_rgb,
                        t,
                        preset.pigment_mix,
                        preset.pigment_luminance_preserve,
                    );
                } else {
                    rgb = [
                        rgb[0] + (bg_rgb[0] - rgb[0]) * t,
                        rgb[1] + (bg_rgb[1] - rgb[1]) * t,
                        rgb[2] + (bg_rgb[2] - rgb[2]) * t,
                    ];
                }
            }
        }
    }

    let srgb = [
        linear_to_srgb_channel(rgb[0]),
        linear_to_srgb_channel(rgb[1]),
        linear_to_srgb_channel(rgb[2]),
    ];
    let mut hsl = srgb_to_hsl(srgb);

    let dh = if preset.hue_jitter > 1e-4 {
        (rng.next_f32() * 2.0 - 1.0) * preset.hue_jitter.clamp(0.0, 1.0) * 0.5
    } else {
        0.0
    } + cv * (v_norm - 0.5) * 0.12;
    let ds = if preset.saturation_jitter > 1e-4 {
        (rng.next_f32() * 2.0 - 1.0) * preset.saturation_jitter.clamp(0.0, 1.0) * 0.5
    } else {
        0.0
    } + cp * (p - 0.5) * 0.35;
    let dl = if preset.lightness_jitter > 1e-4 {
        (rng.next_f32() * 2.0 - 1.0) * preset.lightness_jitter.clamp(0.0, 1.0) * 0.5
    } else {
        0.0
    } + cp * (0.5 - p) * 0.25
        + cv * (v_norm - 0.5) * 0.18;

    hsl[0] = (hsl[0] + dh).rem_euclid(1.0);
    hsl[1] = (hsl[1] + ds).clamp(0.0, 1.0);
    hsl[2] = (hsl[2] + dl).clamp(0.0, 1.0);

    let out_srgb = hsl_to_srgb(hsl);
    [
        srgb_to_linear_channel(out_srgb[0]),
        srgb_to_linear_channel(out_srgb[1]),
        srgb_to_linear_channel(out_srgb[2]),
        fg_linear[3],
    ]
}

#[allow(clippy::too_many_arguments)]
fn make_dab(
    preset: &BrushPreset,
    color: [f32; 4],
    secondary_color: Option<[f32; 4]>,
    point: StrokePoint,
    stroke_angle: f32,
    velocity_px_per_ms: f32,
    rng: &mut SplitMix64,
    color_rng: &mut SplitMix64,
    dual_rng: &mut SplitMix64,
) -> BrushDab {
    let dab_color = apply_color_dynamics(
        color,
        secondary_color,
        point.pressure,
        velocity_px_per_ms,
        preset,
        color_rng,
    );
    const MIN_TAPER_RADIUS: f32 = 0.05;
    let raw_radius = preset.base_radius * preset.pressure_size.evaluate(point.pressure);
    let mut radius = if preset.legacy_dab_radius || preset.binary_mode {
        raw_radius.max(0.5)
    } else if raw_radius <= 1e-4 {
        0.0
    } else {
        raw_radius.max(MIN_TAPER_RADIUS)
    };
    let mut opacity =
        (preset.opacity * preset.pressure_opacity.evaluate(point.pressure) * dab_color[3])
            .clamp(0.0, 1.0);
    let mut roundness = preset.roundness.clamp(0.05, 1.0);
    let mut rotation = preset.rotation
        + if preset.angle_follow {
            stroke_angle
        } else {
            0.0
        };
    let mut texture_strength = preset.texture_strength.clamp(0.0, 1.0);
    let mut effective_scatter = preset.scatter.clamp(0.0, 4.0);

    if preset.legacy_tilt {
        let tilt_mag = point.tilt_x.hypot(point.tilt_y).clamp(0.0, 1.0);
        if tilt_mag > 0.05 {
            roundness = (roundness * (1.0 - tilt_mag * 0.55)).clamp(0.12, 1.0);
            radius *= 1.0 + tilt_mag * 0.65;
            let tilt_angle = point.tilt_y.atan2(point.tilt_x);
            if preset.angle_follow {
                let delta = wrap_angle_pi(tilt_angle - rotation);
                rotation += delta * (tilt_mag * 0.5);
            } else {
                rotation = preset.rotation + tilt_angle;
            }
        }
    } else {
        // Stylus tilt dynamics: flatten & orient brush footprint when tilted past deadzone (0.05).
        // Zero tilt leaves radius/roundness/rotation/scatter/texture bit-identical for deterministic baselines.
        let tilt = evaluate_tilt(point.tilt_x, point.tilt_y);
        if tilt.effective > 0.0 {
            let t = tilt.effective;
            let p = point.pressure.clamp(0.0, 1.0);
            let ts = preset.tilt_size.clamp(0.0, 2.0);
            if ts > 0.0 {
                radius *= 1.0 + t * ts;
            }
            let tr = preset.tilt_roundness.clamp(0.0, 1.0);
            if tr > 0.0 {
                roundness = (roundness * (1.0 - t * tr)).clamp(0.05, 1.0);
            }
            let ta = preset.tilt_angle_follow.clamp(0.0, 1.0);
            if ta > 0.0 {
                let weight = if preset.angle_follow {
                    (ta * t).clamp(0.0, 1.0)
                } else {
                    let conf = (t / 0.15).clamp(0.0, 1.0);
                    (ta * conf).clamp(0.0, 1.0)
                };
                rotation =
                    blend_angle_circular(rotation, preset.rotation + tilt.azimuth_rad, weight);
            }
            let ttd = preset.tilt_texture_density.clamp(0.0, 1.0);
            if ttd > 0.0 {
                let tooth_curve = t * (1.0 - 0.55 * p);
                if preset.texture_kind != BrushTextureKind::None || texture_strength > 0.0 {
                    texture_strength = (texture_strength
                        + (1.0 - texture_strength) * tooth_curve * ttd)
                        .clamp(0.0, 1.0);
                }
                opacity = (opacity * (1.0 - 0.35 * ttd * tooth_curve)).clamp(0.0, 1.0);
            }
            let tsc = preset.tilt_scatter.clamp(0.0, 2.0);
            if tsc > 0.0 {
                effective_scatter =
                    (effective_scatter + t * tsc * (1.0 - 0.45 * p)).clamp(0.0, 4.0);
            }
        }
    }

    if preset.size_jitter > 0.0 && radius > 0.0 {
        let j = preset.size_jitter.clamp(0.0, 1.0);
        radius *= (1.0 - j * rng.next_f32()).max(0.1);
    }
    if preset.opacity_jitter > 0.0 {
        let j = preset.opacity_jitter.clamp(0.0, 1.0);
        opacity *= (1.0 - j * rng.next_f32()).max(0.05);
    }
    if preset.angle_jitter > 0.0 {
        let j = preset.angle_jitter.clamp(0.0, 1.0);
        rotation += (rng.next_f32() * 2.0 - 1.0) * std::f32::consts::PI * j;
    }

    let mut x = point.x;
    let mut y = point.y;
    if effective_scatter > 0.0 {
        let perp = stroke_angle + std::f32::consts::FRAC_PI_2;
        let offset = (rng.next_f32() * 2.0 - 1.0) * radius * effective_scatter;
        x += perp.cos() * offset;
        y += perp.sin() * offset;
    }

    let has_dual = preset.dual_tip_strength > 1e-4
        && preset.dual_tip_id.as_deref().is_some_and(|s| !s.is_empty());
    let (dual_tip_strength, dual_tip_scale, dual_tip_rotation, dual_tip_offset, dual_tip_blend) =
        if has_dual {
            let scatter = preset.dual_tip_scatter.clamp(0.0, 2.0);
            let offset = if scatter > 1e-4 {
                [
                    (dual_rng.next_f32() - 0.5) * scatter,
                    (dual_rng.next_f32() - 0.5) * scatter,
                ]
            } else {
                [0.0, 0.0]
            };
            (
                preset.dual_tip_strength.clamp(0.0, 1.0),
                preset.dual_tip_scale.clamp(0.1, 4.0),
                preset.dual_tip_rotation,
                offset,
                preset.dual_tip_blend,
            )
        } else {
            (0.0, 1.0, 0.0, [0.0, 0.0], DualBrushBlendMode::Multiply)
        };

    // Map only the mixing channel. Width and density still follow the stylus
    // throughout the pickup range, and CPU and GPU consume the same value.
    let floor = preset.mix_pressure_floor.clamp(0.0, 0.99);
    BrushDab {
        pressure: ((point.pressure - floor) / (1.0 - floor)).clamp(0.0, 1.0),
        x,
        y,
        radius,
        opacity,
        hardness: preset.hardness.clamp(0.0, 1.0),
        color: dab_color,
        texture_kind: preset.texture_kind,
        texture_strength,
        texture_scale: preset.texture_scale,
        texture_edge_only: preset.texture_edge_only.clamp(0.0, 1.0),
        roundness,
        rotation,
        wet_edge: preset.wet_edge.clamp(0.0, 1.0),
        dilution: preset.dilution.clamp(0.0, 1.0),
        binary_mode: preset.binary_mode,
        pigment_mix: preset.pigment_mix.clamp(0.0, 1.0),
        color_mix_space: preset.color_mix_space,
        pigment_luminance_preserve: preset.pigment_luminance_preserve.clamp(0.0, 1.0),
        water_amount: preset.water_amount.clamp(0.0, 1.0),
        water_diffusion: preset.water_diffusion.clamp(0.0, 1.0),
        granulation: preset.granulation.clamp(0.0, 1.0),
        backrun_strength: preset.backrun_strength.clamp(0.0, 1.0),
        impasto_depth: preset.impasto_depth.clamp(0.0, 1.0),
        impasto_gloss: preset.impasto_gloss.clamp(0.0, 1.0),
        dual_tip_strength,
        dual_tip_scale,
        dual_tip_rotation,
        dual_tip_offset,
        dual_tip_blend,
    }
}

/// Evaluates radial edge-weighted texture strength so solid cores stay opaque while edges show paper tooth.
#[inline]
#[must_use]
pub fn effective_texture_strength(base_strength: f32, edge_only: f32, rx: f32, ny: f32) -> f32 {
    let base = base_strength.clamp(0.0, 1.0);
    let edge = edge_only.clamp(0.0, 1.0);
    if edge <= 1e-4 {
        return base;
    }
    let r_norm = (rx * rx + ny * ny).sqrt().clamp(0.0, 1.0);
    let edge_t = ((r_norm - 0.30) / 0.70).clamp(0.0, 1.0);
    let edge_weight = (1.0 - edge) + edge * (edge_t * edge_t * (3.0 - 2.0 * edge_t));
    (base * edge_weight).clamp(0.0, 1.0)
}

/// Returns the inclusive tile coordinate bounds `(min_tx, max_tx, min_ty, max_ty)` overlapping `dab`.
#[inline]
#[must_use]
pub fn touched_tile_range_for_dab(dab: &BrushDab) -> (i32, i32, i32, i32) {
    if dab.radius <= 0.0 {
        return (0, -1, 0, -1);
    }
    let clamped_r = dab.radius.max(0.5);
    let eff_radius = if dab.rotation.abs() > 1e-4 {
        clamped_r * 1.45
    } else {
        clamped_r
    };
    crate::smudge::touched_tile_range_for_disk(dab.x, dab.y, eff_radius)
}

/// Returns every [`TileCoord`] whose bounding box overlaps `dab`.
#[must_use]
pub fn touched_tiles_for_dab(dab: &BrushDab) -> Vec<TileCoord> {
    const MAX_TILES_PER_DAB: usize = 4096;
    let (min_tx, max_tx, min_ty, max_ty) = touched_tile_range_for_dab(dab);
    if max_tx < min_tx || max_ty < min_ty {
        return Vec::new();
    }
    let nx = (i64::from(max_tx) - i64::from(min_tx) + 1).max(0) as usize;
    let ny = (i64::from(max_ty) - i64::from(min_ty) + 1).max(0) as usize;
    let cap = nx.saturating_mul(ny).min(MAX_TILES_PER_DAB);
    let mut coords = Vec::with_capacity(cap);
    for ty in min_ty..=max_ty {
        for tx in min_tx..=max_tx {
            if coords.len() >= MAX_TILES_PER_DAB {
                return coords;
            }
            coords.push(TileCoord { x: tx, y: ty });
        }
    }
    coords
}

/// Deterministically rasterizes a circular anti-aliased `dab` into a single tile.
pub fn rasterize_dab_into_tile(
    tile: &mut TileBuffer,
    tile_coord: TileCoord,
    dab: &BrushDab,
    erase: bool,
    lock_alpha: bool,
) {
    rasterize_dab_into_tile_with_options(tile, tile_coord, dab, erase, lock_alpha, None, None);
}

/// Deterministically rasterizes `dab` into `tile`, optionally clipped by `selection`
/// and modulated by procedural or `custom_texture` paper grain.
pub fn rasterize_dab_into_tile_with_options(
    tile: &mut TileBuffer,
    tile_coord: TileCoord,
    dab: &BrushDab,
    erase: bool,
    lock_alpha: bool,
    selection: Option<&SelectionMask>,
    custom_texture: Option<&CustomBrushTexture>,
) {
    rasterize_dab_into_tile_with_tip(
        tile,
        tile_coord,
        dab,
        erase,
        lock_alpha,
        selection,
        custom_texture,
        None,
    );
}

/// Full deterministic tile rasterizer supporting custom grayscale bitmap tips,
/// ellipse roundness, rotation, wet-edge pigment buildup, and paper grain.
#[allow(clippy::too_many_arguments)]
pub fn rasterize_dab_into_tile_with_tip(
    tile: &mut TileBuffer,
    tile_coord: TileCoord,
    dab: &BrushDab,
    erase: bool,
    lock_alpha: bool,
    selection: Option<&SelectionMask>,
    custom_texture: Option<&CustomBrushTexture>,
    custom_tip: Option<&CustomBrushTip>,
) {
    rasterize_dab_into_tile_with_tips(
        tile,
        tile_coord,
        dab,
        erase,
        lock_alpha,
        selection,
        custom_texture,
        custom_tip,
        None,
    );
}

/// Full deterministic tile rasterizer supporting both primary and secondary (dual-brush)
/// custom grayscale bitmap tips, ellipse roundness, rotation, wet-edge pigment buildup,
/// and paper grain.
#[allow(clippy::too_many_arguments)]
pub fn rasterize_dab_into_tile_with_tips(
    tile: &mut TileBuffer,
    tile_coord: TileCoord,
    dab: &BrushDab,
    erase: bool,
    lock_alpha: bool,
    selection: Option<&SelectionMask>,
    custom_texture: Option<&CustomBrushTexture>,
    custom_tip: Option<&CustomBrushTip>,
    dual_tip: Option<&CustomBrushTip>,
) {
    rasterize_dab_into_tile_with_version(
        tile,
        tile_coord,
        dab,
        erase,
        lock_alpha,
        selection,
        custom_texture,
        custom_tip,
        dual_tip,
        true,
    );
}

/// Full deterministic tile rasterizer supporting explicit legacy (`!stamp_v2`) vs M12-04+
/// (`stamp_v2`) subpixel & binary stamping rules for deterministic historical vector/trajectory replay.
#[allow(clippy::too_many_arguments)]
pub fn rasterize_dab_into_tile_with_version(
    tile: &mut TileBuffer,
    tile_coord: TileCoord,
    dab: &BrushDab,
    erase: bool,
    lock_alpha: bool,
    selection: Option<&SelectionMask>,
    custom_texture: Option<&CustomBrushTexture>,
    custom_tip: Option<&CustomBrushTip>,
    dual_tip: Option<&CustomBrushTip>,
    stamp_v2: bool,
) {
    if dab.radius <= 0.0 {
        return;
    }
    let subpixel_scale = if !stamp_v2 || dab.binary_mode {
        1.0
    } else {
        (dab.radius / 0.5).clamp(0.0, 1.0)
    };
    let eff_opacity = dab.opacity * (1.0 - dab.dilution.clamp(0.0, 1.0)) * subpixel_scale;
    if eff_opacity <= 0.0 {
        return;
    }
    let r = dab.radius.max(0.5);
    let (ox, oy) = tile_coord.pixel_origin();
    let has_rotation = dab.rotation.abs() > 1e-4;
    let pad = if custom_tip.is_some() && has_rotation {
        (r * 1.45).ceil() as i32 + 1
    } else {
        r.ceil() as i32 + 1
    };

    let x0 = (dab.x.floor() as i32 - pad).max(ox);
    let x1 = (dab.x.ceil() as i32 + pad).min(ox + TILE_SIZE as i32 - 1);
    let y0 = (dab.y.floor() as i32 - pad).max(oy);
    let y1 = (dab.y.ceil() as i32 + pad).min(oy + TILE_SIZE as i32 - 1);

    if x0 > x1 || y0 > y1 {
        return;
    }

    let inv_r = 1.0 / r;
    let inv_roundness = 1.0 / dab.roundness.clamp(0.05, 1.0);
    let (sin_r, cos_r) = if has_rotation {
        (-dab.rotation).sin_cos()
    } else {
        (0.0, 1.0)
    };
    let inner_norm = if stamp_v2 {
        dab.hardness
            .clamp(0.0, 0.99)
            .min((1.0 - 0.5 * inv_r).max(0.0))
    } else {
        dab.hardness.clamp(0.0, 0.99)
    };
    let inner_norm_sq = inner_norm * inner_norm;
    let outer = 1.0 + 0.5 * inv_r;
    let outer_sq = outer * outer;
    let inv_edge = 1.0 / (outer - inner_norm).max(0.01);
    let wet_edge = dab.wet_edge.clamp(0.0, 1.0);
    let has_wet_edge = wet_edge > 0.0;
    let edge_only = dab.texture_edge_only.clamp(0.0, 1.0);
    let has_texture = custom_texture.is_some()
        || (dab.texture_kind != BrushTextureKind::None && dab.texture_strength > 1e-4);
    let has_dual_tip = dab.dual_tip_strength > 1e-4 && dual_tip.is_some();
    let col_r = dab.color[0].clamp(0.0, 1.0);
    let col_g = dab.color[1].clamp(0.0, 1.0);
    let col_b = dab.color[2].clamp(0.0, 1.0);
    let is_srgb_mix =
        dab.color_mix_space == ColorMixSpace::Srgb && dab.pigment_mix <= 1e-4 && !erase;
    let src_srgb = if is_srgb_mix {
        linear_rgb_to_srgb([col_r, col_g, col_b])
    } else {
        [0.0; 3]
    };

    let tile_stride = TILE_SIZE as usize;
    let tile_pixels = tile.as_pixels_mut();

    if !has_rotation
        && (dab.roundness - 1.0).abs() < 1e-4
        && !has_wet_edge
        && !has_texture
        && selection.is_none()
        && custom_tip.is_none()
        && !has_dual_tip
        && !dab.binary_mode
        && dab.pigment_mix <= 1e-4
    {
        let solid_fill = eff_opacity >= 1.0 - 1e-6 && !erase && !lock_alpha;
        let solid_px = [
            f32_to_u16(col_r),
            f32_to_u16(col_g),
            f32_to_u16(col_b),
            65535_u16,
        ];
        if dab.color_mix_space == ColorMixSpace::Srgb && !erase {
            for doc_y in y0..=y1 {
                let ly = (doc_y - oy) as usize;
                let row = &mut tile_pixels[ly * tile_stride..(ly + 1) * tile_stride];
                let ry = ((doc_y as f32 + 0.5) - dab.y) * inv_r * inv_roundness;
                let ry2 = ry * ry;
                if ry2 >= outer_sq {
                    continue;
                }
                for doc_x in x0..=x1 {
                    let lx = (doc_x - ox) as usize;
                    let rx = ((doc_x as f32 + 0.5) - dab.x) * inv_r;
                    let d2 = rx * rx + ry2;
                    if d2 >= outer_sq {
                        continue;
                    }
                    if solid_fill && d2 <= inner_norm_sq {
                        row[lx] = solid_px;
                        continue;
                    }
                    let falloff = if d2 <= inner_norm_sq {
                        1.0
                    } else {
                        let t = ((d2.sqrt() - inner_norm) * inv_edge).clamp(0.0, 1.0);
                        1.0 - t * t * (3.0 - 2.0 * t)
                    };
                    let alpha = (eff_opacity * falloff).clamp(0.0, 1.0);
                    if alpha <= 0.0 {
                        continue;
                    }
                    let dst = row[lx];
                    let dst_a = u16_to_f32(dst[3]);
                    if lock_alpha && dst_a <= 0.0 {
                        continue;
                    }
                    let dst_premul = [
                        u16_to_f32(dst[0]),
                        u16_to_f32(dst[1]),
                        u16_to_f32(dst[2]),
                        dst_a,
                    ];
                    let out = composite_srgb_over_premul_with_src_srgb(
                        dst_premul,
                        [col_r, col_g, col_b],
                        src_srgb,
                        alpha,
                        lock_alpha,
                    );
                    row[lx] = [
                        f32_to_u16(out[0]),
                        f32_to_u16(out[1]),
                        f32_to_u16(out[2]),
                        if lock_alpha {
                            dst[3]
                        } else {
                            f32_to_u16(out[3])
                        },
                    ];
                }
            }
            return;
        }
        for doc_y in y0..=y1 {
            let ly = (doc_y - oy) as usize;
            let row = &mut tile_pixels[ly * tile_stride..(ly + 1) * tile_stride];
            let ry = ((doc_y as f32 + 0.5) - dab.y) * inv_r * inv_roundness;
            let ry2 = ry * ry;
            if ry2 >= outer_sq {
                continue;
            }
            for doc_x in x0..=x1 {
                let lx = (doc_x - ox) as usize;
                let rx = ((doc_x as f32 + 0.5) - dab.x) * inv_r;
                let d2 = rx * rx + ry2;
                if d2 >= outer_sq {
                    continue;
                }
                if solid_fill && d2 <= inner_norm_sq {
                    row[lx] = solid_px;
                    continue;
                }
                let falloff = if d2 <= inner_norm_sq {
                    1.0
                } else {
                    let t = ((d2.sqrt() - inner_norm) * inv_edge).clamp(0.0, 1.0);
                    1.0 - t * t * (3.0 - 2.0 * t)
                };
                let alpha = (eff_opacity * falloff).clamp(0.0, 1.0);
                if alpha <= 0.0 {
                    continue;
                }
                let dst = row[lx];
                if erase {
                    if (dst[0] | dst[1] | dst[2] | dst[3]) == 0 {
                        continue;
                    }
                    let keep = 1.0 - alpha;
                    row[lx] = [
                        f32_to_u16(u16_to_f32(dst[0]) * keep),
                        f32_to_u16(u16_to_f32(dst[1]) * keep),
                        f32_to_u16(u16_to_f32(dst[2]) * keep),
                        f32_to_u16(u16_to_f32(dst[3]) * keep),
                    ];
                } else {
                    let dst_a = u16_to_f32(dst[3]);
                    let inv_src_a = 1.0 - alpha;
                    let src_r = col_r * alpha;
                    let src_g = col_g * alpha;
                    let src_b = col_b * alpha;
                    if lock_alpha {
                        if dst_a <= 0.0 {
                            continue;
                        }
                        row[lx] = [
                            f32_to_u16(src_r * dst_a + u16_to_f32(dst[0]) * inv_src_a),
                            f32_to_u16(src_g * dst_a + u16_to_f32(dst[1]) * inv_src_a),
                            f32_to_u16(src_b * dst_a + u16_to_f32(dst[2]) * inv_src_a),
                            dst[3],
                        ];
                    } else {
                        row[lx] = [
                            f32_to_u16(src_r + u16_to_f32(dst[0]) * inv_src_a),
                            f32_to_u16(src_g + u16_to_f32(dst[1]) * inv_src_a),
                            f32_to_u16(src_b + u16_to_f32(dst[2]) * inv_src_a),
                            f32_to_u16(alpha + dst_a * inv_src_a),
                        ];
                    }
                }
            }
        }
        return;
    }

    let binary_single_pixel = stamp_v2 && dab.binary_mode && dab.radius < 0.75;
    let anchor_x = dab.x.floor() as i32;
    let anchor_y = dab.y.floor() as i32;

    for doc_y in y0..=y1 {
        let ly = (doc_y - oy) as usize;
        let row = &mut tile_pixels[ly * tile_stride..(ly + 1) * tile_stride];
        let dy = (doc_y as f32 + 0.5) - dab.y;
        for doc_x in x0..=x1 {
            let lx = (doc_x - ox) as usize;
            let dx = (doc_x as f32 + 0.5) - dab.x;

            let (rx, ry) = if has_rotation {
                (
                    (dx * cos_r - dy * sin_r) * inv_r,
                    (dx * sin_r + dy * cos_r) * inv_r,
                )
            } else {
                (dx * inv_r, dy * inv_r)
            };
            let ny = ry * inv_roundness;

            let mut falloff = if binary_single_pixel {
                if doc_x == anchor_x && doc_y == anchor_y {
                    1.0
                } else {
                    continue;
                }
            } else if let Some(tip) = custom_tip {
                tip.sample_normalized(rx, ny)
            } else {
                let d2 = rx * rx + ny * ny;
                if d2 >= outer_sq {
                    continue;
                }
                if d2 <= inner_norm_sq {
                    1.0
                } else {
                    let t = ((d2.sqrt() - inner_norm) * inv_edge).clamp(0.0, 1.0);
                    1.0 - t * t * (3.0 - 2.0 * t)
                }
            };

            if falloff <= 0.0 {
                continue;
            }

            if dab.dual_tip_strength > 1e-4 {
                if let Some(dt) = dual_tip {
                    // Evaluate dual tip in dab-centered coordinates (before primary rotation)
                    // so `dual_tip_rotation` is independent of primary brush angle.
                    let sec_a = dt.sample_dual_tiled(
                        dx,
                        dy,
                        r,
                        dab.dual_tip_scale,
                        dab.dual_tip_rotation,
                        dab.dual_tip_offset,
                    );
                    falloff = combine_dual_brush_alpha(
                        falloff,
                        sec_a,
                        dab.dual_tip_strength,
                        dab.dual_tip_blend,
                    );
                    if falloff <= 0.0 {
                        continue;
                    }
                }
            }

            if has_wet_edge {
                let center_wash = falloff * (1.0 - wet_edge * 0.5);
                let edge_deposit = falloff * (1.0 - falloff) * wet_edge * 1.3;
                falloff = (center_wash + edge_deposit).clamp(0.0, 1.0);
            }

            let sel_alpha = match selection {
                Some(m) => m.alpha_at(doc_x, doc_y),
                None => 1.0,
            };
            if sel_alpha <= 0.0 {
                continue;
            }

            let tex_mul = if has_texture {
                let eff_tex_strength =
                    effective_texture_strength(dab.texture_strength, edge_only, rx, ny);
                if eff_tex_strength <= 1e-4 && custom_texture.is_none() {
                    1.0
                } else {
                    sample_brush_texture(
                        dab.texture_kind,
                        doc_x,
                        doc_y,
                        dab.texture_scale,
                        eff_tex_strength,
                        custom_texture,
                    )
                }
            } else {
                1.0
            };
            let alpha = if stamp_v2 {
                let cov_raw = (falloff * tex_mul).clamp(0.0, 1.0);
                let cov = if dab.binary_mode {
                    if cov_raw >= 0.5 {
                        1.0
                    } else {
                        0.0
                    }
                } else {
                    cov_raw
                };
                (eff_opacity * cov * sel_alpha).clamp(0.0, 1.0)
            } else {
                let raw_alpha = (eff_opacity * falloff * sel_alpha * tex_mul).clamp(0.0, 1.0);
                if dab.binary_mode {
                    if raw_alpha >= 0.5 {
                        1.0
                    } else {
                        0.0
                    }
                } else {
                    raw_alpha
                }
            };
            if alpha <= 0.0 {
                continue;
            }

            let dst = row[lx];
            if erase {
                if (dst[0] | dst[1] | dst[2] | dst[3]) == 0 {
                    continue;
                }
                let keep = 1.0 - alpha;
                row[lx] = [
                    f32_to_u16(u16_to_f32(dst[0]) * keep),
                    f32_to_u16(u16_to_f32(dst[1]) * keep),
                    f32_to_u16(u16_to_f32(dst[2]) * keep),
                    f32_to_u16(u16_to_f32(dst[3]) * keep),
                ];
            } else if dab.pigment_mix > 1e-4 {
                let dst_a = u16_to_f32(dst[3]);
                if lock_alpha && dst_a <= 0.0 {
                    continue;
                }
                let dst_premul = [
                    u16_to_f32(dst[0]),
                    u16_to_f32(dst[1]),
                    u16_to_f32(dst[2]),
                    dst_a,
                ];
                let out = composite_pigment_over_premul(
                    dst_premul,
                    [col_r, col_g, col_b],
                    alpha,
                    lock_alpha,
                    dab.pigment_mix,
                    dab.pigment_luminance_preserve,
                );
                row[lx] = [
                    f32_to_u16(out[0]),
                    f32_to_u16(out[1]),
                    f32_to_u16(out[2]),
                    if lock_alpha {
                        dst[3]
                    } else {
                        f32_to_u16(out[3])
                    },
                ];
            } else if dab.color_mix_space == ColorMixSpace::Srgb {
                let dst_a = u16_to_f32(dst[3]);
                if lock_alpha && dst_a <= 0.0 {
                    continue;
                }
                let dst_premul = [
                    u16_to_f32(dst[0]),
                    u16_to_f32(dst[1]),
                    u16_to_f32(dst[2]),
                    dst_a,
                ];
                let out = composite_srgb_over_premul_with_src_srgb(
                    dst_premul,
                    [col_r, col_g, col_b],
                    src_srgb,
                    alpha,
                    lock_alpha,
                );
                row[lx] = [
                    f32_to_u16(out[0]),
                    f32_to_u16(out[1]),
                    f32_to_u16(out[2]),
                    if lock_alpha {
                        dst[3]
                    } else {
                        f32_to_u16(out[3])
                    },
                ];
            } else {
                let dst_a = u16_to_f32(dst[3]);
                let inv_src_a = 1.0 - alpha;
                let src_r = col_r * alpha;
                let src_g = col_g * alpha;
                let src_b = col_b * alpha;
                if lock_alpha {
                    if dst_a <= 0.0 {
                        continue;
                    }
                    row[lx] = [
                        f32_to_u16(src_r * dst_a + u16_to_f32(dst[0]) * inv_src_a),
                        f32_to_u16(src_g * dst_a + u16_to_f32(dst[1]) * inv_src_a),
                        f32_to_u16(src_b * dst_a + u16_to_f32(dst[2]) * inv_src_a),
                        dst[3],
                    ];
                } else {
                    row[lx] = [
                        f32_to_u16(src_r + u16_to_f32(dst[0]) * inv_src_a),
                        f32_to_u16(src_g + u16_to_f32(dst[1]) * inv_src_a),
                        f32_to_u16(src_b + u16_to_f32(dst[2]) * inv_src_a),
                        f32_to_u16(alpha + dst_a * inv_src_a),
                    ];
                }
            }
        }
    }
}
