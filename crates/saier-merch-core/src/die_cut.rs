//! Automatic alpha-silhouette die-cut contour extraction and deterministic ear-clipping triangulation.
//!
//! Mirrors `packages/print/src/printDieCut.ts` in `f64` for cross-platform parity.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::template::{
    effective_cut_policy, js_round, points_to_svg_path, print_template_total_height_mm,
    print_template_total_width_mm, PrintTemplateSpec,
};

/// Shared mechanical dimensions (model space) keeping the standee plug tab and acrylic base slot aligned.
pub const STANDEE_SOCKET_TOP_Y: f64 = -0.866;
pub const STANDEE_SOCKET_FLOOR_Y: f64 = -0.905;
pub const STANDEE_PLUG_TARGET_BOTTOM_Y: f64 = -0.903;
pub const STANDEE_SOCKET_HALF_W: f64 = 0.27;
pub const STANDEE_PLUG_HALF_W: f64 = 0.245;
pub const STANDEE_TAB_MAX_CENTER_X: f64 = 0.18;

const ART_HALF_W: f64 = 0.56;
const ART_HALF_H: f64 = 0.85;
const ART_CENTER_Y: f64 = 0.055;

const STANDEE_TAB_MIN_NORM_X: f64 = 0.5 - STANDEE_TAB_MAX_CENTER_X / (ART_HALF_W * 2.0);
const STANDEE_TAB_MAX_NORM_X: f64 = 0.5 + STANDEE_TAB_MAX_CENTER_X / (ART_HALF_W * 2.0);
const STANDEE_PLUG_BOTTOM_NORM_Y: f64 =
    0.5 + (ART_CENTER_Y - STANDEE_PLUG_TARGET_BOTTOM_Y) / (ART_HALF_H * 2.0);
const STANDEE_PLUG_HALF_W_NORM: f64 = STANDEE_PLUG_HALF_W / (ART_HALF_W * 2.0);

const INF: f64 = 1e20;

/// Target coordinate convention for [`print_template_die_cut_options`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DieCutTarget {
    #[default]
    Model,
    Sheet,
}

/// Top punch-hole boss specification in normalized top-left artwork coordinates.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DieCutPunchHole {
    pub cx_norm: f64,
    pub cy_norm: f64,
    pub radius_norm: f64,
}

/// Optional 2D slot bounds in normalized sheet coordinates.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetTabSpec {
    pub width_norm: f64,
    pub bottom_norm: f64,
}

/// Configuration options for automatic alpha-silhouette die-cut contour extraction.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DieCutContourOptions {
    pub margin_ratio: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub margin_ratio_x: Option<f64>,
    pub alpha_threshold: u8,
    pub grid_size: usize,
    pub smooth_iterations: usize,
    pub max_points: usize,
    pub include_standee_tab: bool,
    pub sheet_tab: Option<SheetTabSpec>,
    pub tab_width_ratio: f64,
    pub punch_hole: Option<DieCutPunchHole>,
}

impl Default for DieCutContourOptions {
    fn default() -> Self {
        Self {
            margin_ratio: 0.055,
            margin_ratio_x: None,
            alpha_threshold: 38,
            grid_size: 128,
            smooth_iterations: 6,
            max_points: 160,
            include_standee_tab: false,
            sheet_tab: None,
            tab_width_ratio: 0.36,
            punch_hole: None,
        }
    }
}

/// Extracted single-loop die-cut contour in normalized top-left image space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DieCutContourResult {
    pub points_norm: Vec<[f64; 2]>,
    pub tab_center_x_norm: f64,
    pub bounds_norm: [f64; 4],
    pub has_tab: bool,
}

/// Resolve the shared acrylic die-cut options for a template and target mode.
#[must_use]
pub fn print_template_die_cut_options(
    tpl: &PrintTemplateSpec,
    target: DieCutTarget,
) -> DieCutContourOptions {
    let total_h = print_template_total_height_mm(tpl).max(1.0);
    let total_w = print_template_total_width_mm(tpl).max(1.0);
    let policy = effective_cut_policy(tpl);
    let (margin_ratio, margin_ratio_x) = if let Some(mm) = policy.margin_mm {
        (
            (mm / total_h).clamp(0.0005, 0.22),
            Some((mm / total_w).clamp(0.0005, 0.22)),
        )
    } else {
        let bleed_for_margin = if tpl.bleed_mm == 0.0 {
            3.5
        } else {
            tpl.bleed_mm
        };
        ((bleed_for_margin / total_h).clamp(0.02, 0.12), None)
    };
    let punch_hole = tpl.punch_hole_mm.map(|hole| DieCutPunchHole {
        cx_norm: 0.5,
        cy_norm: (tpl.bleed_mm + hole.offset_top_mm) / total_h,
        radius_norm: hole.diameter_mm.max(3.0) / total_w.min(total_h),
    });
    let sheet_tab = if target == DieCutTarget::Sheet {
        tpl.standee_slot_mm.map(|slot| SheetTabSpec {
            width_norm: slot.width_mm / total_w,
            bottom_norm: 1.0 - tpl.bleed_mm / total_h,
        })
    } else {
        None
    };
    let tab_width_ratio = tpl
        .standee_slot_mm
        .map_or(0.36, |slot| (slot.width_mm / total_w).clamp(0.18, 0.55));
    DieCutContourOptions {
        margin_ratio,
        margin_ratio_x,
        grid_size: 128,
        include_standee_tab: tpl.standee_slot_mm.is_some(),
        sheet_tab,
        tab_width_ratio,
        punch_hole,
        ..DieCutContourOptions::default()
    }
}

