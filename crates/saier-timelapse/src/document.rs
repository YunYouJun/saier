//! Unified cross-platform JSON drawing trajectory format (`saier.trajectory.v1`, `.saier.trajectory.json`).

use std::collections::{BTreeMap, HashMap};

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use serde::{Deserialize, Serialize};

use saier_brush::{BrushPreset, MAX_BRUSH_ASSET_DIM};
use saier_scene::{
    f32_to_u16, srgb_u8_to_linear, BlendMode, ImpastoLighting, TileBuffer, TileCoord, TILE_SIZE,
};

use crate::recorder::TimelapseError;
use crate::trajectory::{
    push_subdivided_delta, AncestorClipGroup, ClipBaseRef, ClipGroupChild, RecordedBrushOverrides,
    RecordedFillOp, RecordedLayerMeta, RecordedMixOp, RecordedSelectionClip, RecordedStroke,
    RecordedTipBitmap, TrajectoryRecorder,
};

/// Canonical schema identifier for unified Saier trajectory JSON files.
pub const SAIER_TRAJECTORY_SCHEMA: &str = "saier.trajectory.v1";

/// Recommended standalone file extension for unified trajectory JSON files.
pub const SAIER_TRAJECTORY_FILE_EXT: &str = ".saier.trajectory.json";

/// Hard upper bound on operations loaded from a single trajectory JSON file.
pub const MAX_TRAJECTORY_OPERATIONS: usize = 200_000;

mod blend_mode_opt_serde {
    use saier_scene::BlendMode;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(val: &Option<BlendMode>, s: S) -> Result<S::Ok, S::Error> {
        match val {
            None => s.serialize_none(),
            Some(mode) => s.serialize_str(match mode {
                BlendMode::Normal => "normal",
                BlendMode::Multiply => "multiply",
                BlendMode::Screen => "screen",
                BlendMode::Overlay => "overlay",
                BlendMode::AddGlow => "addGlow",
                BlendMode::Erase => "erase",
                BlendMode::Darken => "darken",
                BlendMode::Lighten => "lighten",
                BlendMode::ColorDodge => "colorDodge",
                BlendMode::ColorBurn => "colorBurn",
                BlendMode::LinearBurn => "linearBurn",
                BlendMode::SoftLight => "softLight",
                BlendMode::HardLight => "hardLight",
                BlendMode::ShadeShine => "shadeShine",
                BlendMode::Shade => "shade",
                BlendMode::Shine => "shine",
                BlendMode::BinaryColor => "binaryColor",
                BlendMode::PassThrough => "passThrough",
                BlendMode::Hue => "hue",
                BlendMode::Saturation => "saturation",
                BlendMode::Color => "color",
                BlendMode::Luminosity => "luminosity",
            }),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<BlendMode>, D::Error> {
        let opt = Option::<String>::deserialize(d)?;
        let Some(raw) = opt else {
            return Ok(None);
        };
        let norm: String = raw
            .chars()
            .filter(|c| *c != '_' && *c != '-' && *c != ' ')
            .flat_map(char::to_lowercase)
            .collect();
        let mode = match norm.as_str() {
            "normal" => BlendMode::Normal,
            "multiply" => BlendMode::Multiply,
            "screen" => BlendMode::Screen,
            "overlay" => BlendMode::Overlay,
            "addglow" | "add" => BlendMode::AddGlow,
            "erase" => BlendMode::Erase,
            "darken" => BlendMode::Darken,
            "lighten" => BlendMode::Lighten,
            "colordodge" => BlendMode::ColorDodge,
            "colorburn" => BlendMode::ColorBurn,
            "linearburn" => BlendMode::LinearBurn,
            "softlight" => BlendMode::SoftLight,
            "hardlight" => BlendMode::HardLight,
            "shadeshine" => BlendMode::ShadeShine,
            "shade" => BlendMode::Shade,
            "shine" => BlendMode::Shine,
            "binarycolor" => BlendMode::BinaryColor,
            "passthrough" => BlendMode::PassThrough,
            "hue" => BlendMode::Hue,
            "saturation" => BlendMode::Saturation,
            "color" => BlendMode::Color,
            "luminosity" => BlendMode::Luminosity,
            _ => {
                return Err(serde::de::Error::custom(format!(
                    "unknown blendMode '{raw}'"
                )))
            }
        };
        Ok(Some(mode))
    }
}

/// Top-level unified trajectory document matching `schemas/trajectory.v1.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrajectoryDocument {
    pub schema: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document_id: Option<String>,
    pub canvas: TrajectoryCanvas,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<TrajectorySource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<TrajectorySummary>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<TrajectoryLayerDesc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets: Option<TrajectoryAssets>,
    pub operations: Vec<TrajectoryOperation>,
}

/// Canvas dimensions and optional paper/background sRGB RGBA8 color.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrajectoryCanvas {
    pub width: u32,
    pub height: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<[u8; 4]>,
}

/// Provenance metadata describing the producer of the trajectory.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrajectorySource {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
}

/// Precomputed counts for quick inspection without scanning every operation.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrajectorySummary {
    pub operation_count: usize,
    pub stroke_count: usize,
    pub hover_count: usize,
    pub fill_count: usize,
    pub total_points: usize,
}

/// Straight sRGB color with `r/g/b` in `0..=255` and `a` in `0..=1`.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrajectoryColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl TrajectoryColor {
    #[must_use]
    pub fn from_srgb_u8(rgba: [u8; 4]) -> Self {
        Self {
            r: f32::from(rgba[0]),
            g: f32::from(rgba[1]),
            b: f32::from(rgba[2]),
            a: f32::from(rgba[3]) / 255.0,
        }
    }

    #[must_use]
    pub fn to_srgb_u8(self) -> [u8; 4] {
        [
            self.r.clamp(0.0, 255.0).round() as u8,
            self.g.clamp(0.0, 255.0).round() as u8,
            self.b.clamp(0.0, 255.0).round() as u8,
            (self.a.clamp(0.0, 1.0) * 255.0).round() as u8,
        ]
    }

    #[must_use]
    pub fn is_valid(self) -> bool {
        self.r.is_finite()
            && self.g.is_finite()
            && self.b.is_finite()
            && self.a.is_finite()
            && (0.0..=255.0).contains(&self.r)
            && (0.0..=255.0).contains(&self.g)
            && (0.0..=255.0).contains(&self.b)
            && (0.0..=1.0).contains(&self.a)
    }
}

/// Layer descriptor captured for accurate stacking, blend mode, and clipping replay.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrajectoryLayerDesc {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub z: Option<i32>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "blend_mode_opt_serde"
    )]
    pub blend_mode: Option<BlendMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clipping_mask: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock_alpha: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip_base: Option<ClipBaseRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ancestor_clip_groups: Vec<AncestorClipGroup>,
}

/// Deduplicated asset pool referenced by operations.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrajectoryAssets {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub brushes: BTreeMap<String, TrajectoryBrushAsset>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bitmaps: BTreeMap<String, TrajectoryBitmapAsset>,
}

impl TrajectoryAssets {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.brushes.is_empty() && self.bitmaps.is_empty()
    }
}

/// Brush definition stored in `assets.brushes` (cross-platform + optional engine snapshots).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrajectoryBrushAsset {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_version: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capabilities: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extensions: Option<serde_json::Value>,
}

/// Base64-encoded RLE grayscale bitmap asset for custom brush tips and paper textures.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrajectoryBitmapAsset {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub encoding: String,
    pub data: String,
}

impl TrajectoryBitmapAsset {
    #[must_use]
    pub fn from_tip_bitmap(bmp: &RecordedTipBitmap) -> Self {
        Self {
            id: bmp.id.clone(),
            width: bmp.width,
            height: bmp.height,
            encoding: "rle-u8-base64".to_owned(),
            data: BASE64.encode(&bmp.alpha_rle),
        }
    }

