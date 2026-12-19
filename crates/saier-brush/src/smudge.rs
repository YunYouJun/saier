use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use saier_scene::{f32_to_u16, u16_to_f32, SelectionMask, TileBuffer, TileCoord, TILE_SIZE};

use crate::pigment::{
    mix_linear_rgb_with_pigment, mix_srgb_linear_rgb, ColorMixSpace,
    DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
};
use crate::stroke::{rasterize_dab_into_tile_with_version, BrushDab};
use crate::texture::{CustomBrushTexture, CustomBrushTip};

const fn default_blending() -> f32 {
    1.0
}

const fn default_pigment_luminance_preserve() -> f32 {
    DEFAULT_PIGMENT_LUMINANCE_PRESERVE
}

/// Configuration for sequential CPU color-bucket smudge / watercolor mixing.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SmudgeConfig {
    /// How much pigment stays in the brush bucket from the previous dab (`0.0..=1.0`).
    pub persistence: f32,
    /// Mixing strength applied to each dab (`0.0..=1.0`).
    pub strength: f32,
    /// Edge hardness (`0.0..=1.0`).
    pub hardness: f32,
    /// Optional base paint color injected alongside canvas pickup (`[r, g, b, a]`, `a=0` = pure smudge).
    pub paint_load: [f32; 4],
    /// SAI2 blending pickup weight (`0.0` = pure paint, `1.0` = full canvas pickup mixing).
    #[serde(default = "default_blending")]
    pub blending: f32,
    /// Reduce fresh pigment at light pressure (0 disables the response).
    #[serde(default)]
    pub pressure_color_load: f32,
    /// Increase canvas pickup at light pressure.
    #[serde(default)]
    pub pressure_blending: f32,
    /// Increase dilution at light pressure.
    #[serde(default)]
    pub pressure_dilution: f32,
    /// Water dilution (`0.0..=1.0`) thinning paint load and boosting canvas transparency blending.
    #[serde(default)]
    pub dilution: f32,
    /// SAI2 Keep Opacity: preserves existing alpha on painted pixels while blending chroma.
    #[serde(default)]
    pub keep_opacity: bool,
    /// Optical Kubelka-Munk pigment mixing factor (`0.0` = standard linear RGB, `1.0` = full KM).
    #[serde(default)]
    pub pigment_mix: f32,
    /// Color space used when `pigment_mix == 0.0` (`Linear` or SAI2-style `Srgb`).
    #[serde(default)]
    pub color_mix_space: ColorMixSpace,
    /// Rec.709 relative luminance preservation factor during pigment mixing (`0.0..=1.0`).
    #[serde(default = "default_pigment_luminance_preserve")]
    pub pigment_luminance_preserve: f32,
}

impl Default for SmudgeConfig {
    fn default() -> Self {
        Self {
            persistence: 0.72,
            strength: 0.85,
            hardness: 0.45,
            paint_load: [0.0, 0.0, 0.0, 0.0],
            blending: 1.0,
            pressure_color_load: 0.0,
            pressure_blending: 0.0,
            pressure_dilution: 0.0,
            dilution: 0.0,
            keep_opacity: false,
            pigment_mix: 0.0,
            color_mix_space: ColorMixSpace::Linear,
            pigment_luminance_preserve: DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
        }
    }
}

impl SmudgeConfig {
    fn pressure_enabled(&self) -> bool {
        self.pressure_color_load > 0.0
            || self.pressure_blending > 0.0
            || self.pressure_dilution > 0.0
    }

    /// Per-dab pickup, dilution and thinned paint load. Keep in sync with wet_mix.wgsl.
    #[inline]
    fn effective_mixing(&self, pressure: f32) -> (f32, f32, f32) {
        let mut blending = self.blending.clamp(0.0, 1.0);
        let mut dilution = self.dilution.clamp(0.0, 1.0);
        let mut load = self.paint_load[3].clamp(0.0, 1.0);
        if self.pressure_enabled() {
            let light = 1.0 - pressure.clamp(0.0, 1.0);
            load *= 1.0 - light * self.pressure_color_load.clamp(0.0, 1.0);
            blending += (1.0 - blending) * (light * self.pressure_blending.clamp(0.0, 1.0));
            dilution += (1.0 - dilution) * (light * self.pressure_dilution.clamp(0.0, 1.0));
        }
        (blending, dilution, load * (1.0 - dilution * 0.65))
    }
}

