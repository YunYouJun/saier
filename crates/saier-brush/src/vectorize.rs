use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use saier_scene::{
    linear_to_srgb_u8, u16_to_f32, RectU32, TileCoord, TileId, TilePool, VectorPoint, VectorStroke,
    VectorStrokeStyle, VectorStrokeTip, TILE_SIZE,
};
use serde::{Deserialize, Serialize};

/// Default maximum ROI pixel count (`4096 × 4096`) allowed for synchronous dense vectorization.
pub const DEFAULT_MAX_VECTORIZE_PIXELS: u64 = 16_777_216;

const fn default_max_vectorize_pixels() -> u64 {
    DEFAULT_MAX_VECTORIZE_PIXELS
}

/// Errors returned by bounded raster-to-vector vectorization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VectorizeError {
    PixelBudgetExceeded {
        width: u32,
        height: u32,
        pixels: u64,
        max_pixels: u64,
    },
    ThinningBudgetExceeded,
    EmbeddedTipBudgetExceeded,
}

impl fmt::Display for VectorizeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PixelBudgetExceeded {
                width,
                height,
                pixels,
                max_pixels,
            } => write!(
                f,
                "vectorize ROI {width}x{height} ({pixels} px) exceeds pixel budget ({max_pixels} px)"
            ),
            Self::ThinningBudgetExceeded => write!(f, "lineart thinning exceeded its work budget"),
            Self::EmbeddedTipBudgetExceeded => write!(f, "vectorized strokes exceed the embedded brush tip budget"),
        }
    }
}

impl std::error::Error for VectorizeError {}

/// Configuration for deterministic raster-to-vector lineart vectorization.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VectorizeOptions {
    /// Minimum alpha (1..=255) for a pixel to be considered foreground ink (`0` is clamped to `1`).
    pub alpha_threshold: u8,
    /// When `true`, also require luminance `< 220` so white-background scans can be vectorized.
    pub use_luminance: bool,
    /// Detect fully opaque inputs, then use luminance to separate ink from light paper.
    #[serde(default)]
    pub auto_detect_opaque_background: bool,
    /// Minimum traced chain arc length in document pixels; shorter dust chains are discarded.
    pub min_stroke_length_px: f32,
    /// Ramer-Douglas-Peucker simplification tolerance in document pixels.
    pub rdp_epsilon: f32,
    /// Interior bend angle threshold (degrees) below which a vertex is marked `corner = true`.
    pub corner_angle_deg: f32,
    /// Maximum clamped stroke width in document pixels.
    pub max_stroke_width_px: f32,
    /// Minimum clamped stroke width in document pixels.
    pub min_stroke_width_px: f32,
    /// Brush preset identifier assigned to generated [`VectorStroke`]s.
    pub brush_preset_id: String,
    /// Linear RGBA color assigned to generated [`VectorStroke`]s.
    pub color: [f32; 4],
    /// Optional per-stroke opacity override assigned to generated [`VectorStroke`]s.
    #[serde(default)]
    pub opacity: Option<f32>,
    /// Optional style overrides assigned to generated [`VectorStroke`]s.
    pub style: Option<VectorStrokeStyle>,
    /// Document-space X offset added to pixel coordinates.
    pub origin_x: f32,
    /// Document-space Y offset added to pixel coordinates.
    pub origin_y: f32,
    /// Sequential stroke ID assigned to the first output stroke.
    pub start_stroke_id: u64,
    /// Safety cap on the maximum number of strokes returned.
    pub max_strokes: usize,
    /// Hard pixel budget (`width * height`) enforced before allocating dense buffers.
    #[serde(default = "default_max_vectorize_pixels")]
    pub max_pixels: u64,
}

impl Default for VectorizeOptions {
    fn default() -> Self {
        Self {
            alpha_threshold: 32,
            use_luminance: false,
            auto_detect_opaque_background: false,
            min_stroke_length_px: 4.0,
            rdp_epsilon: 1.1,
            corner_angle_deg: 115.0,
            max_stroke_width_px: 28.0,
            min_stroke_width_px: 1.0,
            brush_preset_id: "pen".to_owned(),
            color: [0.0, 0.0, 0.0, 1.0],
            opacity: None,
            style: None,
            origin_x: 0.0,
            origin_y: 0.0,
            start_stroke_id: 1,
            max_strokes: 2048,
            max_pixels: DEFAULT_MAX_VECTORIZE_PIXELS,
        }
    }
}

/// Output of raster lineart vectorization along with diagnostic counters.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VectorizeResult {
    pub strokes: Vec<VectorStroke>,
    pub foreground_pixels: usize,
    pub skeleton_pixels: usize,
    pub merged_junctions: usize,
}

impl VectorizeResult {
    fn empty() -> Self {
        Self::default()
    }
}

fn check_vectorize_pixel_budget(
    width: u32,
    height: u32,
    max_pixels: u64,
) -> Result<(), VectorizeError> {
    let pixels = u64::from(width).saturating_mul(u64::from(height));
    let budget = if max_pixels == 0 {
        DEFAULT_MAX_VECTORIZE_PIXELS
    } else {
        max_pixels
    };
    if pixels > budget {
        return Err(VectorizeError::PixelBudgetExceeded {
            width,
            height,
            pixels,
            max_pixels: budget,
        });
    }
    Ok(())
}

