use std::collections::{BTreeMap, HashMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::snapshot::DocumentSnapshot;
use crate::tile::{linear_to_srgb_u8, u16_to_f32, TileBuffer, TileSource};
use crate::types::{NodeId, RectU32, TileCoord, TILE_SIZE};

/// Parameters for direct closed-polygon raster fill without boundary flood risk.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FillShapeParams {
    /// Destination raster layer receiving the filled pixels.
    pub target_layer: NodeId,
    /// Ordered polygon vertices in document coordinates (implicitly closed).
    pub polygon: Vec<[f32; 2]>,
    /// Straight linear RGBA fill color `[0.0..=1.0]`.
    pub color: [f32; 4],
    /// Optional edge feather radius in pixels (`0.0` for crisp 2x2 anti-aliased edge).
    pub feather_px: f32,
}

/// Parameters controlling reference-layer gap-closing smart flood fill.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FloodFillParams {
    /// Reference layers used as fill boundaries (empty falls back to `target_layer`).
    pub reference_layers: Vec<NodeId>,
    /// Destination raster layer receiving the filled pixels.
    pub target_layer: NodeId,
    /// Document-space seed coordinates `(x, y)`.
    pub seed_points: Vec<(u32, u32)>,
    /// Straight linear RGBA fill color `[0.0..=1.0]`.
    pub color: [f32; 4],
    /// Color distance tolerance in `[0.0..=1.0]`.
    pub tolerance: f32,
    /// Gap-closing morphological radius in pixels (`0` disables gap closing).
    pub close_gap_px: u32,
    /// Post-fill expansion into line art edges in pixels.
    pub expand_px: u32,
    /// Optional explicit ROI restricting the fill working bounds.
    pub roi: Option<RectU32>,
}

/// Tight-bounded BFS topological wave distance field for animating a flood fill
/// outward from its seed points along the filled region without crossing line art.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FillSpreadField {
    pub bounds: RectU32,
    /// Per-pixel Chamfer `(2, 3)` wave distance in pixels from nearest seed (`u16::MAX` = not filled).
    pub distances: Vec<u16>,
    pub max_dist: u16,
    /// Optional per-pixel fractional coverage in `[0..=255]` matching `bounds` (`None` = binary opaque).
    pub coverage: Option<Vec<u8>>,
}

/// Mask and seed filtering outcome produced by [`compute_flood_fill_mask_rgba`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FloodFillMaskResult {
    pub filled: Vec<bool>,
    pub active_seeds: Vec<(usize, usize)>,
    pub ignored_seed_count: usize,
}

/// Dirty tiles and wave distance field produced by [`smart_flood_fill`].
#[derive(Clone, Debug)]
pub struct FloodFillOutput {
    pub dirty_tiles: BTreeMap<TileCoord, TileBuffer>,
    pub filled_pixel_count: usize,
    pub spread: Option<FillSpreadField>,
    pub ignored_seed_count: usize,
    pub effective_roi: Option<RectU32>,
}

#[inline]
fn max_channel_diff_u8(a: [u8; 4], b: [u8; 4]) -> i32 {
    let dr = (i32::from(a[0]) - i32::from(b[0])).abs();
    let dg = (i32::from(a[1]) - i32::from(b[1])).abs();
    let db = (i32::from(a[2]) - i32::from(b[2])).abs();
    let da = (i32::from(a[3]) - i32::from(b[3])).abs();
    dr.max(dg).max(db).max(da)
}