/// Mutable color-bucket state carried sequentially across dabs during a smudge stroke.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SmudgeState {
    pub bucket_rgba: [f32; 4],
    pub initialized: bool,
}

impl SmudgeState {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            bucket_rgba: [0.0, 0.0, 0.0, 0.0],
            initialized: false,
        }
    }
}

/// Returns the inclusive tile coordinate bounds `(min_tx, max_tx, min_ty, max_ty)` covering a disk.
#[inline]
#[must_use]
pub fn touched_tile_range_for_disk(cx: f32, cy: f32, radius: f32) -> (i32, i32, i32, i32) {
    const MAX_DISK_COORD_ABS: f64 = 1_000_000.0;
    const MAX_DISK_RADIUS: f64 = 2_048.0;
    if !cx.is_finite() || !cy.is_finite() || !radius.is_finite() || radius < 0.0 {
        return (0, -1, 0, -1);
    }
    let cx_f = f64::from(cx).clamp(-MAX_DISK_COORD_ABS, MAX_DISK_COORD_ABS);
    let cy_f = f64::from(cy).clamp(-MAX_DISK_COORD_ABS, MAX_DISK_COORD_ABS);
    let r_f = f64::from(radius).min(MAX_DISK_RADIUS);
    let pad = r_f.ceil() as i32 + 1;
    let tile_sz = TILE_SIZE as i32;
    let min_tx = (cx_f.floor() as i32 - pad).div_euclid(tile_sz);
    let max_tx = (cx_f.ceil() as i32 + pad).div_euclid(tile_sz);
    let min_ty = (cy_f.floor() as i32 - pad).div_euclid(tile_sz);
    let max_ty = (cy_f.ceil() as i32 + pad).div_euclid(tile_sz);
    (min_tx, max_tx, min_ty, max_ty)
}

/// Samples the straight-alpha average linear RGBA color inside a circular disk from `tiles`.
#[must_use]
pub fn sample_tile_disk_color(
    tiles: &HashMap<TileCoord, TileBuffer>,
    cx: f32,
    cy: f32,
    radius: f32,
) -> [f32; 4] {
    let r = radius.max(1.0);
    let r2 = r * r;
    let min_x = (cx - r).floor() as i32;
    let max_x = (cx + r).ceil() as i32;
    let min_y = (cy - r).floor() as i32;
    let max_y = (cy + r).ceil() as i32;

    let min_tx = min_x.div_euclid(TILE_SIZE as i32);
    let max_tx = max_x.div_euclid(TILE_SIZE as i32);
    let min_ty = min_y.div_euclid(TILE_SIZE as i32);
    let max_ty = max_y.div_euclid(TILE_SIZE as i32);

    let mut sum_r = 0.0_f32;
    let mut sum_g = 0.0_f32;
    let mut sum_b = 0.0_f32;
    let mut sum_a = 0.0_f32;
    let mut count = 0u32;
    let tile_stride = TILE_SIZE as usize;

    for ty in min_ty..=max_ty {
        let oy = ty * TILE_SIZE as i32;
        let y0 = min_y.max(oy);
        let y1 = max_y.min(oy + TILE_SIZE as i32 - 1);
        for tx in min_tx..=max_tx {
            let ox = tx * TILE_SIZE as i32;
            let x0 = min_x.max(ox);
            let x1 = max_x.min(ox + TILE_SIZE as i32 - 1);
            let coord = TileCoord { x: tx, y: ty };

            if let Some(tile) = tiles.get(&coord) {
                let pixels = tile.as_pixels();
                for doc_y in y0..=y1 {
                    let dy = (doc_y as f32 + 0.5) - cy;
                    let dy2 = dy * dy;
                    let ly = (doc_y - oy) as usize;
                    let row = &pixels[ly * tile_stride..(ly + 1) * tile_stride];
                    for doc_x in x0..=x1 {
                        let dx = (doc_x as f32 + 0.5) - cx;
                        if dx * dx + dy2 > r2 {
                            continue;
                        }
                        count += 1;
                        let px = row[(doc_x - ox) as usize];
                        if px[3] != 0 {
                            sum_r += u16_to_f32(px[0]);
                            sum_g += u16_to_f32(px[1]);
                            sum_b += u16_to_f32(px[2]);
                            sum_a += u16_to_f32(px[3]);
                        }
                    }
                }
            } else {
                for doc_y in y0..=y1 {
                    let dy = (doc_y as f32 + 0.5) - cy;
                    let dy2 = dy * dy;
                    for doc_x in x0..=x1 {
                        let dx = (doc_x as f32 + 0.5) - cx;
                        if dx * dx + dy2 <= r2 {
                            count += 1;
                        }
                    }
                }
            }
        }
    }

    if count == 0 || sum_a <= 1e-6 {
        return [0.0, 0.0, 0.0, 0.0];
    }

    // Unpremultiply weighted color and compute area-averaged alpha.
    let avg_a = (sum_a / (count as f32)).clamp(0.0, 1.0);
    let inv_a = 1.0 / sum_a;
    [
        (sum_r * inv_a).clamp(0.0, 1.0),
        (sum_g * inv_a).clamp(0.0, 1.0),
        (sum_b * inv_a).clamp(0.0, 1.0),
        avg_a,
    ]
}

