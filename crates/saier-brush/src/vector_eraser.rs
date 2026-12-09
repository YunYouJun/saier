use std::sync::Arc;

use serde::{Deserialize, Serialize};

use saier_scene::{VectorPoint, VectorStroke};

/// Deletion scope for the vector eraser tool.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VectorEraseMode {
    /// Deletes the entire stroke touched by the eraser.
    WholeStroke,
    /// Removes only vertices inside the eraser disk and splits at the gap.
    Segment,
    /// CSP-style intersection eraser: removes the stroke sub-span containing the hit point
    /// up to the nearest crossing intersections with other strokes.
    #[default]
    UpToIntersection,
}

/// Applies vector erasing to `strokes` at `(erase_center, erase_radius)` and returns
/// the updated stroke list (allocating new stroke ids via `next_stroke_id` when split).
#[must_use]
pub fn erase_vector_strokes_at(
    strokes: &[VectorStroke],
    erase_center: [f32; 2],
    erase_radius: f32,
    mode: VectorEraseMode,
    next_stroke_id: &mut u64,
) -> Vec<VectorStroke> {
    let mut result = Vec::with_capacity(strokes.len());

    for (idx, stroke) in strokes.iter().enumerate() {
        let Some(hit_arc) = find_closest_hit_arc(stroke, erase_center, erase_radius) else {
            result.push(stroke.clone());
            continue;
        };

        match mode {
            VectorEraseMode::WholeStroke => {
                // Dropped from result.
            }
            VectorEraseMode::Segment => {
                erase_segment_split(
                    stroke,
                    erase_center,
                    erase_radius,
                    next_stroke_id,
                    &mut result,
                );
            }
            VectorEraseMode::UpToIntersection => {
                erase_up_to_intersection(
                    stroke,
                    idx,
                    strokes,
                    hit_arc,
                    next_stroke_id,
                    &mut result,
                );
            }
        }
    }

    result
}

fn find_closest_hit_arc(stroke: &VectorStroke, center: [f32; 2], radius: f32) -> Option<f32> {
    let pts = stroke.points.as_ref();
    if pts.len() < 2 {
        return pts.first().and_then(|p| {
            let d = (p.x - center[0]).hypot(p.y - center[1]);
            (d <= radius + stroke.width * 0.5).then_some(0.0)
        });
    }

    let threshold = radius + stroke.width * 0.5;
    let mut best_dist = f32::MAX;
    let mut best_arc = None;
    let mut acc_len = 0.0_f32;

    for seg in pts.windows(2) {
        let a = [seg[0].x, seg[0].y];
        let b = [seg[1].x, seg[1].y];
        let seg_len = (b[0] - a[0]).hypot(b[1] - a[1]);
        let (t, d) = point_to_segment_dist(center, a, b);
        if d <= threshold && d < best_dist {
            best_dist = d;
            best_arc = Some(acc_len + t * seg_len);
        }
        acc_len += seg_len;
    }

    best_arc
}

