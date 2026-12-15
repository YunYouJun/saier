use std::collections::HashMap;

use saier_scene::{
    TileBuffer, TileCoord, VectorPoint, VectorPressureCurve, VectorStroke, VectorStrokeTip,
    TILE_SIZE,
};

use crate::input::{PressureCurve, StrokePoint};
use crate::stroke::{
    rasterize_dab_into_tile_with_version, touched_tile_range_for_dab, BrushDab, BrushPreset,
    DabGenerator,
};
use crate::texture::{BrushTextureKind, CustomBrushTexture, CustomBrushTip};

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

fn valid_ctrl_point(anchor: VectorPoint, offset: Option<[f32; 2]>) -> Option<[f32; 2]> {
    let [dx, dy] = offset?;
    (dx.is_finite() && dy.is_finite()).then_some([anchor.x + dx, anchor.y + dy])
}

/// Returns the Catmull-Rom `(p0_xy, p3_xy)` stencil neighbors for span `points[seg] -> points[seg + 1]`.
pub(crate) fn vector_span_ctrl_points(points: &[VectorPoint], seg: usize) -> ([f32; 2], [f32; 2]) {
    let n = points.len();
    let p1 = points[seg];
    let p2 = points[seg + 1];
    let p0 = if p1.corner {
        let ep = extrapolate_vp(p1, p2);
        [ep.x, ep.y]
    } else if let Some(ctrl) = valid_ctrl_point(p1, p1.out_ctrl_offset) {
        ctrl
    } else if seg == 0 {
        let ep = extrapolate_vp(points[0], points[1]);
        [ep.x, ep.y]
    } else {
        [points[seg - 1].x, points[seg - 1].y]
    };
    let p3 = if p2.corner {
        let ep = extrapolate_vp(p2, p1);
        [ep.x, ep.y]
    } else if let Some(ctrl) = valid_ctrl_point(p2, p2.in_ctrl_offset) {
        ctrl
    } else if seg + 2 < n {
        [points[seg + 2].x, points[seg + 2].y]
    } else {
        let ep = extrapolate_vp(points[n - 1], points[n - 2]);
        [ep.x, ep.y]
    };
    (p0, p3)
}

/// Evaluates sampled points along a single control-point span `points[seg] -> points[seg + 1]`.
pub(crate) fn evaluate_vector_span_samples(
    points: &[VectorPoint],
    seg: usize,
    subdivisions_per_segment: usize,
) -> Vec<VectorPoint> {
    let n = points.len();
    debug_assert!(seg + 1 < n);
    let p1 = points[seg];
    let p2 = points[seg + 1];
    let has_span_offsets = p1.out_ctrl_offset.is_some() || p2.in_ctrl_offset.is_some();
    if (n < 3 && !has_span_offsets) || subdivisions_per_segment <= 1 {
        return vec![p1, p2];
    }
    let subs = subdivisions_per_segment;
    let seg_corner_both = p1.corner && p2.corner;
    let (p0, p3) = vector_span_ctrl_points(points, seg);

    let mut out = Vec::with_capacity(subs + 1);
    for step in 0..=subs {
        let t = (step as f32) / (subs as f32);
        let [x, y] = if seg_corner_both {
            [p1.x + (p2.x - p1.x) * t, p1.y + (p2.y - p1.y) * t]
        } else {
            catmull_rom_xy(p0, [p1.x, p1.y], [p2.x, p2.y], p3, t)
        };
        let smooth_t = t * t * (3.0 - 2.0 * t);
        out.push(VectorPoint {
            x,
            y,
            pressure: (p1.pressure + (p2.pressure - p1.pressure) * smooth_t).max(0.02),
            tilt_x: p1.tilt_x + (p2.tilt_x - p1.tilt_x) * t,
            tilt_y: p1.tilt_y + (p2.tilt_y - p1.tilt_y) * t,
            corner: false,
            in_ctrl_offset: None,
            out_ctrl_offset: None,
        });
    }
    out
}