/// Computes a gap-closed flood-fill boolean mask on `ref_rgba` (`width * height`) from
/// `local_seeds`.
///
/// Seeds are partitioned by sampled color so each seed only floods pixels matching its own
/// color group (preventing a stray dark seed from leaking across line art for clean seeds).
/// When `has_external_reference` is true and multiple seeds mix transparent background seeds
/// with stray opaque line-art seeds, opaque stray seeds are ignored and counted in
/// [`FloodFillMaskResult::ignored_seed_count`].
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn compute_flood_fill_mask_rgba(
    ref_rgba: &[[u8; 4]],
    width: usize,
    height: usize,
    local_seeds: &[(usize, usize)],
    tolerance_u8: u8,
    close_gap_px: u32,
    expand_px: u32,
    has_external_reference: bool,
) -> FloodFillMaskResult {
    let len = width.saturating_mul(height);
    if width == 0 || height == 0 || ref_rgba.len() != len {
        return FloodFillMaskResult {
            filled: Vec::new(),
            active_seeds: Vec::new(),
            ignored_seed_count: 0,
        };
    }

    let mut valid_samples: Vec<((usize, usize), [u8; 4])> = Vec::new();
    for &(lx, ly) in local_seeds {
        if lx < width && ly < height {
            valid_samples.push(((lx, ly), ref_rgba[ly * width + lx]));
        }
    }
    if valid_samples.is_empty() {
        return FloodFillMaskResult {
            filled: vec![false; len],
            active_seeds: Vec::new(),
            ignored_seed_count: 0,
        };
    }

    let mut ignored_seed_count = 0usize;
    let kept_samples: Vec<((usize, usize), [u8; 4])> = if has_external_reference
        && valid_samples.len() > 1
        && valid_samples.iter().any(|(_, c)| c[3] <= tolerance_u8)
    {
        let mut kept = Vec::with_capacity(valid_samples.len());
        for (coord, color) in valid_samples {
            if color[3] > tolerance_u8 {
                ignored_seed_count += 1;
            } else {
                kept.push((coord, color));
            }
        }
        kept
    } else {
        valid_samples
    };

    let tol = i32::from(tolerance_u8);
    struct SeedColorGroup {
        rep_color: [u8; 4],
        seeds: Vec<(usize, usize)>,
    }
    let mut color_groups: Vec<SeedColorGroup> = Vec::new();
    let mut active_seeds = Vec::with_capacity(kept_samples.len());
    for (coord, color) in kept_samples {
        active_seeds.push(coord);
        if let Some(group) = color_groups
            .iter_mut()
            .find(|g| max_channel_diff_u8(g.rep_color, color) <= tol)
        {
            group.seeds.push(coord);
        } else {
            color_groups.push(SeedColorGroup {
                rep_color: color,
                seeds: vec![coord],
            });
        }
    }

    let mut filled = vec![false; len];
    for SeedColorGroup {
        rep_color,
        seeds: group_seeds,
    } in color_groups
    {
        let mut raw_barrier = vec![false; len];
        for (idx, &px) in ref_rgba.iter().enumerate() {
            raw_barrier[idx] = max_channel_diff_u8(px, rep_color) > tol;
        }

        let closed_barrier = if close_gap_px > 0 {
            dilate_mask_chebyshev(&raw_barrier, width, height, close_gap_px)
        } else {
            raw_barrier.clone()
        };

        let mut group_filled = vec![false; len];
        let mut queue = VecDeque::new();
        for &(sx, sy) in &group_seeds {
            let idx = sy * width + sx;
            if !closed_barrier[idx] {
                if !group_filled[idx] {
                    group_filled[idx] = true;
                    queue.push_back((sx, sy));
                }
            } else if close_gap_px > 0 && !raw_barrier[idx] {
                // Seed lies on a valid matching pixel adjacent to a wall swallowed by Chebyshev dilation.
                // Step along !raw_barrier (honoring diagonal barrier rules) up to close_gap_px to reach open interior.
                let mut pocket_visited = vec![false; len];
                let mut pocket_q = VecDeque::new();
                pocket_visited[idx] = true;
                pocket_q.push_back((sx, sy, 0u32));
                let mut resolved_interior = None;
                while let Some((px, py, dist)) = pocket_q.pop_front() {
                    let pidx = py * width + px;
                    if !closed_barrier[pidx] {
                        resolved_interior = Some((px, py));
                        break;
                    }
                    if dist >= close_gap_px {
                        continue;
                    }
                    for dy in -1_isize..=1 {
                        for dx in -1_isize..=1 {
                            if dx == 0 && dy == 0 {
                                continue;
                            }
                            let nx_i = px as isize + dx;
                            let ny_i = py as isize + dy;
                            if nx_i < 0
                                || ny_i < 0
                                || nx_i >= width as isize
                                || ny_i >= height as isize
                            {
                                continue;
                            }
                            let nx = nx_i as usize;
                            let ny = ny_i as usize;
                            let nidx = ny * width + nx;
                            if raw_barrier[nidx] || pocket_visited[nidx] {
                                continue;
                            }
                            if dx != 0
                                && dy != 0
                                && raw_barrier[py * width + nx]
                                && raw_barrier[ny * width + px]
                            {
                                continue;
                            }
                            pocket_visited[nidx] = true;
                            pocket_q.push_back((nx, ny, dist + 1));
                        }
                    }
                }
                if let Some((rx, ry)) = resolved_interior {
                    let ridx = ry * width + rx;
                    if !group_filled[ridx] {
                        group_filled[ridx] = true;
                        queue.push_back((rx, ry));
                    }
                } else {
                    group_filled[idx] = true;
                }
            }
        }

        while let Some((x, y)) = queue.pop_front() {
            let neighbors = [
                (x > 0).then(|| (x - 1, y)),
                (x + 1 < width).then(|| (x + 1, y)),
                (y > 0).then(|| (x, y - 1)),
                (y + 1 < height).then(|| (x, y + 1)),
            ];
            for (nx, ny) in neighbors.into_iter().flatten() {
                let nidx = ny * width + nx;
                if !closed_barrier[nidx] && !group_filled[nidx] {
                    group_filled[nidx] = true;
                    queue.push_back((nx, ny));
                }
            }
        }

        if close_gap_px > 0 {
            group_filled = expand_constrained_chebyshev(
                &group_filled,
                &raw_barrier,
                width,
                height,
                close_gap_px,
            );
            fill_acute_corner_pockets(
                &mut group_filled,
                &closed_barrier,
                &raw_barrier,
                width,
                height,
                close_gap_px,
            );
        }

        for (dst, src) in filled.iter_mut().zip(group_filled.iter()) {
            *dst |= *src;
        }
    }

    if expand_px > 0 {
        filled = dilate_mask_bfs(&filled, width, height, expand_px);
    }

    FloodFillMaskResult {
        filled,
        active_seeds,
        ignored_seed_count,
    }
}

