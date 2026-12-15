use std::sync::Arc;

use serde::{Deserialize, Serialize};

use saier_scene::{VectorPoint, VectorStroke};

use crate::vector_edit::{
    evaluate_vector_span_samples, evaluate_vector_stroke_samples, vector_span_ctrl_points,
};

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
    erase_vector_strokes_along_segment(
        strokes,
        erase_center,
        erase_center,
        erase_radius,
        mode,
        next_stroke_id,
    )
}

/// Applies swept vector erasing along the capsule between `seg_start` and `seg_end`
/// with radius `erase_radius`, preserving hits across fast/sparse pointer drags.
#[must_use]
pub fn erase_vector_strokes_along_segment(
    strokes: &[VectorStroke],
    seg_start: [f32; 2],
    seg_end: [f32; 2],
    erase_radius: f32,
    mode: VectorEraseMode,
    next_stroke_id: &mut u64,
) -> Vec<VectorStroke> {
    let mut result = Vec::with_capacity(strokes.len());
    let sweep_aabb = [
        seg_start[0].min(seg_end[0]),
        seg_start[1].min(seg_end[1]),
        seg_start[0].max(seg_end[0]),
        seg_start[1].max(seg_end[1]),
    ];
    let stroke_aabbs: Vec<Option<[f32; 4]>> = if mode == VectorEraseMode::UpToIntersection {
        strokes.iter().map(|s| points_aabb(&s.points)).collect()
    } else {
        Vec::new()
    };

    for (idx, stroke) in strokes.iter().enumerate() {
        match mode {
            VectorEraseMode::WholeStroke => {
                let curve_pts = evaluate_vector_stroke_samples(stroke.points.as_ref(), 6);
                if find_closest_hit_arc_on_points_capsule(
                    &curve_pts,
                    stroke.width,
                    seg_start,
                    seg_end,
                    erase_radius,
                )
                .is_none()
                {
                    result.push(stroke.clone());
                }
            }
            VectorEraseMode::Segment => {
                erase_segment_split(
                    stroke,
                    seg_start,
                    seg_end,
                    erase_radius,
                    next_stroke_id,
                    &mut result,
                );
            }
            VectorEraseMode::UpToIntersection => {
                erase_up_to_intersection_along_segment(
                    stroke,
                    idx,
                    strokes,
                    &stroke_aabbs,
                    sweep_aabb,
                    seg_start,
                    seg_end,
                    erase_radius,
                    next_stroke_id,
                    &mut result,
                );
            }
        }
    }

    result
}

fn find_closest_hit_arc_on_points_capsule(
    pts: &[VectorPoint],
    stroke_width: f32,
    seg_start: [f32; 2],
    seg_end: [f32; 2],
    radius: f32,
) -> Option<f32> {
    if pts.len() < 2 {
        return pts.first().and_then(|p| {
            let (_, d) = point_to_segment_dist([p.x, p.y], seg_start, seg_end);
            (d <= radius + stroke_width * 0.5).then_some(0.0)
        });
    }

    let threshold = radius + stroke_width * 0.5;
    let mut best_dist = f32::MAX;
    let mut best_arc = None;
    let mut acc_len = 0.0_f32;

    for seg in pts.windows(2) {
        let a = [seg[0].x, seg[0].y];
        let b = [seg[1].x, seg[1].y];
        let seg_len = (b[0] - a[0]).hypot(b[1] - a[1]);
        let (t, d) = segment_to_segment_dist(a, b, seg_start, seg_end);
        if d <= threshold && d < best_dist {
            best_dist = d;
            best_arc = Some(acc_len + t * seg_len);
        }
        acc_len += seg_len;
    }

    best_arc
}

fn segment_to_segment_dist(a1: [f32; 2], a2: [f32; 2], b1: [f32; 2], b2: [f32; 2]) -> (f32, f32) {
    if let Some((ta, _tb)) = segment_intersection(a1, a2, b1, b2) {
        return (ta, 0.0);
    }
    let (_, d1) = point_to_segment_dist(a1, b1, b2);
    let (_, d2) = point_to_segment_dist(a2, b1, b2);
    let (ta3, d3) = point_to_segment_dist(b1, a1, a2);
    let (ta4, d4) = point_to_segment_dist(b2, a1, a2);
    let mut best = (0.0_f32, d1);
    for cand in [(1.0_f32, d2), (ta3, d3), (ta4, d4)] {
        if cand.1 < best.1 {
            best = cand;
        }
    }
    best
}

