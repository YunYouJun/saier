use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::types::{Affine2D, BlendMode, NodeId, Rect, SemanticMeta, TileCoord, TileId, TILE_SIZE};

/// Sample point along a vector brush stroke.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VectorPoint {
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
    pub tilt_x: f32,
    pub tilt_y: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub corner: bool,
    /// Optional virtual Catmull-Rom `p3` offset `(dx, dy)` relative to this anchor
    /// for the incoming smooth span ending here when the original next anchor was cut/subdivided.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_ctrl_offset: Option<[f32; 2]>,
    /// Optional virtual Catmull-Rom `p0` offset `(dx, dy)` relative to this anchor
    /// for the outgoing smooth span starting here when the original previous anchor was cut/subdivided.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out_ctrl_offset: Option<[f32; 2]>,
}

impl VectorPoint {
    /// Maps `(self.x, self.y)` with `f` while preserving any relative Catmull-Rom control offsets.
    #[must_use]
    pub fn map_xy(self, mut f: impl FnMut(f32, f32) -> [f32; 2]) -> Self {
        let [nx, ny] = f(self.x, self.y);
        let mut map_offset = |off: Option<[f32; 2]>| {
            off.map(|[dx, dy]| {
                let [cx, cy] = f(self.x + dx, self.y + dy);
                [cx - nx, cy - ny]
            })
        };
        Self {
            x: nx,
            y: ny,
            in_ctrl_offset: map_offset(self.in_ctrl_offset),
            out_ctrl_offset: map_offset(self.out_ctrl_offset),
            ..self
        }
    }
}

/// Self-contained brush tip used when rerasterizing an editable vector stroke.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VectorStrokeTip {
    Builtin {
        id: String,
    },
    Bitmap {
        width: u32,
        height: u32,
        alpha: Arc<Vec<u8>>,
    },
}

/// Self-contained grayscale paper texture preserved when rerasterizing an editable vector stroke.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VectorStrokeTexture {
    pub width: u32,
    pub height: u32,
    pub alpha: Arc<Vec<u8>>,
}

/// Pressure response curve preserved on a [`VectorStrokeStyle`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VectorPressureCurve {
    pub gamma: f32,
    pub min: f32,
    pub max: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub s_curve: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ease_out: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<Vec<[f32; 2]>>,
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tilt_dynamics_v2: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stamp_v2: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lock_alpha: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressure_size_max: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tip: Option<VectorStrokeTip>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_texture: Option<VectorStrokeTexture>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle_follow: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary_mode: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressure_size: Option<VectorPressureCurve>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressure_opacity: Option<VectorPressureCurve>,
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
            && self.tilt_size.is_none()
            && self.tilt_roundness.is_none()
            && self.tilt_angle_follow.is_none()
            && self.tilt_scatter.is_none()
            && self.tilt_texture_density.is_none()
            && !self.tilt_dynamics_v2
            && !self.stamp_v2
            && !self.lock_alpha
            && self.pressure_size_max.is_none()
            && self.tip.is_none()
            && self.custom_texture.is_none()
            && self.angle_follow.is_none()
            && self.binary_mode.is_none()
            && self.pressure_size.is_none()
            && self.pressure_opacity.is_none()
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

/// Non-destructive procedural paper texture attached to a [`SceneNode`].
/// Minimum editable scale factor for [`LayerPaperTexture`] (`10%`).
pub const MIN_LAYER_PAPER_SCALE: f32 = 0.1;
/// Maximum editable scale factor for [`LayerPaperTexture`] (`1000%`).
pub const MAX_LAYER_PAPER_SCALE: f32 = 10.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerPaperTexture {
    #[serde(default)]
    pub kind: String,
    #[serde(default = "default_paper_scale")]
    pub scale: f32,
    #[serde(default)]
    pub strength: f32,
}

fn default_paper_scale() -> f32 {
    1.0
}