/// Executes a single sequential smudge dab: samples underlying tiles, mixes with the
/// brush color bucket, and stamps the mixed color back into `tiles`.
pub fn apply_smudge_dab(
    tiles: &mut HashMap<TileCoord, TileBuffer>,
    state: &mut SmudgeState,
    config: &SmudgeConfig,
    x: f32,
    y: f32,
    radius: f32,
    lock_alpha: bool,
) {
    apply_smudge_dab_masked(tiles, state, config, x, y, radius, lock_alpha, None);
}

/// Executes a single sequential smudge dab clipped by an optional [`SelectionMask`].
#[allow(clippy::too_many_arguments)]
pub fn apply_smudge_dab_masked(
    tiles: &mut HashMap<TileCoord, TileBuffer>,
    state: &mut SmudgeState,
    config: &SmudgeConfig,
    x: f32,
    y: f32,
    radius: f32,
    lock_alpha: bool,
    selection: Option<&SelectionMask>,
) {
    apply_smudge_dab_with_source(
        tiles, None, state, config, x, y, radius, lock_alpha, selection,
    );
}

/// Executes a single sequential smudge dab, optionally sampling pigment from `sample_source`
/// (e.g. merged lower layers) while stamping only into `tiles`.
#[allow(clippy::too_many_arguments)]
pub fn apply_smudge_dab_with_source(
    tiles: &mut HashMap<TileCoord, TileBuffer>,
    sample_source: Option<&HashMap<TileCoord, TileBuffer>>,
    state: &mut SmudgeState,
    config: &SmudgeConfig,
    x: f32,
    y: f32,
    radius: f32,
    lock_alpha: bool,
    selection: Option<&SelectionMask>,
) {
    let dab = BrushDab {
        x,
        y,
        radius,
        opacity: config.strength.clamp(0.0, 1.0),
        hardness: config.hardness,
        color: [
            config.paint_load[0],
            config.paint_load[1],
            config.paint_load[2],
            1.0,
        ],
        ..BrushDab::default()
    };
    apply_mixing_dab(
        tiles,
        sample_source,
        state,
        config,
        &dab,
        lock_alpha,
        selection,
        None,
        None,
    );
}

