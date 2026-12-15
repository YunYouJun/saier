use serde::{Deserialize, Serialize};

/// Built-in procedural paper & brush textures evaluated deterministically in document space.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BrushTextureKind {
    #[default]
    None,
    PaperGrain,
    WatercolorColdPress,
    CanvasWeave,
    CharcoalGrain,
}

impl BrushTextureKind {
    pub const ALL: [Self; 5] = [
        Self::None,
        Self::PaperGrain,
        Self::WatercolorColdPress,
        Self::CanvasWeave,
        Self::CharcoalGrain,
    ];

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "none" => Some(Self::None),
            "paper_grain" => Some(Self::PaperGrain),
            "watercolor_cold_press" => Some(Self::WatercolorColdPress),
            "canvas_weave" => Some(Self::CanvasWeave),
            "charcoal_grain" => Some(Self::CharcoalGrain),
            _ => Option::None,
        }
    }

    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::PaperGrain => "paper_grain",
            Self::WatercolorColdPress => "watercolor_cold_press",
            Self::CanvasWeave => "canvas_weave",
            Self::CharcoalGrain => "charcoal_grain",
        }
    }

    #[must_use]
    pub const fn label_zh(self) -> &'static str {
        match self {
            Self::None => "无纹理",
            Self::PaperGrain => "素描纸纹",
            Self::WatercolorColdPress => "冷压水彩纸",
            Self::CanvasWeave => "油画布纹",
            Self::CharcoalGrain => "木炭粗粒",
        }
    }

    #[must_use]
    pub const fn label_en(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::PaperGrain => "Paper Grain",
            Self::WatercolorColdPress => "Cold Press",
            Self::CanvasWeave => "Canvas Weave",
            Self::CharcoalGrain => "Charcoal",
        }
    }

    #[must_use]
    pub fn from_id(id: &str) -> Self {
        match id {
            "paper_grain" => Self::PaperGrain,
            "watercolor_cold_press" => Self::WatercolorColdPress,
            "canvas_weave" => Self::CanvasWeave,
            "charcoal_grain" => Self::CharcoalGrain,
            _ => Self::None,
        }
    }
}

/// Custom user-supplied grayscale bitmap brush tip (`0` = transparent, `255` = opaque).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomBrushTip {
    pub id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub alpha: Vec<u8>,
}

