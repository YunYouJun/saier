use std::collections::BTreeMap;
use std::sync::Arc;

use saier_brush::{
    rasterize_vector_strokes_to_tiles, sample_catmull_rom, vectorize_rgba_to_strokes,
    vectorize_tiles_to_strokes, PressureEnvelope, VectorizeOptions,
};
use saier_scene::{RectU32, TilePool, VectorPoint, VectorStroke};

fn make_rgba(w: u32, h: u32) -> Vec<u8> {
    vec![0u8; (w * h * 4) as usize]
}

fn paint_disk(rgba: &mut [u8], w: u32, h: u32, cx: f32, cy: f32, radius: f32) {
    let x0 = (cx - radius - 1.0).floor().max(0.0) as u32;
    let x1 = (cx + radius + 1.0).ceil().min((w - 1) as f32) as u32;
    let y0 = (cy - radius - 1.0).floor().max(0.0) as u32;
    let y1 = (cy + radius + 1.0).ceil().min((h - 1) as f32) as u32;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let d = ((x as f32 + 0.5) - cx).hypot((y as f32 + 0.5) - cy);
            if d <= radius {
                let idx = ((y * w + x) * 4) as usize;
                rgba[idx] = 0;
                rgba[idx + 1] = 0;
                rgba[idx + 2] = 0;
                rgba[idx + 3] = 255;
            }
        }
    }
}

fn paint_segment(rgba: &mut [u8], w: u32, h: u32, p0: [f32; 2], p1: [f32; 2], radius: f32) {
    let dist = (p1[0] - p0[0]).hypot(p1[1] - p0[1]);
    let steps = (dist * 2.0).ceil().max(1.0) as usize;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let x = p0[0] + (p1[0] - p0[0]) * t;
        let y = p0[1] + (p1[1] - p0[1]) * t;
        paint_disk(rgba, w, h, x, y, radius);
    }
}

fn point_to_segment_dist(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len_sq = dx * dx + dy * dy;
    if len_sq <= 1e-8 {
        return (p[0] - a[0]).hypot(p[1] - a[1]);
    }
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len_sq).clamp(0.0, 1.0);
    (p[0] - (a[0] + t * dx)).hypot(p[1] - (a[1] + t * dy))
}

#[test]
fn straight_horizontal_and_diagonal_lines_recover_clean_strokes() {
    // 1. Horizontal line: (10.5, 30.5) -> (90.5, 30.5), width 3px (radius 1.5)
    let w = 100;
    let h = 60;
    let mut rgba = make_rgba(w, h);
    paint_segment(&mut rgba, w, h, [10.5, 30.5], [90.5, 30.5], 1.5);

    let res = vectorize_rgba_to_strokes(&rgba, w, h, &VectorizeOptions::default());
    assert_eq!(res.strokes.len(), 1, "expected 1 horizontal stroke");
    let s = &res.strokes[0];
    assert!(
        (s.width - 3.0).abs() <= 1.5,
        "expected width ~3.0, got {}",
        s.width
    );
    let first = s.points.first().unwrap();
    let last = s.points.last().unwrap();
    let e0 = (first.x - 10.5)
        .hypot(first.y - 30.5)
        .min((first.x - 90.5).hypot(first.y - 30.5));
    let e1 = (last.x - 90.5)
        .hypot(last.y - 30.5)
        .min((last.x - 10.5).hypot(last.y - 30.5));
    assert!(e0 <= 1.5, "start endpoint error too high: {e0}");
    assert!(e1 <= 1.5, "end endpoint error too high: {e1}");
    for pt in s.points.iter() {
        let d = point_to_segment_dist([pt.x, pt.y], [10.5, 30.5], [90.5, 30.5]);
        assert!(d <= 1.5, "point deviated from horizontal line by {d}px");
    }

    // 2. Diagonal line: (12.5, 12.5) -> (88.5, 88.5), width 7px (radius 3.5)
    let w2 = 100;
    let h2 = 100;
    let mut rgba2 = make_rgba(w2, h2);
    paint_segment(&mut rgba2, w2, h2, [12.5, 12.5], [88.5, 88.5], 3.5);

    let res2 = vectorize_rgba_to_strokes(&rgba2, w2, h2, &VectorizeOptions::default());
    assert_eq!(res2.strokes.len(), 1, "expected 1 diagonal stroke");
    let s2 = &res2.strokes[0];
    assert!(
        (s2.width - 7.0).abs() <= 1.5,
        "expected diagonal width ~7.0, got {}",
        s2.width
    );
    for pt in s2.points.iter() {
        let d = point_to_segment_dist([pt.x, pt.y], [12.5, 12.5], [88.5, 88.5]);
        assert!(d <= 1.5, "point deviated from diagonal line by {d}px");
    }
}

