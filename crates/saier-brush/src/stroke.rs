use serde::{Deserialize, Serialize};

use saier_scene::{f32_to_u16, u16_to_f32, SelectionMask, TileBuffer, TileCoord, TILE_SIZE};

use crate::input::{PressureCurve, StrokePoint};
use crate::rng::SplitMix64;
use crate::texture::{sample_brush_texture, BrushTextureKind, CustomBrushTexture, CustomBrushTip};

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

/// Optional author metadata for shared/marketplace presets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrushAuthor {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// Brush preset configuration evaluated purely in document space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrushPreset {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<BrushAuthor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
}

impl BrushPreset {
    /// Standard crisp ink pen preset.
    #[must_use]
    pub fn default_pen(radius: f32) -> Self {
        Self {
            id: "pen".to_owned(),
            name: "Ink Pen".to_owned(),
            icon: None,
            base_radius: radius.max(0.5),
            spacing: 0.10,
            hardness: 0.9,
            opacity: 1.0,
            pressure_size: PressureCurve {
                gamma: 1.0,
                min: 0.05,
                max: 1.0,
            },
            pressure_opacity: PressureCurve {
                gamma: 1.0,
                min: 0.65,
                max: 1.0,
            },
            texture_kind: BrushTextureKind::None,
            texture_strength: 0.0,
            texture_scale: 1.0,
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
            pressure_size: PressureCurve {
                gamma: 1.0,
                min: 0.5,
                max: 1.0,
            },
            pressure_opacity: PressureCurve {
                gamma: 1.2,
                min: 0.05,
                max: 1.0,
            },
            tip_id: "airbrush-soft".to_owned(),
            ..Self::default_pen(radius)
        }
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
            pressure_size: PressureCurve {
                gamma: 1.0,
                min: 0.35,
                max: 1.0,
            },
            pressure_opacity: PressureCurve {
                gamma: 1.1,
                min: 0.15,
                max: 0.95,
            },
            texture_kind: BrushTextureKind::PaperGrain,
            texture_strength: 0.45,
            texture_scale: 1.0,
            tip_id: "pencil-grain".to_owned(),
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
            pressure_size: PressureCurve {
                gamma: 0.9,
                min: 0.65,
                max: 1.0,
            },
            pressure_opacity: PressureCurve {
                gamma: 1.0,
                min: 0.45,
                max: 1.0,
            },
            tip_id: "marker-chisel".to_owned(),
            roundness: 0.45,
            rotation: -0.45,
            ..Self::default_pen(radius)
        }
    }

    /// Resolves a preset by identifier with fallback to a default pen.
    #[must_use]
    pub fn from_id(id: &str, radius: f32) -> Self {
        match id {
            "airbrush" | "soft" => Self::default_airbrush(radius),
            "pencil" => Self::default_pencil(radius),
            "marker" => Self::default_marker(radius),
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

/// Single brush stamp in document coordinates.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrushDab {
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
}

impl Default for BrushDab {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            radius: 4.0,
            opacity: 1.0,
            hardness: 0.9,
            color: [0.0, 0.0, 0.0, 1.0],
            texture_kind: BrushTextureKind::None,
            texture_strength: 0.0,
            texture_scale: 1.0,
            roundness: 1.0,
            rotation: 0.0,
            wet_edge: 0.0,
            dilution: 0.0,
            binary_mode: false,
        }
    }
}

/// Generates evenly spaced [`BrushDab`] stamps along a stream of [`StrokePoint`]s.
#[derive(Clone, Debug)]
pub struct DabGenerator {
    prev_prev_point: Option<StrokePoint>,
    last_point: Option<StrokePoint>,
    carry_dist: f32,
    last_angle: f32,
    rng: SplitMix64,
}

impl Default for DabGenerator {
    fn default() -> Self {
        Self {
            prev_prev_point: None,
            last_point: None,
            carry_dist: 0.0,
            last_angle: 0.0,
            rng: SplitMix64::new(default_seed()),
        }
    }
}