impl CustomBrushTip {
    /// Creates a normalized grayscale tip from `width * height` coverage bytes (max 512x512).
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        width: u32,
        height: u32,
        alpha: Vec<u8>,
    ) -> Option<Self> {
        let expected = (width as usize).saturating_mul(height as usize);
        if width == 0 || height == 0 || width > 512 || height > 512 || alpha.len() != expected {
            return None;
        }
        Some(Self {
            id: id.into(),
            name: name.into(),
            width,
            height,
            alpha,
        })
    }

    /// Bilinearly samples tip alpha in normalized tip coordinates `rx, ry in [-1.0..=1.0]`.
    #[inline]
    #[must_use]
    pub fn sample_normalized(&self, rx: f32, ry: f32) -> f32 {
        const INV_255: f32 = 1.0 / 255.0;
        if !(-1.0..=1.0).contains(&rx) || !(-1.0..=1.0).contains(&ry) {
            return 0.0;
        }
        let w = self.width as usize;
        let h = self.height as usize;
        if w == 0 || h == 0 || self.alpha.len() < w * h {
            return 0.0;
        }
        let u = ((rx + 1.0) * 0.5) * (w.saturating_sub(1) as f32);
        let v = ((ry + 1.0) * 0.5) * (h.saturating_sub(1) as f32);
        let x0 = (u.floor() as isize).clamp(0, (w - 1) as isize) as usize;
        let y0 = (v.floor() as isize).clamp(0, (h - 1) as isize) as usize;
        let x1 = (x0 + 1).min(w - 1);
        let y1 = (y0 + 1).min(h - 1);
        let fx = (u - x0 as f32).clamp(0.0, 1.0);
        let fy = (v - y0 as f32).clamp(0.0, 1.0);

        let a00 = f32::from(self.alpha[y0 * w + x0]) * INV_255;
        let a10 = f32::from(self.alpha[y0 * w + x1]) * INV_255;
        let a01 = f32::from(self.alpha[y1 * w + x0]) * INV_255;
        let a11 = f32::from(self.alpha[y1 * w + x1]) * INV_255;
        let top = a00 + (a10 - a00) * fx;
        let bot = a01 + (a11 - a01) * fx;
        (top + (bot - top) * fy).clamp(0.0, 1.0)
    }

    /// Seamless wrap-around bilinear sample at normalized UV coordinates `(u, v)`.
    #[inline]
    #[must_use]
    pub fn sample_uv_wrapped(&self, u: f32, v: f32) -> f32 {
        const INV_255: f32 = 1.0 / 255.0;
        let w = self.width as usize;
        let h = self.height as usize;
        if w == 0 || h == 0 || self.alpha.len() < w * h {
            return 0.0;
        }
        if w == 1 && h == 1 {
            return f32::from(self.alpha[0]) * INV_255;
        }
        let fu = u.rem_euclid(1.0) * (w as f32) - 0.5;
        let fv = v.rem_euclid(1.0) * (h as f32) - 0.5;
        let ix0 = fu.floor() as isize;
        let iy0 = fv.floor() as isize;
        let fx = (fu - ix0 as f32).clamp(0.0, 1.0);
        let fy = (fv - iy0 as f32).clamp(0.0, 1.0);
        let x0 = ix0.rem_euclid(w as isize) as usize;
        let y0 = iy0.rem_euclid(h as isize) as usize;
        let x1 = (x0 + 1) % w;
        let y1 = (y0 + 1) % h;

        let a00 = f32::from(self.alpha[y0 * w + x0]) * INV_255;
        let a10 = f32::from(self.alpha[y0 * w + x1]) * INV_255;
        let a01 = f32::from(self.alpha[y1 * w + x0]) * INV_255;
        let a11 = f32::from(self.alpha[y1 * w + x1]) * INV_255;
        let top = a00 + (a10 - a00) * fx;
        let bot = a01 + (a11 - a01) * fx;
        (top + (bot - top) * fy).clamp(0.0, 1.0)
    }

    /// Evaluates this tip as a tiled dual-brush mask in the primary dab's local coordinates `(lx, ly)`.
    /// `radius` is the primary dab radius (> 0), `scale` in `[0.1, 4.0]`, `rotation` in radians,
    /// `offset` is normalized `[0, 1]` UV phase jitter computed deterministically per dab.
    #[inline]
    #[must_use]
    pub fn sample_dual_tiled(
        &self,
        lx: f32,
        ly: f32,
        radius: f32,
        scale: f32,
        rotation: f32,
        offset: [f32; 2],
    ) -> f32 {
        let period = (2.0 * radius * scale.clamp(0.1, 4.0)).max(1.0);
        let (sin_r, cos_r) = rotation.sin_cos();
        let rx = lx * cos_r + ly * sin_r;
        let ry = -lx * sin_r + ly * cos_r;
        let u = (rx / period + 0.5 + offset[0]).rem_euclid(1.0);
        let v = (ry / period + 0.5 + offset[1]).rem_euclid(1.0);
        self.sample_uv_wrapped(u, v)
    }

    /// Generates a deterministic 64x64 clustered multi-fiber circular bristle brush tip.
    #[must_use]
    pub fn builtin_bristle() -> Self {
        const SIZE: u32 = 64;
        let mut alpha = vec![0u8; (SIZE * SIZE) as usize];
        // Deterministic multi-filament cluster centers + radii in normalized [-1, 1] space
        let mut filaments: Vec<(f32, f32, f32, f32)> = Vec::with_capacity(28);
        for i in 0..28u32 {
            let angle = (i as f32) * 2.399_963_2; // golden angle
            let radial = ((i as f32 + 0.5) / 28.0).sqrt() * 0.72;
            let cx = angle.cos() * radial;
            let cy = angle.sin() * radial;
            let h = hash_grid(i as i32, 71, 901);
            let r = 0.14 + 0.12 * h;
            let w = 0.65 + 0.35 * hash_grid(i as i32, 113, 907);
            filaments.push((cx, cy, r, w));
        }

        let denom = (SIZE - 1) as f32;
        for py in 0..SIZE {
            let ny = (py as f32 / denom) * 2.0 - 1.0;
            for px in 0..SIZE {
                let nx = (px as f32 / denom) * 2.0 - 1.0;
                let dist_center = nx.hypot(ny);
                if dist_center > 1.0 {
                    continue;
                }
                let mut cov = 0.0_f32;
                for &(cx, cy, fr, fw) in &filaments {
                    let d = (nx - cx).hypot(ny - cy) / fr;
                    if d < 1.0 {
                        let t = d * d;
                        let dot = (1.0 - t) * fw;
                        cov = cov.max(dot);
                    }
                }
                // Soft outer envelope so outer fibers taper organically
                let env = (1.0 - ((dist_center - 0.75) / 0.25).clamp(0.0, 1.0)).clamp(0.0, 1.0);
                let val = (cov * env * 255.0).round().clamp(0.0, 255.0) as u8;
                alpha[(py * SIZE + px) as usize] = val;
            }
        }
        Self {
            id: "bristle".to_owned(),
            name: "Bristle".to_owned(),
            width: SIZE,
            height: SIZE,
            alpha,
        }
    }

    /// Generates a deterministic 64x64 wide flat multi-filament bristle rake tip.
    #[must_use]
    pub fn builtin_flat_bristle() -> Self {
        const SIZE: u32 = 64;
        let mut alpha = vec![0u8; (SIZE * SIZE) as usize];
        let denom = (SIZE - 1) as f32;
        for py in 0..SIZE {
            let ny = (py as f32 / denom) * 2.0 - 1.0;
            // Flat brush shape: narrower along Y, wide along X
            let y_env = (1.0 - (ny.abs() / 0.58).powi(4)).clamp(0.0, 1.0);
            if y_env <= 1e-4 {
                continue;
            }
            for px in 0..SIZE {
                let nx = (px as f32 / denom) * 2.0 - 1.0;
                let x_env = (1.0 - (nx.abs() / 0.94).powi(6)).clamp(0.0, 1.0);
                if x_env <= 1e-4 {
                    continue;
                }
                // Multi-tooth comb striations along X + fine fiber variation along Y
                let comb = ((nx * 14.0 * std::f32::consts::PI).cos() * 0.5 + 0.5).powf(0.75);
                let tooth_var = 0.55 + 0.45 * value_noise(nx * 9.0, ny * 2.5, 613);
                let cov = y_env * x_env * (0.28 + 0.72 * comb * tooth_var);
                alpha[(py * SIZE + px) as usize] = (cov * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
        Self {
            id: "flat_bristle".to_owned(),
            name: "Flat Bristle".to_owned(),
            width: SIZE,
            height: SIZE,
            alpha,
        }
    }

    /// Generates a deterministic 64x64 organic multi-scale speckle / foliage cluster mask.
    #[must_use]
    pub fn builtin_speckle() -> Self {
        const SIZE: u32 = 64;
        let mut alpha = vec![0u8; (SIZE * SIZE) as usize];
        let mut clusters: Vec<(f32, f32, f32, f32)> = Vec::with_capacity(42);
        for i in 0..42u32 {
            let angle = (i as f32) * 2.399_963_2 + 0.37 * hash_grid(i as i32, 19, 1301);
            let radial = ((i as f32 + 0.35) / 42.0).sqrt() * 0.86;
            let cx = angle.cos() * radial;
            let cy = angle.sin() * radial;
            let r = 0.08 + 0.14 * hash_grid(i as i32, 43, 1307);
            let w = 0.55 + 0.45 * hash_grid(i as i32, 89, 1319);
            clusters.push((cx, cy, r, w));
        }

        let denom = (SIZE - 1) as f32;
        for py in 0..SIZE {
            let ny = (py as f32 / denom) * 2.0 - 1.0;
            for px in 0..SIZE {
                let nx = (px as f32 / denom) * 2.0 - 1.0;
                let mut cov = 0.0_f32;
                for &(cx, cy, cr, cw) in &clusters {
                    let dx = nx - cx;
                    let dy = ny - cy;
                    // Organic lobe distortion via deterministic value noise
                    let warp =
                        0.80 + 0.40 * value_noise(nx * 6.0 + cx * 3.0, ny * 6.0 + cy * 3.0, 1327);
                    let d = dx.hypot(dy) / (cr * warp);
                    if d < 1.0 {
                        let t = d * d;
                        let dot = (1.0 - t * t) * cw;
                        cov = cov.max(dot);
                    }
                }
                // Fine micro-spatter dots
                let micro = hash_grid(px as i32, py as i32, 1361);
                if micro > 0.90 {
                    cov = cov.max((micro - 0.90) * 6.5);
                }
                let val = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
                alpha[(py * SIZE + px) as usize] = val;
            }
        }
        Self {
            id: "speckle".to_owned(),
            name: "Speckle".to_owned(),
            width: SIZE,
            height: SIZE,
            alpha,
        }
    }

    /// Generates a deterministic 64x64 rough dry-media chalk/charcoal grain tip mask.
    #[must_use]
    pub fn builtin_charcoal_rough() -> Self {
        const SIZE: u32 = 64;
        let mut alpha = vec![0u8; (SIZE * SIZE) as usize];
        let denom = (SIZE - 1) as f32;
        for py in 0..SIZE {
            let ny = (py as f32 / denom) * 2.0 - 1.0;
            for px in 0..SIZE {
                let nx = (px as f32 / denom) * 2.0 - 1.0;
                let n0 = value_noise(nx * 4.5, ny * 4.5, 1409);
                let n1 = value_noise(nx * 11.0, ny * 11.0, 1423);
                let stipple = hash_grid(px as i32, py as i32, 1433);
                let ridge = n0 * 0.50 + n1 * 0.30 + stipple * 0.20;
                // High-contrast dry-media tooth with sharp crevices
                let grain = ((ridge - 0.28) * 1.85).clamp(0.0, 1.0);
                let dist = nx.hypot(ny);
                let env = (1.0 - ((dist - 0.78) / 0.28).clamp(0.0, 1.0)).clamp(0.0, 1.0);
                let val = ((grain * (0.35 + 0.65 * env)) * 255.0)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                alpha[(py * SIZE + px) as usize] = val;
            }
        }
        Self {
            id: "charcoal_rough".to_owned(),
            name: "Charcoal Rough".to_owned(),
            width: SIZE,
            height: SIZE,
            alpha,
        }
    }

    /// Resolves a cached reference to a built-in procedural brush tip
    /// (`"bristle"`, `"flat_bristle"`, `"speckle"`, or `"charcoal_rough"`).
    #[must_use]
    pub fn builtin_by_id_cached(id: &str) -> Option<&'static Self> {
        static BRISTLE: std::sync::OnceLock<CustomBrushTip> = std::sync::OnceLock::new();
        static FLAT_BRISTLE: std::sync::OnceLock<CustomBrushTip> = std::sync::OnceLock::new();
        static SPECKLE: std::sync::OnceLock<CustomBrushTip> = std::sync::OnceLock::new();
        static CHARCOAL_ROUGH: std::sync::OnceLock<CustomBrushTip> = std::sync::OnceLock::new();
        match id {
            "bristle" => Some(BRISTLE.get_or_init(Self::builtin_bristle)),
            "flat_bristle" | "flat-bristle" => {
                Some(FLAT_BRISTLE.get_or_init(Self::builtin_flat_bristle))
            }
            "speckle" | "speckle-scatter" => Some(SPECKLE.get_or_init(Self::builtin_speckle)),
            "charcoal_rough" | "chalk-grain" | "chalk_grain" => {
                Some(CHARCOAL_ROUGH.get_or_init(Self::builtin_charcoal_rough))
            }
            _ => None,
        }
    }

    /// Resolves a built-in procedural brush tip (`"bristle"` or `"flat_bristle"`).
    #[must_use]
    pub fn builtin_by_id(id: &str) -> Option<Self> {
        Self::builtin_by_id_cached(id).cloned()
    }
}

/// Custom user-supplied grayscale tileable brush texture (`0` = valley, `255` = peak ink pickup).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomBrushTexture {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub alpha: Vec<u8>,
}