/// Executes a unified SAI2-style sequential pigment-mixing dab, preserving full [`BrushDab`]
/// shape (`roundness`, `rotation`, `wet_edge`, `texture_*`), [`CustomBrushTexture`], and [`CustomBrushTip`].
#[allow(clippy::too_many_arguments)]
pub fn apply_mixing_dab(
    tiles: &mut HashMap<TileCoord, TileBuffer>,
    sample_source: Option<&HashMap<TileCoord, TileBuffer>>,
    state: &mut SmudgeState,
    config: &SmudgeConfig,
    dab: &BrushDab,
    lock_alpha: bool,
    selection: Option<&SelectionMask>,
    custom_texture: Option<&CustomBrushTexture>,
    custom_tip: Option<&CustomBrushTip>,
) {
    apply_mixing_dab_with_dual_tip(
        tiles,
        sample_source,
        state,
        config,
        dab,
        lock_alpha,
        selection,
        custom_texture,
        custom_tip,
        None,
    );
}

/// Executes a unified SAI2-style sequential pigment-mixing dab with optional primary and
/// secondary (dual-brush) [`CustomBrushTip`] masks.
#[allow(clippy::too_many_arguments)]
pub fn apply_mixing_dab_with_dual_tip(
    tiles: &mut HashMap<TileCoord, TileBuffer>,
    sample_source: Option<&HashMap<TileCoord, TileBuffer>>,
    state: &mut SmudgeState,
    config: &SmudgeConfig,
    dab: &BrushDab,
    lock_alpha: bool,
    selection: Option<&SelectionMask>,
    custom_texture: Option<&CustomBrushTexture>,
    custom_tip: Option<&CustomBrushTip>,
    dual_tip: Option<&CustomBrushTip>,
) {
    apply_mixing_dab_with_dual_tip_and_version(
        tiles,
        sample_source,
        state,
        config,
        dab,
        lock_alpha,
        selection,
        custom_texture,
        custom_tip,
        dual_tip,
        true,
    );
}

/// Executes a unified SAI2-style sequential pigment-mixing dab with explicit `stamp_v2`
/// control for deterministic historical trajectory replay.
#[allow(clippy::too_many_arguments)]
pub fn apply_mixing_dab_with_dual_tip_and_version(
    tiles: &mut HashMap<TileCoord, TileBuffer>,
    sample_source: Option<&HashMap<TileCoord, TileBuffer>>,
    state: &mut SmudgeState,
    config: &SmudgeConfig,
    dab: &BrushDab,
    lock_alpha: bool,
    selection: Option<&SelectionMask>,
    custom_texture: Option<&CustomBrushTexture>,
    custom_tip: Option<&CustomBrushTip>,
    dual_tip: Option<&CustomBrushTip>,
    stamp_v2: bool,
) {
    let Some(mixed_dab) = prepare_mixing_dab(sample_source.unwrap_or(tiles), state, config, dab)
    else {
        return;
    };
    let effective_lock_alpha = lock_alpha || config.keep_opacity;
    let (min_tx, max_tx, min_ty, max_ty) = crate::stroke::touched_tile_range_for_dab(&mixed_dab);
    for ty in min_ty..=max_ty {
        for tx in min_tx..=max_tx {
            let coord = TileCoord { x: tx, y: ty };
            let buf = tiles.entry(coord).or_default();
            rasterize_dab_into_tile_with_version(
                buf,
                coord,
                &mixed_dab,
                false,
                effective_lock_alpha,
                selection,
                custom_texture,
                custom_tip,
                dual_tip,
                stamp_v2,
            );
        }
    }
}