/// Executes deterministic reference-layer smart flood fill with optional gap closing
/// and edge expansion, returning modified tiles for `target_layer`.
#[must_use]
pub fn smart_flood_fill<T: TileSource>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    params: &FloodFillParams,
) -> Option<FloodFillOutput> {
    let target_node = snapshot.node(params.target_layer)?;
    let existing_tiles = match &target_node.content {
        crate::node::NodeContent::Raster { tiles } => tiles,
        _ => return None,
    };

    if params.seed_points.is_empty() {
        return Some(FloodFillOutput {
            dirty_tiles: BTreeMap::new(),
            filled_pixel_count: 0,
            spread: None,
            ignored_seed_count: 0,
            effective_roi: None,
        });
    }

    let (canvas_w, canvas_h) = snapshot.canvas_size;
    if canvas_w == 0 || canvas_h == 0 {
        return None;
    }

    let roi = resolve_working_roi(canvas_w, canvas_h, &params.seed_points, params.roi)?;
    let w = roi.width as usize;
    let h = roi.height as usize;

    let ref_ids: Vec<NodeId> = if params.reference_layers.is_empty() {
        vec![params.target_layer]
    } else {
        params.reference_layers.clone()
    };

    let ref_rgba = sample_reference_rgba(snapshot, pool, &ref_ids, roi);

    // Collect valid seeds inside ROI.
    let mut local_seeds = Vec::new();
    for &(sx, sy) in &params.seed_points {
        if sx >= roi.x && sy >= roi.y && sx < roi.x + roi.width && sy < roi.y + roi.height {
            local_seeds.push(((sx - roi.x) as usize, (sy - roi.y) as usize));
        }
    }
    if local_seeds.is_empty() {
        return Some(FloodFillOutput {
            dirty_tiles: BTreeMap::new(),
            filled_pixel_count: 0,
            spread: None,
            ignored_seed_count: 0,
            effective_roi: Some(roi),
        });
    }

    let has_external_reference = !params.reference_layers.is_empty()
        && !params.reference_layers.contains(&params.target_layer);
    let tolerance_u8 = (params.tolerance.clamp(0.0, 1.0) * 255.0).round() as u8;
    let mask_res = compute_flood_fill_mask_rgba(
        &ref_rgba,
        w,
        h,
        &local_seeds,
        tolerance_u8,
        params.close_gap_px,
        params.expand_px,
        has_external_reference,
    );

    let mut dirty_tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
    let mut filled_pixel_count = 0usize;
    let lock_alpha = target_node.lock_alpha;

    for (idx, &is_filled) in mask_res.filled.iter().enumerate() {
        if !is_filled {
            continue;
        }
        filled_pixel_count += 1;
        let doc_x = roi.x + (idx % w) as u32;
        let doc_y = roi.y + (idx / w) as u32;
        let coord = TileCoord::from_pixel(doc_x as i32, doc_y as i32);
        let (ox, oy) = coord.pixel_origin();
        let lx = (doc_x as i32 - ox) as u32;
        let ly = (doc_y as i32 - oy) as u32;

        let buf = dirty_tiles.entry(coord).or_insert_with(|| {
            existing_tiles
                .get(&coord)
                .and_then(|tid| pool.get_tile(*tid))
                .map(|arc_buf| (**arc_buf).clone())
                .unwrap_or_default()
        });
        buf.blend_pixel_over(lx, ly, params.color, lock_alpha);
    }

    let spread = if filled_pixel_count > 0 {
        compute_fill_spread_field(&mask_res.filled, roi, &mask_res.active_seeds)
    } else {
        None
    };

    Some(FloodFillOutput {
        dirty_tiles: dirty_tiles.into_iter().collect(),
        filled_pixel_count,
        spread,
        ignored_seed_count: mask_res.ignored_seed_count,
        effective_roi: Some(roi),
    })
}

