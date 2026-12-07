use std::collections::{BTreeMap, HashMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::snapshot::DocumentSnapshot;
use crate::tile::{linear_to_srgb_u8, u16_to_f32, TileBuffer, TileSource};
use crate::types::{NodeId, RectU32, TileCoord, TILE_SIZE};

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

/// Dirty tiles produced by [`smart_flood_fill`].
#[derive(Clone, Debug)]
pub struct FloodFillOutput {
    pub dirty_tiles: BTreeMap<TileCoord, TileBuffer>,
    pub filled_pixel_count: usize,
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
        });
    }

    let (canvas_w, canvas_h) = snapshot.canvas_size;
    if canvas_w == 0 || canvas_h == 0 {
        return None;
    }

    let roi = resolve_working_roi(canvas_w, canvas_h, &params.seed_points, params.roi)?;
    let w = roi.width as usize;
    let h = roi.height as usize;
    let len = w * h;

    let ref_ids: Vec<NodeId> = if params.reference_layers.is_empty() {
        vec![params.target_layer]
    } else {
        params.reference_layers.clone()
    };

    let ref_rgba = sample_reference_rgba(snapshot, pool, &ref_ids, roi);

    // Collect valid seeds inside ROI.
    let mut seed_colors = Vec::new();
    let mut valid_seeds = Vec::new();
    for &(sx, sy) in &params.seed_points {
        if sx >= roi.x && sy >= roi.y && sx < roi.x + roi.width && sy < roi.y + roi.height {
            let lx = (sx - roi.x) as usize;
            let ly = (sy - roi.y) as usize;
            let idx = ly * w + lx;
            seed_colors.push(ref_rgba[idx]);
            valid_seeds.push((lx, ly));
        }
    }
    if valid_seeds.is_empty() {
        return Some(FloodFillOutput {
            dirty_tiles: BTreeMap::new(),
            filled_pixel_count: 0,
        });
    }

    let tol = (params.tolerance.clamp(0.0, 1.0) * 255.0).round() as i32;
    let mut raw_barrier = vec![false; len];
    for (idx, px) in ref_rgba.iter().enumerate() {
        let matches_any = seed_colors.iter().any(|sc| {
            let dr = (i32::from(px[0]) - i32::from(sc[0])).abs();
            let dg = (i32::from(px[1]) - i32::from(sc[1])).abs();
            let db = (i32::from(px[2]) - i32::from(sc[2])).abs();
            let da = (i32::from(px[3]) - i32::from(sc[3])).abs();
            dr.max(dg).max(db).max(da) <= tol
        });
        raw_barrier[idx] = !matches_any;
    }

    // Morphological dilation of raw_barrier seals gaps <= 2 * close_gap_px.
    let closed_barrier = if params.close_gap_px > 0 {
        dilate_mask_bfs(&raw_barrier, w, h, params.close_gap_px)
    } else {
        raw_barrier.clone()
    };

    let mut filled = vec![false; len];
    let mut queue = VecDeque::new();
    for &(sx, sy) in &valid_seeds {
        let idx = sy * w + sx;
        if !closed_barrier[idx] && !filled[idx] {
            filled[idx] = true;
            queue.push_back((sx, sy));
        }
    }

    while let Some((x, y)) = queue.pop_front() {
        let neighbors = [
            (x > 0).then(|| (x - 1, y)),
            (x + 1 < w).then(|| (x + 1, y)),
            (y > 0).then(|| (x, y - 1)),
            (y + 1 < h).then(|| (x, y + 1)),
        ];
        for next in neighbors.into_iter().flatten() {
            let nidx = next.1 * w + next.0;
            if !closed_barrier[nidx] && !filled[nidx] {
                filled[nidx] = true;
                queue.push_back(next);
            }
        }
    }

    // Walk filled front back toward the undilated wall (capped at close_gap_px) without crossing raw_barrier.
    if params.close_gap_px > 0 {
        filled = expand_constrained(&filled, &raw_barrier, w, h, params.close_gap_px);
    }

    // Optional edge expansion into anti-aliased line art pixels.
    if params.expand_px > 0 {
        filled = dilate_mask_bfs(&filled, w, h, params.expand_px);
    }

    let mut dirty_tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
    let mut filled_pixel_count = 0usize;
    let lock_alpha = target_node.lock_alpha;

    for (idx, &is_filled) in filled.iter().enumerate() {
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

    Some(FloodFillOutput {
        dirty_tiles: dirty_tiles.into_iter().collect(),
        filled_pixel_count,
    })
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

fn expand_constrained(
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
        let neighbors = [
            (x > 0).then(|| (x - 1, y)),
            (x + 1 < w).then(|| (x + 1, y)),
            (y > 0).then(|| (x, y - 1)),
            (y + 1 < h).then(|| (x, y + 1)),
        ];
        for (nx, ny) in neighbors.into_iter().flatten() {
            let nidx = ny * w + nx;
            if !barrier[nidx] && dist[nidx] > d + 1 {
                dist[nidx] = d + 1;
                out[nidx] = true;
                queue.push_back((nx, ny));
            }
        }
    }
    out
}