    pub fn to_tip_bitmap(&self) -> Result<RecordedTipBitmap, TimelapseError> {
        if self.encoding != "rle-u8-base64" {
            return Err(TimelapseError::InvalidTrajectory(format!(
                "unsupported bitmap encoding '{}'",
                self.encoding
            )));
        }
        if self.width == 0
            || self.height == 0
            || self.width > MAX_BRUSH_ASSET_DIM
            || self.height > MAX_BRUSH_ASSET_DIM
        {
            return Err(TimelapseError::InvalidTrajectory(format!(
                "bitmap '{}' dimensions {}x{} out of bounds (1..={MAX_BRUSH_ASSET_DIM})",
                self.id, self.width, self.height
            )));
        }
        let alpha_rle = BASE64.decode(&self.data).map_err(|e| {
            TimelapseError::InvalidTrajectory(format!(
                "invalid base64 in bitmap '{}': {e}",
                self.id
            ))
        })?;
        Ok(RecordedTipBitmap {
            id: self.id.clone(),
            width: self.width,
            height: self.height,
            alpha_rle,
        })
    }
}

/// Operation-local stroke event (`point` or `tick`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum TrajectoryEvent {
    Point {
        t: f64,
        x: f32,
        y: f32,
        pressure: f32,
        #[serde(
            default,
            rename = "hasPressure",
            skip_serializing_if = "Option::is_none"
        )]
        has_pressure: Option<bool>,
        #[serde(default, rename = "tiltX", skip_serializing_if = "Option::is_none")]
        tilt_x: Option<f32>,
        #[serde(default, rename = "tiltY", skip_serializing_if = "Option::is_none")]
        tilt_y: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        twist: Option<f32>,
        #[serde(
            default,
            rename = "pointerType",
            skip_serializing_if = "Option::is_none"
        )]
        pointer_type: Option<String>,
    },
    Tick {
        t: f64,
    },
}

/// Single pen-up hover travel sample.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrajectoryHoverPoint {
    pub t: f64,
    pub x: f32,
    pub y: f32,
}

/// Diagnostic result snapshot attached to a stroke operation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrajectoryOperationResult {
    pub dirty_rect: TrajectoryDirtyRect,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch_hash: Option<String>,
}

/// Document-space bounding rectangle.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrajectoryDirtyRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Optional engine-specific extension envelope attached to an operation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrajectoryStrokeExtensions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native: Option<NativeStrokeExtension>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web: Option<serde_json::Value>,
}

/// Native Rust high-fidelity replay fields preserved for lossless Rust ↔ Rust round-trips.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeStrokeExtension {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer_z: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mix_op: Option<RecordedMixOp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brush_overrides: Option<RecordedBrushOverrides>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection_clip: Option<RecordedSelectionClip>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tilt_dynamics_v2: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stamp_v2: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_tiles: Vec<[i32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exact_points_xy: Option<Vec<[f32; 2]>>,
}

/// Optional native extension envelope attached to fill operations.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrajectoryFillExtensions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native: Option<NativeFillExtension>,
}

/// Lossless native fill mask & layer ordering metadata.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeFillExtension {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer_z: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection_clip: Option<RecordedSelectionClip>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_tiles: Vec<[i32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask_bounds: Option<[u32; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask_rle: Option<Vec<u32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask_alpha_rle: Option<Vec<[u32; 2]>>,
}

/// Unified drawing operation in a `saier.trajectory.v1` document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
#[allow(clippy::large_enum_variant)]
pub enum TrajectoryOperation {
    #[serde(rename = "stroke")]
    Stroke {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seq: Option<u64>,
        #[serde(rename = "layerId")]
        layer_id: String,
        #[serde(
            default,
            rename = "paintTarget",
            skip_serializing_if = "Option::is_none"
        )]
        paint_target: Option<String>,
        tool: String,
        #[serde(
            default,
            rename = "compositeMode",
            skip_serializing_if = "Option::is_none"
        )]
        composite_mode: Option<String>,
        #[serde(rename = "presetId")]
        preset_id: String,
        #[serde(default, rename = "brushRef", skip_serializing_if = "Option::is_none")]
        brush_ref: Option<String>,
        color: TrajectoryColor,
        /// Brush diameter in document pixels (`2 * radius`).
        size: f32,
        opacity: f32,
        hardness: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seed: Option<String>,
        #[serde(
            default,
            rename = "inputPipeline",
            skip_serializing_if = "Option::is_none"
        )]
        input_pipeline: Option<String>,
        events: Vec<TrajectoryEvent>,
        #[serde(default, rename = "layerMeta", skip_serializing_if = "Option::is_none")]
        layer_meta: Option<RecordedLayerMeta>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        result: Option<TrajectoryOperationResult>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        extensions: Option<TrajectoryStrokeExtensions>,
    },
    #[serde(rename = "hover")]
    Hover {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seq: Option<u64>,
        #[serde(default, rename = "layerId", skip_serializing_if = "Option::is_none")]
        layer_id: Option<String>,
        points: Vec<TrajectoryHoverPoint>,
    },
    #[serde(rename = "fill")]
    Fill {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seq: Option<u64>,
        #[serde(rename = "layerId")]
        layer_id: String,
        color: TrajectoryColor,
        opacity: f32,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        erase: bool,
        seeds: Vec<[u32; 2]>,
        #[serde(
            default,
            rename = "referenceLayers",
            skip_serializing_if = "Vec::is_empty"
        )]
        reference_layers: Vec<String>,
        tolerance: u8,
        #[serde(
            default,
            rename = "closeGapPx",
            skip_serializing_if = "Option::is_none"
        )]
        close_gap_px: Option<u8>,
        #[serde(default, rename = "expandPx", skip_serializing_if = "Option::is_none")]
        expand_px: Option<i8>,
        #[serde(default, rename = "clipRoi", skip_serializing_if = "Option::is_none")]
        clip_roi: Option<[u32; 4]>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        instant: bool,
        #[serde(default, rename = "layerMeta", skip_serializing_if = "Option::is_none")]
        layer_meta: Option<RecordedLayerMeta>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        extensions: Option<TrajectoryFillExtensions>,
    },
    #[serde(rename = "layer:clear")]
    LayerClear {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seq: Option<u64>,
        #[serde(rename = "layerId")]
        layer_id: String,
        #[serde(default, rename = "layerMeta", skip_serializing_if = "Option::is_none")]
        layer_meta: Option<RecordedLayerMeta>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        extensions: Option<serde_json::Value>,
    },
    #[serde(rename = "layer:delete")]
    LayerDelete {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seq: Option<u64>,
        #[serde(rename = "layerId")]
        layer_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        extensions: Option<serde_json::Value>,
    },
    #[serde(rename = "layer:dry")]
    LayerDry {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seq: Option<u64>,
        #[serde(rename = "layerId")]
        layer_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        extensions: Option<serde_json::Value>,
    },
    #[serde(rename = "impasto:lighting")]
    ImpastoLighting {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seq: Option<u64>,
        lighting: ImpastoLighting,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        extensions: Option<serde_json::Value>,
    },
}

/// Output of [`TrajectoryRecorder::render_final_layers`] for committing onto a live canvas.
#[derive(Clone, Debug)]
pub struct RenderedTrajectoryLayer {
    pub layer_id: u64,
    pub z: i32,
    pub blend_mode: BlendMode,
    pub opacity: f32,
    pub visible: bool,
    pub clipping_mask: bool,
    pub lock_alpha: bool,
    /// Straight sRGB8 RGBA pixels (`width * height * 4`).
    pub rgba: Vec<u8>,
    pub media_tiles: HashMap<TileCoord, TileBuffer>,
}

/// Full per-layer rendered state from replaying a trajectory to completion.
#[derive(Clone, Debug)]
pub struct RenderedTrajectoryLayers {
    pub width: u32,
    pub height: u32,
    /// Layers sorted bottom-to-top by `(z, layer_id)`.
    pub layers: Vec<RenderedTrajectoryLayer>,
    pub impasto_lighting: ImpastoLighting,
}

