use std::collections::{BTreeMap, HashMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::selection::{even_odd_crossings, SelectionMask};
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
    /// Post-fill edge dilation (`> 0`) or erosion (`< 0`) in pixels.
    pub expand_px: i32,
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
    /// Pre-morphological-op flood mask preserved when `expand_px != 0` so drag-fill callers
    /// can track reached pixels independently of dilated or eroded output paint.
    pub source_filled: Option<Vec<bool>>,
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
#[must_use]
pub fn max_channel_diff_u8(a: [u8; 4], b: [u8; 4]) -> i32 {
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
    expand_px: i32,
    has_external_reference: bool,
) -> FloodFillMaskResult {
    compute_flood_fill_mask_rgba_in_bounds(
        ref_rgba,
        width,
        height,
        local_seeds,
        tolerance_u8,
        close_gap_px,
        expand_px,
        has_external_reference,
        (0, 0, width, height),
    )
}

#[allow(clippy::too_many_arguments)]
fn flood_color_group_rgba(
    ref_rgba: &[[u8; 4]],
    width: usize,
    height: usize,
    group_seeds: &[(usize, usize)],
    rep_color: [u8; 4],
    tol: i32,
    close_gap_px: u32,
) -> Vec<bool> {
    let len = width * height;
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
    for &(sx, sy) in group_seeds {
        let idx = sy * width + sx;
        if !closed_barrier[idx] {
            if !group_filled[idx] {
                group_filled[idx] = true;
                queue.push_back((sx, sy));
            }
        } else if close_gap_px > 0 && !raw_barrier[idx] && !group_filled[idx] {
            // Seed lies on a valid matching pixel adjacent to a wall swallowed by Chebyshev dilation.
            // Step along !raw_barrier (honoring diagonal barrier rules) up to close_gap_px to reach open interior.
            let r = close_gap_px as usize;
            let min_x = sx.saturating_sub(r);
            let max_x = sx.saturating_add(r).min(width - 1);
            let min_y = sy.saturating_sub(r);
            let max_y = sy.saturating_add(r).min(height - 1);
            let win_w = max_x - min_x + 1;
            let win_h = max_y - min_y + 1;
            let mut pocket_visited = vec![false; win_w * win_h];
            let mut pocket_q = VecDeque::new();
            pocket_visited[(sy - min_y) * win_w + (sx - min_x)] = true;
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
                        let (Some(nx), Some(ny)) =
                            (px.checked_add_signed(dx), py.checked_add_signed(dy))
                        else {
                            continue;
                        };
                        if nx < min_x || nx > max_x || ny < min_y || ny > max_y {
                            continue;
                        }
                        let nidx = ny * width + nx;
                        let lidx = (ny - min_y) * win_w + (nx - min_x);
                        if raw_barrier[nidx] || pocket_visited[lidx] {
                            continue;
                        }
                        if dx != 0
                            && dy != 0
                            && raw_barrier[py * width + nx]
                            && raw_barrier[ny * width + px]
                        {
                            continue;
                        }
                        pocket_visited[lidx] = true;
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
        group_filled =
            expand_constrained_chebyshev(&group_filled, &raw_barrier, width, height, close_gap_px);
        fill_acute_corner_pockets(
            &mut group_filled,
            &closed_barrier,
            &raw_barrier,
            width,
            height,
            close_gap_px,
        );
    }

    group_filled
}

#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn compute_flood_fill_mask_rgba_in_bounds(
    ref_rgba: &[[u8; 4]],
    width: usize,
    height: usize,
    local_seeds: &[(usize, usize)],
    tolerance_u8: u8,
    close_gap_px: u32,
    expand_px: i32,
    has_external_reference: bool,
    work_bounds: (usize, usize, usize, usize),
) -> FloodFillMaskResult {
    compute_flood_fill_mask_rgba_in_bounds_with_reference_color(
        ref_rgba,
        width,
        height,
        local_seeds,
        tolerance_u8,
        close_gap_px,
        expand_px,
        has_external_reference,
        work_bounds,
        None,
    )
}

/// Computes a gap-closed flood-fill boolean mask constrained to `work_bounds`, optionally
/// matching all seeds against an explicit `reference_color` so pointer event batching cannot
/// alter the reference color across disconnected regions.
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn compute_flood_fill_mask_rgba_in_bounds_with_reference_color(
    ref_rgba: &[[u8; 4]],
    width: usize,
    height: usize,
    local_seeds: &[(usize, usize)],
    tolerance_u8: u8,
    close_gap_px: u32,
    expand_px: i32,
    has_external_reference: bool,
    work_bounds: (usize, usize, usize, usize),
    reference_color: Option<[u8; 4]>,
) -> FloodFillMaskResult {
    let len = width.saturating_mul(height);
    let (bx0, by0, bx1, by1) = work_bounds;
    if width == 0
        || height == 0
        || ref_rgba.len() != len
        || bx0 >= bx1
        || by0 >= by1
        || bx1 > width
        || by1 > height
    {
        return FloodFillMaskResult {
            filled: Vec::new(),
            active_seeds: Vec::new(),
            ignored_seed_count: 0,
            source_filled: None,
        };
    }

    let mut valid_samples: Vec<((usize, usize), [u8; 4])> = Vec::new();
    for &(lx, ly) in local_seeds {
        if lx >= bx0 && lx < bx1 && ly >= by0 && ly < by1 {
            valid_samples.push(((lx, ly), ref_rgba[ly * width + lx]));
        }
    }
    if valid_samples.is_empty() {
        return FloodFillMaskResult {
            filled: vec![false; len],
            active_seeds: Vec::new(),
            ignored_seed_count: 0,
            source_filled: None,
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
    if let Some(ref_col) = reference_color {
        for (coord, _) in kept_samples {
            active_seeds.push(coord);
        }
        if !active_seeds.is_empty() {
            color_groups.push(SeedColorGroup {
                rep_color: ref_col,
                seeds: active_seeds.clone(),
            });
        }
    } else {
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
    }

    let has_halo = bx0 > 0 || by0 > 0 || bx1 < width || by1 < height;
    let rw = bx1 - bx0;
    let rh = by1 - by0;
    let roi_rgba = if has_halo {
        let mut sub = Vec::with_capacity(rw * rh);
        for ry in 0..rh {
            let row_start = (by0 + ry) * width + bx0;
            sub.extend_from_slice(&ref_rgba[row_start..row_start + rw]);
        }
        Some(sub)
    } else {
        None
    };

    let mut filled = vec![false; len];
    for SeedColorGroup {
        rep_color,
        seeds: group_seeds,
    } in color_groups
    {
        let group_filled = if let Some(ref sub_rgba) = roi_rgba {
            let roi_seeds: Vec<(usize, usize)> = group_seeds
                .iter()
                .filter_map(|&(sx, sy)| {
                    (sx >= bx0 && sx < bx1 && sy >= by0 && sy < by1).then_some((sx - bx0, sy - by0))
                })
                .collect();
            let roi_filled =
                flood_color_group_rgba(sub_rgba, rw, rh, &roi_seeds, rep_color, tol, close_gap_px);
            let mut padded = vec![false; len];
            for ry in 0..rh {
                let dst = (by0 + ry) * width + bx0;
                padded[dst..dst + rw].copy_from_slice(&roi_filled[ry * rw..(ry + 1) * rw]);
            }

            if expand_px < 0 {
                // Sample halo pixels outside work_bounds for erosion distances without ever
                // allowing halo paths to connect back inside work_bounds.
                let mut halo_raw_barrier = vec![false; len];
                for (idx, &px) in ref_rgba.iter().enumerate() {
                    halo_raw_barrier[idx] = max_channel_diff_u8(px, rep_color) > tol;
                }
                let halo_closed_barrier = if close_gap_px > 0 {
                    dilate_mask_chebyshev(&halo_raw_barrier, width, height, close_gap_px)
                } else {
                    halo_raw_barrier.clone()
                };

                let mut halo_q = VecDeque::new();
                for ry in 0..rh {
                    for rx in 0..rw {
                        if (rx > 0 && rx + 1 < rw && ry > 0 && ry + 1 < rh)
                            || !roi_filled[ry * rw + rx]
                        {
                            continue;
                        }
                        let x = bx0 + rx;
                        let y = by0 + ry;
                        let neighbors = [
                            (x > 0).then(|| (x - 1, y)),
                            (x + 1 < width).then(|| (x + 1, y)),
                            (y > 0).then(|| (x, y - 1)),
                            (y + 1 < height).then(|| (x, y + 1)),
                        ];
                        for (nx, ny) in neighbors.into_iter().flatten() {
                            if nx >= bx0 && nx < bx1 && ny >= by0 && ny < by1 {
                                continue;
                            }
                            let nidx = ny * width + nx;
                            if !halo_closed_barrier[nidx] && !padded[nidx] {
                                padded[nidx] = true;
                                halo_q.push_back((nx, ny));
                            }
                        }
                    }
                }

                while let Some((x, y)) = halo_q.pop_front() {
                    let neighbors = [
                        (x > 0).then(|| (x - 1, y)),
                        (x + 1 < width).then(|| (x + 1, y)),
                        (y > 0).then(|| (x, y - 1)),
                        (y + 1 < height).then(|| (x, y + 1)),
                    ];
                    for (nx, ny) in neighbors.into_iter().flatten() {
                        if nx >= bx0 && nx < bx1 && ny >= by0 && ny < by1 {
                            continue;
                        }
                        let nidx = ny * width + nx;
                        if !halo_closed_barrier[nidx] && !padded[nidx] {
                            padded[nidx] = true;
                            halo_q.push_back((nx, ny));
                        }
                    }
                }

                if close_gap_px > 0 {
                    padded = expand_constrained_chebyshev(
                        &padded,
                        &halo_raw_barrier,
                        width,
                        height,
                        close_gap_px,
                    );
                    for ry in 0..rh {
                        let dst = (by0 + ry) * width + bx0;
                        padded[dst..dst + rw].copy_from_slice(&roi_filled[ry * rw..(ry + 1) * rw]);
                    }
                }
            }
            padded
        } else {
            flood_color_group_rgba(
                ref_rgba,
                width,
                height,
                &group_seeds,
                rep_color,
                tol,
                close_gap_px,
            )
        };

        for (dst, src) in filled.iter_mut().zip(group_filled.iter()) {
            *dst |= *src;
        }
    }

    let mut source_filled = None;
    if expand_px > 0 {
        source_filled = Some(filled.clone());
        filled = dilate_mask_bfs(&filled, width, height, expand_px as u32);
    } else if expand_px < 0 {
        source_filled = Some(filled.clone());
        filled = erode_mask_bfs(&filled, width, height, expand_px.unsigned_abs());
    }

    FloodFillMaskResult {
        filled,
        active_seeds,
        ignored_seed_count,
        source_filled,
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

    let sample_roi = resolve_contracted_sample_roi(
        canvas_w,
        canvas_h,
        roi,
        params.expand_px,
        params.close_gap_px,
        params.roi.is_some(),
    )?;
    let sw = sample_roi.width as usize;
    let sh = sample_roi.height as usize;
    let off_x = (roi.x - sample_roi.x) as usize;
    let off_y = (roi.y - sample_roi.y) as usize;

    let ref_ids: Vec<NodeId> = if params.reference_layers.is_empty() {
        vec![params.target_layer]
    } else {
        params.reference_layers.clone()
    };

    let ref_rgba = sample_reference_rgba(snapshot, pool, &ref_ids, sample_roi);

    // Collect valid seeds inside ROI (mapped into sample_roi coordinates).
    let mut local_seeds = Vec::new();
    for &(sx, sy) in &params.seed_points {
        if sx >= roi.x && sy >= roi.y && sx < roi.x + roi.width && sy < roi.y + roi.height {
            local_seeds.push(((sx - roi.x) as usize + off_x, (sy - roi.y) as usize + off_y));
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
    let mut mask_res = compute_flood_fill_mask_rgba_in_bounds(
        &ref_rgba,
        sw,
        sh,
        &local_seeds,
        tolerance_u8,
        params.close_gap_px,
        params.expand_px,
        has_external_reference,
        (off_x, off_y, off_x + w, off_y + h),
    );
    if sample_roi != roi {
        let mut cropped_filled = vec![false; w * h];
        for rly in 0..h {
            let src_start = (rly + off_y) * sw + off_x;
            cropped_filled[rly * w..(rly + 1) * w]
                .copy_from_slice(&mask_res.filled[src_start..src_start + w]);
        }
        mask_res.filled = cropped_filled;
        mask_res.active_seeds = mask_res
            .active_seeds
            .into_iter()
            .filter_map(|(ax, ay)| {
                let rx = ax.checked_sub(off_x)?;
                let ry = ay.checked_sub(off_y)?;
                (rx < w && ry < h).then_some((rx, ry))
            })
            .collect();
    }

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
                .map(|arc_buf| (*arc_buf).clone())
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

#[must_use]
pub fn resolve_contracted_sample_roi(
    canvas_w: u32,
    canvas_h: u32,
    roi: RectU32,
    expand_px: i32,
    close_gap_px: u32,
    explicit_roi: bool,
) -> Option<RectU32> {
    if expand_px >= 0 || canvas_w == 0 || canvas_h == 0 || roi.width == 0 || roi.height == 0 {
        return Some(roi);
    }
    let halo = expand_px.unsigned_abs().saturating_add(close_gap_px);
    let roi_pixels = u64::from(roi.width).saturating_mul(u64::from(roi.height));
    let max_padded_pixels = if explicit_roi {
        roi_pixels
            .saturating_add(roi_pixels.min(2_500_000))
            .max(roi_pixels.saturating_add(1_048_576))
    } else {
        6_000_000
    };
    let sx0 = roi.x.saturating_sub(halo);
    let sy0 = roi.y.saturating_sub(halo);
    let sx1 = roi
        .x
        .saturating_add(roi.width)
        .saturating_add(halo)
        .min(canvas_w);
    let sy1 = roi
        .y
        .saturating_add(roi.height)
        .saturating_add(halo)
        .min(canvas_h);
    let cand = RectU32::new(sx0, sy0, sx1.saturating_sub(sx0), sy1.saturating_sub(sy0));
    let padded_pixels = u64::from(cand.width).saturating_mul(u64::from(cand.height));
    (padded_pixels <= max_padded_pixels).then_some(cand)
}

#[must_use]
pub fn resolve_working_roi(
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
    let &(sx, sy) = seeds.first()?;
    let half = 1024u32;
    let x0 = sx.saturating_sub(half).min(canvas_w.saturating_sub(2048));
    let y0 = sy.saturating_sub(half).min(canvas_h.saturating_sub(2048));
    let w = 2048.min(canvas_w - x0);
    let h = 2048.min(canvas_h - y0);
    Some(RectU32::new(x0, y0, w, h))
}

#[must_use]
pub fn sample_reference_rgba<T: TileSource>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    layer_ids: &[NodeId],
    roi: RectU32,
) -> Vec<[u8; 4]> {
    sample_reference_rgba_with_override(snapshot, pool, layer_ids, roi, None)
}

#[must_use]
pub fn sample_reference_rgba_with_override<T: TileSource>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    layer_ids: &[NodeId],
    roi: RectU32,
    override_layer: Option<(NodeId, &HashMap<TileCoord, TileBuffer>)>,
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
        let layer_override = override_layer.and_then(|(oid, map)| (oid == id).then_some(map));

        let min_tx = (roi.x as i32).div_euclid(TILE_SIZE as i32);
        let max_tx = ((roi.x + roi.width - 1) as i32).div_euclid(TILE_SIZE as i32);
        let min_ty = (roi.y as i32).div_euclid(TILE_SIZE as i32);
        let max_ty = ((roi.y + roi.height - 1) as i32).div_euclid(TILE_SIZE as i32);

        for ty in min_ty..=max_ty {
            for tx in min_tx..=max_tx {
                let coord = TileCoord { x: tx, y: ty };
                let owned_override = layer_override.and_then(|m| m.get(&coord));
                let pool_arc;
                let tile: &TileBuffer = if let Some(buf) = owned_override {
                    buf
                } else {
                    let Some(tid) = tiles.get(&coord) else {
                        continue;
                    };
                    let Some(arc) = pool.get_tile(*tid) else {
                        continue;
                    };
                    pool_arc = arc;
                    &pool_arc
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

fn erode_mask_bfs(mask: &[bool], w: usize, h: usize, radius: u32) -> Vec<bool> {
    if radius == 0 || mask.is_empty() || w == 0 || h == 0 {
        return mask.to_vec();
    }
    let mut dist = vec![u32::MAX; w * h];
    let mut queue = VecDeque::new();

    for (idx, &v) in mask.iter().enumerate() {
        if !v {
            dist[idx] = 0;
            queue.push_back((idx % w, idx / w));
        }
    }

    if queue.is_empty() {
        // Every pixel inside the ROI is filled; canvas borders are treated as outside if the
        // filled mask reaches the ROI boundary only if we want border erosion, or preserve
        // interior when surrounded by barriers. Erode from pixels adjacent to ROI border too
        // only when !v; here if queue is empty, nothing borders an unfilled pixel.
        return mask.to_vec();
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
                queue.push_back((nx, ny));
            }
        }
    }

    mask.iter()
        .enumerate()
        .map(|(idx, &v)| v && dist[idx] > radius)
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
    let max_ray = close_gap_px
        .saturating_mul(6)
        .saturating_add(8)
        .min(w.max(h) as u32) as isize;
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

fn separable_box_blur_cov(mut coverage: Vec<f32>, w: usize, h: usize, radius: usize) -> Vec<f32> {
    let mut scratch = vec![0.0; coverage.len()];
    for (src, dst) in coverage.chunks_exact(w).zip(scratch.chunks_exact_mut(w)) {
        blur_coverage_line(src, dst, 1, w, radius);
    }
    for x in 0..w {
        blur_coverage_line(&scratch[x..], &mut coverage[x..], w, h, radius);
    }
    coverage
}

fn blur_coverage_line(src: &[f32], dst: &mut [f32], step: usize, len: usize, radius: usize) {
    let mut start = 0;
    let mut end = radius.min(len - 1);
    let mut sum: f64 = (0..=end).map(|i| f64::from(src[i * step])).sum();
    for index in 0..len {
        let first = index.saturating_sub(radius);
        let last = (index + radius).min(len - 1);
        while start < first {
            sum -= f64::from(src[start * step]);
            start += 1;
        }
        while end < last {
            end += 1;
            sum += f64::from(src[end * step]);
        }
        dst[index * step] = (sum / (end - start + 1) as f64) as f32;
    }
}

fn polygon_coverage(
    polygon: &[[f32; 2]],
    (canvas_w, canvas_h): (u32, u32),
    feather_px: f32,
) -> Option<(RectU32, Vec<f32>)> {
    const MAX_VERTICES: usize = 50_000;
    const MAX_PIXELS: u64 = 80_000_000;
    const MAX_SCANLINE_WORK: u64 = 120_000_000;

    if !feather_px.is_finite() || feather_px < 0.0 || polygon.len() > MAX_VERTICES {
        return None;
    }
    let empty = || (RectU32::new(0, 0, 0, 0), Vec::new());
    if canvas_w == 0 || canvas_h == 0 || polygon.len() < 3 {
        return Some(empty());
    }

    let mut min = [f32::INFINITY; 2];
    let mut max = [f32::NEG_INFINITY; 2];
    for p in polygon {
        for axis in 0..2 {
            if !p[axis].is_finite() {
                return None;
            }
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }

    let feather_px = feather_px.min(64.0);
    let pad = f64::from(feather_px.ceil()) + 1.0;
    let x0 = (f64::from(min[0]).floor() - pad).clamp(0.0, f64::from(canvas_w)) as u32;
    let y0 = (f64::from(min[1]).floor() - pad).clamp(0.0, f64::from(canvas_h)) as u32;
    let x1 = (f64::from(max[0]).ceil() + pad).clamp(0.0, f64::from(canvas_w)) as u32;
    let y1 = (f64::from(max[1]).ceil() + pad).clamp(0.0, f64::from(canvas_h)) as u32;
    if x0 >= x1 || y0 >= y1 {
        return Some(empty());
    }

    let bbox = RectU32::new(x0, y0, x1 - x0, y1 - y0);
    let w = bbox.width as usize;
    let h = bbox.height as usize;
    if (w as u64) * (h as u64) > MAX_PIXELS
        || (h as u64) * (polygon.len() as u64) > MAX_SCANLINE_WORK
    {
        return None;
    }

    let mut coverage = vec![0.0_f32; w * h];
    let mut crossings = Vec::new();
    for (row, values) in coverage.chunks_exact_mut(w).enumerate() {
        for dy in [0.25, 0.75] {
            even_odd_crossings(polygon, (y0 as usize + row) as f32 + dy, &mut crossings);
            for &[left, right] in crossings.as_chunks::<2>().0 {
                for dx in [0.25, 0.75] {
                    let first = (f64::from(left) - f64::from(x0) - dx).ceil() as usize;
                    let last = (f64::from(right) - f64::from(x0) - dx).ceil() as usize;
                    for value in &mut values[first.min(w)..last.min(w)] {
                        *value += 0.25;
                    }
                }
            }
        }
    }
    if feather_px > 0.0 {
        let radius = feather_px.round().clamp(1.0, 32.0) as usize;
        coverage = separable_box_blur_cov(coverage, w, h, radius);
    }
    Some((bbox, coverage))
}

/// Directly rasterizes a closed polygon with 2x2 anti-aliasing and optional feathering.
/// The spread field is used by trajectory animation.
#[must_use]
pub fn rasterize_filled_polygon<T: TileSource>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    params: &FillShapeParams,
) -> Option<FloodFillOutput> {
    let target_node = snapshot.node(params.target_layer)?;
    let crate::node::NodeContent::Raster {
        tiles: existing_tiles,
    } = &target_node.content
    else {
        return None;
    };
    let (bbox, cov) = polygon_coverage(&params.polygon, snapshot.canvas_size, params.feather_px)?;
    if cov.is_empty() {
        return Some(FloodFillOutput {
            dirty_tiles: BTreeMap::new(),
            filled_pixel_count: 0,
            spread: None,
            ignored_seed_count: 0,
            effective_roi: None,
        });
    }
    let w = bbox.width as usize;
    let h = bbox.height as usize;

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
                .map(|arc_buf| (*arc_buf).clone())
                .unwrap_or_default()
        });
        let mut color = params.color;
        color[3] *= f32::from(q) / 255.0;
        buf.blend_pixel_over(lx, ly, color, lock_alpha);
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

/// Desktop polygon paint parameters, with an optional soft selection clip.
pub struct PolygonPaint<'a> {
    pub layer: NodeId,
    pub polygons: &'a [Vec<[f32; 2]>],
    pub color: [f32; 4],
    pub feather_px: f32,
    pub erase: bool,
    pub selection: Option<&'a SelectionMask>,
    pub capture_coverage: bool,
}

/// Result of a polygon paint operation and its optional trajectory mask.
#[derive(Default)]
pub struct PolygonPaintOutput {
    pub dirty_tiles: BTreeMap<TileCoord, TileBuffer>,
    pub filled_pixel_count: usize,
    pub coverage: Option<(RectU32, Vec<u8>)>,
}

/// Blends the maximum polygon coverage once per pixel, including where mirrored polygons overlap.
#[must_use]
pub fn paint_polygon_union(
    snapshot: &DocumentSnapshot,
    pool: &impl TileSource,
    params: &PolygonPaint<'_>,
) -> Option<PolygonPaintOutput> {
    const TILE_PIXELS: usize = (TILE_SIZE * TILE_SIZE) as usize;
    const MAX_COVERAGE_TILES: usize = 80_000_000 / TILE_PIXELS;
    let node = snapshot.node(params.layer)?;
    let existing = node.tiles()?;
    if node.lock_alpha && params.erase {
        return Some(PolygonPaintOutput::default());
    }
    let mut coverage_by_tile: BTreeMap<TileCoord, Vec<u8>> = BTreeMap::new();
    for polygon in params.polygons {
        let (bbox, coverage) = polygon_coverage(polygon, snapshot.canvas_size, params.feather_px)?;
        for (i, coverage) in coverage.into_iter().enumerate() {
            let x = bbox.x as i32 + (i % bbox.width as usize) as i32;
            let y = bbox.y as i32 + (i / bbox.width as usize) as i32;
            let mask = params
                .selection
                .map_or(1.0, |selection| selection.alpha_at(x, y));
            let alpha = (coverage * mask * 255.0).round() as u8;
            if alpha == 0 {
                continue;
            }
            let coord = TileCoord::from_pixel(x, y);
            if (node.lock_alpha || params.erase) && !existing.contains_key(&coord) {
                continue;
            }
            let (ox, oy) = coord.pixel_origin();
            let index = (y - oy) as usize * TILE_SIZE as usize + (x - ox) as usize;
            let tile = coverage_by_tile
                .entry(coord)
                .or_insert_with(|| vec![0; TILE_PIXELS]);
            tile[index] = tile[index].max(alpha);
            if coverage_by_tile.len() > MAX_COVERAGE_TILES {
                return None;
            }
        }
    }
    let mut output = PolygonPaintOutput::default();
    let mut min = [u32::MAX; 2];
    let mut max = [0; 2];
    for (&coord, coverage) in &mut coverage_by_tile {
        let before = existing.get(&coord).and_then(|id| pool.get_tile(*id));
        let mut buffer = before.as_deref().cloned().unwrap_or_default();
        let (ox, oy) = coord.pixel_origin();
        let mut touched = 0;
        for (i, alpha) in coverage.iter_mut().enumerate() {
            let q = *alpha;
            if q == 0 {
                continue;
            }
            let x = i as u32 % TILE_SIZE;
            let y = i as u32 / TILE_SIZE;
            let original = buffer.get_pixel(x, y);
            let mut color = params.color;
            color[3] *= f32::from(q) / 255.0;
            if params.erase {
                buffer.erase_pixel(x, y, color[3]);
            } else {
                buffer.blend_pixel_over(x, y, color, node.lock_alpha);
            }
            if buffer.get_pixel(x, y) == original {
                *alpha = 0;
                continue;
            }
            touched += 1;
            if params.capture_coverage {
                let px = ox as u32 + x;
                let py = oy as u32 + y;
                min[0] = min[0].min(px);
                min[1] = min[1].min(py);
                max[0] = max[0].max(px + 1);
                max[1] = max[1].max(py + 1);
            }
        }
        if touched != 0 {
            output.dirty_tiles.insert(coord, buffer);
            output.filled_pixel_count += touched;
        }
    }
    if params.capture_coverage && output.filled_pixel_count > 0 {
        let bounds = RectU32::new(min[0], min[1], max[0] - min[0], max[1] - min[1]);
        let area = u64::from(bounds.width) * u64::from(bounds.height);
        if area <= 80_000_000 {
            let mut coverage = vec![0; area as usize];
            for (&coord, values) in &coverage_by_tile {
                if !output.dirty_tiles.contains_key(&coord) {
                    continue;
                }
                let (ox, oy) = coord.pixel_origin();
                let x0 = bounds.x.max(ox as u32);
                let x1 = (bounds.x + bounds.width).min(ox as u32 + TILE_SIZE);
                let y0 = bounds.y.max(oy as u32);
                let y1 = (bounds.y + bounds.height).min(oy as u32 + TILE_SIZE);
                let width = (x1 - x0) as usize;
                for y in y0..y1 {
                    let src = ((y - oy as u32) * TILE_SIZE + x0 - ox as u32) as usize;
                    let dst = ((y - bounds.y) * bounds.width + x0 - bounds.x) as usize;
                    coverage[dst..dst + width].copy_from_slice(&values[src..src + width]);
                }
            }
            output.coverage = Some((bounds, coverage));
        }
    }
    Some(output)
}
