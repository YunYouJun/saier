use std::fmt;

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use serde::{Deserialize, Serialize};

use crate::input::PressureCurve;
use crate::pigment::DEFAULT_PIGMENT_LUMINANCE_PRESERVE;
use crate::stroke::{BrushAuthor, BrushPreset};
use crate::texture::{BrushTextureKind, CustomBrushTexture, CustomBrushTip};

pub const SAIER_BRUSH_PACKAGE_FORMAT: &str = "saier.brush-package.v1";
pub const SAIER_BRUSH_PACKAGE_VERSION: u32 = 1;
pub const MAX_BRUSH_ASSET_DIM: u32 = 512;

#[derive(Debug)]
pub enum BrushPackageError {
    Json(serde_json::Error),
    UnsupportedFormat,
    EmptyPresets,
    InvalidAsset(String),
    Base64(String),
}

impl fmt::Display for BrushPackageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(err) => write!(f, "invalid JSON: {err}"),
            Self::UnsupportedFormat => write!(f, "unsupported brush package format or version"),
            Self::EmptyPresets => write!(f, "brush package must contain at least one preset"),
            Self::InvalidAsset(id) => write!(f, "invalid bitmap asset `{id}`"),
            Self::Base64(id) => write!(f, "base64 decode failed for asset `{id}`"),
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
#[serde(rename_all = "camelCase")]
pub struct BrushPackagePresetV1 {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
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
    pub keep_opacity: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pigment_mix: Option<f32>,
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
    #[serde(default)]
    pub author: Option<BrushAuthor>,
    #[serde(default)]
    pub license: Option<String>,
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
    pub presets: Vec<BrushPackagePresetV1>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets: Option<BrushPackageAssetsV1>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DecodedBrushPackage {
    pub package: BrushPackageV1,
    pub presets: Vec<BrushPreset>,
    pub tips: Vec<CustomBrushTip>,
    pub textures: Vec<CustomBrushTexture>,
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
    "CC0-1.0".to_owned()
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

/// Parses a `saier.brush-package.v1` JSON string (shared with Web `@saier/core`) into Rust presets & bitmap assets.
pub fn parse_brush_package_json(json: &str) -> Result<DecodedBrushPackage, BrushPackageError> {
    let pkg: BrushPackageV1 = serde_json::from_str(json)?;
    if pkg.format != SAIER_BRUSH_PACKAGE_FORMAT || pkg.version != SAIER_BRUSH_PACKAGE_VERSION {
        return Err(BrushPackageError::UnsupportedFormat);
    }
    if pkg.presets.is_empty() {
        return Err(BrushPackageError::EmptyPresets);
    }

    let mut tips = Vec::new();
    let mut textures = Vec::new();

    if let Some(assets) = &pkg.assets {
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
            textures.push(tex);
        }
    }

    let presets = pkg
        .presets
        .iter()
        .map(|p| BrushPreset {
            id: p.id.clone(),
            name: p.name.clone(),
            icon: p.icon.clone(),
            base_radius: (p.size * 0.5).max(0.5),
            spacing: p.spacing.clamp(0.01, 4.0),
            hardness: p.hardness.clamp(0.0, 1.0),
            opacity: p.opacity.clamp(0.0, 1.0),
            pressure_size: PressureCurve {
                gamma: 1.0,
                min: p.min_size_ratio.unwrap_or(0.2).clamp(0.0, 1.0),
                max: p.max_size_ratio.unwrap_or(1.0).clamp(0.1, 4.0),
            },
            pressure_opacity: PressureCurve {
                gamma: 1.0,
                min: p.min_opacity.unwrap_or(0.5).clamp(0.0, 1.0),
                max: p.max_opacity.unwrap_or(1.0).clamp(0.0, 1.0),
            },
            texture_kind: map_paper_id_to_kind(p.paper_texture_id.as_deref()),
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
            seed: p.seed.unwrap_or(0x9e37_79b9_7f4a_7c15),
            smudge: p.smudge.unwrap_or(0.0).clamp(0.0, 1.0),
            color_amount: p.color_amount.unwrap_or(1.0).clamp(0.0, 1.0),
            dilution: p.dilution.unwrap_or(0.0).clamp(0.0, 1.0),
            persistence: p.persistence.unwrap_or(0.0).clamp(0.0, 1.0),
            wet_edge: p.wet_edge.unwrap_or(0.0).clamp(0.0, 1.0),
            blending: p.blending.or(p.smudge).unwrap_or(0.0).clamp(0.0, 1.0),
            keep_opacity: p.keep_opacity.unwrap_or(false),
            pigment_mix: p.pigment_mix.unwrap_or(0.0).clamp(0.0, 1.0),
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
            legacy_tilt: false,
            author: p.author.clone().or_else(|| pkg.author.clone()),
            license: p.license.clone().or_else(|| Some(pkg.license.clone())),
        })
        .collect();

    Ok(DecodedBrushPackage {
        package: pkg,
        presets,
        tips,
        textures,
    })
}

/// Serializes a Rust [`BrushPreset`] (plus optional custom tip) into a cross-platform `.saierbrush` JSON package.
pub fn export_single_preset_package(
    preset: &BrushPreset,
    tip: Option<&CustomBrushTip>,
) -> Result<String, BrushPackageError> {
    let tip_assets = tip
        .map(|t| {
            vec![BrushBitmapAssetV1 {
                id: t.id.clone(),
                name: t.name.clone(),
                kind: "tip".to_owned(),
                width: t.width,
                height: t.height,
                sha256: fnv1a_hex(&t.alpha),
                encoding: "raw-gray8-base64".to_owned(),
                data: BASE64_STANDARD.encode(&t.alpha),
            }]
        })
        .unwrap_or_default();

    let pkg = BrushPackageV1 {
        format: SAIER_BRUSH_PACKAGE_FORMAT.to_owned(),
        version: SAIER_BRUSH_PACKAGE_VERSION,
        package_id: preset.id.clone(),
        name: preset.name.clone(),
        description: None,
        author: preset.author.clone(),
        license: preset
            .license
            .clone()
            .unwrap_or_else(|| "CC0-1.0".to_owned()),
        presets: vec![BrushPackagePresetV1 {
            id: preset.id.clone(),
            name: preset.name.clone(),
            icon: preset.icon.clone(),
            group: Some("Custom".to_owned()),
            engine: if preset.smudge > 0.05 || preset.blending > 0.05 {
                "smudge".to_owned()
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
            seed: Some(preset.seed),
            smudge: (preset.smudge > 0.0).then_some(preset.smudge),
            color_amount: Some(preset.color_amount),
            dilution: (preset.dilution > 0.0).then_some(preset.dilution),
            persistence: (preset.persistence > 0.0).then_some(preset.persistence),
            wet_edge: (preset.wet_edge > 0.0).then_some(preset.wet_edge),
            blending: (preset.blending > 0.0).then_some(preset.blending),
            keep_opacity: preset.keep_opacity.then_some(true),
            pigment_mix: (preset.pigment_mix > 0.0).then_some(preset.pigment_mix.clamp(0.0, 1.0)),
            pigment_luminance_preserve: (preset.pigment_mix > 0.0
                || (preset.pigment_luminance_preserve - DEFAULT_PIGMENT_LUMINANCE_PRESERVE).abs()
                    > 1e-4)
                .then_some(preset.pigment_luminance_preserve.clamp(0.0, 1.0)),
            water_amount: (preset.water_amount > 1e-4)
                .then_some(preset.water_amount.clamp(0.0, 1.0)),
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
            paper_texture_id: (preset.texture_kind != BrushTextureKind::None)
                .then(|| preset.texture_kind.id().to_owned()),
            paper_texture_strength: (preset.texture_strength > 0.0)
                .then_some(preset.texture_strength),
            paper_texture_scale: Some(preset.texture_scale),
            min_size_ratio: Some(preset.pressure_size.min),
            max_size_ratio: Some(preset.pressure_size.max),
            min_opacity: Some(preset.pressure_opacity.min),
            max_opacity: Some(preset.pressure_opacity.max),
            author: preset.author.clone(),
            license: preset.license.clone(),
        }],
        assets: (!tip_assets.is_empty()).then_some(BrushPackageAssetsV1 {
            tips: tip_assets,
            textures: Vec::new(),
        }),
    };

    Ok(serde_json::to_string_pretty(&pkg)?)
}

fn fnv1a_hex(bytes: &[u8]) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}