impl CustomBrushTexture {
    /// Creates a normalized grayscale texture from `width * height` coverage bytes.
    #[must_use]
    pub fn new(name: impl Into<String>, width: u32, height: u32, alpha: Vec<u8>) -> Option<Self> {
        let expected = (width as usize).saturating_mul(height as usize);
        if width == 0 || height == 0 || alpha.len() != expected {
            return None;
        }
        Some(Self {
            name: name.into(),
            width,
            height,
            alpha,
        })
    }

    /// Samples the tiled texture deterministically at integer document pixel `(doc_x, doc_y)`.
    #[inline]
    #[must_use]
    pub fn sample_tiled(&self, doc_x: i32, doc_y: i32, scale: f32) -> f32 {
        let s = scale.clamp(0.1, 16.0);
        let sx = ((doc_x as f32) / s).floor() as i32;
        let sy = ((doc_y as f32) / s).floor() as i32;
        let tx = sx.rem_euclid(self.width as i32) as usize;
        let ty = sy.rem_euclid(self.height as i32) as usize;
        let idx = ty * (self.width as usize) + tx;
        f32::from(self.alpha[idx]) * (1.0 / 255.0)
    }
}

/// Deterministic document-space brush/paper texture multiplier in `[0.0..=1.0]`.
#[inline]
#[must_use]
pub fn sample_brush_texture(
    kind: BrushTextureKind,
    doc_x: i32,
    doc_y: i32,
    scale: f32,
    strength: f32,
    custom: Option<&CustomBrushTexture>,
) -> f32 {
    let strength = strength.clamp(0.0, 1.0);
    if strength <= 1e-4 {
        return 1.0;
    }

    let raw_grain = if let Some(tex) = custom {
        tex.sample_tiled(doc_x, doc_y, scale)
    } else {
        match kind {
            BrushTextureKind::None => return 1.0,
            BrushTextureKind::PaperGrain => {
                let s = scale.clamp(0.25, 8.0);
                let px = (doc_x as f32) / s;
                let py = (doc_y as f32) / s;
                let n0 = value_noise(px * 0.38, py * 0.38, 17);
                let n1 = value_noise(px * 0.92, py * 0.92, 53);
                (n0 * 0.55 + n1 * 0.45).clamp(0.05, 1.0)
            }
            BrushTextureKind::WatercolorColdPress => {
                let s = scale.clamp(0.25, 8.0);
                let px = (doc_x as f32) / s;
                let py = (doc_y as f32) / s;
                let n0 = value_noise(px * 0.16, py * 0.16, 101);
                let n1 = value_noise(px * 0.48, py * 0.48, 211);
                ((n0 * 0.65 + n1 * 0.35 - 0.18) * 1.25).clamp(0.08, 1.0)
            }
            BrushTextureKind::CanvasWeave => {
                let s = scale.clamp(0.25, 8.0);
                let px = (doc_x as f32) / s;
                let py = (doc_y as f32) / s;
                let warp = (px * 0.85).sin() * 0.5 + 0.5;
                let weft = (py * 0.85).sin() * 0.5 + 0.5;
                let weave = warp * 0.5 + weft * 0.5;
                let micro = value_noise(px * 0.6, py * 0.6, 307);
                (weave * 0.72 + micro * 0.28).clamp(0.08, 1.0)
            }
            BrushTextureKind::CharcoalGrain => {
                let s = scale.clamp(0.25, 8.0);
                let px = (doc_x as f32) / s;
                let py = (doc_y as f32) / s;
                let n0 = value_noise(px * 0.24, py * 0.24, 409);
                let n1 = hash_grid(px.floor() as i32, py.floor() as i32, 503);
                let stipple = (n0 * 0.55 + n1 * 0.45 - 0.25) * 1.65;
                stipple.clamp(0.0, 1.0)
            }
        }
    };

    (1.0 - strength * (1.0 - raw_grain)).clamp(0.0, 1.0)
}