/// Computes a tight-bounded Chamfer `(2, 3)` geodesic distance field inside `filled`
/// outward from `seeds` (coordinates relative to `roi`).
#[must_use]
pub fn compute_fill_spread_field(
    filled: &[bool],
    roi: RectU32,
    seeds: &[(usize, usize)],
) -> Option<FillSpreadField> {
    let w = roi.width as usize;
    let h = roi.height as usize;
    if w == 0 || h == 0 || filled.len() != w * h || seeds.is_empty() {
        return None;
    }

    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    let mut any = false;
    for (idx, &v) in filled.iter().enumerate() {
        if !v {
            continue;
        }
        any = true;
        let x = idx % w;
        let y = idx / w;
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    if !any {
        return None;
    }

    let bw = max_x - min_x + 1;
    let bh = max_y - min_y + 1;
    let mut dist_half = vec![u32::MAX; bw * bh];
    let mut buckets: [Vec<(usize, usize)>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    let mut active = 0usize;

    for &(sx, sy) in seeds {
        if sx >= min_x && sx <= max_x && sy >= min_y && sy <= max_y && filled[sy * w + sx] {
            let bx = sx - min_x;
            let by = sy - min_y;
            let bidx = by * bw + bx;
            if dist_half[bidx] != 0 {
                dist_half[bidx] = 0;
                buckets[0].push((bx, by));
                active += 1;
            }
        }
    }

    // Fallback if seed points lay just outside filled mask (e.g. expanded fringe).
    if active == 0 {
        let (sx0, sy0) = seeds[0];
        let mut best: Option<(usize, usize, usize)> = None;
        for by in 0..bh {
            let ly = min_y + by;
            for bx in 0..bw {
                let lx = min_x + bx;
                if filled[ly * w + lx] {
                    let d2 = lx.abs_diff(sx0).pow(2) + ly.abs_diff(sy0).pow(2);
                    if best.is_none_or(|(_, _, bd)| d2 < bd) {
                        best = Some((bx, by, d2));
                    }
                }
            }
        }
        if let Some((bx, by, _)) = best {
            dist_half[by * bw + bx] = 0;
            buckets[0].push((bx, by));
            active = 1;
        }
    }

    let mut cur_d = 0usize;
    while active > 0 {
        let slot = cur_d & 3;
        while let Some((x, y)) = buckets[slot].pop() {
            active -= 1;
            if dist_half[y * bw + x] < cur_d as u32 {
                continue;
            }
            for dy in -1_isize..=1 {
                for dx in -1_isize..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let nx_i = x as isize + dx;
                    let ny_i = y as isize + dy;
                    if nx_i < 0 || ny_i < 0 || nx_i >= bw as isize || ny_i >= bh as isize {
                        continue;
                    }
                    let nx = nx_i as usize;
                    let ny = ny_i as usize;
                    if !filled[(min_y + ny) * w + (min_x + nx)] {
                        continue;
                    }
                    let weight = if dx != 0 && dy != 0 { 3 } else { 2 };
                    let nd = cur_d + weight;
                    let nidx = ny * bw + nx;
                    if (nd as u32) < dist_half[nidx] {
                        dist_half[nidx] = nd as u32;
                        buckets[nd & 3].push((nx, ny));
                        active += 1;
                    }
                }
            }
        }
        cur_d += 1;
    }

    let max_dist = dist_half
        .iter()
        .copied()
        .filter(|&d| d != u32::MAX)
        .map(|d| (d / 2).min(u32::from(u16::MAX - 1)) as u16)
        .max()
        .unwrap_or(0);

    let mut distances = vec![u16::MAX; bw * bh];
    for by in 0..bh {
        let ly = min_y + by;
        for bx in 0..bw {
            let bidx = by * bw + bx;
            let dh = dist_half[bidx];
            if dh != u32::MAX {
                distances[bidx] = (dh / 2).min(u32::from(u16::MAX - 1)) as u16;
            } else if filled[ly * w + (min_x + bx)] {
                distances[bidx] = max_dist;
            }
        }
    }

    Some(FillSpreadField {
        bounds: RectU32::new(
            roi.x + min_x as u32,
            roi.y + min_y as u32,
            bw as u32,
            bh as u32,
        ),
        distances,
        max_dist,
        coverage: None,
    })
}

/// Evaluates normalized spread reveal alpha in `[0.0, 1.0]` for a pixel at geodesic
/// distance `dist` during a fill spread animation at `progress_01`.
#[inline]
#[must_use]
pub fn eval_fill_spread_alpha(dist: u16, max_dist: u16, progress_01: f32, feather_px: f32) -> f32 {
    if dist == u16::MAX || progress_01 <= 0.0 {
        return 0.0;
    }
    if progress_01 >= 1.0 {
        return 1.0;
    }
    let inv = 1.0 - progress_01.clamp(0.0, 1.0);
    let eased = 1.0 - inv * inv * inv;
    let feather = feather_px.max(2.0);
    let front = eased * (f32::from(max_dist) + feather);
    let u = ((front - f32::from(dist)) / feather).clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

fn resolve_working_roi(
    canvas_w: u32,
    canvas_h: u32,
    seeds: &[(u32, u32)],
    explicit: Option<RectU32>,
) -> Option<RectU32> {
    if let Some(r) = explicit {
        let w = r.width.min(canvas_w.saturating_sub(r.x));
        let h = r.height.min(canvas_h.saturating_sub(r.y));
        return (w > 0 && h > 0).then_some(RectU32::new(r.x, r.y, w, h));
    }

    if u64::from(canvas_w) * u64::from(canvas_h) <= 4_194_304 {
        return Some(RectU32::new(0, 0, canvas_w, canvas_h));
    }

    // For 4K/8K canvases without explicit ROI, center a 2048x2048 window around the seeds.
    let (sx, sy) = seeds[0];
    let half = 1024u32;
    let x0 = sx.saturating_sub(half).min(canvas_w.saturating_sub(2048));
    let y0 = sy.saturating_sub(half).min(canvas_h.saturating_sub(2048));
    let w = 2048.min(canvas_w - x0);
    let h = 2048.min(canvas_h - y0);
    Some(RectU32::new(x0, y0, w, h))
}

pub(crate) fn sample_reference_rgba<T: TileSource>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    layer_ids: &[NodeId],
    roi: RectU32,
) -> Vec<[u8; 4]> {
    let w = roi.width as usize;
    let h = roi.height as usize;
    let mut acc = vec![[0.0_f32; 4]; w * h];

    for &id in layer_ids {
        let Some(node) = snapshot.node(id) else {
            continue;
        };
        let Some(tiles) = node.tiles() else {
            continue;
        };

        let min_tx = (roi.x as i32).div_euclid(TILE_SIZE as i32);
        let max_tx = ((roi.x + roi.width - 1) as i32).div_euclid(TILE_SIZE as i32);
        let min_ty = (roi.y as i32).div_euclid(TILE_SIZE as i32);
        let max_ty = ((roi.y + roi.height - 1) as i32).div_euclid(TILE_SIZE as i32);

        for ty in min_ty..=max_ty {
            for tx in min_tx..=max_tx {
                let coord = TileCoord { x: tx, y: ty };
                let Some(tid) = tiles.get(&coord) else {
                    continue;
                };
                let Some(tile) = pool.get_tile(*tid) else {
                    continue;
                };

                let (ox, oy) = coord.pixel_origin();
                let x0 = ox.max(roi.x as i32);
                let y0 = oy.max(roi.y as i32);
                let x1 = (ox + TILE_SIZE as i32).min((roi.x + roi.width) as i32);
                let y1 = (oy + TILE_SIZE as i32).min((roi.y + roi.height) as i32);

                for doc_y in y0..y1 {
                    let ly = (doc_y - oy) as u32;
                    let ry = (doc_y - roi.y as i32) as usize;
                    for doc_x in x0..x1 {
                        let lx = (doc_x - ox) as u32;
                        let rx = (doc_x - roi.x as i32) as usize;
                        let px = tile.get_pixel(lx, ly);
                        let sa = u16_to_f32(px[3]);
                        if sa <= 0.0 {
                            continue;
                        }
                        let dst = &mut acc[ry * w + rx];
                        let inv = 1.0 - sa;
                        dst[0] = u16_to_f32(px[0]) + dst[0] * inv;
                        dst[1] = u16_to_f32(px[1]) + dst[1] * inv;
                        dst[2] = u16_to_f32(px[2]) + dst[2] * inv;
                        dst[3] = sa + dst[3] * inv;
                    }
                }
            }
        }
    }

    acc.into_iter()
        .map(|px| {
            let a = px[3].clamp(0.0, 1.0);
            if a > 1e-6 {
                [
                    linear_to_srgb_u8(px[0] / a),
                    linear_to_srgb_u8(px[1] / a),
                    linear_to_srgb_u8(px[2] / a),
                    (a * 255.0).round() as u8,
                ]
            } else {
                [0, 0, 0, 0]
            }
        })
        .collect()
}

fn dilate_mask_bfs(mask: &[bool], w: usize, h: usize, radius: u32) -> Vec<bool> {
    let mut out = mask.to_vec();
    let mut dist = vec![u32::MAX; w * h];
    let mut queue = VecDeque::new();

    for (idx, &v) in mask.iter().enumerate() {
        if v {
            dist[idx] = 0;
            queue.push_back((idx % w, idx / w));
        }
    }

    while let Some((x, y)) = queue.pop_front() {
        let d = dist[y * w + x];
        if d >= radius {
            continue;
        }
        let neighbors = [
            (x > 0).then(|| (x - 1, y)),
            (x + 1 < w).then(|| (x + 1, y)),
            (y > 0).then(|| (x, y - 1)),
            (y + 1 < h).then(|| (x, y + 1)),
        ];
        for (nx, ny) in neighbors.into_iter().flatten() {
            let nidx = ny * w + nx;
            if dist[nidx] > d + 1 {
                dist[nidx] = d + 1;
                out[nidx] = true;
                queue.push_back((nx, ny));
            }
        }
    }
    out
}

fn dilate_mask_chebyshev(mask: &[bool], w: usize, h: usize, radius: u32) -> Vec<bool> {
    let mut out = mask.to_vec();
    let mut dist = vec![u32::MAX; w * h];
    let mut queue = VecDeque::new();

    for (idx, &v) in mask.iter().enumerate() {
        if v {
            dist[idx] = 0;
            queue.push_back((idx % w, idx / w));
        }
    }

    while let Some((x, y)) = queue.pop_front() {
        let d = dist[y * w + x];
        if d >= radius {
            continue;
        }
        for dy in -1_isize..=1 {
            for dx in -1_isize..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let nx = x as isize + dx;
                let ny = y as isize + dy;
                if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize {
                    continue;
                }
                let nidx = (ny as usize) * w + (nx as usize);
                if dist[nidx] > d + 1 {
                    dist[nidx] = d + 1;
                    out[nidx] = true;
                    queue.push_back((nx as usize, ny as usize));
                }
            }
        }
    }
    out
}