/// Deterministically vectorizes an sRGB/alpha `RGBA8` buffer into [`VectorStroke`]s,
/// rejecting oversized ROIs before allocating dense working buffers.
pub fn try_vectorize_rgba_to_strokes(
    rgba: &[u8],
    width: u32,
    height: u32,
    opts: &VectorizeOptions,
) -> Result<VectorizeResult, VectorizeError> {
    check_vectorize_pixel_budget(width, height, opts.max_pixels)?;
    let w = width as usize;
    let h = height as usize;
    let Some(pixel_count) = w.checked_mul(h) else {
        return Ok(VectorizeResult::empty());
    };
    let Some(required_bytes) = pixel_count.checked_mul(4) else {
        return Ok(VectorizeResult::empty());
    };
    if w == 0 || h == 0 || rgba.len() < required_bytes || opts.max_strokes == 0 {
        return Ok(VectorizeResult::empty());
    }

    // Step 1: Foreground mask (never treat alpha == 0 transparent pixels as ink).
    let alpha_threshold = opts.alpha_threshold.max(1);
    let use_luminance = opts.use_luminance
        || (opts.auto_detect_opaque_background
            && rgba[..required_bytes]
                .as_chunks::<4>()
                .0
                .iter()
                .all(|px| px[3] == 255));
    let mut mask = vec![false; pixel_count];
    let mut foreground_pixels = 0usize;
    for (i, fg) in mask.iter_mut().enumerate() {
        let base = i * 4;
        let r = rgba[base];
        let g = rgba[base + 1];
        let b = rgba[base + 2];
        let a = rgba[base + 3];
        let is_fg = if use_luminance {
            let luma = 0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b);
            a >= alpha_threshold && luma < 220.0
        } else {
            a >= alpha_threshold
        };
        if is_fg {
            *fg = true;
            foreground_pixels += 1;
        }
    }

    if foreground_pixels == 0 {
        return Ok(VectorizeResult::empty());
    }

    // Bound Zhang-Suen thinning before spending time on the distance transform.
    let mut skel = zhang_suen_thin(&mask, w, h)?;
    cleanup_stair_pixels(&mut skel, w, h);

    let skeleton_pixels = skel.iter().filter(|&&v| v).count();
    if skeleton_pixels == 0 {
        return Ok(VectorizeResult {
            strokes: Vec::new(),
            foreground_pixels,
            skeleton_pixels: 0,
            merged_junctions: 0,
        });
    }

    let dist = euclidean_distance_transform(&mask, w, h);

    // Junction-aware chain tracing + tangent-continuity merging.
    let (chains, merged_junctions) = trace_and_merge_chains(&skel, w, h);

    // Step 5: Polyline simplification, corner marking & width-to-pressure fitting.
    let min_w = opts.min_stroke_width_px.max(0.1);
    let max_w = opts.max_stroke_width_px.max(min_w);

    struct BuiltStroke {
        stroke: VectorStroke,
        arc_length: f32,
        first_x: f32,
        first_y: f32,
    }

    let mut built = Vec::new();
    for chain in chains {
        if chain.pixels.len() < 2 {
            continue;
        }
        let arc_length = chain_arc_length(&chain.pixels);
        if arc_length < opts.min_stroke_length_px {
            continue;
        }
        // Discard leftover short internal junction bridges / thinning spurs / pinhole rings.
        let first_px = chain.pixels[0];
        let last_px = chain.pixels[chain.pixels.len() - 1];
        let chord_len =
            (last_px.0 as f32 - first_px.0 as f32).hypot(last_px.1 as f32 - first_px.1 as f32);
        if (chain.start_was_junction || chain.end_was_junction)
            && (arc_length <= 8.0 || (arc_length <= 16.0 && chord_len <= 4.0))
        {
            continue;
        }
        if chain.is_closed && arc_length <= 10.0 {
            continue;
        }

        let raw_diams: Vec<f32> = chain
            .pixels
            .iter()
            .map(|&(px, py)| {
                let d = dist[py as usize * w + px as usize];
                (2.0 * d - 1.0).clamp(min_w, max_w)
            })
            .collect();
        let smoothed_diams = smooth_3tap(&raw_diams, chain.is_closed);

        // Build full-resolution points for RDP index selection.
        let full_pts: Vec<[f32; 2]> = chain
            .pixels
            .iter()
            .map(|&(px, py)| {
                [
                    opts.origin_x + px as f32 + 0.5,
                    opts.origin_y + py as f32 + 0.5,
                ]
            })
            .collect();

        let kept_indices = simplify_indices_rdp(&full_pts, &smoothed_diams, opts.rdp_epsilon);
        if kept_indices.len() < 2 {
            continue;
        }

        // 90th-percentile smoothed local diameter defines stroke nominal width.
        let mut sorted_diams = smoothed_diams.clone();
        sorted_diams.sort_by(f32::total_cmp);
        let pct_idx = (((sorted_diams.len() - 1) as f32) * 0.90).round() as usize;
        let stroke_width = sorted_diams[pct_idx].clamp(min_w, max_w).max(0.01);

        let mut points: Vec<VectorPoint> = kept_indices
            .iter()
            .map(|&idx| {
                let [x, y] = full_pts[idx];
                let pressure = (smoothed_diams[idx] / stroke_width).clamp(0.12, 1.0);
                VectorPoint {
                    x,
                    y,
                    pressure,
                    tilt_x: 0.0,
                    tilt_y: 0.0,
                    corner: false,
                    ..VectorPoint::default()
                }
            })
            .collect();

        // Mark sharp interior corners.
        if points.len() >= 3 {
            for i in 1..(points.len() - 1) {
                let angle_deg = interior_angle_deg(
                    [points[i - 1].x, points[i - 1].y],
                    [points[i].x, points[i].y],
                    [points[i + 1].x, points[i + 1].y],
                );
                if angle_deg < opts.corner_angle_deg {
                    points[i].corner = true;
                }
            }
        }

        let first_x = points[0].x;
        let first_y = points[0].y;
        // Calibrate pressure-to-width mapping to 1.0x measured stroke width unless caller
        // explicitly overrides `pressure_size_max`, preventing the legacy 2.5x default swell.
        let mut stroke_style = opts.style.clone().unwrap_or_default();
        if stroke_style.pressure_size_max.is_none() {
            stroke_style.pressure_size_max = Some(1.0);
        }
        built.push(BuiltStroke {
            stroke: VectorStroke {
                id: 0,
                brush_preset_id: opts.brush_preset_id.clone(),
                color: opts.color,
                width: stroke_width,
                opacity: opts.opacity,
                style: Some(stroke_style),
                points: Arc::new(points),
            },
            arc_length,
            first_x,
            first_y,
        });
    }

    // Step 6: Painterly ordering (longest outer contours first, deterministic tie-break).
    built.sort_by(|a, b| {
        b.arc_length
            .total_cmp(&a.arc_length)
            .then_with(|| a.first_y.total_cmp(&b.first_y))
            .then_with(|| a.first_x.total_cmp(&b.first_x))
    });
    built.truncate(opts.max_strokes);

    // Each stored stroke is self-contained. Bound the uncompressed bitmap payload
    // before persisting the same custom shape or paper grain for many strokes in one conversion.
    const MAX_EMBEDDED_TIP_BYTES: usize = 16 * 1024 * 1024;
    let tip_bytes = match opts.style.as_ref().and_then(|style| style.tip.as_ref()) {
        Some(VectorStrokeTip::Bitmap { alpha, .. }) => alpha.len(),
        _ => 0,
    };
    let tex_bytes = opts
        .style
        .as_ref()
        .and_then(|style| style.custom_texture.as_ref())
        .map_or(0, |t| t.alpha.len());
    if tip_bytes
        .saturating_add(tex_bytes)
        .saturating_mul(built.len())
        > MAX_EMBEDDED_TIP_BYTES
    {
        return Err(VectorizeError::EmbeddedTipBudgetExceeded);
    }

    let strokes = built
        .into_iter()
        .enumerate()
        .map(|(i, mut item)| {
            item.stroke.id = opts.start_stroke_id.saturating_add(i as u64);
            item.stroke
        })
        .collect();

    Ok(VectorizeResult {
        strokes,
        foreground_pixels,
        skeleton_pixels,
        merged_junctions,
    })
}

