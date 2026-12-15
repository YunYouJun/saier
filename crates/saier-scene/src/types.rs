use serde::{Deserialize, Serialize};

/// Edge length of a single square raster tile in document pixels.
pub const TILE_SIZE: u32 = 256;

/// Unique identifier for a node in the scene graph.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NodeId(pub u64);

/// Monotonic revision identifier for a [`crate::DocumentSnapshot`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RevisionId(pub u64);

/// Content-immutable handle referencing a tile stored in [`crate::TilePool`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TileId(pub u64);

/// Integer coordinate of a `256x256` tile in document tile space.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TileCoord {
    pub x: i32,
    pub y: i32,
}

impl TileCoord {
    /// Returns the top-left document pixel origin `(px, py)` of this tile.
    #[must_use]
    pub const fn pixel_origin(self) -> (i32, i32) {
        (self.x * TILE_SIZE as i32, self.y * TILE_SIZE as i32)
    }

    /// Maps a document pixel coordinate to the containing tile coordinate.
    #[must_use]
    pub const fn from_pixel(px: i32, py: i32) -> Self {
        let s = TILE_SIZE as i32;
        Self {
            x: px.div_euclid(s),
            y: py.div_euclid(s),
        }
    }
}

/// Axis-aligned bounding box in floating-point document space.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    /// Canonical empty rectangle.
    pub const EMPTY: Self = Self {
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
    };

    /// Returns `true` if the rectangle has non-positive width or height.
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }

    /// Returns the union of two rectangles, ignoring empty inputs.
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        let min_x = self.x.min(other.x);
        let min_y = self.y.min(other.y);
        let max_x = (self.x + self.width).max(other.x + other.width);
        let max_y = (self.y + self.height).max(other.y + other.height);
        Self {
            x: min_x,
            y: min_y,
            width: max_x - min_x,
            height: max_y - min_y,
        }
    }

    /// Returns `true` if `(px, py)` falls inside `[x, x+width) x [y, y+height)`.
    #[must_use]
    pub fn contains_point(self, px: f32, py: f32) -> bool {
        !self.is_empty()
            && px >= self.x
            && py >= self.y
            && px < self.x + self.width
            && py < self.y + self.height
    }
}

/// Integer pixel region of interest in document space.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RectU32 {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl RectU32 {
    /// Include `margin` pixels of neighbours inside the canvas, without shrinking a padded tile ROI.
    #[must_use]
    pub fn with_pixel_margin(self, margin: u32, (w, h): (u32, u32)) -> Self {
        if margin == 0 {
            return self;
        }
        let x = self.x.saturating_sub(margin);
        let y = self.y.saturating_sub(margin);
        let right_edge = self.x.saturating_add(self.width);
        let bottom_edge = self.y.saturating_add(self.height);
        let right_extra = w.saturating_sub(right_edge).min(margin);
        let bottom_extra = h.saturating_sub(bottom_edge).min(margin);
        Self::new(
            x,
            y,
            self.width + (self.x - x) + right_extra,
            self.height + (self.y - y) + bottom_extra,
        )
    }

    /// Include immediate neighbours inside the canvas, without shrinking a padded tile ROI.
    #[must_use]
    pub fn with_pixel_border(self, canvas: (u32, u32)) -> Self {
        self.with_pixel_margin(1, canvas)
    }

    #[must_use]
    pub const fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// 2D affine transformation matrix `[a, b, c, d, tx, ty]` in column-major order.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Affine2D(pub [f32; 6]);

impl Affine2D {
    pub const IDENTITY: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    /// Returns `true` when this matrix is indistinguishable from identity within `1e-6`.
    #[must_use]
    pub fn is_identity(self) -> bool {
        let [a, b, c, d, tx, ty] = self.0;
        (a - 1.0).abs() <= 1e-6
            && b.abs() <= 1e-6
            && c.abs() <= 1e-6
            && (d - 1.0).abs() <= 1e-6
            && tx.abs() <= 1e-6
            && ty.abs() <= 1e-6
    }

    /// Transforms a 2D point `(x, y)` using column-major matrix `[a, b, c, d, tx, ty]`.
    #[must_use]
    pub fn transform_point(self, x: f32, y: f32) -> (f32, f32) {
        let [a, b, c, d, tx, ty] = self.0;
        (a * x + c * y + tx, b * x + d * y + ty)
    }

    /// Computes the matrix inverse if invertible (`|det| >= 1e-8`).
    #[must_use]
    pub fn inverse(self) -> Option<Self> {
        let [a, b, c, d, tx, ty] = self.0;
        let det = a * d - b * c;
        if det.abs() < 1e-8 {
            return None;
        }
        let inv_det = 1.0 / det;
        let ia = d * inv_det;
        let ib = -b * inv_det;
        let ic = -c * inv_det;
        let id = a * inv_det;
        let itx = -(ia * tx + ic * ty);
        let ity = -(ib * tx + id * ty);
        Some(Self([ia, ib, ic, id, itx, ity]))
    }
}

impl Default for Affine2D {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// Working color gamut for a document.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ColorGamut {
    Srgb,
    #[default]
    DisplayP3,
    AdobeRgb,
    Rec2020,
}

/// ICC rendering intent used during gamut mapping and soft proofing.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum RenderingIntent {
    #[default]
    RelativeColorimetric,
    Perceptual,
}