/// Evaluates smooth Catmull-Rom sampled points along `stroke`, preserving per-anchor pressure.
#[must_use]
pub fn evaluate_vector_stroke_samples(
    points: &[VectorPoint],
    subdivisions_per_segment: usize,
) -> Vec<VectorPoint> {
    let n = points.len();
    let has_ctrl_offsets = points
        .iter()
        .any(|p| p.in_ctrl_offset.is_some() || p.out_ctrl_offset.is_some());
    if (n < 3 && !has_ctrl_offsets) || n < 2 || subdivisions_per_segment <= 1 {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity((n - 1) * subdivisions_per_segment + 1);
    for seg in 0..(n - 1) {
        let start_step = usize::from(seg > 0);
        out.extend(
            evaluate_vector_span_samples(points, seg, subdivisions_per_segment)
                .into_iter()
                .skip(start_step),
        );
    }
    out
}

fn pressure_curve_from_vector(curve: &VectorPressureCurve, max_cap: f32) -> PressureCurve {
    let gamma = if curve.gamma.is_finite() {
        curve.gamma.clamp(0.05, 8.0)
    } else {
        1.0
    };
    let min = if curve.min.is_finite() {
        curve.min.clamp(0.0, max_cap)
    } else {
        0.0
    };
    let max = if curve.max.is_finite() {
        curve.max.clamp(0.0, max_cap)
    } else {
        1.0_f32.min(max_cap)
    };
    let points = curve.points.as_ref().and_then(|pts| {
        let mut clean: Vec<[f32; 2]> = pts
            .iter()
            .filter(|p| p[0].is_finite() && p[1].is_finite())
            .map(|p| [p[0].clamp(0.0, 1.0), p[1].clamp(0.0, 1.0)])
            .collect();
        clean.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let clean = crate::input::resample_sorted_curve_points(clean, 256);
        (!clean.is_empty()).then_some(clean)
    });
    PressureCurve {
        gamma,
        min,
        max,
        s_curve: curve.s_curve,
        ease_out: curve.ease_out,
        points,
    }
}

/// Reconstructs the exact [`BrushPreset`] (including style overrides) for a [`VectorStroke`].
#[must_use]
pub fn preset_for_vector_stroke(stroke: &VectorStroke) -> BrushPreset {
    let radius = if stroke.width.is_finite() {
        (stroke.width * 0.5).max(0.5)
    } else {
        0.5
    };
    let stamp_v2 = stroke.style.as_ref().is_some_and(|s| s.stamp_v2);
    let mut preset = if !stamp_v2
        && matches!(
            stroke.brush_preset_id.as_str(),
            "blur"
                | "sai2_blur"
                | "sai2-blur"
                | "smudge"
                | "sai2_smudge"
                | "sai2-smudge"
                | "binary"
                | "binary_pen"
                | "binary-pen"
                | "sai2_pencil"
                | "sai2-pencil"
                | "sai2_marker"
                | "sai2-marker"
                | "sai2_airbrush"
                | "sai2-airbrush"
        ) {
        let mut pen = BrushPreset::default_pen(radius);
        pen.id = stroke.brush_preset_id.clone();
        pen
    } else {
        BrushPreset::from_id(&stroke.brush_preset_id, radius)
    };
    if stamp_v2 {
        preset.base_radius = radius;
    } else {
        preset.legacy_dab_radius = true;
    }
    if let Some(op) = stroke.opacity {
        preset.opacity = op.clamp(0.0, 1.0);
    }
    let has_v2_tilt = stroke.style.as_ref().is_some_and(|s| {
        s.tilt_dynamics_v2
            || s.tilt_size.is_some()
            || s.tilt_roundness.is_some()
            || s.tilt_angle_follow.is_some()
            || s.tilt_scatter.is_some()
            || s.tilt_texture_density.is_some()
    });
    if !has_v2_tilt {
        preset.legacy_tilt = true;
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
        if let Some(follow) = style.angle_follow {
            preset.angle_follow = follow;
        }
        if let Some(v) = style.tilt_size.filter(|v| v.is_finite()) {
            preset.tilt_size = v.clamp(0.0, 2.0);
        }
        if let Some(v) = style.tilt_roundness.filter(|v| v.is_finite()) {
            preset.tilt_roundness = v.clamp(0.0, 1.0);
        }
        if let Some(v) = style.tilt_angle_follow.filter(|v| v.is_finite()) {
            preset.tilt_angle_follow = v.clamp(0.0, 1.0);
        }
        if let Some(v) = style.tilt_scatter.filter(|v| v.is_finite()) {
            preset.tilt_scatter = v.clamp(0.0, 2.0);
        }
        if let Some(v) = style.tilt_texture_density.filter(|v| v.is_finite()) {
            preset.tilt_texture_density = v.clamp(0.0, 1.0);
        }
        if let Some(binary_mode) = style.binary_mode {
            preset.binary_mode = binary_mode;
        }
        if let Some(curve) = &style.pressure_size {
            preset.pressure_size = pressure_curve_from_vector(curve, 5.0);
        }
        if let Some(curve) = &style.pressure_opacity {
            preset.pressure_opacity = pressure_curve_from_vector(curve, 1.0);
        }
    }
    if preset.binary_mode
        && matches!(
            stroke.brush_preset_id.as_str(),
            "binary" | "binary_pen" | "binary-pen"
        )
    {
        preset.hardness = 1.0;
        preset.texture_kind = BrushTextureKind::None;
        if !stroke
            .style
            .as_ref()
            .is_some_and(|s| s.custom_texture.is_some())
        {
            preset.texture_strength = 0.0;
        }
    }
    preset
}

/// Resource limits enforced by [`rasterize_vector_strokes_to_tiles_bounded`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct VectorRasterLimits {
    /// Maximum number of `256x256` tiles that may be allocated.
    pub max_tiles: usize,
    /// Maximum cumulative dab-tile pixel visits allowed across all dabs.
    pub max_work_pixels: u64,
    /// Optional inclusive `(min_tx, min_ty, max_tx, max_ty)` tile bounds.
    pub allowed_tile_bounds: Option<(i32, i32, i32, i32)>,
    /// Optional subset of tile bounds that are allocated and painted while
    /// preserving dab placement over `allowed_tile_bounds`.
    pub emit_tile_bounds: Option<(i32, i32, i32, i32)>,
}