/// Deterministically vectorizes an sRGB/alpha `RGBA8` buffer into [`VectorStroke`]s.
///
/// Returns an empty result without allocating working buffers if the ROI exceeds
/// `opts.max_pixels`. Use [`try_vectorize_rgba_to_strokes`] to surface budget errors.
#[must_use]
pub fn vectorize_rgba_to_strokes(
    rgba: &[u8],
    width: u32,
    height: u32,
    opts: &VectorizeOptions,
) -> VectorizeResult {
    try_vectorize_rgba_to_strokes(rgba, width, height, opts).unwrap_or_default()
}

/// Reads linear16 premultiplied tiles in `roi` into an sRGB/alpha `RGBA8` buffer and vectorizes it,
/// enforcing `opts.max_pixels` before allocating the dense RGBA buffer.
pub fn try_vectorize_tiles_to_strokes(
    tiles: &BTreeMap<TileCoord, TileId>,
    pool: &TilePool,
    roi: RectU32,
    opts: &VectorizeOptions,
) -> Result<VectorizeResult, VectorizeError> {
    if roi.width == 0 || roi.height == 0 {
        return Ok(VectorizeResult::empty());
    }
    check_vectorize_pixel_budget(roi.width, roi.height, opts.max_pixels)?;
    let w = roi.width as usize;
    let h = roi.height as usize;
    let Some(byte_len) = w.checked_mul(h).and_then(|n| n.checked_mul(4)) else {
        return Ok(VectorizeResult::empty());
    };
    let mut rgba = vec![0u8; byte_len];

    let roi_x1 = roi.x.saturating_add(roi.width);
    let roi_y1 = roi.y.saturating_add(roi.height);
    let min_tx = (roi.x / TILE_SIZE) as i32;
    let max_tx = ((roi_x1.saturating_sub(1)) / TILE_SIZE) as i32;
    let min_ty = (roi.y / TILE_SIZE) as i32;
    let max_ty = ((roi_y1.saturating_sub(1)) / TILE_SIZE) as i32;

    for ty in min_ty..=max_ty {
        for tx in min_tx..=max_tx {
            let coord = TileCoord { x: tx, y: ty };
            let Some(&tile_id) = tiles.get(&coord) else {
                continue;
            };
            let Some(buf) = pool.get(tile_id) else {
                continue;
            };
            let tile_ox = (tx as u32) * TILE_SIZE;
            let tile_oy = (ty as u32) * TILE_SIZE;
            let x_start = roi.x.max(tile_ox);
            let y_start = roi.y.max(tile_oy);
            let x_end = roi_x1.min(tile_ox + TILE_SIZE);
            let y_end = roi_y1.min(tile_oy + TILE_SIZE);

            for doc_y in y_start..y_end {
                let ly = doc_y - tile_oy;
                let out_y = (doc_y - roi.y) as usize;
                for doc_x in x_start..x_end {
                    let lx = doc_x - tile_ox;
                    let px = buf.get_pixel(lx, ly);
                    let a_f = u16_to_f32(px[3]).clamp(0.0, 1.0);
                    if a_f <= 0.0 {
                        continue;
                    }
                    let inv_a = 1.0 / a_f;
                    let r = linear_to_srgb_u8((u16_to_f32(px[0]) * inv_a).clamp(0.0, 1.0));
                    let g = linear_to_srgb_u8((u16_to_f32(px[1]) * inv_a).clamp(0.0, 1.0));
                    let b = linear_to_srgb_u8((u16_to_f32(px[2]) * inv_a).clamp(0.0, 1.0));
                    let a = (a_f * 255.0).round().clamp(0.0, 255.0) as u8;

                    let out_idx = (out_y * w + (doc_x - roi.x) as usize) * 4;
                    rgba[out_idx] = r;
                    rgba[out_idx + 1] = g;
                    rgba[out_idx + 2] = b;
                    rgba[out_idx + 3] = a;
                }
            }
        }
    }

    let mut local_opts = opts.clone();
    local_opts.origin_x = roi.x as f32;
    local_opts.origin_y = roi.y as f32;
    try_vectorize_rgba_to_strokes(&rgba, roi.width, roi.height, &local_opts)
}