#[inline]
fn clamp_or_min(v: f64, min: f64, max: f64) -> f64 {
    if !v.is_finite() {
        min
    } else {
        v.clamp(min, max)
    }
}

/// Conservatively max-pool source RGBA alpha into a square coverage grid.
#[must_use]
pub fn downsample_alpha_coverage(
    rgba: &[u8],
    width: usize,
    height: usize,
    grid_size: usize,
    contain: bool,
) -> Vec<u8> {
    let g = grid_size.max(8);
    let mut out = vec![0u8; g * g];
    let Some(needed) = width.checked_mul(height).and_then(|n| n.checked_mul(4)) else {
        return out;
    };
    if width == 0 || height == 0 || rgba.len() < needed {
        return out;
    }

    let w_f = width as f64;
    let h_f = height as f64;
    let g_f = g as f64;
    let span = if contain { w_f.max(h_f) } else { w_f.min(h_f) };
    let ox = (span - w_f) * 0.5;
    let oy = (span - h_f) * 0.5;

    for gy in 0..g {
        let fy0 = (gy as f64 / g_f) * span - oy;
        let fy1 = ((gy + 1) as f64 / g_f) * span - oy;
        if fy1 <= 0.0 || fy0 >= h_f {
            continue;
        }
        let sy0 = fy0.floor().max(0.0) as usize;
        let sy1 = height.min((fy1.ceil() as usize).max(sy0 + 1));
        for gx in 0..g {
            let fx0 = (gx as f64 / g_f) * span - ox;
            let fx1 = ((gx + 1) as f64 / g_f) * span - ox;
            if fx1 <= 0.0 || fx0 >= w_f {
                continue;
            }
            let sx0 = fx0.floor().max(0.0) as usize;
            let sx1 = width.min((fx1.ceil() as usize).max(sx0 + 1));
            let mut max_a = 0u8;
            'cell: for sy in sy0..sy1 {
                let row = sy * width;
                for sx in sx0..sx1 {
                    let a = rgba[(row + sx) * 4 + 3];
                    if a > max_a {
                        max_a = a;
                        if max_a == 255 {
                            break 'cell;
                        }
                    }
                }
            }
            out[gy * g + gx] = max_a;
        }
    }
    out
}