fn segment_circle_cut(
    a: VectorPoint,
    b: VectorPoint,
    center: [f32; 2],
    threshold: f32,
    r2: f32,
) -> Option<(f32, f32)> {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let fx = a.x - center[0];
    let fy = a.y - center[1];
    let a_q = dx * dx + dy * dy;
    if a_q <= 1e-10 {
        return (fx.hypot(fy) <= threshold).then_some((0.0, 0.0));
    }
    let b_q = 2.0 * (fx * dx + fy * dy);
    let c_q = fx * fx + fy * fy - r2;
    let disc = b_q * b_q - 4.0 * a_q * c_q;
    if disc <= 0.0 {
        return None;
    }
    let sqrt_d = disc.sqrt();
    let inv_2a = 0.5 / a_q;
    let t0 = (-b_q - sqrt_d) * inv_2a;
    let t1 = (-b_q + sqrt_d) * inv_2a;
    let in_start = t0.max(0.0);
    let in_end = t1.min(1.0);
    (in_end > in_start + 1e-5).then_some((in_start, in_end))
}

fn clip_linear_interval(
    t_lo: &mut f32,
    t_hi: &mut f32,
    val0: f32,
    dval: f32,
    min_v: f32,
    max_v: f32,
) -> bool {
    if dval.abs() <= 1e-9 {
        return val0 >= min_v && val0 <= max_v;
    }
    let mut a = (min_v - val0) / dval;
    let mut b = (max_v - val0) / dval;
    if a > b {
        std::mem::swap(&mut a, &mut b);
    }
    *t_lo = t_lo.max(a);
    *t_hi = t_hi.min(b);
    *t_hi >= *t_lo
}

fn segment_capsule_cut(
    a: VectorPoint,
    b: VectorPoint,
    seg_start: [f32; 2],
    seg_end: [f32; 2],
    threshold: f32,
) -> Option<(f32, f32)> {
    let abx = b.x - a.x;
    let aby = b.y - a.y;
    let a_q = abx * abx + aby * aby;
    if a_q <= 1e-10 {
        return (point_to_segment_dist([a.x, a.y], seg_start, seg_end).1 <= threshold)
            .then_some((0.0, 0.0));
    }

    let r2 = threshold * threshold;
    let sdx = seg_end[0] - seg_start[0];
    let sdy = seg_end[1] - seg_start[1];
    let seg_len = sdx.hypot(sdy);
    if seg_len <= 1e-6 {
        return segment_circle_cut(a, b, seg_start, threshold, r2);
    }

    let mut combined: Option<(f32, f32)> = None;
    let mut accumulate = |cand: Option<(f32, f32)>| {
        if let Some((s, e)) = cand {
            combined = Some(match combined {
                Some((cs, ce)) => (cs.min(s), ce.max(e)),
                None => (s, e),
            });
        }
    };

    accumulate(segment_circle_cut(a, b, seg_start, threshold, r2));
    accumulate(segment_circle_cut(a, b, seg_end, threshold, r2));

    let u = [sdx / seg_len, sdy / seg_len];
    let n = [-u[1], u[0]];
    let fx = a.x - seg_start[0];
    let fy = a.y - seg_start[1];
    let mut t_lo = 0.0_f32;
    let mut t_hi = 1.0_f32;
    if clip_linear_interval(
        &mut t_lo,
        &mut t_hi,
        fx * u[0] + fy * u[1],
        abx * u[0] + aby * u[1],
        0.0,
        seg_len,
    ) && clip_linear_interval(
        &mut t_lo,
        &mut t_hi,
        fx * n[0] + fy * n[1],
        abx * n[0] + aby * n[1],
        -threshold,
        threshold,
    ) && t_hi > t_lo + 1e-5
    {
        accumulate(Some((t_lo, t_hi)));
    }

    combined.filter(|(s, e)| *e > *s + 1e-5)
}