/// Reads linear16 premultiplied tiles in `roi` into an sRGB/alpha `RGBA8` buffer and vectorizes it.
#[must_use]
pub fn vectorize_tiles_to_strokes(
    tiles: &BTreeMap<TileCoord, TileId>,
    pool: &TilePool,
    roi: RectU32,
    opts: &VectorizeOptions,
) -> VectorizeResult {
    try_vectorize_tiles_to_strokes(tiles, pool, roi, opts).unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Step 2: Exact 2D Euclidean Distance Transform (Felzenszwalb & Huttenlocher)
// ---------------------------------------------------------------------------

fn euclidean_distance_transform(mask: &[bool], w: usize, h: usize) -> Vec<f32> {
    let inf = ((w + h) as f32).powi(2) * 4.0 + 100.0;
    let mut col_dt = vec![0.0_f32; w * h];

    let max_dim = w.max(h) + 2;
    let mut f = vec![0.0_f32; max_dim];
    let mut d = vec![0.0_f32; max_dim];
    let mut v = vec![0usize; max_dim];
    let mut z = vec![0.0_f32; max_dim + 1];

    // Pass 1: columns (padded with background at y = -1 and y = h).
    let col_n = h + 2;
    for x in 0..w {
        f[0] = 0.0;
        f[h + 1] = 0.0;
        for y in 0..h {
            f[y + 1] = if mask[y * w + x] { inf } else { 0.0 };
        }
        edt_1d(
            &f[..col_n],
            &mut d[..col_n],
            &mut v[..col_n],
            &mut z[..=col_n],
        );
        for y in 0..h {
            col_dt[y * w + x] = d[y + 1];
        }
    }

    // Pass 2: rows (padded with background at x = -1 and x = w).
    let row_n = w + 2;
    let mut dist = vec![0.0_f32; w * h];
    for y in 0..h {
        f[0] = 0.0;
        f[w + 1] = 0.0;
        for x in 0..w {
            f[x + 1] = col_dt[y * w + x];
        }
        edt_1d(
            &f[..row_n],
            &mut d[..row_n],
            &mut v[..row_n],
            &mut z[..=row_n],
        );
        for x in 0..w {
            dist[y * w + x] = if mask[y * w + x] {
                d[x + 1].max(0.0).sqrt()
            } else {
                0.0
            };
        }
    }

    dist
}

fn edt_1d(f: &[f32], d: &mut [f32], v: &mut [usize], z: &mut [f32]) {
    let n = f.len();
    if n == 0 {
        return;
    }
    let mut k: usize = 0;
    v[0] = 0;
    z[0] = f32::NEG_INFINITY;
    z[1] = f32::INFINITY;

    for q in 1..n {
        let fq = f[q];
        loop {
            let vk = v[k];
            let q_f = q as f32;
            let vk_f = vk as f32;
            let s = ((fq + q_f * q_f) - (f[vk] + vk_f * vk_f)) / (2.0 * (q_f - vk_f));
            if s <= z[k] {
                if k == 0 {
                    break;
                }
                k -= 1;
            } else {
                k += 1;
                v[k] = q;
                z[k] = s;
                z[k + 1] = f32::INFINITY;
                break;
            }
        }
    }

    k = 0;
    for (q, dq) in d.iter_mut().enumerate().take(n) {
        let q_f = q as f32;
        while z[k + 1] < q_f {
            k += 1;
        }
        let vk = v[k];
        let dx = q_f - vk as f32;
        *dq = dx * dx + f[vk];
    }
}

// ---------------------------------------------------------------------------
// Step 3: Zhang-Suen Binary Thinning & Stair Cleanup
// ---------------------------------------------------------------------------

#[inline]
fn get_px(buf: &[bool], w: usize, h: usize, x: isize, y: isize) -> u8 {
    if x < 0 || y < 0 || x >= w as isize || y >= h as isize {
        0
    } else {
        u8::from(buf[y as usize * w + x as usize])
    }
}

fn zhang_suen_neighbors(buf: &[bool], w: usize, h: usize, x: usize, y: usize) -> [u8; 8] {
    let ix = x as isize;
    let iy = y as isize;
    [
        get_px(buf, w, h, ix, iy - 1),     // p2: N
        get_px(buf, w, h, ix + 1, iy - 1), // p3: NE
        get_px(buf, w, h, ix + 1, iy),     // p4: E
        get_px(buf, w, h, ix + 1, iy + 1), // p5: SE
        get_px(buf, w, h, ix, iy + 1),     // p6: S
        get_px(buf, w, h, ix - 1, iy + 1), // p7: SW
        get_px(buf, w, h, ix - 1, iy),     // p8: W
        get_px(buf, w, h, ix - 1, iy - 1), // p9: NW
    ]
}

fn transition_count(n: &[u8; 8]) -> u8 {
    let mut count = 0u8;
    for i in 0..8 {
        if n[i] == 0 && n[(i + 1) & 7] == 1 {
            count += 1;
        }
    }
    count
}

fn zhang_suen_thin(mask: &[bool], w: usize, h: usize) -> Result<Vec<bool>, VectorizeError> {
    const MAX_THIN_VISITS: usize = 128_000_000;

    let mut skel = mask.to_vec();
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            if skel[row + x] {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    if min_x > max_x || min_y > max_y {
        return Ok(skel);
    }

    let visit_count = (max_x - min_x + 1)
        .saturating_mul(max_y - min_y + 1)
        .saturating_mul(2);
    let max_iters = (MAX_THIN_VISITS / visit_count).min(w.max(h));
    let mut to_delete = Vec::new();

    for _ in 0..max_iters {
        let mut changed = false;

        // Sub-iteration 1.
        to_delete.clear();
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let idx = y * w + x;
                if !skel[idx] {
                    continue;
                }
                let n = zhang_suen_neighbors(&skel, w, h, x, y);
                let b: u8 = n.iter().sum();
                if !(2..=6).contains(&b) {
                    continue;
                }
                if transition_count(&n) != 1 {
                    continue;
                }
                // p2 * p4 * p6 == 0 && p4 * p6 * p8 == 0
                if (n[0] & n[2] & n[4]) == 0 && (n[2] & n[4] & n[6]) == 0 {
                    to_delete.push(idx);
                }
            }
        }
        if !to_delete.is_empty() {
            changed = true;
            for &idx in &to_delete {
                skel[idx] = false;
            }
        }

        // Sub-iteration 2.
        to_delete.clear();
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let idx = y * w + x;
                if !skel[idx] {
                    continue;
                }
                let n = zhang_suen_neighbors(&skel, w, h, x, y);
                let b: u8 = n.iter().sum();
                if !(2..=6).contains(&b) {
                    continue;
                }
                if transition_count(&n) != 1 {
                    continue;
                }
                // p2 * p4 * p8 == 0 && p2 * p6 * p8 == 0
                if (n[0] & n[2] & n[6]) == 0 && (n[0] & n[4] & n[6]) == 0 {
                    to_delete.push(idx);
                }
            }
        }
        if !to_delete.is_empty() {
            changed = true;
            for &idx in &to_delete {
                skel[idx] = false;
            }
        }

        if !changed {
            return Ok(skel);
        }
    }

    Err(VectorizeError::ThinningBudgetExceeded)
}