/// Converts a straight sRGB8 RGBA buffer (`width * height * 4`) into sparse premultiplied linear u16 tiles.
#[must_use]
pub fn rgba8_to_sparse_tiles(
    rgba: &[u8],
    width: u32,
    height: u32,
) -> HashMap<TileCoord, TileBuffer> {
    let mut tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
    if width == 0 || height == 0 || rgba.len() < (width as usize) * (height as usize) * 4 {
        return tiles;
    }
    let max_ty = ((height - 1) / TILE_SIZE) as i32;
    let max_tx = ((width - 1) / TILE_SIZE) as i32;

    for ty in 0..=max_ty {
        let y0 = (ty as u32) * TILE_SIZE;
        let y1 = (y0 + TILE_SIZE).min(height);
        for tx in 0..=max_tx {
            let x0 = (tx as u32) * TILE_SIZE;
            let x1 = (x0 + TILE_SIZE).min(width);
            let mut has_ink = false;
            'scan: for py in y0..y1 {
                let row = (py as usize) * (width as usize) * 4;
                for px in x0..x1 {
                    if rgba[row + (px as usize) * 4 + 3] > 0 {
                        has_ink = true;
                        break 'scan;
                    }
                }
            }
            if !has_ink {
                continue;
            }
            let mut buf = TileBuffer::new_empty();
            for py in y0..y1 {
                let ly = py - y0;
                let row = (py as usize) * (width as usize) * 4;
                for px in x0..x1 {
                    let idx = row + (px as usize) * 4;
                    let a_u8 = rgba[idx + 3];
                    if a_u8 == 0 {
                        continue;
                    }
                    let a = f32::from(a_u8) / 255.0;
                    let r = f32_to_u16(srgb_u8_to_linear(rgba[idx]) * a);
                    let g = f32_to_u16(srgb_u8_to_linear(rgba[idx + 1]) * a);
                    let b = f32_to_u16(srgb_u8_to_linear(rgba[idx + 2]) * a);
                    let au = f32_to_u16(a);
                    buf.set_pixel(px - x0, ly, [r, g, b, au]);
                }
            }
            tiles.insert(TileCoord { x: tx, y: ty }, buf);
        }
    }
    tiles
}

fn extract_and_dedup_bitmap(
    bmp: &mut Option<RecordedTipBitmap>,
    asset_ref: &mut Option<String>,
    bitmaps: &mut BTreeMap<String, TrajectoryBitmapAsset>,
) {
    if let Some(inline) = bmp.take() {
        let key = inline.content_key();
        bitmaps
            .entry(key.clone())
            .or_insert_with(|| TrajectoryBitmapAsset::from_tip_bitmap(&inline));
        *asset_ref = Some(key);
    }
}

fn hydrate_bitmap_from_assets(
    bmp: &mut Option<RecordedTipBitmap>,
    asset_ref: &Option<String>,
    decoded: &HashMap<String, RecordedTipBitmap>,
) {
    if bmp.is_some() {
        return;
    }
    if let Some(key) = asset_ref.as_deref() {
        if let Some(found) = decoded.get(key) {
            *bmp = Some(found.clone());
        }
    }
}

fn map_web_preset_to_native(preset_id: &str, tool: &str) -> String {
    if tool == "eraser" {
        return "eraser".to_owned();
    }
    match preset_id {
        "pen" | "g-pen" | "round" | "default" => "pen".to_owned(),
        "binary" | "binary_pen" | "binary-pen" => "binary_pen".to_owned(),
        "pencil" | "sai2_pencil" | "sai2-pencil" => "pencil".to_owned(),
        "marker" | "sai2_marker" | "sai2-marker" => "marker".to_owned(),
        "airbrush" | "sai2_airbrush" | "sai2-airbrush" => "airbrush".to_owned(),
        "watercolor" | "sai2_watercolor" | "sai2-watercolor" => "watercolor".to_owned(),
        "blur" | "sai2_blur" | "sai2-blur" => "blur".to_owned(),
        "smudge" | "sai2_smudge" | "sai2-smudge" => "smudge".to_owned(),
        "calligraphy" | "brush" | "ink" => "brush".to_owned(),
        other => other.to_owned(),
    }
}

fn parse_numeric_layer_id(raw: &str) -> Option<u64> {
    if let Ok(id) = raw.parse::<u64>() {
        return Some(id);
    }
    if let Some(rest) = raw.strip_prefix("layer-") {
        if let Ok(id) = rest.parse::<u64>() {
            return Some(id);
        }
    }
    None
}

fn remap_clip_group_child(child: &mut ClipGroupChild, mapping: &HashMap<u64, u64>) {
    match child {
        ClipGroupChild::EmptyBase => {}
        ClipGroupChild::Layer { id, .. } => {
            if let Some(&mapped) = mapping.get(id) {
                *id = mapped;
            }
        }
        ClipGroupChild::Group { children, .. } => {
            for c in children {
                remap_clip_group_child(c, mapping);
            }
        }
    }
}

/// Remaps a [`ClipBaseRef`] using a `source_layer_id -> target_layer_id` table.
pub fn remap_clip_base_ref(clip_base: &mut ClipBaseRef, mapping: &HashMap<u64, u64>) {
    match clip_base {
        ClipBaseRef::LegacyAdjacent | ClipBaseRef::None => {}
        ClipBaseRef::Layer(id) => {
            if let Some(&mapped) = mapping.get(id) {
                *id = mapped;
            }
        }
        ClipBaseRef::Group(spec) => {
            for c in &mut spec.children {
                remap_clip_group_child(c, mapping);
            }
        }
        ClipBaseRef::All(items) => {
            for item in items {
                remap_clip_base_ref(item, mapping);
            }
        }
    }
}

fn remap_layer_meta_ids(meta: &mut RecordedLayerMeta, mapping: &HashMap<u64, u64>) {
    remap_clip_base_ref(&mut meta.clip_base, mapping);
    for grp in &mut meta.ancestor_clip_groups {
        remap_clip_base_ref(&mut grp.clip_base, mapping);
    }
}

/// Remaps layer IDs and reference layer IDs inside a slice of [`RecordedStroke`]s.
pub fn remap_recorded_stroke_layers(strokes: &mut [RecordedStroke], mapping: &HashMap<u64, u64>) {
    if mapping.is_empty() {
        return;
    }
    for stroke in strokes {
        if let Some(&mapped) = mapping.get(&stroke.layer_id) {
            stroke.layer_id = mapped;
        }
        if let Some(fill) = stroke.fill.as_mut() {
            for rid in &mut fill.reference_layers {
                if let Some(&mapped) = mapping.get(rid) {
                    *rid = mapped;
                }
            }
        }
        if let Some(meta) = stroke.layer_meta.as_mut() {
            remap_layer_meta_ids(meta, mapping);
        }
    }
}

struct BuiltRecordedStrokePoints {
    start_x_q: i32,
    start_y_q: i32,
    start_pressure_u8: u8,
    start_tilt_x_i8: i8,
    start_tilt_y_i8: i8,
    deltas: Vec<crate::trajectory::TrajectoryPointDelta>,
    pressure_deltas: Option<Vec<i32>>,
    dt_sub_ms: Option<Vec<f32>>,
    exact_xy: Option<Vec<[f32; 2]>>,
}