fn expand_constrained_chebyshev(
    mask: &[bool],
    barrier: &[bool],
    w: usize,
    h: usize,
    radius: u32,
) -> Vec<bool> {
    let mut out = mask.to_vec();
    let mut dist = vec![u32::MAX; w * h];
    let mut queue = VecDeque::new();

    for (idx, &v) in mask.iter().enumerate() {
        if v {
            dist[idx] = 0;
            queue.push_back((idx % w, idx / w));
        }
    }

    while let Some((x, y)) = queue.pop_front() {
        let d = dist[y * w + x];
        if d >= radius {
            continue;
        }
        for dy in -1_isize..=1 {
            for dx in -1_isize..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let nx_i = x as isize + dx;
                let ny_i = y as isize + dy;
                if nx_i < 0 || ny_i < 0 || nx_i >= w as isize || ny_i >= h as isize {
                    continue;
                }
                let nx = nx_i as usize;
                let ny = ny_i as usize;
                let nidx = ny * w + nx;
                if barrier[nidx] || dist[nidx] <= d + 1 {
                    continue;
                }
                // Prevent diagonal steps from tunneling across thin 1px diagonal strokes.
                if dx != 0 && dy != 0 {
                    let b_horiz = barrier[y * w + nx];
                    let b_vert = barrier[ny * w + x];
                    if b_horiz && b_vert {
                        continue;
                    }
                }
                dist[nidx] = d + 1;
                out[nidx] = true;
                queue.push_back((nx, ny));
            }
        }
    }
    out
}