impl VectorRasterLimits {
    /// Limits conversion to the destination canvas and at most 256 MiB of scratch tiles.
    #[must_use]
    pub fn for_lineart_conversion(width: u32, height: u32) -> Self {
        Self {
            max_tiles: 512,
            max_work_pixels: 128_000_000,
            allowed_tile_bounds: Some((
                0,
                0,
                (width.saturating_sub(1) / TILE_SIZE) as i32,
                (height.saturating_sub(1) / TILE_SIZE) as i32,
            )),
            emit_tile_bounds: None,
        }
    }
}

impl Default for VectorRasterLimits {
    fn default() -> Self {
        Self {
            max_tiles: usize::MAX,
            max_work_pixels: u64::MAX,
            allowed_tile_bounds: None,
            emit_tile_bounds: None,
        }
    }
}

/// Error returned when [`rasterize_vector_strokes_to_tiles_bounded`] exceeds a resource budget.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum VectorRasterBudgetError {
    /// Exceeded `max_tiles` (attempted tile count).
    TileLimitExceeded(usize),
    /// Exceeded `max_work_pixels` (cumulative pixel visits).
    WorkLimitExceeded(u64),
}

/// Deterministically rasterizes a slice of [`VectorStroke`]s into cached `256x256` tiles.
#[must_use]
pub fn rasterize_vector_strokes_to_tiles(
    strokes: &[VectorStroke],
    lock_alpha: bool,
) -> HashMap<TileCoord, TileBuffer> {
    rasterize_vector_strokes_to_tiles_bounded(strokes, lock_alpha, VectorRasterLimits::default())
        .unwrap_or_default()
}