fn build_recorded_stroke_points(
    preset_id: &str,
    radius: f32,
    points: &[(f64, f32, f32, f32, f32, f32)],
    overrides: Option<&RecordedBrushOverrides>,
) -> BuiltRecordedStrokePoints {
    let first = points[0];
    let mut prev_x_q = (first.1 * 4.0).round() as i32;
    let mut prev_y_q = (first.2 * 4.0).round() as i32;
    let quantize = |p: f32| (p.clamp(0.0, 1.0) * 65535.0).round() as i32;
    let mut prev_pressure = quantize(first.3);
    let mut pressure_deltas = Vec::with_capacity(points.len());
    pressure_deltas.push(prev_pressure);
    let mut prev_p_u8 = (first.3.clamp(0.0, 1.0) * 255.0).round() as u8;
    let mut prev_tx_i8 = (first.4.clamp(-1.0, 1.0) * 127.0).round() as i8;
    let mut prev_ty_i8 = (first.5.clamp(-1.0, 1.0) * 127.0).round() as i8;
    let mut prev_t = first.0;

    let start_x_q = prev_x_q;
    let start_y_q = prev_y_q;
    let start_pressure_u8 = prev_p_u8;
    let start_tilt_x_i8 = prev_tx_i8;
    let start_tilt_y_i8 = prev_ty_i8;
    let mut high_precision = prev_pressure != i32::from(prev_p_u8) * 257;

    let preserve_exact_xy = radius < 0.75
        || BrushPreset::from_id(preset_id, radius.max(0.5)).binary_mode
        || overrides.is_some_and(|ov| ov.binary_mode == Some(true));
    let mut exact_xy = if preserve_exact_xy {
        vec![[first.1, first.2]]
    } else {
        Vec::new()
    };
    let mut has_sub_quarter_xy = preserve_exact_xy
        && ((first.1 - (start_x_q as f32) * 0.25).abs() > 1e-5
            || (first.2 - (start_y_q as f32) * 0.25).abs() > 1e-5);

    let mut deltas = Vec::with_capacity(points.len().saturating_sub(1));
    let mut sub_dts = Vec::with_capacity(points.len().saturating_sub(1));
    let mut has_sub_ms = false;

    for &(t, x, y, pressure_f, tilt_x, tilt_y) in points.iter().skip(1) {
        let x_q = (x * 4.0).round() as i32;
        let y_q = (y * 4.0).round() as i32;
        let pressure = quantize(pressure_f);
        let p_u8 = (pressure_f.clamp(0.0, 1.0) * 255.0).round() as u8;
        let tx_i8 = (tilt_x.clamp(-1.0, 1.0) * 127.0).round() as i8;
        let ty_i8 = (tilt_y.clamp(-1.0, 1.0) * 127.0).round() as i8;
        if preserve_exact_xy {
            has_sub_quarter_xy |=
                (x - (x_q as f32) * 0.25).abs() > 1e-5 || (y - (y_q as f32) * 0.25).abs() > 1e-5;
            exact_xy.push([x, y]);
        }
        pressure_deltas.push(pressure - prev_pressure);
        high_precision |= pressure != i32::from(p_u8) * 257;
        prev_pressure = pressure;
        let raw_dt = (t - prev_t).max(0.0);
        let dt_ms = raw_dt.min(f64::from(u16::MAX)).round() as u16;
        if raw_dt < f64::from(u16::MAX) && (raw_dt - raw_dt.round()).abs() > 1e-3 {
            has_sub_ms = true;
        }
        push_subdivided_delta(
            &mut deltas,
            &mut prev_x_q,
            &mut prev_y_q,
            &mut prev_p_u8,
            x_q,
            y_q,
            p_u8,
            tx_i8,
            ty_i8,
            dt_ms,
            raw_dt,
            Some(&mut sub_dts),
        );
        prev_tx_i8 = tx_i8;
        prev_ty_i8 = ty_i8;
        prev_t = t;
    }
    let _ = (prev_tx_i8, prev_ty_i8);

    BuiltRecordedStrokePoints {
        start_x_q,
        start_y_q,
        start_pressure_u8,
        start_tilt_x_i8,
        start_tilt_y_i8,
        deltas,
        pressure_deltas: high_precision.then_some(pressure_deltas),
        dt_sub_ms: has_sub_ms.then_some(sub_dts),
        exact_xy: (preserve_exact_xy && has_sub_quarter_xy).then_some(exact_xy),
    }
}

impl TrajectoryDocument {
    /// Parses and strictly validates a `saier.trajectory.v1` JSON string.
    pub fn parse_json(json: &str) -> Result<Self, TimelapseError> {
        let doc: Self = serde_json::from_str(json)
            .map_err(|e| TimelapseError::InvalidTrajectory(format!("json parse failed: {e}")))?;
        doc.validate()?;
        Ok(doc)
    }

    /// Serializes this document to pretty JSON.
    pub fn to_json_pretty(&self) -> Result<String, TimelapseError> {
        serde_json::to_string_pretty(self)
            .map_err(|e| TimelapseError::InvalidTrajectory(format!("json serialize failed: {e}")))
    }

    /// Validates schema version, canvas bounds, operation counts, finite numbers, and bitmap assets.
    pub fn validate(&self) -> Result<(), TimelapseError> {
        if self.schema != SAIER_TRAJECTORY_SCHEMA {
            return Err(TimelapseError::InvalidTrajectory(format!(
                "unsupported schema '{}', expected '{SAIER_TRAJECTORY_SCHEMA}'",
                self.schema
            )));
        }
        if self.canvas.width == 0 || self.canvas.height == 0 {
            return Err(TimelapseError::InvalidTrajectory(
                "canvas width and height must be >= 1".to_owned(),
            ));
        }
        if self.operations.len() > MAX_TRAJECTORY_OPERATIONS {
            return Err(TimelapseError::InvalidTrajectory(format!(
                "too many operations ({} > {MAX_TRAJECTORY_OPERATIONS})",
                self.operations.len()
            )));
        }
        if let Some(assets) = self.assets.as_ref() {
            for (key, bmp) in &assets.bitmaps {
                let _ = bmp.to_tip_bitmap().map_err(|e| {
                    TimelapseError::InvalidTrajectory(format!("asset '{key}': {e}"))
                })?;
            }
        }
        for op in &self.operations {
            match op {
                TrajectoryOperation::Stroke {
                    id,
                    layer_id,
                    tool,
                    color,
                    size,
                    opacity,
                    hardness,
                    events,
                    ..
                } => {
                    if layer_id.is_empty() {
                        return Err(TimelapseError::InvalidTrajectory(format!(
                            "stroke '{id}' has empty layerId"
                        )));
                    }
                    if tool != "brush" && tool != "eraser" {
                        return Err(TimelapseError::InvalidTrajectory(format!(
                            "stroke '{id}' has invalid tool '{tool}'"
                        )));
                    }
                    if !color.is_valid() {
                        return Err(TimelapseError::InvalidTrajectory(format!(
                            "stroke '{id}' has invalid color"
                        )));
                    }
                    if !size.is_finite() || *size <= 0.0 {
                        return Err(TimelapseError::InvalidTrajectory(format!(
                            "stroke '{id}' size must be finite and > 0"
                        )));
                    }
                    if !opacity.is_finite() || !(0.0..=1.0).contains(opacity) {
                        return Err(TimelapseError::InvalidTrajectory(format!(
                            "stroke '{id}' opacity must be in 0..=1"
                        )));
                    }
                    if !hardness.is_finite() || !(0.0..=1.0).contains(hardness) {
                        return Err(TimelapseError::InvalidTrajectory(format!(
                            "stroke '{id}' hardness must be in 0..=1"
                        )));
                    }
                    if events.is_empty() {
                        return Err(TimelapseError::InvalidTrajectory(format!(
                            "stroke '{id}' must contain at least one event"
                        )));
                    }
                    for ev in events {
                        match ev {
                            TrajectoryEvent::Point {
                                t,
                                x,
                                y,
                                pressure,
                                tilt_x,
                                tilt_y,
                                ..
                            } => {
                                if !t.is_finite()
                                    || !x.is_finite()
                                    || !y.is_finite()
                                    || !pressure.is_finite()
                                {
                                    return Err(TimelapseError::InvalidTrajectory(format!(
                                        "stroke '{id}' contains non-finite event values"
                                    )));
                                }
                                if tilt_x.is_some_and(|v| !v.is_finite())
                                    || tilt_y.is_some_and(|v| !v.is_finite())
                                {
                                    return Err(TimelapseError::InvalidTrajectory(format!(
                                        "stroke '{id}' contains non-finite tilt values"
                                    )));
                                }
                            }
                            TrajectoryEvent::Tick { t } => {
                                if !t.is_finite() {
                                    return Err(TimelapseError::InvalidTrajectory(format!(
                                        "stroke '{id}' contains non-finite tick timestamp"
                                    )));
                                }
                            }
                        }
                    }
                }
                TrajectoryOperation::Hover { id, points, .. } => {
                    for pt in points {
                        if !pt.t.is_finite() || !pt.x.is_finite() || !pt.y.is_finite() {
                            return Err(TimelapseError::InvalidTrajectory(format!(
                                "hover '{id}' contains non-finite point values"
                            )));
                        }
                    }
                }
                TrajectoryOperation::Fill {
                    id,
                    layer_id,
                    color,
                    opacity,
                    ..
                } => {
                    if layer_id.is_empty() {
                        return Err(TimelapseError::InvalidTrajectory(format!(
                            "fill '{id}' has empty layerId"
                        )));
                    }
                    if !color.is_valid() {
                        return Err(TimelapseError::InvalidTrajectory(format!(
                            "fill '{id}' has invalid color"
                        )));
                    }
                    if !opacity.is_finite() || !(0.0..=1.0).contains(opacity) {
                        return Err(TimelapseError::InvalidTrajectory(format!(
                            "fill '{id}' opacity must be in 0..=1"
                        )));
                    }
                }
                TrajectoryOperation::LayerClear { id, layer_id, .. }
                | TrajectoryOperation::LayerDelete { id, layer_id, .. }
                | TrajectoryOperation::LayerDry { id, layer_id, .. } => {
                    if layer_id.is_empty() {
                        return Err(TimelapseError::InvalidTrajectory(format!(
                            "layer op '{id}' has empty layerId"
                        )));
                    }
                }
                TrajectoryOperation::ImpastoLighting { .. } => {}
            }
        }
        Ok(())
    }