fn erase_segment_split(
    stroke: &VectorStroke,
    seg_start: [f32; 2],
    seg_end: [f32; 2],
    radius: f32,
    next_stroke_id: &mut u64,
    out: &mut Vec<VectorStroke>,
) {
    let orig_pts = stroke.points.as_ref();
    let threshold = radius + stroke.width * 0.25;
    if orig_pts.len() < 2 {
        if orig_pts
            .first()
            .is_none_or(|pt| point_to_segment_dist([pt.x, pt.y], seg_start, seg_end).1 > threshold)
        {
            out.push(stroke.clone());
        }
        return;
    }

    fn same_xy(a: VectorPoint, b: VectorPoint) -> bool {
        (a.x - b.x).hypot(a.y - b.y) <= 1e-4
    }

    fn push_distinct(piece: &mut Vec<VectorPoint>, pt: VectorPoint) {
        if piece.last().is_none_or(|p| !same_xy(*p, pt)) {
            piece.push(pt);
        }
    }

    fn lerp_cut_point(a: VectorPoint, b: VectorPoint, t: f32) -> VectorPoint {
        let t = t.clamp(0.0, 1.0);
        VectorPoint {
            x: a.x + (b.x - a.x) * t,
            y: a.y + (b.y - a.y) * t,
            pressure: a.pressure + (b.pressure - a.pressure) * t,
            tilt_x: a.tilt_x + (b.tilt_x - a.tilt_x) * t,
            tilt_y: a.tilt_y + (b.tilt_y - a.tilt_y) * t,
            corner: true,
            in_ctrl_offset: None,
            out_ctrl_offset: None,
        }
    }

    fn cut_segment_into_pieces(
        a: VectorPoint,
        b: VectorPoint,
        in_start: f32,
        in_end: f32,
        current: &mut Vec<VectorPoint>,
        pieces: &mut Vec<Vec<VectorPoint>>,
    ) {
        if in_end <= in_start {
            // Zero-length segment strictly inside the cut capsule.
            if current.len() >= 2 {
                pieces.push(std::mem::take(current));
            } else {
                current.clear();
            }
            return;
        }
        if in_start > 1e-4 {
            push_distinct(current, a);
            push_distinct(current, lerp_cut_point(a, b, in_start));
        }
        if current.len() >= 2 {
            pieces.push(std::mem::take(current));
        } else {
            current.clear();
        }
        if in_end < 1.0 - 1e-4 {
            push_distinct(current, lerp_cut_point(a, b, in_end));
            push_distinct(current, b);
        }
    }

    let mut current: Vec<VectorPoint> = Vec::new();
    let mut pieces: Vec<Vec<VectorPoint>> = Vec::new();
    let mut any_cut = false;

    let n = orig_pts.len();
    let mut run_start = 0usize;
    while run_start < n - 1 {
        let mut run_end = run_start + 1;
        while run_end < n - 1 && !orig_pts[run_end].corner {
            run_end += 1;
        }

        let is_linear_run =
            run_end == run_start + 1 && orig_pts[run_start].corner && orig_pts[run_end].corner;
        if is_linear_run {
            let a = orig_pts[run_start];
            let b = orig_pts[run_end];
            if let Some((in_start, in_end)) =
                segment_capsule_cut(a, b, seg_start, seg_end, threshold)
            {
                any_cut = true;
                cut_segment_into_pieces(a, b, in_start, in_end, &mut current, &mut pieces);
            } else {
                push_distinct(&mut current, a);
                push_distinct(&mut current, b);
            }
        } else {
            let run_spans: Vec<Vec<VectorPoint>> = (run_start..run_end)
                .map(|seg| evaluate_vector_span_samples(orig_pts, seg, 6))
                .collect();
            let span_cut: Vec<bool> = run_spans
                .iter()
                .map(|span_pts| {
                    span_pts.windows(2).any(|w| {
                        segment_capsule_cut(w[0], w[1], seg_start, seg_end, threshold).is_some()
                    })
                })
                .collect();

            if !span_cut.iter().any(|&c| c) {
                for &pt in &orig_pts[run_start..=run_end] {
                    push_distinct(&mut current, pt);
                }
            } else {
                any_cut = true;
                let span_count = run_end - run_start;
                for (span_offset, span_pts) in run_spans.iter().enumerate() {
                    let seg = run_start + span_offset;
                    if !span_cut[span_offset] {
                        let (orig_p0, orig_p3) = vector_span_ctrl_points(orig_pts, seg);
                        let mut a = orig_pts[seg];
                        if span_offset > 0 && span_cut[span_offset - 1] && !a.corner {
                            let out_off = Some([orig_p0[0] - a.x, orig_p0[1] - a.y]);
                            let prev_pt = (current.len() >= 2).then(|| current[current.len() - 2]);
                            if let Some(last) = current.last_mut().filter(|p| same_xy(**p, a)) {
                                last.corner = false;
                                last.in_ctrl_offset =
                                    prev_pt.map(|prev| [last.x - prev.x, last.y - prev.y]);
                                last.out_ctrl_offset = out_off;
                            } else {
                                a.in_ctrl_offset = None;
                                a.out_ctrl_offset = out_off;
                                push_distinct(&mut current, a);
                            }
                        } else {
                            push_distinct(&mut current, a);
                        }

                        let mut b = orig_pts[seg + 1];
                        if span_offset + 1 < span_count && span_cut[span_offset + 1] && !b.corner {
                            b.in_ctrl_offset = Some([orig_p3[0] - b.x, orig_p3[1] - b.y]);
                            b.out_ctrl_offset = None;
                        }
                        push_distinct(&mut current, b);
                        continue;
                    }

                    let left_is_uncut = span_offset > 0 && !span_cut[span_offset - 1];
                    let right_is_uncut = span_offset + 1 < span_count && !span_cut[span_offset + 1];
                    let last_sub = span_pts.len() - 2;
                    for (sub_idx, sub_seg) in span_pts.windows(2).enumerate() {
                        let a = if sub_idx == 0 {
                            if left_is_uncut && !orig_pts[seg].corner {
                                if let Some(&prev_anchor) =
                                    current.last().filter(|p| same_xy(**p, orig_pts[seg]))
                                {
                                    prev_anchor
                                } else {
                                    VectorPoint {
                                        corner: true,
                                        in_ctrl_offset: None,
                                        out_ctrl_offset: None,
                                        ..orig_pts[seg]
                                    }
                                }
                            } else if span_offset == 0 && !orig_pts[seg].corner {
                                VectorPoint {
                                    in_ctrl_offset: None,
                                    out_ctrl_offset: None,
                                    ..orig_pts[seg]
                                }
                            } else {
                                VectorPoint {
                                    corner: true,
                                    in_ctrl_offset: None,
                                    out_ctrl_offset: None,
                                    ..orig_pts[seg]
                                }
                            }
                        } else {
                            VectorPoint {
                                corner: true,
                                in_ctrl_offset: None,
                                out_ctrl_offset: None,
                                ..sub_seg[0]
                            }
                        };
                        let b = if sub_idx == last_sub {
                            if (right_is_uncut || span_offset + 1 == span_count)
                                && !orig_pts[seg + 1].corner
                            {
                                VectorPoint {
                                    in_ctrl_offset: None,
                                    out_ctrl_offset: None,
                                    ..orig_pts[seg + 1]
                                }
                            } else {
                                VectorPoint {
                                    corner: true,
                                    in_ctrl_offset: None,
                                    out_ctrl_offset: None,
                                    ..orig_pts[seg + 1]
                                }
                            }
                        } else {
                            VectorPoint {
                                corner: true,
                                in_ctrl_offset: None,
                                out_ctrl_offset: None,
                                ..sub_seg[1]
                            }
                        };
                        let len_before = current.len();
                        let pieces_before = pieces.len();
                        if let Some((in_start, in_end)) =
                            segment_capsule_cut(a, b, seg_start, seg_end, threshold)
                        {
                            cut_segment_into_pieces(
                                a,
                                b,
                                in_start,
                                in_end,
                                &mut current,
                                &mut pieces,
                            );
                        } else {
                            push_distinct(&mut current, a);
                            push_distinct(&mut current, b);
                        }

                        if sub_idx == 0 && !a.corner {
                            if pieces.len() > pieces_before {
                                let p = &mut pieces[pieces_before];
                                if p.len() >= 2
                                    && same_xy(p[p.len() - 2], a)
                                    && !same_xy(p[p.len() - 1], a)
                                    && !p[p.len() - 2].corner
                                {
                                    let next = p[p.len() - 1];
                                    let anchor_idx = p.len() - 2;
                                    p[anchor_idx].out_ctrl_offset =
                                        Some([p[anchor_idx].x - next.x, p[anchor_idx].y - next.y]);
                                }
                            } else if current.len() >= 2 {
                                let a_idx = if len_before > 0 && same_xy(current[len_before - 1], a)
                                {
                                    len_before - 1
                                } else {
                                    len_before
                                };
                                if a_idx + 1 < current.len()
                                    && same_xy(current[a_idx], a)
                                    && !same_xy(current[a_idx + 1], a)
                                    && !current[a_idx].corner
                                {
                                    let next = current[a_idx + 1];
                                    current[a_idx].out_ctrl_offset = Some([
                                        current[a_idx].x - next.x,
                                        current[a_idx].y - next.y,
                                    ]);
                                }
                            }
                        }
                        if sub_idx == last_sub
                            && !b.corner
                            && span_offset + 1 == span_count
                            && current.len() >= 2
                        {
                            let last_idx = current.len() - 1;
                            if same_xy(current[last_idx], b)
                                && !same_xy(current[last_idx - 1], b)
                                && !current[last_idx].corner
                            {
                                let prev = current[last_idx - 1];
                                current[last_idx].in_ctrl_offset = Some([
                                    current[last_idx].x - prev.x,
                                    current[last_idx].y - prev.y,
                                ]);
                            }
                        }
                    }
                }
            }
        }

        run_start = run_end;
    }

    if !any_cut {
        out.push(stroke.clone());
        return;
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

#[allow(clippy::too_many_arguments)]
fn erase_up_to_intersection_along_segment(
    stroke: &VectorStroke,
    stroke_idx: usize,
    all_strokes: &[VectorStroke],
    stroke_aabbs: &[Option<[f32; 4]>],
    sweep_aabb: [f32; 4],
    seg_start: [f32; 2],
    seg_end: [f32; 2],
    erase_radius: f32,
    next_stroke_id: &mut u64,
    out: &mut Vec<VectorStroke>,
) {
    let threshold = erase_radius + stroke.width * 0.5;
    let padded_sweep = [
        sweep_aabb[0] - threshold,
        sweep_aabb[1] - threshold,
        sweep_aabb[2] + threshold,
        sweep_aabb[3] + threshold,
    ];
    let Some(stroke_box) = stroke_aabbs[stroke_idx] else {
        out.push(stroke.clone());
        return;
    };
    if !aabb_overlaps(stroke_box, padded_sweep) {
        out.push(stroke.clone());
        return;
    }

    let pts = stroke.points.as_ref();
    if find_closest_hit_arc_on_points_capsule(pts, stroke.width, seg_start, seg_end, erase_radius)
        .is_none()
    {
        out.push(stroke.clone());
        return;
    }
    if pts.len() < 2 {
        return;
    }

    let cum_arc = cumulative_arc_lengths(pts);
    let total_len = *cum_arc.last().unwrap_or(&0.0);
    if total_len <= 1e-5 {
        return;
    }

    // Collect all intersection arc-lengths on `stroke` with overlapping OTHER strokes,
    // including endpoint intersections left behind by an earlier trim step.
    let eps = 1e-2_f32;
    let expanded_stroke_box = [
        stroke_box[0] - eps,
        stroke_box[1] - eps,
        stroke_box[2] + eps,
        stroke_box[3] + eps,
    ];
    let mut intersections: Vec<f32> = Vec::new();
    let mut has_start_intersection = false;
    let mut has_end_intersection = false;
    let start_pt = [pts[0].x, pts[0].y];
    let end_pt = [pts[pts.len() - 1].x, pts[pts.len() - 1].y];
    for (other_idx, other) in all_strokes.iter().enumerate() {
        if other_idx == stroke_idx || other.points.len() < 2 {
            continue;
        }
        if stroke_aabbs[other_idx].is_none_or(|b| !aabb_overlaps(expanded_stroke_box, b)) {
            continue;
        }
        for i in 0..(pts.len() - 1) {
            let a1 = [pts[i].x, pts[i].y];
            let a2 = [pts[i + 1].x, pts[i + 1].y];
            let a_box = [
                a1[0].min(a2[0]),
                a1[1].min(a2[1]),
                a1[0].max(a2[0]),
                a1[1].max(a2[1]),
            ];
            let seg_len = cum_arc[i + 1] - cum_arc[i];
            for j in 0..(other.points.len() - 1) {
                let b1 = [other.points[j].x, other.points[j].y];
                let b2 = [other.points[j + 1].x, other.points[j + 1].y];
                let b_box = [
                    b1[0].min(b2[0]),
                    b1[1].min(b2[1]),
                    b1[0].max(b2[0]),
                    b1[1].max(b2[1]),
                ];
                if !aabb_overlaps(a_box, b_box) {
                    continue;
                }
                if let Some((ta, _tb)) = segment_intersection(a1, a2, b1, b2) {
                    intersections.push(cum_arc[i] + ta * seg_len);
                }
            }
        }
        for j in 0..(other.points.len() - 1) {
            let b1 = [other.points[j].x, other.points[j].y];
            let b2 = [other.points[j + 1].x, other.points[j + 1].y];
            if point_to_segment_dist(start_pt, b1, b2).1 <= eps {
                has_start_intersection = true;
            }
            if point_to_segment_dist(end_pt, b1, b2).1 <= eps {
                has_end_intersection = true;
            }
        }
    }

    intersections.sort_by(|a, b| a.total_cmp(b));
    let mut cuts: Vec<f32> = vec![0.0];
    for s in intersections {
        if s <= eps {
            has_start_intersection = true;
        } else if s >= total_len - eps {
            has_end_intersection = true;
        } else if cuts.last().is_none_or(|&prev| s - prev > eps) {
            cuts.push(s);
        }
    }
    cuts.push(total_len);

    if cuts.len() <= 2 && !has_start_intersection && !has_end_intersection {
        // No crossings along this stroke -> erase whole stroke (already confirmed hit).
        return;
    }

    let span_count = cuts.len() - 1;
    let span_pts: Vec<Vec<VectorPoint>> = (0..span_count)
        .map(|m| slice_polyline(pts, &cum_arc, cuts[m], cuts[m + 1]))
        .collect();
    let span_cums: Vec<Vec<f32>> = span_pts
        .iter()
        .map(|sub| cumulative_arc_lengths(sub))
        .collect();
    let is_span_interior = |m: usize, s: f32| -> bool {
        let sub_len = *span_cums[m].last().unwrap_or(&0.0);
        if sub_len <= 1e-5 {
            return false;
        }
        let has_left_cut = m > 0 || has_start_intersection;
        let has_right_cut = m + 1 < span_count || has_end_intersection;
        let interior_eps = (sub_len * 0.05).min(1e-2);
        (!has_left_cut || s > interior_eps) && (!has_right_cut || s < sub_len - interior_eps)
    };

    let mut span_hit = vec![false; span_count];
    let hit_closest_at_point = |q: [f32; 2], span_hit: &mut [bool]| {
        let mut best: Option<(usize, f32)> = None;
        for m in 0..span_count {
            if span_pts[m].len() < 2 {
                continue;
            }
            let (best_s, best_dist) = closest_on_subspan(&span_pts[m], &span_cums[m], q);
            if best_dist <= threshold
                && is_span_interior(m, best_s)
                && best.is_none_or(|(_, prev_dist)| best_dist < prev_dist)
            {
                best = Some((m, best_dist));
            }
        }
        if let Some((best_m, _)) = best {
            span_hit[best_m] = true;
        }
    };

    hit_closest_at_point(seg_start, &mut span_hit);
    let drag_dx = seg_end[0] - seg_start[0];
    let drag_dy = seg_end[1] - seg_start[1];
    let seg_len = drag_dx.hypot(drag_dy);
    if seg_len > 1e-3 {
        hit_closest_at_point(seg_end, &mut span_hit);
        let drag_len_sq = drag_dx * drag_dx + drag_dy * drag_dy;
        for m in 0..span_count {
            if span_hit[m] || span_pts[m].len() < 2 {
                continue;
            }
            let sub_len = *span_cums[m].last().unwrap_or(&0.0);
            if sub_len <= 1e-5 {
                continue;
            }
            let has_left_cut = m > 0 || has_start_intersection;
            let has_right_cut = m + 1 < span_count || has_end_intersection;
            let interior_eps = (sub_len * 0.05).min(1e-2);
            let s_lo = if has_left_cut {
                (interior_eps * 1.01).min(0.5 * sub_len)
            } else {
                0.0
            };
            let s_hi = if has_right_cut {
                (sub_len - interior_eps * 1.01).max(0.5 * sub_len)
            } else {
                sub_len
            };
            if s_lo >= s_hi {
                continue;
            }

            for (i, seg) in span_pts[m].windows(2).enumerate() {
                let a = [seg[0].x, seg[0].y];
                let b = [seg[1].x, seg[1].y];
                if let Some((ta, _tb)) = segment_intersection(a, b, seg_start, seg_end) {
                    let s = span_cums[m][i] + ta * (span_cums[m][i + 1] - span_cums[m][i]);
                    if is_span_interior(m, s) {
                        span_hit[m] = true;
                        break;
                    }
                }

                let u0 = ((a[0] - seg_start[0]) * drag_dx + (a[1] - seg_start[1]) * drag_dy)
                    / drag_len_sq;
                let u1 = ((b[0] - seg_start[0]) * drag_dx + (b[1] - seg_start[1]) * drag_dy)
                    / drag_len_sq;
                let s0 = span_cums[m][i];
                let s1 = span_cums[m][i + 1];
                let d0 =
                    ((a[0] - seg_start[0]) * drag_dy - (a[1] - seg_start[1]) * drag_dx) / seg_len;
                let d1 =
                    ((b[0] - seg_start[0]) * drag_dy - (b[1] - seg_start[1]) * drag_dx) / seg_len;
                let mut t_lo = 0.0_f32;
                let mut t_hi = 1.0_f32;
                if !clip_linear_interval(&mut t_lo, &mut t_hi, u0, u1 - u0, 0.0, 1.0)
                    || !clip_linear_interval(&mut t_lo, &mut t_hi, s0, s1 - s0, s_lo, s_hi)
                    || !clip_linear_interval(
                        &mut t_lo,
                        &mut t_hi,
                        d0,
                        d1 - d0,
                        -threshold,
                        threshold,
                    )
                {
                    continue;
                }

                let mut cands = [t_lo, 0.5 * (t_lo + t_hi), t_hi, t_lo];
                let mut cand_len = 3usize;
                let dd = d1 - d0;
                if dd.abs() > 1e-6 {
                    let t_zero = -d0 / dd;
                    if t_zero > t_lo && t_zero < t_hi {
                        cands[3] = t_zero;
                        cand_len = 4;
                    }
                }
                for &t_cand in &cands[..cand_len] {
                    let u_cand = (u0 + t_cand * (u1 - u0)).clamp(0.0, 1.0);
                    if u_cand <= 1e-6 || u_cand >= 1.0 - 1e-6 {
                        continue;
                    }
                    let q = [
                        seg_start[0] + drag_dx * u_cand,
                        seg_start[1] + drag_dy * u_cand,
                    ];
                    hit_closest_at_point(q, &mut span_hit);
                    if span_hit[m] {
                        break;
                    }
                }
                if span_hit[m] {
                    break;
                }
            }
        }
    }

    if !span_hit.iter().any(|&h| h) {
        out.push(stroke.clone());
        return;
    }

    let mut kept_pieces: Vec<Vec<VectorPoint>> = Vec::new();
    let mut m = 0usize;
    while m < span_count {
        if span_hit[m] {
            m += 1;
            continue;
        }
        let start_m = m;
        while m < span_count && !span_hit[m] {
            m += 1;
        }
        let piece = slice_polyline(pts, &cum_arc, cuts[start_m], cuts[m]);
        if piece.len() >= 2 {
            kept_pieces.push(piece);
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

fn closest_on_subspan(sub_pts: &[VectorPoint], sub_cum: &[f32], q: [f32; 2]) -> (f32, f32) {
    let mut best_dist = f32::INFINITY;
    let mut best_s = 0.0_f32;
    for (i, seg) in sub_pts.windows(2).enumerate() {
        let a = [seg[0].x, seg[0].y];
        let b = [seg[1].x, seg[1].y];
        let (t, d) = point_to_segment_dist(q, a, b);
        if d < best_dist {
            best_dist = d;
            best_s = sub_cum[i] + t * (sub_cum[i + 1] - sub_cum[i]);
        }
    }
    (best_s, best_dist)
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
                in_ctrl_offset: None,
                out_ctrl_offset: None,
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

fn points_aabb(pts: &[VectorPoint]) -> Option<[f32; 4]> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut any = false;
    for p in pts {
        if p.x.is_finite() && p.y.is_finite() {
            min_x = min_x.min(p.x);
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x);
            max_y = max_y.max(p.y);
            any = true;
        }
    }
    any.then_some([min_x, min_y, max_x, max_y])
}

#[inline]
fn aabb_overlaps(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] <= b[2] && a[2] >= b[0] && a[1] <= b[3] && a[3] >= b[1]
}
