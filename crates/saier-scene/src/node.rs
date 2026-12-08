use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::types::{Affine2D, BlendMode, NodeId, Rect, SemanticMeta, TileCoord, TileId, TILE_SIZE};

/// Sample point along a vector brush stroke.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VectorPoint {
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
    pub tilt_x: f32,
    pub tilt_y: f32,
}

/// Optional brush parameter overrides & per-stroke alpha-lock state preserved on a [`VectorStroke`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VectorStrokeStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardness: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture_strength: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture_scale: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture_edge_only: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wet_edge: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dilution: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_jitter: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scatter: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roundness: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<f32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lock_alpha: bool,
}

impl VectorStrokeStyle {
    #[must_use]
    pub fn is_default(&self) -> bool {
        self.hardness.is_none()
            && self.texture_kind.is_none()
            && self.texture_strength.is_none()
            && self.texture_scale.is_none()
            && self.texture_edge_only.is_none()
            && self.wet_edge.is_none()
            && self.dilution.is_none()
            && self.size_jitter.is_none()
            && self.scatter.is_none()
            && self.roundness.is_none()
            && self.rotation.is_none()
            && !self.lock_alpha
    }
}

/// Persistent vector stroke stored on a `Vector` scene node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VectorStroke {
    pub id: u64,
    pub brush_preset_id: String,
    pub color: [f32; 4],
    pub width: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<VectorStrokeStyle>,
    pub points: Arc<Vec<VectorPoint>>,
}

impl VectorStroke {
    /// Whether this stroke was painted with alpha lock enabled on its target layer.
    #[must_use]
    pub fn lock_alpha(&self) -> bool {
        self.style.as_ref().is_some_and(|s| s.lock_alpha)
    }
}

fn default_curve_points() -> Vec<[f32; 2]> {
    vec![[0.0, 0.0], [1.0, 1.0]]
}

/// Non-destructive color or tonal adjustment specification.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum AdjustmentSpec {
    HueSaturation {
        hue: f32,
        saturation: f32,
        lightness: f32,
    },
    GradientMap {
        stops: Vec<(f32, [f32; 4])>,
    },
    Levels {
        black: f32,
        gamma: f32,
        white: f32,
    },
    BrightnessContrast {
        brightness: f32,
        contrast: f32,
    },
    ColorBalance {
        shadows: [f32; 3],
        midtones: [f32; 3],
        highlights: [f32; 3],
    },
    Curves {
        #[serde(default = "default_curve_points")]
        rgb: Vec<[f32; 2]>,
        #[serde(default = "default_curve_points")]
        r: Vec<[f32; 2]>,
        #[serde(default = "default_curve_points")]
        g: Vec<[f32; 2]>,
        #[serde(default = "default_curve_points")]
        b: Vec<[f32; 2]>,
    },
}

/// Payload stored inside a [`SceneNode`].
#[derive(Clone, Debug, PartialEq)]
pub enum NodeContent {
    Group,
    Raster {
        tiles: Arc<BTreeMap<TileCoord, TileId>>,
    },
    Vector {
        strokes: Arc<Vec<VectorStroke>>,
        cached_tiles: Arc<BTreeMap<TileCoord, TileId>>,
    },
    Adjustment(AdjustmentSpec),
}

/// Immutable node in the hybrid scene graph.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneNode {
    pub id: NodeId,
    pub name: String,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub visible: bool,
    pub opacity: f32,
    pub blend_mode: BlendMode,
    pub clipping_mask: bool,
    pub lock_alpha: bool,
    pub transform: Affine2D,
    pub bounds: Rect,
    pub mask_tiles: Option<Arc<BTreeMap<TileCoord, TileId>>>,
    pub mask_enabled: bool,
    pub watercolor_fringe: f32,
    pub semantic: SemanticMeta,
    pub content: NodeContent,
}

impl SceneNode {
    /// Returns the tile map if this node stores raster or cached vector tiles.
    #[must_use]
    pub fn tiles(&self) -> Option<&Arc<BTreeMap<TileCoord, TileId>>> {
        match &self.content {
            NodeContent::Raster { tiles } => Some(tiles),
            NodeContent::Vector { cached_tiles, .. } => Some(cached_tiles),
            NodeContent::Group | NodeContent::Adjustment(_) => None,
        }
    }
}

/// Computes the union bounding box in document pixels covering all occupied tiles.
#[must_use]
pub fn compute_tile_bounds(tiles: &BTreeMap<TileCoord, TileId>) -> Rect {
    let mut bounds = Rect::EMPTY;
    let size = TILE_SIZE as f32;
    for coord in tiles.keys() {
        let (ox, oy) = coord.pixel_origin();
        bounds = bounds.union(Rect {
            x: ox as f32,
            y: oy as f32,
            width: size,
            height: size,
        });
    }
    bounds
}