    /// Converts this unified document into native [`RecordedStroke`] entries for replay or rendering.
    pub fn to_recorded_strokes(&self) -> Result<Vec<RecordedStroke>, TimelapseError> {
        self.validate()?;

        let mut decoded_bitmaps: HashMap<String, RecordedTipBitmap> = HashMap::new();
        if let Some(assets) = self.assets.as_ref() {
            for (key, bmp) in &assets.bitmaps {
                let decoded = bmp.to_tip_bitmap()?;
                decoded_bitmaps.insert(key.clone(), decoded);
            }
        }

        // Build deterministic string -> u64 layer ID map.
        let mut layer_id_map: HashMap<String, u64> = HashMap::new();
        let mut used_ids: std::collections::HashSet<u64> = std::collections::HashSet::new();
        let mut next_synth_id = 1u64;
        let mut register_layer_id = |raw: &str| -> u64 {
            if let Some(&existing) = layer_id_map.get(raw) {
                return existing;
            }
            let assigned = if let Some(parsed) = parse_numeric_layer_id(raw) {
                if parsed > 0 && used_ids.insert(parsed) {
                    parsed
                } else {
                    while used_ids.contains(&next_synth_id) {
                        next_synth_id += 1;
                    }
                    let id = next_synth_id;
                    used_ids.insert(id);
                    next_synth_id += 1;
                    id
                }
            } else {
                while used_ids.contains(&next_synth_id) {
                    next_synth_id += 1;
                }
                let id = next_synth_id;
                used_ids.insert(id);
                next_synth_id += 1;
                id
            };
            layer_id_map.insert(raw.to_owned(), assigned);
            assigned
        };

        // Pre-register layer descriptors first to preserve declared IDs and order.
        let mut layer_desc_map: HashMap<u64, &TrajectoryLayerDesc> = HashMap::new();
        for desc in &self.layers {
            let id = register_layer_id(&desc.id);
            layer_desc_map.insert(id, desc);
        }
        // Register any layer IDs referenced by operations.
        for op in &self.operations {
            match op {
                TrajectoryOperation::Stroke { layer_id, .. }
                | TrajectoryOperation::LayerClear { layer_id, .. }
                | TrajectoryOperation::LayerDelete { layer_id, .. }
                | TrajectoryOperation::LayerDry { layer_id, .. } => {
                    register_layer_id(layer_id);
                }
                TrajectoryOperation::Fill {
                    layer_id,
                    reference_layers,
                    ..
                } => {
                    register_layer_id(layer_id);
                    for r in reference_layers {
                        register_layer_id(r);
                    }
                }
                TrajectoryOperation::Hover { layer_id, .. } => {
                    if let Some(lid) = layer_id.as_deref() {
                        register_layer_id(lid);
                    }
                }
                TrajectoryOperation::ImpastoLighting { .. } => {}
            }
        }

        let mut out = Vec::with_capacity(self.operations.len());
        let mut next_seq = 1u64;

        let default_meta_for =
            |lid: u64, inline_meta: Option<&RecordedLayerMeta>| -> Option<RecordedLayerMeta> {
                if let Some(m) = inline_meta {
                    return Some(m.clone());
                }
                let desc = layer_desc_map.get(&lid)?;
                Some(RecordedLayerMeta {
                    blend_mode: desc.blend_mode.unwrap_or(BlendMode::Normal),
                    clipping_mask: desc.clipping_mask.unwrap_or(false),
                    opacity_u8: (desc.opacity.unwrap_or(1.0).clamp(0.0, 1.0) * 255.0).round() as u8,
                    lock_alpha: desc.lock_alpha.unwrap_or(false),
                    visible: desc.visible.unwrap_or(true),
                    clip_base: desc
                        .clip_base
                        .clone()
                        .unwrap_or(ClipBaseRef::LegacyAdjacent),
                    ancestor_clip_groups: desc.ancestor_clip_groups.clone(),
                })
            };

        for op in &self.operations {
            match op {
                TrajectoryOperation::Stroke {
                    seq,
                    layer_id,
                    tool,
                    composite_mode,
                    preset_id,
                    brush_ref,
                    color,
                    size,
                    opacity,
                    hardness,
                    events,
                    layer_meta,
                    extensions,
                    ..
                } => {
                    let lid = register_layer_id(layer_id);
                    let assigned_seq = seq.unwrap_or(next_seq);
                    next_seq = next_seq.max(assigned_seq.saturating_add(1));
                    let erase = tool == "eraser" || composite_mode.as_deref() == Some("erase");
                    let native = extensions.as_ref().and_then(|e| e.native.as_ref());
                    let has_native = native.is_some();
                    let resolved_preset_id = if has_native {
                        preset_id.clone()
                    } else {
                        map_web_preset_to_native(preset_id, if erase { "eraser" } else { tool })
                    };
                    let radius = (size * 0.5).max(0.5);
                    let radius_q = (radius * 10.0).round().clamp(1.0, f32::from(u16::MAX)) as u16;
                    let opacity_u8 = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
                    let hardness_u8 = (hardness.clamp(0.0, 1.0) * 255.0).round() as u8;
                    let mut color_srgb = color.to_srgb_u8();
                    if native.is_none() && color_srgb[3] == 0 {
                        color_srgb[3] = 255;
                    }

                    let mut pts: Vec<(f64, f32, f32, f32, f32, f32)> = Vec::new();
                    for ev in events {
                        if let TrajectoryEvent::Point {
                            t,
                            x,
                            y,
                            pressure,
                            tilt_x,
                            tilt_y,
                            ..
                        } = ev
                        {
                            pts.push((
                                *t,
                                *x,
                                *y,
                                pressure.clamp(0.0, 1.0),
                                tilt_x.unwrap_or(0.0),
                                tilt_y.unwrap_or(0.0),
                            ));
                        }
                    }
                    if pts.is_empty() {
                        continue;
                    }

                    let mut brush_overrides = native.and_then(|n| n.brush_overrides.clone());
                    if brush_overrides.is_none() {
                        if let Some(ref_key) = brush_ref.as_deref() {
                            if let Some(raw_ov) = self
                                .assets
                                .as_ref()
                                .and_then(|a| a.brushes.get(ref_key))
                                .and_then(|b| b.extensions.as_ref())
                                .and_then(|ext| ext.get("native"))
                                .and_then(|n| n.get("brushOverrides"))
                            {
                                brush_overrides = serde_json::from_value(raw_ov.clone()).ok();
                            }
                        }
                    }
                    if let Some(ov) = brush_overrides.as_mut() {
                        hydrate_bitmap_from_assets(
                            &mut ov.custom_primary_tip,
                            &ov.custom_primary_tip_ref,
                            &decoded_bitmaps,
                        );
                        hydrate_bitmap_from_assets(
                            &mut ov.custom_dual_tip,
                            &ov.custom_dual_tip_ref,
                            &decoded_bitmaps,
                        );
                        hydrate_bitmap_from_assets(
                            &mut ov.custom_texture,
                            &ov.custom_texture_ref,
                            &decoded_bitmaps,
                        );
                    }

                    let built = build_recorded_stroke_points(
                        &resolved_preset_id,
                        radius,
                        &pts,
                        brush_overrides.as_ref(),
                    );
                    let exact_points_xy = native
                        .and_then(|n| n.exact_points_xy.clone())
                        .or(built.exact_xy);

                    let layer_z = native
                        .and_then(|n| n.layer_z)
                        .or_else(|| layer_desc_map.get(&lid).and_then(|d| d.z));

                    out.push(RecordedStroke {
                        seq: assigned_seq,
                        layer_id: lid,
                        preset_id: resolved_preset_id,
                        color_srgb,
                        radius_q,
                        opacity_u8,
                        hardness_u8,
                        erase,
                        hover: false,
                        fill: None,
                        mix_op: native.and_then(|n| n.mix_op),
                        clear_layer: false,
                        delete_layer: false,
                        dry_layer: false,
                        impasto_lighting: None,
                        layer_z,
                        layer_meta: default_meta_for(lid, layer_meta.as_ref()),
                        brush_overrides,
                        selection_clip: native.and_then(|n| n.selection_clip.clone()),
                        tilt_dynamics_v2: native.is_some_and(|n| n.tilt_dynamics_v2),
                        stamp_v2: native.is_none_or(|n| n.stamp_v2),
                        commit_id: native.and_then(|n| n.commit_id),
                        excluded_tiles: native
                            .map(|n| n.excluded_tiles.clone())
                            .unwrap_or_default(),
                        start_x_q: built.start_x_q,
                        start_y_q: built.start_y_q,
                        start_pressure_u8: built.start_pressure_u8,
                        start_tilt_x_i8: built.start_tilt_x_i8,
                        start_tilt_y_i8: built.start_tilt_y_i8,
                        deltas: built.deltas,
                        pressure_deltas: built.pressure_deltas,
                        dt_sub_ms: built.dt_sub_ms,
                        exact_points_xy,
                    });
                }
                TrajectoryOperation::Hover {
                    seq,
                    layer_id,
                    points,
                    ..
                } => {
                    if points.is_empty() {
                        continue;
                    }
                    let assigned_seq = seq.unwrap_or(next_seq);
                    next_seq = next_seq.max(assigned_seq.saturating_add(1));
                    let lid = layer_id.as_deref().map(&mut register_layer_id).unwrap_or(0);
                    let pts: Vec<(f64, f32, f32, f32, f32, f32)> = points
                        .iter()
                        .map(|p| (p.t, p.x, p.y, 0.0, 0.0, 0.0))
                        .collect();
                    let built = build_recorded_stroke_points("hover", 1.0, &pts, None);
                    out.push(RecordedStroke {
                        seq: assigned_seq,
                        layer_id: lid,
                        preset_id: "hover".to_owned(),
                        color_srgb: [0, 0, 0, 0],
                        radius_q: 10,
                        opacity_u8: 0,
                        hardness_u8: 0,
                        erase: false,
                        hover: true,
                        fill: None,
                        mix_op: None,
                        clear_layer: false,
                        delete_layer: false,
                        dry_layer: false,
                        impasto_lighting: None,
                        layer_z: None,
                        layer_meta: None,
                        brush_overrides: None,
                        selection_clip: None,
                        tilt_dynamics_v2: false,
                        stamp_v2: false,
                        commit_id: None,
                        excluded_tiles: Vec::new(),
                        start_x_q: built.start_x_q,
                        start_y_q: built.start_y_q,
                        start_pressure_u8: built.start_pressure_u8,
                        start_tilt_x_i8: built.start_tilt_x_i8,
                        start_tilt_y_i8: built.start_tilt_y_i8,
                        deltas: built.deltas,
                        pressure_deltas: None,
                        dt_sub_ms: built.dt_sub_ms,
                        exact_points_xy: None,
                    });
                }
                TrajectoryOperation::Fill {
                    seq,
                    layer_id,
                    color,
                    opacity,
                    erase,
                    seeds,
                    reference_layers,
                    tolerance,
                    close_gap_px,
                    expand_px,
                    clip_roi,
                    instant,
                    layer_meta,
                    extensions,
                    ..
                } => {
                    let lid = register_layer_id(layer_id);
                    let assigned_seq = seq.unwrap_or(next_seq);
                    next_seq = next_seq.max(assigned_seq.saturating_add(1));
                    let native = extensions.as_ref().and_then(|e| e.native.as_ref());
                    let ref_ids: Vec<u64> = reference_layers
                        .iter()
                        .map(|r| register_layer_id(r))
                        .collect();
                    let expand_i8 = expand_px.unwrap_or(0);
                    let fill_op = RecordedFillOp {
                        seeds: seeds.clone(),
                        reference_layers: ref_ids,
                        tolerance_u8: *tolerance,
                        close_gap_px: close_gap_px.unwrap_or(0),
                        expand_px: expand_i8.max(0) as u8,
                        expand_px_signed: Some(expand_i8),
                        clip_roi: *clip_roi,
                        mask_bounds: native.and_then(|n| n.mask_bounds),
                        mask_rle: native.and_then(|n| n.mask_rle.clone()),
                        mask_alpha_rle: native.and_then(|n| n.mask_alpha_rle.clone()),
                        instant: *instant,
                    };
                    let (sx, sy) = seeds.first().copied().map_or((0, 0), |[x, y]| (x, y));
                    let layer_z = native
                        .and_then(|n| n.layer_z)
                        .or_else(|| layer_desc_map.get(&lid).and_then(|d| d.z));
                    out.push(RecordedStroke {
                        seq: assigned_seq,
                        layer_id: lid,
                        preset_id: "fill".to_owned(),
                        color_srgb: color.to_srgb_u8(),
                        radius_q: 10,
                        opacity_u8: (opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
                        hardness_u8: 255,
                        erase: *erase,
                        hover: false,
                        fill: Some(fill_op),
                        mix_op: None,
                        clear_layer: false,
                        delete_layer: false,
                        dry_layer: false,
                        impasto_lighting: None,
                        layer_z,
                        layer_meta: default_meta_for(lid, layer_meta.as_ref()),
                        brush_overrides: None,
                        selection_clip: native.and_then(|n| n.selection_clip.clone()),
                        tilt_dynamics_v2: false,
                        stamp_v2: false,
                        commit_id: native.and_then(|n| n.commit_id),
                        excluded_tiles: native
                            .map(|n| n.excluded_tiles.clone())
                            .unwrap_or_default(),
                        start_x_q: (sx as i32).saturating_mul(4),
                        start_y_q: (sy as i32).saturating_mul(4),
                        start_pressure_u8: 255,
                        start_tilt_x_i8: 0,
                        start_tilt_y_i8: 0,
                        deltas: Vec::new(),
                        pressure_deltas: None,
                        dt_sub_ms: None,
                        exact_points_xy: None,
                    });
                }
                TrajectoryOperation::LayerClear {
                    seq,
                    layer_id,
                    layer_meta,
                    ..
                } => {
                    let lid = register_layer_id(layer_id);
                    let assigned_seq = seq.unwrap_or(next_seq);
                    next_seq = next_seq.max(assigned_seq.saturating_add(1));
                    out.push(RecordedStroke {
                        seq: assigned_seq,
                        layer_id: lid,
                        preset_id: "clear_layer".to_owned(),
                        color_srgb: [0, 0, 0, 0],
                        radius_q: 10,
                        opacity_u8: 0,
                        hardness_u8: 0,
                        erase: false,
                        hover: false,
                        fill: None,
                        mix_op: None,
                        clear_layer: true,
                        delete_layer: false,
                        dry_layer: false,
                        impasto_lighting: None,
                        layer_z: layer_desc_map.get(&lid).and_then(|d| d.z),
                        layer_meta: default_meta_for(lid, layer_meta.as_ref()),
                        brush_overrides: None,
                        selection_clip: None,
                        tilt_dynamics_v2: false,
                        stamp_v2: false,
                        commit_id: None,
                        excluded_tiles: Vec::new(),
                        start_x_q: 0,
                        start_y_q: 0,
                        start_pressure_u8: 0,
                        start_tilt_x_i8: 0,
                        start_tilt_y_i8: 0,
                        deltas: Vec::new(),
                        pressure_deltas: None,
                        dt_sub_ms: None,
                        exact_points_xy: None,
                    });
                }
                TrajectoryOperation::LayerDelete { seq, layer_id, .. } => {
                    let lid = register_layer_id(layer_id);
                    let assigned_seq = seq.unwrap_or(next_seq);
                    next_seq = next_seq.max(assigned_seq.saturating_add(1));
                    out.push(RecordedStroke {
                        seq: assigned_seq,
                        layer_id: lid,
                        preset_id: "delete_layer".to_owned(),
                        color_srgb: [0, 0, 0, 0],
                        radius_q: 10,
                        opacity_u8: 0,
                        hardness_u8: 0,
                        erase: false,
                        hover: false,
                        fill: None,
                        mix_op: None,
                        clear_layer: false,
                        delete_layer: true,
                        dry_layer: false,
                        impasto_lighting: None,
                        layer_z: None,
                        layer_meta: None,
                        brush_overrides: None,
                        selection_clip: None,
                        tilt_dynamics_v2: false,
                        stamp_v2: false,
                        commit_id: None,
                        excluded_tiles: Vec::new(),
                        start_x_q: 0,
                        start_y_q: 0,
                        start_pressure_u8: 0,
                        start_tilt_x_i8: 0,
                        start_tilt_y_i8: 0,
                        deltas: Vec::new(),
                        pressure_deltas: None,
                        dt_sub_ms: None,
                        exact_points_xy: None,
                    });
                }
                TrajectoryOperation::LayerDry { seq, layer_id, .. } => {
                    let lid = register_layer_id(layer_id);
                    let assigned_seq = seq.unwrap_or(next_seq);
                    next_seq = next_seq.max(assigned_seq.saturating_add(1));
                    out.push(RecordedStroke {
                        seq: assigned_seq,
                        layer_id: lid,
                        preset_id: "dry_layer".to_owned(),
                        color_srgb: [0, 0, 0, 0],
                        radius_q: 10,
                        opacity_u8: 0,
                        hardness_u8: 0,
                        erase: false,
                        hover: false,
                        fill: None,
                        mix_op: None,
                        clear_layer: false,
                        delete_layer: false,
                        dry_layer: true,
                        impasto_lighting: None,
                        layer_z: None,
                        layer_meta: None,
                        brush_overrides: None,
                        selection_clip: None,
                        tilt_dynamics_v2: false,
                        stamp_v2: false,
                        commit_id: None,
                        excluded_tiles: Vec::new(),
                        start_x_q: 0,
                        start_y_q: 0,
                        start_pressure_u8: 0,
                        start_tilt_x_i8: 0,
                        start_tilt_y_i8: 0,
                        deltas: Vec::new(),
                        pressure_deltas: None,
                        dt_sub_ms: None,
                        exact_points_xy: None,
                    });
                }
                TrajectoryOperation::ImpastoLighting { seq, lighting, .. } => {
                    let assigned_seq = seq.unwrap_or(next_seq);
                    next_seq = next_seq.max(assigned_seq.saturating_add(1));
                    out.push(RecordedStroke {
                        seq: assigned_seq,
                        layer_id: 0,
                        preset_id: "impasto_lighting".to_owned(),
                        color_srgb: [0, 0, 0, 0],
                        radius_q: 10,
                        opacity_u8: 0,
                        hardness_u8: 0,
                        erase: false,
                        hover: false,
                        fill: None,
                        mix_op: None,
                        clear_layer: false,
                        delete_layer: false,
                        dry_layer: false,
                        impasto_lighting: Some(*lighting),
                        layer_z: None,
                        layer_meta: None,
                        brush_overrides: None,
                        selection_clip: None,
                        tilt_dynamics_v2: false,
                        stamp_v2: false,
                        commit_id: None,
                        excluded_tiles: Vec::new(),
                        start_x_q: 0,
                        start_y_q: 0,
                        start_pressure_u8: 0,
                        start_tilt_x_i8: 0,
                        start_tilt_y_i8: 0,
                        deltas: Vec::new(),
                        pressure_deltas: None,
                        dt_sub_ms: None,
                        exact_points_xy: None,
                    });
                }
            }
        }

        Ok(out)
    }

    /// Computes summary statistics for this document.
    #[must_use]
    pub fn compute_summary(&self) -> TrajectorySummary {
        let mut stroke_count = 0usize;
        let mut hover_count = 0usize;
        let mut fill_count = 0usize;
        let mut total_points = 0usize;
        for op in &self.operations {
            match op {
                TrajectoryOperation::Stroke { events, .. } => {
                    stroke_count += 1;
                    total_points += events
                        .iter()
                        .filter(|e| matches!(e, TrajectoryEvent::Point { .. }))
                        .count();
                }
                TrajectoryOperation::Hover { points, .. } => {
                    hover_count += 1;
                    total_points += points.len();
                }
                TrajectoryOperation::Fill { .. } => {
                    fill_count += 1;
                }
                TrajectoryOperation::LayerClear { .. }
                | TrajectoryOperation::LayerDelete { .. }
                | TrajectoryOperation::LayerDry { .. }
                | TrajectoryOperation::ImpastoLighting { .. } => {}
            }
        }
        TrajectorySummary {
            operation_count: self.operations.len(),
            stroke_count,
            hover_count,
            fill_count,
            total_points,
        }
    }
}

impl TrajectoryRecorder {
    /// Exports recorded operations into the unified cross-platform `saier.trajectory.v1` document.
    #[must_use]
    pub fn export_document(
        &self,
        canvas_w: u32,
        canvas_h: u32,
        paper_rgba: [u8; 4],
        source_app: &str,
    ) -> TrajectoryDocument {
        let mut assets = TrajectoryAssets::default();
        let mut brush_keys: HashMap<String, String> = HashMap::new();
        let mut brush_seq = 0usize;
        let mut layer_map: BTreeMap<u64, TrajectoryLayerDesc> = BTreeMap::new();
        let mut operations = Vec::with_capacity(self.strokes().len());

        let mut stroke_count = 0usize;
        let mut hover_count = 0usize;
        let mut fill_count = 0usize;
        let mut total_points = 0usize;

        for s in self.strokes() {
            if s.layer_id > 0 && !s.delete_layer {
                let desc = layer_map
                    .entry(s.layer_id)
                    .or_insert_with(|| TrajectoryLayerDesc {
                        id: s.layer_id.to_string(),
                        name: None,
                        z: s.layer_z,
                        blend_mode: None,
                        opacity: None,
                        visible: None,
                        clipping_mask: None,
                        lock_alpha: None,
                        clip_base: None,
                        ancestor_clip_groups: Vec::new(),
                    });
                if let Some(z) = s.layer_z {
                    desc.z = Some(z);
                }
                if let Some(meta) = s.layer_meta.as_ref() {
                    desc.blend_mode = Some(meta.blend_mode);
                    desc.opacity = Some(f32::from(meta.opacity_u8) / 255.0);
                    desc.visible = Some(meta.visible);
                    desc.clipping_mask = Some(meta.clipping_mask);
                    desc.lock_alpha = Some(meta.lock_alpha);
                    if !matches!(meta.clip_base, ClipBaseRef::LegacyAdjacent) {
                        desc.clip_base = Some(meta.clip_base.clone());
                    }
                    desc.ancestor_clip_groups = meta.ancestor_clip_groups.clone();
                }
            }

            let op_id = format!("op-{}", s.seq);
            let layer_id_str = s.layer_id.to_string();

            if let Some(lighting) = s.impasto_lighting {
                operations.push(TrajectoryOperation::ImpastoLighting {
                    id: op_id,
                    seq: Some(s.seq),
                    lighting,
                    extensions: None,
                });
                continue;
            }
            if s.delete_layer {
                operations.push(TrajectoryOperation::LayerDelete {
                    id: op_id,
                    seq: Some(s.seq),
                    layer_id: layer_id_str,
                    extensions: None,
                });
                continue;
            }
            if s.clear_layer {
                operations.push(TrajectoryOperation::LayerClear {
                    id: op_id,
                    seq: Some(s.seq),
                    layer_id: layer_id_str,
                    layer_meta: s.layer_meta.clone(),
                    extensions: None,
                });
                continue;
            }
            if s.dry_layer {
                operations.push(TrajectoryOperation::LayerDry {
                    id: op_id,
                    seq: Some(s.seq),
                    layer_id: layer_id_str,
                    extensions: None,
                });
                continue;
            }
            if let Some(fill) = s.fill.as_ref() {
                fill_count += 1;
                let native_fill = NativeFillExtension {
                    layer_z: s.layer_z,
                    commit_id: s.commit_id,
                    selection_clip: s.selection_clip.clone(),
                    excluded_tiles: s.excluded_tiles.clone(),
                    mask_bounds: fill.mask_bounds,
                    mask_rle: fill.mask_rle.clone(),
                    mask_alpha_rle: fill.mask_alpha_rle.clone(),
                };
                operations.push(TrajectoryOperation::Fill {
                    id: op_id,
                    seq: Some(s.seq),
                    layer_id: layer_id_str,
                    color: TrajectoryColor::from_srgb_u8(s.color_srgb),
                    opacity: f32::from(s.opacity_u8) / 255.0,
                    erase: s.erase,
                    seeds: fill.seeds.clone(),
                    reference_layers: fill.reference_layers.iter().map(u64::to_string).collect(),
                    tolerance: fill.tolerance_u8,
                    close_gap_px: Some(fill.close_gap_px),
                    expand_px: Some(fill.effective_expand_px().clamp(-128, 127) as i8),
                    clip_roi: fill.clip_roi,
                    instant: fill.instant,
                    layer_meta: s.layer_meta.clone(),
                    extensions: Some(TrajectoryFillExtensions {
                        native: Some(native_fill),
                    }),
                });
                continue;
            }
            if s.hover {
                hover_count += 1;
                let pts = s.to_points();
                total_points += pts.len();
                operations.push(TrajectoryOperation::Hover {
                    id: op_id,
                    seq: Some(s.seq),
                    layer_id: (s.layer_id > 0).then_some(layer_id_str),
                    points: pts
                        .into_iter()
                        .map(|p| TrajectoryHoverPoint {
                            t: p.time_ms,
                            x: p.x,
                            y: p.y,
                        })
                        .collect(),
                });
                continue;
            }

            stroke_count += 1;
            let pts = s.to_points();
            total_points += pts.len();
            let events: Vec<TrajectoryEvent> = pts
                .into_iter()
                .map(|p| TrajectoryEvent::Point {
                    t: p.time_ms,
                    x: p.x,
                    y: p.y,
                    pressure: p.pressure,
                    has_pressure: None,
                    tilt_x: (p.tilt_x.abs() > 1e-4).then_some(p.tilt_x),
                    tilt_y: (p.tilt_y.abs() > 1e-4).then_some(p.tilt_y),
                    twist: None,
                    pointer_type: None,
                })
                .collect();

            let mut brush_overrides = s.brush_overrides.clone();
            let mut brush_ref: Option<String> = None;
            if let Some(ov) = brush_overrides.as_mut() {
                extract_and_dedup_bitmap(
                    &mut ov.custom_primary_tip,
                    &mut ov.custom_primary_tip_ref,
                    &mut assets.bitmaps,
                );
                extract_and_dedup_bitmap(
                    &mut ov.custom_dual_tip,
                    &mut ov.custom_dual_tip_ref,
                    &mut assets.bitmaps,
                );
                extract_and_dedup_bitmap(
                    &mut ov.custom_texture,
                    &mut ov.custom_texture_ref,
                    &mut assets.bitmaps,
                );
                if !ov.is_empty() {
                    if let Ok(sig) = serde_json::to_string(&(&s.preset_id, &*ov)) {
                        let key = brush_keys
                            .entry(sig)
                            .or_insert_with(|| {
                                brush_seq += 1;
                                let k = format!("native-brush-{brush_seq}");
                                assets.brushes.insert(
                                    k.clone(),
                                    TrajectoryBrushAsset {
                                        id: Some(s.preset_id.clone()),
                                        engine: Some("rust-native".to_owned()),
                                        engine_version: Some(env!("CARGO_PKG_VERSION").to_owned()),
                                        capabilities: Vec::new(),
                                        preset: None,
                                        extensions: Some(serde_json::json!({
                                            "native": {
                                                "brushOverrides": ov,
                                            }
                                        })),
                                    },
                                );
                                k
                            })
                            .clone();
                        brush_ref = Some(key);
                        brush_overrides = None;
                    }
                }
            }

            let radius = (f32::from(s.radius_q) / 10.0).max(0.5);
            let native_ext = NativeStrokeExtension {
                layer_z: s.layer_z,
                commit_id: s.commit_id,
                mix_op: s.mix_op,
                brush_overrides,
                selection_clip: s.selection_clip.clone(),
                tilt_dynamics_v2: s.tilt_dynamics_v2,
                stamp_v2: s.stamp_v2,
                excluded_tiles: s.excluded_tiles.clone(),
                exact_points_xy: s.exact_points_xy.clone(),
            };
            operations.push(TrajectoryOperation::Stroke {
                id: op_id,
                seq: Some(s.seq),
                layer_id: layer_id_str,
                paint_target: Some("layer".to_owned()),
                tool: if s.erase { "eraser" } else { "brush" }.to_owned(),
                composite_mode: Some(if s.erase { "erase" } else { "normal" }.to_owned()),
                preset_id: s.preset_id.clone(),
                brush_ref,
                color: TrajectoryColor::from_srgb_u8(s.color_srgb),
                size: radius * 2.0,
                opacity: f32::from(s.opacity_u8) / 255.0,
                hardness: f32::from(s.hardness_u8) / 255.0,
                seed: None,
                input_pipeline: Some("resolved-v1".to_owned()),
                events,
                layer_meta: s.layer_meta.clone(),
                result: None,
                extensions: Some(TrajectoryStrokeExtensions {
                    native: Some(native_ext),
                    web: None,
                }),
            });
        }

        let summary = TrajectorySummary {
            operation_count: operations.len(),
            stroke_count,
            hover_count,
            fill_count,
            total_points,
        };
        let mut layers: Vec<TrajectoryLayerDesc> = layer_map.into_values().collect();
        layers.sort_by_key(|l| (l.z.unwrap_or(0), parse_numeric_layer_id(&l.id).unwrap_or(0)));

        TrajectoryDocument {
            schema: SAIER_TRAJECTORY_SCHEMA.to_owned(),
            document_id: None,
            canvas: TrajectoryCanvas {
                width: canvas_w.max(1),
                height: canvas_h.max(1),
                background: Some(paper_rgba),
            },
            source: Some(TrajectorySource {
                app: Some(source_app.to_owned()),
                engine: Some("rust-native".to_owned()),
                engine_version: Some(env!("CARGO_PKG_VERSION").to_owned()),
                created_at: None,
            }),
            summary: Some(summary),
            layers,
            assets: (!assets.is_empty()).then_some(assets),
            operations,
        }
    }

    /// Exports recorded operations as pretty-printed `saier.trajectory.v1` JSON.
    pub fn export_json(
        &self,
        canvas_w: u32,
        canvas_h: u32,
        paper_rgba: [u8; 4],
        source_app: &str,
    ) -> Result<String, TimelapseError> {
        self.export_document(canvas_w, canvas_h, paper_rgba, source_app)
            .to_json_pretty()
    }

    /// Imports a validated [`TrajectoryDocument`] into this recorder, replacing or appending.
    pub fn import_document(
        &mut self,
        doc: &TrajectoryDocument,
        append: bool,
    ) -> Result<usize, TimelapseError> {
        let strokes = doc.to_recorded_strokes()?;
        let count = strokes.len();
        if append {
            self.append_strokes(strokes);
        } else {
            self.replace_strokes(strokes);
        }
        Ok(count)
    }

    /// Parses, validates, and imports a `saier.trajectory.v1` JSON payload.
    pub fn import_json(
        &mut self,
        json: &str,
        append: bool,
    ) -> Result<(TrajectoryDocument, usize), TimelapseError> {
        let doc = TrajectoryDocument::parse_json(json)?;
        let count = self.import_document(&doc, append)?;
        Ok((doc, count))
    }
}