/// Target CMYK press profile for non-destructive soft proofing on canvas.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum SoftProofProfile {
    #[default]
    Off,
    JapanColor2001Coated,
    Fogra39Coated,
    SwopV2Coated,
    UncoatedNewsprint,
}

/// Viewport soft-proofing & gamut warning configuration (does not alter document pixels).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct SoftProofConfig {
    pub profile: SoftProofProfile,
    pub gamut_warning: bool,
    pub simulate_paper_white: bool,
    pub rendering_intent: RenderingIntent,
}

/// Negotiated display output color space for the desktop/Metal presentation surface.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum OutputColorSpace {
    #[default]
    Srgb,
    DisplayP3,
    ExtendedSrgbLinear,
}

/// Pixel representation and color profile of the document.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ColorProfile {
    LinearRgba16 { gamut: ColorGamut },
    SrgbRgba8,
}

impl ColorProfile {
    /// Returns the color gamut associated with this document pixel representation.
    #[must_use]
    pub const fn gamut(self) -> ColorGamut {
        match self {
            Self::LinearRgba16 { gamut } => gamut,
            Self::SrgbRgba8 => ColorGamut::Srgb,
        }
    }
}

impl Default for ColorProfile {
    fn default() -> Self {
        Self::LinearRgba16 {
            gamut: ColorGamut::DisplayP3,
        }
    }
}

/// Color representation used when combining layers. Raster tiles are always stored in linear RGB.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LayerBlendSpace {
    #[default]
    LinearRgb,
    /// Blend using the transfer function of the working gamut, as in PaintTool SAI 2's sRGB documents.
    EncodedRgb,
}

/// Layer compositing blend mode.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    AddGlow,
    Erase,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    LinearBurn,
    SoftLight,
    HardLight,
    ShadeShine,
    Shade,
    Shine,
    BinaryColor,
    PassThrough,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

/// High-level artistic role of a layer for AI spatial and semantic reasoning.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum SemanticRole {
    #[default]
    Unspecified,
    LineArt,
    BaseColor,
    Shadow,
    Highlight,
    Background,
    AiDraft,
    Reference,
}

/// Semantic metadata attached to a [`crate::SceneNode`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SemanticMeta {
    pub role: SemanticRole,
    pub tags: Vec<String>,
    pub notes: Option<String>,
}

const fn default_impasto_enabled() -> bool {
    true
}

const fn default_impasto_azimuth_deg() -> f32 {
    315.0
}

const fn default_impasto_elevation_deg() -> f32 {
    42.0
}

const fn default_impasto_strength() -> f32 {
    1.0
}

const fn default_impasto_specular() -> f32 {
    0.65
}

/// Global directional relief lighting configuration for impasto height-field shading.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImpastoLighting {
    #[serde(default = "default_impasto_enabled")]
    pub enabled: bool,
    /// Light azimuth in degrees (0 = +X right, 90 = +Y down, 315 = top-right).
    #[serde(default = "default_impasto_azimuth_deg")]
    pub azimuth_deg: f32,
    /// Light elevation above canvas in degrees (10..=85, default 42).
    #[serde(default = "default_impasto_elevation_deg")]
    pub elevation_deg: f32,
    /// Relief normal strength multiplier (0.0..=3.0, default 1.0).
    #[serde(default = "default_impasto_strength")]
    pub strength: f32,
    /// Specular highlight intensity (0.0..=2.0, default 0.65).
    #[serde(default = "default_impasto_specular")]
    pub specular: f32,
}

impl Default for ImpastoLighting {
    fn default() -> Self {
        Self {
            enabled: default_impasto_enabled(),
            azimuth_deg: default_impasto_azimuth_deg(),
            elevation_deg: default_impasto_elevation_deg(),
            strength: default_impasto_strength(),
            specular: default_impasto_specular(),
        }
    }
}

impl ImpastoLighting {
    /// Clamps parameters to valid ranges, substituting defaults for non-finite values.
    #[must_use]
    pub fn sanitized(self) -> Self {
        Self {
            enabled: self.enabled,
            azimuth_deg: if self.azimuth_deg.is_finite() {
                self.azimuth_deg.rem_euclid(360.0)
            } else {
                default_impasto_azimuth_deg()
            },
            elevation_deg: if self.elevation_deg.is_finite() {
                self.elevation_deg.clamp(10.0, 85.0)
            } else {
                default_impasto_elevation_deg()
            },
            strength: if self.strength.is_finite() {
                self.strength.clamp(0.0, 3.0)
            } else {
                default_impasto_strength()
            },
            specular: if self.specular.is_finite() {
                self.specular.clamp(0.0, 2.0)
            } else {
                default_impasto_specular()
            },
        }
    }

    /// Returns `true` when relief shading is enabled and has non-negligible strength.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.enabled && self.strength > 1e-4
    }

    /// Returns the unit directional light vector `[lx, ly, lz]` in canvas space.
    #[must_use]
    pub fn light_direction(&self) -> [f32; 3] {
        let s = self.sanitized();
        let az = s.azimuth_deg.to_radians();
        let el = s.elevation_deg.to_radians();
        let cos_el = el.cos();
        let lx = az.cos() * cos_el;
        let ly = az.sin() * cos_el;
        let lz = el.sin();
        [lx, ly, lz]
    }
}
