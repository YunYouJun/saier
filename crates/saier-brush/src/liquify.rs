//! Document-space pixel warp (Liquify: Push, Bloat, Pinch, Twirl) with inverse bilinear sampling.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use saier_scene::{f32_to_u16, u16_to_f32, SelectionMask, TileBuffer, TileCoord, TILE_SIZE};

/// Active warp behavior for the Liquify tool.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LiquifyMode {
    #[default]
    Push,
    Bloat,
    Pinch,
    TwirlCw,
    TwirlCcw,
}

/// Parameters controlling a single Liquify dab.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LiquifyParams {
    pub mode: LiquifyMode,
    pub radius: f32,
    pub strength: f32,
}

impl Default for LiquifyParams {
    fn default() -> Self {
        Self {
            mode: LiquifyMode::Push,
            radius: 36.0,
            strength: 0.55,
        }
    }
}

/// Applies one Liquify dab to `tiles` in-place using inverse bilinear sampling from a pre-dab
/// snapshot of the affected region. Returns the list of touched tile coordinates.
#[allow(clippy::too_many_arguments)]
pub fn apply_liquify_dab(
    tiles: &mut HashMap<TileCoord, TileBuffer>,
    center: [f32; 2],
    delta: [f32; 2],
    params: LiquifyParams,
    selection: Option<&SelectionMask>,
    lock_alpha: bool,
    canvas_size: (u32, u32),
) -> Vec<TileCoord> {
    let radius = params.radius.max(2.0);
    let strength = params.strength.clamp(0.01, 1.0);
    let (cw, ch) = (canvas_size.0 as i32, canvas_size.1 as i32);
    if cw <= 0 || ch <= 0 {
        return Vec::new();
    }

    let x0 = ((center[0] - radius - 2.0).floor() as i32).clamp(0, cw - 1);
    let y0 = ((center[1] - radius - 2.0).floor() as i32).clamp(0, ch - 1);
    let x1 = ((center[0] + radius + 2.0).ceil() as i32).clamp(0, cw - 1);
    let y1 = ((center[1] + radius + 2.0).ceil() as i32).clamp(0, ch - 1);
    if x1 < x0 || y1 < y0 {
        return Vec::new();
    }

    // Pad source capture window so Push / Pinch / Twirl can read nearby surrounding pixels.
    let pad = (radius * 0.75).ceil() as i32 + 4;
    let sx0 = (x0 - pad).clamp(0, cw - 1);
    let sy0 = (y0 - pad).clamp(0, ch - 1);
    let sx1 = (x1 + pad).clamp(0, cw - 1);
    let sy1 = (y1 + pad).clamp(0, ch - 1);
    let src_w = (sx1 - sx0 + 1) as usize;
    let src_h = (sy1 - sy0 + 1) as usize;

    let mut src_pixels = vec![[0.0_f32; 4]; src_w * src_h];
    let tile_min_x = sx0.div_euclid(TILE_SIZE as i32);
    let tile_max_x = sx1.div_euclid(TILE_SIZE as i32);
    let tile_min_y = sy0.div_euclid(TILE_SIZE as i32);
    let tile_max_y = sy1.div_euclid(TILE_SIZE as i32);

    for ty in tile_min_y..=tile_max_y {
        for tx in tile_min_x..=tile_max_x {
            let Some(buf) = tiles.get(&TileCoord { x: tx, y: ty }) else {
                continue;
            };
            if buf.is_empty() {
                continue;
            }
            let ox = tx * TILE_SIZE as i32;
            let oy = ty * TILE_SIZE as i32;
            let ix0 = ox.max(sx0);
            let iy0 = oy.max(sy0);
            let ix1 = (ox + TILE_SIZE as i32 - 1).min(sx1);
            let iy1 = (oy + TILE_SIZE as i32 - 1).min(sy1);
            for py in iy0..=iy1 {
                let ly = (py - oy) as u32;
                let row = ((py - sy0) as usize) * src_w;
                for px in ix0..=ix1 {
                    let lx = (px - ox) as u32;
                    let p = buf.get_pixel(lx, ly);
                    if p[3] > 0 {
                        src_pixels[row + (px - sx0) as usize] = [
                            u16_to_f32(p[0]),
                            u16_to_f32(p[1]),
                            u16_to_f32(p[2]),
                            u16_to_f32(p[3]),
                        ];
                    }
                }
            }
        }
    }

    let sample_bilinear = |fx: f32, fy: f32| -> [f32; 4] {
        let lx = (fx - sx0 as f32).clamp(0.0, (src_w - 1) as f32);
        let ly = (fy - sy0 as f32).clamp(0.0, (src_h - 1) as f32);
        let x_a = lx.floor() as usize;
        let y_a = ly.floor() as usize;
        let x_b = (x_a + 1).min(src_w - 1);
        let y_b = (y_a + 1).min(src_h - 1);
        let tx = lx - x_a as f32;
        let ty = ly - y_a as f32;
        let p00 = src_pixels[y_a * src_w + x_a];
        let p10 = src_pixels[y_a * src_w + x_b];
        let p01 = src_pixels[y_b * src_w + x_a];
        let p11 = src_pixels[y_b * src_w + x_b];
        let mut out = [0.0_f32; 4];
        for c in 0..4 {
            let top = p00[c] + (p10[c] - p00[c]) * tx;
            let bot = p01[c] + (p11[c] - p01[c]) * tx;
            out[c] = (top + (bot - top) * ty).clamp(0.0, 1.0);
        }
        out
    };

    let dst_w = (x1 - x0 + 1) as usize;
    let dst_h = (y1 - y0 + 1) as usize;
    let mut dst_pixels: Vec<Option<[f32; 4]>> = vec![None; dst_w * dst_h];
    let clamped_dx = delta[0].clamp(-radius * 0.65, radius * 0.65);
    let clamped_dy = delta[1].clamp(-radius * 0.65, radius * 0.65);

    for py in y0..=y1 {
        let dy = (py as f32 + 0.5) - center[1];
        for px in x0..=x1 {
            let dx = (px as f32 + 0.5) - center[0];
            let dist = (dx * dx + dy * dy).sqrt();
            if dist >= radius {
                continue;
            }
            let sel_w = selection.map_or(1.0, |s| s.alpha_at(px, py));
            if sel_w <= 0.0 {
                continue;
            }
            let t = dist / radius;
            let w_falloff = (1.0 - t * t).powi(2) * sel_w;
            let (src_x, src_y) = match params.mode {
                LiquifyMode::Push => (
                    (px as f32) - clamped_dx * w_falloff * strength,
                    (py as f32) - clamped_dy * w_falloff * strength,
                ),
                LiquifyMode::Bloat => {
                    let s = 1.0 - 0.35 * strength * w_falloff;
                    (center[0] + dx * s - 0.5, center[1] + dy * s - 0.5)
                }
                LiquifyMode::Pinch => {
                    let s = 1.0 + 0.45 * strength * w_falloff;
                    (center[0] + dx * s - 0.5, center[1] + dy * s - 0.5)
                }
                LiquifyMode::TwirlCw | LiquifyMode::TwirlCcw => {
                    let dir = if params.mode == LiquifyMode::TwirlCw {
                        -1.0
                    } else {
                        1.0
                    };
                    let angle = dir * strength * 0.55 * w_falloff;
                    let (sa, ca) = angle.sin_cos();
                    let rx = dx * ca - dy * sa;
                    let ry = dx * sa + dy * ca;
                    (center[0] + rx - 0.5, center[1] + ry - 0.5)
                }
            };
            let sampled = sample_bilinear(src_x, src_y);
            let dst_idx = ((py - y0) as usize) * dst_w + (px - x0) as usize;
            if lock_alpha {
                let orig = src_pixels[((py - sy0) as usize) * src_w + (px - sx0) as usize];
                if orig[3] <= 1e-6 {
                    continue;
                }
                let a = orig[3];
                let s_a = sampled[3].max(1e-5);
                dst_pixels[dst_idx] = Some([
                    (sampled[0] / s_a) * a,
                    (sampled[1] / s_a) * a,
                    (sampled[2] / s_a) * a,
                    a,
                ]);
            } else {
                dst_pixels[dst_idx] = Some(sampled);
            }
        }
    }

    let mut touched = Vec::new();
    let d_tx0 = x0.div_euclid(TILE_SIZE as i32);
    let d_tx1 = x1.div_euclid(TILE_SIZE as i32);
    let d_ty0 = y0.div_euclid(TILE_SIZE as i32);
    let d_ty1 = y1.div_euclid(TILE_SIZE as i32);

    for ty in d_ty0..=d_ty1 {
        for tx in d_tx0..=d_tx1 {
            let coord = TileCoord { x: tx, y: ty };
            let ox = tx * TILE_SIZE as i32;
            let oy = ty * TILE_SIZE as i32;
            let ix0 = ox.max(x0);
            let iy0 = oy.max(y0);
            let ix1 = (ox + TILE_SIZE as i32 - 1).min(x1);
            let iy1 = (oy + TILE_SIZE as i32 - 1).min(y1);

            let mut tile_modified = false;
            let buf = tiles.entry(coord).or_default();
            for py in iy0..=iy1 {
                let ly = (py - oy) as u32;
                let row = ((py - y0) as usize) * dst_w;
                for px in ix0..=ix1 {
                    let Some(rgba) = dst_pixels[row + (px - x0) as usize] else {
                        continue;
                    };
                    buf.set_pixel(
                        (px - ox) as u32,
                        ly,
                        [
                            f32_to_u16(rgba[0]),
                            f32_to_u16(rgba[1]),
                            f32_to_u16(rgba[2]),
                            f32_to_u16(rgba[3]),
                        ],
                    );
                    tile_modified = true;
                }
            }
            if tile_modified {
                touched.push(coord);
            }
        }
    }

    touched
}