/// Sample and advance one wet stamp without allocating destination tiles.
/// Rasterize the result before sampling the next stamp, respecting canvas bounds.
pub fn prepare_mixing_dab(
    tiles: &HashMap<TileCoord, TileBuffer>,
    state: &mut SmudgeState,
    config: &SmudgeConfig,
    dab: &BrushDab,
) -> Option<BrushDab> {
    let sampled = sample_tile_disk_color(tiles, dab.x, dab.y, (dab.radius * 0.75).max(1.0));
    let p = config.persistence.clamp(0.0, 0.99);
    let (blending, dilution, load_alpha) = config.effective_mixing(dab.pressure);
    let load_rgb = if config.paint_load[3] > 1e-4 {
        [dab.color[0], dab.color[1], dab.color[2]]
    } else {
        [
            config.paint_load[0],
            config.paint_load[1],
            config.paint_load[2],
        ]
    };

    if !state.initialized {
        if load_alpha > 0.0 {
            let pickup_w = (1.0 - load_alpha) * blending;
            let total_w = (load_alpha + pickup_w * sampled[3]).max(1e-6);
            if config.pigment_mix <= 1e-4 {
                if config.color_mix_space == ColorMixSpace::Srgb {
                    let w_b = pickup_w * sampled[3];
                    let t = (w_b / total_w).clamp(0.0, 1.0);
                    let rgb =
                        mix_srgb_linear_rgb(load_rgb, [sampled[0], sampled[1], sampled[2]], t);
                    state.bucket_rgba = [
                        rgb[0].clamp(0.0, 1.0),
                        rgb[1].clamp(0.0, 1.0),
                        rgb[2].clamp(0.0, 1.0),
                        (load_alpha + sampled[3] * pickup_w).clamp(0.0, 1.0),
                    ];
                } else {
                    state.bucket_rgba = [
                        ((load_rgb[0] * load_alpha + sampled[0] * sampled[3] * pickup_w) / total_w)
                            .clamp(0.0, 1.0),
                        ((load_rgb[1] * load_alpha + sampled[1] * sampled[3] * pickup_w) / total_w)
                            .clamp(0.0, 1.0),
                        ((load_rgb[2] * load_alpha + sampled[2] * sampled[3] * pickup_w) / total_w)
                            .clamp(0.0, 1.0),
                        (load_alpha + sampled[3] * pickup_w).clamp(0.0, 1.0),
                    ];
                }
            } else {
                let w_b = pickup_w * sampled[3];
                let t = (w_b / total_w).clamp(0.0, 1.0);
                let rgb = mix_linear_rgb_with_pigment(
                    load_rgb,
                    [sampled[0], sampled[1], sampled[2]],
                    t,
                    config.pigment_mix,
                    config.pigment_luminance_preserve,
                );
                state.bucket_rgba = [
                    rgb[0].clamp(0.0, 1.0),
                    rgb[1].clamp(0.0, 1.0),
                    rgb[2].clamp(0.0, 1.0),
                    (load_alpha + sampled[3] * pickup_w).clamp(0.0, 1.0),
                ];
            }
        } else {
            state.bucket_rgba = sampled;
        }
        state.initialized = true;
    } else {
        // Premultiplied mix of previous bucket and current canvas sample scaled by `blending`.
        let prev = state.bucket_rgba;
        let pickup_ratio = (1.0 - p) * blending;
        let keep_ratio = 1.0 - pickup_ratio;
        if config.pigment_mix <= 1e-4 {
            let w_a = prev[3] * keep_ratio;
            let w_b = sampled[3] * pickup_ratio;
            let mix_a = w_a + w_b;
            if mix_a > 1e-6 {
                if config.color_mix_space == ColorMixSpace::Srgb {
                    let t = (w_b / mix_a).clamp(0.0, 1.0);
                    let rgb = mix_srgb_linear_rgb(
                        [prev[0], prev[1], prev[2]],
                        [sampled[0], sampled[1], sampled[2]],
                        t,
                    );
                    state.bucket_rgba = [
                        rgb[0].clamp(0.0, 1.0),
                        rgb[1].clamp(0.0, 1.0),
                        rgb[2].clamp(0.0, 1.0),
                        mix_a.clamp(0.0, 1.0),
                    ];
                } else {
                    state.bucket_rgba = [
                        ((prev[0] * w_a + sampled[0] * w_b) / mix_a).clamp(0.0, 1.0),
                        ((prev[1] * w_a + sampled[1] * w_b) / mix_a).clamp(0.0, 1.0),
                        ((prev[2] * w_a + sampled[2] * w_b) / mix_a).clamp(0.0, 1.0),
                        mix_a.clamp(0.0, 1.0),
                    ];
                }
            } else {
                state.bucket_rgba = [0.0, 0.0, 0.0, 0.0];
            }
        } else {
            let w_a = prev[3] * keep_ratio;
            let w_b = sampled[3] * pickup_ratio;
            let mix_a = w_a + w_b;
            if mix_a > 1e-6 {
                let t = (w_b / mix_a).clamp(0.0, 1.0);
                let rgb = mix_linear_rgb_with_pigment(
                    [prev[0], prev[1], prev[2]],
                    [sampled[0], sampled[1], sampled[2]],
                    t,
                    config.pigment_mix,
                    config.pigment_luminance_preserve,
                );
                state.bucket_rgba = [
                    rgb[0].clamp(0.0, 1.0),
                    rgb[1].clamp(0.0, 1.0),
                    rgb[2].clamp(0.0, 1.0),
                    mix_a.clamp(0.0, 1.0),
                ];
            } else {
                state.bucket_rgba = [0.0, 0.0, 0.0, 0.0];
            }
        }

        if load_alpha > 0.0 {
            let inject_w = (load_alpha * (1.0 - blending * 0.65)).clamp(0.05, 0.85);
            let cur = state.bucket_rgba;
            let cur_a = cur[3];
            let out_a = (cur_a * (1.0 - inject_w) + load_alpha * inject_w)
                .max(load_alpha * (1.0 - dilution * 0.5))
                .clamp(0.0, 1.0);
            let denom = (cur_a * (1.0 - inject_w) + load_alpha * inject_w).max(1e-6);
            if config.pigment_mix <= 1e-4 {
                if config.color_mix_space == ColorMixSpace::Srgb {
                    let w_b = load_alpha * inject_w;
                    let t = (w_b / denom).clamp(0.0, 1.0);
                    let rgb = mix_srgb_linear_rgb([cur[0], cur[1], cur[2]], load_rgb, t);
                    state.bucket_rgba = [
                        rgb[0].clamp(0.0, 1.0),
                        rgb[1].clamp(0.0, 1.0),
                        rgb[2].clamp(0.0, 1.0),
                        out_a,
                    ];
                } else {
                    state.bucket_rgba = [
                        ((cur[0] * cur_a * (1.0 - inject_w) + load_rgb[0] * load_alpha * inject_w)
                            / denom)
                            .clamp(0.0, 1.0),
                        ((cur[1] * cur_a * (1.0 - inject_w) + load_rgb[1] * load_alpha * inject_w)
                            / denom)
                            .clamp(0.0, 1.0),
                        ((cur[2] * cur_a * (1.0 - inject_w) + load_rgb[2] * load_alpha * inject_w)
                            / denom)
                            .clamp(0.0, 1.0),
                        out_a,
                    ];
                }
            } else {
                let w_b = load_alpha * inject_w;
                let t = (w_b / denom).clamp(0.0, 1.0);
                let rgb = mix_linear_rgb_with_pigment(
                    [cur[0], cur[1], cur[2]],
                    load_rgb,
                    t,
                    config.pigment_mix,
                    config.pigment_luminance_preserve,
                );
                state.bucket_rgba = [
                    rgb[0].clamp(0.0, 1.0),
                    rgb[1].clamp(0.0, 1.0),
                    rgb[2].clamp(0.0, 1.0),
                    out_a,
                ];
            }
        }
    }

    if state.bucket_rgba[3] <= 1e-4 {
        return None;
    }

    let mut mixed_dab = *dab;
    // A pressure-driven taper must reach transparent, including at pen-up.
    let floor = if config.pressure_enabled() { 0.0 } else { 0.01 };
    mixed_dab.opacity =
        (state.bucket_rgba[3] * config.strength.clamp(0.0, 1.0) * dab.opacity.max(floor))
            .clamp(0.0, 1.0);
    // Avoid compounding dab.opacity twice when caller sets dab.opacity == config.strength
    if config.paint_load[3] <= 0.0 {
        let eff_strength = dab
            .opacity
            .clamp(0.0, 1.0)
            .min(config.strength.clamp(0.0, 1.0));
        mixed_dab.opacity = (state.bucket_rgba[3] * eff_strength).clamp(0.0, 1.0);
    }
    mixed_dab.color = [
        state.bucket_rgba[0],
        state.bucket_rgba[1],
        state.bucket_rgba[2],
        1.0,
    ];
    // Dilution is already folded into bucket load; keep dab.dilution at 0 so rasterizer doesn't double-dilute.
    mixed_dab.dilution = 0.0;
    mixed_dab.pigment_mix = config.pigment_mix.clamp(0.0, 1.0);
    mixed_dab.color_mix_space = config.color_mix_space;
    mixed_dab.pigment_luminance_preserve = config.pigment_luminance_preserve.clamp(0.0, 1.0);

    Some(mixed_dab)
}

