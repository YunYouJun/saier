use saier_brush::{
    rasterize_dab_into_tile, rasterize_dab_into_tile_with_options, sample_brush_texture,
    sample_catmull_rom, BrushDab, BrushPreset, BrushTextureKind, CustomBrushTexture, DabGenerator,
    PressureEnvelope, SplitMix64, Stabilizer, StabilizerMode, StrokePoint,
};
use saier_scene::{RectU32, SelectionMask, SelectionOp, TileBuffer, TileCoord};

#[test]
fn prng_and_brush_rasterization_are_100_percent_deterministic() {
    let mut rng_a = SplitMix64::new(42);
    let mut rng_b = SplitMix64::new(42);
    assert_eq!(rng_a.next_u64(), rng_b.next_u64());
    assert_eq!(rng_a.next_f32().to_bits(), rng_b.next_f32().to_bits());

    let preset = BrushPreset::default_pen(8.0);
    let points = vec![
        StrokePoint {
            x: 20.0,
            y: 20.0,
            pressure: 0.4,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
        StrokePoint {
            x: 120.0,
            y: 90.0,
            pressure: 0.9,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 8.0,
        },
    ];

    let render_hash = || -> u64 {
        let mut stab = Stabilizer::new(0.5);
        let mut gen = DabGenerator::new();
        gen.begin_stroke();
        let mut tile = TileBuffer::new_empty();
        for &pt in &points {
            let sp = stab.push(pt);
            for dab in gen.add_point(&preset, [0.1, 0.2, 0.8, 1.0], sp) {
                rasterize_dab_into_tile(&mut tile, TileCoord { x: 0, y: 0 }, &dab, false, false);
            }
        }
        for dab in gen.finish_stroke(&preset, [0.1, 0.2, 0.8, 1.0]) {
            rasterize_dab_into_tile(&mut tile, TileCoord { x: 0, y: 0 }, &dab, false, false);
        }
        tile.content_hash()
    };

    let h1 = render_hash();
    let h2 = render_hash();
    assert_eq!(h1, h2);
}

#[test]
fn catmull_rom_fitting_produces_smooth_tapered_stroke() {
    let pts = sample_catmull_rom(
        &[[0.0, 0.0], [50.0, 40.0], [100.0, 10.0]],
        10,
        PressureEnvelope::TaperBoth { min_end: 0.1 },
    );
    assert_eq!(pts.len(), 21);
    assert!((pts.first().unwrap().pressure - 0.1).abs() < 1e-4);
    assert!((pts.last().unwrap().pressure - 0.1).abs() < 1e-4);
    assert!(pts[10].pressure > 0.9);
}

#[test]
fn sai2_dual_mode_stabilizer_smooths_pulls_and_flushes_tail() {
    assert_eq!(Stabilizer::sai2_label(0), "0");
    assert_eq!(Stabilizer::sai2_label(15), "15");
    assert_eq!(Stabilizer::sai2_label(16), "S-1");
    assert_eq!(Stabilizer::sai2_label(20), "S-5");
    assert_eq!(Stabilizer::sai2_label(22), "S-7");

    // Weighted average dampens high-frequency perpendicular oscillation.
    let mut avg = Stabilizer::from_sai2_level(10);
    assert!(matches!(avg.mode(), StabilizerMode::WeightedAverage { .. }));
    let mut max_abs_y = 0.0_f32;
    for i in 0..16 {
        let jitter_y = if i % 2 == 0 { 10.0 } else { -10.0 };
        let out = avg.push(StrokePoint {
            x: (i as f32) * 5.0,
            y: jitter_y,
            pressure: 0.8,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: (i as f64) * 4.0,
        });
        if i > 4 {
            max_abs_y = max_abs_y.max(out.y.abs());
        }
    }
    assert!(
        max_abs_y < 4.5,
        "expected damped oscillation < 4.5, got {max_abs_y}"
    );

    // PullString S-5 absorbs micro-jitter inside radius, then pulls & exposes guide_segment,
    // and flush_tail catches up to the raw endpoint.
    let mut pull = Stabilizer::from_sai2_level(20);
    assert!(matches!(pull.mode(), StabilizerMode::PullString { .. }));
    let start = pull.push(StrokePoint {
        x: 100.0,
        y: 100.0,
        pressure: 0.9,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms: 0.0,
    });
    assert!((start.x - 100.0).abs() < 1e-4);

    // Micro-jitter 5px away stays locked at (100, 100).
    let jitter = pull.push(StrokePoint {
        x: 105.0,
        y: 103.0,
        pressure: 0.9,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms: 4.0,
    });
    assert!((jitter.x - 100.0).abs() < 1e-4);
    assert!((jitter.y - 100.0).abs() < 1e-4);
    assert!(pull.guide_segment().is_some());

    // Drag 80px right: pulls smoothly along x and lags behind cursor by ~radius.
    let pulled = pull.push(StrokePoint {
        x: 180.0,
        y: 100.0,
        pressure: 0.9,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms: 12.0,
    });
    assert!(pulled.x > 105.0 && pulled.x < 170.0);
    assert!(pull.guide_segment().is_some());

    let tail = pull.flush_tail();
    assert!(!tail.is_empty());
    let final_pt = tail.last().unwrap();
    assert!((final_pt.x - 180.0).abs() < 1e-3);
    assert!((final_pt.y - 100.0).abs() < 1e-3);
}

#[test]
fn textured_dabs_and_selection_clipping_are_deterministic() {
    let g1 = sample_brush_texture(BrushTextureKind::PaperGrain, 42, 77, 1.0, 0.7, None);
    let g2 = sample_brush_texture(BrushTextureKind::PaperGrain, 42, 77, 1.0, 0.7, None);
    assert_eq!(g1.to_bits(), g2.to_bits());
    assert!(g1 > 0.0 && g1 <= 1.0);

    let custom = CustomBrushTexture::new("dots", 2, 2, vec![255, 64, 64, 255]).unwrap();
    assert!((custom.sample_tiled(0, 0, 1.0) - 1.0).abs() < 1e-4);
    assert!(custom.sample_tiled(1, 0, 1.0) < 0.35);

    let coord = TileCoord { x: 0, y: 0 };
    let plain_dab = BrushDab {
        x: 64.0,
        y: 64.0,
        radius: 16.0,
        opacity: 1.0,
        hardness: 0.9,
        color: [0.1, 0.2, 0.8, 1.0],
        ..BrushDab::default()
    };
    let tex_dab = BrushDab {
        texture_kind: BrushTextureKind::CharcoalGrain,
        texture_strength: 0.85,
        ..plain_dab
    };

    let mut plain_tile = TileBuffer::new_empty();
    let mut tex_tile = TileBuffer::new_empty();
    rasterize_dab_into_tile_with_options(
        &mut plain_tile,
        coord,
        &plain_dab,
        false,
        false,
        None,
        None,
    );
    rasterize_dab_into_tile_with_options(&mut tex_tile, coord, &tex_dab, false, false, None, None);
    assert_ne!(plain_tile.content_hash(), tex_tile.content_hash());

    // Selection clipping prevents painting outside selection rectangle.
    let mut sel = SelectionMask::new_empty(128, 128);
    sel.apply_rect(RectU32::new(64, 50, 30, 30), SelectionOp::Replace);
    let mut clipped_tile = TileBuffer::new_empty();
    rasterize_dab_into_tile_with_options(
        &mut clipped_tile,
        coord,
        &plain_dab,
        false,
        false,
        Some(&sel),
        None,
    );
    assert_eq!(clipped_tile.get_pixel(60, 64)[3], 0);
    assert!(clipped_tile.get_pixel(66, 64)[3] > 0);
}

#[test]
fn custom_bitmap_tip_and_v2_dynamics_are_deterministic() {
    use saier_brush::{
        export_single_preset_package, parse_brush_package_json, rasterize_dab_into_tile_with_tip,
        BrushPreset, CustomBrushTip, DabGenerator, StrokePoint,
    };

    let mut preset = BrushPreset::default_pen(10.0);
    preset.id = "custom-bristle".to_owned();
    preset.name = "Custom Bristle".to_owned();
    preset.icon = Some("flat-brush".to_owned());
    preset.tip_id = "tip-1".to_owned();
    preset.roundness = 0.55;
    preset.angle_follow = true;
    preset.scatter = 0.35;
    preset.size_jitter = 0.25;
    preset.opacity_jitter = 0.2;
    preset.angle_jitter = 0.3;
    preset.seed = 42;

    let mut gen_a = DabGenerator::new();
    let mut gen_b = DabGenerator::new();
    gen_a.begin_stroke();
    gen_b.begin_stroke();
    let p0 = StrokePoint {
        x: 20.0,
        y: 20.0,
        pressure: 0.7,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms: 0.0,
    };
    let p1 = StrokePoint {
        x: 90.0,
        y: 45.0,
        pressure: 0.9,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms: 16.0,
    };
    let mut dabs_a = gen_a.add_point(&preset, [0.1, 0.2, 0.3, 1.0], p0);
    dabs_a.extend(gen_a.add_point(&preset, [0.1, 0.2, 0.3, 1.0], p1));
    dabs_a.extend(gen_a.finish_stroke(&preset, [0.1, 0.2, 0.3, 1.0]));
    let mut dabs_b = gen_b.add_point(&preset, [0.1, 0.2, 0.3, 1.0], p0);
    dabs_b.extend(gen_b.add_point(&preset, [0.1, 0.2, 0.3, 1.0], p1));
    dabs_b.extend(gen_b.finish_stroke(&preset, [0.1, 0.2, 0.3, 1.0]));
    assert_eq!(dabs_a, dabs_b);
    assert!(dabs_a.len() > 2);

    // Custom 4x4 tip: center opaque, border transparent
    let alpha = vec![0, 0, 0, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 0, 0, 0];
    let tip = CustomBrushTip::new("tip-1", "Square Soft", 4, 4, alpha).unwrap();
    let mut tile = TileBuffer::new_empty();
    let dab = BrushDab {
        x: 64.0,
        y: 64.0,
        radius: 12.0,
        opacity: 1.0,
        roundness: 0.6,
        rotation: 0.4,
        color: [0.0, 0.0, 0.0, 1.0],
        ..BrushDab::default()
    };
    rasterize_dab_into_tile_with_tip(
        &mut tile,
        TileCoord { x: 0, y: 0 },
        &dab,
        false,
        false,
        None,
        None,
        Some(&tip),
    );
    assert!(tile.get_pixel(64, 64)[3] > 0);

    // .saierbrush package roundtrip (matches TS schema camelCase JSON)
    let json = export_single_preset_package(&preset, Some(&tip)).unwrap();
    assert!(json.contains("saier.brush-package.v1"));
    assert!(json.contains("angleFollow"));
    let decoded = parse_brush_package_json(&json).unwrap();
    assert_eq!(decoded.presets.len(), 1);
    assert_eq!(decoded.tips.len(), 1);
    assert_eq!(decoded.tips[0], tip);
    assert!((decoded.presets[0].roundness - 0.55).abs() < 1e-4);
    assert!(decoded.presets[0].angle_follow);
    assert_eq!(decoded.presets[0].icon.as_deref(), Some("flat-brush"));
}

#[test]
fn vector_rdp_simplification_and_stroke_rasterization_work_deterministically() {
    use saier_brush::{
        find_nearest_control_point, find_nearest_stroke_segment, rasterize_vector_strokes_to_tiles,
        simplify_polyline_rdp,
    };
    use saier_scene::{VectorPoint, VectorStroke};
    use std::sync::Arc;

    let pts = vec![
        VectorPoint {
            x: 10.0,
            y: 10.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            corner: false,
        },
        VectorPoint {
            x: 30.0,
            y: 10.1,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            corner: false,
        },
        VectorPoint {
            x: 50.0,
            y: 10.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            corner: false,
        },
        VectorPoint {
            x: 70.0,
            y: 50.0,
            pressure: 0.6,
            tilt_x: 0.0,
            tilt_y: 0.0,
            corner: false,
        },
    ];
    let simp = simplify_polyline_rdp(&pts, 1.0);
    assert_eq!(simp.len(), 3);
    assert_eq!(simp[0].x, 10.0);
    assert_eq!(simp[1].x, 50.0);
    assert_eq!(simp[2].x, 70.0);

    let stroke = VectorStroke {
        id: 1,
        brush_preset_id: "pen".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width: 8.0,
        opacity: None,
        style: None,
        points: Arc::new(simp),
    };
    assert_eq!(
        find_nearest_control_point(std::slice::from_ref(&stroke), [50.5, 10.2], 5.0),
        Some((1, 1))
    );
    assert!(
        find_nearest_stroke_segment(std::slice::from_ref(&stroke), [30.0, 10.0], 4.0).is_some()
    );

    let tiles = rasterize_vector_strokes_to_tiles(std::slice::from_ref(&stroke), false);
    assert!(!tiles.is_empty());

    let mut exact_stroke = stroke;
    exact_stroke.style = Some(saier_scene::VectorStrokeStyle {
        pressure_size_max: Some(1.0),
        ..Default::default()
    });
    let exact_tiles = rasterize_vector_strokes_to_tiles(&[exact_stroke], false);
    // Native vector stroke uses legacy 2.5x size factor at p=1.0, whereas opt-in 1.0 stays nominal.
    let legacy_cov: usize = tiles
        .values()
        .flat_map(|b| b.as_pixels().iter())
        .filter(|px| px[3] > 0)
        .count();
    let exact_cov: usize = exact_tiles
        .values()
        .flat_map(|b| b.as_pixels().iter())
        .filter(|px| px[3] > 0)
        .count();
    assert!(
        legacy_cov > exact_cov,
        "legacy vector pressure response ({legacy_cov}) should remain wider than opt-in 1.0 ({exact_cov})"
    );
}

#[test]
fn liquify_push_and_bloat_deform_pixels_deterministically() {
    use saier_brush::{apply_liquify_dab, LiquifyMode, LiquifyParams};
    use saier_scene::{f32_to_u16, TileBuffer, TileCoord};
    use std::collections::HashMap;

    let mut tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
    let mut buf = TileBuffer::new_empty();
    let px_red = [f32_to_u16(0.9), 0, 0, f32_to_u16(1.0)];
    for y in 20..36 {
        for x in 20..36 {
            buf.set_pixel(x, y, px_red);
        }
    }
    tiles.insert(TileCoord { x: 0, y: 0 }, buf);

    let touched = apply_liquify_dab(
        &mut tiles,
        [36.0, 28.0],
        [10.0, 0.0],
        LiquifyParams {
            mode: LiquifyMode::Push,
            radius: 14.0,
            strength: 0.9,
        },
        None,
        false,
        (256, 256),
    );
    assert!(!touched.is_empty());
    let edited = tiles.get(&TileCoord { x: 0, y: 0 }).unwrap();
    // Red pigment should have been pushed rightwards into x=39
    assert!(edited.get_pixel(39, 28)[0] > 0);
}

#[test]
fn time_window_stabilizer_matches_smoothing_across_60hz_and_250hz() {
    let run_rate = |dt_ms: f64, count: usize| -> f32 {
        let mut stab = Stabilizer::from_sai2_level(3);
        let mut max_abs_y = 0.0_f32;
        for i in 0..count {
            let t = (i as f64) * dt_ms;
            // Fixed-frequency 25Hz hand tremor independent of polling rate.
            let y = ((t * 0.16).sin() * 8.0) as f32;
            let out = stab.push(StrokePoint {
                x: (t * 0.25) as f32,
                y,
                pressure: 0.8,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: t,
            });
            if t >= 30.0 {
                max_abs_y = max_abs_y.max(out.y.abs());
            }
        }
        max_abs_y
    };

    let amp_60hz = run_rate(16.0, 20);
    let amp_250hz = run_rate(4.0, 80);
    assert!(amp_60hz < 6.0, "60Hz tremor damped: {amp_60hz}");
    assert!(amp_250hz < 6.0, "250Hz tremor damped: {amp_250hz}");
}

#[test]
fn dab_generator_preserves_collinear_lines_and_curves_corners() {
    let preset = BrushPreset::default_pen(4.0);
    let color = [0.0, 0.0, 0.0, 1.0];
    let pt = |x: f32, y: f32, time_ms: f64| StrokePoint {
        x,
        y,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms,
    };

    // Collinear points stay strictly on y = 10.0.
    let mut straight_gen = DabGenerator::new();
    straight_gen.begin_stroke();
    let mut straight_dabs = Vec::new();
    straight_dabs.extend(straight_gen.add_point(&preset, color, pt(0.0, 10.0, 0.0)));
    straight_dabs.extend(straight_gen.add_point(&preset, color, pt(20.0, 10.0, 4.0)));
    straight_dabs.extend(straight_gen.add_point(&preset, color, pt(50.0, 10.0, 8.0)));
    straight_dabs.extend(straight_gen.finish_stroke(&preset, color));
    assert!(straight_dabs.len() > 5);
    for dab in &straight_dabs {
        assert!((dab.y - 10.0).abs() < 1e-4, "collinear drift: {}", dab.y);
    }

    // Sharp 90-degree turn produces curved intermediate dabs rather than a straight chord.
    let mut curve_gen = DabGenerator::new();
    curve_gen.begin_stroke();
    curve_gen.add_point(&preset, color, pt(0.0, 0.0, 0.0));
    curve_gen.add_point(&preset, color, pt(30.0, 0.0, 4.0));
    let mut curved = curve_gen.add_point(&preset, color, pt(30.0, 30.0, 8.0));
    curved.extend(curve_gen.finish_stroke(&preset, color));
    assert!(curved.len() > 5);
    assert!(
        curved.iter().any(|d| d.x > 30.2),
        "expected tangent-guided curve bulge past x=30"
    );
    let last = curved.last().unwrap();
    assert!((last.x - 30.0).abs() < 1.5 && last.y > 28.0);
}

#[test]
fn dab_generator_smooths_fast_sparse_circle_without_polygonal_corners() {
    let preset = BrushPreset::default_pen(5.0);
    let color = [0.0, 0.0, 0.0, 1.0];
    let center = 200.0_f32;
    let radius = 100.0_f32;
    let segments = 8_usize;

    let mut gen = DabGenerator::new();
    gen.begin_stroke();
    let mut dabs = Vec::new();
    for i in 0..=segments {
        let angle = (std::f32::consts::TAU * (i as f32)) / (segments as f32);
        dabs.extend(gen.add_point(
            &preset,
            color,
            StrokePoint {
                x: center + angle.cos() * radius,
                y: center + angle.sin() * radius,
                pressure: 0.75,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: (i as f64) * 16.0,
            },
        ));
    }
    dabs.extend(gen.finish_stroke(&preset, color));

    let margin = (dabs.len() / 7).max(4);
    let interior = &dabs[margin..dabs.len() - margin];
    assert!(interior.len() > 20);

    for dab in interior {
        let r = (dab.x - center).hypot(dab.y - center);
        assert!(
            (97.5..=102.5).contains(&r),
            "expected smooth circle radius in [97.5, 102.5], got {r}"
        );
    }

    let mut prev_dir: Option<[f32; 2]> = None;
    let mut max_turn_deg = 0.0_f32;
    for pair in interior.windows(2) {
        let dx = pair[1].x - pair[0].x;
        let dy = pair[1].y - pair[0].y;
        let len = dx.hypot(dy);
        if len <= 0.5 {
            continue;
        }
        let dir = [dx / len, dy / len];
        if let Some([px, py]) = prev_dir {
            let dot = (px * dir[0] + py * dir[1]).clamp(-1.0, 1.0);
            max_turn_deg = max_turn_deg.max(dot.acos().to_degrees());
        }
        prev_dir = Some(dir);
    }
    assert!(
        max_turn_deg < 12.0,
        "expected smooth consecutive turn angle < 12 deg, got {max_turn_deg}"
    );
}

#[test]
fn dab_generator_pending_tail_points_bridges_one_point_lag() {
    let preset = BrushPreset::default_pen(5.0);
    let color = [0.0, 0.0, 0.0, 1.0];
    let mut gen = DabGenerator::new();
    gen.begin_stroke();

    gen.add_point(
        &preset,
        color,
        StrokePoint {
            x: 0.0,
            y: 0.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
    );
    assert!(gen.pending_tail_points().is_empty());

    gen.add_point(
        &preset,
        color,
        StrokePoint {
            x: 60.0,
            y: 30.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 8.0,
        },
    );
    let tail = gen.pending_tail_points();
    assert!(tail.len() >= 2);
    assert_eq!(tail.first().copied(), Some([0.0, 0.0]));
    assert_eq!(tail.last().copied(), Some([60.0, 30.0]));

    let finished = gen.finish_stroke(&preset, color);
    assert!(!finished.is_empty());
    assert!(gen.pending_tail_points().is_empty());
}

#[test]
fn global_pressure_curve_presets_are_monotone_and_lut_matches_eval() {
    use saier_brush::{GlobalPressureCurve, PressureCurvePreset};

    let linear = GlobalPressureCurve::from_preset(PressureCurvePreset::Linear);
    let soft = GlobalPressureCurve::from_preset(PressureCurvePreset::Soft);
    let firm = GlobalPressureCurve::from_preset(PressureCurvePreset::Firm);
    let fine = GlobalPressureCurve::from_preset(PressureCurvePreset::FineInk);

    for p in [0.0_f32, 0.25, 0.5, 0.75, 1.0] {
        assert!(
            (linear.evaluate(p) - p).abs() < 1e-4,
            "Linear drift at {p}: {}",
            linear.evaluate(p)
        );
    }
    assert!(soft.evaluate(0.5) > linear.evaluate(0.5) + 0.1);
    assert!(firm.evaluate(0.5) < linear.evaluate(0.5) - 0.1);

    for curve in [&linear, &soft, &firm, &fine] {
        let lut = curve.build_lut();
        let mut prev = 0.0_f32;
        for step in 0..=100 {
            let x = step as f32 / 100.0;
            let eval_v = curve.evaluate(x);
            let lut_v = GlobalPressureCurve::evaluate_lut(&lut, x);
            assert!(
                eval_v + 1e-5 >= prev,
                "curve decreased at {x}: {prev} -> {eval_v}"
            );
            assert!((eval_v - lut_v).abs() < 0.01);
            prev = eval_v;
        }
    }
}

#[test]
fn charcoal_and_crayon_presets_produce_deterministic_rough_textured_dabs() {
    use saier_brush::{rasterize_dab_into_tile, touched_tiles_for_dab, BrushTextureKind};
    use saier_scene::{TileBuffer, TileCoord};
    use std::collections::HashMap;

    for id in ["charcoal", "crayon"] {
        let preset = BrushPreset::from_id(id, 8.0);
        assert_eq!(preset.texture_kind, BrushTextureKind::CharcoalGrain);
        assert!(preset.texture_strength > 0.8);
        assert!(preset.size_jitter > 0.15 && preset.scatter > 0.1);

        let mut gen_a = DabGenerator::new();
        let mut gen_b = DabGenerator::new();
        gen_a.begin_stroke();
        gen_b.begin_stroke();
        let mut dabs_a = Vec::new();
        let mut dabs_b = Vec::new();
        for i in 0..8 {
            let pt = StrokePoint {
                x: 20.0 + (i as f32) * 14.0,
                y: 40.0 + (i as f32) * 2.0,
                pressure: 0.85,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: (i as f64) * 8.0,
            };
            dabs_a.extend(gen_a.add_point(&preset, [0.2, 0.18, 0.18, 1.0], pt));
            dabs_b.extend(gen_b.add_point(&preset, [0.2, 0.18, 0.18, 1.0], pt));
        }
        dabs_a.extend(gen_a.finish_stroke(&preset, [0.2, 0.18, 0.18, 1.0]));
        dabs_b.extend(gen_b.finish_stroke(&preset, [0.2, 0.18, 0.18, 1.0]));
        assert_eq!(dabs_a, dabs_b);
        assert!(dabs_a
            .windows(2)
            .any(|w| (w[0].radius - w[1].radius).abs() > 0.05));

        let mut tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
        for dab in &dabs_a {
            for coord in touched_tiles_for_dab(dab) {
                let buf = tiles.entry(coord).or_default();
                rasterize_dab_into_tile(buf, coord, dab, false, false);
            }
        }
        assert!(!tiles.is_empty());
    }
}

#[test]
fn watercolor_preset_and_texture_edge_only_preserve_solid_center() {
    use saier_brush::{rasterize_dab_into_tile, BrushTextureKind};
    use saier_scene::{TileBuffer, TileCoord};

    let wc = BrushPreset::from_id("watercolor", 10.0);
    assert_eq!(wc.id, "watercolor");
    assert_eq!(wc.texture_kind, BrushTextureKind::WatercolorColdPress);
    assert!(wc.wet_edge > 0.4 && wc.dilution > 0.1);
    assert_eq!(BrushPreset::from_id("wash", 10.0).id, "watercolor");

    let mut solid_core_tile = TileBuffer::default();
    let edge_dab = BrushDab {
        x: 64.0,
        y: 64.0,
        radius: 14.0,
        opacity: 1.0,
        hardness: 0.9,
        color: [0.1, 0.1, 0.1, 1.0],
        texture_kind: BrushTextureKind::CharcoalGrain,
        texture_strength: 0.95,
        texture_scale: 1.0,
        texture_edge_only: 1.0,
        ..BrushDab::default()
    };
    let full_tex_dab = BrushDab {
        texture_edge_only: 0.0,
        ..edge_dab
    };
    let mut full_tex_tile = TileBuffer::default();
    let coord = TileCoord { x: 0, y: 0 };
    rasterize_dab_into_tile(&mut solid_core_tile, coord, &edge_dab, false, false);
    rasterize_dab_into_tile(&mut full_tex_tile, coord, &full_tex_dab, false, false);

    // Center pixels (within inner 30% radius) remain uniformly opaque when texture_edge_only=1.0,
    // while outer pixels still receive charcoal grain identical to full-dab texturing.
    let mut center_alphas = Vec::new();
    let mut outer_diffs = 0usize;
    for y in 62..=66 {
        for x in 62..=66 {
            center_alphas.push(solid_core_tile.get_pixel(x, y)[3]);
        }
    }
    assert!(
        center_alphas.iter().all(|&a| a == 65535),
        "expected completely opaque core with texture_edge_only=1.0: {center_alphas:?}"
    );
    for y in 52..=76 {
        for x in 52..=76 {
            let dx = x as f32 - 64.0;
            let dy = y as f32 - 64.0;
            let dist = dx.hypot(dy);
            if (10.5..=13.0).contains(&dist)
                && solid_core_tile.get_pixel(x, y)[3] != full_tex_tile.get_pixel(x, y)[3]
            {
                outer_diffs += 1;
            }
        }
    }
    // Outer rim stays textured (not flat opaque), while center differs from uniform charcoal.
    assert!(outer_diffs < 200);
    assert!(
        (52..=76)
            .flat_map(|y| (52..=76).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let d = (x as f32 - 64.0).hypot(y as f32 - 64.0);
                (10.0..=12.8).contains(&d)
            })
            .any(|(x, y)| solid_core_tile.get_pixel(x, y)[3] < 65000),
        "expected grainy outer rim on texture_edge_only=1.0"
    );
}

#[test]
fn mixing_dab_preserves_texture_wet_edge_tip_and_keep_opacity() {
    use saier_brush::{
        apply_mixing_dab, BrushDab, BrushTextureKind, CustomBrushTip, SmudgeConfig, SmudgeState,
    };
    use saier_scene::u16_to_f32;
    use std::collections::HashMap;

    let mut tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
    let mut base_tile = TileBuffer::new_empty();
    for y in 40..88 {
        for x in 40..88 {
            base_tile.blend_pixel_over(x, y, [0.1, 0.2, 0.9, 0.6], false);
        }
    }
    tiles.insert(TileCoord { x: 0, y: 0 }, base_tile);

    let tip = CustomBrushTip::builtin_flat_bristle();
    let dab = BrushDab {
        x: 64.0,
        y: 64.0,
        radius: 14.0,
        opacity: 0.85,
        hardness: 0.5,
        color: [0.9, 0.1, 0.1, 1.0],
        texture_kind: BrushTextureKind::WatercolorColdPress,
        texture_strength: 0.55,
        roundness: 0.55,
        rotation: 0.4,
        wet_edge: 0.6,
        ..BrushDab::default()
    };

    let mut tiles_keep = tiles.clone();
    let mut state_keep = SmudgeState::new();
    let cfg_keep = SmudgeConfig {
        persistence: 0.7,
        strength: 0.85,
        hardness: 0.5,
        paint_load: [0.9, 0.1, 0.1, 0.85],
        blending: 0.65,
        dilution: 0.2,
        keep_opacity: true,
        ..SmudgeConfig::default()
    };
    apply_mixing_dab(
        &mut tiles_keep,
        None,
        &mut state_keep,
        &cfg_keep,
        &dab,
        false,
        None,
        None,
        Some(&tip),
    );

    let t = tiles_keep.get(&TileCoord { x: 0, y: 0 }).unwrap();
    // Outside painted region (20, 20), keep_opacity prevents expanding alpha onto transparent pixels.
    assert_eq!(t.get_pixel(20, 20)[3], 0);
    // Inside painted region (64, 64), alpha stays ~0.6 (not increased) while red increases.
    let inside = t.get_pixel(64, 64);
    let inside_a = u16_to_f32(inside[3]);
    assert!(
        (inside_a - 0.6).abs() < 0.05,
        "expected keep_opacity to preserve alpha ~0.6, got {inside_a}"
    );
    assert!(u16_to_f32(inside[0]) > 0.15);

    // Without keep_opacity, mixing paints into transparent area (30, 64) if overlapping, and
    // bristle tip + texture produce non-uniform alpha modulation across the dab footprint.
    let mut tiles_open: HashMap<TileCoord, TileBuffer> = HashMap::new();
    let mut state_open = SmudgeState::new();
    let cfg_open = SmudgeConfig {
        keep_opacity: false,
        ..cfg_keep
    };
    apply_mixing_dab(
        &mut tiles_open,
        None,
        &mut state_open,
        &cfg_open,
        &dab,
        false,
        None,
        None,
        Some(&tip),
    );
    let open_tile = tiles_open.get(&TileCoord { x: 0, y: 0 }).unwrap();
    let mut distinct_alphas = std::collections::BTreeSet::new();
    for x in 56..=72 {
        distinct_alphas.insert(open_tile.get_pixel(x, 64)[3]);
    }
    assert!(
        distinct_alphas.len() > 3,
        "expected bristle tip + cold press texture to modulate mixing dab alpha"
    );
}

#[test]
fn blur_dab_softens_sharp_edge_without_dragging_pigment() {
    use saier_brush::apply_blur_dab;
    use saier_scene::u16_to_f32;
    use std::collections::HashMap;

    let mut tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
    let mut tile = TileBuffer::new_empty();
    for y in 40..88 {
        for x in 40..64 {
            tile.blend_pixel_over(x, y, [1.0, 0.0, 0.0, 1.0], false);
        }
    }
    tiles.insert(TileCoord { x: 0, y: 0 }, tile);

    // Repeated blur passes directly at (64, 64) soften the step boundary into transparent (65, 64)
    // without moving the peak to (80, 64) like smudge would.
    for _ in 0..3 {
        apply_blur_dab(&mut tiles, 64.0, 64.0, 10.0, 0.9, 0.4, false, None);
    }
    let t = tiles.get(&TileCoord { x: 0, y: 0 }).unwrap();
    let blurred_edge_a = u16_to_f32(t.get_pixel(64, 64)[3]);
    let blurred_inside_a = u16_to_f32(t.get_pixel(63, 64)[3]);
    assert!(
        blurred_edge_a > 0.05 && blurred_inside_a < 0.98,
        "expected blur to soften sharp step edge: inside={blurred_inside_a}, outside={blurred_edge_a}"
    );
    assert_eq!(t.get_pixel(80, 64)[3], 0);
}

#[test]
fn tilt_dynamics_and_builtin_bristle_tips_are_deterministic() {
    use saier_brush::{
        rasterize_dab_into_tile_with_tip, BrushPreset, CustomBrushTip, DabGenerator, StrokePoint,
    };

    let preset = BrushPreset::default_bristle(10.0);
    let mut gen_zero = DabGenerator::new();
    gen_zero.begin_stroke();
    let p_zero = StrokePoint {
        x: 50.0,
        y: 50.0,
        pressure: 0.8,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms: 0.0,
    };
    let dabs_zero = gen_zero.add_point(&preset, [0.0, 0.0, 0.0, 1.0], p_zero);

    let mut gen_tilt = DabGenerator::new();
    gen_tilt.begin_stroke();
    let p_tilt = StrokePoint {
        x: 50.0,
        y: 50.0,
        pressure: 0.8,
        tilt_x: 0.75,
        tilt_y: 0.2,
        time_ms: 0.0,
    };
    let dabs_tilt = gen_tilt.add_point(&preset, [0.0, 0.0, 0.0, 1.0], p_tilt);

    assert!(
        dabs_tilt[0].roundness < dabs_zero[0].roundness,
        "expected tilt to flatten brush footprint roundness"
    );
    assert!(
        dabs_tilt[0].radius > dabs_zero[0].radius,
        "expected tilt to widen effective brush radius"
    );

    let bristle = CustomBrushTip::builtin_by_id("bristle").unwrap();
    let flat_bristle = CustomBrushTip::builtin_by_id("flat_bristle").unwrap();
    let mut t1 = TileBuffer::new_empty();
    let mut t2 = TileBuffer::new_empty();
    rasterize_dab_into_tile_with_tip(
        &mut t1,
        TileCoord { x: 0, y: 0 },
        &dabs_zero[0],
        false,
        false,
        None,
        None,
        Some(&bristle),
    );
    rasterize_dab_into_tile_with_tip(
        &mut t2,
        TileCoord { x: 0, y: 0 },
        &dabs_zero[0],
        false,
        false,
        None,
        None,
        Some(&flat_bristle),
    );
    assert_ne!(t1.content_hash(), 0);
    assert_ne!(t1.content_hash(), t2.content_hash());
}

#[test]
fn vector_corner_points_produce_sharp_segments() {
    use saier_brush::evaluate_vector_stroke_samples;
    use saier_scene::VectorPoint;

    let sharp = vec![
        VectorPoint {
            x: 0.0,
            y: 0.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            corner: true,
        },
        VectorPoint {
            x: 100.0,
            y: 0.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            corner: true,
        },
        VectorPoint {
            x: 100.0,
            y: 100.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            corner: true,
        },
    ];
    let samples = evaluate_vector_stroke_samples(&sharp, 4);
    assert_eq!(samples.len(), 9);
    // First 4 segments lie strictly on y == 0 (no Catmull-Rom overshoot!).
    for s in &samples[..=4] {
        assert!(
            s.y.abs() < 1e-4,
            "expected linear segment y==0, got {}",
            s.y
        );
    }
    // Last 4 segments lie strictly on x == 100.
    for s in &samples[4..] {
        assert!(
            (s.x - 100.0).abs() < 1e-4,
            "expected linear segment x==100, got {}",
            s.x
        );
    }

    // All-smooth stroke remains smooth (non-zero overshoot around vertex vs sharp corner).
    let smooth: Vec<VectorPoint> = sharp
        .iter()
        .map(|p| VectorPoint {
            corner: false,
            ..*p
        })
        .collect();
    let smooth_samples = evaluate_vector_stroke_samples(&smooth, 4);
    assert!(smooth_samples[2].y.abs() > 1.0);
}

#[test]
fn split_and_join_vector_strokes_roundtrip() {
    use saier_brush::{join_vector_strokes, split_vector_stroke_at_anchor};
    use saier_scene::{VectorPoint, VectorStroke};
    use std::sync::Arc;

    let pt = |x: f32, y: f32| VectorPoint {
        x,
        y,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        corner: false,
    };
    let orig = VectorStroke {
        id: 10,
        brush_preset_id: "pen".to_owned(),
        color: [0.2, 0.4, 0.8, 1.0],
        width: 6.0,
        opacity: None,
        style: None,
        points: Arc::new(vec![pt(0.0, 0.0), pt(50.0, 20.0), pt(100.0, 0.0)]),
    };

    assert!(split_vector_stroke_at_anchor(&orig, 0, 11).is_none());
    let (a, b) = split_vector_stroke_at_anchor(&orig, 1, 11).expect("interior split succeeds");
    assert_eq!(a.id, 10);
    assert_eq!(b.id, 11);
    assert_eq!(a.points.len(), 2);
    assert_eq!(b.points.len(), 2);

    let rejoined = join_vector_strokes(&a, true, &b, false);
    assert_eq!(rejoined.id, 10);
    assert_eq!(rejoined.points.len(), 3);
    assert!((rejoined.points[2].x - 100.0).abs() < 1e-4);
}

#[test]
fn transform_vector_stroke_scales_and_translates() {
    use saier_brush::transform_vector_stroke;
    use saier_scene::{VectorPoint, VectorStroke};
    use std::sync::Arc;

    let pt = |x: f32, y: f32| VectorPoint {
        x,
        y,
        pressure: 0.8,
        tilt_x: 0.0,
        tilt_y: 0.0,
        corner: true,
    };
    let stroke = VectorStroke {
        id: 7,
        brush_preset_id: "pen".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width: 4.0,
        opacity: None,
        style: None,
        points: Arc::new(vec![pt(10.0, 20.0), pt(30.0, 20.0)]),
    };

    let out = transform_vector_stroke(&stroke, [20.0, 20.0], 5.0, -3.0, 2.0, 1.0, 0.0);
    assert!((out.points[0].x - 5.0).abs() < 1e-4);
    assert!((out.points[0].y - 17.0).abs() < 1e-4);
    assert!((out.points[1].x - 45.0).abs() < 1e-4);
    assert!(out.points[0].corner);
}

#[test]
fn codex_brush_package_preserves_blending_and_keep_opacity() {
    use saier_brush::{export_single_preset_package, parse_brush_package_json, BrushPreset};

    let mut preset = BrushPreset::default_watercolor(8.0);
    preset.id = "custom_wet_ink".to_owned();
    preset.smudge = 0.0;
    preset.blending = 0.72;
    preset.mix_pressure_floor = 0.1;
    preset.pressure_color_load = 0.83;
    preset.pressure_blending = 0.42;
    preset.pressure_dilution = 0.17;
    preset.keep_opacity = true;

    let json = export_single_preset_package(&preset, None).unwrap();
    let decoded = parse_brush_package_json(&json).unwrap();
    assert_eq!(decoded.presets.len(), 1);
    let imp = &decoded.presets[0];
    assert!((imp.blending - 0.72).abs() < 1e-4);
    assert!(imp.keep_opacity);
    assert!(
        json.contains("pressureColorLoad")
            && json.contains("pressureBlending")
            && json.contains("pressureDilution")
    );
    assert_eq!(imp.mix_pressure_floor, preset.mix_pressure_floor);
    assert_eq!(imp.pressure_color_load, preset.pressure_color_load);
    assert_eq!(imp.pressure_blending, preset.pressure_blending);
    assert_eq!(imp.pressure_dilution, preset.pressure_dilution);
}

#[test]
fn tilt_azimuth_side_shading_and_zero_tilt_compatibility() {
    use saier_brush::{
        evaluate_tilt, export_single_preset_package, parse_brush_package_json, TILT_DEADZONE,
    };

    // 1. `evaluate_tilt`: deadzone, altitude, azimuth, and non-finite input safety.
    let dead = evaluate_tilt(0.03, 0.02);
    assert_eq!(dead.effective, 0.0);
    assert_eq!(dead.azimuth_rad, 0.0);
    assert!(dead.altitude_rad < std::f32::consts::FRAC_PI_2);

    let nan_tilt = evaluate_tilt(f32::NAN, f32::INFINITY);
    assert_eq!(nan_tilt.effective, 0.0);
    assert_eq!(nan_tilt.magnitude, 0.0);

    let horiz = evaluate_tilt(0.8, 0.0);
    assert!(horiz.effective > 0.75);
    assert!(horiz.azimuth_rad.abs() < 1e-5);
    let vert = evaluate_tilt(0.0, 0.8);
    assert!((vert.azimuth_rad - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
    let diag = evaluate_tilt(-0.6, 0.6);
    assert!(TILT_DEADZONE < diag.magnitude);
    assert!((diag.azimuth_rad - 3.0 * std::f32::consts::FRAC_PI_4).abs() < 1e-4);

    // Helper: rasterize a short stroke at fixed tilt & measure inked alpha bounding box (w, h, hash).
    let render_tilt_stroke = |preset: &BrushPreset, tx: f32, ty: f32, pressure: f32| {
        let mut gen_a = DabGenerator::new();
        gen_a.begin_stroke();
        let p0 = StrokePoint {
            x: 64.0,
            y: 64.0,
            pressure,
            tilt_x: tx,
            tilt_y: ty,
            time_ms: 0.0,
        };
        let p1 = StrokePoint {
            x: 68.0,
            y: 64.0,
            pressure,
            tilt_x: tx,
            tilt_y: ty,
            time_ms: 8.0,
        };
        let mut dabs = gen_a.add_point(preset, [0.0, 0.0, 0.0, 1.0], p0);
        dabs.extend(gen_a.add_point(preset, [0.0, 0.0, 0.0, 1.0], p1));
        dabs.extend(gen_a.finish_stroke(preset, [0.0, 0.0, 0.0, 1.0]));

        let mut tile = TileBuffer::new_empty();
        for dab in &dabs {
            rasterize_dab_into_tile(&mut tile, TileCoord { x: 0, y: 0 }, dab, false, false);
        }
        let mut min_x = 128_u32;
        let mut max_x = 0_u32;
        let mut min_y = 128_u32;
        let mut max_y = 0_u32;
        for y in 0..128_u32 {
            for x in 0..128_u32 {
                if tile.get_pixel(x, y)[3] > 256 {
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        (
            dabs,
            max_x.saturating_sub(min_x) + 1,
            max_y.saturating_sub(min_y) + 1,
            tile.content_hash(),
        )
    };

    // 2. Deterministic azimuth orientation & side-shading widening on pencil preset.
    let pencil = BrushPreset::default_pencil(10.0);
    let (_, hx_w, hx_h, hx_hash1) = render_tilt_stroke(&pencil, 0.85, 0.0, 0.6);
    let (_, _, _, hx_hash2) = render_tilt_stroke(&pencil, 0.85, 0.0, 0.6);
    assert_eq!(
        hx_hash1, hx_hash2,
        "tilt rasterization must be deterministic"
    );
    assert!(
        hx_w > hx_h + 4,
        "horizontal tilt should widen X span ({hx_w} > {hx_h})"
    );

    let (_, vy_w, vy_h, vy_hash) = render_tilt_stroke(&pencil, 0.0, 0.85, 0.6);
    assert!(
        vy_h > vy_w + 4,
        "vertical tilt should widen Y span ({vy_h} > {vy_w})"
    );
    assert_ne!(hx_hash1, vy_hash);

    // 3. Tilt + pressure coupling for paper tooth & scatter: lighter pressure increases grain & scatter.
    let mut no_jitter_charcoal = BrushPreset::default_charcoal(12.0);
    no_jitter_charcoal.size_jitter = 0.0;
    no_jitter_charcoal.opacity_jitter = 0.0;
    no_jitter_charcoal.angle_jitter = 0.0;
    let light_pt = StrokePoint {
        x: 64.0,
        y: 64.0,
        pressure: 0.25,
        tilt_x: 0.75,
        tilt_y: 0.0,
        time_ms: 0.0,
    };
    let heavy_pt = StrokePoint {
        pressure: 0.95,
        ..light_pt
    };
    let mut gen_light = DabGenerator::new();
    gen_light.begin_stroke();
    let d_light = gen_light.add_point(&no_jitter_charcoal, [0.0, 0.0, 0.0, 1.0], light_pt);
    let mut gen_heavy = DabGenerator::new();
    gen_heavy.begin_stroke();
    let d_heavy = gen_heavy.add_point(&no_jitter_charcoal, [0.0, 0.0, 0.0, 1.0], heavy_pt);
    assert!(d_light[0].texture_strength >= d_heavy[0].texture_strength);
    assert!(d_light[0].opacity < d_heavy[0].opacity);

    // 4. Zero-tilt (tilt = 0) produces bit-identical output across legacy vs tilt-enabled presets.
    for preset in [
        BrushPreset::default_pencil(10.0),
        BrushPreset::default_charcoal(10.0),
        BrushPreset::default_flat_bristle(10.0),
    ] {
        let mut legacy = preset.clone();
        legacy.tilt_size = 0.0;
        legacy.tilt_roundness = 0.0;
        legacy.tilt_angle_follow = 0.0;
        legacy.tilt_scatter = 0.0;
        legacy.tilt_texture_density = 0.0;

        let (d1, _, _, h1) = render_tilt_stroke(&preset, 0.0, 0.0, 0.75);
        let (d2, _, _, h2) = render_tilt_stroke(&legacy, 0.0, 0.0, 0.75);
        assert_eq!(
            d1, d2,
            "zero tilt must emit bit-identical dabs for {}",
            preset.id
        );
        assert_eq!(
            h1, h2,
            "zero tilt must render bit-identical tile for {}",
            preset.id
        );
    }

    // 5. .saierbrush package serialization roundtrip preserves all 5 tilt dynamics fields.
    let json = export_single_preset_package(&pencil, None).unwrap();
    let decoded = parse_brush_package_json(&json).unwrap();
    let imp = &decoded.presets[0];
    assert!((imp.tilt_size - pencil.tilt_size).abs() < 1e-4);
    assert!((imp.tilt_roundness - pencil.tilt_roundness).abs() < 1e-4);
    assert!((imp.tilt_angle_follow - pencil.tilt_angle_follow).abs() < 1e-4);
    assert!((imp.tilt_scatter - pencil.tilt_scatter).abs() < 1e-4);
    assert!((imp.tilt_texture_density - pencil.tilt_texture_density).abs() < 1e-4);

    // 6. Spherical planar projection matches 3D stylus direction (70 deg, 30 deg -> ~11.87 deg).
    let tilted_70_30 = evaluate_tilt(70.0 / 90.0, 30.0 / 90.0);
    assert!(
        (tilted_70_30.azimuth_rad.to_degrees() - 11.87).abs() < 0.2,
        "expected spherical azimuth ~11.87 deg, got {:.3}",
        tilted_70_30.azimuth_rad.to_degrees()
    );

    // 7. Continuous partial azimuth follow across the +/-pi boundary (no 36 deg jump).
    let marker = BrushPreset::default_marker(8.0);
    let mut marker_gen = DabGenerator::new();
    marker_gen.begin_stroke();
    let mut marker_dabs = marker_gen.add_point(
        &marker,
        [0.0, 0.0, 0.0, 1.0],
        StrokePoint {
            x: 20.0,
            y: 50.0,
            pressure: 0.8,
            tilt_x: -0.8,
            tilt_y: 0.02,
            time_ms: 0.0,
        },
    );
    marker_dabs.extend(marker_gen.add_point(
        &marker,
        [0.0, 0.0, 0.0, 1.0],
        StrokePoint {
            x: 30.0,
            y: 50.0,
            pressure: 0.8,
            tilt_x: -0.8,
            tilt_y: 0.005,
            time_ms: 8.0,
        },
    ));
    marker_dabs.extend(marker_gen.add_point(
        &marker,
        [0.0, 0.0, 0.0, 1.0],
        StrokePoint {
            x: 40.0,
            y: 50.0,
            pressure: 0.8,
            tilt_x: -0.8,
            tilt_y: -0.02,
            time_ms: 16.0,
        },
    ));
    marker_dabs.extend(marker_gen.finish_stroke(&marker, [0.0, 0.0, 0.0, 1.0]));
    assert!(marker_dabs.len() >= 3);
    let wrap_pi = |a: f32| {
        (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
    };
    for w in marker_dabs.windows(2) {
        let diff = wrap_pi(w[1].rotation - w[0].rotation).abs();
        assert!(
            diff < 0.15,
            "azimuth wrap jump too large across -pi/+pi: {diff}"
        );
    }

    // 8. Flattening never thickens a narrow roundness=0.05 brush tip.
    let mut narrow = pencil.clone();
    narrow.roundness = 0.05;
    let mut narrow_gen = DabGenerator::new();
    narrow_gen.begin_stroke();
    let narrow_dab = narrow_gen.add_point(&narrow, [0.0, 0.0, 0.0, 1.0], light_pt);
    assert!(
        narrow_dab[0].roundness <= 0.05 + 1e-5,
        "tilt flattening must not thicken roundness=0.05 tip, got {}",
        narrow_dab[0].roundness
    );

    // 9. Drawing a full 360-degree loop at fixed tilt never accumulates an extra turn.
    let mut loop_preset = BrushPreset::default_pencil(8.0);
    loop_preset.angle_follow = true;
    loop_preset.tilt_angle_follow = 0.5;
    let mut loop_gen = DabGenerator::new();
    loop_gen.begin_stroke();
    let mut loop_dabs = Vec::new();
    for i in 0..=24 {
        let theta = (i as f32 / 24.0) * std::f32::consts::TAU;
        let pt = StrokePoint {
            x: 100.0 + theta.cos() * 40.0,
            y: 100.0 + theta.sin() * 40.0,
            pressure: 0.7,
            tilt_x: 0.6,
            tilt_y: 0.0,
            time_ms: (i as f64) * 8.0,
        };
        loop_dabs.extend(loop_gen.add_point(&loop_preset, [0.0, 0.0, 0.0, 1.0], pt));
    }
    loop_dabs.extend(loop_gen.finish_stroke(&loop_preset, [0.0, 0.0, 0.0, 1.0]));
    let start_rot = loop_dabs[1].rotation;
    let end_rot = loop_dabs.last().unwrap().rotation;
    assert!(
        wrap_pi(end_rot - start_rot).abs() < 0.25,
        "full loop must not wind up azimuth blend (start={start_rot}, end={end_rot})"
    );

    // 10. Projected 3D tilt vector transform preserves altitude & rotates azimuth accurately.
    let (doc_tx, doc_ty) = saier_brush::transform_tilt_to_doc(
        70.0 / 90.0,
        30.0 / 90.0,
        std::f32::consts::FRAC_PI_4,
        false,
    );
    let rot_sample = evaluate_tilt(doc_tx, doc_ty);
    assert!(
        (rot_sample.azimuth_rad.to_degrees() - (11.87 - 45.0)).abs() < 0.35,
        "expected rotated azimuth ~-33.13 deg, got {:.3}",
        rot_sample.azimuth_rad.to_degrees()
    );
    assert!(
        (rot_sample.altitude_rad - tilted_70_30.altitude_rad).abs() < 1e-3,
        "view rotation must preserve stylus altitude"
    );

    // 11. `legacy_tilt = true` reproduces pre-M5-03 axial radius & roundness formulas exactly.
    let mut legacy_preset = BrushPreset::default_pen(10.0);
    legacy_preset.legacy_tilt = true;
    let mut legacy_gen = DabGenerator::new();
    legacy_gen.begin_stroke();
    let legacy_dabs = legacy_gen.add_point(
        &legacy_preset,
        [0.0, 0.0, 0.0, 1.0],
        StrokePoint {
            x: 50.0,
            y: 50.0,
            pressure: 1.0,
            tilt_x: 0.5,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
    );
    assert!((legacy_dabs[0].radius - 13.25).abs() < 1e-4);
    assert!((legacy_dabs[0].roundness - 0.725).abs() < 1e-4);
}

#[test]
fn pigment_mix_zero_matches_standard_rgb_and_enabled_yields_green_transitions() {
    use saier_brush::{
        apply_mixing_dab, export_single_preset_package, mix_linear_rgb_with_pigment,
        parse_brush_package_json, rasterize_dab_into_tile, BrushDab, BrushPreset, SmudgeConfig,
        SmudgeState, DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
    };
    use saier_scene::{f32_to_u16, u16_to_f32, TileBuffer, TileCoord};
    use std::collections::HashMap;

    // 1. Default built-in presets keep pigment_mix = 0.0, while new pigment presets enable it.
    assert_eq!(BrushPreset::default_pen(6.0).pigment_mix, 0.0);
    assert_eq!(BrushPreset::default_watercolor(8.0).pigment_mix, 0.0);
    let pw = BrushPreset::from_id("pigment_watercolor", 8.0);
    assert_eq!(pw.id, "pigment_watercolor");
    assert!((pw.pigment_mix - 1.0).abs() < 1e-6);
    assert!((pw.pigment_luminance_preserve - DEFAULT_PIGMENT_LUMINANCE_PRESERVE).abs() < 1e-6);

    let po = BrushPreset::from_id("pigment_oil", 8.0);
    assert_eq!(po.id, "pigment_oil");
    assert_eq!(po.tip_id, "bristle");
    assert!((po.pigment_mix - 1.0).abs() < 1e-6);
    assert!((po.pigment_luminance_preserve - 0.30).abs() < 1e-6);

    // 2. pigment_mix == 0.0 produces bit-identical pixel rasterization vs standard RGB compositing.
    let coord = TileCoord { x: 0, y: 0 };
    let mut base_tile = TileBuffer::new_empty();
    let yellow_px = [
        f32_to_u16(1.0),
        f32_to_u16(0.85),
        f32_to_u16(0.0),
        f32_to_u16(1.0),
    ];
    for y in 40..88 {
        for x in 40..88 {
            base_tile.set_pixel(x, y, yellow_px);
        }
    }

    let blue_dab_std = BrushDab {
        x: 64.0,
        y: 64.0,
        radius: 14.0,
        opacity: 0.5,
        hardness: 0.7,
        color: [0.0, 0.15, 0.95, 1.0],
        pigment_mix: 0.0,
        ..BrushDab::default()
    };
    let blue_dab_pigment = BrushDab {
        pigment_mix: 1.0,
        ..blue_dab_std
    };

    let mut tile_std = base_tile.clone();
    rasterize_dab_into_tile(&mut tile_std, coord, &blue_dab_std, false, false);
    // Also force the non-fast path with roundness=0.99 and verify pigment_mix=0.0 matches linear RGB.
    let dab_non_fast_zero = BrushDab {
        roundness: 0.99,
        pigment_mix: 0.0,
        ..blue_dab_std
    };
    let dab_non_fast_tiny = BrushDab {
        pigment_mix: 1e-6,
        ..dab_non_fast_zero
    };
    let mut tile_nf_zero = base_tile.clone();
    let mut tile_nf_tiny = base_tile.clone();
    rasterize_dab_into_tile(&mut tile_nf_zero, coord, &dab_non_fast_zero, false, false);
    rasterize_dab_into_tile(&mut tile_nf_tiny, coord, &dab_non_fast_tiny, false, false);
    assert_eq!(tile_nf_zero.content_hash(), tile_nf_tiny.content_hash());

    // Yellow + 50% blue with pigment_mix=1.0 produces green-dominant center pixel.
    let mut tile_pigment = base_tile.clone();
    rasterize_dab_into_tile(&mut tile_pigment, coord, &blue_dab_pigment, false, false);
    let center_std = tile_std.get_pixel(64, 64);
    let center_km = tile_pigment.get_pixel(64, 64);
    assert!(
        u16_to_f32(center_km[1]) > u16_to_f32(center_km[0])
            && u16_to_f32(center_km[1]) > u16_to_f32(center_km[2]),
        "expected green-dominant center pixel for pigment composite over yellow: {center_km:?}"
    );
    assert!(
        u16_to_f32(center_km[1]) > u16_to_f32(center_std[1]) + 0.05,
        "expected KM green channel higher than linear RGB {center_std:?} vs {center_km:?}"
    );

    // Also verify mix_linear_rgb_with_pigment at 0.0 matches exact linear blend.
    let lin = mix_linear_rgb_with_pigment([1.0, 0.85, 0.0], [0.0, 0.15, 0.95], 0.5, 0.0, 0.35);
    assert!((lin[0] - 0.5).abs() < 1e-6);
    assert!((lin[1] - 0.5).abs() < 1e-6);
    assert!((lin[2] - 0.475).abs() < 1e-6);

    // 3. apply_mixing_dab with pigment_mix=1.0 paints green transitions for both
    //    (a) blue paint_load over yellow canvas, and (b) yellow paint_load over blue canvas.
    let run_mixing_case = |bg_rgba: [f32; 4], load_rgba: [f32; 4]| -> [f32; 4] {
        let mut tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
        let mut t = TileBuffer::new_empty();
        for y in 32..96 {
            for x in 32..96 {
                t.blend_pixel_over(x, y, bg_rgba, false);
            }
        }
        tiles.insert(coord, t);

        let cfg = SmudgeConfig {
            persistence: 0.72,
            strength: 0.9,
            hardness: 0.6,
            paint_load: load_rgba,
            blending: 0.65,
            dilution: 0.0,
            keep_opacity: false,
            pigment_mix: 1.0,
            pigment_luminance_preserve: DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
            ..SmudgeConfig::default()
        };
        let mut state = SmudgeState::new();
        for step in 0..3 {
            let dab = BrushDab {
                x: 56.0 + (step as f32) * 8.0,
                y: 64.0,
                radius: 12.0,
                opacity: 0.9,
                hardness: 0.6,
                color: [load_rgba[0], load_rgba[1], load_rgba[2], 1.0],
                ..BrushDab::default()
            };
            apply_mixing_dab(
                &mut tiles, None, &mut state, &cfg, &dab, false, None, None, None,
            );
        }
        let px = tiles[&coord].get_pixel(64, 64);
        [
            u16_to_f32(px[0]),
            u16_to_f32(px[1]),
            u16_to_f32(px[2]),
            u16_to_f32(px[3]),
        ]
    };

    let yellow_bg_blue_brush = run_mixing_case([1.0, 0.85, 0.0, 1.0], [0.0, 0.15, 0.95, 0.75]);
    assert!(
        yellow_bg_blue_brush[1] > yellow_bg_blue_brush[0]
            && yellow_bg_blue_brush[1] > yellow_bg_blue_brush[2],
        "expected green transition for blue brush on yellow canvas: {yellow_bg_blue_brush:?}"
    );

    let blue_bg_yellow_brush = run_mixing_case([0.0, 0.15, 0.95, 1.0], [1.0, 0.85, 0.0, 0.75]);
    assert!(
        blue_bg_yellow_brush[1] > blue_bg_yellow_brush[0]
            && blue_bg_yellow_brush[1] > blue_bg_yellow_brush[2],
        "expected green transition for yellow brush on blue canvas: {blue_bg_yellow_brush:?}"
    );

    // 4. .saierbrush package roundtrip preserves pigmentMix and pigmentLuminancePreserve.
    let mut custom_pigment = BrushPreset::default_pigment_oil(12.0);
    custom_pigment.pigment_mix = 0.82;
    custom_pigment.pigment_luminance_preserve = 0.42;
    let json = export_single_preset_package(&custom_pigment, None).unwrap();
    assert!(json.contains("\"pigmentMix\""));
    assert!(json.contains("\"pigmentLuminancePreserve\""));
    let decoded = parse_brush_package_json(&json).unwrap();
    let imp = &decoded.presets[0];
    assert!((imp.pigment_mix - 0.82).abs() < 1e-4);
    assert!((imp.pigment_luminance_preserve - 0.42).abs() < 1e-4);
}

#[test]
fn legacy_json_without_pigment_fields_deserializes_to_exact_defaults() {
    use saier_brush::{
        parse_brush_package_json, BrushPreset, SmudgeConfig, DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
    };

    assert_eq!(DEFAULT_PIGMENT_LUMINANCE_PRESERVE, 0.35);

    // 1. Legacy BrushPackageV1 JSON without pigmentMix / pigmentLuminancePreserve.
    let legacy_pkg_json = r#"{
        "format": "saier.brush-package.v1",
        "version": 1,
        "packageId": "legacy-pkg",
        "name": "Legacy Package",
        "presets": [{
            "id": "legacy-pen",
            "name": "Legacy Pen",
            "size": 12.0,
            "opacity": 0.9,
            "spacing": 0.15,
            "hardness": 0.8
        }]
    }"#;
    let decoded = parse_brush_package_json(legacy_pkg_json).unwrap();
    assert_eq!(decoded.presets[0].pressure_color_load, 0.0);
    assert_eq!(decoded.presets[0].pressure_blending, 0.0);
    assert_eq!(decoded.presets[0].pressure_dilution, 0.0);
    assert_eq!(decoded.presets[0].pigment_mix, 0.0);
    assert_eq!(decoded.presets[0].pigment_luminance_preserve, 0.35);

    // 2. Legacy BrushPreset JSON without pigment_mix / pigment_luminance_preserve.
    let mut preset_val = serde_json::to_value(BrushPreset::default_pen(8.0)).unwrap();
    let preset_obj = preset_val.as_object_mut().unwrap();
    preset_obj.remove("pigment_mix");
    preset_obj.remove("pigment_luminance_preserve");
    let decoded_preset: BrushPreset = serde_json::from_value(preset_val).unwrap();
    assert_eq!(decoded_preset.pigment_mix, 0.0);
    assert_eq!(decoded_preset.pigment_luminance_preserve, 0.35);

    // 3. Legacy SmudgeConfig JSON without pigment_mix / pigment_luminance_preserve.
    let mut smudge_val = serde_json::to_value(SmudgeConfig::default()).unwrap();
    let smudge_obj = smudge_val.as_object_mut().unwrap();
    smudge_obj.remove("pigment_mix");
    smudge_obj.remove("pigment_luminance_preserve");
    let decoded_smudge: SmudgeConfig = serde_json::from_value(smudge_val).unwrap();
    assert_eq!(decoded_smudge.pigment_mix, 0.0);
    assert_eq!(decoded_smudge.pigment_luminance_preserve, 0.35);
}

#[test]
fn m9_02_inactive_params_are_bit_exact() {
    use saier_brush::{
        apply_mixing_dab, diffuse_watercolor_tiles, stamp_media_dab, MediaPhysicsParams,
        SmudgeConfig, SmudgeState,
    };
    use std::collections::{HashMap, HashSet};

    let pen = BrushPreset::default_pen(10.0);
    assert_eq!(pen.water_amount, 0.0);
    assert_eq!(pen.water_diffusion, 0.0);
    assert_eq!(pen.granulation, 0.0);
    assert_eq!(pen.backrun_strength, 0.0);
    assert_eq!(pen.impasto_depth, 0.0);
    assert_eq!(pen.impasto_gloss, 0.0);

    let params = MediaPhysicsParams::default();
    assert!(!params.is_watercolor_active());
    assert!(!params.is_impasto_active());
    assert!(!params.is_any_active());

    // Preset resolution & DabGenerator propagation for new M9-02 presets.
    for id in ["wet_watercolor", "wet-watercolor"] {
        let p = BrushPreset::from_id(id, 12.0);
        assert_eq!(p.id, "wet_watercolor");
        assert!((p.water_amount - 0.78).abs() < 1e-6);
        assert!((p.water_diffusion - 0.65).abs() < 1e-6);
        assert!((p.granulation - 0.55).abs() < 1e-6);
        assert!((p.backrun_strength - 0.60).abs() < 1e-6);
    }
    for id in ["impasto_oil", "impasto-oil"] {
        let p = BrushPreset::from_id(id, 12.0);
        assert_eq!(p.id, "impasto_oil");
        assert!((p.impasto_depth - 0.78).abs() < 1e-6);
        assert!((p.impasto_gloss - 0.55).abs() < 1e-6);
    }
    for id in ["palette_knife", "palette-knife"] {
        let p = BrushPreset::from_id(id, 12.0);
        assert_eq!(p.id, "palette_knife");
        assert!((p.impasto_depth - 0.65).abs() < 1e-6);
        assert!((p.impasto_gloss - 0.65).abs() < 1e-6);
    }

    let wet_preset = BrushPreset::default_wet_watercolor(10.0);
    let mut gen = DabGenerator::new();
    gen.begin_stroke();
    let dabs = gen.add_point(
        &wet_preset,
        [0.1, 0.3, 0.8, 1.0],
        StrokePoint {
            x: 50.0,
            y: 50.0,
            pressure: 0.8,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
    );
    assert_eq!(dabs.len(), 1);
    assert!((dabs[0].water_amount - 0.78).abs() < 1e-6);
    assert!((dabs[0].water_diffusion - 0.65).abs() < 1e-6);
    assert!((dabs[0].granulation - 0.55).abs() < 1e-6);
    assert!((dabs[0].backrun_strength - 0.60).abs() < 1e-6);

    // Zero-overhead bit-exact check for rasterize_dab_into_tile and inactive media pipeline.
    let coord = TileCoord { x: 0, y: 0 };
    let dab_zero = BrushDab {
        x: 64.0,
        y: 64.0,
        radius: 12.0,
        opacity: 0.75,
        hardness: 0.6,
        color: [0.2, 0.5, 0.9, 1.0],
        ..BrushDab::default()
    };
    let dab_tiny = BrushDab {
        water_amount: 1e-6,
        water_diffusion: 1e-6,
        granulation: 1e-6,
        backrun_strength: 1e-6,
        impasto_depth: 1e-6,
        impasto_gloss: 1e-6,
        ..dab_zero
    };

    let mut tile_a = TileBuffer::new_empty();
    let mut tile_b = TileBuffer::new_empty();
    rasterize_dab_into_tile(&mut tile_a, coord, &dab_zero, false, false);
    rasterize_dab_into_tile(&mut tile_b, coord, &dab_tiny, false, false);
    assert_eq!(tile_a.content_hash(), tile_b.content_hash());

    let mut mix_a: HashMap<TileCoord, TileBuffer> = HashMap::from([(coord, tile_a.clone())]);
    let mut mix_b: HashMap<TileCoord, TileBuffer> = HashMap::from([(coord, tile_b.clone())]);
    let cfg = SmudgeConfig::default();
    let mut state_a = SmudgeState::new();
    let mut state_b = SmudgeState::new();
    apply_mixing_dab(
        &mut mix_a,
        None,
        &mut state_a,
        &cfg,
        &dab_zero,
        false,
        None,
        None,
        None,
    );
    apply_mixing_dab(
        &mut mix_b,
        None,
        &mut state_b,
        &cfg,
        &dab_tiny,
        false,
        None,
        None,
        None,
    );
    assert_eq!(mix_a[&coord].content_hash(), mix_b[&coord].content_hash());

    let mut color_tiles: HashMap<TileCoord, TileBuffer> = HashMap::from([(coord, tile_a.clone())]);
    let mut media_tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
    let mut touched_c = HashSet::new();
    let mut touched_m = HashSet::new();
    let inactive_params = MediaPhysicsParams::from_dab(&dab_tiny, false);
    assert!(!inactive_params.is_any_active());

    stamp_media_dab(
        &mut media_tiles,
        &|_| None,
        &dab_tiny,
        &inactive_params,
        false,
        None,
        None,
        None,
        &mut touched_m,
    );
    assert!(media_tiles.is_empty());
    assert!(touched_m.is_empty());

    diffuse_watercolor_tiles(
        &mut color_tiles,
        &mut media_tiles,
        &|_| None,
        &|_| None,
        RectU32::new(40, 40, 48, 48),
        (256, 256),
        &inactive_params,
        None,
        false,
        None,
        &mut touched_c,
        &mut touched_m,
    );
    assert!(touched_c.is_empty());
    assert!(touched_m.is_empty());
    assert_eq!(color_tiles[&coord].content_hash(), tile_a.content_hash());
}

#[test]
fn m9_02_watercolor_diffusion_spreads_anisotropically_and_forms_backrun() {
    use saier_brush::{diffuse_watercolor_tiles, stamp_media_dab, MediaPhysicsParams};
    use saier_scene::u16_to_f32;
    use std::collections::{HashMap, HashSet};

    let coord = TileCoord { x: 0, y: 0 };
    let dab = BrushDab {
        x: 64.5,
        y: 64.5,
        radius: 10.0,
        opacity: 0.80,
        hardness: 0.85,
        color: [0.15, 0.45, 0.85, 1.0],
        texture_kind: BrushTextureKind::WatercolorColdPress,
        texture_scale: 1.0,
        water_amount: 0.85,
        water_diffusion: 0.85,
        granulation: 0.55,
        backrun_strength: 0.80,
        ..BrushDab::default()
    };
    let params = MediaPhysicsParams::from_dab(&dab, false);

    let mut base_color_tile = TileBuffer::new_empty();
    rasterize_dab_into_tile(&mut base_color_tile, coord, &dab, false, false);
    assert_eq!(base_color_tile.get_pixel(77, 64), [0, 0, 0, 0]);

    let mut color_tiles = HashMap::from([(coord, base_color_tile.clone())]);
    let mut media_tiles = HashMap::new();
    let mut touched_m = HashSet::new();
    stamp_media_dab(
        &mut media_tiles,
        &|_| None,
        &dab,
        &params,
        false,
        None,
        None,
        None,
        &mut touched_m,
    );
    assert!(!media_tiles.is_empty());

    // Clone pre-backrun state so we can compare backrun=0 vs backrun=0.80 at the wet/dry rim.
    let mut color_no_backrun = color_tiles.clone();
    let mut media_no_backrun = media_tiles.clone();
    let mut params_no_backrun = params;
    params_no_backrun.backrun_strength = 0.0;

    let roi = RectU32::new(50, 50, 30, 30);
    let mut tc1 = HashSet::new();
    let mut tm1 = HashSet::new();
    diffuse_watercolor_tiles(
        &mut color_tiles,
        &mut media_tiles,
        &|_| None,
        &|_| None,
        roi,
        (256, 256),
        &params,
        None,
        false,
        None,
        &mut tc1,
        &mut tm1,
    );

    let mut tc2 = HashSet::new();
    let mut tm2 = HashSet::new();
    diffuse_watercolor_tiles(
        &mut color_no_backrun,
        &mut media_no_backrun,
        &|_| None,
        &|_| None,
        roi,
        (256, 256),
        &params_no_backrun,
        None,
        false,
        None,
        &mut tc2,
        &mut tm2,
    );

    let diffused_tile = &color_tiles[&coord];
    let no_backrun_tile = &color_no_backrun[&coord];

    // 1. Paint spread beyond original dab radius (outer=10.5px -> r=11.0px at (75, 64) was 0 before).
    assert_eq!(base_color_tile.get_pixel(75, 64), [0, 0, 0, 0]);
    let fringe_px = diffused_tile.get_pixel(75, 64);
    assert!(
        fringe_px[3] > 0,
        "expected watercolor diffusion to spread outside original dab radius: {fringe_px:?}"
    );

    // 2. Anisotropy: symmetric offsets at r=11 around (64.5, 64.5) are not identical due to paper grain.
    let samples = [
        diffused_tile.get_pixel(75, 64),
        diffused_tile.get_pixel(53, 64),
        diffused_tile.get_pixel(64, 75),
        diffused_tile.get_pixel(64, 53),
    ];
    let all_equal = samples.windows(2).all(|w| w[0] == w[1]);
    assert!(
        !all_equal,
        "expected anisotropic paper-guided diffusion across directions, got {samples:?}"
    );

    // 3. Backrun / coffee-ring: boundary pixels near wet/dry edge become denser/darker than no-backrun,
    //    while wet interior is slightly diluted compared to no-backrun.
    let mut rim_alpha_backrun = 0.0_f32;
    let mut rim_alpha_plain = 0.0_f32;
    let mut rim_luma_backrun = 0.0_f32;
    let mut rim_luma_plain = 0.0_f32;
    let mut rim_count = 0usize;
    for y in 52..77 {
        for x in 52..77 {
            let d = (x as f32 + 0.5 - 64.5).hypot(y as f32 + 0.5 - 64.5);
            if (9.5..=11.5).contains(&d) {
                let pb = diffused_tile.get_pixel(x, y);
                let pp = no_backrun_tile.get_pixel(x, y);
                let ab = u16_to_f32(pb[3]);
                let ap = u16_to_f32(pp[3]);
                if ab > 1e-3 && ap > 1e-3 {
                    rim_alpha_backrun += ab;
                    rim_alpha_plain += ap;
                    // Straight luminance = premul_luma / a
                    let lb = (0.2126 * u16_to_f32(pb[0])
                        + 0.7152 * u16_to_f32(pb[1])
                        + 0.0722 * u16_to_f32(pb[2]))
                        / ab;
                    let lp = (0.2126 * u16_to_f32(pp[0])
                        + 0.7152 * u16_to_f32(pp[1])
                        + 0.0722 * u16_to_f32(pp[2]))
                        / ap;
                    rim_luma_backrun += lb;
                    rim_luma_plain += lp;
                    rim_count += 1;
                }
            }
        }
    }
    assert!(rim_count > 10);
    assert!(
        rim_alpha_backrun > rim_alpha_plain,
        "expected backrun to increase rim alpha: backrun={rim_alpha_backrun} vs plain={rim_alpha_plain}"
    );
    assert!(
        rim_luma_backrun < rim_luma_plain,
        "expected backrun to darken rim straight luminance: backrun={rim_luma_backrun} vs plain={rim_luma_plain}"
    );

    let center_backrun = u16_to_f32(diffused_tile.get_pixel(64, 64)[3]);
    let center_plain = u16_to_f32(no_backrun_tile.get_pixel(64, 64)[3]);
    assert!(
        center_backrun < center_plain,
        "expected backrun to lightly dilute wet interior: backrun={center_backrun} vs plain={center_plain}"
    );
}

#[test]
fn m9_02_watercolor_pigment_diffusion_yellow_blue_turns_green() {
    use saier_brush::{diffuse_watercolor_tiles, stamp_media_dab, MediaPhysicsParams};
    use saier_scene::u16_to_f32;
    use std::collections::{HashMap, HashSet};

    let coord = TileCoord { x: 0, y: 0 };
    let yellow_dab = BrushDab {
        x: 53.0,
        y: 64.0,
        radius: 11.0,
        opacity: 0.9,
        hardness: 0.95,
        color: [1.0, 0.85, 0.0, 1.0],
        texture_kind: BrushTextureKind::WatercolorColdPress,
        pigment_mix: 1.0,
        water_amount: 0.85,
        water_diffusion: 0.90,
        ..BrushDab::default()
    };
    let blue_dab = BrushDab {
        x: 76.0,
        y: 64.0,
        color: [0.0, 0.15, 0.95, 1.0],
        ..yellow_dab
    };

    let mut color_tiles = HashMap::from([(coord, TileBuffer::new_empty())]);
    let mut media_tiles = HashMap::new();
    let mut tm = HashSet::new();

    if let Some(t) = color_tiles.get_mut(&coord) {
        rasterize_dab_into_tile(t, coord, &yellow_dab, false, false);
        rasterize_dab_into_tile(t, coord, &blue_dab, false, false);
    }
    let params = MediaPhysicsParams::from_dab(&yellow_dab, false);
    stamp_media_dab(
        &mut media_tiles,
        &|_| None,
        &yellow_dab,
        &params,
        false,
        None,
        None,
        None,
        &mut tm,
    );
    stamp_media_dab(
        &mut media_tiles,
        &|_| None,
        &blue_dab,
        &params,
        false,
        None,
        None,
        None,
        &mut tm,
    );

    // Before diffusion, the gap pixel (64, 64) is empty.
    assert_eq!(color_tiles[&coord].get_pixel(64, 64), [0, 0, 0, 0]);

    let mut tc = HashSet::new();
    diffuse_watercolor_tiles(
        &mut color_tiles,
        &mut media_tiles,
        &|_| None,
        &|_| None,
        RectU32::new(38, 48, 54, 32),
        (256, 256),
        &params,
        None,
        false,
        None,
        &mut tc,
        &mut tm,
    );

    let mid_px = color_tiles[&coord].get_pixel(64, 64);
    let r = u16_to_f32(mid_px[0]);
    let g = u16_to_f32(mid_px[1]);
    let b = u16_to_f32(mid_px[2]);
    let a = u16_to_f32(mid_px[3]);
    assert!(
        a > 0.02,
        "expected mixed paint at interface (64,64), got a={a}"
    );
    assert!(
        g > r && g > b,
        "expected green-dominant KM pigment diffusion at yellow/blue interface: r={r}, g={g}, b={b}, a={a}"
    );
}

#[test]
fn m9_02_dry_media_tile_clears_wetness_preserves_impasto() {
    use saier_brush::dry_media_tile_buffer;
    use saier_scene::{
        f32_to_u16, MEDIA_CH_GLOSS, MEDIA_CH_HEIGHT, MEDIA_CH_PRESENCE, MEDIA_CH_WETNESS,
    };

    // 1. Wet-only tile dries to None.
    let mut wet_only = TileBuffer::new_empty();
    let w_u16 = f32_to_u16(0.72);
    wet_only.set_pixel(10, 10, [0, w_u16, 0, w_u16]);
    assert!(dry_media_tile_buffer(&wet_only).is_none());

    // 2. Mixed tile with wetness + impasto clears wetness and preserves impasto height & gloss.
    let mut mixed = TileBuffer::new_empty();
    let h_u16 = f32_to_u16(0.64);
    let g_u16 = f32_to_u16(0.55);
    mixed.set_pixel(20, 20, [0, w_u16, 0, w_u16]);
    mixed.set_pixel(30, 30, [h_u16, w_u16, g_u16, h_u16.max(w_u16)]);

    let dried = dry_media_tile_buffer(&mixed).expect("impasto tile remains non-empty");
    assert_eq!(dried.get_pixel(20, 20), [0, 0, 0, 0]);
    let p30 = dried.get_pixel(30, 30);
    assert_eq!(p30[MEDIA_CH_HEIGHT], h_u16);
    assert_eq!(p30[MEDIA_CH_WETNESS], 0);
    assert_eq!(p30[MEDIA_CH_GLOSS], g_u16);
    assert_eq!(p30[MEDIA_CH_PRESENCE], h_u16);
}

#[test]
fn m9_02_impasto_stamp_ridge_palette_knife_and_erase() {
    use saier_brush::{stamp_media_dab, MediaPhysicsParams};
    use saier_scene::{
        f32_to_u16, u16_to_f32, MEDIA_CH_GLOSS, MEDIA_CH_HEIGHT, MEDIA_CH_PRESENCE,
        MEDIA_CH_WETNESS,
    };
    use std::collections::{HashMap, HashSet};

    let coord = TileCoord { x: 0, y: 0 };
    let impasto_dab = BrushDab {
        x: 64.0,
        y: 64.0,
        radius: 16.0,
        opacity: 0.95,
        hardness: 0.70,
        roundness: 0.80,
        rotation: 0.25,
        impasto_depth: 0.80,
        impasto_gloss: 0.65,
        ..BrushDab::default()
    };
    let impasto_params = MediaPhysicsParams::from_dab(&impasto_dab, false);
    let mut media_tiles = HashMap::new();
    let mut touched = HashSet::new();

    stamp_media_dab(
        &mut media_tiles,
        &|_| None,
        &impasto_dab,
        &impasto_params,
        false,
        None,
        None,
        None,
        &mut touched,
    );
    assert!(touched.contains(&coord));
    let t = &media_tiles[&coord];
    let center_px = t.get_pixel(64, 64);
    assert!(u16_to_f32(center_px[MEDIA_CH_HEIGHT]) > 0.4);
    assert!((u16_to_f32(center_px[MEDIA_CH_GLOSS]) - 0.65).abs() < 0.08);
    assert_eq!(
        center_px[MEDIA_CH_PRESENCE],
        center_px[MEDIA_CH_HEIGHT].max(center_px[MEDIA_CH_WETNESS])
    );

    // Bristle groove variation along rotated Y inside the dab interior.
    let groove_heights: Vec<f32> = (60..69)
        .map(|y| u16_to_f32(t.get_pixel(64, y)[MEDIA_CH_HEIGHT]))
        .collect();
    let min_gh = groove_heights.iter().copied().fold(f32::INFINITY, f32::min);
    let max_gh = groove_heights.iter().copied().fold(0.0_f32, f32::max);
    assert!(
        max_gh - min_gh > 0.05,
        "expected directional bristle groove height modulation: {groove_heights:?}"
    );

    // Palette knife flattens an existing uniform impasto mound interior and raises a rim ridge.
    let mut mound = TileBuffer::new_empty();
    let h_init = f32_to_u16(0.60);
    let g_init = f32_to_u16(0.30);
    for y in 40..90 {
        for x in 40..90 {
            mound.set_pixel(x, y, [h_init, 0, g_init, h_init]);
        }
    }
    let mut knife_tiles = HashMap::from([(coord, mound)]);
    let knife_dab = BrushDab {
        x: 64.5,
        y: 64.5,
        radius: 14.0,
        opacity: 1.0,
        hardness: 0.90,
        roundness: 1.0,
        impasto_depth: 0.70,
        impasto_gloss: 0.70,
        ..BrushDab::default()
    };
    let knife_params = MediaPhysicsParams::from_dab(&knife_dab, true);
    let mut knife_touched = HashSet::new();
    stamp_media_dab(
        &mut knife_tiles,
        &|_| None,
        &knife_dab,
        &knife_params,
        false,
        None,
        None,
        None,
        &mut knife_touched,
    );
    let kt = &knife_tiles[&coord];
    let knife_center_h = u16_to_f32(kt.get_pixel(64, 64)[MEDIA_CH_HEIGHT]);
    let knife_rim_h = u16_to_f32(kt.get_pixel(75, 64)[MEDIA_CH_HEIGHT]); // r_norm ~= 11 / 14 ~= 0.786
    assert!(
        knife_center_h < 0.59,
        "expected palette knife to flatten interior below 0.60, got {knife_center_h}"
    );
    assert!(
        knife_rim_h > knife_center_h + 0.10,
        "expected palette knife to push raised rim ridge above interior: rim={knife_rim_h}, center={knife_center_h}"
    );

    // Erasing clears media channels back to empty.
    let erase_dab = BrushDab {
        x: 64.0,
        y: 64.0,
        radius: 32.0,
        opacity: 1.0,
        hardness: 1.0,
        ..BrushDab::default()
    };
    let mut erase_touched = HashSet::new();
    stamp_media_dab(
        &mut media_tiles,
        &|_| None,
        &erase_dab,
        &MediaPhysicsParams::default(),
        true,
        None,
        None,
        None,
        &mut erase_touched,
    );
    assert!(media_tiles[&coord].is_empty());
}

#[test]
fn m9_02_brush_package_roundtrip_preserves_media_physics() {
    use saier_brush::{export_single_preset_package, parse_brush_package_json};

    let presets = [
        BrushPreset::default_wet_watercolor(14.0),
        BrushPreset::default_impasto_oil(18.0),
        BrushPreset::default_palette_knife(20.0),
    ];

    for orig in &presets {
        let json = export_single_preset_package(orig, None).unwrap();
        let decoded = parse_brush_package_json(&json).unwrap();
        let rt = &decoded.presets[0];
        assert!((rt.water_amount - orig.water_amount).abs() < 1e-5);
        assert!((rt.water_diffusion - orig.water_diffusion).abs() < 1e-5);
        assert!((rt.granulation - orig.granulation).abs() < 1e-5);
        assert!((rt.backrun_strength - orig.backrun_strength).abs() < 1e-5);
        assert!((rt.impasto_depth - orig.impasto_depth).abs() < 1e-5);
        assert!((rt.impasto_gloss - orig.impasto_gloss).abs() < 1e-5);
    }

    // Default pen should omit inactive media physics fields from JSON.
    let pen_json = export_single_preset_package(&BrushPreset::default_pen(8.0), None).unwrap();
    assert!(!pen_json.contains("waterAmount"));
    assert!(!pen_json.contains("waterDiffusion"));
    assert!(!pen_json.contains("granulation"));
    assert!(!pen_json.contains("backrunStrength"));
    assert!(!pen_json.contains("impastoDepth"));
    assert!(!pen_json.contains("impastoGloss"));
}

#[test]
fn m9_02_diffusion_conserves_isolated_dab_alpha() {
    use saier_brush::{diffuse_watercolor_buffers, MediaPhysicsParams};

    let w = 17usize;
    let h = 17usize;
    let len = w * h;
    let mut color = vec![[0.0_f32; 4]; len];
    let mut wetness = vec![0.0_f32; len];
    let paper = vec![0.0_f32; len];

    // Isolated opaque wet pixel at center (8, 8) with zero pigment on neighbors.
    let center = 8 * w + 8;
    color[center] = [0.8, 0.2, 0.1, 1.0];
    wetness[center] = 1.0;

    let before_alpha: f32 = color.iter().map(|c| c[3]).sum();
    let params = MediaPhysicsParams {
        water_amount: 1.0,
        water_diffusion: 1.0,
        granulation: 0.0,
        backrun_strength: 0.0,
        pigment_mix: 0.0,
        ..MediaPhysicsParams::default()
    };

    diffuse_watercolor_buffers(&mut color, &mut wetness, &paper, w, h, &params, false);

    let after_alpha: f32 = color.iter().map(|c| c[3]).sum();
    assert!(
        after_alpha <= before_alpha + 1e-3,
        "isolated wet pixel must conserve total alpha: before={before_alpha}, after={after_alpha}"
    );
    assert!(
        (after_alpha - before_alpha).abs() < 1e-3,
        "expected near-exact alpha conservation on flat paper: before={before_alpha}, after={after_alpha}"
    );
    assert!(
        color[center][3] < 1.0,
        "center pixel must debit outgoing pigment to neighbors (got {})",
        color[center][3]
    );
}

#[test]
fn m9_02_lock_alpha_blocks_hidden_media_deposits() {
    use saier_brush::{
        diffuse_watercolor_tiles, stamp_media_dab_with_alpha_lock, MediaPhysicsParams,
    };
    use saier_scene::{
        f32_to_u16, u16_to_f32, RectU32, TileBuffer, TileCoord, MEDIA_CH_HEIGHT, MEDIA_CH_WETNESS,
    };
    use std::collections::{HashMap, HashSet};

    let coord = TileCoord { x: 0, y: 0 };
    let mut color_tile = TileBuffer::new_empty();
    // Only top-left 32x32..64x64 has opaque paint; (16, 16) is transparent.
    for y in 32..64u32 {
        for x in 32..64u32 {
            color_tile.set_pixel(x, y, [f32_to_u16(0.5), 0, 0, u16::MAX]);
        }
    }
    let mut color_tiles = HashMap::from([(coord, color_tile)]);
    let mut media_tiles = HashMap::new();

    let dab = BrushDab {
        x: 32.0,
        y: 32.0,
        radius: 24.0,
        opacity: 1.0,
        hardness: 1.0,
        water_amount: 0.9,
        water_diffusion: 0.75,
        impasto_depth: 0.8,
        impasto_gloss: 0.7,
        ..BrushDab::default()
    };
    let params = MediaPhysicsParams::from_dab(&dab, false);
    let mut touched = HashSet::new();
    let no_base = |_: TileCoord| None;

    stamp_media_dab_with_alpha_lock(
        &mut media_tiles,
        &no_base,
        &dab,
        &params,
        false,
        true,
        Some(&color_tiles),
        Some(&no_base),
        None,
        None,
        None,
        &mut touched,
    );

    let mt = &media_tiles[&coord];
    // Transparent pixel inside dab footprint (20, 20) must have zero height & zero wetness.
    assert_eq!(mt.get_pixel(20, 20), [0, 0, 0, 0]);
    // Opaque pixel inside dab footprint (40, 40) must receive both height & wetness.
    assert!(u16_to_f32(mt.get_pixel(40, 40)[MEDIA_CH_HEIGHT]) > 0.2);
    assert!(u16_to_f32(mt.get_pixel(40, 40)[MEDIA_CH_WETNESS]) > 0.2);

    // Diffusion with lock_alpha = true must also never write wetness onto transparent pixels.
    let mut touched_c = HashSet::new();
    let mut touched_m = HashSet::new();
    diffuse_watercolor_tiles(
        &mut color_tiles,
        &mut media_tiles,
        &no_base,
        &no_base,
        RectU32::new(16, 16, 48, 48),
        (256, 256),
        &params,
        None,
        true,
        None,
        &mut touched_c,
        &mut touched_m,
    );
    let mt_after = &media_tiles[&coord];
    assert_eq!(mt_after.get_pixel(31, 32)[MEDIA_CH_WETNESS], 0);
    assert_eq!(mt_after.get_pixel(20, 20)[MEDIA_CH_WETNESS], 0);
}

#[test]
fn m9_02_chunked_large_roi_and_wet_interior_have_no_fake_backrun_rim() {
    use saier_brush::{
        diffuse_watercolor_tiles, diffuse_watercolor_tiles_with_solver, MediaPhysicsParams,
        MAX_DIFFUSION_CHUNK_DIM,
    };
    use saier_scene::{
        f32_to_u16, u16_to_f32, RectU32, TileBuffer, TileCoord, MEDIA_CH_WETNESS, TILE_SIZE,
    };
    use std::collections::{HashMap, HashSet};

    // 1. Wet interior: stamping/diffusing a sub-ROI inside a larger uniform wet wash must not
    //    darken the ROI rectangle border.
    let coord = TileCoord { x: 0, y: 0 };
    let mut color_t = TileBuffer::new_empty();
    let mut media_t = TileBuffer::new_empty();
    let wash_c = [
        f32_to_u16(0.35),
        f32_to_u16(0.45),
        f32_to_u16(0.65),
        f32_to_u16(0.8),
    ];
    let wash_w = f32_to_u16(0.75);
    for y in 16..144u32 {
        for x in 16..144u32 {
            color_t.set_pixel(x, y, wash_c);
            media_t.set_pixel(x, y, [0, wash_w, 0, wash_w]);
        }
    }
    let mut color_tiles = HashMap::from([(coord, color_t)]);
    let mut media_tiles = HashMap::from([(coord, media_t)]);
    let params = MediaPhysicsParams {
        water_amount: 0.75,
        water_diffusion: 0.75,
        granulation: 0.0,
        backrun_strength: 0.9,
        pigment_mix: 0.0,
        ..MediaPhysicsParams::default()
    };
    let mut tc = HashSet::new();
    let mut tm = HashSet::new();
    let no_base = |_: TileCoord| None;
    // ROI (48, 48, 64, 64) sits well inside the uniform wet wash [16..144, 16..144].
    diffuse_watercolor_tiles(
        &mut color_tiles,
        &mut media_tiles,
        &no_base,
        &no_base,
        RectU32::new(48, 48, 64, 64),
        (256, 256),
        &params,
        None,
        false,
        None,
        &mut tc,
        &mut tm,
    );
    // The ROI boundary pixels (e.g. x=48, y=80) and spread-pad border (x=44, y=80) must NOT have
    // a dark coffee-ring rim compared to the interior (x=80, y=80).
    let interior_r = u16_to_f32(color_tiles[&coord].get_pixel(80, 80)[0]);
    let roi_edge_r = u16_to_f32(color_tiles[&coord].get_pixel(48, 80)[0]);
    let pad_edge_r = u16_to_f32(color_tiles[&coord].get_pixel(44, 80)[0]);
    assert!(
        (roi_edge_r - interior_r).abs() < 0.02 && (pad_edge_r - interior_r).abs() < 0.02,
        "wet interior ROI edge should not form a fake backrun rim: interior={interior_r}, roi_edge={roi_edge_r}, pad_edge={pad_edge_r}"
    );

    // 2. Large ROI (> MAX_DIFFUSION_CHUNK_DIM) chunks cleanly without exceeding chunk bounds
    //    and diffuses seamlessly across the 512px chunk boundary.
    let canvas_dim = 1024u32;
    let mut big_color = HashMap::new();
    let mut big_media = HashMap::new();
    for ty in 0..4i32 {
        for tx in 0..4i32 {
            let c = TileCoord { x: tx, y: ty };
            let mut ct = TileBuffer::new_empty();
            let mut mt = TileBuffer::new_empty();
            for y in 0..TILE_SIZE {
                for x in 0..TILE_SIZE {
                    let gx = (tx as u32) * TILE_SIZE + x;
                    let gy = (ty as u32) * TILE_SIZE + y;
                    if (200..800).contains(&gx) && (200..800).contains(&gy) {
                        ct.set_pixel(x, y, wash_c);
                        mt.set_pixel(x, y, [0, wash_w, 0, wash_w]);
                    }
                }
            }
            big_color.insert(c, ct);
            big_media.insert(c, mt);
        }
    }
    let mut max_solver_dim = 0usize;
    let mut chunk_calls = 0usize;
    let mut tc2 = HashSet::new();
    let mut tm2 = HashSet::new();
    diffuse_watercolor_tiles_with_solver(
        &mut big_color,
        &mut big_media,
        &no_base,
        &no_base,
        RectU32::new(100, 100, 800, 800),
        (canvas_dim, canvas_dim),
        &params,
        None,
        false,
        None,
        &mut tc2,
        &mut tm2,
        |c, w, p, bw, bh, prms, la| {
            chunk_calls += 1;
            max_solver_dim = max_solver_dim.max(bw).max(bh);
            saier_brush::diffuse_watercolor_buffers(c, w, p, bw, bh, prms, la);
        },
    );
    assert!(
        chunk_calls >= 4,
        "expected 800x800 ROI to split into >= 4 chunks"
    );
    assert!(
        max_solver_dim <= (MAX_DIFFUSION_CHUNK_DIM + 24) as usize,
        "chunked solver dim {max_solver_dim} exceeded bounded chunk + halo"
    );
    // Check seam continuity across chunk boundary x = 100 - 4 + 512 = 608 against an
    // unchunked reference covering [592..624, 340..372].
    let ref_x0 = 592u32;
    let ref_y0 = 340u32;
    let ref_dim = 32usize;
    let mut ref_c = vec![[0.0_f32; 4]; ref_dim * ref_dim];
    let mut ref_w = vec![0.0_f32; ref_dim * ref_dim];
    let mut ref_p = vec![0.0_f32; ref_dim * ref_dim];
    for ry in 0..ref_dim {
        for rx in 0..ref_dim {
            let gx = ref_x0 + rx as u32;
            let gy = ref_y0 + ry as u32;
            let idx = ry * ref_dim + rx;
            if (200..800).contains(&gx) && (200..800).contains(&gy) {
                ref_c[idx] = [
                    u16_to_f32(wash_c[0]),
                    u16_to_f32(wash_c[1]),
                    u16_to_f32(wash_c[2]),
                    u16_to_f32(wash_c[3]),
                ];
                ref_w[idx] = u16_to_f32(wash_w);
            }
            ref_p[idx] = saier_brush::sample_paper_height(
                gx as i32,
                gy as i32,
                params.texture_kind,
                params.texture_scale,
                None,
            );
        }
    }
    saier_brush::diffuse_watercolor_buffers(
        &mut ref_c, &mut ref_w, &ref_p, ref_dim, ref_dim, &params, false,
    );
    for gx in 604..=611u32 {
        let gy = 356u32;
        let coord = TileCoord {
            x: (gx / TILE_SIZE) as i32,
            y: (gy / TILE_SIZE) as i32,
        };
        let chunked_w = u16_to_f32(
            big_media[&coord].get_pixel(gx % TILE_SIZE, gy % TILE_SIZE)[MEDIA_CH_WETNESS],
        );
        let ref_idx = ((gy - ref_y0) as usize) * ref_dim + ((gx - ref_x0) as usize);
        assert!(
            (chunked_w - ref_w[ref_idx]).abs() < 1e-4,
            "chunk boundary seam mismatch at x={gx}: chunked={chunked_w}, unchunked={}",
            ref_w[ref_idx]
        );
    }
}

#[test]
fn m9_03_inactive_color_dynamics_and_dual_brush_are_bit_exact() {
    use saier_brush::{
        apply_color_dynamics, rasterize_dab_into_tile_with_tip, rasterize_dab_into_tile_with_tips,
        BrushPreset, CustomBrushTip, DabGenerator, SplitMix64, StrokePoint,
    };
    use saier_scene::{TileBuffer, TileCoord};

    let fg = [0.75, 0.25, 0.15, 1.0];
    let bg = Some([0.1, 0.6, 0.85, 1.0]);
    let preset = BrushPreset::default_pen(8.0);

    // 1. Inactive color dynamics returns fg_linear unchanged and does not advance RNG.
    let mut rng_a = SplitMix64::new(42);
    let mut rng_b = SplitMix64::new(42);
    let out = apply_color_dynamics(fg, bg, 0.4, 1.2, &preset, &mut rng_a);
    assert_eq!(out, fg);
    assert_eq!(rng_a.next_f32(), rng_b.next_f32());

    // 2. Inactive dual brush & color dynamics produce bit-exact dabs vs legacy flow.
    let pts = [
        StrokePoint {
            x: 16.0,
            y: 32.0,
            pressure: 0.5,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
        StrokePoint {
            x: 64.0,
            y: 40.0,
            pressure: 0.85,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 16.0,
        },
        StrokePoint {
            x: 112.0,
            y: 48.0,
            pressure: 0.7,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 32.0,
        },
    ];

    let mut gen1 = DabGenerator::new();
    let mut gen2 = DabGenerator::new();
    gen1.begin_stroke();
    gen2.begin_stroke();
    let mut dabs1 = Vec::new();
    let mut dabs2 = Vec::new();
    for pt in pts {
        dabs1.extend(gen1.add_point(&preset, fg, pt));
        dabs2.extend(gen2.add_point_with_secondary(&preset, fg, bg, pt));
    }
    dabs1.extend(gen1.finish_stroke(&preset, fg));
    dabs2.extend(gen2.finish_stroke_with_secondary(&preset, fg, bg));
    assert_eq!(dabs1, dabs2);

    // 3. `rasterize_dab_into_tile_with_tips(..., None)` is bit-identical to `rasterize_dab_into_tile_with_tip`.
    let mut t1 = TileBuffer::new_empty();
    let mut t2 = TileBuffer::new_empty();
    let coord = TileCoord { x: 0, y: 0 };
    let tip = CustomBrushTip::builtin_by_id_cached("bristle").unwrap();
    for dab in &dabs1 {
        rasterize_dab_into_tile_with_tip(&mut t1, coord, dab, false, false, None, None, Some(tip));
        rasterize_dab_into_tile_with_tips(
            &mut t2,
            coord,
            dab,
            false,
            false,
            None,
            None,
            Some(tip),
            None,
        );
    }
    assert_eq!(t1.as_pixels(), t2.as_pixels());
}

#[test]
fn m9_03_color_dynamics_deterministic_seed_pressure_velocity_and_fg_bg() {
    use saier_brush::{apply_color_dynamics, BrushPreset, DabGenerator, SplitMix64, StrokePoint};

    let fg = [0.80, 0.18, 0.12, 1.0];
    let bg = [0.12, 0.24, 0.88, 1.0];

    let foliage = BrushPreset::from_id("foliage_dynamics", 10.0);
    assert_eq!(foliage.id, "foliage_dynamics");
    assert_eq!(foliage.tip_id, "speckle");

    // 1. Same seed -> identical dabs; different seed -> divergent colors.
    let run_stroke = |seed: u64| {
        let mut p = foliage.clone();
        p.seed = seed;
        let mut gen = DabGenerator::new();
        gen.begin_stroke_with_seed(seed);
        let mut dabs = gen.add_point_with_secondary(
            &p,
            fg,
            Some(bg),
            StrokePoint {
                x: 20.0,
                y: 20.0,
                pressure: 0.4,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 0.0,
            },
        );
        dabs.extend(gen.add_point_with_secondary(
            &p,
            fg,
            Some(bg),
            StrokePoint {
                x: 80.0,
                y: 20.0,
                pressure: 0.9,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 16.0,
            },
        ));
        dabs.extend(gen.finish_stroke_with_secondary(&p, fg, Some(bg)));
        dabs
    };
    let dabs_a1 = run_stroke(12345);
    let dabs_a2 = run_stroke(12345);
    let dabs_b = run_stroke(67890);
    assert_eq!(dabs_a1, dabs_a2);
    assert!(dabs_a1.len() >= 3);
    assert_ne!(dabs_a1[0].color, dabs_b[0].color);

    // 2. Pressure shift moves monotonically toward bg / higher saturation & lightness shift.
    let mut press_preset = BrushPreset::default_pen(8.0);
    press_preset.color_pressure_shift = 0.85;
    let mut rng_low = SplitMix64::new(7);
    let mut rng_mid = SplitMix64::new(7);
    let mut rng_high = SplitMix64::new(7);
    let c_low = apply_color_dynamics(fg, Some(bg), 0.1, 0.0, &press_preset, &mut rng_low);
    let c_mid = apply_color_dynamics(fg, Some(bg), 0.5, 0.0, &press_preset, &mut rng_mid);
    let c_high = apply_color_dynamics(fg, Some(bg), 0.95, 0.0, &press_preset, &mut rng_high);
    // Low pressure mixes more toward blue bg (higher B channel than high pressure).
    assert!(
        c_low[2] > c_mid[2] && c_mid[2] > c_high[2],
        "expected monotonic pressure color shift on B: low={}, mid={}, high={}",
        c_low[2],
        c_mid[2],
        c_high[2]
    );

    // 3. Velocity shift moves monotonically with stroke speed.
    let mut vel_preset = BrushPreset::default_pen(8.0);
    vel_preset.color_velocity_shift = 0.90;
    let mut r1 = SplitMix64::new(9);
    let mut r2 = SplitMix64::new(9);
    let mut r3 = SplitMix64::new(9);
    let v_slow = apply_color_dynamics(fg, Some(bg), 0.7, 0.1, &vel_preset, &mut r1);
    let v_med = apply_color_dynamics(fg, Some(bg), 0.7, 1.2, &vel_preset, &mut r2);
    let v_fast = apply_color_dynamics(fg, Some(bg), 0.7, 2.5, &vel_preset, &mut r3);
    assert!(
        v_fast[2] > v_med[2] && v_med[2] > v_slow[2],
        "expected monotonic velocity color shift on B: slow={}, med={}, fast={}",
        v_slow[2],
        v_med[2],
        v_fast[2]
    );

    // 4. fg_bg_jitter mixes toward secondary color.
    let mut fg_bg_preset = BrushPreset::default_pen(8.0);
    fg_bg_preset.fg_bg_jitter = 1.0;
    let mut r_fgbg = SplitMix64::new(77);
    let mixed = apply_color_dynamics(fg, Some(bg), 0.5, 0.0, &fg_bg_preset, &mut r_fgbg);
    assert!(mixed[2] > fg[2] && mixed[0] < fg[0]);
}

#[test]
fn m9_03_dual_brush_blend_modes_modulate_alpha_deterministically() {
    use saier_brush::{
        apply_mixing_dab_with_dual_tip, combine_dual_brush_alpha,
        rasterize_dab_into_tile_with_tips, BrushDab, BrushPreset, CustomBrushTip,
        DualBrushBlendMode, SmudgeConfig, SmudgeState,
    };
    use saier_scene::{TileBuffer, TileCoord};
    use std::collections::HashMap;

    // 1. Built-in secondary tips exist and are deterministic.
    let speckle = CustomBrushTip::builtin_by_id_cached("speckle").unwrap();
    let charcoal_rough = CustomBrushTip::builtin_by_id_cached("charcoal_rough").unwrap();
    assert_eq!(speckle.width, 64);
    assert_eq!(charcoal_rough.width, 64);
    assert_eq!(
        CustomBrushTip::builtin_by_id("speckle-scatter")
            .unwrap()
            .alpha,
        speckle.alpha
    );
    assert_eq!(
        CustomBrushTip::builtin_by_id("chalk-grain").unwrap().alpha,
        charcoal_rough.alpha
    );

    let dual_chalk = BrushPreset::from_id("dual_chalk", 14.0);
    assert_eq!(dual_chalk.id, "dual_chalk");
    assert_eq!(dual_chalk.dual_tip_id.as_deref(), Some("charcoal_rough"));

    // 2. All 4 DualBrushBlendMode variants produce distinct deterministic outputs.
    let coord = TileCoord { x: 0, y: 0 };
    let primary_tip = CustomBrushTip::builtin_by_id_cached("flat_bristle").unwrap();
    let mut mode_pixels = Vec::new();
    for mode in [
        DualBrushBlendMode::Multiply,
        DualBrushBlendMode::Subtract,
        DualBrushBlendMode::Min,
        DualBrushBlendMode::Overlay,
    ] {
        let mut tile_a = TileBuffer::new_empty();
        let mut tile_b = TileBuffer::new_empty();
        let dab = BrushDab {
            x: 64.0,
            y: 64.0,
            radius: 28.0,
            opacity: 0.9,
            hardness: 0.8,
            color: [0.2, 0.4, 0.7, 1.0],
            dual_tip_strength: 0.85,
            dual_tip_scale: 0.9,
            dual_tip_rotation: 0.35,
            dual_tip_offset: [0.15, 0.25],
            dual_tip_blend: mode,
            ..BrushDab::default()
        };
        rasterize_dab_into_tile_with_tips(
            &mut tile_a,
            coord,
            &dab,
            false,
            false,
            None,
            None,
            Some(primary_tip),
            Some(charcoal_rough),
        );
        rasterize_dab_into_tile_with_tips(
            &mut tile_b,
            coord,
            &dab,
            false,
            false,
            None,
            None,
            Some(primary_tip),
            Some(charcoal_rough),
        );
        assert_eq!(tile_a.as_pixels(), tile_b.as_pixels());
        let nonzero = tile_a.as_pixels().iter().filter(|p| p[3] > 0).count();
        assert!(nonzero > 100, "mode {mode:?} should stamp visible pixels");
        mode_pixels.push((mode, tile_a.as_pixels().to_vec()));
    }
    for i in 0..mode_pixels.len() {
        for j in (i + 1)..mode_pixels.len() {
            assert_ne!(
                mode_pixels[i].1, mode_pixels[j].1,
                "modes {:?} and {:?} must produce distinct cutout patterns",
                mode_pixels[i].0, mode_pixels[j].0
            );
        }
    }

    // 3. `combine_dual_brush_alpha` strength=0 returns primary unchanged.
    assert_eq!(
        combine_dual_brush_alpha(0.62, 0.1, 0.0, DualBrushBlendMode::Subtract),
        0.62
    );

    // 4. `apply_mixing_dab_with_dual_tip` applies dual-brush cutout identically.
    let mut smudge_tiles = HashMap::new();
    let mut state = SmudgeState::new();
    let cfg = SmudgeConfig {
        paint_load: [0.8, 0.2, 0.2, 1.0],
        strength: 0.9,
        ..SmudgeConfig::default()
    };
    let mix_dab = BrushDab {
        x: 64.0,
        y: 64.0,
        radius: 22.0,
        opacity: 0.9,
        dual_tip_strength: 0.8,
        dual_tip_scale: 0.75,
        dual_tip_blend: DualBrushBlendMode::Multiply,
        ..BrushDab::default()
    };
    apply_mixing_dab_with_dual_tip(
        &mut smudge_tiles,
        None,
        &mut state,
        &cfg,
        &mix_dab,
        false,
        None,
        None,
        Some(primary_tip),
        Some(speckle),
    );
    let stamped = smudge_tiles.get(&coord).expect("mix dab should write tile");
    assert!(stamped.as_pixels().iter().any(|p| p[3] > 0));
}

#[test]
fn m9_03_brush_package_roundtrip_preserves_color_dynamics_and_dual_brush() {
    use saier_brush::{
        export_single_preset_package_with_tips, parse_brush_package_json, BrushPreset,
        CustomBrushTip, DualBrushBlendMode,
    };

    let mut preset = BrushPreset::from_id("foliage_dynamics", 12.0);
    preset.dual_tip_id = Some("custom-dual-grain".to_owned());
    preset.dual_tip_scale = 1.35;
    preset.dual_tip_scatter = 0.62;
    preset.dual_tip_rotation = 0.78;
    preset.dual_tip_strength = 0.81;
    preset.dual_tip_blend = DualBrushBlendMode::Overlay;
    preset.hue_jitter = 0.25;
    preset.saturation_jitter = 0.30;
    preset.lightness_jitter = 0.20;
    preset.fg_bg_jitter = 0.45;
    preset.color_pressure_shift = -0.35;
    preset.color_velocity_shift = 0.55;

    let primary_tip = CustomBrushTip::builtin_by_id("speckle").unwrap();
    let custom_dual = CustomBrushTip::new(
        "custom-dual-grain",
        "Custom Dual Grain",
        4,
        4,
        vec![
            255, 128, 64, 0, 128, 255, 192, 32, 64, 192, 255, 128, 0, 32, 128, 255,
        ],
    )
    .unwrap();

    let json =
        export_single_preset_package_with_tips(&preset, Some(&primary_tip), Some(&custom_dual))
            .unwrap();
    let decoded = parse_brush_package_json(&json).unwrap();
    assert_eq!(decoded.presets.len(), 1);
    assert_eq!(decoded.tips.len(), 2);

    let imp = &decoded.presets[0];
    assert!((imp.hue_jitter - preset.hue_jitter).abs() < 1e-4);
    assert!((imp.saturation_jitter - preset.saturation_jitter).abs() < 1e-4);
    assert!((imp.lightness_jitter - preset.lightness_jitter).abs() < 1e-4);
    assert!((imp.fg_bg_jitter - preset.fg_bg_jitter).abs() < 1e-4);
    assert!((imp.color_pressure_shift - preset.color_pressure_shift).abs() < 1e-4);
    assert!((imp.color_velocity_shift - preset.color_velocity_shift).abs() < 1e-4);
    assert_eq!(imp.dual_tip_id.as_deref(), Some("custom-dual-grain"));
    assert!((imp.dual_tip_scale - preset.dual_tip_scale).abs() < 1e-4);
    assert!((imp.dual_tip_scatter - preset.dual_tip_scatter).abs() < 1e-4);
    assert!((imp.dual_tip_rotation - preset.dual_tip_rotation).abs() < 1e-4);
    assert!((imp.dual_tip_strength - preset.dual_tip_strength).abs() < 1e-4);
    assert_eq!(imp.dual_tip_blend, DualBrushBlendMode::Overlay);

    let decoded_dual = decoded
        .tips
        .iter()
        .find(|t| t.id == "custom-dual-grain")
        .expect("custom dual tip asset should round-trip");
    assert_eq!(decoded_dual.alpha, custom_dual.alpha);
}

#[test]
fn m9_03_wet_mix_uses_per_dab_color_dynamics_rgb() {
    use saier_brush::{apply_mixing_dab_with_dual_tip, BrushDab, SmudgeConfig, SmudgeState};
    use saier_scene::u16_to_f32;
    use std::collections::HashMap;

    let mut tiles = HashMap::new();
    let mut state = SmudgeState::new();
    let cfg = SmudgeConfig {
        persistence: 0.7,
        strength: 0.9,
        hardness: 0.9,
        paint_load: [0.0, 0.0, 0.0, 0.85],
        blending: 0.5,
        dilution: 0.0,
        keep_opacity: false,
        ..SmudgeConfig::default()
    };

    // Dab 1: pure red
    let dab_red = BrushDab {
        x: 48.0,
        y: 64.0,
        radius: 12.0,
        opacity: 0.95,
        hardness: 0.9,
        color: [0.95, 0.05, 0.05, 1.0],
        ..BrushDab::default()
    };
    apply_mixing_dab_with_dual_tip(
        &mut tiles, None, &mut state, &cfg, &dab_red, false, None, None, None, None,
    );

    // Dab 2: pure blue at a distinct position
    let dab_blue = BrushDab {
        x: 96.0,
        y: 64.0,
        radius: 12.0,
        opacity: 0.95,
        hardness: 0.9,
        color: [0.05, 0.1, 0.95, 1.0],
        ..BrushDab::default()
    };
    apply_mixing_dab_with_dual_tip(
        &mut tiles, None, &mut state, &cfg, &dab_blue, false, None, None, None, None,
    );

    let tile = tiles.get(&TileCoord { x: 0, y: 0 }).unwrap();
    let px_red = tile.get_pixel(48, 64);
    let px_blue = tile.get_pixel(96, 64);
    assert!(
        u16_to_f32(px_red[0]) > u16_to_f32(px_red[2]) + 0.3,
        "first dab should deposit red, got {:?}",
        px_red
    );
    assert!(
        u16_to_f32(px_blue[2]) > u16_to_f32(px_blue[0]),
        "second dab should shift toward blue, got {:?}",
        px_blue
    );
}

#[test]
fn m9_03_dual_brush_modulates_media_physics_footprint() {
    use saier_brush::{
        rasterize_dab_into_tile_with_tips, stamp_media_dab_with_tips_and_alpha_lock, BrushDab,
        CustomBrushTip, DualBrushBlendMode, MediaPhysicsParams,
    };
    use saier_scene::{MEDIA_CH_HEIGHT, MEDIA_CH_PRESENCE, MEDIA_CH_WETNESS};
    use std::collections::{HashMap, HashSet};

    // Split dual tip: left half 255, right half 0 (cleanly separates solid vs hole regions).
    let mut split = vec![0u8; 8 * 8];
    for y in 0..8 {
        for x in 0..8 {
            split[y * 8 + x] = if x < 4 { 255 } else { 0 };
        }
    }
    let dual_tip = CustomBrushTip::new("split-media", "Split Media", 8, 8, split).unwrap();

    let dab = BrushDab {
        x: 64.0,
        y: 64.0,
        radius: 20.0,
        opacity: 0.95,
        hardness: 1.0,
        color: [0.2, 0.4, 0.8, 1.0],
        water_amount: 0.8,
        impasto_depth: 0.9,
        impasto_gloss: 0.5,
        dual_tip_strength: 1.0,
        dual_tip_scale: 0.4,
        dual_tip_blend: DualBrushBlendMode::Multiply,
        ..BrushDab::default()
    };
    let params = MediaPhysicsParams::from_dab(&dab, false);

    let coord = TileCoord { x: 0, y: 0 };
    let mut color_tile = TileBuffer::new_empty();
    rasterize_dab_into_tile_with_tips(
        &mut color_tile,
        coord,
        &dab,
        false,
        false,
        None,
        None,
        None,
        Some(&dual_tip),
    );

    let mut media_tiles = HashMap::new();
    let mut touched = HashSet::new();
    let no_base = |_: TileCoord| None;
    let no_base_c = |_: TileCoord| None;
    stamp_media_dab_with_tips_and_alpha_lock(
        &mut media_tiles,
        &no_base,
        &dab,
        &params,
        false,
        false,
        Some(&HashMap::from([(coord, color_tile.clone())])),
        Some(&no_base_c),
        None,
        Some(&dual_tip),
        None,
        None,
        &mut touched,
    );

    let media_tile = media_tiles.get(&coord).expect("media tile written");
    let mut holes_matched = 0usize;
    let mut solids_matched = 0usize;
    for y in 52..76u32 {
        for x in 52..76u32 {
            let ca = color_tile.get_pixel(x, y)[3];
            let mp = media_tile.get_pixel(x, y);
            if ca == 0 {
                assert_eq!(mp[MEDIA_CH_HEIGHT], 0);
                assert_eq!(mp[MEDIA_CH_WETNESS], 0);
                assert_eq!(mp[MEDIA_CH_PRESENCE], 0);
                holes_matched += 1;
            } else {
                assert!(mp[MEDIA_CH_HEIGHT] > 0 && mp[MEDIA_CH_WETNESS] > 0);
                solids_matched += 1;
            }
        }
    }
    assert!(holes_matched > 20 && solids_matched > 20);

    // Erasing a solid media disk with the same dual mask erases where dual mask is solid
    // and preserves media where dual mask is 0.
    let mut full_dab = dab;
    full_dab.opacity = 1.0;
    full_dab.dual_tip_strength = 0.0;
    let mut solid_media = HashMap::new();
    let mut touched_solid = HashSet::new();
    stamp_media_dab_with_tips_and_alpha_lock(
        &mut solid_media,
        &no_base,
        &full_dab,
        &MediaPhysicsParams::from_dab(&full_dab, false),
        false,
        false,
        None,
        Some(&no_base_c),
        None,
        None,
        None,
        None,
        &mut touched_solid,
    );
    let mut erase_dab = dab;
    erase_dab.opacity = 1.0;
    let mut touched_erase = HashSet::new();
    stamp_media_dab_with_tips_and_alpha_lock(
        &mut solid_media,
        &no_base,
        &erase_dab,
        &MediaPhysicsParams::from_dab(&erase_dab, true),
        true,
        false,
        None,
        Some(&no_base_c),
        None,
        Some(&dual_tip),
        None,
        None,
        &mut touched_erase,
    );
    let erased_tile = solid_media.get(&coord).unwrap();
    let mut erased_solid_count = 0usize;
    let mut preserved_hole_count = 0usize;
    for y in 52..76u32 {
        for x in 52..76u32 {
            let ca = color_tile.get_pixel(x, y)[3];
            let mp = erased_tile.get_pixel(x, y)[MEDIA_CH_PRESENCE];
            if ca == 0 && mp > 0 {
                preserved_hole_count += 1;
            } else if ca > 0 && mp == 0 {
                erased_solid_count += 1;
            }
        }
    }
    assert!(
        erased_solid_count > 20 && preserved_hole_count > 20,
        "expected erase with dual mask to erase solid ({erased_solid_count}) and preserve holes ({preserved_hole_count})"
    );
}

#[test]
fn m9_03_explicit_stroke_seed_and_isolated_prng_streams() {
    use saier_brush::{BrushPreset, DabGenerator, StrokePoint};

    let mut preset_a = BrushPreset::default_pen(14.0);
    preset_a.seed = 0x1111_2222_3333_4444;
    preset_a.size_jitter = 0.4;
    preset_a.opacity_jitter = 0.3;
    preset_a.angle_jitter = 0.5;
    preset_a.scatter = 0.6;

    let mut preset_b = preset_a.clone();
    preset_b.seed = 0x9999_8888_7777_6666;

    let pts = [
        StrokePoint {
            x: 10.0,
            y: 20.0,
            pressure: 0.7,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
        StrokePoint {
            x: 60.0,
            y: 35.0,
            pressure: 0.9,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 16.0,
        },
        StrokePoint {
            x: 120.0,
            y: 45.0,
            pressure: 0.8,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 32.0,
        },
    ];

    let run_with_seed = |preset: &BrushPreset, seed: u64, sec: Option<[f32; 4]>| {
        let mut dg = DabGenerator::new();
        dg.begin_stroke_with_seed(seed);
        let mut out = Vec::new();
        for &p in &pts {
            out.extend(dg.add_point_with_secondary(preset, [0.9, 0.2, 0.2, 1.0], sec, p));
        }
        out.extend(dg.finish_stroke_with_secondary(preset, [0.9, 0.2, 0.2, 1.0], sec));
        out
    };

    // 1. Explicit seed 42 is NOT overwritten by preset.seed.
    let dabs_a = run_with_seed(&preset_a, 42, None);
    let dabs_b = run_with_seed(&preset_b, 42, None);
    assert_eq!(dabs_a.len(), dabs_b.len());
    for (a, b) in dabs_a.iter().zip(dabs_b.iter()) {
        assert!((a.x - b.x).abs() < 1e-6);
        assert!((a.y - b.y).abs() < 1e-6);
        assert!((a.radius - b.radius).abs() < 1e-6);
    }

    // 2. Enabling color dynamics + dual_tip_scatter does NOT perturb primary geometry.
    let mut preset_dyn = preset_a.clone();
    preset_dyn.fg_bg_jitter = 0.75;
    preset_dyn.hue_jitter = 0.5;
    preset_dyn.dual_tip_id = Some("nonexistent-tip".to_owned());
    preset_dyn.dual_tip_strength = 0.8;
    preset_dyn.dual_tip_scatter = 1.5;

    let dabs_dyn = run_with_seed(&preset_dyn, 42, Some([0.1, 0.2, 0.9, 1.0]));
    assert_eq!(dabs_a.len(), dabs_dyn.len());
    for (a, b) in dabs_a.iter().zip(dabs_dyn.iter()) {
        assert!((a.x - b.x).abs() < 1e-6);
        assert!((a.y - b.y).abs() < 1e-6);
        assert!((a.radius - b.radius).abs() < 1e-6);
        assert!((a.rotation - b.rotation).abs() < 1e-6);
    }
}

#[test]
fn m9_03_package_seed_hex_and_dual_scatter_bounds() {
    use saier_brush::{export_single_preset_package, parse_brush_package_json, BrushPreset};

    let mut preset = BrushPreset::default_pen(12.0);
    preset.seed = 0x9e37_79b9_7f4a_7c15;
    preset.dual_tip_id = Some("speckle".to_owned());
    preset.dual_tip_strength = 0.8;
    preset.dual_tip_scatter = 3.5;

    let json = export_single_preset_package(&preset, None).unwrap();
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    let p0 = &v["presets"][0];
    assert_eq!(p0["seedHex"].as_str(), Some("9e3779b97f4a7c15"));
    assert!(p0["seed"].as_u64().unwrap() <= u64::from(u32::MAX));
    assert!((p0["dualTipScatter"].as_f64().unwrap() - 2.0).abs() < 1e-5);

    let decoded = parse_brush_package_json(&json).unwrap();
    assert_eq!(decoded.presets[0].seed, 0x9e37_79b9_7f4a_7c15);
    assert!((decoded.presets[0].dual_tip_scatter - 2.0).abs() < 1e-5);
}

#[test]
fn m9_03_canonical_dual_tip_strength_binary_consistency() {
    use saier_brush::{canonical_dual_tip_strength, combine_dual_brush_alpha, DualBrushBlendMode};

    let s = canonical_dual_tip_strength(0.5);
    assert!((s - 128.0 / 255.0).abs() < 1e-7);
    let a = combine_dual_brush_alpha(1.0, 0.0, 0.5, DualBrushBlendMode::Multiply);
    assert!((a - (1.0 - 128.0 / 255.0)).abs() < 1e-7);
    assert!(a < 0.5);
}

#[test]
fn wet_dabs_interpolate_pressure_and_legacy_dabs_default_to_full() {
    let mut legacy = serde_json::to_value(BrushDab::default()).unwrap();
    legacy.as_object_mut().unwrap().remove("pressure");
    assert_eq!(
        serde_json::from_value::<BrushDab>(legacy).unwrap().pressure,
        1.0
    );
    let preset = BrushPreset::default_sai_watercolor_blend(8.0);
    let mut generator = DabGenerator::new();
    generator.begin_stroke();
    let start = StrokePoint {
        x: 16.0,
        y: 16.0,
        pressure: 0.2,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms: 0.0,
    };
    let end = StrokePoint {
        x: 80.0,
        pressure: 1.0,
        time_ms: 8.0,
        ..start
    };
    let mut dabs = generator.add_point(&preset, [1.0; 4], start);
    dabs.extend(generator.add_point(&preset, [1.0; 4], end));
    dabs.extend(generator.finish_stroke(&preset, [1.0; 4]));
    assert_eq!(dabs[0].pressure, 0.2);
    assert!(dabs.iter().any(|d| (0.4..0.8).contains(&d.pressure)));
    assert!(dabs.last().unwrap().pressure > 0.9);
}

#[test]
fn pressure_watercolor_spacing_survives_abrupt_release_and_sparse_sampling() {
    let preset = BrushPreset::default_sai_watercolor_blend(40.0);
    let line = |samples: &[(f32, f32)]| {
        let mut generator = DabGenerator::new();
        generator.begin_stroke();
        let mut out = Vec::new();
        for &(x, pressure) in samples {
            out.extend(generator.add_point(
                &preset,
                [1.0; 4],
                StrokePoint {
                    x,
                    y: 32.0,
                    pressure,
                    tilt_x: 0.0,
                    tilt_y: 0.0,
                    time_ms: f64::from(x),
                },
            ));
        }
        out.extend(generator.finish_stroke(&preset, [1.0; 4]));
        out
    };
    let release = line(&[(0., 1.), (8., 1.), (8.2, 0.), (16., 0.), (24., 0.)]);
    assert!(release.windows(2).all(|pair| pair[1].x - pair[0].x > 3.9));
    let sparse = line(&[(0., 0.), (128., 1.)]);
    let dense = line(
        &(0..=16)
            .map(|i| (i as f32 * 8., i as f32 / 16.))
            .collect::<Vec<_>>(),
    );
    assert_eq!(sparse.len(), dense.len());
    for (a, b) in sparse.iter().zip(dense) {
        assert!((a.x - b.x).abs() < 0.001);
        assert!((a.opacity - b.opacity).abs() < 0.001);
    }
}

#[test]
fn pressure_watercolor_reserves_light_contact_for_pickup_only() {
    let preset = BrushPreset::from_id("sai2_watercolor", 20.0);
    let stamp = |pressure| {
        let mut generator = DabGenerator::new();
        generator.begin_stroke();
        generator.add_point(
            &preset,
            [1.0; 4],
            StrokePoint {
                x: 20.,
                y: 20.,
                pressure,
                tilt_x: 0.,
                tilt_y: 0.,
                time_ms: 0.,
            },
        )[0]
    };
    let light = stamp(0.02);
    let pickup = stamp(0.1);
    assert_eq!(light.pressure, 0.);
    assert_eq!(pickup.pressure, 0.);
    assert!(pickup.radius > light.radius && pickup.opacity > light.opacity);
    assert!((stamp(0.55).pressure - 0.5).abs() < 1e-6);
    assert_eq!(stamp(1.).pressure, 1.);
}

#[test]
fn stationary_pressure_rise_paints_before_pen_up_and_slow_release_reaches_zero() {
    let mut brush = BrushPreset::default_sai2_watercolor(18.);
    brush.pressure_color_load = 0.85;
    let mut gen = DabGenerator::new();
    gen.begin_stroke();
    let touch = StrokePoint {
        x: 24.,
        y: 24.,
        pressure: 0.,
        time_ms: 0.,
        tilt_x: 0.,
        tilt_y: 0.,
    };
    let press = StrokePoint {
        pressure: 0.65,
        time_ms: 5.,
        ..touch
    };
    gen.add_point(&brush, [1.; 4], touch);
    let dabs = gen.add_point(&brush, [1.; 4], press);
    assert_eq!(dabs.len(), 1);
    assert!(dabs[0].pressure > 0.5);
    for i in 1..=32 {
        let held = StrokePoint {
            pressure: 0.65 + (i % 2) as f32 / 8191.,
            time_ms: 5. + i as f64 * 5.,
            ..press
        };
        assert!(gen.add_point(&brush, [1.; 4], held).is_empty());
    }
    assert!(gen.finish_stroke(&brush, [1.; 4]).is_empty());
    let mut stab = saier_brush::Stabilizer::from_sai2_level(3);
    stab.push(press);
    let release = StrokePoint {
        x: 24.25,
        time_ms: 10.,
        ..touch
    };
    assert!(stab.push(release).pressure > 0.);
    assert_eq!(stab.flush_pressure_tail().last().unwrap().pressure, 0.);
    assert!(stab.flush_pressure_tail().is_empty());
}