#[test]
fn tapered_variable_pressure_stroke_recovers_higher_middle_pressure() {
    let control = vec![[24.0, 64.0], [96.0, 64.0], [168.0, 64.0]];
    let pts = sample_catmull_rom(&control, 12, PressureEnvelope::TaperBoth { min_end: 0.15 });
    let src_stroke = VectorStroke {
        id: 1,
        brush_preset_id: "pen".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width: 14.0,
        opacity: None,
        style: None,
        points: Arc::new(pts),
    };

    let tile_map = rasterize_vector_strokes_to_tiles(&[src_stroke], false);
    let mut pool = TilePool::new();
    let mut tiles = BTreeMap::new();
    for (coord, buf) in tile_map {
        let id = pool.insert(buf).expect("tile insert");
        tiles.insert(coord, id);
    }

    let roi = RectU32::new(0, 0, 200, 128);
    let res = vectorize_tiles_to_strokes(&tiles, &pool, roi, &VectorizeOptions::default());
    assert_eq!(res.strokes.len(), 1, "expected 1 recovered tapered stroke");

    let rec = &res.strokes[0];
    assert!(
        rec.points.len() >= 3,
        "expected >= 3 points in tapered stroke"
    );
    let p_start = rec.points.first().unwrap().pressure;
    let p_end = rec.points.last().unwrap().pressure;
    let p_mid = rec
        .points
        .iter()
        .map(|p| p.pressure)
        .fold(0.0_f32, f32::max);

    assert!(
        p_mid > p_start + 0.20 && p_mid > p_end + 0.20,
        "expected middle pressure ({p_mid}) to be significantly higher than endpoints ({p_start}, {p_end})"
    );
}

#[test]
fn x_crossing_merges_into_two_continuous_strokes() {
    let w = 100;
    let h = 100;
    let mut rgba = make_rgba(w, h);
    paint_segment(&mut rgba, w, h, [15.0, 15.0], [85.0, 85.0], 2.5);
    paint_segment(&mut rgba, w, h, [85.0, 15.0], [15.0, 85.0], 2.5);

    let res = vectorize_rgba_to_strokes(&rgba, w, h, &VectorizeOptions::default());
    assert!(
        res.merged_junctions >= 1,
        "expected merged_junctions >= 1, got {}",
        res.merged_junctions
    );
    assert_eq!(
        res.strokes.len(),
        2,
        "expected X-crossing to merge into 2 continuous strokes, got {}: {:?}",
        res.strokes.len(),
        res.strokes
            .iter()
            .map(|s| (s.points.first(), s.points.last(), s.points.len()))
            .collect::<Vec<_>>()
    );
}