impl Default for LayerPaperTexture {
    fn default() -> Self {
        Self {
            kind: "none".to_owned(),
            scale: 1.0,
            strength: 0.0,
        }
    }
}

impl LayerPaperTexture {
    /// Returns `true` when texture modulation should be applied during compositing.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.strength > 0.001 && !self.kind.is_empty() && self.kind != "none"
    }
}

/// Writing orientation of an editable text layer.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextOrientation {
    #[default]
    Horizontal,
    Vertical,
}

/// Text paragraph alignment inside its layout box.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Editable parameters of a live [`NodeContent::Text`] layer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextLayerSpec {
    #[serde(default)]
    pub text: String,
    #[serde(default = "default_text_font_family")]
    pub font_family: String,
    #[serde(default = "default_text_font_size")]
    pub font_size: f32,
    #[serde(default = "default_text_font_weight")]
    pub font_weight: u16,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub align: TextAlign,
    #[serde(default)]
    pub box_width: Option<f32>,
    #[serde(default)]
    pub box_height: Option<f32>,
    #[serde(default = "default_text_color")]
    pub color: [f32; 4],
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
    #[serde(default = "default_text_line_height")]
    pub line_height: f32,
    #[serde(default)]
    pub letter_spacing: f32,
    #[serde(default)]
    pub orientation: TextOrientation,
    #[serde(default)]
    pub outline_width: f32,
    #[serde(default = "default_text_outline_color")]
    pub outline_color: [f32; 4],
    #[serde(default)]
    pub rotation_deg: f32,
    #[serde(default)]
    pub flip_x: bool,
    #[serde(default)]
    pub flip_y: bool,
}

fn default_text_font_family() -> String {
    "Default".to_owned()
}
const fn default_text_font_size() -> f32 {
    42.0
}
const fn default_text_font_weight() -> u16 {
    400
}
const fn default_text_color() -> [f32; 4] {
    [0.10, 0.12, 0.18, 1.0]
}
const fn default_text_line_height() -> f32 {
    1.3
}
const fn default_text_outline_color() -> [f32; 4] {
    [1.0, 1.0, 1.0, 1.0]
}

impl Default for TextLayerSpec {
    fn default() -> Self {
        Self {
            text: "Saier".to_owned(),
            font_family: default_text_font_family(),
            font_size: default_text_font_size(),
            font_weight: default_text_font_weight(),
            italic: false,
            align: TextAlign::Left,
            box_width: None,
            box_height: None,
            color: default_text_color(),
            x: 120.0,
            y: 120.0,
            line_height: default_text_line_height(),
            letter_spacing: 0.0,
            orientation: TextOrientation::Horizontal,
            outline_width: 0.0,
            outline_color: default_text_outline_color(),
            rotation_deg: 0.0,
            flip_x: false,
            flip_y: false,
        }
    }
}

/// Kind of independent snapping ruler stored in [`NodeContent::Ruler`].
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RulerLayerKind {
    #[default]
    Parallel,
    Ellipse,
    Concentric,
    Radial,
    Perspective1P,
    Perspective2P,
    Perspective3P,
}

/// Parameters of an independent non-destructive [`NodeContent::Ruler`] guide layer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RulerLayerSpec {
    #[serde(default)]
    pub kind: RulerLayerKind,
    #[serde(default = "default_ruler_origin")]
    pub origin: [f32; 2],
    #[serde(default)]
    pub angle_rad: f32,
    #[serde(default = "default_ruler_radii")]
    pub radii: [f32; 2],
    #[serde(default = "default_ruler_vp_a")]
    pub vp_a: [f32; 2],
    #[serde(default = "default_ruler_vp_b")]
    pub vp_b: [f32; 2],
    #[serde(default = "default_ruler_vp_c")]
    pub vp_c: [f32; 2],
    #[serde(default = "default_true")]
    pub snap_vertical: bool,
    #[serde(default = "default_true")]
    pub snap_enabled: bool,
    #[serde(default = "default_ruler_color")]
    pub guide_color: [f32; 4],
    #[serde(default = "default_ruler_opacity")]
    pub guide_opacity: f32,
    #[serde(default = "default_ruler_grid_density")]
    pub grid_density: u8,
    #[serde(default)]
    pub focus_seq: u64,
}