impl DabGenerator {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Resets stroke interpolation state.
    pub fn begin_stroke(&mut self) {
        self.begin_stroke_with_seed(default_seed());
    }

    /// Resets stroke interpolation and deterministic PRNG with an explicit seed.
    pub fn begin_stroke_with_seed(&mut self, seed: u64) {
        self.prev_prev_point = None;
        self.last_point = None;
        self.carry_dist = 0.0;
        self.last_angle = 0.0;
        self.rng = SplitMix64::new(seed);
    }

    /// Emits spaced dabs from the previous point to `point` using zero-latency
    /// tangent-guided quadratic Bézier subdivision when curving.
    pub fn add_point(
        &mut self,
        preset: &BrushPreset,
        color: [f32; 4],
        point: StrokePoint,
    ) -> Vec<BrushDab> {
        let mut dabs = Vec::new();
        let Some(prev) = self.last_point else {
            self.rng = SplitMix64::new(preset.seed);
            dabs.push(make_dab(
                preset,
                color,
                point,
                self.last_angle,
                &mut self.rng,
            ));
            self.prev_prev_point = None;
            self.last_point = Some(point);
            self.carry_dist = 0.0;
            return dabs;
        };

        let dx = point.x - prev.x;
        let dy = point.y - prev.y;
        let seg_len = dx.hypot(dy);
        if seg_len <= 1e-4 {
            return dabs;
        }

        if let Some(p0) = self.prev_prev_point {
            if seg_len > 1.5 {
                let tx_raw = 0.5 * (point.x - p0.x);
                let ty_raw = 0.5 * (point.y - p0.y);
                let t_len = tx_raw.hypot(ty_raw);
                let max_t = 0.65 * seg_len;
                let (tx, ty) = if t_len > max_t && t_len > 1e-4 {
                    let s = max_t / t_len;
                    (tx_raw * s, ty_raw * s)
                } else {
                    (tx_raw, ty_raw)
                };
                let ctrl_x = prev.x + 0.35 * tx;
                let ctrl_y = prev.y + 0.35 * ty;
                let sub_steps = ((seg_len / 3.0).ceil() as usize).clamp(1, 8);
                let eval_quad = |u: f32| -> StrokePoint {
                    let inv = 1.0 - u;
                    let a = inv * inv;
                    let b = 2.0 * inv * u;
                    let c = u * u;
                    StrokePoint {
                        x: a * prev.x + b * ctrl_x + c * point.x,
                        y: a * prev.y + b * ctrl_y + c * point.y,
                        pressure: prev.pressure + (point.pressure - prev.pressure) * u,
                        tilt_x: prev.tilt_x + (point.tilt_x - prev.tilt_x) * u,
                        tilt_y: prev.tilt_y + (point.tilt_y - prev.tilt_y) * u,
                        time_ms: prev.time_ms + (point.time_ms - prev.time_ms) * f64::from(u),
                    }
                };
                let mut sub_prev = prev;
                for s_idx in 1..=sub_steps {
                    let sub_next = if s_idx == sub_steps {
                        point
                    } else {
                        eval_quad((s_idx as f32) / (sub_steps as f32))
                    };
                    self.emit_segment_dabs(preset, color, sub_prev, sub_next, &mut dabs);
                    sub_prev = sub_next;
                }
                self.prev_prev_point = Some(prev);
                self.last_point = Some(point);
                return dabs;
            }
        }

        self.emit_segment_dabs(preset, color, prev, point, &mut dabs);
        self.prev_prev_point = Some(prev);
        self.last_point = Some(point);
        dabs
    }