#[test]
fn closed_circle_traces_loop_with_high_reraster_overlap() {
    let w = 128;
    let h = 128;
    let mut rgba = make_rgba(w, h);
    let cx = 64.0_f32;
    let cy = 64.0_f32;
    let r = 34.0_f32;
    let steps = 180;
    for i in 0..steps {
        let a0 = (i as f32 / steps as f32) * std::f32::consts::TAU;
        let a1 = ((i + 1) as f32 / steps as f32) * std::f32::consts::TAU;
        paint_segment(
            &mut rgba,
            w,
            h,
            [cx + r * a0.cos(), cy + r * a0.sin()],
            [cx + r * a1.cos(), cy + r * a1.sin()],
            2.5,
        );
    }

    let opts = VectorizeOptions::default();
    let res = vectorize_rgba_to_strokes(&rgba, w, h, &opts);
    assert_eq!(res.strokes.len(), 1, "expected 1 closed loop stroke");
    let stroke = &res.strokes[0];
    let first = stroke.points.first().unwrap();
    let last = stroke.points.last().unwrap();
    let gap = (first.x - last.x).hypot(first.y - last.y);
    assert!(
        gap <= 2.5,
        "expected closed loop endpoints near each other, gap={gap}"
    );

    // Re-rasterize and compute IoU against original foreground mask.
    let reraster = rasterize_vector_strokes_to_tiles(std::slice::from_ref(stroke), false);
    let mut inter = 0usize;
    let mut union = 0usize;
    for y in 0..h {
        for x in 0..w {
            let orig_fg = rgba[((y * w + x) * 4 + 3) as usize] >= 32;
            let coord = saier_scene::TileCoord { x: 0, y: 0 };
            let re_fg = reraster
                .get(&coord)
                .is_some_and(|buf| buf.get_pixel(x, y)[3] >= 8000);
            if orig_fg && re_fg {
                inter += 1;
            }
            if orig_fg || re_fg {
                union += 1;
            }
        }
    }
    let iou = inter as f32 / union.max(1) as f32;
    assert!(
        iou >= 0.65,
        "expected high IoU for re-rasterized circle, got {iou}"
    );
}

#[test]
fn sharp_l_corner_sets_corner_flag() {
    let w = 100;
    let h = 100;
    let mut rgba = make_rgba(w, h);
    paint_segment(&mut rgba, w, h, [20.0, 20.0], [20.0, 80.0], 2.5);
    paint_segment(&mut rgba, w, h, [20.0, 80.0], [80.0, 80.0], 2.5);

    let res = vectorize_rgba_to_strokes(&rgba, w, h, &VectorizeOptions::default());
    assert_eq!(res.strokes.len(), 1, "expected 1 L-corner stroke");
    let corners: Vec<&VectorPoint> = res.strokes[0].points.iter().filter(|p| p.corner).collect();
    assert!(
        !corners.is_empty(),
        "expected at least one corner=true vertex at sharp 90-degree bend"
    );
    let near_corner = corners
        .iter()
        .any(|p| (p.x - 20.0).hypot(p.y - 80.0) <= 4.0);
    assert!(
        near_corner,
        "expected corner=true near (20, 80), got {corners:?}"
    );
}

#[test]
fn vectorize_is_bit_deterministic() {
    let w = 100;
    let h = 100;
    let mut rgba = make_rgba(w, h);
    paint_segment(&mut rgba, w, h, [10.0, 20.0], [90.0, 80.0], 2.5);
    paint_segment(&mut rgba, w, h, [15.0, 85.0], [85.0, 15.0], 2.0);

    let opts = VectorizeOptions::default();
    let r1 = vectorize_rgba_to_strokes(&rgba, w, h, &opts);
    let r2 = vectorize_rgba_to_strokes(&rgba, w, h, &opts);
    assert_eq!(r1, r2);
}

#[test]
fn empty_and_dust_inputs_return_zero_strokes() {
    let empty_res = vectorize_rgba_to_strokes(&[], 0, 0, &VectorizeOptions::default());
    assert!(empty_res.strokes.is_empty());
    assert_eq!(empty_res.foreground_pixels, 0);

    // 1x1 / 2x2 dust speckles below min_stroke_length_px
    let w = 40;
    let h = 40;
    let mut rgba = make_rgba(w, h);
    paint_disk(&mut rgba, w, h, 10.0, 10.0, 1.0);
    paint_disk(&mut rgba, w, h, 28.0, 28.0, 0.8);

    let res = vectorize_rgba_to_strokes(&rgba, w, h, &VectorizeOptions::default());
    assert!(
        res.strokes.is_empty(),
        "expected dust speckles to be filtered out"
    );
}