const fn default_ruler_origin() -> [f32; 2] {
    [960.0, 540.0]
}
const fn default_ruler_radii() -> [f32; 2] {
    [320.0, 220.0]
}
const fn default_ruler_vp_a() -> [f32; 2] {
    [220.0, 360.0]
}
const fn default_ruler_vp_b() -> [f32; 2] {
    [1700.0, 360.0]
}
const fn default_ruler_vp_c() -> [f32; 2] {
    [960.0, 1480.0]
}
const fn default_true() -> bool {
    true
}
const fn default_ruler_color() -> [f32; 4] {
    [0.24, 0.56, 0.96, 1.0]
}
const fn default_ruler_opacity() -> f32 {
    0.75
}
const fn default_ruler_grid_density() -> u8 {
    8
}

impl Default for RulerLayerSpec {
    fn default() -> Self {
        Self {
            kind: RulerLayerKind::Parallel,
            origin: default_ruler_origin(),
            angle_rad: 0.0,
            radii: default_ruler_radii(),
            vp_a: default_ruler_vp_a(),
            vp_b: default_ruler_vp_b(),
            vp_c: default_ruler_vp_c(),
            snap_vertical: true,
            snap_enabled: true,
            guide_color: default_ruler_color(),
            guide_opacity: default_ruler_opacity(),
            grid_density: default_ruler_grid_density(),
            focus_seq: 0,
        }
    }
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
    Text {
        spec: TextLayerSpec,
        cached_tiles: Arc<BTreeMap<TileCoord, TileId>>,
    },
    Ruler(RulerLayerSpec),
}

/// Minimum watercolor fringe radial width in document pixels.
pub const MIN_WATERCOLOR_FRINGE_RADIUS: f32 = 1.0;
/// Maximum watercolor fringe radial width in document pixels.
pub const MAX_WATERCOLOR_FRINGE_RADIUS: f32 = 15.0;
/// Default watercolor fringe radial width in document pixels for new/migrated layers.
pub const DEFAULT_WATERCOLOR_FRINGE_RADIUS: f32 = 3.0;
/// Legacy 1px fringe radius preserved for old `.saier` projects without an explicit radius field.
pub const LEGACY_WATERCOLOR_FRINGE_RADIUS: f32 = 1.0;

/// Clamps a watercolor fringe radius to `[1.0, 15.0]` pixels (mapping non-finite inputs to default).
#[inline]
#[must_use]
pub fn clamp_watercolor_fringe_radius(radius: f32) -> f32 {
    if radius.is_finite() {
        radius.clamp(MIN_WATERCOLOR_FRINGE_RADIUS, MAX_WATERCOLOR_FRINGE_RADIUS)
    } else {
        DEFAULT_WATERCOLOR_FRINGE_RADIUS
    }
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
    pub media_tiles: Option<Arc<BTreeMap<TileCoord, TileId>>>,
    pub mask_enabled: bool,
    pub watercolor_fringe: f32,
    pub watercolor_fringe_radius: f32,
    pub locked: bool,
    pub selection_source: bool,
    pub paper_texture: Option<LayerPaperTexture>,
    pub semantic: SemanticMeta,
    pub content: NodeContent,
}

impl SceneNode {
    /// Returns the tile map if this node stores raster or cached vector tiles.
    #[must_use]
    pub fn tiles(&self) -> Option<&Arc<BTreeMap<TileCoord, TileId>>> {
        match &self.content {
            NodeContent::Raster { tiles } => Some(tiles),
            NodeContent::Vector { cached_tiles, .. } | NodeContent::Text { cached_tiles, .. } => {
                Some(cached_tiles)
            }
            NodeContent::Group | NodeContent::Adjustment(_) | NodeContent::Ruler(_) => None,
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