/// Deterministically rasterizes `strokes` into cached `256x256` tiles while enforcing
/// tile allocation, cumulative dab pixel work, and optional tile-coordinate bounds.
pub fn rasterize_vector_strokes_to_tiles_bounded(
    strokes: &[VectorStroke],
    lock_alpha: bool,
    limits: VectorRasterLimits,
) -> Result<HashMap<TileCoord, TileBuffer>, VectorRasterBudgetError> {
    let mut scratch: HashMap<TileCoord, TileBuffer> = HashMap::new();
    let mut work_pixels = 0u64;

    for stroke in strokes {
        let stamp_v2 = stroke.style.as_ref().is_some_and(|s| s.stamp_v2);
        let mut preset = preset_for_vector_stroke(stroke);
        let samples = evaluate_vector_stroke_samples(&stroke.points, 6);
        if stroke
            .style
            .as_ref()
            .and_then(|s| s.pressure_size.as_ref())
            .is_none()
        {
            preset.pressure_size.max = stroke
                .style
                .as_ref()
                .and_then(|s| s.pressure_size_max)
                .filter(|v| v.is_finite() && *v > 0.0)
                .map_or(2.5, |v| v.clamp(0.1, 5.0));
        }
        let tip = stroke.style.as_ref().and_then(|style| style.tip.as_ref());
        let bitmap = match tip {
            Some(VectorStrokeTip::Bitmap {
                width,
                height,
                alpha,
            }) => CustomBrushTip::new("", "", *width, *height, alpha.as_ref().clone()),
            _ => None,
        };
        let tip = match tip {
            Some(VectorStrokeTip::Builtin { id }) => CustomBrushTip::builtin_by_id_cached(id),
            _ => bitmap.as_ref(),
        };
        let custom_tex = stroke
            .style
            .as_ref()
            .and_then(|s| s.custom_texture.as_ref())
            .and_then(|t| CustomBrushTexture::new("", t.width, t.height, t.alpha.as_ref().clone()));
        let stroke_lock_alpha = lock_alpha || stroke.lock_alpha();
        let tip_pad = if tip.is_some() { 1.45 } else { 1.0 };
        let has_tilt = stroke
            .points
            .iter()
            .any(|p| p.tilt_x.abs() > 1e-4 || p.tilt_y.abs() > 1e-4);
        let tilt_radius_mult = if !has_tilt {
            1.0
        } else if preset.legacy_tilt {
            1.65
        } else {
            1.0 + preset.tilt_size.clamp(0.0, 2.0)
        };
        let max_scatter = (preset.scatter.clamp(0.0, 4.0)
            + if has_tilt && !preset.legacy_tilt {
                preset.tilt_scatter.clamp(0.0, 2.0)
            } else {
                0.0
            })
        .clamp(0.0, 4.0);
        let max_dab_pad = (preset.base_radius
            * preset
                .pressure_size
                .max
                .max(preset.pressure_size.min)
                .max(1.0)
            * tilt_radius_mult
            * (tip_pad + max_scatter)
            + 4.0) as f64;
        let px_bounds = limits
            .allowed_tile_bounds
            .map(|(min_tx, min_ty, max_tx, max_ty)| {
                let tile_f = TILE_SIZE as f64;
                (
                    f64::from(min_tx) * tile_f - max_dab_pad,
                    f64::from(min_ty) * tile_f - max_dab_pad,
                    f64::from(max_tx.saturating_add(1)) * tile_f + max_dab_pad,
                    f64::from(max_ty.saturating_add(1)) * tile_f + max_dab_pad,
                )
            });

        let mut dg = DabGenerator::new();
        let mut active = false;
        let mut prev_pt: Option<VectorPoint> = None;

        for (i, pt) in samples.iter().enumerate() {
            if !pt.x.is_finite() || !pt.y.is_finite() {
                if active {
                    emit_stroke_dabs(
                        dg.finish_stroke(&preset, stroke.color),
                        &mut scratch,
                        &mut work_pixels,
                        limits,
                        stroke_lock_alpha,
                        tip,
                        custom_tex.as_ref(),
                        stamp_v2,
                    )?;
                    active = false;
                }
                prev_pt = None;
                continue;
            }

            if let Some(bounds) = px_bounds {
                if let Some(prev) = prev_pt {
                    if let Some((t0, t1)) = clip_segment_to_aabb(
                        [f64::from(prev.x), f64::from(prev.y)],
                        [f64::from(pt.x), f64::from(pt.y)],
                        bounds,
                    ) {
                        if t0 > 0.0 || !active {
                            if active {
                                emit_stroke_dabs(
                                    dg.finish_stroke(&preset, stroke.color),
                                    &mut scratch,
                                    &mut work_pixels,
                                    limits,
                                    stroke_lock_alpha,
                                    tip,
                                    custom_tex.as_ref(),
                                    stamp_v2,
                                )?;
                            }
                            dg.begin_stroke();
                            active = true;
                            let entry = interpolate_stroke_point(
                                &prev,
                                pt,
                                t0 as f32,
                                ((i - 1) as f64 + t0) * 4.0,
                            );
                            emit_stroke_dabs(
                                dg.add_point(&preset, stroke.color, entry),
                                &mut scratch,
                                &mut work_pixels,
                                limits,
                                stroke_lock_alpha,
                                tip,
                                custom_tex.as_ref(),
                                stamp_v2,
                            )?;
                        }
                        let exit = interpolate_stroke_point(
                            &prev,
                            pt,
                            t1 as f32,
                            ((i - 1) as f64 + t1) * 4.0,
                        );
                        emit_stroke_dabs(
                            dg.add_point(&preset, stroke.color, exit),
                            &mut scratch,
                            &mut work_pixels,
                            limits,
                            stroke_lock_alpha,
                            tip,
                            custom_tex.as_ref(),
                            stamp_v2,
                        )?;
                        if t1 < 1.0 {
                            emit_stroke_dabs(
                                dg.finish_stroke(&preset, stroke.color),
                                &mut scratch,
                                &mut work_pixels,
                                limits,
                                stroke_lock_alpha,
                                tip,
                                custom_tex.as_ref(),
                                stamp_v2,
                            )?;
                            active = false;
                        }
                    } else if active {
                        emit_stroke_dabs(
                            dg.finish_stroke(&preset, stroke.color),
                            &mut scratch,
                            &mut work_pixels,
                            limits,
                            stroke_lock_alpha,
                            tip,
                            custom_tex.as_ref(),
                            stamp_v2,
                        )?;
                        active = false;
                    }
                    prev_pt = Some(*pt);
                    continue;
                } else if samples.len() == 1 {
                    let x = f64::from(pt.x);
                    let y = f64::from(pt.y);
                    if x < bounds.0 || x > bounds.2 || y < bounds.1 || y > bounds.3 {
                        prev_pt = Some(*pt);
                        continue;
                    }
                } else {
                    // Wait for the first segment [0 -> 1] so out-of-bounds single points
                    // don't emit a cross-canvas segment on extreme coordinates.
                    prev_pt = Some(*pt);
                    continue;
                }
            }

            if !active {
                dg.begin_stroke();
                active = true;
            }
            let sp = StrokePoint {
                x: pt.x,
                y: pt.y,
                pressure: pt.pressure.clamp(0.0, 1.0),
                tilt_x: pt.tilt_x,
                tilt_y: pt.tilt_y,
                time_ms: (i as f64) * 4.0,
            };
            emit_stroke_dabs(
                dg.add_point(&preset, stroke.color, sp),
                &mut scratch,
                &mut work_pixels,
                limits,
                stroke_lock_alpha,
                tip,
                custom_tex.as_ref(),
                stamp_v2,
            )?;
            prev_pt = Some(*pt);
        }

        if active {
            emit_stroke_dabs(
                dg.finish_stroke(&preset, stroke.color),
                &mut scratch,
                &mut work_pixels,
                limits,
                stroke_lock_alpha,
                tip,
                custom_tex.as_ref(),
                stamp_v2,
            )?;
        }
    }
    Ok(scratch)
}