fn fill_acute_corner_pockets(
    filled: &mut [bool],
    closed_barrier: &[bool],
    raw_barrier: &[bool],
    w: usize,
    h: usize,
    close_gap_px: u32,
) {
    let max_ray = (close_gap_px.saturating_mul(6)).saturating_add(8) as isize;
    let mut queued = vec![false; w * h];
    let mut queue = VecDeque::new();

    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            if filled[idx] || raw_barrier[idx] || !closed_barrier[idx] {
                continue;
            }
            let adj_filled = (x > 0 && filled[idx - 1])
                || (x + 1 < w && filled[idx + 1])
                || (y > 0 && filled[idx - w])
                || (y + 1 < h && filled[idx + w]);
            if adj_filled {
                queued[idx] = true;
                queue.push_back((x, y));
            }
        }
    }

    while let Some((x, y)) = queue.pop_front() {
        let idx = y * w + x;
        queued[idx] = false;
        if filled[idx] || raw_barrier[idx] || !closed_barrier[idx] {
            continue;
        }
        if !is_enclosed_pocket(x, y, filled, closed_barrier, raw_barrier, w, h, max_ray) {
            continue;
        }
        filled[idx] = true;
        let neighbors = [
            (x > 0).then(|| (x - 1, y)),
            (x + 1 < w).then(|| (x + 1, y)),
            (y > 0).then(|| (x, y - 1)),
            (y + 1 < h).then(|| (x, y + 1)),
        ];
        for (nx, ny) in neighbors.into_iter().flatten() {
            let nidx = ny * w + nx;
            if !filled[nidx] && !raw_barrier[nidx] && closed_barrier[nidx] && !queued[nidx] {
                queued[nidx] = true;
                queue.push_back((nx, ny));
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn is_enclosed_pocket(
    x: usize,
    y: usize,
    filled: &[bool],
    closed_barrier: &[bool],
    raw_barrier: &[bool],
    w: usize,
    h: usize,
    max_ray: isize,
) -> bool {
    let mut barrier_hits = 0u32;
    for dy in -1_isize..=1 {
        for dx in -1_isize..=1 {
            if dx == 0 && dy == 0 {
                continue;
            }
            let mut ray_enclosed = false;
            let mut cx = x;
            let mut cy = y;
            for step in 1..=max_ray {
                let nx_i = x as isize + dx * step;
                let ny_i = y as isize + dy * step;
                if nx_i < 0 || ny_i < 0 || nx_i >= w as isize || ny_i >= h as isize {
                    return false;
                }
                let nx = nx_i as usize;
                let ny = ny_i as usize;
                if dx != 0 && dy != 0 && raw_barrier[cy * w + nx] && raw_barrier[ny * w + cx] {
                    barrier_hits += 1;
                    ray_enclosed = true;
                    break;
                }
                let nidx = ny * w + nx;
                if raw_barrier[nidx] {
                    barrier_hits += 1;
                    ray_enclosed = true;
                    break;
                }
                if filled[nidx] {
                    ray_enclosed = true;
                    break;
                }
                if !closed_barrier[nidx] {
                    return false;
                }
                cx = nx;
                cy = ny;
            }
            if !ray_enclosed {
                return false;
            }
        }
    }
    barrier_hits >= 2
}

fn point_in_polygon_even_odd(px: f32, py: f32, poly: &[[f32; 2]]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n - 1;
    for i in 0..n {
        let [xi, yi] = poly[i];
        let [xj, yj] = poly[j];
        if (yi > py) != (yj > py) {
            let x_intersect = (xj - xi) * (py - yi) / (yj - yi) + xi;
            if px < x_intersect {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

fn separable_box_blur_cov(src: &[f32], w: usize, h: usize, radius: usize) -> Vec<f32> {
    if radius == 0 || w == 0 || h == 0 {
        return src.to_vec();
    }
    let mut horiz = vec![0.0_f32; w * h];
    let r = radius as isize;
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let x0 = (x as isize - r).max(0) as usize;
            let x1 = (x as isize + r).min(w as isize - 1) as usize;
            let mut sum = 0.0_f32;
            for xi in x0..=x1 {
                sum += src[row + xi];
            }
            horiz[row + x] = sum / ((x1 - x0 + 1) as f32);
        }
    }
    let mut out = vec![0.0_f32; w * h];
    for y in 0..h {
        let y0 = (y as isize - r).max(0) as usize;
        let y1 = (y as isize + r).min(h as isize - 1) as usize;
        let count = (y1 - y0 + 1) as f32;
        for x in 0..w {
            let mut sum = 0.0_f32;
            for yi in y0..=y1 {
                sum += horiz[yi * w + x];
            }
            out[y * w + x] = sum / count;
        }
    }
    out
}

/// Directly rasterizes a closed polygon onto `params.target_layer` with 2x2 supersampled
/// anti-aliasing and optional edge feathering, returning dirty tiles plus a BFS spread field
/// for trajectory animation.
#[must_use]
pub fn rasterize_filled_polygon<T: TileSource>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    params: &FillShapeParams,
) -> Option<FloodFillOutput> {
    let target_node = snapshot.node(params.target_layer)?;
    let existing_tiles = match &target_node.content {
        crate::node::NodeContent::Raster { tiles } => tiles,
        _ => return None,
    };

    const MAX_POLYGON_VERTICES: usize = 50_000;
    const MAX_POLYGON_FEATHER_PX: f32 = 64.0;
    const MAX_POLYGON_RASTER_WORK: u64 = 250_000_000;

    let (canvas_w, canvas_h) = snapshot.canvas_size;
    if !params.feather_px.is_finite()
        || params.feather_px < 0.0
        || params.polygon.len() > MAX_POLYGON_VERTICES
    {
        return None;
    }
    if canvas_w == 0 || canvas_h == 0 || params.polygon.len() < 3 {
        return Some(FloodFillOutput {
            dirty_tiles: BTreeMap::new(),
            filled_pixel_count: 0,
            spread: None,
            ignored_seed_count: 0,
            effective_roi: None,
        });
    }

    let mut min_xf = f32::INFINITY;
    let mut min_yf = f32::INFINITY;
    let mut max_xf = f32::NEG_INFINITY;
    let mut max_yf = f32::NEG_INFINITY;
    for &[x, y] in &params.polygon {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        min_xf = min_xf.min(x);
        min_yf = min_yf.min(y);
        max_xf = max_xf.max(x);
        max_yf = max_yf.max(y);
    }

    let feather = params.feather_px.clamp(0.0, MAX_POLYGON_FEATHER_PX);
    let pad = f64::from(feather.ceil()) + 1.0;
    let x0 = (f64::from(min_xf).floor() - pad).clamp(0.0, f64::from(canvas_w)) as u32;
    let y0 = (f64::from(min_yf).floor() - pad).clamp(0.0, f64::from(canvas_h)) as u32;
    let x1 = (f64::from(max_xf).ceil() + pad).clamp(0.0, f64::from(canvas_w)) as u32;
    let y1 = (f64::from(max_yf).ceil() + pad).clamp(0.0, f64::from(canvas_h)) as u32;
    if x0 >= x1 || y0 >= y1 {
        return Some(FloodFillOutput {
            dirty_tiles: BTreeMap::new(),
            filled_pixel_count: 0,
            spread: None,
            ignored_seed_count: 0,
            effective_roi: None,
        });
    }

    let bbox = RectU32::new(x0, y0, x1 - x0, y1 - y0);
    let area = u64::from(bbox.width).saturating_mul(u64::from(bbox.height));
    if area.saturating_mul(params.polygon.len() as u64) > MAX_POLYGON_RASTER_WORK {
        return None;
    }
    let w = bbox.width as usize;
    let h = bbox.height as usize;
    let mut cov = vec![0.0_f32; w * h];
    const SUB: [f32; 2] = [0.25, 0.75];

    for ly in 0..h {
        let base_y = (y0 as f32) + (ly as f32);
        for lx in 0..w {
            let base_x = (x0 as f32) + (lx as f32);
            let mut hits = 0u32;
            for sy in SUB {
                for sx in SUB {
                    if point_in_polygon_even_odd(base_x + sx, base_y + sy, &params.polygon) {
                        hits += 1;
                    }
                }
            }
            cov[ly * w + lx] = (hits as f32) * 0.25;
        }
    }

    if feather > 0.0 {
        let rad = feather.round().clamp(1.0, 32.0) as usize;
        cov = separable_box_blur_cov(&cov, w, h, rad);
    }

    let mut dirty_tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
    let mut filled_pixel_count = 0usize;
    let mut filled = vec![false; w * h];
    let mut cov_u8 = vec![0u8; w * h];
    let lock_alpha = target_node.lock_alpha;

    for (idx, &c) in cov.iter().enumerate() {
        let q = (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        if q == 0 {
            continue;
        }
        cov_u8[idx] = q;
        filled[idx] = true;
        filled_pixel_count += 1;
        let doc_x = bbox.x + (idx % w) as u32;
        let doc_y = bbox.y + (idx / w) as u32;
        let coord = TileCoord::from_pixel(doc_x as i32, doc_y as i32);
        let (ox, oy) = coord.pixel_origin();
        let lx = (doc_x as i32 - ox) as u32;
        let ly = (doc_y as i32 - oy) as u32;

        let buf = dirty_tiles.entry(coord).or_insert_with(|| {
            existing_tiles
                .get(&coord)
                .and_then(|tid| pool.get_tile(*tid))
                .map(|arc_buf| (**arc_buf).clone())
                .unwrap_or_default()
        });
        let cov_f = f32::from(q) / 255.0;
        let px_col = [
            params.color[0],
            params.color[1],
            params.color[2],
            (params.color[3] * cov_f).clamp(0.0, 1.0),
        ];
        buf.blend_pixel_over(lx, ly, px_col, lock_alpha);
    }

    let mut spread = if filled_pixel_count > 0 {
        let cx = params.polygon.iter().map(|p| p[0]).sum::<f32>() / (params.polygon.len() as f32)
            - (bbox.x as f32);
        let cy = params.polygon.iter().map(|p| p[1]).sum::<f32>() / (params.polygon.len() as f32)
            - (bbox.y as f32);
        let mut best_seed = (w / 2, h / 2);
        let mut best_d2 = f32::INFINITY;
        for (idx, &is_f) in filled.iter().enumerate() {
            if !is_f {
                continue;
            }
            let lx = (idx % w) as f32;
            let ly = (idx / w) as f32;
            let d2 = (lx - cx) * (lx - cx) + (ly - cy) * (ly - cy);
            if d2 < best_d2 {
                best_d2 = d2;
                best_seed = (idx % w, idx / w);
            }
        }
        compute_fill_spread_field(&filled, bbox, &[best_seed])
    } else {
        None
    };

    if let Some(sp) = spread.as_mut() {
        let sx = (sp.bounds.x - bbox.x) as usize;
        let sy = (sp.bounds.y - bbox.y) as usize;
        let sw = sp.bounds.width as usize;
        let sh = sp.bounds.height as usize;
        let mut sub_cov = vec![0u8; sw * sh];
        for ly in 0..sh {
            let src_off = (sy + ly) * w + sx;
            let dst_off = ly * sw;
            sub_cov[dst_off..dst_off + sw].copy_from_slice(&cov_u8[src_off..src_off + sw]);
        }
        sp.coverage = Some(sub_cov);
    }

    Some(FloodFillOutput {
        dirty_tiles: dirty_tiles.into_iter().collect(),
        filled_pixel_count,
        spread,
        ignored_seed_count: 0,
        effective_roi: Some(bbox),
    })
}
