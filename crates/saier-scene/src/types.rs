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
}

impl Default for Affine2D {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// Working color gamut for a document.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ColorGamut {
    Srgb,
    DisplayP3,
    Rec2020,
}

/// Pixel representation and color profile of the document.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ColorProfile {
    LinearRgba16 { gamut: ColorGamut },
    SrgbRgba8,
}

impl Default for ColorProfile {
    fn default() -> Self {
        Self::LinearRgba16 {
            gamut: ColorGamut::DisplayP3,
        }
    }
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