/// Removes redundant L-corner stair pixels sequentially without breaking 8-connectivity.
fn cleanup_stair_pixels(skel: &mut [bool], w: usize, h: usize) {
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            if !skel[idx] {
                continue;
            }
            let n = zhang_suen_neighbors(skel, w, h, x, y);
            let b: u8 = n.iter().sum();
            if b != 3 {
                continue;
            }
            // Must have an orthogonal 4-neighbor pair: (N&E), (E&S), (S&W), or (W&N).
            let has_ortho = (n[0] & n[2]) != 0
                || (n[2] & n[4]) != 0
                || (n[4] & n[6]) != 0
                || (n[6] & n[0]) != 0;
            if !has_ortho {
                continue;
            }
            // Only remove if all foreground 8-neighbors remain in a single 8-connected component.
            if neighbor_8_components(&n) == 1 {
                skel[idx] = false;
            }
        }
    }
}

fn neighbor_8_components(n: &[u8; 8]) -> u8 {
    // Ring positions 0..8 correspond to N, NE, E, SE, S, SW, W, NW.
    // In a 3x3 ring around center, two ring positions are 8-adjacent if:
    // - they are adjacent in the ring (diff == 1 mod 8), OR
    // - they are adjacent 4-neighbors (N=0 & E=2, E=2 & S=4, S=4 & W=6, W=6 & N=0).
    let mut visited = [false; 8];
    let mut components = 0u8;
    for start in 0..8 {
        if n[start] == 0 || visited[start] {
            continue;
        }
        components += 1;
        let mut stack = [0usize; 8];
        let mut sp = 0usize;
        stack[sp] = start;
        sp += 1;
        visited[start] = true;
        while sp > 0 {
            sp -= 1;
            let cur = stack[sp];
            let prev = (cur + 7) & 7;
            let next = (cur + 1) & 7;
            for cand in [prev, next] {
                if n[cand] != 0 && !visited[cand] {
                    visited[cand] = true;
                    stack[sp] = cand;
                    sp += 1;
                }
            }
            if (cur & 1) == 0 {
                let ortho_prev = (cur + 6) & 7;
                let ortho_next = (cur + 2) & 7;
                for cand in [ortho_prev, ortho_next] {
                    if n[cand] != 0 && !visited[cand] {
                        visited[cand] = true;
                        stack[sp] = cand;
                        sp += 1;
                    }
                }
            }
        }
    }
    components
}

