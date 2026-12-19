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

#[inline]
fn disk_chord_bounds(cx: f32, r2: f32, dy2: f32, x0: i32, x1: i32) -> Option<(i32, i32)> {
    let rem = r2 - dy2;
    if rem < 0.0 {
        return None;
    }
    let span = rem.sqrt();
    let mut sx = ((cx - 0.5 - span).ceil() as i32).clamp(x0, x1 + 1);
    let mut ex = ((cx - 0.5 + span).floor() as i32).clamp(x0 - 1, x1);
    while sx > x0 {
        let dx = ((sx - 1) as f32 + 0.5) - cx;
        if dx * dx + dy2 <= r2 {
            sx -= 1;
        } else {
            break;
        }
    }
    while sx <= ex {
        let dx = (sx as f32 + 0.5) - cx;
        if dx * dx + dy2 <= r2 {
            break;
        }
        sx += 1;
    }
    while ex < x1 {
        let dx = ((ex + 1) as f32 + 0.5) - cx;
        if dx * dx + dy2 <= r2 {
            ex += 1;
        } else {
            break;
        }
    }
    while ex >= sx {
        let dx = (ex as f32 + 0.5) - cx;
        if dx * dx + dy2 <= r2 {
            break;
        }
        ex -= 1;
    }
    (sx <= ex).then_some((sx, ex))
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
                    let Some((sx, ex)) = disk_chord_bounds(cx, r2, dy * dy, x0, x1) else {
                        continue;
                    };
                    count += (ex - sx + 1) as u32;
                    let ly = (doc_y - oy) as usize;
                    let row = &pixels[ly * tile_stride..(ly + 1) * tile_stride];
                    for &px in &row[(sx - ox) as usize..=(ex - ox) as usize] {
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
                    if let Some((sx, ex)) = disk_chord_bounds(cx, r2, dy * dy, x0, x1) {
                        count += (ex - sx + 1) as u32;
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
    let tile_count = ((i64::from(max_tx) - i64::from(min_tx) + 1).max(0) as usize)
        .saturating_mul((i64::from(max_ty) - i64::from(min_ty) + 1).max(0) as usize);
    let threads = if mixed_dab.radius >= 64.0 && tile_count >= 2 {
        std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(8)
            .min(tile_count)
    } else {
        1
    };
    if threads > 1 {
        let mut extracted: Vec<(TileCoord, TileBuffer)> = Vec::with_capacity(tile_count);
        for ty in min_ty..=max_ty {
            for tx in min_tx..=max_tx {
                let coord = TileCoord { x: tx, y: ty };
                let buf = tiles.remove(&coord).unwrap_or_default();
                extracted.push((coord, buf));
            }
        }
        let chunk_len = extracted.len().div_ceil(threads);
        std::thread::scope(|s| {
            for chunk in extracted.chunks_mut(chunk_len) {
                s.spawn(move || {
                    for (coord, buf) in chunk {
                        rasterize_dab_into_tile_with_version(
                            buf,
                            *coord,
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
                });
            }
        });
        for (coord, buf) in extracted {
            tiles.insert(coord, buf);
        }
    } else {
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

    // Sample 1px padded region tile-by-tile so border pixels have valid neighbors.
    let sx0 = x0 - 1;
    let sy0 = y0 - 1;
    let sx1 = x1 + 1;
    let sy1 = y1 + 1;
    let sw = w + 2;
    let sh = h + 2;
    let mut src = vec![[0.0_f32; 4]; sw * sh];
    let tile_stride = TILE_SIZE as usize;
    let s_tx0 = sx0.div_euclid(TILE_SIZE as i32);
    let s_tx1 = sx1.div_euclid(TILE_SIZE as i32);
    let s_ty0 = sy0.div_euclid(TILE_SIZE as i32);
    let s_ty1 = sy1.div_euclid(TILE_SIZE as i32);
    for ty in s_ty0..=s_ty1 {
        let oy = ty * TILE_SIZE as i32;
        let iy0 = sy0.max(oy);
        let iy1 = sy1.min(oy + TILE_SIZE as i32 - 1);
        for tx in s_tx0..=s_tx1 {
            let Some(tile) = tiles.get(&TileCoord { x: tx, y: ty }) else {
                continue;
            };
            let ox = tx * TILE_SIZE as i32;
            let ix0 = sx0.max(ox);
            let ix1 = sx1.min(ox + TILE_SIZE as i32 - 1);
            let span_w = (ix1 - ix0 + 1) as usize;
            let src_pixels = tile.as_pixels();
            for doc_y in iy0..=iy1 {
                let tly = (doc_y - oy) as usize;
                let tlx0 = (ix0 - ox) as usize;
                let s_row_start = ((doc_y - sy0) as usize) * sw + ((ix0 - sx0) as usize);
                let t_row_start = tly * tile_stride + tlx0;
                for (dst, &raw) in src[s_row_start..s_row_start + span_w]
                    .iter_mut()
                    .zip(src_pixels[t_row_start..t_row_start + span_w].iter())
                {
                    if raw[3] != 0 {
                        *dst = [
                            u16_to_f32(raw[0]),
                            u16_to_f32(raw[1]),
                            u16_to_f32(raw[2]),
                            u16_to_f32(raw[3]),
                        ];
                    }
                }
            }
        }
    }

    let inner = hardness.clamp(0.0, 0.99);
    let inv_edge = 1.0 / (1.0 - inner).max(0.01);
    let r2 = r * r;
    let inv_r = 1.0 / r;
    const K: [[f32; 3]; 3] = [
        [1.0 / 16.0, 2.0 / 16.0, 1.0 / 16.0],
        [2.0 / 16.0, 4.0 / 16.0, 2.0 / 16.0],
        [1.0 / 16.0, 2.0 / 16.0, 1.0 / 16.0],
    ];

    let d_tx0 = x0.div_euclid(TILE_SIZE as i32);
    let d_tx1 = x1.div_euclid(TILE_SIZE as i32);
    let d_ty0 = y0.div_euclid(TILE_SIZE as i32);
    let d_ty1 = y1.div_euclid(TILE_SIZE as i32);

    for ty in d_ty0..=d_ty1 {
        let oy = ty * TILE_SIZE as i32;
        let iy0 = y0.max(oy);
        let iy1 = y1.min(oy + TILE_SIZE as i32 - 1);
        for tx in d_tx0..=d_tx1 {
            let coord = TileCoord { x: tx, y: ty };
            let ox = tx * TILE_SIZE as i32;
            let ix0 = x0.max(ox);
            let ix1 = x1.min(ox + TILE_SIZE as i32 - 1);
            let mut tile_opt = tiles.get_mut(&coord);
            let mut created: Option<TileBuffer> = None;

            for doc_y in iy0..=iy1 {
                let dy = (doc_y as f32 + 0.5) - cy;
                let dy2 = dy * dy;
                if dy2 > r2 {
                    continue;
                }
                let ly = (doc_y - y0) as usize;
                let sy = ly + 1;
                let tly = (doc_y - oy) as u32;
                for doc_x in ix0..=ix1 {
                    let dx = (doc_x as f32 + 0.5) - cx;
                    let d2 = dx * dx + dy2;
                    if d2 > r2 {
                        continue;
                    }
                    let norm = d2.sqrt() * inv_r;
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

                    let lx = (doc_x - x0) as usize;
                    let sx = lx + 1;
                    let orig = src[sy * sw + sx];
                    if lock_alpha && orig[3] <= 1e-5 {
                        continue;
                    }
                    let mut acc = [0.0_f32; 4];
                    for (ky, row_k) in K.iter().enumerate() {
                        let krow = (sy + ky - 1) * sw + (sx - 1);
                        for (kx, &kw) in row_k.iter().enumerate() {
                            let p = src[krow + kx];
                            acc[0] += p[0] * kw;
                            acc[1] += p[1] * kw;
                            acc[2] += p[2] * kw;
                            acc[3] += p[3] * kw;
                        }
                    }

                    let out_px = if lock_alpha {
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
                        [
                            f32_to_u16(out_s[0] * orig_a),
                            f32_to_u16(out_s[1] * orig_a),
                            f32_to_u16(out_s[2] * orig_a),
                            f32_to_u16(orig_a),
                        ]
                    } else {
                        [
                            f32_to_u16((orig[0] * (1.0 - blend) + acc[0] * blend).clamp(0.0, 1.0)),
                            f32_to_u16((orig[1] * (1.0 - blend) + acc[1] * blend).clamp(0.0, 1.0)),
                            f32_to_u16((orig[2] * (1.0 - blend) + acc[2] * blend).clamp(0.0, 1.0)),
                            f32_to_u16((orig[3] * (1.0 - blend) + acc[3] * blend).clamp(0.0, 1.0)),
                        ]
                    };
                    if let Some(tile) = tile_opt.as_deref_mut() {
                        tile.set_pixel((doc_x - ox) as u32, tly, out_px);
                    } else {
                        let buf = created.get_or_insert_with(TileBuffer::new_empty);
                        buf.set_pixel((doc_x - ox) as u32, tly, out_px);
                    }
                }
            }
            if let Some(buf) = created {
                tiles.insert(coord, buf);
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

    #[test]
    fn sample_tile_disk_color_chord_matches_bruteforce_bit_for_bit() {
        let mut tiles = HashMap::new();
        for ty in 0..2 {
            for tx in 0..2 {
                if (tx + ty) == 2 {
                    continue; // Leave one tile absent to exercise the empty-tile chord path.
                }
                let mut buf = TileBuffer::new_empty();
                for ly in 0..TILE_SIZE {
                    for lx in 0..TILE_SIZE {
                        let v = ((tx as u32 * 31 + ty as u32 * 17 + lx * 7 + ly * 13) % 255) as f32
                            / 255.0;
                        let a = if (lx + ly) % 3 == 0 { 0.0 } else { 0.65 };
                        buf.set_pixel(
                            lx,
                            ly,
                            [
                                f32_to_u16(v * a),
                                f32_to_u16((1.0 - v) * a),
                                f32_to_u16(0.5 * a),
                                f32_to_u16(a),
                            ],
                        );
                    }
                }
                tiles.insert(TileCoord { x: tx, y: ty }, buf);
            }
        }

        let ref_sample = |cx: f32, cy: f32, radius: f32| -> [f32; 4] {
            let r = radius.max(1.0);
            let r2 = r * r;
            let min_x = (cx - r).floor() as i32;
            let max_x = (cx + r).ceil() as i32;
            let min_y = (cy - r).floor() as i32;
            let max_y = (cy + r).ceil() as i32;
            let mut sum = [0.0_f32; 4];
            let mut count = 0u32;
            for doc_y in min_y..=max_y {
                let dy = (doc_y as f32 + 0.5) - cy;
                for doc_x in min_x..=max_x {
                    let dx = (doc_x as f32 + 0.5) - cx;
                    if dx * dx + dy * dy > r2 {
                        continue;
                    }
                    count += 1;
                    let c = TileCoord::from_pixel(doc_x, doc_y);
                    if let Some(t) = tiles.get(&c) {
                        let (ox, oy) = c.pixel_origin();
                        let px = t.get_pixel((doc_x - ox) as u32, (doc_y - oy) as u32);
                        if px[3] != 0 {
                            for ch in 0..4 {
                                sum[ch] += u16_to_f32(px[ch]);
                            }
                        }
                    }
                }
            }
            if count == 0 || sum[3] <= 1e-6 {
                return [0.0; 4];
            }
            let inv_a = 1.0 / sum[3];
            [
                (sum[0] * inv_a).clamp(0.0, 1.0),
                (sum[1] * inv_a).clamp(0.0, 1.0),
                (sum[2] * inv_a).clamp(0.0, 1.0),
                (sum[3] / count as f32).clamp(0.0, 1.0),
            ]
        };

        for (cx, cy, r) in [
            (256.0, 256.0, 48.0),
            (255.7, 256.3, 17.5),
            (10.2, 10.8, 1.5),
            (300.0, 120.0, 72.25),
        ] {
            let opt = sample_tile_disk_color(&tiles, cx, cy, r);
            let rf = ref_sample(cx, cy, r);
            for c in 0..4 {
                assert!(
                    (opt[c] - rf[c]).abs() < 1e-5,
                    "disk sample mismatch at ({cx},{cy},r={r}) ch={c}: opt={} ref={}",
                    opt[c],
                    rf[c]
                );
            }
        }
    }

    #[test]
    fn apply_blur_dab_matches_reference_across_tile_boundary() {
        let ref_blur = |tiles: &mut HashMap<TileCoord, TileBuffer>,
                        cx: f32,
                        cy: f32,
                        radius: f32,
                        strength: f32,
                        hardness: f32,
                        lock_alpha: bool,
                        selection: Option<&SelectionMask>| {
            let r = radius.max(1.0);
            let str_clamped = strength.clamp(0.0, 1.0);
            let x0 = (cx - r).floor() as i32;
            let x1 = (cx + r).ceil() as i32;
            let y0 = (cy - r).floor() as i32;
            let y1 = (cy + r).ceil() as i32;
            let inner = hardness.clamp(0.0, 0.99);
            let inv_edge = 1.0 / (1.0 - inner).max(0.01);
            let k: [[f32; 3]; 3] = [
                [1.0 / 16.0, 2.0 / 16.0, 1.0 / 16.0],
                [2.0 / 16.0, 4.0 / 16.0, 2.0 / 16.0],
                [1.0 / 16.0, 2.0 / 16.0, 1.0 / 16.0],
            ];
            let read_px = |map: &HashMap<TileCoord, TileBuffer>, x: i32, y: i32| -> [f32; 4] {
                let c = TileCoord {
                    x: x.div_euclid(TILE_SIZE as i32),
                    y: y.div_euclid(TILE_SIZE as i32),
                };
                let Some(t) = map.get(&c) else {
                    return [0.0; 4];
                };
                let raw = t.get_pixel(
                    x.rem_euclid(TILE_SIZE as i32) as u32,
                    y.rem_euclid(TILE_SIZE as i32) as u32,
                );
                if raw[3] == 0 {
                    [0.0; 4]
                } else {
                    [
                        u16_to_f32(raw[0]),
                        u16_to_f32(raw[1]),
                        u16_to_f32(raw[2]),
                        u16_to_f32(raw[3]),
                    ]
                }
            };
            let snap = tiles.clone();
            for doc_y in y0..=y1 {
                for doc_x in x0..=x1 {
                    let dx = (doc_x as f32 + 0.5) - cx;
                    let dy = (doc_y as f32 + 0.5) - cy;
                    let dist = dx.hypot(dy);
                    if dist > r {
                        continue;
                    }
                    let sel_alpha = selection.map_or(1.0, |m| m.alpha_at(doc_x, doc_y));
                    if sel_alpha <= 0.0 {
                        continue;
                    }
                    let norm = dist / r;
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
                    let orig = read_px(&snap, doc_x, doc_y);
                    if lock_alpha && orig[3] <= 1e-5 {
                        continue;
                    }
                    let mut acc = [0.0_f32; 4];
                    for (ky, row_k) in k.iter().enumerate() {
                        for (kx, &kw) in row_k.iter().enumerate() {
                            let p = read_px(&snap, doc_x + kx as i32 - 1, doc_y + ky as i32 - 1);
                            for ch in 0..4 {
                                acc[ch] += p[ch] * kw;
                            }
                        }
                    }
                    let out_px = if lock_alpha {
                        let orig_a = orig[3].clamp(1e-6, 1.0);
                        let orig_s = [orig[0] / orig_a, orig[1] / orig_a, orig[2] / orig_a];
                        let blur_s = if acc[3] > 1e-5 {
                            [acc[0] / acc[3], acc[1] / acc[3], acc[2] / acc[3]]
                        } else {
                            orig_s
                        };
                        [
                            f32_to_u16(
                                (orig_s[0] * (1.0 - blend) + blur_s[0] * blend).clamp(0.0, 1.0)
                                    * orig_a,
                            ),
                            f32_to_u16(
                                (orig_s[1] * (1.0 - blend) + blur_s[1] * blend).clamp(0.0, 1.0)
                                    * orig_a,
                            ),
                            f32_to_u16(
                                (orig_s[2] * (1.0 - blend) + blur_s[2] * blend).clamp(0.0, 1.0)
                                    * orig_a,
                            ),
                            f32_to_u16(orig_a),
                        ]
                    } else {
                        [
                            f32_to_u16((orig[0] * (1.0 - blend) + acc[0] * blend).clamp(0.0, 1.0)),
                            f32_to_u16((orig[1] * (1.0 - blend) + acc[1] * blend).clamp(0.0, 1.0)),
                            f32_to_u16((orig[2] * (1.0 - blend) + acc[2] * blend).clamp(0.0, 1.0)),
                            f32_to_u16((orig[3] * (1.0 - blend) + acc[3] * blend).clamp(0.0, 1.0)),
                        ]
                    };
                    let coord = TileCoord {
                        x: doc_x.div_euclid(TILE_SIZE as i32),
                        y: doc_y.div_euclid(TILE_SIZE as i32),
                    };
                    tiles.entry(coord).or_default().set_pixel(
                        doc_x.rem_euclid(TILE_SIZE as i32) as u32,
                        doc_y.rem_euclid(TILE_SIZE as i32) as u32,
                        out_px,
                    );
                }
            }
        };

        let mut base_tiles = HashMap::new();
        for ty in 0..2 {
            for tx in 0..2 {
                // Intentionally leave (0, 1) missing to test absent neighbor tiles.
                if tx == 0 && ty == 1 {
                    continue;
                }
                let mut buf = TileBuffer::new_empty();
                for ly in 0..TILE_SIZE {
                    for lx in 0..TILE_SIZE {
                        let gx = tx * TILE_SIZE as i32 + lx as i32;
                        let gy = ty * TILE_SIZE as i32 + ly as i32;
                        let a = if (gx + gy) % 32 < 24 { 0.85_f32 } else { 0.0 };
                        if a > 0.0 {
                            let r = if (gx + gy) % 16 < 8 { 0.9 } else { 0.1 };
                            buf.set_pixel(
                                lx,
                                ly,
                                [
                                    f32_to_u16(r * a),
                                    f32_to_u16(0.3 * a),
                                    f32_to_u16(0.6 * a),
                                    f32_to_u16(a),
                                ],
                            );
                        }
                    }
                }
                base_tiles.insert(TileCoord { x: tx, y: ty }, buf);
            }
        }
        let mut selection = SelectionMask::new_empty(512, 512);
        selection.apply_rect(
            saier_scene::RectU32::new(240, 236, 40, 36),
            saier_scene::SelectionOp::Replace,
        );

        for lock_alpha in [false, true] {
            for sel in [None, Some(&selection)] {
                let mut opt_tiles = base_tiles.clone();
                let mut ref_tiles = base_tiles.clone();
                apply_blur_dab(
                    &mut opt_tiles,
                    256.0,
                    256.0,
                    24.0,
                    0.85,
                    0.4,
                    lock_alpha,
                    sel,
                );
                ref_blur(
                    &mut ref_tiles,
                    256.0,
                    256.0,
                    24.0,
                    0.85,
                    0.4,
                    lock_alpha,
                    sel,
                );
                for ty in 0..2 {
                    for tx in 0..2 {
                        let coord = TileCoord { x: tx, y: ty };
                        match (opt_tiles.get(&coord), ref_tiles.get(&coord)) {
                            (None, None) => {}
                            (Some(ot), Some(rt)) => {
                                assert_eq!(
                                    ot.as_pixels(),
                                    rt.as_pixels(),
                                    "blur mismatch at {coord:?} lock_alpha={lock_alpha} sel={}",
                                    sel.is_some()
                                );
                            }
                            _ => panic!(
                                "tile presence mismatch at {coord:?} lock_alpha={lock_alpha} sel={}",
                                sel.is_some()
                            ),
                        }
                    }
                }
            }
        }
    }
}