fn edt_1d(f: &[f64], n: usize, out: &mut [f64], v: &mut [usize], z: &mut [f64]) {
    let mut k = 0usize;
    v[0] = 0;
    z[0] = -INF;
    z[1] = INF;
    for q in 1..n {
        let qf = q as f64;
        let mut s;
        loop {
            let r = v[k];
            let rf = r as f64;
            s = ((f[q] + qf * qf) - (f[r] + rf * rf)) / (2.0 * qf - 2.0 * rf);
            if s <= z[k] && k > 0 {
                k -= 1;
            } else {
                break;
            }
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = INF;
    }
    k = 0;
    for (q, out_q) in out.iter_mut().enumerate().take(n) {
        let qf = q as f64;
        while z[k + 1] < qf {
            k += 1;
        }
        let d = qf - v[k] as f64;
        *out_q = d * d + f[v[k]];
    }
}

fn edt_1d_weighted(f: &[f64], n: usize, w2: f64, out: &mut [f64], v: &mut [usize], z: &mut [f64]) {
    let mut k = 0usize;
    v[0] = 0;
    z[0] = -INF;
    z[1] = INF;
    for q in 1..n {
        let qf = q as f64;
        let mut s;
        loop {
            let r = v[k];
            let rf = r as f64;
            s = ((f[q] + w2 * qf * qf) - (f[r] + w2 * rf * rf)) / (2.0 * w2 * (qf - rf));
            if s <= z[k] && k > 0 {
                k -= 1;
            } else {
                break;
            }
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = INF;
    }
    k = 0;
    for (q, out_q) in out.iter_mut().enumerate().take(n) {
        let qf = q as f64;
        while z[k + 1] < qf {
            k += 1;
        }
        let d = qf - v[k] as f64;
        *out_q = w2 * d * d + f[v[k]];
    }
}

fn compute_weighted_distance_field(
    solid: &[u8],
    w: usize,
    h: usize,
    margin_cells_x: f64,
    margin_cells_y: f64,
) -> Vec<f64> {
    let w2_x = 1.0 / (margin_cells_x * margin_cells_x).max(1e-6);
    let w2_y = 1.0 / (margin_cells_y * margin_cells_y).max(1e-6);
    let mut dist2 = vec![INF; w * h];
    let max_dim = w.max(h);
    let mut f = vec![0.0_f64; max_dim];
    let mut d = vec![0.0_f64; max_dim];
    let mut v = vec![0usize; max_dim];
    let mut z = vec![0.0_f64; max_dim + 1];

    for (dst, &s) in dist2.iter_mut().zip(solid.iter()) {
        *dst = if s != 0 { 0.0 } else { INF };
    }

    for y in 0..h {
        let row = y * w;
        f[..w].copy_from_slice(&dist2[row..row + w]);
        edt_1d_weighted(&f, w, w2_x, &mut d, &mut v, &mut z);
        dist2[row..row + w].copy_from_slice(&d[..w]);
    }

    for x in 0..w {
        for y in 0..h {
            f[y] = dist2[y * w + x];
        }
        edt_1d_weighted(&f, h, w2_y, &mut d, &mut v, &mut z);
        for y in 0..h {
            dist2[y * w + x] = d[y];
        }
    }

    dist2
}

fn compute_squared_distance_field(solid: &[u8], w: usize, h: usize) -> Vec<f64> {
    let mut dist2 = vec![INF; w * h];
    let max_dim = w.max(h);
    let mut f = vec![0.0_f64; max_dim];
    let mut d = vec![0.0_f64; max_dim];
    let mut v = vec![0usize; max_dim];
    let mut z = vec![0.0_f64; max_dim + 1];

    for (dst, &s) in dist2.iter_mut().zip(solid.iter()) {
        *dst = if s != 0 { 0.0 } else { INF };
    }

    for y in 0..h {
        let row = y * w;
        f[..w].copy_from_slice(&dist2[row..row + w]);
        edt_1d(&f, w, &mut d, &mut v, &mut z);
        dist2[row..row + w].copy_from_slice(&d[..w]);
    }

    for x in 0..w {
        for y in 0..h {
            f[y] = dist2[y * w + x];
        }
        edt_1d(&f, h, &mut d, &mut v, &mut z);
        for y in 0..h {
            dist2[y * w + x] = d[y];
        }
    }

    dist2
}

fn draw_disk(solid: &mut [u8], w: usize, h: usize, cx: f64, cy: f64, r: f64) {
    let r2 = r * r;
    let x0 = (cx - r).floor().max(1.0) as usize;
    let x1 = ((cx + r).ceil().max(1.0) as usize).min(w.saturating_sub(2));
    let y0 = (cy - r).floor().max(1.0) as usize;
    let y1 = ((cy + r).ceil().max(1.0) as usize).min(h.saturating_sub(2));
    if x0 > x1 || y0 > y1 {
        return;
    }
    for y in y0..=y1 {
        let dy = y as f64 - cy;
        for x in x0..=x1 {
            let dx = x as f64 - cx;
            if dx * dx + dy * dy <= r2 {
                solid[y * w + x] = 1;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_bridge_line(
    solid: &mut [u8],
    w: usize,
    h: usize,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    radius: f64,
) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let steps = (dx.hypot(dy) * 1.5).ceil().max(1.0) as usize;
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        draw_disk(solid, w, h, x0 + dx * t, y0 + dy * t, radius);
    }
}

fn bridge_disconnected_islands(
    solid: &mut [u8],
    w: usize,
    h: usize,
    margin_cells: f64,
) -> Vec<usize> {
    let dist2 = compute_squared_distance_field(solid, w, h);
    let threshold2 = margin_cells * margin_cells;
    let mut dilated = vec![0u8; w * h];
    for (dst, &d2) in dilated.iter_mut().zip(dist2.iter()) {
        if d2 <= threshold2 {
            *dst = 1;
        }
    }

    let mut labels = vec![-1i32; w * h];
    let mut queue = vec![0usize; w * h];
    let mut comp_solid_counts: Vec<usize> = Vec::new();
    let mut comp_boundaries: Vec<Vec<[usize; 2]>> = Vec::new();

    let mut next_label = 0i32;
    for y in 0..h {
        for x in 0..w {
            let start_idx = y * w + x;
            if dilated[start_idx] == 0 || labels[start_idx] != -1 {
                continue;
            }
            let label = next_label;
            next_label += 1;
            let mut head = 0usize;
            let mut tail = 0usize;
            queue[tail] = start_idx;
            tail += 1;
            labels[start_idx] = label;
            let mut solid_count = 0usize;
            let mut boundary = Vec::new();

            while head < tail {
                let idx = queue[head];
                head += 1;
                let cx = idx % w;
                let cy = idx / w;
                if solid[idx] != 0 {
                    solid_count += 1;
                    let is_boundary = cx == 0
                        || cx == w - 1
                        || cy == 0
                        || cy == h - 1
                        || solid[idx - 1] == 0
                        || solid[idx + 1] == 0
                        || solid[idx - w] == 0
                        || solid[idx + w] == 0;
                    if is_boundary {
                        boundary.push([cx, cy]);
                    }
                }
                if cx > 0 && dilated[idx - 1] != 0 && labels[idx - 1] == -1 {
                    labels[idx - 1] = label;
                    queue[tail] = idx - 1;
                    tail += 1;
                }
                if cx + 1 < w && dilated[idx + 1] != 0 && labels[idx + 1] == -1 {
                    labels[idx + 1] = label;
                    queue[tail] = idx + 1;
                    tail += 1;
                }
                if cy > 0 && dilated[idx - w] != 0 && labels[idx - w] == -1 {
                    labels[idx - w] = label;
                    queue[tail] = idx - w;
                    tail += 1;
                }
                if cy + 1 < h && dilated[idx + w] != 0 && labels[idx + w] == -1 {
                    labels[idx + w] = label;
                    queue[tail] = idx + w;
                    tail += 1;
                }
            }

            comp_solid_counts.push(solid_count);
            comp_boundaries.push(boundary);
        }
    }

    // Strictly greater ensures deterministic first-maximum tie-breaking (matching TS).
    let mut main_label = 0usize;
    let mut max_solid = 0usize;
    let mut found_any = false;
    for (i, &count) in comp_solid_counts.iter().enumerate() {
        if !found_any || count > max_solid {
            max_solid = count;
            main_label = i;
            found_any = true;
        }
    }

    // Snapshot main-component solid cells before bridge lines mutate `solid` inside the dilated halo.
    let mut main_cells = Vec::with_capacity(max_solid);
    let target = main_label as i32;
    for (i, (&s, &lbl)) in solid.iter().zip(labels.iter()).enumerate() {
        if s != 0 && lbl == target {
            main_cells.push(i);
        }
    }

    let main_boundary = comp_boundaries
        .get(main_label)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let main_stride = (main_boundary.len() / 260).max(1);

    for (i, &count) in comp_solid_counts.iter().enumerate() {
        if i == main_label || count < 12 {
            continue;
        }
        let other_boundary = &comp_boundaries[i];
        if other_boundary.is_empty() || main_boundary.is_empty() {
            continue;
        }
        let other_stride = (other_boundary.len() / 180).max(1);
        let mut best_d2 = INF;
        let mut best_a = main_boundary[0];
        let mut best_b = other_boundary[0];
        for pa in main_boundary.iter().step_by(main_stride) {
            for pb in other_boundary.iter().step_by(other_stride) {
                let dx = pa[0] as f64 - pb[0] as f64;
                let dy = pa[1] as f64 - pb[1] as f64;
                let dd = dx * dx + dy * dy;
                if dd < best_d2 {
                    best_d2 = dd;
                    best_a = *pa;
                    best_b = *pb;
                }
            }
        }
        draw_bridge_line(
            solid,
            w,
            h,
            best_a[0] as f64,
            best_a[1] as f64,
            best_b[0] as f64,
            best_b[1] as f64,
            1.1,
        );
    }

    main_cells
}

#[derive(Copy, Clone)]
struct EdgeSegment {
    a_key: usize,
    b_key: usize,
    ax: f64,
    ay: f64,
}

#[inline]
fn interpolate_iso(a: f64, b: f64) -> f64 {
    let denom = a - b;
    if denom.abs() < 1e-12 {
        0.5
    } else {
        clamp_or_min(a / denom, 0.001, 0.999)
    }
}

fn extract_marching_squares_loops(phi: &[f64], w: usize, h: usize) -> Vec<Vec<[f64; 2]>> {
    let edge_stride = w + 1;
    let h_key = |x: usize, y: usize| (y * edge_stride + x) * 2;
    let v_key = |x: usize, y: usize| (y * edge_stride + x) * 2 + 1;

    let mut segments: Vec<EdgeSegment> = Vec::new();
    let mut adj: HashMap<usize, Vec<usize>> = HashMap::new();

    let mut push_seg = |a_key: usize, ax: f64, ay: f64, b_key: usize| {
        let idx = segments.len();
        segments.push(EdgeSegment {
            a_key,
            b_key,
            ax,
            ay,
        });
        adj.entry(a_key).or_default().push(idx);
    };

    for y in 0..h - 1 {
        let row0 = y * w;
        let row1 = (y + 1) * w;
        let yf = y as f64;
        for x in 0..w - 1 {
            let xf = x as f64;
            let p0 = phi[row0 + x];
            let p1 = phi[row0 + x + 1];
            let p2 = phi[row1 + x + 1];
            let p3 = phi[row1 + x];

            let mask = (if p0 <= 0.0 { 1 } else { 0 })
                | (if p1 <= 0.0 { 2 } else { 0 })
                | (if p2 <= 0.0 { 4 } else { 0 })
                | (if p3 <= 0.0 { 8 } else { 0 });
            if mask == 0 || mask == 15 {
                continue;
            }

            let top_x = xf + interpolate_iso(p0, p1);
            let top_y = yf;
            let top_k = h_key(x, y);

            let right_x = xf + 1.0;
            let right_y = yf + interpolate_iso(p1, p2);
            let right_k = v_key(x + 1, y);

            let bot_x = xf + interpolate_iso(p3, p2);
            let bot_y = yf + 1.0;
            let bot_k = h_key(x, y + 1);

            let left_x = xf;
            let left_y = yf + interpolate_iso(p0, p3);
            let left_k = v_key(x, y);

            match mask {
                1 => push_seg(top_k, top_x, top_y, left_k),
                2 => push_seg(right_k, right_x, right_y, top_k),
                3 => push_seg(right_k, right_x, right_y, left_k),
                4 => push_seg(bot_k, bot_x, bot_y, right_k),
                5 => {
                    let avg = (p0 + p1 + p2 + p3) * 0.25;
                    if avg <= 0.0 {
                        push_seg(top_k, top_x, top_y, right_k);
                        push_seg(bot_k, bot_x, bot_y, left_k);
                    } else {
                        push_seg(top_k, top_x, top_y, left_k);
                        push_seg(bot_k, bot_x, bot_y, right_k);
                    }
                }
                6 => push_seg(bot_k, bot_x, bot_y, top_k),
                7 => push_seg(bot_k, bot_x, bot_y, left_k),
                8 => push_seg(left_k, left_x, left_y, bot_k),
                9 => push_seg(top_k, top_x, top_y, bot_k),
                10 => {
                    let avg = (p0 + p1 + p2 + p3) * 0.25;
                    if avg <= 0.0 {
                        push_seg(right_k, right_x, right_y, bot_k);
                        push_seg(left_k, left_x, left_y, top_k);
                    } else {
                        push_seg(right_k, right_x, right_y, top_k);
                        push_seg(left_k, left_x, left_y, bot_k);
                    }
                }
                11 => push_seg(right_k, right_x, right_y, bot_k),
                12 => push_seg(left_k, left_x, left_y, right_k),
                13 => push_seg(top_k, top_x, top_y, right_k),
                14 => push_seg(left_k, left_x, left_y, top_k),
                _ => {}
            }
        }
    }

    let mut used = vec![false; segments.len()];
    let mut loops = Vec::new();

    for i in 0..segments.len() {
        if used[i] {
            continue;
        }
        let mut loop_pts = Vec::new();
        let mut current = i;
        let start_key = segments[i].a_key;
        let mut guard = 0usize;
        while guard <= segments.len() {
            guard += 1;
            if used[current] {
                break;
            }
            used[current] = true;
            let seg = segments[current];
            loop_pts.push([seg.ax, seg.ay]);
            if seg.b_key == start_key {
                break;
            }
            let Some(next_list) = adj.get(&seg.b_key) else {
                break;
            };
            let Some(&next) = next_list.iter().find(|&&cand| !used[cand]) else {
                break;
            };
            current = next;
        }
        if loop_pts.len() >= 6 {
            loops.push(loop_pts);
        }
    }

    loops
}

fn signed_area_2d(points: &[[f64; 2]]) -> f64 {
    let n = points.len();
    let mut sum = 0.0;
    for i in 0..n {
        let [x0, y0] = points[i];
        let [x1, y1] = points[(i + 1) % n];
        sum += x0 * y1 - x1 * y0;
    }
    sum * 0.5
}

fn taubin_smooth_closed(points: &[[f64; 2]], iterations: usize) -> Vec<[f64; 2]> {
    let n = points.len();
    if n < 4 || iterations == 0 {
        return points.to_vec();
    }
    let mut cur = points.to_vec();
    let mut next = points.to_vec();

    let step = |cur: &[[f64; 2]], next: &mut [[f64; 2]], factor: f64| {
        for i in 0..n {
            let prev = cur[(i + n - 1) % n];
            let self_pt = cur[i];
            let succ = cur[(i + 1) % n];
            let avg_x = (prev[0] + succ[0]) * 0.5;
            let avg_y = (prev[1] + succ[1]) * 0.5;
            next[i][0] = self_pt[0] + factor * (avg_x - self_pt[0]);
            next[i][1] = self_pt[1] + factor * (avg_y - self_pt[1]);
        }
    };

    for _ in 0..iterations {
        step(&cur, &mut next, 0.45);
        std::mem::swap(&mut cur, &mut next);
        step(&cur, &mut next, -0.47);
        std::mem::swap(&mut cur, &mut next);
    }
    cur
}

fn resample_closed_loop(points: &[[f64; 2]], target_count: usize) -> Vec<[f64; 2]> {
    let n = points.len();
    if n <= 3 {
        return points.to_vec();
    }
    let count = target_count.min(n).max(8);
    let mut cum = vec![0.0_f64; n + 1];
    for i in 0..n {
        let a = points[i];
        let b = points[(i + 1) % n];
        cum[i + 1] = cum[i] + (b[0] - a[0]).hypot(b[1] - a[1]);
    }
    let total = cum[n];
    if total < 1e-6 {
        return points[..count.min(n)].to_vec();
    }

    let mut out = Vec::with_capacity(count);
    let mut seg = 0usize;
    for i in 0..count {
        let dist = (i as f64 / count as f64) * total;
        while seg < n - 1 && cum[seg + 1] < dist {
            seg += 1;
        }
        let d0 = cum[seg];
        let d1 = cum[seg + 1];
        let span = (d1 - d0).max(1e-9);
        let t = clamp_or_min((dist - d0) / span, 0.0, 1.0);
        let a = points[seg];
        let b = points[(seg + 1) % n];
        out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
    }
    out
}

fn simplify_closed_loop(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut deduped: Vec<[f64; 2]> = Vec::with_capacity(points.len());
    for &pt in points {
        let keep = match deduped.last() {
            Some(prev) => (pt[0] - prev[0]).hypot(pt[1] - prev[1]) > 1e-4,
            None => true,
        };
        if keep {
            deduped.push(pt);
        }
    }
    if deduped.len() > 1 {
        let first = deduped[0];
        let last = deduped[deduped.len() - 1];
        if (first[0] - last[0]).hypot(first[1] - last[1]) <= 1e-4 {
            deduped.pop();
        }
    }
    if deduped.len() <= 6 {
        return deduped;
    }

    let n = deduped.len();
    let mut result = Vec::with_capacity(n);
    for i in 0..n {
        let a = deduped[(i + n - 1) % n];
        let b = deduped[i];
        let c = deduped[(i + 1) % n];
        let abx = b[0] - a[0];
        let aby = b[1] - a[1];
        let bcx = c[0] - b[0];
        let bcy = c[1] - b[1];
        let cross = (abx * bcy - aby * bcx).abs();
        let scale = abx.hypot(aby) * bcx.hypot(bcy);
        if scale > 1e-9 && cross / scale < 1e-4 && n > 24 {
            continue;
        }
        result.push(b);
    }
    if result.len() >= 6 {
        result
    } else {
        deduped
    }
}

fn extract_contour_from_solid(
    solid: &mut [u8],
    w: usize,
    h: usize,
    pad: usize,
    grid_size: usize,
    solid_count: usize,
    options: &DieCutContourOptions,
) -> Option<DieCutContourResult> {
    let g_f = grid_size as f64;
    if solid_count < 8 || solid_count as f64 > 0.94 * g_f * g_f {
        return None;
    }

    let has_aniso = options.margin_ratio_x.is_some();
    let (margin_ratio, margin_ratio_x) = if let Some(rx) = options.margin_ratio_x {
        (
            clamp_or_min(options.margin_ratio, 0.0005, 0.22),
            Some(clamp_or_min(rx, 0.0005, 0.22)),
        )
    } else {
        (clamp_or_min(options.margin_ratio, 0.012, 0.14), None)
    };
    let smooth_iterations = options.smooth_iterations.min(20);
    let max_points = options.max_points.clamp(24, 320);
    let include_tab = options.include_standee_tab;
    let tab_bottom = options
        .sheet_tab
        .map_or(STANDEE_PLUG_BOTTOM_NORM_Y, |t| t.bottom_norm);
    // Occupied cell centers lie 0.5 cells inside the outer cell boundary, so explicit physical
    // margins add 0.5 cells to avoid cutting inside the artwork when `margin_mm` is sub-cell.
    let eff_margin_y = if has_aniso {
        (margin_ratio * g_f + 0.5).max(0.55)
    } else {
        (margin_ratio * g_f).max(1.5)
    };
    let eff_margin_x = margin_ratio_x.map_or(eff_margin_y, |rx| (rx * g_f + 0.5).max(0.55));
    let is_anisotropic = (eff_margin_x - eff_margin_y).abs() > 1e-4;
    let pad_f = pad as f64;

    let main_cells =
        bridge_disconnected_islands(solid, w, h, eff_margin_x.max(eff_margin_y).max(1.0));

    if let Some(hole) = options.punch_hole {
        let hx = pad_f + hole.cx_norm * g_f;
        let hy = pad_f + hole.cy_norm * g_f;
        let hr = (hole.radius_norm * g_f).max(eff_margin_y * 0.45);
        let mut best_d2 = INF;
        let mut best_x = pad_f + g_f * 0.5;
        let mut best_y = pad_f + g_f * 0.5;
        let stride = (main_cells.len() / 400).max(1);
        for &idx in main_cells.iter().step_by(stride) {
            let cx = (idx % w) as f64;
            let cy = (idx / w) as f64;
            let dd = (cx - hx).powi(2) + (cy - hy).powi(2);
            if dd < best_d2 {
                best_d2 = dd;
                best_x = cx;
                best_y = cy;
            }
        }
        draw_disk(solid, w, h, hx, hy, hr);
        draw_bridge_line(solid, w, h, hx, hy, best_x, best_y, (hr * 0.55).max(1.2));
    }

    let mut tab_center_x_norm = 0.5;
    if include_tab && !main_cells.is_empty() {
        let mut max_gy = 0usize;
        for &idx in &main_cells {
            let cy = idx / w;
            if cy > max_gy {
                max_gy = cy;
            }
        }
        let max_gy_f = max_gy as f64;
        let mut sum_x = 0.0;
        let mut count_bottom = 0usize;
        let mut nearest_x = pad_f + g_f * 0.5;
        for &idx in &main_cells {
            let cx = (idx % w) as f64;
            let cy = (idx / w) as f64;
            if cy >= max_gy_f - 4.0 {
                sum_x += cx;
                count_bottom += 1;
            }
        }
        if count_bottom > 0 {
            nearest_x = sum_x / count_bottom as f64;
        }
        tab_center_x_norm = if options.sheet_tab.is_some() {
            0.5
        } else {
            clamp_or_min(
                (nearest_x - pad_f) / g_f,
                STANDEE_TAB_MIN_NORM_X,
                STANDEE_TAB_MAX_NORM_X,
            )
        };

        let tab_center_grid_x = pad_f + tab_center_x_norm * g_f;
        let plug_target_bottom_grid = pad_f + tab_bottom * g_f;
        let plug_half_width = options
            .sheet_tab
            .map_or(STANDEE_PLUG_HALF_W_NORM, |t| t.width_norm * 0.5);
        let plug_half_w_grid = (plug_half_width * g_f - eff_margin_x).max(1.5);
        let plug_solid_bottom = (plug_target_bottom_grid - eff_margin_y).max(pad_f + g_f * 0.5);
        let neck_top_y = (max_gy_f - 2.0).max(pad_f);
        let plug_top_y = neck_top_y.min(pad_f + g_f - eff_margin_y);

        let x0 = (tab_center_grid_x - plug_half_w_grid).floor().max(1.0) as usize;
        let x1 = ((tab_center_grid_x + plug_half_w_grid).ceil().max(1.0) as usize).min(w - 2);
        let y0 = plug_top_y.floor().max(1.0) as usize;
        let y1 = (plug_solid_bottom.ceil().max(1.0) as usize)
            .min(h.saturating_sub(eff_margin_y.ceil() as usize + 2));

        let mut bridge_x = tab_center_grid_x;
        let mut bridge_d2 = INF;
        for &idx in &main_cells {
            let cx = (idx % w) as f64;
            let cy = (idx / w) as f64;
            if cy >= max_gy_f - 6.0 {
                let dd = (cx - tab_center_grid_x).powi(2) + (cy - max_gy_f).powi(2);
                if dd < bridge_d2 {
                    bridge_d2 = dd;
                    bridge_x = cx;
                }
            }
        }
        draw_bridge_line(
            solid,
            w,
            h,
            bridge_x,
            max_gy_f,
            tab_center_grid_x,
            y1.min(y0 + 1) as f64,
            (eff_margin_y * 0.55).max(1.5),
        );

        if x0 <= x1 && y0 <= y1 {
            for y in y0..=y1 {
                let row = y * w;
                for x in x0..=x1 {
                    solid[row + x] = 1;
                }
            }
        }
    }

    let phi: Vec<f64> = if is_anisotropic {
        let scale = eff_margin_x.min(eff_margin_y).max(1e-3);
        compute_weighted_distance_field(solid, w, h, eff_margin_x, eff_margin_y)
            .into_iter()
            .map(|d2| (d2.sqrt() - 1.0) * scale)
            .collect()
    } else {
        let final_dist2 = compute_squared_distance_field(solid, w, h);
        final_dist2
            .into_iter()
            .map(|d2| d2.sqrt() - eff_margin_y)
            .collect()
    };

    let loops = extract_marching_squares_loops(&phi, w, h);
    if loops.is_empty() {
        return None;
    }

    let mut best_loop = &loops[0];
    let mut best_area = signed_area_2d(best_loop).abs();
    for candidate in &loops[1..] {
        let area = signed_area_2d(candidate).abs();
        if area > best_area {
            best_area = area;
            best_loop = candidate;
        }
    }

    let smoothed = taubin_smooth_closed(best_loop, smooth_iterations);
    let resampled = resample_closed_loop(&smoothed, max_points);
    let simplified = simplify_closed_loop(&resampled);
    if simplified.len() < 6 {
        return None;
    }

    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let points_norm: Vec<[f64; 2]> = simplified
        .into_iter()
        .map(|[gx, gy]| {
            let nx = (gx - pad_f + 0.5) / g_f;
            let raw_ny = (gy - pad_f + 0.5) / g_f;
            let ny = if include_tab {
                raw_ny.min(tab_bottom)
            } else {
                raw_ny
            };
            if nx < min_x {
                min_x = nx;
            }
            if ny < min_y {
                min_y = ny;
            }
            if nx > max_x {
                max_x = nx;
            }
            if ny > max_y {
                max_y = ny;
            }
            [nx, ny]
        })
        .collect();

    Some(DieCutContourResult {
        points_norm,
        tab_center_x_norm,
        bounds_norm: [min_x, min_y, max_x, max_y],
        has_tab: include_tab,
    })
}

/// Extract a smooth single-loop die-cut contour from a pre-pooled square alpha coverage grid.
#[must_use]
pub fn extract_die_cut_contour_from_alpha(
    alpha: &[u8],
    grid_size: usize,
    options: &DieCutContourOptions,
) -> Option<DieCutContourResult> {
    let g = grid_size.clamp(32, 256);
    if alpha.len() < g * g {
        return None;
    }

    let (margin_cells_x, margin_cells_y) = if let Some(rx) = options.margin_ratio_x {
        (
            (clamp_or_min(rx, 0.0005, 0.22) * g as f64 + 0.5).max(0.55),
            (clamp_or_min(options.margin_ratio, 0.0005, 0.22) * g as f64 + 0.5).max(0.55),
        )
    } else {
        let mc = (clamp_or_min(options.margin_ratio, 0.012, 0.14) * g as f64).max(1.5);
        (mc, mc)
    };
    let alpha_threshold = options.alpha_threshold.clamp(1, 254);
    let include_tab = options.include_standee_tab;
    let tab_extra_cells = if include_tab {
        ((STANDEE_PLUG_BOTTOM_NORM_Y - 1.0).max(0.085) * g as f64).ceil() as usize
    } else {
        0
    };
    let pad = margin_cells_x.max(margin_cells_y).ceil() as usize + tab_extra_cells + 6;
    let w = g + pad * 2;
    let h = g + pad * 2;
    let mut solid = vec![0u8; w * h];

    let mut solid_count = 0usize;
    for gy in 0..g {
        let src_row = gy * g;
        let dst_row = (pad + gy) * w + pad;
        for gx in 0..g {
            if alpha[src_row + gx] >= alpha_threshold {
                solid[dst_row + gx] = 1;
                solid_count += 1;
            }
        }
    }

    extract_contour_from_solid(&mut solid, w, h, pad, g, solid_count, options)
}

/// Extract a smooth single-loop die-cut acrylic contour around opaque pixels in an RGBA buffer.
#[must_use]
pub fn extract_die_cut_contour(
    rgba: &[u8],
    width: usize,
    height: usize,
    options: &DieCutContourOptions,
) -> Option<DieCutContourResult> {
    let needed = width.checked_mul(height)?.checked_mul(4)?;
    if width == 0 || height == 0 || rgba.len() < needed {
        return None;
    }

    let grid_size = js_round(options.grid_size.clamp(32, 256) as f64) as usize;
    let alpha = downsample_alpha_coverage(rgba, width, height, grid_size, true);
    extract_die_cut_contour_from_alpha(&alpha, grid_size, options)
}

#[inline]
fn cross_2d(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn segments_properly_intersect(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let d1 = cross_2d(a, b, c);
    let d2 = cross_2d(a, b, d);
    let d3 = cross_2d(c, d, a);
    let d4 = cross_2d(c, d, b);
    ((d1 > 1e-10 && d2 < -1e-10) || (d1 < -1e-10 && d2 > 1e-10))
        && ((d3 > 1e-10 && d4 < -1e-10) || (d3 < -1e-10 && d4 > 1e-10))
}

/// Return `true` if any two non-adjacent edges of the closed polygon properly intersect.
#[must_use]
pub fn polygon_has_self_intersection(points: &[[f64; 2]]) -> bool {
    let n = points.len();
    if n < 4 {
        return false;
    }
    for i in 0..n {
        let a = points[i];
        let b = points[(i + 1) % n];
        for j in (i + 2)..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            let c = points[j];
            let d = points[(j + 1) % n];
            if segments_properly_intersect(a, b, c, d) {
                return true;
            }
        }
    }
    false
}

/// Validate triangle count, strictly positive CCW area, and total area preservation.
#[must_use]
pub fn validate_triangulation(points: &[[f64; 2]], indices: &[usize]) -> bool {
    let n = points.len();
    if n < 3 || indices.len() != (n - 2) * 3 {
        return false;
    }
    let target_area2 = signed_area_2d(points).abs() * 2.0;
    if target_area2 <= 1e-10 {
        return false;
    }
    let mut sum_area2 = 0.0;
    for tri in indices.as_chunks::<3>().0 {
        let [ia, ib, ic] = *tri;
        if ia >= n || ib >= n || ic >= n {
            return false;
        }
        let a2 = cross_2d(points[ia], points[ib], points[ic]);
        if a2 <= 1e-10 {
            return false;
        }
        sum_area2 += a2;
    }
    (sum_area2 - target_area2).abs() <= target_area2 * 0.02 + 1e-6
}

/// Strict deterministic ear-clipping triangulator for simple (including concave) 2D polygons.
#[must_use]
pub fn triangulate_simple_polygon_2d(points: &[[f64; 2]]) -> Vec<usize> {
    let n = points.len();
    if n < 3 || polygon_has_self_intersection(points) {
        return Vec::new();
    }

    let area2 = signed_area_2d(points);
    if area2.abs() <= 1e-10 {
        return Vec::new();
    }

    let mut ring: Vec<usize> = (0..n).collect();
    if area2 < 0.0 {
        ring.reverse();
    }

    let eps_scale = (area2.abs() * 1e-9).max(1e-10);
    let mut indices = Vec::with_capacity((n - 2) * 3);
    let mut guard = n * n + 16;

    while ring.len() > 3 && guard > 0 {
        guard -= 1;
        let m = ring.len();
        let mut clipped = false;

        for eps in [eps_scale, 1e-12] {
            if clipped {
                break;
            }
            for i in 0..m {
                let i_prev = ring[(i + m - 1) % m];
                let i_curr = ring[i];
                let i_next = ring[(i + 1) % m];
                let a = points[i_prev];
                let b = points[i_curr];
                let c = points[i_next];
                if cross_2d(a, b, c) <= eps {
                    continue;
                }
                let mut has_inside = false;
                for &idx in &ring {
                    if idx == i_prev || idx == i_curr || idx == i_next {
                        continue;
                    }
                    let p = points[idx];
                    if cross_2d(a, b, p) >= -1e-9
                        && cross_2d(b, c, p) >= -1e-9
                        && cross_2d(c, a, p) >= -1e-9
                    {
                        has_inside = true;
                        break;
                    }
                }
                if has_inside {
                    continue;
                }
                indices.push(i_prev);
                indices.push(i_curr);
                indices.push(i_next);
                ring.remove(i);
                clipped = true;
                break;
            }
        }

        if !clipped {
            return Vec::new();
        }
    }

    if ring.len() == 3 {
        let a = points[ring[0]];
        let b = points[ring[1]];
        let c = points[ring[2]];
        if cross_2d(a, b, c) <= 1e-10 {
            return Vec::new();
        }
        indices.push(ring[0]);
        indices.push(ring[1]);
        indices.push(ring[2]);
    }

    if validate_triangulation(points, &indices) {
        indices
    } else {
        Vec::new()
    }
}

/// Format a normalized die-cut contour as a closed SVG path string in document pixel space.
#[must_use]
pub fn build_die_cut_svg_path(points_norm: &[[f64; 2]], canvas_size: [u32; 2]) -> String {
    let [w, h] = canvas_size;
    if points_norm.is_empty() || w == 0 || h == 0 {
        return String::new();
    }
    let scaled: Vec<[f64; 2]> = points_norm
        .iter()
        .map(|&[u, v]| [u * w as f64, v * h as f64])
        .collect();
    points_to_svg_path(&scaled, true)
}