// ---------------------------------------------------------------------------
// Step 4: Junction-Aware Chain Tracing + Tangent-Continuity Merging
// ---------------------------------------------------------------------------

struct TracedChain {
    pixels: Vec<(u32, u32)>,
    is_closed: bool,
    start_was_junction: bool,
    end_was_junction: bool,
}

const NEIGHBOR_OFFSETS: [(isize, isize); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];

fn trace_and_merge_chains(skel: &[bool], w: usize, h: usize) -> (Vec<TracedChain>, usize) {
    let mut neighbors: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            if !skel[idx] {
                continue;
            }
            let mut nbrs = Vec::with_capacity(4);
            for (dx, dy) in NEIGHBOR_OFFSETS {
                let nx = x as isize + dx;
                let ny = y as isize + dy;
                if nx >= 0 && ny >= 0 && nx < w as isize && ny < h as isize {
                    let nidx = ny as usize * w + nx as usize;
                    if skel[nidx] {
                        nbrs.push(nidx);
                    }
                }
            }
            nbrs.sort_unstable();
            neighbors.insert(idx, nbrs);
        }
    }

    let deg = |idx: usize| -> usize { neighbors.get(&idx).map_or(0, Vec::len) };
    let to_xy = |idx: usize| -> (u32, u32) { ((idx % w) as u32, (idx / w) as u32) };

    let mut visited_edges: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut chains: Vec<TracedChain> = Vec::new();

    // 1. Trace maximal chains starting from non-regular nodes (deg != 2).
    for (&u, nbrs) in &neighbors {
        if deg(u) == 2 {
            continue;
        }
        for &v in nbrs {
            let edge = (u.min(v), u.max(v));
            if visited_edges.contains(&edge) {
                continue;
            }
            visited_edges.insert(edge);
            let mut pts = vec![to_xy(u), to_xy(v)];
            let mut prev = u;
            let mut curr = v;
            while deg(curr) == 2 {
                let curr_nbrs = &neighbors[&curr];
                let next = if curr_nbrs[0] == prev {
                    curr_nbrs[1]
                } else {
                    curr_nbrs[0]
                };
                let e = (curr.min(next), curr.max(next));
                if !visited_edges.insert(e) {
                    break;
                }
                pts.push(to_xy(next));
                prev = curr;
                curr = next;
                if curr == u {
                    break;
                }
            }
            let is_closed = curr == u && pts.len() >= 3;
            chains.push(TracedChain {
                pixels: pts,
                is_closed,
                start_was_junction: deg(u) >= 3,
                end_was_junction: deg(curr) >= 3,
            });
        }
    }

    // 2. Trace isolated closed loops (all pixels deg == 2).
    for (&u, nbrs) in &neighbors {
        if deg(u) != 2 {
            continue;
        }
        for &v in nbrs {
            let edge = (u.min(v), u.max(v));
            if visited_edges.contains(&edge) {
                continue;
            }
            visited_edges.insert(edge);
            let mut pts = vec![to_xy(u), to_xy(v)];
            let mut prev = u;
            let mut curr = v;
            while deg(curr) == 2 {
                let curr_nbrs = &neighbors[&curr];
                let next = if curr_nbrs[0] == prev {
                    curr_nbrs[1]
                } else {
                    curr_nbrs[0]
                };
                let e = (curr.min(next), curr.max(next));
                if !visited_edges.insert(e) {
                    if next == u {
                        pts.push(to_xy(u));
                    }
                    break;
                }
                pts.push(to_xy(next));
                prev = curr;
                curr = next;
                if curr == u {
                    break;
                }
            }
            chains.push(TracedChain {
                pixels: pts,
                is_closed: true,
                start_was_junction: false,
                end_was_junction: false,
            });
        }
    }

    // 3. Tangent-continuity merging at deg >= 3 junctions.
    let mut junction_nodes: Vec<(u32, u32)> = neighbors
        .iter()
        .filter_map(|(&idx, nbrs)| (nbrs.len() >= 3).then_some(to_xy(idx)))
        .collect();
    junction_nodes.sort_unstable();

    let mut merged_junctions = 0usize;
    let mut active = vec![true; chains.len()];

    for j_xy in junction_nodes {
        loop {
            let mut ends: Vec<(usize, bool, [f32; 2])> = Vec::new();
            for (ci, ch) in chains.iter().enumerate() {
                if !active[ci] || ch.is_closed || ch.pixels.len() < 2 {
                    continue;
                }
                if ch.pixels[0] == j_xy {
                    if let Some(t) = endpoint_tangent(&ch.pixels, true) {
                        ends.push((ci, true, t));
                    }
                }
                if ch.pixels[ch.pixels.len() - 1] == j_xy {
                    if let Some(t) = endpoint_tangent(&ch.pixels, false) {
                        ends.push((ci, false, t));
                    }
                }
            }

            let mut best_pair: Option<(usize, usize, f32)> = None;
            for i in 0..ends.len() {
                for k in (i + 1)..ends.len() {
                    if ends[i].0 == ends[k].0 {
                        continue;
                    }
                    let dot = ends[i].2[0] * ends[k].2[0] + ends[i].2[1] * ends[k].2[1];
                    if dot <= -0.60 && best_pair.is_none_or(|(_, _, bd)| dot < bd) {
                        best_pair = Some((i, k, dot));
                    }
                }
            }

            let Some((i, k, _)) = best_pair else {
                break;
            };
            let (c1, s1, _) = ends[i];
            let (c2, s2, _) = ends[k];
            merge_two_chains(&mut chains, &mut active, c1, s1, c2, s2);
            merged_junctions += 1;
        }
    }

    // 4. Bridge adjacent junction endpoints left when Zhang-Suen splits a 4-way
    //    crossing into two 3-way junctions connected by a short bridge.
    //    Use a deterministic 8px spatial hash grid so each endpoint only checks
    //    its 3×3 neighborhood, avoiding cubic rescanning on dense lineart.
    struct JunctionEnd {
        chain_idx: usize,
        is_start: bool,
        pos: (u32, u32),
        tangent: [f32; 2],
    }

    let mut j_ends: Vec<JunctionEnd> = Vec::new();
    for (ci, ch) in chains.iter().enumerate() {
        if !active[ci] || ch.is_closed || ch.pixels.len() < 2 {
            continue;
        }
        if ch.start_was_junction {
            if let Some(tangent) = endpoint_tangent(&ch.pixels, true) {
                j_ends.push(JunctionEnd {
                    chain_idx: ci,
                    is_start: true,
                    pos: ch.pixels[0],
                    tangent,
                });
            }
        }
        if ch.end_was_junction {
            if let Some(tangent) = endpoint_tangent(&ch.pixels, false) {
                j_ends.push(JunctionEnd {
                    chain_idx: ci,
                    is_start: false,
                    pos: ch.pixels[ch.pixels.len() - 1],
                    tangent,
                });
            }
        }
    }

    const BRIDGE_CELL: i32 = 8;
    let mut end_grid: BTreeMap<(i32, i32), Vec<usize>> = BTreeMap::new();
    for (idx, je) in j_ends.iter().enumerate() {
        let cell = (je.pos.0 as i32 / BRIDGE_CELL, je.pos.1 as i32 / BRIDGE_CELL);
        end_grid.entry(cell).or_default().push(idx);
    }

    let mut candidates: Vec<(f32, usize, usize)> = Vec::new();
    for (i, ei) in j_ends.iter().enumerate() {
        let cx = ei.pos.0 as i32 / BRIDGE_CELL;
        let cy = ei.pos.1 as i32 / BRIDGE_CELL;
        for ny in (cy - 1)..=(cy + 1) {
            for nx in (cx - 1)..=(cx + 1) {
                let Some(bucket) = end_grid.get(&(nx, ny)) else {
                    continue;
                };
                for &k in bucket {
                    if k <= i {
                        continue;
                    }
                    let ek = &j_ends[k];
                    if ei.chain_idx == ek.chain_idx {
                        continue;
                    }
                    let dx = ek.pos.0 as f32 - ei.pos.0 as f32;
                    let dy = ek.pos.1 as f32 - ei.pos.1 as f32;
                    let dist = dx.hypot(dy);
                    if dist > 8.0 {
                        continue;
                    }
                    let dot = ei.tangent[0] * ek.tangent[0] + ei.tangent[1] * ek.tangent[1];
                    if dist > 2.5 {
                        if dot > -0.75 || dist <= 1e-6 {
                            continue;
                        }
                        let dir_x = dx / dist;
                        let dir_y = dy / dist;
                        let align = dir_x * (-ei.tangent[0]) + dir_y * (-ei.tangent[1]);
                        if align < 0.70 {
                            continue;
                        }
                    }
                    if dot <= -0.60 {
                        candidates.push((dot, i, k));
                    }
                }
            }
        }
    }

    candidates.sort_by(|a, b| {
        a.0.total_cmp(&b.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });

    // Track current (chain_idx, is_start) mapping for every original endpoint as chains merge
    // in O(1) time per merge using a per-chain [start_end_idx, end_end_idx] table.
    let mut end_owner: Vec<(usize, bool)> = j_ends
        .iter()
        .map(|je| (je.chain_idx, je.is_start))
        .collect();
    let mut chain_ends: Vec<[Option<usize>; 2]> = vec![[None, None]; chains.len()];
    for (idx, je) in j_ends.iter().enumerate() {
        chain_ends[je.chain_idx][usize::from(!je.is_start)] = Some(idx);
    }
    let mut end_consumed = vec![false; j_ends.len()];

    for &(_, i, k) in &candidates {
        if end_consumed[i] || end_consumed[k] {
            continue;
        }
        let (c1, s1) = end_owner[i];
        let (c2, s2) = end_owner[k];
        if c1 == c2 || !active[c1] || !active[c2] {
            continue;
        }
        merge_two_chains(&mut chains, &mut active, c1, s1, c2, s2);
        end_consumed[i] = true;
        end_consumed[k] = true;

        // `merge_two_chains` absorbs `c2` into `c1`:
        // - Surviving other end of `c1` (if any) becomes the new `start` of `c1`.
        // - Surviving other end of `c2` (if any) becomes the new `end` of `c1`.
        let c1_other = chain_ends[c1][usize::from(s1)];
        let c2_other = chain_ends[c2][usize::from(s2)];
        chain_ends[c2] = [None, None];
        chain_ends[c1] = [c1_other, c2_other];
        if let Some(other_idx) = c1_other {
            if !end_consumed[other_idx] {
                end_owner[other_idx] = (c1, true);
            }
        }
        if let Some(other_idx) = c2_other {
            if !end_consumed[other_idx] {
                end_owner[other_idx] = (c1, false);
            }
        }
        merged_junctions += 1;
    }

    let out = chains
        .into_iter()
        .enumerate()
        .filter_map(|(i, ch)| active[i].then_some(ch))
        .collect();
    (out, merged_junctions)
}