/// Applies an in-place local softening blur inside a circular dab without dragging pigment.
#[allow(clippy::too_many_arguments)]
pub fn apply_blur_dab(
    tiles: &mut HashMap<TileCoord, TileBuffer>,
    cx: f32,
    cy: f32,
    radius: f32,
    strength: f32,
    hardness: f32,
    lock_alpha: bool,
    selection: Option<&SelectionMask>,
) {
    let r = radius.clamp(1.0, 256.0);
    let str_clamped = strength.clamp(0.0, 1.0);
    if str_clamped <= 1e-4 {
        return;
    }

    let x0 = (cx - r).floor() as i32;
    let y0 = (cy - r).floor() as i32;
    let x1 = (cx + r).ceil() as i32;
    let y1 = (cy + r).ceil() as i32;
    if x1 < x0 || y1 < y0 {
        return;
    }
    let w = (x1 - x0 + 1) as usize;
    let h = (y1 - y0 + 1) as usize;

    // Sample 1px padded region so border pixels have valid neighbors.
    let sx0 = x0 - 1;
    let sy0 = y0 - 1;
    let sw = w + 2;
    let sh = h + 2;
    let mut src = vec![[0.0_f32; 4]; sw * sh];
    for py in 0..sh {
        let doc_y = sy0 + py as i32;
        for px in 0..sw {
            let doc_x = sx0 + px as i32;
            let coord = TileCoord::from_pixel(doc_x, doc_y);
            if let Some(tile) = tiles.get(&coord) {
                let (ox, oy) = coord.pixel_origin();
                let raw = tile.get_pixel((doc_x - ox) as u32, (doc_y - oy) as u32);
                src[py * sw + px] = [
                    u16_to_f32(raw[0]),
                    u16_to_f32(raw[1]),
                    u16_to_f32(raw[2]),
                    u16_to_f32(raw[3]),
                ];
            }
        }
    }

    let inner = hardness.clamp(0.0, 0.99);
    let inv_edge = 1.0 / (1.0 - inner).max(0.01);
    const K: [[f32; 3]; 3] = [
        [1.0 / 16.0, 2.0 / 16.0, 1.0 / 16.0],
        [2.0 / 16.0, 4.0 / 16.0, 2.0 / 16.0],
        [1.0 / 16.0, 2.0 / 16.0, 1.0 / 16.0],
    ];

    for ly in 0..h {
        let doc_y = y0 + ly as i32;
        let dy = (doc_y as f32 + 0.5) - cy;
        for lx in 0..w {
            let doc_x = x0 + lx as i32;
            let dx = (doc_x as f32 + 0.5) - cx;
            let norm = dx.hypot(dy) / r;
            if norm > 1.0 {
                continue;
            }
            let sel_alpha = match selection {
                Some(m) => m.alpha_at(doc_x, doc_y),
                None => 1.0,
            };
            if sel_alpha <= 0.0 {
                continue;
            }
            let falloff = if norm <= inner {
                1.0
            } else {
                let t = ((norm - inner) * inv_edge).clamp(0.0, 1.0);
                1.0 - t * t * (3.0 - 2.0 * t)
            };
            let blend = (str_clamped * falloff * sel_alpha).clamp(0.0, 1.0);
            if blend <= 1e-4 {
                continue;
            }

            let sx = lx + 1;
            let sy = ly + 1;
            let orig = src[sy * sw + sx];
            if lock_alpha && orig[3] <= 1e-5 {
                continue;
            }
            let mut acc = [0.0_f32; 4];
            for (ky, row_k) in K.iter().enumerate() {
                for (kx, &kw) in row_k.iter().enumerate() {
                    let p = src[(sy + ky - 1) * sw + (sx + kx - 1)];
                    acc[0] += p[0] * kw;
                    acc[1] += p[1] * kw;
                    acc[2] += p[2] * kw;
                    acc[3] += p[3] * kw;
                }
            }

            let coord = TileCoord::from_pixel(doc_x, doc_y);
            let (ox, oy) = coord.pixel_origin();
            let tile = tiles.entry(coord).or_default();
            if lock_alpha {
                // Blend straight color while preserving original premul alpha.
                let orig_a = orig[3].clamp(1e-6, 1.0);
                let orig_s = [orig[0] / orig_a, orig[1] / orig_a, orig[2] / orig_a];
                let acc_a = acc[3];
                let blur_s = if acc_a > 1e-5 {
                    [acc[0] / acc_a, acc[1] / acc_a, acc[2] / acc_a]
                } else {
                    orig_s
                };
                let out_s = [
                    (orig_s[0] * (1.0 - blend) + blur_s[0] * blend).clamp(0.0, 1.0),
                    (orig_s[1] * (1.0 - blend) + blur_s[1] * blend).clamp(0.0, 1.0),
                    (orig_s[2] * (1.0 - blend) + blur_s[2] * blend).clamp(0.0, 1.0),
                ];
                tile.set_pixel(
                    (doc_x - ox) as u32,
                    (doc_y - oy) as u32,
                    [
                        f32_to_u16(out_s[0] * orig_a),
                        f32_to_u16(out_s[1] * orig_a),
                        f32_to_u16(out_s[2] * orig_a),
                        f32_to_u16(orig_a),
                    ],
                );
            } else {
                let out_px = [
                    f32_to_u16((orig[0] * (1.0 - blend) + acc[0] * blend).clamp(0.0, 1.0)),
                    f32_to_u16((orig[1] * (1.0 - blend) + acc[1] * blend).clamp(0.0, 1.0)),
                    f32_to_u16((orig[2] * (1.0 - blend) + acc[2] * blend).clamp(0.0, 1.0)),
                    f32_to_u16((orig[3] * (1.0 - blend) + acc[3] * blend).clamp(0.0, 1.0)),
                ];
                tile.set_pixel((doc_x - ox) as u32, (doc_y - oy) as u32, out_px);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressure_mixing_preserves_full_pressure_and_disabled_response() {
        let base = SmudgeConfig {
            blending: 0.4,
            dilution: 0.2,
            paint_load: [0.9, 0.1, 0.2, 0.8],
            ..SmudgeConfig::default()
        };
        let dynamic = SmudgeConfig {
            pressure_color_load: 1.0,
            pressure_blending: 0.75,
            pressure_dilution: 0.5,
            ..base
        };
        let full = base.effective_mixing(1.0);
        assert_eq!(full, base.effective_mixing(0.0));
        assert_eq!(full, dynamic.effective_mixing(1.0));
        for (pressure, pickup, water, load) in [(0.0, 0.85, 0.6, 0.0), (0.5, 0.625, 0.4, 0.4)] {
            let (b, d, a) = dynamic.effective_mixing(pressure);
            assert!((b - pickup).abs() < 1e-6 && (d - water).abs() < 1e-6);
            assert!((a - load * (1.0 - water * 0.65)).abs() < 1e-6);
        }
        let tiny = SmudgeConfig {
            pressure_blending: 1e-5,
            ..base
        };
        assert!(tiny.effective_mixing(0.0).0 > full.0);
    }
}
