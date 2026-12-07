use std::collections::BTreeMap;

use saier_command::TileDelta;
use saier_scene::{
    build_curve_lut, f32_to_u16, linear_to_srgb_u8, sample_curve_lut, srgb_u8_to_linear,
    u16_to_f32, SelectionMask, TileBuffer, TileCoord, TileId, TilePool, TILE_SIZE,
};

#[inline]
fn linear_to_srgb_f32(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

#[inline]
fn srgb_to_linear_f32(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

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
        let mut buf = (**arc).clone();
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

fn read_linear_canvas(
    tiles: &BTreeMap<TileCoord, TileId>,
    pool: &TilePool,
    canvas_size: (u32, u32),
) -> Vec<[f32; 4]> {
    let (cw, ch) = canvas_size;
    let mut img = vec![[0.0_f32; 4]; (cw as usize) * (ch as usize)];
    for (&coord, &tid) in tiles {
        let Some(tile) = pool.get(tid) else {
            continue;
        };
        let (ox, oy) = coord.pixel_origin();
        let src = tile.as_pixels();
        for ly in 0..TILE_SIZE as i32 {
            let py = oy + ly;
            if py < 0 || py >= ch as i32 {
                continue;
            }
            for lx in 0..TILE_SIZE as i32 {
                let px = ox + lx;
                if px < 0 || px >= cw as i32 {
                    continue;
                }
                let raw = src[(ly as usize) * (TILE_SIZE as usize) + (lx as usize)];
                if raw[3] == 0 {
                    continue;
                }
                img[(py as usize) * (cw as usize) + (px as usize)] = [
                    u16_to_f32(raw[0]),
                    u16_to_f32(raw[1]),
                    u16_to_f32(raw[2]),
                    u16_to_f32(raw[3]),
                ];
            }
        }
    }
    img
}

fn commit_linear_canvas_deltas(
    tiles: &BTreeMap<TileCoord, TileId>,
    pool: &mut TilePool,
    canvas_size: (u32, u32),
    selection: Option<&SelectionMask>,
    orig: &[[f32; 4]],
    edited: &[[f32; 4]],
) -> Vec<TileDelta> {
    let (cw, ch) = canvas_size;
    let max_tx = cw.div_ceil(TILE_SIZE) as i32;
    let max_ty = ch.div_ceil(TILE_SIZE) as i32;
    let mut deltas = Vec::new();

    for ty in 0..max_ty {
        for tx in 0..max_tx {
            let coord = TileCoord { x: tx, y: ty };
            let (ox, oy) = coord.pixel_origin();
            let before = tiles.get(&coord).copied();
            let mut tile = TileBuffer::new_empty();
            let mut any_non_zero = false;
            let mut changed = false;

            for ly in 0..TILE_SIZE as i32 {
                let py = oy + ly;
                if py < 0 || py >= ch as i32 {
                    continue;
                }
                for lx in 0..TILE_SIZE as i32 {
                    let px = ox + lx;
                    if px < 0 || px >= cw as i32 {
                        continue;
                    }
                    let idx = (py as usize) * (cw as usize) + (px as usize);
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
    if tiles.is_empty() || canvas_size.0 == 0 || canvas_size.1 == 0 {
        return Vec::new();
    }
    let (cw, ch) = (canvas_size.0 as usize, canvas_size.1 as usize);
    let orig = read_linear_canvas(tiles, pool, canvas_size);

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

    commit_linear_canvas_deltas(tiles, pool, canvas_size, selection, &orig, &blurred)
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
    if tiles.is_empty() || canvas_size.0 == 0 || canvas_size.1 == 0 {
        return Vec::new();
    }
    let (cw, ch) = (canvas_size.0 as usize, canvas_size.1 as usize);
    let orig = read_linear_canvas(tiles, pool, canvas_size);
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

    commit_linear_canvas_deltas(tiles, pool, canvas_size, selection, &orig, &out)
}