    fn emit_segment_dabs(
        &mut self,
        preset: &BrushPreset,
        color: [f32; 4],
        prev: StrokePoint,
        point: StrokePoint,
        out: &mut Vec<BrushDab>,
    ) {
        let dx = point.x - prev.x;
        let dy = point.y - prev.y;
        let seg_len = dx.hypot(dy);
        if seg_len <= 1e-4 {
            return;
        }
        let stroke_angle = dy.atan2(dx);
        self.last_angle = stroke_angle;

        let avg_pressure = 0.5 * (prev.pressure + point.pressure);
        let approx_radius =
            (preset.base_radius * preset.pressure_size.evaluate(avg_pressure)).max(0.5);
        let step = (approx_radius * 2.0 * preset.spacing.clamp(0.05, 2.0)).max(0.5);

        let mut dist = step - self.carry_dist;
        while dist <= seg_len {
            let t = (dist / seg_len).clamp(0.0, 1.0);
            let interp = StrokePoint {
                x: prev.x + dx * t,
                y: prev.y + dy * t,
                pressure: prev.pressure + (point.pressure - prev.pressure) * t,
                tilt_x: prev.tilt_x + (point.tilt_x - prev.tilt_x) * t,
                tilt_y: prev.tilt_y + (point.tilt_y - prev.tilt_y) * t,
                time_ms: prev.time_ms + (point.time_ms - prev.time_ms) * f64::from(t),
            };
            out.push(make_dab(preset, color, interp, stroke_angle, &mut self.rng));
            dist += step;
        }

        self.carry_dist = seg_len - (dist - step);
    }

    /// Ends the active stroke.
    pub fn end_stroke(&mut self) {
        self.prev_prev_point = None;
        self.last_point = None;
        self.carry_dist = 0.0;
        self.last_angle = 0.0;
    }
}