fn endpoint_tangent(pixels: &[(u32, u32)], is_start: bool) -> Option<[f32; 2]> {
    let n = pixels.len();
    if n < 2 {
        return None;
    }
    let span = (n - 1).min(5);
    let (p0, pk) = if is_start {
        (pixels[0], pixels[span])
    } else {
        (pixels[n - 1], pixels[n - 1 - span])
    };
    let dx = pk.0 as f32 - p0.0 as f32;
    let dy = pk.1 as f32 - p0.1 as f32;
    let len = dx.hypot(dy);
    if len <= 1e-6 {
        None
    } else {
        Some([dx / len, dy / len])
    }
}

fn merge_two_chains(
    chains: &mut [TracedChain],
    active: &mut [bool],
    c1: usize,
    s1: bool,
    c2: usize,
    s2: bool,
) {
    // Orient c1 so its merged end is at the back, and c2 so its merged end is at the front.
    let mut head = chains[c1].pixels.clone();
    let mut head_start_j = chains[c1].start_was_junction;
    if s1 {
        head.reverse();
        head_start_j = chains[c1].end_was_junction;
    }

    let mut tail = chains[c2].pixels.clone();
    let mut tail_end_j = chains[c2].end_was_junction;
    if !s2 {
        tail.reverse();
        tail_end_j = chains[c2].start_was_junction;
    }

    if head.last() == tail.first() {
        head.extend_from_slice(&tail[1..]);
    } else {
        head.extend_from_slice(&tail);
    }

    chains[c1].pixels = head;
    chains[c1].start_was_junction = head_start_j;
    chains[c1].end_was_junction = tail_end_j;
    active[c2] = false;
}