fn erase_segment_split(
    stroke: &VectorStroke,
    center: [f32; 2],
    radius: f32,
    next_stroke_id: &mut u64,
    out: &mut Vec<VectorStroke>,
) {
    let threshold = radius + stroke.width * 0.25;
    let mut current: Vec<VectorPoint> = Vec::new();
    let mut pieces: Vec<Vec<VectorPoint>> = Vec::new();

    for &pt in stroke.points.iter() {
        let d = (pt.x - center[0]).hypot(pt.y - center[1]);
        if d <= threshold {
            if current.len() >= 2 {
                pieces.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
        } else {
            current.push(pt);
        }
    }
    if current.len() >= 2 {
        pieces.push(current);
    }

    for (piece_idx, pts) in pieces.into_iter().enumerate() {
        let id = if piece_idx == 0 {
            stroke.id
        } else {
            let alloc = *next_stroke_id;
            *next_stroke_id += 1;
            alloc
        };
        out.push(VectorStroke {
            id,
            brush_preset_id: stroke.brush_preset_id.clone(),
            color: stroke.color,
            width: stroke.width,
            opacity: stroke.opacity,
            style: stroke.style.clone(),
            points: Arc::new(pts),
        });
    }
}

fn erase_up_to_intersection(
    stroke: &VectorStroke,
    stroke_idx: usize,
    all_strokes: &[VectorStroke],
    hit_arc: f32,
    next_stroke_id: &mut u64,
    out: &mut Vec<VectorStroke>,
) {
    let pts = stroke.points.as_ref();
    if pts.len() < 2 {
        return;
    }

    let cum_arc = cumulative_arc_lengths(pts);
    let total_len = *cum_arc.last().unwrap_or(&0.0);
    if total_len <= 1e-5 {
        return;
    }

    // Collect all intersection arc-lengths on `stroke` with every OTHER stroke.
    let mut intersections: Vec<f32> = Vec::new();
    for (other_idx, other) in all_strokes.iter().enumerate() {
        if other_idx == stroke_idx || other.points.len() < 2 {
            continue;
        }
        for i in 0..(pts.len() - 1) {
            let a1 = [pts[i].x, pts[i].y];
            let a2 = [pts[i + 1].x, pts[i + 1].y];
            let seg_len = cum_arc[i + 1] - cum_arc[i];
            for j in 0..(other.points.len() - 1) {
                let b1 = [other.points[j].x, other.points[j].y];
                let b2 = [other.points[j + 1].x, other.points[j + 1].y];
                if let Some((ta, _tb)) = segment_intersection(a1, a2, b1, b2) {
                    intersections.push(cum_arc[i] + ta * seg_len);
                }
            }
        }
    }

    if intersections.is_empty() {
        // No intersections along this stroke -> erase whole stroke.
        return;
    }

    let eps = 1e-2_f32;
    let left_cut = intersections
        .iter()
        .copied()
        .filter(|&s| s <= hit_arc + eps)
        .max_by(|a, b| a.total_cmp(b));
    let right_cut = intersections
        .iter()
        .copied()
        .filter(|&s| s >= hit_arc - eps)
        .min_by(|a, b| a.total_cmp(b));

    let mut kept_pieces: Vec<Vec<VectorPoint>> = Vec::new();
    if let Some(left) = left_cut {
        if left > eps {
            let prefix = slice_polyline(pts, &cum_arc, 0.0, left);
            if prefix.len() >= 2 {
                kept_pieces.push(prefix);
            }
        }
    }
    if let Some(right) = right_cut {
        if total_len - right > eps {
            let suffix = slice_polyline(pts, &cum_arc, right, total_len);
            if suffix.len() >= 2 {
                kept_pieces.push(suffix);
            }
        }
    }

    for (piece_idx, piece) in kept_pieces.into_iter().enumerate() {
        let id = if piece_idx == 0 {
            stroke.id
        } else {
            let alloc = *next_stroke_id;
            *next_stroke_id += 1;
            alloc
        };
        out.push(VectorStroke {
            id,
            brush_preset_id: stroke.brush_preset_id.clone(),
            color: stroke.color,
            width: stroke.width,
            opacity: stroke.opacity,
            style: stroke.style.clone(),
            points: Arc::new(piece),
        });
    }
}

fn cumulative_arc_lengths(pts: &[VectorPoint]) -> Vec<f32> {
    let mut out = Vec::with_capacity(pts.len());
    out.push(0.0);
    let mut total = 0.0_f32;
    for seg in pts.windows(2) {
        total += (seg[1].x - seg[0].x).hypot(seg[1].y - seg[0].y);
        out.push(total);
    }
    out
}

fn slice_polyline(
    pts: &[VectorPoint],
    cum_arc: &[f32],
    start_s: f32,
    end_s: f32,
) -> Vec<VectorPoint> {
    if end_s <= start_s + 1e-4 || pts.len() < 2 {
        return Vec::new();
    }
    let mut out = Vec::new();
    out.push(sample_at_arc(pts, cum_arc, start_s));
    for (idx, &s) in cum_arc.iter().enumerate() {
        if s > start_s + 1e-4 && s < end_s - 1e-4 {
            out.push(pts[idx]);
        }
    }
    out.push(sample_at_arc(pts, cum_arc, end_s));
    out
}

fn sample_at_arc(pts: &[VectorPoint], cum_arc: &[f32], target_s: f32) -> VectorPoint {
    if target_s <= 0.0 {
        return pts[0];
    }
    for i in 0..(pts.len() - 1) {
        let s0 = cum_arc[i];
        let s1 = cum_arc[i + 1];
        if target_s <= s1 {
            let len = (s1 - s0).max(1e-6);
            let t = ((target_s - s0) / len).clamp(0.0, 1.0);
            let a = pts[i];
            let b = pts[i + 1];
            return VectorPoint {
                x: a.x + (b.x - a.x) * t,
                y: a.y + (b.y - a.y) * t,
                pressure: a.pressure + (b.pressure - a.pressure) * t,
                tilt_x: a.tilt_x + (b.tilt_x - a.tilt_x) * t,
                tilt_y: a.tilt_y + (b.tilt_y - a.tilt_y) * t,
                corner: false,
            };
        }
    }
    *pts.last().unwrap()
}

fn point_to_segment_dist(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> (f32, f32) {
    let abx = b[0] - a[0];
    let aby = b[1] - a[1];
    let len2 = abx * abx + aby * aby;
    if len2 <= 1e-8 {
        return (0.0, (p[0] - a[0]).hypot(p[1] - a[1]));
    }
    let t = (((p[0] - a[0]) * abx + (p[1] - a[1]) * aby) / len2).clamp(0.0, 1.0);
    let proj_x = a[0] + abx * t;
    let proj_y = a[1] + aby * t;
    (t, (p[0] - proj_x).hypot(p[1] - proj_y))
}

fn segment_intersection(
    p: [f32; 2],
    p2: [f32; 2],
    q: [f32; 2],
    q2: [f32; 2],
) -> Option<(f32, f32)> {
    let r = [p2[0] - p[0], p2[1] - p[1]];
    let s = [q2[0] - q[0], q2[1] - q[1]];
    let denom = r[0] * s[1] - r[1] * s[0];
    if denom.abs() <= 1e-6 {
        return None;
    }
    let qp = [q[0] - p[0], q[1] - p[1]];
    let t = (qp[0] * s[1] - qp[1] * s[0]) / denom;
    let u = (qp[0] * r[1] - qp[1] * r[0]) / denom;
    if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
        Some((t, u))
    } else {
        None
    }
}