#[test]
fn painterly_ordering_places_longer_strokes_before_short_details() {
    let w = 160;
    let h = 120;
    let mut rgba = make_rgba(w, h);
    // Short detail stroke (length ~14px)
    paint_segment(&mut rgba, w, h, [20.0, 20.0], [34.0, 20.0], 2.0);
    // Long outer contour (length ~120px)
    paint_segment(&mut rgba, w, h, [15.0, 90.0], [135.0, 90.0], 2.0);
    // Medium stroke (length ~50px)
    paint_segment(&mut rgba, w, h, [40.0, 55.0], [90.0, 55.0], 2.0);

    let res = vectorize_rgba_to_strokes(&rgba, w, h, &VectorizeOptions::default());
    assert_eq!(res.strokes.len(), 3, "expected 3 strokes");

    let spans: Vec<f32> = res
        .strokes
        .iter()
        .map(|s| {
            let a = s.points.first().unwrap();
            let b = s.points.last().unwrap();
            (b.x - a.x).hypot(b.y - a.y)
        })
        .collect();
    assert!(
        spans[0] > spans[1] && spans[1] > spans[2],
        "expected descending painterly order by length, got spans {spans:?}"
    );
    assert_eq!(res.strokes[0].id, 1);
    assert_eq!(res.strokes[1].id, 2);
    assert_eq!(res.strokes[2].id, 3);
}

#[test]
fn zero_alpha_threshold_still_excludes_transparent_and_budget_rejects_oversized_roi() {
    let w = 64u32;
    let h = 64u32;
    let rgba = vec![0u8; (w * h * 4) as usize];
    let opts = VectorizeOptions {
        alpha_threshold: 0,
        use_luminance: false,
        ..Default::default()
    };
    let res = saier_brush::try_vectorize_rgba_to_strokes(&rgba, w, h, &opts)
        .expect("small blank ROI succeeds");
    assert_eq!(res.foreground_pixels, 0);
    assert!(res.strokes.is_empty());

    // Oversized ROI must be rejected before dense buffer allocation.
    let err = saier_brush::try_vectorize_rgba_to_strokes(&[], 8192, 8192, &opts)
        .expect_err("oversized ROI should exceed pixel budget");
    assert!(matches!(
        err,
        saier_brush::VectorizeError::PixelBudgetExceeded { .. }
    ));
}

#[test]
fn opaque_white_paper_is_excluded_from_ink_detection() {
    let (w, h) = (64, 64);
    let mut rgba = vec![255; (w * h * 4) as usize];
    paint_segment(&mut rgba, w, h, [12.0, 30.0], [50.0, 30.0], 1.5);
    let opts = VectorizeOptions {
        auto_detect_opaque_background: true,
        ..Default::default()
    };
    let result = vectorize_rgba_to_strokes(&rgba, w, h, &opts);
    assert_eq!(result.strokes.len(), 1);
    assert!(result.foreground_pixels < 200);
    assert!(result.strokes[0]
        .points
        .iter()
        .all(|point| (point.y - 30.0).abs() < 2.0));
}

#[test]
fn dense_silhouette_exhausts_thinning_budget_without_tracing_partial_skeleton() {
    let (w, h) = (1024, 1024);
    let rgba = [0, 0, 0, 255].repeat((w * h) as usize);
    let err = saier_brush::try_vectorize_rgba_to_strokes(&rgba, w, h, &VectorizeOptions::default())
        .unwrap_err();
    assert_eq!(err, saier_brush::VectorizeError::ThinningBudgetExceeded);
}
