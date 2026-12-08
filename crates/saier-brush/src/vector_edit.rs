use std::collections::HashMap;

use saier_scene::{TileBuffer, TileCoord, VectorPoint, VectorStroke};

use crate::input::StrokePoint;
use crate::stroke::{rasterize_dab_into_tile, touched_tiles_for_dab, BrushPreset, DabGenerator};
use crate::texture::BrushTextureKind;

/// Deterministic Ramer-Douglas-Peucker polyline simplification preserving endpoints and pressure.
#[must_use]
pub fn simplify_polyline_rdp(points: &[VectorPoint], epsilon: f32) -> Vec<VectorPoint> {
    if points.len() <= 2 || epsilon <= 0.0 {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    rdp_recurse(points, 0, points.len() - 1, epsilon, &mut keep);
    points
        .iter()
        .enumerate()
        .filter_map(|(i, pt)| keep[i].then_some(*pt))
        .collect()
}

fn rdp_recurse(points: &[VectorPoint], start: usize, end: usize, epsilon: f32, keep: &mut [bool]) {
    if end <= start + 1 {
        return;
    }
    let a = points[start];
    let b = points[end];
    let mut max_dist = 0.0_f32;
    let mut max_idx = start;
    for (i, p) in points.iter().enumerate().take(end).skip(start + 1) {
        let (d, _) = point_segment_distance([p.x, p.y], [a.x, a.y], [b.x, b.y]);
        if d > max_dist {
            max_dist = d;
            max_idx = i;
        }
    }
    if max_dist > epsilon {
        keep[max_idx] = true;
        rdp_recurse(points, start, max_idx, epsilon, keep);
        rdp_recurse(points, max_idx, end, epsilon, keep);
    }
}

/// Finds the nearest vector control point `(stroke_id, point_index)` within `max_dist` document px.
#[must_use]
pub fn find_nearest_control_point(
    strokes: &[VectorStroke],
    pos: [f32; 2],
    max_dist: f32,
) -> Option<(u64, usize)> {
    let mut best: Option<(u64, usize, f32)> = None;
    for stroke in strokes {
        for (idx, pt) in stroke.points.iter().enumerate() {
            let d = (pt.x - pos[0]).hypot(pt.y - pos[1]);
            if d <= max_dist && best.is_none_or(|(_, _, bd)| d < bd) {
                best = Some((stroke.id, idx, d));
            }
        }
    }
    best.map(|(sid, idx, _)| (sid, idx))
}

/// Finds the nearest vector stroke segment `(stroke_id, insert_after_idx, t, projected_pt)` within `max_dist`.
#[must_use]
pub fn find_nearest_stroke_segment(
    strokes: &[VectorStroke],
    pos: [f32; 2],
    max_dist: f32,
) -> Option<(u64, usize, f32, [f32; 2])> {
    let mut best: Option<(u64, usize, f32, [f32; 2], f32)> = None;
    for stroke in strokes {
        if stroke.points.len() < 2 {
            continue;
        }
        for i in 0..(stroke.points.len() - 1) {
            let a = [stroke.points[i].x, stroke.points[i].y];
            let b = [stroke.points[i + 1].x, stroke.points[i + 1].y];
            let (d, t) = point_segment_distance(pos, a, b);
            if d <= max_dist && best.is_none_or(|(_, _, _, _, bd)| d < bd) {
                let proj = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                best = Some((stroke.id, i, t, proj, d));
            }
        }
    }
    best.map(|(sid, idx, t, proj, _)| (sid, idx, t, proj))
}

/// Evaluates smooth Catmull-Rom sampled points along `stroke`, preserving per-anchor pressure.
#[must_use]
pub fn evaluate_vector_stroke_samples(
    points: &[VectorPoint],
    subdivisions_per_segment: usize,
) -> Vec<VectorPoint> {
    let n = points.len();
    if n < 3 || subdivisions_per_segment <= 1 {
        return points.to_vec();
    }
    let subs = subdivisions_per_segment;
    let mut out = Vec::with_capacity((n - 1) * subs + 1);
    for seg in 0..(n - 1) {
        let p0 = if seg == 0 {
            extrapolate_vp(points[0], points[1])
        } else {
            points[seg - 1]
        };
        let p1 = points[seg];
        let p2 = points[seg + 1];
        let p3 = if seg + 2 < n {
            points[seg + 2]
        } else {
            extrapolate_vp(points[n - 1], points[n - 2])
        };

        let start_step = usize::from(seg > 0);
        for step in start_step..=subs {
            let t = (step as f32) / (subs as f32);
            let [x, y] = catmull_rom_xy([p0.x, p0.y], [p1.x, p1.y], [p2.x, p2.y], [p3.x, p3.y], t);
            let smooth_t = t * t * (3.0 - 2.0 * t);
            out.push(VectorPoint {
                x,
                y,
                pressure: (p1.pressure + (p2.pressure - p1.pressure) * smooth_t).max(0.02),
                tilt_x: p1.tilt_x + (p2.tilt_x - p1.tilt_x) * t,
                tilt_y: p1.tilt_y + (p2.tilt_y - p1.tilt_y) * t,
            });
        }
    }
    out
}

/// Reconstructs the exact [`BrushPreset`] (including style overrides) for a [`VectorStroke`].
#[must_use]
pub fn preset_for_vector_stroke(stroke: &VectorStroke) -> BrushPreset {
    let mut preset = BrushPreset::from_id(&stroke.brush_preset_id, (stroke.width * 0.5).max(0.5));
    if let Some(op) = stroke.opacity {
        preset.opacity = op.clamp(0.0, 1.0);
    }
    if let Some(style) = &stroke.style {
        if let Some(hardness) = style.hardness.filter(|v| v.is_finite()) {
            preset.hardness = hardness.clamp(0.0, 1.0);
        }
        if let Some(kind) = style
            .texture_kind
            .as_deref()
            .and_then(BrushTextureKind::parse)
        {
            preset.texture_kind = kind;
        }
        if let Some(strength) = style.texture_strength.filter(|v| v.is_finite()) {
            preset.texture_strength = strength.clamp(0.0, 1.0);
        }
        if let Some(scale) = style.texture_scale.filter(|v| v.is_finite() && *v > 0.0) {
            preset.texture_scale = scale.clamp(0.1, 16.0);
        }
        if let Some(edge_only) = style.texture_edge_only.filter(|v| v.is_finite()) {
            preset.texture_edge_only = edge_only.clamp(0.0, 1.0);
        }
        if let Some(wet_edge) = style.wet_edge.filter(|v| v.is_finite()) {
            preset.wet_edge = wet_edge.clamp(0.0, 1.0);
        }
        if let Some(dilution) = style.dilution.filter(|v| v.is_finite()) {
            preset.dilution = dilution.clamp(0.0, 1.0);
        }
        if let Some(jitter) = style.size_jitter.filter(|v| v.is_finite()) {
            preset.size_jitter = jitter.clamp(0.0, 1.0);
        }
        if let Some(scatter) = style.scatter.filter(|v| v.is_finite()) {
            preset.scatter = scatter.clamp(0.0, 4.0);
        }
        if let Some(roundness) = style.roundness.filter(|v| v.is_finite()) {
            preset.roundness = roundness.clamp(0.05, 1.0);
        }
        if let Some(rotation) = style.rotation.filter(|v| v.is_finite()) {
            preset.rotation = rotation;
            preset.angle_follow = false;
        }
    }
    preset
}

/// Deterministically rasterizes a slice of [`VectorStroke`]s into cached `256x256` tiles.
#[must_use]
pub fn rasterize_vector_strokes_to_tiles(
    strokes: &[VectorStroke],
    lock_alpha: bool,
) -> HashMap<TileCoord, TileBuffer> {
    let mut scratch: HashMap<TileCoord, TileBuffer> = HashMap::new();
    for stroke in strokes {
        let mut preset = preset_for_vector_stroke(stroke);
        preset.pressure_size.max = 2.5;
        let stroke_lock_alpha = lock_alpha || stroke.lock_alpha();
        let samples = evaluate_vector_stroke_samples(&stroke.points, 6);
        let mut dg = DabGenerator::new();
        dg.begin_stroke();
        for (i, pt) in samples.iter().enumerate() {
            let sp = StrokePoint {
                x: pt.x,
                y: pt.y,
                pressure: pt.pressure,
                tilt_x: pt.tilt_x,
                tilt_y: pt.tilt_y,
                time_ms: (i as f64) * 4.0,
            };
            for dab in dg.add_point(&preset, stroke.color, sp) {
                for coord in touched_tiles_for_dab(&dab) {
                    let buf = scratch.entry(coord).or_default();
                    rasterize_dab_into_tile(buf, coord, &dab, false, stroke_lock_alpha);
                }
            }
        }
        for dab in dg.finish_stroke(&preset, stroke.color) {
            for coord in touched_tiles_for_dab(&dab) {
                let buf = scratch.entry(coord).or_default();
                rasterize_dab_into_tile(buf, coord, &dab, false, stroke_lock_alpha);
            }
        }
    }
    scratch
}

fn point_segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> (f32, f32) {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len2 = dx * dx + dy * dy;
    if len2 <= 1e-8 {
        return ((p[0] - a[0]).hypot(p[1] - a[1]), 0.0);
    }
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0);
    let proj_x = a[0] + dx * t;
    let proj_y = a[1] + dy * t;
    ((p[0] - proj_x).hypot(p[1] - proj_y), t)
}

fn extrapolate_vp(anchor: VectorPoint, neighbor: VectorPoint) -> VectorPoint {
    VectorPoint {
        x: 2.0 * anchor.x - neighbor.x,
        y: 2.0 * anchor.y - neighbor.y,
        pressure: anchor.pressure,
        tilt_x: anchor.tilt_x,
        tilt_y: anchor.tilt_y,
    }
}

fn catmull_rom_xy(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], p3: [f32; 2], t: f32) -> [f32; 2] {
    let t2 = t * t;
    let t3 = t2 * t;
    let x = 0.5
        * ((2.0 * p1[0])
            + (-p0[0] + p2[0]) * t
            + (2.0 * p0[0] - 5.0 * p1[0] + 4.0 * p2[0] - p3[0]) * t2
            + (-p0[0] + 3.0 * p1[0] - 3.0 * p2[0] + p3[0]) * t3);
    let y = 0.5
        * ((2.0 * p1[1])
            + (-p0[1] + p2[1]) * t
            + (2.0 * p0[1] - 5.0 * p1[1] + 4.0 * p2[1] - p3[1]) * t2
            + (-p0[1] + 3.0 * p1[1] - 3.0 * p2[1] + p3[1]) * t3);
    [x, y]
}
