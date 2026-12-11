use std::collections::BTreeMap;

use saier_command::TileDelta;
use saier_scene::{
    build_curve_lut, evaluate_gradient_map, f32_to_u16, linear_to_srgb_f32, linear_to_srgb_u8,
    sample_curve_lut, srgb_to_linear_f32, srgb_u8_to_linear, u16_to_f32, AdjustmentSpec, RectU32,
    SelectionMask, TileBuffer, TileCoord, TileId, TilePool, TILE_SIZE,
};

#[inline]
fn rgb_to_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d <= 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min).max(1e-6)
    } else {
        d / (max + min).max(1e-6)
    };
    let h = if (max - r).abs() <= 1e-6 {
        let mut t = (g - b) / d;
        if g < b {
            t += 6.0;
        }
        t / 6.0
    } else if (max - g).abs() <= 1e-6 {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    (h.rem_euclid(1.0), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

#[inline]
fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [f32; 3] {
    if s <= 1e-6 {
        return [l, l, l];
    }
    let hue_to_rgb = |p: f32, q: f32, t: f32| -> f32 {
        let t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    [
        hue_to_rgb(p, q, h + 1.0 / 3.0).clamp(0.0, 1.0),
        hue_to_rgb(p, q, h).clamp(0.0, 1.0),
        hue_to_rgb(p, q, h - 1.0 / 3.0).clamp(0.0, 1.0),
    ]
}

fn map_layer_pixels<F>(
    tiles: &BTreeMap<TileCoord, TileId>,
    pool: &mut TilePool,
    canvas_size: (u32, u32),
    selection: Option<&SelectionMask>,
    mut f: F,
) -> Vec<TileDelta>
where
    F: FnMut([f32; 3]) -> [f32; 3],
{
    let mut touched_buffers = Vec::new();
    let (cw, ch) = canvas_size;

    for (&coord, &tid) in tiles {
        let Some(arc) = pool.get(tid) else {
            continue;
        };
        let mut buf = (*arc).clone();
        let (ox, oy) = coord.pixel_origin();
        let mut changed = false;

        for ly in 0..TILE_SIZE {
            let py = oy + ly as i32;
            if py < 0 || py >= ch as i32 {
                continue;
            }
            for lx in 0..TILE_SIZE {
                let px = ox + lx as i32;
                if px < 0 || px >= cw as i32 {
                    continue;
                }
                if selection.is_some_and(|s| !s.is_selected(px as u32, py as u32)) {
                    continue;
                }
                let raw = buf.get_pixel(lx, ly);
                if raw[3] == 0 {
                    continue;
                }
                let a = u16_to_f32(raw[3]).clamp(0.0, 1.0);
                if a <= 1e-6 {
                    continue;
                }
                let inv_a = 1.0 / a;
                let sr = linear_to_srgb_f32(u16_to_f32(raw[0]) * inv_a);
                let sg = linear_to_srgb_f32(u16_to_f32(raw[1]) * inv_a);
                let sb = linear_to_srgb_f32(u16_to_f32(raw[2]) * inv_a);

                let [nr, ng, nb] = f([sr, sg, sb]);
                let out_raw = [
                    f32_to_u16(srgb_to_linear_f32(nr) * a),
                    f32_to_u16(srgb_to_linear_f32(ng) * a),
                    f32_to_u16(srgb_to_linear_f32(nb) * a),
                    raw[3],
                ];
                if out_raw != raw {
                    buf.set_pixel(lx, ly, out_raw);
                    changed = true;
                }
            }
        }
        if changed {
            touched_buffers.push((coord, Some(tid), buf));
        }
    }

    let mut deltas = Vec::with_capacity(touched_buffers.len());
    for (coord, before, buf) in touched_buffers {
        let after = pool.insert(buf);
        if before != after {
            deltas.push(TileDelta {
                coord,
                before,
                after,
            });
        }
    }
    deltas
}

/// Applies Hue / Saturation / Lightness adjustment to `tiles`.
pub fn apply_hue_saturation(
    tiles: &BTreeMap<TileCoord, TileId>,
    pool: &mut TilePool,
    canvas_size: (u32, u32),
    selection: Option<&SelectionMask>,
    hue_deg: f32,
    sat_delta: f32,
    light_delta: f32,
) -> Vec<TileDelta> {
    map_layer_pixels(tiles, pool, canvas_size, selection, |[r, g, b]| {
        let (mut h, mut s, mut l) = rgb_to_hsl(r, g, b);
        h = (h + hue_deg / 360.0).rem_euclid(1.0);
        s = (s + sat_delta).clamp(0.0, 1.0);
        l = (l + light_delta).clamp(0.0, 1.0);
        hsl_to_rgb(h, s, l)
    })
}

/// Applies Brightness (`-1.0..1.0`) and Contrast (`-1.0..2.0`) adjustment to `tiles`.
pub fn apply_brightness_contrast(
    tiles: &BTreeMap<TileCoord, TileId>,
    pool: &mut TilePool,
    canvas_size: (u32, u32),
    selection: Option<&SelectionMask>,
    brightness: f32,
    contrast: f32,
) -> Vec<TileDelta> {
    let factor = (1.0 + contrast).clamp(0.0, 4.0);
    map_layer_pixels(tiles, pool, canvas_size, selection, |[r, g, b]| {
        [
            ((r + brightness - 0.5) * factor + 0.5).clamp(0.0, 1.0),
            ((g + brightness - 0.5) * factor + 0.5).clamp(0.0, 1.0),
            ((b + brightness - 0.5) * factor + 0.5).clamp(0.0, 1.0),
        ]
    })
}

/// Applies Levels (`black`, `gamma`, `white`) adjustment to `tiles`.
pub fn apply_levels(
    tiles: &BTreeMap<TileCoord, TileId>,
    pool: &mut TilePool,
    canvas_size: (u32, u32),
    selection: Option<&SelectionMask>,
    black: f32,
    gamma: f32,
    white: f32,
) -> Vec<TileDelta> {
    let span = (white - black).max(1e-4);
    let inv_gamma = 1.0 / gamma.max(0.05);
    map_layer_pixels(tiles, pool, canvas_size, selection, |[r, g, b]| {
        [
            ((r - black) / span).clamp(0.0, 1.0).powf(inv_gamma),
            ((g - black) / span).clamp(0.0, 1.0).powf(inv_gamma),
            ((b - black) / span).clamp(0.0, 1.0).powf(inv_gamma),
        ]
    })
}

/// Inverts sRGB colors on non-transparent pixels in `tiles`.
pub fn apply_invert_colors(
    tiles: &BTreeMap<TileCoord, TileId>,
    pool: &mut TilePool,
    canvas_size: (u32, u32),
    selection: Option<&SelectionMask>,
) -> Vec<TileDelta> {
    let _ = (linear_to_srgb_u8(0.0), srgb_u8_to_linear(0));
    map_layer_pixels(tiles, pool, canvas_size, selection, |[r, g, b]| {
        [1.0 - r, 1.0 - g, 1.0 - b]
    })
}

/// Applies a custom multi-stop Gradient Map to `tiles`, matching `AdjustmentSpec::GradientMap`.
pub fn apply_gradient_map(
    tiles: &BTreeMap<TileCoord, TileId>,
    pool: &mut TilePool,
    canvas_size: (u32, u32),
    selection: Option<&SelectionMask>,
    stops: &[(f32, [f32; 4])],
) -> Vec<TileDelta> {
    let Some(stops) = normalize_gradient_stops(stops.to_vec()) else {
        return Vec::new();
    };
    map_layer_pixels(tiles, pool, canvas_size, selection, |rgb| {
        evaluate_gradient_map(&stops, rgb)
    })
}

/// Validates and orders stops supplied by either desktop editor.
pub(crate) fn normalize_gradient_stops(
    mut stops: Vec<(f32, [f32; 4])>,
) -> Option<Vec<(f32, [f32; 4])>> {
    if !(2..=256).contains(&stops.len())
        || stops
            .iter()
            .any(|(p, c)| !p.is_finite() || c.iter().any(|v| !v.is_finite()))
    {
        return None;
    }
    for (position, color) in &mut stops {
        *position = position.clamp(0.0, 1.0);
        *color = color.map(|component| component.clamp(0.0, 1.0));
    }
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(stops)
}

/// Applies RGB + per-channel Tone Curves LUTs to `tiles`.
#[allow(clippy::too_many_arguments)]
pub fn apply_tone_curves(
    tiles: &BTreeMap<TileCoord, TileId>,
    pool: &mut TilePool,
    canvas_size: (u32, u32),
    selection: Option<&SelectionMask>,
    rgb: &[[f32; 2]],
    r_curve: &[[f32; 2]],
    g_curve: &[[f32; 2]],
    b_curve: &[[f32; 2]],
) -> Vec<TileDelta> {
    let lut_rgb = build_curve_lut(rgb);
    let lut_r = build_curve_lut(r_curve);
    let lut_g = build_curve_lut(g_curve);
    let lut_b = build_curve_lut(b_curve);
    map_layer_pixels(tiles, pool, canvas_size, selection, |[r, g, b]| {
        [
            sample_curve_lut(&lut_r, sample_curve_lut(&lut_rgb, r)),
            sample_curve_lut(&lut_g, sample_curve_lut(&lut_rgb, g)),
            sample_curve_lut(&lut_b, sample_curve_lut(&lut_rgb, b)),
        ]
    })
}

fn read_linear_roi(
    tiles: &BTreeMap<TileCoord, TileId>,
    pool: &TilePool,
    canvas_size: (u32, u32),
    pad_x: u32,
    pad_y: u32,
) -> Option<(RectU32, Vec<[f32; 4]>)> {
    let (cw, ch) = canvas_size;
    if cw == 0 || ch == 0 || tiles.is_empty() {
        return None;
    }
    let max_tx = cw.div_ceil(TILE_SIZE) as i32;
    let max_ty = ch.div_ceil(TILE_SIZE) as i32;
    let mut min_tx = i32::MAX;
    let mut min_ty = i32::MAX;
    let mut hi_tx = i32::MIN;
    let mut hi_ty = i32::MIN;
    for &coord in tiles.keys() {
        if coord.x < 0 || coord.y < 0 || coord.x >= max_tx || coord.y >= max_ty {
            continue;
        }
        min_tx = min_tx.min(coord.x);
        min_ty = min_ty.min(coord.y);
        hi_tx = hi_tx.max(coord.x);
        hi_ty = hi_ty.max(coord.y);
    }
    if min_tx > hi_tx || min_ty > hi_ty {
        return None;
    }
    let px0 = (min_tx as u32)
        .saturating_mul(TILE_SIZE)
        .saturating_sub(pad_x);
    let py0 = (min_ty as u32)
        .saturating_mul(TILE_SIZE)
        .saturating_sub(pad_y);
    let px1 = ((hi_tx as u32 + 1)
        .saturating_mul(TILE_SIZE)
        .saturating_add(pad_x))
    .min(cw);
    let py1 = ((hi_ty as u32 + 1)
        .saturating_mul(TILE_SIZE)
        .saturating_add(pad_y))
    .min(ch);

    // Align outward to TILE_SIZE boundaries so every tile inside the ROI is completely covered.
    let rx0 = (px0 / TILE_SIZE) * TILE_SIZE;
    let ry0 = (py0 / TILE_SIZE) * TILE_SIZE;
    let rx1 = (px1.div_ceil(TILE_SIZE) * TILE_SIZE).min(cw);
    let ry1 = (py1.div_ceil(TILE_SIZE) * TILE_SIZE).min(ch);
    let rw = rx1.saturating_sub(rx0);
    let rh = ry1.saturating_sub(ry0);
    if rw == 0 || rh == 0 {
        return None;
    }
    let roi = RectU32::new(rx0, ry0, rw, rh);
    let mut img = vec![[0.0_f32; 4]; (rw as usize) * (rh as usize)];
    for (&coord, &tid) in tiles {
        let Some(tile) = pool.get(tid) else {
            continue;
        };
        let (ox, oy) = coord.pixel_origin();
        let src = tile.as_pixels();
        for ly in 0..TILE_SIZE as i32 {
            let py = oy + ly;
            if py < ry0 as i32 || py >= ry1 as i32 {
                continue;
            }
            for lx in 0..TILE_SIZE as i32 {
                let px = ox + lx;
                if px < rx0 as i32 || px >= rx1 as i32 {
                    continue;
                }
                let raw = src[(ly as usize) * (TILE_SIZE as usize) + (lx as usize)];
                if raw[3] == 0 {
                    continue;
                }
                let idx =
                    ((py as u32 - ry0) as usize) * (rw as usize) + ((px as u32 - rx0) as usize);
                img[idx] = [
                    u16_to_f32(raw[0]),
                    u16_to_f32(raw[1]),
                    u16_to_f32(raw[2]),
                    u16_to_f32(raw[3]),
                ];
            }
        }
    }
    Some((roi, img))
}

fn commit_linear_roi_deltas(
    tiles: &BTreeMap<TileCoord, TileId>,
    pool: &mut TilePool,
    roi: RectU32,
    selection: Option<&SelectionMask>,
    orig: &[[f32; 4]],
    edited: &[[f32; 4]],
) -> Vec<TileDelta> {
    let min_tx = (roi.x / TILE_SIZE) as i32;
    let min_ty = (roi.y / TILE_SIZE) as i32;
    let max_tx = roi.x.saturating_add(roi.width).div_ceil(TILE_SIZE) as i32;
    let max_ty = roi.y.saturating_add(roi.height).div_ceil(TILE_SIZE) as i32;
    let rw = roi.width as usize;
    let mut deltas = Vec::new();

    for ty in min_ty..max_ty {
        for tx in min_tx..max_tx {
            let coord = TileCoord { x: tx, y: ty };
            let (ox, oy) = coord.pixel_origin();
            let before = tiles.get(&coord).copied();
            let mut tile = TileBuffer::new_empty();
            let mut any_non_zero = false;
            let mut changed = false;

            for ly in 0..TILE_SIZE as i32 {
                let py = oy + ly;
                if py < roi.y as i32 || py >= (roi.y + roi.height) as i32 {
                    continue;
                }
                for lx in 0..TILE_SIZE as i32 {
                    let px = ox + lx;
                    if px < roi.x as i32 || px >= (roi.x + roi.width) as i32 {
                        continue;
                    }
                    let idx = ((py as u32 - roi.y) as usize) * rw + ((px as u32 - roi.x) as usize);
                    let src_px = orig[idx];
                    let dst_px = if selection.is_some_and(|s| !s.is_selected(px as u32, py as u32))
                    {
                        src_px
                    } else {
                        edited[idx]
                    };
                    if (dst_px[0] - src_px[0]).abs() > 1e-4
                        || (dst_px[1] - src_px[1]).abs() > 1e-4
                        || (dst_px[2] - src_px[2]).abs() > 1e-4
                        || (dst_px[3] - src_px[3]).abs() > 1e-4
                    {
                        changed = true;
                    }
                    if dst_px[3] > 1e-5 {
                        any_non_zero = true;
                        tile.set_pixel(
                            lx as u32,
                            ly as u32,
                            [
                                f32_to_u16(dst_px[0]),
                                f32_to_u16(dst_px[1]),
                                f32_to_u16(dst_px[2]),
                                f32_to_u16(dst_px[3]),
                            ],
                        );
                    }
                }
            }

            if changed {
                let after = if any_non_zero {
                    pool.insert(tile)
                } else {
                    None
                };
                if before != after {
                    deltas.push(TileDelta {
                        coord,
                        before,
                        after,
                    });
                }
            }
        }
    }

    deltas
}

/// Applies separable 2-pass Gaussian blur on premultiplied linear RGBA.
pub fn apply_gaussian_blur(
    tiles: &BTreeMap<TileCoord, TileId>,
    pool: &mut TilePool,
    canvas_size: (u32, u32),
    selection: Option<&SelectionMask>,
    radius_px: f32,
) -> Vec<TileDelta> {
    let radius = radius_px.clamp(0.5, 48.0);
    let pad = (radius * 3.0).ceil() as u32;
    let Some((roi, orig)) = read_linear_roi(tiles, pool, canvas_size, pad, pad) else {
        return Vec::new();
    };
    let (cw, ch) = (roi.width as usize, roi.height as usize);

    let r_int = radius.ceil() as isize;
    let sigma = (radius * 0.5).max(0.5);
    let two_sigma2 = 2.0 * sigma * sigma;
    let mut kernel = Vec::with_capacity((r_int * 2 + 1) as usize);
    let mut k_sum = 0.0_f32;
    for d in -r_int..=r_int {
        let w = (-((d * d) as f32) / two_sigma2).exp();
        kernel.push(w);
        k_sum += w;
    }
    for w in &mut kernel {
        *w /= k_sum.max(1e-6);
    }

    let mut horiz = vec![[0.0_f32; 4]; cw * ch];
    for y in 0..ch {
        let row_off = y * cw;
        for x in 0..cw {
            let mut acc = [0.0_f32; 4];
            for (k_i, &kw) in kernel.iter().enumerate() {
                let sx = (x as isize + k_i as isize - r_int).clamp(0, cw as isize - 1) as usize;
                let p = orig[row_off + sx];
                acc[0] += p[0] * kw;
                acc[1] += p[1] * kw;
                acc[2] += p[2] * kw;
                acc[3] += p[3] * kw;
            }
            horiz[row_off + x] = acc;
        }
    }

    let mut blurred = vec![[0.0_f32; 4]; cw * ch];
    for y in 0..ch {
        for x in 0..cw {
            let mut acc = [0.0_f32; 4];
            for (k_i, &kw) in kernel.iter().enumerate() {
                let sy = (y as isize + k_i as isize - r_int).clamp(0, ch as isize - 1) as usize;
                let p = horiz[sy * cw + x];
                acc[0] += p[0] * kw;
                acc[1] += p[1] * kw;
                acc[2] += p[2] * kw;
                acc[3] += p[3] * kw;
            }
            blurred[y * cw + x] = acc;
        }
    }

    commit_linear_roi_deltas(tiles, pool, roi, selection, &orig, &blurred)
}

/// Applies SAI2 Outline / Stroke halo around opaque pixels in `tiles`.
pub fn apply_outline_stroke(
    tiles: &BTreeMap<TileCoord, TileId>,
    pool: &mut TilePool,
    canvas_size: (u32, u32),
    selection: Option<&SelectionMask>,
    width_px: f32,
    color_srgb: [f32; 4],
) -> Vec<TileDelta> {
    let radius = width_px.clamp(1.0, 32.0);
    let pad = radius.ceil() as u32 + 1;
    let Some((roi, orig)) = read_linear_roi(tiles, pool, canvas_size, pad, pad) else {
        return Vec::new();
    };
    let (cw, ch) = (roi.width as usize, roi.height as usize);
    let r_ceil = radius.ceil() as isize;

    let outline_lin = [
        srgb_to_linear_f32(color_srgb[0]),
        srgb_to_linear_f32(color_srgb[1]),
        srgb_to_linear_f32(color_srgb[2]),
    ];
    let outline_alpha_max = color_srgb[3].clamp(0.0, 1.0);

    let mut out = orig.clone();
    for y in 0..ch {
        for x in 0..cw {
            let idx = y * cw + x;
            let src_a = orig[idx][3].clamp(0.0, 1.0);
            if src_a >= 0.999 {
                continue;
            }
            let mut max_neighbor_a = 0.0_f32;
            let y0 = (y as isize - r_ceil).max(0) as usize;
            let y1 = (y as isize + r_ceil).min(ch as isize - 1) as usize;
            let x0 = (x as isize - r_ceil).max(0) as usize;
            let x1 = (x as isize + r_ceil).min(cw as isize - 1) as usize;
            for ny in y0..=y1 {
                let dy = (ny as f32) - (y as f32);
                for nx in x0..=x1 {
                    let dx = (nx as f32) - (x as f32);
                    let dist = dx.hypot(dy);
                    if dist <= radius {
                        let na = orig[ny * cw + nx][3];
                        if na > 0.01 {
                            let feather = ((radius + 0.5 - dist).clamp(0.0, 1.0)) * na;
                            if feather > max_neighbor_a {
                                max_neighbor_a = feather;
                            }
                        }
                    }
                }
            }
            let halo_a = (max_neighbor_a * outline_alpha_max).clamp(0.0, 1.0);
            if halo_a > 1e-4 {
                // Composite source pixel OVER outline halo so semi-transparent antialiasing stays smooth.
                let inv_src_a = 1.0 - src_a;
                let bg_r = outline_lin[0] * halo_a;
                let bg_g = outline_lin[1] * halo_a;
                let bg_b = outline_lin[2] * halo_a;
                out[idx] = [
                    orig[idx][0] + bg_r * inv_src_a,
                    orig[idx][1] + bg_g * inv_src_a,
                    orig[idx][2] + bg_b * inv_src_a,
                    (src_a + halo_a * inv_src_a).clamp(0.0, 1.0),
                ];
            }
        }
    }

    commit_linear_roi_deltas(tiles, pool, roi, selection, &orig, &out)
}

#[inline]
fn hash_u32(mut x: u32) -> u32 {
    x = x.wrapping_add(0x9E37_79B9);
    x = (x ^ (x >> 16)).wrapping_mul(0x85EB_CA6B);
    x = (x ^ (x >> 13)).wrapping_mul(0xC2B2_AE35);
    x ^ (x >> 16)
}

#[inline]
fn hash_noise_signed(x: usize, y: usize, seed: u32, ch: u32) -> f32 {
    let h = hash_u32(
        (x as u32).wrapping_mul(73856093)
            ^ (y as u32).wrapping_mul(19349663)
            ^ seed.wrapping_mul(83492791)
            ^ ch.wrapping_mul(2654435761),
    );
    // Zero-mean centered [-1.0, 1.0]
    (h as f32 / u32::MAX as f32) * 2.0 - 1.0
}

fn sample_linear_bilinear(buf: &[[f32; 4]], cw: usize, ch: usize, fx: f32, fy: f32) -> [f32; 4] {
    if cw == 0 || ch == 0 {
        return [0.0; 4];
    }
    let cx = fx.clamp(0.0, (cw - 1) as f32);
    let cy = fy.clamp(0.0, (ch - 1) as f32);
    let x0 = cx.floor() as usize;
    let y0 = cy.floor() as usize;
    let x1 = (x0 + 1).min(cw - 1);
    let y1 = (y0 + 1).min(ch - 1);
    let tx = cx - x0 as f32;
    let ty = cy - y0 as f32;

    let p00 = buf[y0 * cw + x0];
    let p10 = buf[y0 * cw + x1];
    let p01 = buf[y1 * cw + x0];
    let p11 = buf[y1 * cw + x1];
    let mut out = [0.0_f32; 4];
    for c in 0..4 {
        let top = p00[c] + (p10[c] - p00[c]) * tx;
        let bot = p01[c] + (p11[c] - p01[c]) * tx;
        out[c] = top + (bot - top) * ty;
    }
    out
}

/// Applies a crisp or soft drop shadow beneath opaque pixels in `tiles`.
#[allow(clippy::too_many_arguments)]
pub fn apply_drop_shadow(
    tiles: &BTreeMap<TileCoord, TileId>,
    pool: &mut TilePool,
    canvas_size: (u32, u32),
    selection: Option<&SelectionMask>,
    offset_x: f32,
    offset_y: f32,
    blur_radius: f32,
    color_srgb: [f32; 4],
) -> Vec<TileDelta> {
    let radius = blur_radius.clamp(0.0, 48.0);
    let pad_blur = if radius <= 0.25 {
        0
    } else {
        (radius * 3.0).ceil() as u32
    };
    let ox = if offset_x.is_finite() {
        offset_x.abs().ceil().min(canvas_size.0 as f32) as u32
    } else {
        0
    };
    let oy = if offset_y.is_finite() {
        offset_y.abs().ceil().min(canvas_size.1 as f32) as u32
    } else {
        0
    };
    let pad_x = ox.saturating_add(pad_blur).saturating_add(1);
    let pad_y = oy.saturating_add(pad_blur).saturating_add(1);
    let Some((roi, orig)) = read_linear_roi(tiles, pool, canvas_size, pad_x, pad_y) else {
        return Vec::new();
    };
    let (cw, ch) = (roi.width as usize, roi.height as usize);

    // 1. Shift source alpha by (-offset_x, -offset_y) so shadow appears at +offset.
    let mut shifted_a = vec![0.0_f32; cw * ch];
    for y in 0..ch {
        let sy = y as f32 - offset_y;
        if sy < 0.0 || sy > (ch - 1) as f32 {
            continue;
        }
        for x in 0..cw {
            let sx = x as f32 - offset_x;
            if sx < 0.0 || sx > (cw - 1) as f32 {
                continue;
            }
            shifted_a[y * cw + x] =
                sample_linear_bilinear(&orig, cw, ch, sx, sy)[3].clamp(0.0, 1.0);
        }
    }

    // 2. Separable Gaussian blur on alpha when blur_radius > 0.25.
    let shadow_alpha = if radius <= 0.25 {
        shifted_a
    } else {
        let r_int = radius.ceil() as isize;
        let sigma = (radius * 0.5).max(0.5);
        let two_sigma2 = 2.0 * sigma * sigma;
        let mut kernel = Vec::with_capacity((r_int * 2 + 1) as usize);
        let mut k_sum = 0.0_f32;
        for d in -r_int..=r_int {
            let w = (-((d * d) as f32) / two_sigma2).exp();
            kernel.push(w);
            k_sum += w;
        }
        for w in &mut kernel {
            *w /= k_sum.max(1e-6);
        }

        let mut horiz = vec![0.0_f32; cw * ch];
        for y in 0..ch {
            let row = y * cw;
            for x in 0..cw {
                let mut acc = 0.0_f32;
                for (ki, &kw) in kernel.iter().enumerate() {
                    let sx = (x as isize + ki as isize - r_int).clamp(0, cw as isize - 1) as usize;
                    acc += shifted_a[row + sx] * kw;
                }
                horiz[row + x] = acc;
            }
        }
        let mut vert = vec![0.0_f32; cw * ch];
        for y in 0..ch {
            for x in 0..cw {
                let mut acc = 0.0_f32;
                for (ki, &kw) in kernel.iter().enumerate() {
                    let sy = (y as isize + ki as isize - r_int).clamp(0, ch as isize - 1) as usize;
                    acc += horiz[sy * cw + x] * kw;
                }
                vert[y * cw + x] = acc;
            }
        }
        vert
    };

    let sh_lin = [
        srgb_to_linear_f32(color_srgb[0]),
        srgb_to_linear_f32(color_srgb[1]),
        srgb_to_linear_f32(color_srgb[2]),
    ];
    let sh_alpha_mul = color_srgb[3].clamp(0.0, 1.0);

    let mut out = orig.clone();
    for i in 0..(cw * ch) {
        let sa = (shadow_alpha[i] * sh_alpha_mul).clamp(0.0, 1.0);
        if sa <= 1e-4 {
            continue;
        }
        let fg = orig[i];
        let fg_a = fg[3].clamp(0.0, 1.0);
        let inv_fg_a = 1.0 - fg_a;
        out[i] = [
            (fg[0] + sh_lin[0] * sa * inv_fg_a).clamp(0.0, 1.0),
            (fg[1] + sh_lin[1] * sa * inv_fg_a).clamp(0.0, 1.0),
            (fg[2] + sh_lin[2] * sa * inv_fg_a).clamp(0.0, 1.0),
            (fg_a + sa * inv_fg_a).clamp(0.0, 1.0),
        ];
    }

    commit_linear_roi_deltas(tiles, pool, roi, selection, &orig, &out)
}

/// Applies deterministic film grain / paper noise in sRGB space on pixels with `alpha > 0`.
pub fn apply_film_grain(
    tiles: &BTreeMap<TileCoord, TileId>,
    pool: &mut TilePool,
    canvas_size: (u32, u32),
    selection: Option<&SelectionMask>,
    amount: f32,
    monochrome: bool,
    seed: u32,
) -> Vec<TileDelta> {
    let amt = amount.clamp(0.0, 0.5);
    if amt <= 1e-4 || tiles.is_empty() || canvas_size.0 == 0 || canvas_size.1 == 0 {
        return Vec::new();
    }
    let (cw, ch) = (canvas_size.0 as usize, canvas_size.1 as usize);
    let mut touched_buffers = Vec::new();

    for (&coord, &tid) in tiles {
        let Some(arc) = pool.get(tid) else {
            continue;
        };
        let mut buf = (*arc).clone();
        let (ox, oy) = coord.pixel_origin();
        let mut changed = false;

        for ly in 0..TILE_SIZE {
            let py = oy + ly as i32;
            if py < 0 || py >= ch as i32 {
                continue;
            }
            for lx in 0..TILE_SIZE {
                let px = ox + lx as i32;
                if px < 0 || px >= cw as i32 {
                    continue;
                }
                if selection.is_some_and(|s| !s.is_selected(px as u32, py as u32)) {
                    continue;
                }
                let raw = buf.get_pixel(lx, ly);
                if raw[3] == 0 {
                    continue;
                }
                let a = u16_to_f32(raw[3]).clamp(0.0, 1.0);
                if a <= 1e-6 {
                    continue;
                }
                let inv_a = 1.0 / a;
                let sr = linear_to_srgb_f32(u16_to_f32(raw[0]) * inv_a);
                let sg = linear_to_srgb_f32(u16_to_f32(raw[1]) * inv_a);
                let sb = linear_to_srgb_f32(u16_to_f32(raw[2]) * inv_a);

                let n0 = hash_noise_signed(px as usize, py as usize, seed, 0) * amt;
                let (n1, n2) = if monochrome {
                    (n0, n0)
                } else {
                    (
                        hash_noise_signed(px as usize, py as usize, seed, 1) * amt,
                        hash_noise_signed(px as usize, py as usize, seed, 2) * amt,
                    )
                };

                let nr = (sr + n0).clamp(0.0, 1.0);
                let ng = (sg + n1).clamp(0.0, 1.0);
                let nb = (sb + n2).clamp(0.0, 1.0);
                let out_raw = [
                    f32_to_u16(srgb_to_linear_f32(nr) * a),
                    f32_to_u16(srgb_to_linear_f32(ng) * a),
                    f32_to_u16(srgb_to_linear_f32(nb) * a),
                    raw[3],
                ];
                if out_raw != raw {
                    buf.set_pixel(lx, ly, out_raw);
                    changed = true;
                }
            }
        }
        if changed {
            touched_buffers.push((coord, Some(tid), buf));
        }
    }

    let mut deltas = Vec::with_capacity(touched_buffers.len());
    for (coord, before, buf) in touched_buffers {
        let after = pool.insert(buf);
        if before != after {
            deltas.push(TileDelta {
                coord,
                before,
                after,
            });
        }
    }
    deltas
}

/// Applies horizontal or radial RGB chromatic aberration by shifting R and B channels.
pub fn apply_chromatic_aberration(
    tiles: &BTreeMap<TileCoord, TileId>,
    pool: &mut TilePool,
    canvas_size: (u32, u32),
    selection: Option<&SelectionMask>,
    shift_px: f32,
    radial: bool,
) -> Vec<TileDelta> {
    let shift = shift_px.clamp(-32.0, 32.0);
    if shift.abs() <= 1e-3 {
        return Vec::new();
    }
    let pad = shift.abs().ceil() as u32 + 1;
    let Some((roi, orig)) = read_linear_roi(tiles, pool, canvas_size, pad, pad) else {
        return Vec::new();
    };
    let (cw, ch) = (roi.width as usize, roi.height as usize);
    let mut out = orig.clone();
    let cx = (canvas_size.0 as f32) * 0.5;
    let cy = (canvas_size.1 as f32) * 0.5;
    let max_r = cx.hypot(cy).max(1.0);

    for y in 0..ch {
        let doc_y = (roi.y as f32) + (y as f32);
        for x in 0..cw {
            let doc_x = (roi.x as f32) + (x as f32);
            let (dx, dy) = if radial {
                let vx = doc_x - cx;
                let vy = doc_y - cy;
                let dist = vx.hypot(vy);
                if dist <= 1e-4 {
                    (0.0, 0.0)
                } else {
                    let scale = (dist / max_r) * shift;
                    (vx / dist * scale, vy / dist * scale)
                }
            } else {
                (shift, 0.0)
            };

            let pr = sample_linear_bilinear(&orig, cw, ch, (x as f32) - dx, (y as f32) - dy);
            let pg = orig[y * cw + x];
            let pb = sample_linear_bilinear(&orig, cw, ch, (x as f32) + dx, (y as f32) + dy);
            let a = pg[3].max(pr[3]).max(pb[3]).clamp(0.0, 1.0);
            out[y * cw + x] = [pr[0], pg[1], pb[2], a];
        }
    }

    commit_linear_roi_deltas(tiles, pool, roi, selection, &orig, &out)
}

/// Applies rotated halftone dot screening while preserving original hue and alpha.
pub fn apply_halftone_dots(
    tiles: &BTreeMap<TileCoord, TileId>,
    pool: &mut TilePool,
    canvas_size: (u32, u32),
    selection: Option<&SelectionMask>,
    cell_size: f32,
    contrast: f32,
    angle_deg: f32,
) -> Vec<TileDelta> {
    let Some((roi, orig)) = read_linear_roi(tiles, pool, canvas_size, 0, 0) else {
        return Vec::new();
    };
    let cell = cell_size.clamp(3.0, 32.0);
    let cont = contrast.clamp(0.0, 1.0);
    let (sin_a, cos_a) = angle_deg.to_radians().sin_cos();
    let (cw, ch) = (roi.width as usize, roi.height as usize);
    let mut out = orig.clone();

    for y in 0..ch {
        let doc_y = (roi.y as f32) + (y as f32);
        for x in 0..cw {
            let doc_x = (roi.x as f32) + (x as f32);
            let idx = y * cw + x;
            let px = orig[idx];
            let a = px[3].clamp(0.0, 1.0);
            if a <= 1e-4 {
                continue;
            }
            let inv_a = 1.0 / a;
            let sr = linear_to_srgb_f32(px[0] * inv_a);
            let sg = linear_to_srgb_f32(px[1] * inv_a);
            let sb = linear_to_srgb_f32(px[2] * inv_a);
            let lum = (0.2126 * sr + 0.7152 * sg + 0.0722 * sb).clamp(0.0, 1.0);

            // Rotate into dot grid space (document coordinates)
            let fx = doc_x + 0.5;
            let fy = doc_y + 0.5;
            let gx = (fx * cos_a + fy * sin_a) / cell;
            let gy = (-fx * sin_a + fy * cos_a) / cell;
            let dx = gx - gx.floor() - 0.5;
            let dy = gy - gy.floor() - 0.5;
            let dist = dx.hypot(dy); // 0 at center, ~0.707 at corner

            // Darker luminance => larger ink dot radius
            let ink_radius = (1.0 - lum).sqrt() * 0.56;
            let edge_aa = (1.0 / cell).max(0.06);
            let in_dot = ((ink_radius + edge_aa - dist) / (2.0 * edge_aa)).clamp(0.0, 1.0);

            // Blend smoothly between paper-bright and ink-darkened version of pixel
            let ink_r = sr * (1.0 - cont * 0.35);
            let ink_g = sg * (1.0 - cont * 0.35);
            let ink_b = sb * (1.0 - cont * 0.35);
            let paper_r = sr + (1.0 - sr) * cont * 0.75;
            let paper_g = sg + (1.0 - sg) * cont * 0.75;
            let paper_b = sb + (1.0 - sb) * cont * 0.75;
            let target_r = paper_r + (ink_r - paper_r) * in_dot;
            let target_g = paper_g + (ink_g - paper_g) * in_dot;
            let target_b = paper_b + (ink_b - paper_b) * in_dot;
            let blend = 0.5 + 0.5 * cont;
            let nr = (sr + (target_r - sr) * blend).clamp(0.0, 1.0);
            let ng = (sg + (target_g - sg) * blend).clamp(0.0, 1.0);
            let nb = (sb + (target_b - sb) * blend).clamp(0.0, 1.0);

            out[idx] = [
                srgb_to_linear_f32(nr) * a,
                srgb_to_linear_f32(ng) * a,
                srgb_to_linear_f32(nb) * a,
                a,
            ];
        }
    }

    commit_linear_roi_deltas(tiles, pool, roi, selection, &orig, &out)
}

#[inline]
const fn hex_srgb(r: u8, g: u8, b: u8) -> [f32; 4] {
    [
        (r as f32) / 255.0,
        (g as f32) / 255.0,
        (b as f32) / 255.0,
        1.0,
    ]
}

/// Localized labels and IDs shared by the desktop Gradient Map editors.
pub const GRADIENT_MAP_PRESETS: &[(&str, &str, &str)] = &[
    ("gradient_map_cyber_blue", "赛博蓝", "Cyber Blue"),
    ("gradient_map_retro_warm", "复古暖调", "Retro Warm"),
    ("gradient_map_angel_cyan", "天使青", "Angel Cyan"),
    ("gradient_map_mono_print", "单色印刷", "Mono Print"),
    ("gradient_map_acid_pop", "酸性波普", "Acid Pop"),
    ("gradient_map_skin_warm", "暖肤色", "Warm Skin"),
    ("gradient_map_sunset_glow", "落日余晖", "Sunset Glow"),
    ("gradient_map_twilight_dusk", "暮光", "Twilight Dusk"),
    ("gradient_map_anime_cool", "清冷动画", "Cool Anime"),
    ("gradient_map_sepia_film", "棕褐胶片", "Sepia Film"),
];

/// Curated poster-grade `GradientMap` presets for converting 3D white models into stylized anime/graphic palettes.
#[must_use]
pub fn poster_gradient_map_spec(preset: &str) -> Option<AdjustmentSpec> {
    match preset.trim().to_ascii_lowercase().as_str() {
        "gradient_map" | "gradient_map_cyber_blue" | "cyber_blue" => {
            Some(AdjustmentSpec::GradientMap {
                stops: vec![
                    (0.00, hex_srgb(7, 11, 26)),
                    (0.38, hex_srgb(29, 78, 216)),
                    (0.75, hex_srgb(56, 189, 248)),
                    (1.00, hex_srgb(248, 250, 252)),
                ],
            })
        }
        "gradient_map_retro_warm" | "retro_warm" => Some(AdjustmentSpec::GradientMap {
            stops: vec![
                (0.00, hex_srgb(30, 20, 16)),
                (0.42, hex_srgb(185, 56, 44)),
                (0.78, hex_srgb(245, 158, 11)),
                (1.00, hex_srgb(255, 247, 230)),
            ],
        }),
        "gradient_map_angel_cyan" | "angel_cyan" => Some(AdjustmentSpec::GradientMap {
            stops: vec![
                (0.00, hex_srgb(30, 58, 138)),
                (0.45, hex_srgb(14, 165, 233)),
                (0.80, hex_srgb(254, 240, 138)),
                (1.00, hex_srgb(255, 255, 255)),
            ],
        }),
        "gradient_map_mono_print" | "mono_print" => Some(AdjustmentSpec::GradientMap {
            stops: vec![
                (0.00, hex_srgb(15, 23, 42)),
                (0.55, hex_srgb(100, 116, 139)),
                (1.00, hex_srgb(241, 245, 249)),
            ],
        }),
        "gradient_map_acid_pop" | "acid_pop" => Some(AdjustmentSpec::GradientMap {
            stops: vec![
                (0.00, hex_srgb(30, 16, 56)),
                (0.45, hex_srgb(236, 72, 153)),
                (0.80, hex_srgb(190, 242, 100)),
                (1.00, hex_srgb(255, 255, 255)),
            ],
        }),
        "gradient_map_skin_warm" | "skin_warm" => Some(AdjustmentSpec::GradientMap {
            stops: vec![
                (0.00, hex_srgb(58, 28, 36)),
                (0.32, hex_srgb(168, 76, 70)),
                (0.66, hex_srgb(238, 174, 146)),
                (0.92, hex_srgb(255, 232, 214)),
                (1.00, hex_srgb(255, 249, 244)),
            ],
        }),
        "gradient_map_sunset_glow" | "sunset_glow" => Some(AdjustmentSpec::GradientMap {
            stops: vec![
                (0.00, hex_srgb(28, 18, 52)),
                (0.35, hex_srgb(156, 44, 88)),
                (0.70, hex_srgb(246, 134, 72)),
                (1.00, hex_srgb(255, 244, 198)),
            ],
        }),
        "gradient_map_twilight_dusk" | "twilight_dusk" => Some(AdjustmentSpec::GradientMap {
            stops: vec![
                (0.00, hex_srgb(16, 20, 46)),
                (0.40, hex_srgb(74, 62, 142)),
                (0.75, hex_srgb(168, 132, 212)),
                (1.00, hex_srgb(244, 232, 255)),
            ],
        }),
        "gradient_map_anime_cool" | "anime_cool" => Some(AdjustmentSpec::GradientMap {
            stops: vec![
                (0.00, hex_srgb(24, 34, 68)),
                (0.42, hex_srgb(88, 126, 178)),
                (0.78, hex_srgb(196, 224, 242)),
                (1.00, hex_srgb(252, 254, 255)),
            ],
        }),
        "gradient_map_sepia_film" | "sepia_film" => Some(AdjustmentSpec::GradientMap {
            stops: vec![
                (0.00, hex_srgb(34, 22, 16)),
                (0.45, hex_srgb(138, 96, 62)),
                (0.82, hex_srgb(224, 192, 148)),
                (1.00, hex_srgb(252, 244, 228)),
            ],
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_square_layer(pool: &mut TilePool) -> BTreeMap<TileCoord, TileId> {
        let mut buf = TileBuffer::default();
        for y in 20..44 {
            for x in 20..44 {
                buf.set_pixel(
                    x,
                    y,
                    [
                        f32_to_u16(0.5),
                        f32_to_u16(0.4),
                        f32_to_u16(0.3),
                        f32_to_u16(1.0),
                    ],
                );
            }
        }
        let mut tiles = BTreeMap::new();
        if let Some(tid) = pool.insert(buf) {
            tiles.insert(TileCoord { x: 0, y: 0 }, tid);
        }
        tiles
    }

    #[test]
    fn poster_filters_produce_deterministic_non_empty_deltas() {
        let mut pool = TilePool::new();
        let tiles = make_square_layer(&mut pool);
        let size = (64, 64);

        let d_shadow = apply_drop_shadow(
            &tiles,
            &mut pool,
            size,
            None,
            4.0,
            4.0,
            2.0,
            [0.0, 0.0, 0.0, 0.8],
        );
        assert!(!d_shadow.is_empty());

        let d_grain1 = apply_film_grain(&tiles, &mut pool, size, None, 0.15, true, 42);
        let d_grain2 = apply_film_grain(&tiles, &mut pool, size, None, 0.15, true, 42);
        assert!(!d_grain1.is_empty());
        assert_eq!(
            pool.get(d_grain1[0].after.unwrap()).unwrap().as_ref(),
            pool.get(d_grain2[0].after.unwrap()).unwrap().as_ref()
        );

        let d_ca = apply_chromatic_aberration(&tiles, &mut pool, size, None, 3.0, false);
        assert!(!d_ca.is_empty());

        let d_ht = apply_halftone_dots(&tiles, &mut pool, size, None, 6.0, 0.8, 30.0);
        assert!(!d_ht.is_empty());

        assert!(poster_gradient_map_spec("gradient_map_cyber_blue").is_some());
        assert!(poster_gradient_map_spec("gradient_map_retro_warm").is_some());
        assert!(poster_gradient_map_spec("gradient_map_angel_cyan").is_some());
        assert!(poster_gradient_map_spec("gradient_map_mono_print").is_some());
        assert!(poster_gradient_map_spec("gradient_map_acid_pop").is_some());
    }
}
