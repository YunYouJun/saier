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

fn filter_thread_count(work_units: usize) -> usize {
    if work_units < 4 {
        return 1;
    }
    std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(8)
        .min(work_units)
}

fn map_layer_pixels<F>(
    tiles: &BTreeMap<TileCoord, TileId>,
    pool: &mut TilePool,
    canvas_size: (u32, u32),
    selection: Option<&SelectionMask>,
    f: F,
) -> Vec<TileDelta>
where
    F: Fn([f32; 3]) -> [f32; 3] + Sync,
{
    let (cw, ch) = canvas_size;
    let coords_tids: Vec<(TileCoord, TileId)> = tiles.iter().map(|(&c, &t)| (c, t)).collect();
    if coords_tids.is_empty() {
        return Vec::new();
    }

    const TILE_BATCH: usize = 64;
    let mut deltas = Vec::new();
    for batch in coords_tids.chunks(TILE_BATCH) {
        let items: Vec<(TileCoord, TileId, std::sync::Arc<TileBuffer>)> = batch
            .iter()
            .filter_map(|&(coord, tid)| pool.get(tid).map(|arc| (coord, tid, arc)))
            .collect();
        if items.is_empty() {
            continue;
        }

        let process_tile = |(coord, tid, arc): &(TileCoord, TileId, std::sync::Arc<TileBuffer>)| {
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
            changed.then_some((*coord, Some(*tid), buf))
        };

        let touched_buffers: Vec<(TileCoord, Option<TileId>, TileBuffer)> = if items.len() >= 4 {
            let threads = filter_thread_count(items.len());
            if threads > 1 {
                let chunk_len = items.len().div_ceil(threads);
                let mut partials: Vec<Vec<(TileCoord, Option<TileId>, TileBuffer)>> =
                    Vec::with_capacity(threads);
                let proc_ref = &process_tile;
                std::thread::scope(|s| {
                    let handles: Vec<_> = items
                        .chunks(chunk_len)
                        .map(|chunk| {
                            s.spawn(move || chunk.iter().filter_map(proc_ref).collect::<Vec<_>>())
                        })
                        .collect();
                    for h in handles {
                        partials.push(h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)));
                    }
                });
                partials.into_iter().flatten().collect()
            } else {
                items.iter().filter_map(&process_tile).collect()
            }
        } else {
            items.iter().filter_map(&process_tile).collect()
        };

        drop(items);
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
    let lut = saier_scene::LevelsLut::new(black, gamma, white);
    map_layer_pixels(tiles, pool, canvas_size, selection, |[r, g, b]| {
        [lut.sample(r), lut.sample(g), lut.sample(b)]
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
    let mut coords: Vec<(TileCoord, Option<TileId>)> = Vec::new();
    for ty in min_ty..max_ty {
        for tx in min_tx..max_tx {
            let coord = TileCoord { x: tx, y: ty };
            let before = tiles.get(&coord).copied();
            coords.push((coord, before));
        }
    }

    let roi_x0 = roi.x as i32;
    let roi_y0 = roi.y as i32;
    let roi_x1 = (roi.x + roi.width) as i32;
    let roi_y1 = (roi.y + roi.height) as i32;

    let pack_tile = |(coord, before): &(TileCoord, Option<TileId>)| {
        let (ox, oy) = coord.pixel_origin();
        let ly0 = (roi_y0 - oy).max(0) as u32;
        let ly1 = (roi_y1 - oy).clamp(0, TILE_SIZE as i32) as u32;
        let lx0 = (roi_x0 - ox).max(0) as u32;
        let lx1 = (roi_x1 - ox).clamp(0, TILE_SIZE as i32) as u32;
        if lx0 >= lx1 || ly0 >= ly1 {
            return None;
        }

        // First scan read-only to skip allocating a TileBuffer for untouched tiles.
        let mut changed = false;
        'check: for ly in ly0..ly1 {
            let py = (oy + ly as i32) as u32;
            let row_base = ((py - roi.y) as usize) * rw;
            for lx in lx0..lx1 {
                let px = (ox + lx as i32) as u32;
                let idx = row_base + ((px - roi.x) as usize);
                let src_px = orig[idx];
                let dst_px = if selection.is_some_and(|s| !s.is_selected(px, py)) {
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
                    break 'check;
                }
            }
        }
        if !changed {
            return None;
        }

        let mut tile = TileBuffer::new_empty();
        let mut any_non_zero = false;
        for ly in ly0..ly1 {
            let py = (oy + ly as i32) as u32;
            let row_base = ((py - roi.y) as usize) * rw;
            for lx in lx0..lx1 {
                let px = (ox + lx as i32) as u32;
                let idx = row_base + ((px - roi.x) as usize);
                let dst_px = if selection.is_some_and(|s| !s.is_selected(px, py)) {
                    orig[idx]
                } else {
                    edited[idx]
                };
                if dst_px[3] > 1e-5 {
                    any_non_zero = true;
                    tile.set_pixel(
                        lx,
                        ly,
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
        Some((*coord, *before, any_non_zero.then_some(tile)))
    };

    type PackedTile = (TileCoord, Option<TileId>, Option<TileBuffer>);

    let packed: Vec<PackedTile> = if coords.len() >= 4 {
        let threads = filter_thread_count(coords.len());
        if threads > 1 {
            let chunk_len = coords.len().div_ceil(threads);
            let mut partials: Vec<Vec<PackedTile>> = Vec::with_capacity(threads);
            let pack_ref = &pack_tile;
            std::thread::scope(|s| {
                let handles: Vec<_> = coords
                    .chunks(chunk_len)
                    .map(|chunk| {
                        s.spawn(move || chunk.iter().filter_map(pack_ref).collect::<Vec<_>>())
                    })
                    .collect();
                for h in handles {
                    partials.push(h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)));
                }
            });
            partials.into_iter().flatten().collect()
        } else {
            coords.iter().filter_map(&pack_tile).collect()
        }
    } else {
        coords.iter().filter_map(&pack_tile).collect()
    };

    let mut deltas = Vec::with_capacity(packed.len());
    for (coord, before, tile_opt) in packed {
        let after = tile_opt.and_then(|tile| pool.insert(tile));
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

const EDT_INF: f32 = 1e20;

fn edt_1d(f: &[f32], d: &mut [f32], v: &mut [usize], z: &mut [f64]) {
    let n = f.len();
    if n == 0 {
        return;
    }
    let inf_f64 = f64::from(EDT_INF);
    let mut k = 0usize;
    v[0] = 0;
    z[0] = f64::NEG_INFINITY;
    z[1] = f64::INFINITY;
    for q in 1..n {
        let fq = f64::from(f[q]);
        if fq >= inf_f64 {
            continue;
        }
        if f64::from(f[v[k]]) >= inf_f64 {
            v[k] = q;
            continue;
        }
        let qf = q as f64;
        let mut s = f64::NEG_INFINITY;
        loop {
            let vk = v[k];
            let vkf = vk as f64;
            let fvk = f64::from(f[vk]);
            let cand = ((fq - fvk) + (qf - vkf) * (qf + vkf)) / (2.0 * (qf - vkf));
            if cand > z[k] {
                s = cand;
                break;
            }
            if k == 0 {
                break;
            }
            k -= 1;
        }
        if s == f64::NEG_INFINITY {
            v[0] = q;
            z[0] = f64::NEG_INFINITY;
            z[1] = f64::INFINITY;
        } else {
            k += 1;
            v[k] = q;
            z[k] = s;
            z[k + 1] = f64::INFINITY;
        }
    }
    if f64::from(f[v[0]]) >= inf_f64 {
        d.fill(EDT_INF);
        return;
    }
    let mut k = 0usize;
    for (q, dst) in d.iter_mut().enumerate() {
        let qf = q as f64;
        while z[k + 1] < qf {
            k += 1;
        }
        let diff = qf - (v[k] as f64);
        *dst = (diff * diff + f64::from(f[v[k]])) as f32;
    }
}

/// Exact 2D squared Euclidean Distance Transform (Felzenszwalb & Huttenlocher, `O(W*H)`).
fn edt_2d_sq(seed_fn: impl Fn(usize) -> bool, cw: usize, ch: usize) -> Vec<f32> {
    let len = cw * ch;
    let mut grid = vec![EDT_INF; len];
    for (idx, dst) in grid.iter_mut().enumerate() {
        if seed_fn(idx) {
            *dst = 0.0;
        }
    }
    if cw == 0 || ch == 0 {
        return grid;
    }
    let threads = if len >= 65_536 {
        filter_thread_count(cw.min(ch))
    } else {
        1
    };

    // Pass 1: horizontal 1D EDT on each row.
    if threads > 1 {
        let band_rows = ch.div_ceil(threads);
        std::thread::scope(|s| {
            for band in grid.chunks_mut(band_rows * cw) {
                s.spawn(move || {
                    let mut f = vec![0.0_f32; cw];
                    let mut v = vec![0usize; cw];
                    let mut z = vec![0.0_f64; cw + 1];
                    for row in band.chunks_exact_mut(cw) {
                        f.copy_from_slice(row);
                        edt_1d(&f, row, &mut v, &mut z);
                    }
                });
            }
        });
    } else {
        let mut f = vec![0.0_f32; cw];
        let mut v = vec![0usize; cw];
        let mut z = vec![0.0_f64; cw + 1];
        for row in grid.chunks_exact_mut(cw) {
            f.copy_from_slice(row);
            edt_1d(&f, row, &mut v, &mut z);
        }
    }

    // Pass 2: vertical 1D EDT in bounded column batches written back in-place into `grid`.
    // Each column only depends on itself, so batches scatter back without allocating a second grid.
    if threads > 1 {
        let batch_cols = (threads * 32).min(cw);
        let band_rows = ch.div_ceil(threads);
        let mut batch_x0 = 0usize;
        while batch_x0 < cw {
            let batch_x1 = (batch_x0 + batch_cols).min(cw);
            let cols_in_batch = batch_x1 - batch_x0;
            let chunk_cols = cols_in_batch.div_ceil(threads);
            let col_grid = &grid;
            let mut strips: Vec<(usize, usize, Vec<f32>)> = Vec::with_capacity(threads);
            std::thread::scope(|s| {
                let handles: Vec<_> = (batch_x0..batch_x1)
                    .step_by(chunk_cols)
                    .map(|x0| {
                        let x1 = (x0 + chunk_cols).min(batch_x1);
                        s.spawn(move || {
                            let width_b = x1 - x0;
                            let mut strip = vec![0.0_f32; width_b * ch];
                            let mut f = vec![0.0_f32; ch];
                            let mut d = vec![0.0_f32; ch];
                            let mut v = vec![0usize; ch];
                            let mut z = vec![0.0_f64; ch + 1];
                            for lx in 0..width_b {
                                let x = x0 + lx;
                                for y in 0..ch {
                                    f[y] = col_grid[y * cw + x];
                                }
                                edt_1d(&f, &mut d, &mut v, &mut z);
                                let dst_col = &mut strip[lx * ch..(lx + 1) * ch];
                                dst_col.copy_from_slice(&d);
                            }
                            (x0, x1, strip)
                        })
                    })
                    .collect();
                for h in handles {
                    strips.push(h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)));
                }
            });
            let strips_ref = &strips;
            std::thread::scope(|s| {
                for (band_idx, out_band) in grid.chunks_mut(band_rows * cw).enumerate() {
                    let y_start = band_idx * band_rows;
                    s.spawn(move || {
                        for (dy, out_row) in out_band.chunks_exact_mut(cw).enumerate() {
                            let y = y_start + dy;
                            for (x0, x1, strip) in strips_ref {
                                let width_b = x1 - x0;
                                for lx in 0..width_b {
                                    out_row[x0 + lx] = strip[lx * ch + y];
                                }
                            }
                        }
                    });
                }
            });
            batch_x0 = batch_x1;
        }
    } else {
        let mut f = vec![0.0_f32; ch];
        let mut d = vec![0.0_f32; ch];
        let mut v = vec![0usize; ch];
        let mut z = vec![0.0_f64; ch + 1];
        for x in 0..cw {
            for y in 0..ch {
                f[y] = grid[y * cw + x];
            }
            edt_1d(&f, &mut d, &mut v, &mut z);
            for y in 0..ch {
                grid[y * cw + x] = d[y];
            }
        }
    }
    grid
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
    let r_u = r_int as usize;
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

    let threads = if cw * ch >= 65_536 {
        filter_thread_count(ch)
    } else {
        1
    };

    let blur_h_row = |src_row: &[[f32; 4]], dst_row: &mut [[f32; 4]]| {
        if cw > r_u * 2 {
            for (x, dst) in dst_row.iter_mut().enumerate().take(r_u) {
                let mut acc = [0.0_f32; 4];
                for (k_i, &kw) in kernel.iter().enumerate() {
                    let sx = (x as isize + k_i as isize - r_int).clamp(0, cw as isize - 1) as usize;
                    let p = src_row[sx];
                    acc[0] += p[0] * kw;
                    acc[1] += p[1] * kw;
                    acc[2] += p[2] * kw;
                    acc[3] += p[3] * kw;
                }
                *dst = acc;
            }
            for x in r_u..(cw - r_u) {
                let src_win = &src_row[(x - r_u)..=(x + r_u)];
                let mut acc = [0.0_f32; 4];
                for (&p, &kw) in src_win.iter().zip(kernel.iter()) {
                    acc[0] += p[0] * kw;
                    acc[1] += p[1] * kw;
                    acc[2] += p[2] * kw;
                    acc[3] += p[3] * kw;
                }
                dst_row[x] = acc;
            }
            for (x, dst) in dst_row.iter_mut().enumerate().skip(cw - r_u) {
                let mut acc = [0.0_f32; 4];
                for (k_i, &kw) in kernel.iter().enumerate() {
                    let sx = (x as isize + k_i as isize - r_int).clamp(0, cw as isize - 1) as usize;
                    let p = src_row[sx];
                    acc[0] += p[0] * kw;
                    acc[1] += p[1] * kw;
                    acc[2] += p[2] * kw;
                    acc[3] += p[3] * kw;
                }
                *dst = acc;
            }
        } else {
            for (x, dst) in dst_row.iter_mut().enumerate() {
                let mut acc = [0.0_f32; 4];
                for (k_i, &kw) in kernel.iter().enumerate() {
                    let sx = (x as isize + k_i as isize - r_int).clamp(0, cw as isize - 1) as usize;
                    let p = src_row[sx];
                    acc[0] += p[0] * kw;
                    acc[1] += p[1] * kw;
                    acc[2] += p[2] * kw;
                    acc[3] += p[3] * kw;
                }
                *dst = acc;
            }
        }
    };

    let mut horiz = vec![[0.0_f32; 4]; cw * ch];
    if threads > 1 {
        let band_rows = ch.div_ceil(threads);
        std::thread::scope(|s| {
            for (band_idx, dst_band) in horiz.chunks_mut(band_rows * cw).enumerate() {
                let y_start = band_idx * band_rows;
                let src_band = &orig[y_start * cw..y_start * cw + dst_band.len()];
                s.spawn(move || {
                    for (sr, dr) in src_band.chunks_exact(cw).zip(dst_band.chunks_exact_mut(cw)) {
                        blur_h_row(sr, dr);
                    }
                });
            }
        });
    } else {
        for (sr, dr) in orig.chunks_exact(cw).zip(horiz.chunks_exact_mut(cw)) {
            blur_h_row(sr, dr);
        }
    }

    let mut blurred = vec![[0.0_f32; 4]; cw * ch];
    let blur_v_row = |y: usize, dst_row: &mut [[f32; 4]], horiz_ref: &[[f32; 4]]| {
        if y >= r_u && y + r_u < ch {
            dst_row.fill([0.0_f32; 4]);
            for (k_i, &kw) in kernel.iter().enumerate() {
                let sy = y + k_i - r_u;
                let src_row = &horiz_ref[sy * cw..(sy + 1) * cw];
                for (acc, &p) in dst_row.iter_mut().zip(src_row.iter()) {
                    acc[0] += p[0] * kw;
                    acc[1] += p[1] * kw;
                    acc[2] += p[2] * kw;
                    acc[3] += p[3] * kw;
                }
            }
        } else {
            dst_row.fill([0.0_f32; 4]);
            for (k_i, &kw) in kernel.iter().enumerate() {
                let sy = (y as isize + k_i as isize - r_int).clamp(0, ch as isize - 1) as usize;
                let src_row = &horiz_ref[sy * cw..(sy + 1) * cw];
                for (acc, &p) in dst_row.iter_mut().zip(src_row.iter()) {
                    acc[0] += p[0] * kw;
                    acc[1] += p[1] * kw;
                    acc[2] += p[2] * kw;
                    acc[3] += p[3] * kw;
                }
            }
        }
    };

    if threads > 1 {
        let band_rows = ch.div_ceil(threads);
        let horiz_ref = &horiz;
        std::thread::scope(|s| {
            for (band_idx, dst_band) in blurred.chunks_mut(band_rows * cw).enumerate() {
                let y_start = band_idx * band_rows;
                s.spawn(move || {
                    for (dy, dr) in dst_band.chunks_exact_mut(cw).enumerate() {
                        blur_v_row(y_start + dy, dr, horiz_ref);
                    }
                });
            }
        });
    } else {
        for (y, dr) in blurred.chunks_exact_mut(cw).enumerate() {
            blur_v_row(y, dr, &horiz);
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
    let r2_skip = (radius + 1e-3) * (radius + 1e-3);

    let outline_lin = [
        srgb_to_linear_f32(color_srgb[0]),
        srgb_to_linear_f32(color_srgb[1]),
        srgb_to_linear_f32(color_srgb[2]),
    ];
    let outline_alpha_max = color_srgb[3].clamp(0.0, 1.0);

    // Build an 8x8 block max-alpha pyramid from weighted non-unit pixels only (0.01 < a < 1.0 - 1e-6).
    // Truly opaque pixels (a >= 1.0 - 1e-6) are handled exactly by `dist2_full_opaque`;
    // near-opaque pixels such as 65500/65535 stay in the weighted search so their alpha is preserved.
    const FULL_OPAQUE_ALPHA: f32 = 1.0 - 1e-6;
    const BLOCK: usize = 8;
    let bw = cw.div_ceil(BLOCK);
    let bh = ch.div_ceil(BLOCK);
    let mut block_max = vec![0.0_f32; bw * bh];
    let mut has_full_opaque = false;
    let mut has_weighted = false;
    let mut has_non_opaque = false;
    for y in 0..ch {
        let by_row = (y / BLOCK) * bw;
        let row_off = y * cw;
        for x in 0..cw {
            let a = orig[row_off + x][3];
            if a < 0.999 {
                has_non_opaque = true;
            }
            if a >= FULL_OPAQUE_ALPHA {
                has_full_opaque = true;
            } else if a > 0.01 {
                has_weighted = true;
                let bi = by_row + (x / BLOCK);
                if a > block_max[bi] {
                    block_max[bi] = a;
                }
            }
        }
    }
    if !has_non_opaque || (!has_full_opaque && !has_weighted) {
        return Vec::new();
    }

    // Exact squared Euclidean distance to any non-trivial pixel (a > 0.01) and fully opaque pixels.
    let (dist2_any, dist2_opaque_opt): (Vec<f32>, Option<Vec<f32>>) =
        match (has_full_opaque, has_weighted) {
            (true, false) => {
                let d = edt_2d_sq(|i| orig[i][3] >= FULL_OPAQUE_ALPHA, cw, ch);
                (d, None)
            }
            (false, true) => {
                let d = edt_2d_sq(|i| orig[i][3] > 0.01, cw, ch);
                (d, None)
            }
            (true, true) => (
                edt_2d_sq(|i| orig[i][3] > 0.01, cw, ch),
                Some(edt_2d_sq(|i| orig[i][3] >= FULL_OPAQUE_ALPHA, cw, ch)),
            ),
            (false, false) => unreachable!(),
        };

    let r_full = radius - 0.5;
    let r_full2 = (r_full - 1e-4) * (r_full - 1e-4);

    let mut out = orig.clone();
    let threads = if cw * ch >= 65_536 {
        filter_thread_count(ch)
    } else {
        1
    };
    let orig_ref = &orig;
    let dist2_any_ref = &dist2_any;
    let dist2_opaque_ref = dist2_opaque_opt.as_deref();
    let block_max_ref = &block_max;

    let process_band = |y_start: usize, out_band: &mut [[f32; 4]]| {
        let ch_i = ch as isize;
        let cw_i = cw as isize;
        for (row_local, out_row) in out_band.chunks_exact_mut(cw).enumerate() {
            let y = y_start + row_local;
            let yi = y as isize;
            let row_base = y * cw;
            let y0 = (yi - r_ceil).max(0);
            let y1 = (yi + r_ceil).min(ch_i - 1);
            let b_y0 = (y0 as usize) / BLOCK;
            let b_y1 = (y1 as usize) / BLOCK;
            for (x, out_px) in out_row.iter_mut().enumerate().take(cw) {
                let idx = row_base + x;
                let src_px = orig_ref[idx];
                let src_a = src_px[3].clamp(0.0, 1.0);
                if src_a >= 0.999 || dist2_any_ref[idx] > r2_skip {
                    continue;
                }
                let d2_op = if has_full_opaque {
                    dist2_opaque_ref.unwrap_or(dist2_any_ref)[idx]
                } else {
                    EDT_INF
                };
                let mut max_neighbor_a = if d2_op <= r2_skip {
                    let dist = d2_op.sqrt();
                    if dist <= radius {
                        (radius + 0.5 - dist).clamp(0.0, 1.0)
                    } else {
                        0.0
                    }
                } else {
                    0.0
                };
                if max_neighbor_a == 0.0 && src_a > 0.01 {
                    max_neighbor_a = src_a;
                }
                if has_weighted && max_neighbor_a < FULL_OPAQUE_ALPHA {
                    let xi = x as isize;
                    let x0 = (xi - r_ceil).max(0);
                    let x1 = (xi + r_ceil).min(cw_i - 1);
                    let b_x0 = (x0 as usize) / BLOCK;
                    let b_x1 = (x1 as usize) / BLOCK;

                    // Pass A: exact O(1) contribution for any block wholly inside `dist <= radius - 0.5`.
                    for by in b_y0..=b_y1 {
                        let by0 = (by * BLOCK) as isize;
                        let by1 = (((by + 1) * BLOCK).min(ch) - 1) as isize;
                        let dy_far = (yi - by0).abs().max((yi - by1).abs());
                        let dy_far2 = dy_far * dy_far;
                        if (dy_far2 as f32) > r_full2 {
                            continue;
                        }
                        let bm_row = by * bw;
                        for bx in b_x0..=b_x1 {
                            let bmax = block_max_ref[bm_row + bx];
                            if bmax <= max_neighbor_a {
                                continue;
                            }
                            let bx0 = (bx * BLOCK) as isize;
                            let bx1 = (((bx + 1) * BLOCK).min(cw) - 1) as isize;
                            let dx_far = (xi - bx0).abs().max((xi - bx1).abs());
                            if ((dx_far * dx_far + dy_far2) as f32) <= r_full2 {
                                max_neighbor_a = bmax;
                            }
                        }
                    }

                    // Pass B: boundary blocks whose upper bound can still beat `max_neighbor_a`.
                    if max_neighbor_a < FULL_OPAQUE_ALPHA {
                        for by in b_y0..=b_y1 {
                            let by0 = (by * BLOCK) as isize;
                            let by1 = (((by + 1) * BLOCK).min(ch) - 1) as isize;
                            let dy_b = if yi < by0 {
                                by0 - yi
                            } else if yi > by1 {
                                yi - by1
                            } else {
                                0
                            };
                            let dy_b2 = dy_b * dy_b;
                            let ny0 = by0.max(y0);
                            let ny1 = by1.min(y1);
                            let bm_row = by * bw;
                            for bx in b_x0..=b_x1 {
                                let bmax = block_max_ref[bm_row + bx];
                                if bmax <= 0.01 || bmax <= max_neighbor_a {
                                    continue;
                                }
                                let bx0 = (bx * BLOCK) as isize;
                                let bx1 = (((bx + 1) * BLOCK).min(cw) - 1) as isize;
                                let dx_b = if xi < bx0 {
                                    bx0 - xi
                                } else if xi > bx1 {
                                    xi - bx1
                                } else {
                                    0
                                };
                                let min_d2 = (dx_b * dx_b + dy_b2) as f32;
                                if min_d2 > r2_skip {
                                    continue;
                                }
                                let block_upper =
                                    bmax * (radius + 0.5 - min_d2.sqrt()).clamp(0.0, 1.0);
                                if block_upper <= max_neighbor_a {
                                    continue;
                                }
                                let nx0 = bx0.max(x0);
                                let nx1 = bx1.min(x1);
                                'block_scan: for ny in ny0..=ny1 {
                                    let dy = (ny - yi) as f32;
                                    let dy2 = dy * dy;
                                    if dy2 > r2_skip {
                                        continue;
                                    }
                                    let nrow = (ny as usize) * cw;
                                    for nx in nx0..=nx1 {
                                        let na = orig_ref[nrow + (nx as usize)][3];
                                        if na <= 0.01
                                            || na >= FULL_OPAQUE_ALPHA
                                            || na <= max_neighbor_a
                                        {
                                            continue;
                                        }
                                        let dx = (nx - xi) as f32;
                                        let d2 = dx * dx + dy2;
                                        if d2 > r2_skip {
                                            continue;
                                        }
                                        let feather = if d2 <= r_full2 {
                                            na
                                        } else {
                                            let dist = d2.sqrt();
                                            if dist <= radius {
                                                (radius + 0.5 - dist).clamp(0.0, 1.0) * na
                                            } else {
                                                continue;
                                            }
                                        };
                                        if feather > max_neighbor_a {
                                            max_neighbor_a = feather;
                                            if max_neighbor_a >= block_upper - 1e-6 {
                                                break 'block_scan;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                let halo_a = (max_neighbor_a * outline_alpha_max).clamp(0.0, 1.0);
                if halo_a > 1e-4 {
                    let inv_src_a = 1.0 - src_a;
                    let bg_r = outline_lin[0] * halo_a;
                    let bg_g = outline_lin[1] * halo_a;
                    let bg_b = outline_lin[2] * halo_a;
                    *out_px = [
                        src_px[0] + bg_r * inv_src_a,
                        src_px[1] + bg_g * inv_src_a,
                        src_px[2] + bg_b * inv_src_a,
                        (src_a + halo_a * inv_src_a).clamp(0.0, 1.0),
                    ];
                }
            }
        }
    };

    if threads > 1 {
        let band_rows = ch.div_ceil(threads);
        std::thread::scope(|s| {
            for (band_idx, out_band) in out.chunks_mut(band_rows * cw).enumerate() {
                let y_start = band_idx * band_rows;
                s.spawn(move || process_band(y_start, out_band));
            }
        });
    } else {
        process_band(0, &mut out);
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
        let r_u = r_int as usize;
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

        let threads = if cw * ch >= 65_536 {
            filter_thread_count(ch)
        } else {
            1
        };

        let blur_h_alpha = |src_row: &[f32], dst_row: &mut [f32]| {
            if cw > r_u * 2 {
                for (x, dst) in dst_row.iter_mut().enumerate().take(r_u) {
                    let mut acc = 0.0_f32;
                    for (ki, &kw) in kernel.iter().enumerate() {
                        let sx =
                            (x as isize + ki as isize - r_int).clamp(0, cw as isize - 1) as usize;
                        acc += src_row[sx] * kw;
                    }
                    *dst = acc;
                }
                for x in r_u..(cw - r_u) {
                    let win = &src_row[(x - r_u)..=(x + r_u)];
                    let mut acc = 0.0_f32;
                    for (&v, &kw) in win.iter().zip(kernel.iter()) {
                        acc += v * kw;
                    }
                    dst_row[x] = acc;
                }
                for (x, dst) in dst_row.iter_mut().enumerate().skip(cw - r_u) {
                    let mut acc = 0.0_f32;
                    for (ki, &kw) in kernel.iter().enumerate() {
                        let sx =
                            (x as isize + ki as isize - r_int).clamp(0, cw as isize - 1) as usize;
                        acc += src_row[sx] * kw;
                    }
                    *dst = acc;
                }
            } else {
                for (x, dst) in dst_row.iter_mut().enumerate() {
                    let mut acc = 0.0_f32;
                    for (ki, &kw) in kernel.iter().enumerate() {
                        let sx =
                            (x as isize + ki as isize - r_int).clamp(0, cw as isize - 1) as usize;
                        acc += src_row[sx] * kw;
                    }
                    *dst = acc;
                }
            }
        };

        let mut horiz = vec![0.0_f32; cw * ch];
        if threads > 1 {
            let band_rows = ch.div_ceil(threads);
            let shifted_ref = &shifted_a;
            std::thread::scope(|s| {
                for (band_idx, dst_band) in horiz.chunks_mut(band_rows * cw).enumerate() {
                    let y_start = band_idx * band_rows;
                    let src_band = &shifted_ref[y_start * cw..y_start * cw + dst_band.len()];
                    s.spawn(move || {
                        for (sr, dr) in src_band.chunks_exact(cw).zip(dst_band.chunks_exact_mut(cw))
                        {
                            blur_h_alpha(sr, dr);
                        }
                    });
                }
            });
        } else {
            for (sr, dr) in shifted_a.chunks_exact(cw).zip(horiz.chunks_exact_mut(cw)) {
                blur_h_alpha(sr, dr);
            }
        }

        let mut vert = vec![0.0_f32; cw * ch];
        let blur_v_alpha = |y: usize, dst_row: &mut [f32], horiz_ref: &[f32]| {
            dst_row.fill(0.0);
            if y >= r_u && y + r_u < ch {
                for (ki, &kw) in kernel.iter().enumerate() {
                    let sy = y + ki - r_u;
                    let src_row = &horiz_ref[sy * cw..(sy + 1) * cw];
                    for (acc, &v) in dst_row.iter_mut().zip(src_row.iter()) {
                        *acc += v * kw;
                    }
                }
            } else {
                for (ki, &kw) in kernel.iter().enumerate() {
                    let sy = (y as isize + ki as isize - r_int).clamp(0, ch as isize - 1) as usize;
                    let src_row = &horiz_ref[sy * cw..(sy + 1) * cw];
                    for (acc, &v) in dst_row.iter_mut().zip(src_row.iter()) {
                        *acc += v * kw;
                    }
                }
            }
        };

        if threads > 1 {
            let band_rows = ch.div_ceil(threads);
            let horiz_ref = &horiz;
            std::thread::scope(|s| {
                for (band_idx, dst_band) in vert.chunks_mut(band_rows * cw).enumerate() {
                    let y_start = band_idx * band_rows;
                    s.spawn(move || {
                        for (dy, dr) in dst_band.chunks_exact_mut(cw).enumerate() {
                            blur_v_alpha(y_start + dy, dr, horiz_ref);
                        }
                    });
                }
            });
        } else {
            for (y, dr) in vert.chunks_exact_mut(cw).enumerate() {
                blur_v_alpha(y, dr, &horiz);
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
    let coords_tids: Vec<(TileCoord, TileId)> = tiles.iter().map(|(&c, &t)| (c, t)).collect();
    if coords_tids.is_empty() {
        return Vec::new();
    }

    const TILE_BATCH: usize = 64;
    let mut deltas = Vec::new();
    for batch in coords_tids.chunks(TILE_BATCH) {
        let items: Vec<(TileCoord, TileId, std::sync::Arc<TileBuffer>)> = batch
            .iter()
            .filter_map(|&(coord, tid)| pool.get(tid).map(|arc| (coord, tid, arc)))
            .collect();
        if items.is_empty() {
            continue;
        }

        let process_tile = |(coord, tid, arc): &(TileCoord, TileId, std::sync::Arc<TileBuffer>)| {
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
            changed.then_some((*coord, Some(*tid), buf))
        };

        let touched_buffers: Vec<(TileCoord, Option<TileId>, TileBuffer)> = if items.len() >= 4 {
            let threads = filter_thread_count(items.len());
            if threads > 1 {
                let chunk_len = items.len().div_ceil(threads);
                let proc_ref = &process_tile;
                let mut partials = Vec::with_capacity(threads);
                std::thread::scope(|s| {
                    let handles: Vec<_> = items
                        .chunks(chunk_len)
                        .map(|chunk| {
                            s.spawn(move || chunk.iter().filter_map(proc_ref).collect::<Vec<_>>())
                        })
                        .collect();
                    for h in handles {
                        partials.push(h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)));
                    }
                });
                partials.into_iter().flatten().collect()
            } else {
                items.iter().filter_map(&process_tile).collect()
            }
        } else {
            items.iter().filter_map(&process_tile).collect()
        };

        drop(items);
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

    let threads = if cw * ch >= 65_536 {
        filter_thread_count(ch)
    } else {
        1
    };
    let orig_ref = &orig;
    let process_band = |y_start: usize, out_band: &mut [[f32; 4]]| {
        for (row_local, out_row) in out_band.chunks_exact_mut(cw).enumerate() {
            let y = y_start + row_local;
            let doc_y = (roi.y as f32) + (y as f32);
            for (x, dst) in out_row.iter_mut().enumerate() {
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

                let pr = sample_linear_bilinear(orig_ref, cw, ch, (x as f32) - dx, (y as f32) - dy);
                let pg = orig_ref[y * cw + x];
                let pb = sample_linear_bilinear(orig_ref, cw, ch, (x as f32) + dx, (y as f32) + dy);
                let a = pg[3].max(pr[3]).max(pb[3]).clamp(0.0, 1.0);
                *dst = [pr[0], pg[1], pb[2], a];
            }
        }
    };
    if threads > 1 {
        let band_rows = ch.div_ceil(threads);
        std::thread::scope(|s| {
            for (band_idx, out_band) in out.chunks_mut(band_rows * cw).enumerate() {
                let y_start = band_idx * band_rows;
                s.spawn(move || process_band(y_start, out_band));
            }
        });
    } else {
        process_band(0, &mut out);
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

    let threads = if cw * ch >= 65_536 {
        filter_thread_count(ch)
    } else {
        1
    };
    let orig_ref = &orig;
    let process_band = |y_start: usize, out_band: &mut [[f32; 4]]| {
        for (row_local, out_row) in out_band.chunks_exact_mut(cw).enumerate() {
            let y = y_start + row_local;
            let doc_y = (roi.y as f32) + (y as f32);
            let src_row = &orig_ref[y * cw..(y + 1) * cw];
            for (x, dst) in out_row.iter_mut().enumerate() {
                let px = src_row[x];
                let a = px[3].clamp(0.0, 1.0);
                if a <= 1e-4 {
                    continue;
                }
                let doc_x = (roi.x as f32) + (x as f32);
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

                *dst = [
                    srgb_to_linear_f32(nr) * a,
                    srgb_to_linear_f32(ng) * a,
                    srgb_to_linear_f32(nb) * a,
                    a,
                ];
            }
        }
    };
    if threads > 1 {
        let band_rows = ch.div_ceil(threads);
        std::thread::scope(|s| {
            for (band_idx, out_band) in out.chunks_mut(band_rows * cw).enumerate() {
                let y_start = band_idx * band_rows;
                s.spawn(move || process_band(y_start, out_band));
            }
        });
    } else {
        process_band(0, &mut out);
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

    #[test]
    fn outline_stroke_edt_matches_bruteforce_reference() {
        let mut pool = TilePool::new();
        let size = (512u32, 300u32);
        let mut tiles = BTreeMap::new();
        for ty in 0..2 {
            for tx in 0..2 {
                let coord = TileCoord { x: tx, y: ty };
                let (ox, oy) = coord.pixel_origin();
                let mut buf = TileBuffer::new_empty();
                let mut any = false;
                for ly in 0..TILE_SIZE {
                    let y = oy + ly as i32;
                    for lx in 0..TILE_SIZE {
                        let x = ox + lx as i32;
                        if (220..260).contains(&x) && (120..160).contains(&y) {
                            // Opaque square crossing tile boundary.
                            buf.set_pixel(
                                lx,
                                ly,
                                [f32_to_u16(0.8), f32_to_u16(0.2), f32_to_u16(0.3), 65535],
                            );
                            any = true;
                        } else if (280..320).contains(&x) && (180..220).contains(&y) {
                            let a = 0.7_f32;
                            buf.set_pixel(
                                lx,
                                ly,
                                [
                                    f32_to_u16(0.2 * a),
                                    f32_to_u16(0.7 * a),
                                    f32_to_u16(0.4 * a),
                                    f32_to_u16(a),
                                ],
                            );
                            any = true;
                        } else if (120..160).contains(&x) && (60..100).contains(&y) {
                            let a = 0.35_f32;
                            buf.set_pixel(
                                lx,
                                ly,
                                [
                                    f32_to_u16(0.9 * a),
                                    f32_to_u16(0.8 * a),
                                    f32_to_u16(0.1 * a),
                                    f32_to_u16(a),
                                ],
                            );
                            any = true;
                        }
                    }
                }
                if any {
                    if let Some(tid) = pool.insert(buf) {
                        tiles.insert(coord, tid);
                    }
                }
            }
        }

        let width_px = 12.0_f32;
        let color_srgb = [0.1, 0.25, 0.9, 0.85];

        // Brute-force reference on the same ROI.
        let radius = width_px.clamp(1.0, 32.0);
        let pad = radius.ceil() as u32 + 1;
        let (roi, orig) = read_linear_roi(&tiles, &pool, size, pad, pad).unwrap();
        let (cw, ch) = (roi.width as usize, roi.height as usize);
        let r_ceil = radius.ceil() as isize;
        let outline_lin = [
            srgb_to_linear_f32(color_srgb[0]),
            srgb_to_linear_f32(color_srgb[1]),
            srgb_to_linear_f32(color_srgb[2]),
        ];
        let outline_alpha_max = color_srgb[3];
        let mut ref_out = orig.clone();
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
                    let inv_src_a = 1.0 - src_a;
                    ref_out[idx] = [
                        orig[idx][0] + outline_lin[0] * halo_a * inv_src_a,
                        orig[idx][1] + outline_lin[1] * halo_a * inv_src_a,
                        orig[idx][2] + outline_lin[2] * halo_a * inv_src_a,
                        (src_a + halo_a * inv_src_a).clamp(0.0, 1.0),
                    ];
                }
            }
        }
        let mut ref_pool = pool.clone();
        let ref_deltas =
            commit_linear_roi_deltas(&tiles, &mut ref_pool, roi, None, &orig, &ref_out);
        let mut ref_map: std::collections::HashMap<TileCoord, Option<TileId>> =
            tiles.iter().map(|(&c, &id)| (c, Some(id))).collect();
        for d in ref_deltas {
            ref_map.insert(d.coord, d.after);
        }

        let opt_deltas = apply_outline_stroke(&tiles, &mut pool, size, None, width_px, color_srgb);
        let mut opt_map: std::collections::HashMap<TileCoord, Option<TileId>> =
            tiles.iter().map(|(&c, &id)| (c, Some(id))).collect();
        for d in opt_deltas {
            opt_map.insert(d.coord, d.after);
        }

        let mut max_lsb_diff = 0i32;
        for ty in 0..2 {
            for tx in 0..2 {
                let c = TileCoord { x: tx, y: ty };
                let r_tile = ref_map
                    .get(&c)
                    .copied()
                    .flatten()
                    .and_then(|id| ref_pool.get(id));
                let o_tile = opt_map
                    .get(&c)
                    .copied()
                    .flatten()
                    .and_then(|id| pool.get(id));
                match (r_tile, o_tile) {
                    (None, None) => {}
                    (Some(rt), Some(ot)) => {
                        for (rp, op) in rt.as_pixels().iter().zip(ot.as_pixels().iter()) {
                            for ch_i in 0..4 {
                                let diff = (i32::from(rp[ch_i]) - i32::from(op[ch_i])).abs();
                                max_lsb_diff = max_lsb_diff.max(diff);
                            }
                        }
                    }
                    _ => panic!("tile presence mismatch at {c:?}"),
                }
            }
        }
        assert!(
            max_lsb_diff <= 1,
            "outline EDT vs brute-force max LSB diff = {max_lsb_diff}"
        );
    }

    #[test]
    fn edt_1d_exact_on_large_coordinates() {
        let n = 8192usize;
        let mut f = vec![EDT_INF; n];
        f[4096] = 1.0;
        f[4098] = 0.0;
        let mut d = vec![0.0_f32; n];
        let mut v = vec![0usize; n];
        let mut z = vec![0.0_f64; n + 1];
        edt_1d(&f, &mut d, &mut v, &mut z);
        assert_eq!(d[4096], 1.0);
        assert_eq!(d[4097], 1.0);
        assert_eq!(d[4098], 0.0);
        assert_eq!(d[4099], 1.0);
    }

    #[test]
    fn outline_stroke_preserves_near_opaque_alpha_exact_radius_and_all_opaque_noop() {
        // 1. Near-opaque pixel (65500/65535) must stay in weighted search, not become alpha 1.0.
        let near_a_u16 = 65500u16;
        let near_a = u16_to_f32(near_a_u16);
        let mut pool = TilePool::new();
        let mut buf = TileBuffer::new_empty();
        buf.set_pixel(
            10,
            10,
            [
                f32_to_u16(0.5 * near_a),
                f32_to_u16(0.2 * near_a),
                f32_to_u16(0.1 * near_a),
                near_a_u16,
            ],
        );
        let mut tiles = BTreeMap::new();
        tiles.insert(TileCoord { x: 0, y: 0 }, pool.insert(buf).unwrap());
        let d_near = apply_outline_stroke(&tiles, &mut pool, (32, 32), None, 2.0, [1.0; 4]);
        let near_out = pool.get(d_near[0].after.unwrap()).unwrap();
        let expected_halo = f32_to_u16(near_a);
        assert_eq!(near_out.get_pixel(11, 10)[3], expected_halo);
        assert!(near_out.get_pixel(11, 10)[3] < 65535);

        // 2. Radius 1.4135 (< sqrt(2)) must NOT include diagonal neighbor of an opaque pixel.
        let mut pool2 = TilePool::new();
        let mut buf2 = TileBuffer::new_empty();
        buf2.set_pixel(10, 10, [65535, 0, 0, 65535]);
        let mut tiles2 = BTreeMap::new();
        tiles2.insert(TileCoord { x: 0, y: 0 }, pool2.insert(buf2).unwrap());
        let d_rad = apply_outline_stroke(&tiles2, &mut pool2, (32, 32), None, 1.4135, [1.0; 4]);
        let rad_out = pool2.get(d_rad[0].after.unwrap()).unwrap();
        assert_eq!(
            rad_out.get_pixel(11, 11)[3],
            0,
            "sqrt(2) diagonal must stay outside radius 1.4135"
        );
        assert!(rad_out.get_pixel(11, 10)[3] > 0);

        // 3. All-opaque ROI returns no deltas immediately.
        let mut pool3 = TilePool::new();
        let mut buf3 = TileBuffer::new_empty();
        for y in 0..TILE_SIZE {
            for x in 0..TILE_SIZE {
                buf3.set_pixel(x, y, [30000, 30000, 30000, 65535]);
            }
        }
        let mut tiles3 = BTreeMap::new();
        tiles3.insert(TileCoord { x: 0, y: 0 }, pool3.insert(buf3).unwrap());
        let d_opaque = apply_outline_stroke(
            &tiles3,
            &mut pool3,
            (TILE_SIZE, TILE_SIZE),
            None,
            8.0,
            [1.0; 4],
        );
        assert!(d_opaque.is_empty());
    }
}
