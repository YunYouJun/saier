use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use saier_scene::{u16_to_f32, SelectionMask, TileBuffer, TileCoord, TILE_SIZE};

use crate::stroke::{rasterize_dab_into_tile_with_options, BrushDab};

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
}

impl Default for SmudgeConfig {
    fn default() -> Self {
        Self {
            persistence: 0.72,
            strength: 0.85,
            hardness: 0.45,
            paint_load: [0.0, 0.0, 0.0, 0.0],
        }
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
    let sampled = sample_tile_disk_color(
        sample_source.unwrap_or(tiles),
        x,
        y,
        (radius * 0.75).max(1.0),
    );
    let p = config.persistence.clamp(0.0, 0.99);

    if !state.initialized {
        if config.paint_load[3] > 0.0 {
            let load_a = config.paint_load[3].clamp(0.0, 1.0);
            state.bucket_rgba = [
                config.paint_load[0] * load_a + sampled[0] * (1.0 - load_a),
                config.paint_load[1] * load_a + sampled[1] * (1.0 - load_a),
                config.paint_load[2] * load_a + sampled[2] * (1.0 - load_a),
                sampled[3].max(load_a),
            ];
        } else {
            state.bucket_rgba = sampled;
        }
        state.initialized = true;
    } else {
        // Premultiplied mix of previous bucket and current canvas sample.
        let prev = state.bucket_rgba;
        let prev_p = [
            prev[0] * prev[3],
            prev[1] * prev[3],
            prev[2] * prev[3],
            prev[3],
        ];
        let samp_p = [
            sampled[0] * sampled[3],
            sampled[1] * sampled[3],
            sampled[2] * sampled[3],
            sampled[3],
        ];
        let mix_a = prev_p[3] * p + samp_p[3] * (1.0 - p);
        if mix_a > 1e-6 {
            state.bucket_rgba = [
                ((prev_p[0] * p + samp_p[0] * (1.0 - p)) / mix_a).clamp(0.0, 1.0),
                ((prev_p[1] * p + samp_p[1] * (1.0 - p)) / mix_a).clamp(0.0, 1.0),
                ((prev_p[2] * p + samp_p[2] * (1.0 - p)) / mix_a).clamp(0.0, 1.0),
                mix_a.clamp(0.0, 1.0),
            ];
        } else {
            state.bucket_rgba = [0.0, 0.0, 0.0, 0.0];
        }

        if config.paint_load[3] > 0.0 {
            let w = (config.paint_load[3] * 0.35).clamp(0.0, 0.5);
            let cur = state.bucket_rgba;
            state.bucket_rgba = [
                (cur[0] * (1.0 - w) + config.paint_load[0] * w).clamp(0.0, 1.0),
                (cur[1] * (1.0 - w) + config.paint_load[1] * w).clamp(0.0, 1.0),
                (cur[2] * (1.0 - w) + config.paint_load[2] * w).clamp(0.0, 1.0),
                cur[3].max(config.paint_load[3]).clamp(0.0, 1.0),
            ];
        }
    }

    if state.bucket_rgba[3] <= 1e-4 {
        return;
    }

    let dab = BrushDab {
        x,
        y,
        radius,
        opacity: (state.bucket_rgba[3] * config.strength).clamp(0.0, 1.0),
        hardness: config.hardness,
        color: [
            state.bucket_rgba[0],
            state.bucket_rgba[1],
            state.bucket_rgba[2],
            1.0,
        ],
        texture_kind: crate::texture::BrushTextureKind::None,
        texture_strength: 0.0,
        texture_scale: 1.0,
        ..BrushDab::default()
    };

    let pad = radius.ceil() as i32 + 1;
    let min_tx = (x.floor() as i32 - pad).div_euclid(TILE_SIZE as i32);
    let max_tx = (x.ceil() as i32 + pad).div_euclid(TILE_SIZE as i32);
    let min_ty = (y.floor() as i32 - pad).div_euclid(TILE_SIZE as i32);
    let max_ty = (y.ceil() as i32 + pad).div_euclid(TILE_SIZE as i32);

    for ty in min_ty..=max_ty {
        for tx in min_tx..=max_tx {
            let coord = TileCoord { x: tx, y: ty };
            let buf = tiles.entry(coord).or_default();
            rasterize_dab_into_tile_with_options(
                buf, coord, &dab, false, lock_alpha, selection, None,
            );
        }
    }
}