#[allow(clippy::too_many_arguments)]
fn emit_stroke_dabs(
    dabs: impl IntoIterator<Item = BrushDab>,
    scratch: &mut HashMap<TileCoord, TileBuffer>,
    work_pixels: &mut u64,
    limits: VectorRasterLimits,
    lock_alpha: bool,
    tip: Option<&CustomBrushTip>,
    custom_texture: Option<&CustomBrushTexture>,
    stamp_v2: bool,
) -> Result<(), VectorRasterBudgetError> {
    let tile_size = i64::from(TILE_SIZE);
    for dab in dabs {
        let rotation_pad = if tip.is_some() && dab.rotation.abs() > 1e-4 {
            1.45
        } else {
            1.0
        };
        let pad = (dab.radius.max(0.5) * rotation_pad).ceil() as i64 + 1;
        let d_min_x = i64::from(dab.x.floor() as i32) - pad;
        let d_max_x = i64::from(dab.x.ceil() as i32) + pad + 1;
        let d_min_y = i64::from(dab.y.floor() as i32) - pad;
        let d_max_y = i64::from(dab.y.ceil() as i32) + pad + 1;
        let (min_tx, max_tx, min_ty, max_ty) = touched_tile_range_for_dab(&dab);
        let (mut left, mut top, mut right, mut bottom) = (min_tx, min_ty, max_tx, max_ty);
        if let Some((al, at, ar, ab)) = limits.allowed_tile_bounds {
            left = left.max(al);
            top = top.max(at);
            right = right.min(ar);
            bottom = bottom.min(ab);
        }
        if let Some((el, et, er, eb)) = limits.emit_tile_bounds {
            left = left.max(el);
            top = top.max(et);
            right = right.min(er);
            bottom = bottom.min(eb);
        }

        let coords = (top..=bottom).flat_map(|y| (left..=right).map(move |x| TileCoord { x, y }));
        for coord in coords {
            if !scratch.contains_key(&coord) && scratch.len() >= limits.max_tiles {
                return Err(VectorRasterBudgetError::TileLimitExceeded(
                    scratch.len().saturating_add(1),
                ));
            }
            let t_x0 = i64::from(coord.x) * tile_size;
            let t_y0 = i64::from(coord.y) * tile_size;
            let ix0 = d_min_x.max(t_x0);
            let ix1 = d_max_x.min(t_x0 + tile_size);
            let iy0 = d_min_y.max(t_y0);
            let iy1 = d_max_y.min(t_y0 + tile_size);
            let area = u64::try_from((ix1 - ix0).max(1) * (iy1 - iy0).max(1)).unwrap_or(1);
            *work_pixels = work_pixels.saturating_add(area);
            if *work_pixels > limits.max_work_pixels {
                return Err(VectorRasterBudgetError::WorkLimitExceeded(*work_pixels));
            }
            let buf = scratch.entry(coord).or_default();
            rasterize_dab_into_tile_with_version(
                buf,
                coord,
                &dab,
                false,
                lock_alpha,
                None,
                custom_texture,
                tip,
                None,
                stamp_v2,
            );
        }
    }
    Ok(())
}