// ---------------------------------------------------------------------------
// Step 5: Polyline Simplification, Corner Marking & Width-to-Pressure Fitting
// ---------------------------------------------------------------------------

fn chain_arc_length(pixels: &[(u32, u32)]) -> f32 {
    let mut len = 0.0_f32;
    for w in pixels.windows(2) {
        let dx = w[1].0 as f32 - w[0].0 as f32;
        let dy = w[1].1 as f32 - w[0].1 as f32;
        len += dx.hypot(dy);
    }
    len
}

fn smooth_3tap(values: &[f32], is_closed: bool) -> Vec<f32> {
    let n = values.len();
    if n <= 1 {
        return values.to_vec();
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        if is_closed {
            let prev = values[(i + n - 1) % n];
            let next = values[(i + 1) % n];
            out.push((prev + values[i] + next) / 3.0);
        } else if i == 0 {
            out.push((values[0] + values[1]) * 0.5);
        } else if i == n - 1 {
            out.push((values[n - 2] + values[n - 1]) * 0.5);
        } else {
            out.push((values[i - 1] + values[i] + values[i + 1]) / 3.0);
        }
    }
    out
}

fn simplify_indices_rdp(points: &[[f32; 2]], diams: &[f32], epsilon: f32) -> Vec<usize> {
    let n = points.len();
    if n <= 2 || epsilon <= 0.0 {
        return (0..n).collect();
    }
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    rdp_indices_recurse(points, diams, 0, n - 1, epsilon, &mut keep);
    keep.iter()
        .enumerate()
        .filter_map(|(i, &k)| k.then_some(i))
        .collect()
}

fn rdp_indices_recurse(
    points: &[[f32; 2]],
    diams: &[f32],
    start: usize,
    end: usize,
    epsilon: f32,
    keep: &mut [bool],
) {
    if end <= start + 1 {
        return;
    }
    let a = points[start];
    let b = points[end];
    let da = diams[start];
    let db = diams[end];
    let span = (end - start) as f32;
    let mut max_err = 0.0_f32;
    let mut max_idx = start;
    for i in (start + 1)..end {
        let geom_d = point_segment_distance_2d(points[i], a, b);
        let t = (i - start) as f32 / span;
        let interp_diam = da + (db - da) * t;
        let diam_d = (diams[i] - interp_diam).abs() * 0.5;
        let err = geom_d.max(diam_d);
        if err > max_err {
            max_err = err;
            max_idx = i;
        }
    }
    if max_err > epsilon {
        keep[max_idx] = true;
        rdp_indices_recurse(points, diams, start, max_idx, epsilon, keep);
        rdp_indices_recurse(points, diams, max_idx, end, epsilon, keep);
    }
}

fn point_segment_distance_2d(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len_sq = dx * dx + dy * dy;
    if len_sq <= 1e-8 {
        return (p[0] - a[0]).hypot(p[1] - a[1]);
    }
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len_sq).clamp(0.0, 1.0);
    let proj_x = a[0] + t * dx;
    let proj_y = a[1] + t * dy;
    (p[0] - proj_x).hypot(p[1] - proj_y)
}

fn interior_angle_deg(prev: [f32; 2], curr: [f32; 2], next: [f32; 2]) -> f32 {
    let v1x = prev[0] - curr[0];
    let v1y = prev[1] - curr[1];
    let v2x = next[0] - curr[0];
    let v2y = next[1] - curr[1];
    let l1 = v1x.hypot(v1y);
    let l2 = v2x.hypot(v2y);
    if l1 <= 1e-6 || l2 <= 1e-6 {
        return 180.0;
    }
    let cos_theta = ((v1x * v2x + v1y * v2y) / (l1 * l2)).clamp(-1.0, 1.0);
    cos_theta.acos().to_degrees()
}