fn make_dab(
    preset: &BrushPreset,
    color: [f32; 4],
    point: StrokePoint,
    stroke_angle: f32,
    rng: &mut SplitMix64,
) -> BrushDab {
    let mut radius = (preset.base_radius * preset.pressure_size.evaluate(point.pressure)).max(0.5);
    let mut opacity =
        (preset.opacity * preset.pressure_opacity.evaluate(point.pressure) * color[3])
            .clamp(0.0, 1.0);
    let mut rotation = preset.rotation
        + if preset.angle_follow {
            stroke_angle
        } else {
            0.0
        };

    if preset.size_jitter > 0.0 {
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
    if preset.scatter > 0.0 {
        let perp = stroke_angle + std::f32::consts::FRAC_PI_2;
        let offset = (rng.next_f32() * 2.0 - 1.0) * radius * preset.scatter.clamp(0.0, 4.0);
        x += perp.cos() * offset;
        y += perp.sin() * offset;
    }

    BrushDab {
        x,
        y,
        radius,
        opacity,
        hardness: preset.hardness.clamp(0.0, 1.0),
        color,
        texture_kind: preset.texture_kind,
        texture_strength: preset.texture_strength,
        texture_scale: preset.texture_scale,
        roundness: preset.roundness.clamp(0.05, 1.0),
        rotation,
        wet_edge: preset.wet_edge.clamp(0.0, 1.0),
        dilution: preset.dilution.clamp(0.0, 1.0),
        binary_mode: false,
    }
}

/// Returns the inclusive tile coordinate bounds `(min_tx, max_tx, min_ty, max_ty)` overlapping `dab`.
#[inline]
#[must_use]
pub fn touched_tile_range_for_dab(dab: &BrushDab) -> (i32, i32, i32, i32) {
    let pad = dab.radius.ceil() as i32 + 1;
    let min_px = dab.x.floor() as i32 - pad;
    let max_px = dab.x.ceil() as i32 + pad;
    let min_py = dab.y.floor() as i32 - pad;
    let max_py = dab.y.ceil() as i32 + pad;

    let min_tx = min_px.div_euclid(TILE_SIZE as i32);
    let max_tx = max_px.div_euclid(TILE_SIZE as i32);
    let min_ty = min_py.div_euclid(TILE_SIZE as i32);
    let max_ty = max_py.div_euclid(TILE_SIZE as i32);
    (min_tx, max_tx, min_ty, max_ty)
}

/// Returns every [`TileCoord`] whose bounding box overlaps `dab`.
#[must_use]
pub fn touched_tiles_for_dab(dab: &BrushDab) -> Vec<TileCoord> {
    let (min_tx, max_tx, min_ty, max_ty) = touched_tile_range_for_dab(dab);
    let cap = ((max_tx - min_tx + 1).max(0) as usize) * ((max_ty - min_ty + 1).max(0) as usize);
    let mut coords = Vec::with_capacity(cap);
    for ty in min_ty..=max_ty {
        for tx in min_tx..=max_tx {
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
    let eff_opacity = dab.opacity * (1.0 - dab.dilution.clamp(0.0, 1.0));
    if eff_opacity <= 0.0 || dab.radius <= 0.0 {
        return;
    }
    let (ox, oy) = tile_coord.pixel_origin();
    let pad = dab.radius.ceil() as i32 + 1;

    let x0 = (dab.x.floor() as i32 - pad).max(ox);
    let x1 = (dab.x.ceil() as i32 + pad).min(ox + TILE_SIZE as i32 - 1);
    let y0 = (dab.y.floor() as i32 - pad).max(oy);
    let y1 = (dab.y.ceil() as i32 + pad).min(oy + TILE_SIZE as i32 - 1);

    if x0 > x1 || y0 > y1 {
        return;
    }

    let r = dab.radius.max(0.5);
    let inv_r = 1.0 / r;
    let inv_roundness = 1.0 / dab.roundness.clamp(0.05, 1.0);
    let has_rotation = dab.rotation.abs() > 1e-4;
    let (sin_r, cos_r) = if has_rotation {
        (-dab.rotation).sin_cos()
    } else {
        (0.0, 1.0)
    };
    let inner_norm = dab.hardness.clamp(0.0, 0.99);
    let inner_norm_sq = inner_norm * inner_norm;
    let outer = 1.0 + 0.5 * inv_r;
    let outer_sq = outer * outer;
    let inv_edge = 1.0 / (outer - inner_norm).max(0.01);
    let wet_edge = dab.wet_edge.clamp(0.0, 1.0);
    let has_wet_edge = wet_edge > 0.0;
    let has_texture = custom_texture.is_some()
        || (dab.texture_kind != BrushTextureKind::None && dab.texture_strength > 1e-4);
    let col_r = dab.color[0].clamp(0.0, 1.0);
    let col_g = dab.color[1].clamp(0.0, 1.0);
    let col_b = dab.color[2].clamp(0.0, 1.0);

    let tile_stride = TILE_SIZE as usize;
    let tile_pixels = tile.as_pixels_mut();

    if !has_rotation
        && (dab.roundness - 1.0).abs() < 1e-4
        && !has_wet_edge
        && !has_texture
        && selection.is_none()
        && custom_tip.is_none()
        && !dab.binary_mode
    {
        let solid_fill = eff_opacity >= 1.0 - 1e-6 && !erase && !lock_alpha;
        let solid_px = [
            f32_to_u16(col_r),
            f32_to_u16(col_g),
            f32_to_u16(col_b),
            65535_u16,
        ];
        for doc_y in y0..=y1 {
            let ly = (doc_y - oy) as usize;
            let row = &mut tile_pixels[ly * tile_stride..(ly + 1) * tile_stride];
            let ry = ((doc_y as f32 + 0.5) - dab.y) * inv_r;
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

            let mut falloff = if let Some(tip) = custom_tip {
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
                sample_brush_texture(
                    dab.texture_kind,
                    doc_x,
                    doc_y,
                    dab.texture_scale,
                    dab.texture_strength,
                    custom_texture,
                )
            } else {
                1.0
            };
            let raw_alpha = (eff_opacity * falloff * sel_alpha * tex_mul).clamp(0.0, 1.0);
            let alpha = if dab.binary_mode {
                if raw_alpha >= 0.5 {
                    1.0
                } else {
                    0.0
                }
            } else {
                raw_alpha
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