fn interpolate_stroke_point(a: &VectorPoint, b: &VectorPoint, t: f32, time_ms: f64) -> StrokePoint {
    let u = t.clamp(0.0, 1.0);
    StrokePoint {
        x: a.x + (b.x - a.x) * u,
        y: a.y + (b.y - a.y) * u,
        pressure: (a.pressure + (b.pressure - a.pressure) * u).clamp(0.0, 1.0),
        tilt_x: a.tilt_x + (b.tilt_x - a.tilt_x) * u,
        tilt_y: a.tilt_y + (b.tilt_y - a.tilt_y) * u,
        time_ms,
    }
}

fn clip_segment_to_aabb(
    a: [f64; 2],
    b: [f64; 2],
    bounds: (f64, f64, f64, f64),
) -> Option<(f64, f64)> {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let mut t0 = 0.0_f64;
    let mut t1 = 1.0_f64;
    let checks = [
        (-dx, a[0] - bounds.0),
        (dx, bounds.2 - a[0]),
        (-dy, a[1] - bounds.1),
        (dy, bounds.3 - a[1]),
    ];
    for (p, q) in checks {
        if p.abs() <= 1e-12 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return None;
                }
                if r > t0 {
                    t0 = r;
                }
            } else {
                if r < t0 {
                    return None;
                }
                if r < t1 {
                    t1 = r;
                }
            }
        }
    }
    (t0 <= t1).then_some((t0, t1))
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
        corner: false,
        in_ctrl_offset: None,
        out_ctrl_offset: None,
    }
}