#[inline]
fn hash_grid(ix: i32, iy: i32, seed: u32) -> f32 {
    let mut h = (ix as u32).wrapping_mul(0x27d4_eb2d)
        ^ (iy as u32).wrapping_mul(0x1656_67b1)
        ^ seed.wrapping_mul(0x9e37_79b9);
    h ^= h >> 15;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    (h & 0x00ff_ffff) as f32 / 16_777_215.0
}

#[inline]
fn value_noise(x: f32, y: f32, seed: u32) -> f32 {
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);

    let v00 = hash_grid(x0, y0, seed);
    let v10 = hash_grid(x0 + 1, y0, seed);
    let v01 = hash_grid(x0, y0 + 1, seed);
    let v11 = hash_grid(x0 + 1, y0 + 1, seed);

    let top = v00 + (v10 - v00) * ux;
    let bot = v01 + (v11 - v01) * ux;
    top + (bot - top) * uy
}

/// Computes deterministic 16-char lowercase hex FNV-1a 64-bit digest for asset IDs.
#[must_use]
pub fn fnv1a_64_hex(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Deterministically box-downsamples a `width x height` 8-bit grayscale mask so both
/// dimensions fit within `max_dim.clamp(16, 512)`.
#[must_use]
pub fn normalize_grayscale_dimensions(
    width: u32,
    height: u32,
    pixels: &[u8],
    max_dim: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    let expected = (width as usize).checked_mul(height as usize)?;
    if width == 0 || height == 0 || pixels.len() < expected {
        return None;
    }
    let limit = max_dim.clamp(16, 512);
    if width <= limit && height <= limit {
        return Some((width, height, pixels[..expected].to_vec()));
    }
    let scale = (limit as f32) / (width.max(height) as f32);
    let dst_w = ((width as f32 * scale).round() as u32).clamp(1, limit);
    let dst_h = ((height as f32 * scale).round() as u32).clamp(1, limit);
    let mut out = vec![0u8; (dst_w as usize) * (dst_h as usize)];
    let src_w = width as usize;
    let src_h = height as usize;
    for dy in 0..dst_h {
        let sy0 = ((dy as u64 * src_h as u64) / dst_h as u64) as usize;
        let sy1 = ((((dy + 1) as u64 * src_h as u64).div_ceil(dst_h as u64)) as usize)
            .max(sy0 + 1)
            .min(src_h);
        for dx in 0..dst_w {
            let sx0 = ((dx as u64 * src_w as u64) / dst_w as u64) as usize;
            let sx1 = ((((dx + 1) as u64 * src_w as u64).div_ceil(dst_w as u64)) as usize)
                .max(sx0 + 1)
                .min(src_w);
            let mut sum = 0u64;
            let mut count = 0u64;
            for sy in sy0..sy1 {
                let row = sy * src_w;
                for sx in sx0..sx1 {
                    sum += u64::from(pixels[row + sx]);
                    count += 1;
                }
            }
            out[(dy as usize) * (dst_w as usize) + (dx as usize)] =
                ((sum + count / 2) / count.max(1)).min(255) as u8;
        }
    }
    Some((dst_w, dst_h, out))
}