/// Splits `stroke` at interior anchor `anchor_idx`, returning `(first_half, second_half)`.
///
/// The first half keeps `stroke.id`; the second half receives `new_stroke_id`.
#[must_use]
pub fn split_vector_stroke_at_anchor(
    stroke: &VectorStroke,
    anchor_idx: usize,
    new_stroke_id: u64,
) -> Option<(VectorStroke, VectorStroke)> {
    if anchor_idx == 0 || anchor_idx + 1 >= stroke.points.len() {
        return None;
    }
    let mut first_pts = stroke.points[..=anchor_idx].to_vec();
    if let Some(last) = first_pts.last_mut() {
        last.out_ctrl_offset = None;
    }
    let mut second_pts = stroke.points[anchor_idx..].to_vec();
    if let Some(first) = second_pts.first_mut() {
        first.in_ctrl_offset = None;
    }
    let first = VectorStroke {
        id: stroke.id,
        brush_preset_id: stroke.brush_preset_id.clone(),
        color: stroke.color,
        width: stroke.width,
        opacity: stroke.opacity,
        style: stroke.style.clone(),
        points: std::sync::Arc::new(first_pts),
    };
    let second = VectorStroke {
        id: new_stroke_id,
        brush_preset_id: stroke.brush_preset_id.clone(),
        color: stroke.color,
        width: stroke.width,
        opacity: stroke.opacity,
        style: stroke.style.clone(),
        points: std::sync::Arc::new(second_pts),
    };
    Some((first, second))
}

/// Joins two strokes `a` and `b` end-to-end into a single [`VectorStroke`], keeping `a`'s identity/style.
///
/// `a_end`: true connects from `a`'s last point (forward), false connects from `a`'s first point (reversed).
/// `b_end`: true connects to `b`'s last point (reversed), false connects to `b`'s first point (forward).
#[must_use]
pub fn join_vector_strokes(
    a: &VectorStroke,
    a_end: bool,
    b: &VectorStroke,
    b_end: bool,
) -> VectorStroke {
    let reverse_pts = |pts: &mut [VectorPoint]| {
        pts.reverse();
        for p in pts {
            std::mem::swap(&mut p.in_ctrl_offset, &mut p.out_ctrl_offset);
        }
    };
    let mut pts_a: Vec<VectorPoint> = (*a.points).clone();
    if !a_end {
        reverse_pts(&mut pts_a);
    }
    let mut pts_b: Vec<VectorPoint> = (*b.points).clone();
    if b_end {
        reverse_pts(&mut pts_b);
    }
    if let (Some(last_a), Some(first_b)) = (pts_a.last_mut(), pts_b.first()) {
        if (last_a.x - first_b.x).hypot(last_a.y - first_b.y) <= 1.0 {
            last_a.corner = last_a.corner || first_b.corner;
            last_a.out_ctrl_offset = first_b.out_ctrl_offset;
            pts_a.extend(pts_b.into_iter().skip(1));
        } else {
            pts_a.extend(pts_b);
        }
    } else {
        pts_a.extend(pts_b);
    }
    VectorStroke {
        id: a.id,
        brush_preset_id: a.brush_preset_id.clone(),
        color: a.color,
        width: a.width,
        opacity: a.opacity,
        style: a.style.clone(),
        points: std::sync::Arc::new(pts_a),
    }
}

/// Deterministically transforms all control points of `stroke` around `origin`.
#[must_use]
pub fn transform_vector_stroke(
    stroke: &VectorStroke,
    origin: [f32; 2],
    dx: f32,
    dy: f32,
    scale_x: f32,
    scale_y: f32,
    rot_rad: f32,
) -> VectorStroke {
    let (sin_r, cos_r) = rot_rad.sin_cos();
    let points = stroke
        .points
        .iter()
        .map(|p| {
            p.map_xy(|px, py| {
                let rx = (px - origin[0]) * scale_x;
                let ry = (py - origin[1]) * scale_y;
                [
                    origin[0] + rx * cos_r - ry * sin_r + dx,
                    origin[1] + rx * sin_r + ry * cos_r + dy,
                ]
            })
        })
        .collect();
    VectorStroke {
        id: stroke.id,
        brush_preset_id: stroke.brush_preset_id.clone(),
        color: stroke.color,
        width: stroke.width,
        opacity: stroke.opacity,
        style: stroke.style.clone(),
        points: std::sync::Arc::new(points),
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
