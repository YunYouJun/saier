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
            ..Default::default()
        },
        VectorPoint {
            x: 30.0,
            y: 10.1,
            pressure: 1.0,
            ..Default::default()
        },
        VectorPoint {
            x: 50.0,
            y: 10.0,
            pressure: 1.0,
            ..Default::default()
        },
        VectorPoint {
            x: 70.0,
            y: 50.0,
            pressure: 0.6,
            ..Default::default()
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
            ..Default::default()
        },
        VectorPoint {
            x: 100.0,
            y: 0.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            corner: true,
            ..Default::default()
        },
        VectorPoint {
            x: 100.0,
            y: 100.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            corner: true,
            ..Default::default()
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
        ..Default::default()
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
        ..Default::default()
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

#[test]
fn m12_02_vector_segment_eraser_cuts_sparse_line_and_trims_endpoint() {
    use saier_brush::{erase_vector_strokes_at, VectorEraseMode};
    use saier_scene::{VectorPoint, VectorStroke};
    use std::sync::Arc;

    let pt = |x: f32, y: f32| VectorPoint {
        x,
        y,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        corner: true,
        ..Default::default()
    };
    let line = VectorStroke {
        id: 1,
        brush_preset_id: "pen".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width: 0.0,
        opacity: None,
        style: None,
        points: Arc::new(vec![pt(0.0, 50.0), pt(200.0, 50.0)]),
    };

    // 1. Erasing the middle of a sparse 2-anchor line cuts it into 2 strokes at disk entry/exit.
    let mut next_id = 2;
    let mid_cut = erase_vector_strokes_at(
        std::slice::from_ref(&line),
        [100.0, 50.0],
        15.0,
        VectorEraseMode::Segment,
        &mut next_id,
    );
    assert_eq!(mid_cut.len(), 2);
    assert_eq!(mid_cut[0].id, 1);
    assert_eq!(mid_cut[1].id, 2);
    assert!((mid_cut[0].points[0].x - 0.0).abs() < 1e-3);
    assert!((mid_cut[0].points.last().unwrap().x - 85.0).abs() < 1e-2);
    assert!((mid_cut[1].points[0].x - 115.0).abs() < 1e-2);
    assert!((mid_cut[1].points.last().unwrap().x - 200.0).abs() < 1e-3);

    // 2. Erasing across one endpoint trims that end cleanly while keeping the surviving tail.
    let mut next_id_2 = 10;
    let end_trim = erase_vector_strokes_at(
        &[line],
        [5.0, 50.0],
        15.0,
        VectorEraseMode::Segment,
        &mut next_id_2,
    );
    assert_eq!(end_trim.len(), 1);
    assert!((end_trim[0].points[0].x - 20.0).abs() < 1e-2);
    assert!((end_trim[0].points.last().unwrap().x - 200.0).abs() < 1e-3);
}

#[test]
fn m12_02_vector_segment_eraser_cuts_catmull_rom_curve_not_empty_chord() {
    use saier_brush::{erase_vector_strokes_at, evaluate_vector_stroke_samples, VectorEraseMode};
    use saier_scene::{VectorPoint, VectorStroke};
    use std::sync::Arc;

    let pt = |x: f32, y: f32| VectorPoint {
        x,
        y,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        corner: false,
        ..Default::default()
    };
    // Smooth Catmull-Rom arch whose middle segment p1=(60,80)..p2=(140,80) bows upward near y=60
    // while the straight chord sits in empty space along y=80.
    let arch = VectorStroke {
        id: 1,
        brush_preset_id: "pen".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width: 4.0,
        opacity: None,
        style: None,
        points: Arc::new(vec![
            pt(20.0, 160.0),
            pt(60.0, 80.0),
            pt(140.0, 80.0),
            pt(180.0, 160.0),
        ]),
    };

    let curve = evaluate_vector_stroke_samples(&arch.points, 6);
    let belly_mid = &curve[curve.len() / 2];
    assert!(
        belly_mid.y < 72.0,
        "expected Catmull-Rom belly to arch well above chord y=80, got y={}",
        belly_mid.y
    );

    // 1. Erasing on the empty straight chord must NOT cut or delete the arched stroke.
    let mut next_id = 10;
    let chord_miss = erase_vector_strokes_at(
        std::slice::from_ref(&arch),
        [100.0, 80.0],
        4.0,
        VectorEraseMode::Segment,
        &mut next_id,
    );
    assert_eq!(chord_miss, vec![arch.clone()]);

    let chord_whole_miss = erase_vector_strokes_at(
        std::slice::from_ref(&arch),
        [100.0, 80.0],
        4.0,
        VectorEraseMode::WholeStroke,
        &mut next_id,
    );
    assert_eq!(chord_whole_miss, vec![arch.clone()]);

    // 2. Erasing on the rendered Catmull-Rom belly splits it into two surviving pieces.
    let belly_cut = erase_vector_strokes_at(
        std::slice::from_ref(&arch),
        [belly_mid.x, belly_mid.y],
        8.0,
        VectorEraseMode::Segment,
        &mut next_id,
    );
    assert_eq!(belly_cut.len(), 2);
    assert!(belly_cut[0].points.iter().all(|p| p.x < belly_mid.x - 4.0));
    assert!(belly_cut[1].points.iter().all(|p| p.x > belly_mid.x + 4.0));

    // 3. WholeStroke hits the visible curve belly cleanly.
    let belly_whole = erase_vector_strokes_at(
        &[arch],
        [belly_mid.x, belly_mid.y],
        8.0,
        VectorEraseMode::WholeStroke,
        &mut next_id,
    );
    assert!(belly_whole.is_empty());
}

#[test]
fn m12_02_codex_round3_segment_eraser_grazing_and_partial_cuts_stay_bounded() {
    use saier_brush::{erase_vector_strokes_at, VectorEraseMode};
    use saier_scene::{VectorPoint, VectorStroke};
    use std::sync::Arc;

    let pt = |x: f32, y: f32| VectorPoint {
        x,
        y,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        corner: false,
        ..Default::default()
    };

    // 1. Grazing dabs between `r + 0.25*w` and `r + 0.5*w` must leave a 3-point curve untouched.
    let three_pt = VectorStroke {
        id: 1,
        brush_preset_id: "pen".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width: 8.0,
        opacity: None,
        style: None,
        points: Arc::new(vec![pt(0.0, 100.0), pt(60.0, 60.0), pt(120.0, 100.0)]),
    };
    let mut strokes = vec![three_pt.clone()];
    let mut next_id = 100;
    // erase_radius = 4.0 -> cut threshold = 6.0, hit threshold = 8.0; grazing at dist = 7.0.
    for i in 0..10 {
        let gx = 40.0 + i as f32 * 2.0;
        let gy = 53.0;
        strokes = erase_vector_strokes_at(
            &strokes,
            [gx, gy],
            4.0,
            VectorEraseMode::Segment,
            &mut next_id,
        );
    }
    assert_eq!(strokes, vec![three_pt]);

    // 2. Cutting one span of a 10-point curved stroke across repeated drag dabs must stay bounded
    //    AND preserve exact curve geometry on untouched spans (no Catmull-Rom tangent bending).
    let mut ten_pts = Vec::with_capacity(10);
    for i in 0..10 {
        let x = i as f32 * 40.0;
        let y = 100.0 + if i % 2 == 0 { -12.0 } else { 12.0 };
        ten_pts.push(pt(x, y));
    }
    let long_stroke = VectorStroke {
        id: 2,
        brush_preset_id: "pen".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width: 4.0,
        opacity: None,
        style: None,
        points: Arc::new(ten_pts),
    };
    let orig_samples = saier_brush::evaluate_vector_stroke_samples(&long_stroke.points, 6);
    let mut partial = vec![long_stroke];
    for step in 0..15 {
        let cx = 180.0 + (step as f32) * 1.5;
        let cy = 100.0;
        partial = erase_vector_strokes_at(
            &partial,
            [cx, cy],
            8.0,
            VectorEraseMode::Segment,
            &mut next_id,
        );
    }
    let total_pts: usize = partial.iter().map(|s| s.points.len()).sum();
    assert!(
        total_pts < 32,
        "repeated segment erasing over one span must remain bounded, got {total_pts} points"
    );
    assert_eq!(partial.len(), 2);
    assert!((partial[0].points[0].x - 0.0).abs() < 1e-4);
    assert!((partial[1].points.last().unwrap().x - 360.0).abs() < 1e-4);
    // Untouched smooth anchors preserve their original sparse non-corner flags.
    assert!(!partial[0].points[1].corner);
    assert!(!partial[0].points[2].corner);
    assert!(!partial[0].points[3].corner);

    let left_eval = saier_brush::evaluate_vector_stroke_samples(&partial[0].points, 6);
    let right_eval = saier_brush::evaluate_vector_stroke_samples(&partial[1].points, 6);
    // All untouched spans on both sides of the cut (left: x <= 160, right: x >= 200) must stay
    // bit-accurate (`min_d < 1e-3`) thanks to virtual Catmull-Rom control offsets at cut anchors.
    for orig_s in &orig_samples {
        if orig_s.x <= 160.0 {
            let min_d = left_eval
                .iter()
                .map(|p| (p.x - orig_s.x).hypot(p.y - orig_s.y))
                .fold(f32::INFINITY, f32::min);
            assert!(
                min_d < 1e-3,
                "untouched left curve bent near ({}, {}): min_d={min_d}",
                orig_s.x,
                orig_s.y
            );
        } else if orig_s.x >= 200.0 {
            let min_d = right_eval
                .iter()
                .map(|p| (p.x - orig_s.x).hypot(p.y - orig_s.y))
                .fold(f32::INFINITY, f32::min);
            assert!(
                min_d < 1e-3,
                "untouched right curve bent near ({}, {}): min_d={min_d}",
                orig_s.x,
                orig_s.y
            );
        }
    }

    // Smooth run separated by a corner vertex keeps its sparse original anchors untouched.
    let corner_pt = |x: f32, y: f32| VectorPoint {
        x,
        y,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        corner: true,
        ..Default::default()
    };
    let split_corner_stroke = VectorStroke {
        id: 3,
        brush_preset_id: "pen".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width: 4.0,
        opacity: None,
        style: None,
        points: Arc::new(vec![
            pt(0.0, 50.0),
            pt(40.0, 30.0),
            corner_pt(80.0, 50.0),
            pt(120.0, 70.0),
            pt(160.0, 50.0),
        ]),
    };
    let cut_first_run = erase_vector_strokes_at(
        &[split_corner_stroke],
        [20.0, 40.0],
        6.0,
        VectorEraseMode::Segment,
        &mut next_id,
    );
    assert_eq!(cut_first_run.len(), 2);
    let tail_pts = &cut_first_run[1].points;
    let tail_len = tail_pts.len();
    assert!((tail_pts[tail_len - 2].x - 120.0).abs() < 1e-4 && !tail_pts[tail_len - 2].corner);
    assert!((tail_pts[tail_len - 1].x - 160.0).abs() < 1e-4 && !tail_pts[tail_len - 1].corner);
}

#[test]
fn m12_02_codex_round4_swept_capsule_eraser_hits_thin_strokes_across_sparse_drag() {
    use saier_brush::{erase_vector_strokes_along_segment, VectorEraseMode};
    use saier_scene::{VectorPoint, VectorStroke};
    use std::sync::Arc;

    let pt = |x: f32, y: f32| VectorPoint {
        x,
        y,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        corner: true,
        ..Default::default()
    };
    let mk = |id: u64, pts: Vec<VectorPoint>| VectorStroke {
        id,
        brush_preset_id: "pen".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width: 2.0,
        opacity: None,
        style: None,
        points: Arc::new(pts),
    };

    // Single sparse 1000px drag jump across a thin 2px vertical stroke at x=500 with radius=1.5px.
    let thin_vert = mk(1, vec![pt(500.0, 0.0), pt(500.0, 100.0)]);
    let mut next_id = 10;

    let whole = erase_vector_strokes_along_segment(
        std::slice::from_ref(&thin_vert),
        [0.0, 50.0],
        [1000.0, 50.0],
        1.5,
        VectorEraseMode::WholeStroke,
        &mut next_id,
    );
    assert!(
        whole.is_empty(),
        "swept WholeStroke must hit thin line at x=500"
    );

    let seg_cut = erase_vector_strokes_along_segment(
        &[thin_vert],
        [0.0, 50.0],
        [1000.0, 50.0],
        1.5,
        VectorEraseMode::Segment,
        &mut next_id,
    );
    assert_eq!(
        seg_cut.len(),
        2,
        "swept Segment must split line cleanly at y=50"
    );
    assert!(seg_cut[0].points.last().unwrap().y < 49.0);
    assert!(seg_cut[1].points.first().unwrap().y > 51.0);

    // UpToIntersection: fast swipe crosses both vertical legs of a U-shape below an intersection bar.
    let u_shape = mk(
        2,
        vec![
            pt(300.0, 100.0),
            pt(300.0, 0.0),
            pt(700.0, 0.0),
            pt(700.0, 100.0),
        ],
    );
    let crossbar = mk(3, vec![pt(200.0, 20.0), pt(800.0, 20.0)]);
    let up_to = erase_vector_strokes_along_segment(
        &[u_shape, crossbar],
        [0.0, 60.0],
        [1000.0, 60.0],
        1.5,
        VectorEraseMode::UpToIntersection,
        &mut next_id,
    );
    // Remaining U-shape pieces must stop at y=20 (no surviving point at y=100 on either leg).
    assert!(
        up_to
            .iter()
            .filter(|s| s.id != 3)
            .all(|s| s.points.iter().all(|p| p.y <= 20.05)),
        "both crossed legs of U-shape should be trimmed up to y=20 crossbar: {up_to:?}"
    );

    // Round 5: Sweeps starting at or running parallel to an intersection along one arm
    // must continue erasing the crossed arm past the crossing while preserving the other arm.
    let h_line = mk(10, vec![pt(0.0, 50.0), pt(200.0, 50.0)]);
    let v_cross = mk(11, vec![pt(100.0, 0.0), pt(100.0, 100.0)]);
    for (seg_start, seg_end, radius) in [
        ([100.0, 50.0], [150.0, 50.0], 2.0),
        ([100.0, 52.0], [150.0, 52.0], 4.0),
    ] {
        let arm_erased = erase_vector_strokes_along_segment(
            &[h_line.clone(), v_cross.clone()],
            seg_start,
            seg_end,
            radius,
            VectorEraseMode::UpToIntersection,
            &mut next_id,
        );
        let surviving_h: Vec<&VectorStroke> = arm_erased.iter().filter(|s| s.id != 11).collect();
        assert_eq!(
            surviving_h.len(),
            1,
            "expected only left arm to survive: {surviving_h:?}"
        );
        assert!((surviving_h[0].points[0].x - 0.0).abs() < 1e-3);
        assert!((surviving_h[0].points.last().unwrap().x - 100.0).abs() < 1e-2);
    }

    // Long sweep across a short interior span `[100, 120]` bounded by two crossings.
    let v_cross_2 = mk(12, vec![pt(120.0, 0.0), pt(120.0, 100.0)]);
    let mid_span_erased = erase_vector_strokes_along_segment(
        &[h_line, v_cross, v_cross_2],
        [100.0, 52.0],
        [200.0, 52.0],
        4.0,
        VectorEraseMode::UpToIntersection,
        &mut next_id,
    );
    let mid_surviving: Vec<&VectorStroke> = mid_span_erased
        .iter()
        .filter(|s| s.id != 11 && s.id != 12)
        .collect();
    assert_eq!(mid_surviving.len(), 1);
    assert!((mid_surviving[0].points.last().unwrap().x - 100.0).abs() < 1e-2);
}

#[test]
fn m12_02_codex_round6_intersection_eraser_skips_off_sweep_dense_layer() {
    use saier_brush::{erase_vector_strokes_along_segment, VectorEraseMode};
    use saier_scene::{VectorPoint, VectorStroke};
    use std::sync::Arc;

    let pt = |x: f32, y: f32| VectorPoint {
        x,
        y,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        corner: true,
        ..Default::default()
    };
    let mut strokes = Vec::with_capacity(600);
    for idx in 0..598u64 {
        let base_y = 200.0 + (idx as f32) * 3.0;
        let pts: Vec<VectorPoint> = (0..12)
            .map(|seg| pt(10.0 + (seg as f32) * 20.0, base_y + ((seg % 2) as f32)))
            .collect();
        strokes.push(VectorStroke {
            id: idx + 1,
            brush_preset_id: "pen".to_owned(),
            color: [0.0, 0.0, 0.0, 1.0],
            width: 2.0,
            opacity: None,
            style: None,
            points: Arc::new(pts),
        });
    }
    strokes.push(VectorStroke {
        id: 1001,
        brush_preset_id: "pen".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width: 2.0,
        opacity: None,
        style: None,
        points: Arc::new(vec![pt(0.0, 50.0), pt(200.0, 50.0)]),
    });
    strokes.push(VectorStroke {
        id: 1002,
        brush_preset_id: "pen".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width: 2.0,
        opacity: None,
        style: None,
        points: Arc::new(vec![pt(100.0, 0.0), pt(100.0, 100.0)]),
    });

    let mut next_id = 5000;
    let blank_drag = erase_vector_strokes_along_segment(
        &strokes,
        [400.0, 50.0],
        [600.0, 120.0],
        6.0,
        VectorEraseMode::UpToIntersection,
        &mut next_id,
    );
    assert_eq!(blank_drag.len(), strokes.len());
    assert_eq!(blank_drag, strokes);

    let cut_drag = erase_vector_strokes_along_segment(
        &strokes,
        [150.0, 40.0],
        [150.0, 60.0],
        4.0,
        VectorEraseMode::UpToIntersection,
        &mut next_id,
    );
    assert_eq!(cut_drag.len(), strokes.len());
    let trimmed = cut_drag.iter().find(|s| s.id == 1001).unwrap();
    assert!((trimmed.points[0].x - 0.0).abs() < 1e-3);
    assert!((trimmed.points.last().unwrap().x - 100.0).abs() < 1e-2);
}

#[test]
fn m12_02_codex_round6_emit_tile_bounds_preserves_bit_exact_dab_placement() {
    use saier_brush::{rasterize_vector_strokes_to_tiles_bounded, VectorRasterLimits};
    use saier_scene::{VectorPoint, VectorStroke, VectorStrokeStyle};
    use std::sync::Arc;

    let stroke = VectorStroke {
        id: 77,
        brush_preset_id: "crayon".to_owned(),
        color: [0.15, 0.25, 0.35, 1.0],
        width: 14.0,
        opacity: Some(0.85),
        style: Some(VectorStrokeStyle {
            texture_kind: Some("paper_grain".to_owned()),
            texture_strength: Some(0.55),
            texture_scale: Some(1.3),
            size_jitter: Some(0.4),
            scatter: Some(0.35),
            ..Default::default()
        }),
        points: Arc::new(vec![
            VectorPoint {
                x: 40.0,
                y: 90.0,
                pressure: 0.4,
                tilt_x: 0.0,
                tilt_y: 0.0,
                corner: false,
                ..Default::default()
            },
            VectorPoint {
                x: 190.0,
                y: 120.0,
                pressure: 0.85,
                tilt_x: 0.0,
                tilt_y: 0.0,
                corner: false,
                ..Default::default()
            },
            VectorPoint {
                x: 340.0,
                y: 150.0,
                pressure: 0.7,
                tilt_x: 0.0,
                tilt_y: 0.0,
                corner: false,
                ..Default::default()
            },
        ]),
    };

    let full = rasterize_vector_strokes_to_tiles_bounded(
        std::slice::from_ref(&stroke),
        false,
        VectorRasterLimits {
            max_tiles: 64,
            max_work_pixels: 32_000_000,
            allowed_tile_bounds: Some((-2, -2, 3, 3)),
            emit_tile_bounds: None,
        },
    )
    .unwrap();
    let target = TileCoord { x: 1, y: 0 };
    assert!(full.contains_key(&TileCoord { x: 0, y: 0 }));
    let expected_tile = full
        .get(&target)
        .expect("stroke must cross into tile (1, 0)");

    let dirty_only = rasterize_vector_strokes_to_tiles_bounded(
        std::slice::from_ref(&stroke),
        false,
        VectorRasterLimits {
            max_tiles: 64,
            max_work_pixels: 32_000_000,
            allowed_tile_bounds: Some((-2, -2, 3, 3)),
            emit_tile_bounds: Some((1, 0, 1, 0)),
        },
    )
    .unwrap();
    assert_eq!(dirty_only.len(), 1);
    let actual_tile = dirty_only
        .get(&target)
        .expect("emit_tile_bounds must emit tile (1, 0)");
    assert_eq!(actual_tile.as_pixels(), expected_tile.as_pixels());
}

#[test]
fn m12_02_codex_round8_continuous_intersection_erase_preserves_surviving_arm() {
    use saier_brush::{erase_vector_strokes_along_segment, VectorEraseMode};
    use saier_scene::{VectorPoint, VectorStroke};
    use std::sync::Arc;

    let pt = |x: f32, y: f32| VectorPoint {
        x,
        y,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        corner: true,
        ..Default::default()
    };
    let mk = |id: u64, pts: Vec<VectorPoint>| VectorStroke {
        id,
        brush_preset_id: "pen".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width: 2.0,
        opacity: None,
        style: None,
        points: Arc::new(pts),
    };

    for (arm_pts, cross_pts, step1, step2_near_junction, step3_left_interior, expected_end_y) in [
        (
            vec![pt(0.0, 50.0), pt(200.0, 50.0)],
            vec![pt(100.0, 0.0), pt(100.0, 100.0)],
            ([140.0, 40.0], [140.0, 60.0]),
            ([110.0, 50.0], [102.0, 50.0]),
            ([60.0, 40.0], [60.0, 60.0]),
            50.0_f32,
        ),
        (
            vec![pt(0.0, 0.0), pt(200.0, 100.0)],
            vec![pt(125.0, 0.0), pt(75.0, 100.0)],
            ([140.0, 60.0], [140.0, 80.0]),
            ([110.0, 55.0], [102.0, 51.0]),
            ([60.0, 20.0], [60.0, 40.0]),
            50.0_f32,
        ),
    ] {
        let mut next_id = 100;
        let arm = mk(1, arm_pts);
        let cross = mk(2, cross_pts);

        // Step 1 trims the right arm -> surviving left arm ends right at x=100.
        let s1 = erase_vector_strokes_along_segment(
            &[arm, cross],
            step1.0,
            step1.1,
            4.0,
            VectorEraseMode::UpToIntersection,
            &mut next_id,
        );
        let left_arm = s1.iter().find(|s| s.id == 1).unwrap();
        assert!((left_arm.points.last().unwrap().x - 100.0).abs() < 1e-2);
        assert!((left_arm.points.last().unwrap().y - expected_end_y).abs() < 1e-2);

        // Step 2 brushes near the crossing from the already-erased side -> left arm must survive!
        let s2 = erase_vector_strokes_along_segment(
            &s1,
            step2_near_junction.0,
            step2_near_junction.1,
            4.0,
            VectorEraseMode::UpToIntersection,
            &mut next_id,
        );
        assert_eq!(
            s2, s1,
            "brushing near crossing must not delete surviving arm"
        );

        // Step 3 sweeps across the interior of the left arm -> left arm must now erase.
        let s3 = erase_vector_strokes_along_segment(
            &s2,
            step3_left_interior.0,
            step3_left_interior.1,
            4.0,
            VectorEraseMode::UpToIntersection,
            &mut next_id,
        );
        assert!(
            s3.iter().all(|s| s.id != 1),
            "interior sweep across left arm must erase it: {s3:?}"
        );
        assert!(s3.iter().any(|s| s.id == 2));
    }
}

#[test]
fn m12_02_codex_round9_intersection_eraser_click_preserves_far_side_of_junction() {
    use saier_brush::{
        erase_vector_strokes_along_segment, erase_vector_strokes_at, VectorEraseMode,
    };
    use saier_scene::{VectorPoint, VectorStroke};
    use std::sync::Arc;

    let pt = |x: f32, y: f32| VectorPoint {
        x,
        y,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        corner: true,
        ..Default::default()
    };
    let mk = |id: u64, pts: Vec<VectorPoint>| VectorStroke {
        id,
        brush_preset_id: "pen".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width: 2.0,
        opacity: None,
        style: None,
        points: Arc::new(pts),
    };

    let horiz = mk(1, vec![pt(0.0, 50.0), pt(40.0, 50.0)]);
    let vert = mk(2, vec![pt(20.0, 0.0), pt(20.0, 100.0)]);

    // Case 1 (click): 12px eraser clicked at (18, 50) (2px left of crossing at x=20)
    // must remove [0, 20] and preserve [20, 40].
    let mut next_id = 100;
    let clicked = erase_vector_strokes_at(
        &[horiz.clone(), vert.clone()],
        [18.0, 50.0],
        12.0,
        VectorEraseMode::UpToIntersection,
        &mut next_id,
    );
    let kept_click: Vec<&VectorStroke> = clicked.iter().filter(|s| s.id != 2).collect();
    assert_eq!(
        kept_click.len(),
        1,
        "expected right half [20,40] to survive click: {kept_click:?}"
    );
    assert!((kept_click[0].points[0].x - 20.0).abs() < 1e-2);
    assert!((kept_click[0].points.last().unwrap().x - 40.0).abs() < 1e-2);

    // Case 2 (non-crossing drag): drag (10, 50) -> (18, 50) with 12px eraser
    // stays left of crossing and must also preserve [20, 40].
    let non_crossing = erase_vector_strokes_along_segment(
        &[horiz.clone(), vert.clone()],
        [10.0, 50.0],
        [18.0, 50.0],
        12.0,
        VectorEraseMode::UpToIntersection,
        &mut next_id,
    );
    let kept_drag: Vec<&VectorStroke> = non_crossing.iter().filter(|s| s.id != 2).collect();
    assert_eq!(
        kept_drag.len(),
        1,
        "expected right half [20,40] to survive non-crossing drag: {kept_drag:?}"
    );
    assert!((kept_drag[0].points[0].x - 20.0).abs() < 1e-2);
    assert!((kept_drag[0].points.last().unwrap().x - 40.0).abs() < 1e-2);

    // Case 3 (crossing drag): drag (10, 50) -> (30, 50) traverses both sides and removes both.
    let crossing = erase_vector_strokes_along_segment(
        &[horiz, vert],
        [10.0, 50.0],
        [30.0, 50.0],
        4.0,
        VectorEraseMode::UpToIntersection,
        &mut next_id,
    );
    assert!(crossing.iter().all(|s| s.id == 2), "crossing drag must remove both horizontal spans and preserve vertical stroke: {crossing:?}");
}

#[test]
fn m12_02_codex_round9_saierbrush_roundtrips_binary_mode_with_custom_id() {
    use saier_brush::{export_single_preset_package, parse_brush_package_json, BrushPreset};

    let custom_bin = BrushPreset {
        id: "brush-dev-12345".to_owned(),
        name: "Custom Binary Ink".to_owned(),
        binary_mode: true,
        ..BrushPreset::default_pen(3.0)
    };
    let json = export_single_preset_package(&custom_bin, None).unwrap();
    assert!(
        json.contains("\"binaryMode\": true"),
        "expected explicit binaryMode in package JSON: {json}"
    );
    let decoded = parse_brush_package_json(&json).unwrap();
    assert_eq!(decoded.presets.len(), 1);
    assert!(decoded.presets[0].binary_mode);

    // Legacy packages without `binaryMode` fall back to binary_mode only for legacy binary IDs.
    let legacy_bin_json = json
        .replace(",\n      \"binaryMode\": true", "")
        .replace("\"brush-dev-12345\"", "\"binary_pen\"");
    let decoded_legacy_bin = parse_brush_package_json(&legacy_bin_json).unwrap();
    assert!(decoded_legacy_bin.presets[0].binary_mode);

    let legacy_pen_json = json
        .replace(",\n      \"binaryMode\": true", "")
        .replace("\"brush-dev-12345\"", "\"custom_pen\"");
    let decoded_legacy_pen = parse_brush_package_json(&legacy_pen_json).unwrap();
    assert!(!decoded_legacy_pen.presets[0].binary_mode);

    // Explicit `binary_mode: false` on a legacy binary ID emits `"binaryMode": false` and round-trips false.
    let explicit_non_binary = BrushPreset {
        id: "binary_pen".to_owned(),
        name: "AA Binary ID".to_owned(),
        binary_mode: false,
        ..BrushPreset::default_pen(3.0)
    };
    let explicit_false_json = export_single_preset_package(&explicit_non_binary, None).unwrap();
    assert!(
        explicit_false_json.contains("\"binaryMode\": false"),
        "expected explicit binaryMode=false for legacy binary ID: {explicit_false_json}"
    );
    let decoded_false = parse_brush_package_json(&explicit_false_json).unwrap();
    assert!(!decoded_false.presets[0].binary_mode);
}

#[test]
fn m12_04_true_1px_and_subpixel_light_pressure_taper() {
    use saier_brush::{
        rasterize_dab_into_tile, BrushDab, BrushPreset, DabGenerator, PressureCurve, StrokePoint,
    };
    use saier_scene::{TileBuffer, TileCoord};

    // 1. Single 1px-diameter (r=0.5) dab at pixel center paints exact 1px pixel with zero bleed.
    let coord = TileCoord { x: 0, y: 0 };
    let mut center_tile = TileBuffer::new_empty();
    let centered_1px = BrushDab {
        x: 16.5,
        y: 16.5,
        radius: 0.5,
        opacity: 1.0,
        hardness: 0.9,
        color: [0.0, 0.0, 0.0, 1.0],
        ..BrushDab::default()
    };
    rasterize_dab_into_tile(&mut center_tile, coord, &centered_1px, false, false);
    assert_eq!(center_tile.get_pixel(16, 16)[3], 65535);
    assert_eq!(center_tile.get_pixel(16, 15)[3], 0);
    assert_eq!(center_tile.get_pixel(16, 17)[3], 0);
    assert_eq!(center_tile.get_pixel(15, 16)[3], 0);
    assert_eq!(center_tile.get_pixel(17, 16)[3], 0);

    // 2. Single 1px-diameter dab straddling y=16.0 splits 50/50 -> integrated column coverage ~1.0px (not bloated 2.0px).
    let mut split_tile = TileBuffer::new_empty();
    let straddle_1px = BrushDab {
        y: 16.0,
        ..centered_1px
    };
    rasterize_dab_into_tile(&mut split_tile, coord, &straddle_1px, false, false);
    let col_sum: u32 = (14..=18)
        .map(|y| u32::from(split_tile.get_pixel(16, y)[3]))
        .sum();
    assert!(
        (col_sum as i64 - 65535).abs() <= 4,
        "expected integrated 1px coverage == 65535, got {col_sum}"
    );
    assert_eq!(split_tile.get_pixel(16, 14)[3], 0);
    assert_eq!(split_tile.get_pixel(16, 17)[3], 0);

    // 3. True 1px swept pen stroke stays 1px tall.
    let mut pen_1px = BrushPreset::default_pen(0.5);
    pen_1px.pressure_size = PressureCurve::with_gamma(1.0, 1.0, 1.0);
    pen_1px.pressure_opacity = PressureCurve::with_gamma(1.0, 1.0, 1.0);
    let mut gen = DabGenerator::new();
    gen.begin_stroke();
    let mut dabs = gen.add_point(
        &pen_1px,
        [0.0, 0.0, 0.0, 1.0],
        StrokePoint {
            x: 8.5,
            y: 24.5,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
    );
    dabs.extend(gen.add_point(
        &pen_1px,
        [0.0, 0.0, 0.0, 1.0],
        StrokePoint {
            x: 40.5,
            y: 24.5,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 10.0,
        },
    ));
    dabs.extend(gen.finish_stroke(&pen_1px, [0.0, 0.0, 0.0, 1.0]));
    let mut line_tile = TileBuffer::new_empty();
    for dab in &dabs {
        rasterize_dab_into_tile(&mut line_tile, coord, dab, false, false);
    }
    assert_eq!(line_tile.get_pixel(24, 24)[3], 65535);
    assert_eq!(line_tile.get_pixel(24, 23)[3], 0);
    assert_eq!(line_tile.get_pixel(24, 25)[3], 0);

    // 4. Light-pressure sub-pixel hairline taper produces r < 0.5 and strictly increasing inked coverage.
    let gpen = BrushPreset::default_sai_gpen(2.0);
    let sample_at_pressure = |p: f32| -> (f32, u64) {
        let mut dg = DabGenerator::new();
        dg.begin_stroke();
        let d = dg.add_point(
            &gpen,
            [0.0, 0.0, 0.0, 1.0],
            StrokePoint {
                x: 32.5,
                y: 32.5,
                pressure: p,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 0.0,
            },
        );
        let mut tb = TileBuffer::new_empty();
        rasterize_dab_into_tile(&mut tb, coord, &d[0], false, false);
        let mut alpha_sum = 0u64;
        for y in 28..=37 {
            for x in 28..=37 {
                alpha_sum += u64::from(tb.get_pixel(x, y)[3]);
            }
        }
        (d[0].radius, alpha_sum)
    };
    let (r_tiny, sum_tiny) = sample_at_pressure(0.02);
    let (r_light, sum_light) = sample_at_pressure(0.10);
    let (r_full, sum_full) = sample_at_pressure(1.0);
    assert!(
        (0.05..0.5).contains(&r_tiny),
        "expected sub-pixel taper radius at p=0.02, got {r_tiny}"
    );
    assert!(
        r_tiny < r_light && r_light < r_full,
        "radii did not increase cleanly: {r_tiny} < {r_light} < {r_full}"
    );
    assert!(
        sum_tiny > 0 && sum_tiny < sum_light && sum_light < sum_full,
        "coverage must fade monotonically into hairline tip: {sum_tiny} < {sum_light} < {sum_full}"
    );
}

#[test]
fn m12_04_binary_pen_full_opacity_range_zero_aa() {
    use saier_brush::{rasterize_dab_into_tile, BrushDab};
    use saier_scene::{f32_to_u16, TileBuffer, TileCoord};

    let coord = TileCoord { x: 0, y: 0 };
    let mut painted_counts = Vec::new();
    for &opacity in &[0.01_f32, 0.25, 0.50, 0.75, 1.0] {
        let mut tile = TileBuffer::new_empty();
        let dab = BrushDab {
            x: 64.5,
            y: 64.5,
            radius: 6.0,
            opacity,
            hardness: 1.0,
            binary_mode: true,
            color: [0.0, 0.0, 0.0, 1.0],
            ..BrushDab::default()
        };
        rasterize_dab_into_tile(&mut tile, coord, &dab, false, false);
        let expected_u16 = f32_to_u16(opacity);
        let mut count = 0usize;
        for y in 50..80 {
            for x in 50..80 {
                let a = tile.get_pixel(x, y)[3];
                if a != 0 {
                    assert!(
                        (i32::from(a) - i32::from(expected_u16)).abs() <= 2,
                        "opacity={opacity}: expected uniform non-AA alpha ~{expected_u16}, got {a} at ({x},{y})"
                    );
                    count += 1;
                }
            }
        }
        assert!(count > 50, "opacity={opacity} should paint visible pixels");
        painted_counts.push(count);
    }
    assert!(
        painted_counts.windows(2).all(|w| w[0] == w[1]),
        "binary coverage mask must stay identical across 1%..100% opacity: {painted_counts:?}"
    );

    // 1x1 true binary pixel at 20% opacity across arbitrary sub-pixel offsets.
    for &(dx, dy) in &[
        (10.0_f32, 10.0_f32),
        (10.0, 10.5),
        (10.5, 10.0),
        (10.5, 10.5),
        (10.99, 10.99),
    ] {
        let mut tile_1px = TileBuffer::new_empty();
        let dab_1px = BrushDab {
            x: dx,
            y: dy,
            radius: 0.5,
            opacity: 0.20,
            hardness: 1.0,
            binary_mode: true,
            color: [0.0, 0.0, 0.0, 1.0],
            ..BrushDab::default()
        };
        rasterize_dab_into_tile(&mut tile_1px, coord, &dab_1px, false, false);
        let mut non_zero = Vec::new();
        for py in 8..=12 {
            for px in 8..=12 {
                let a = tile_1px.get_pixel(px, py)[3];
                if a != 0 {
                    non_zero.push((px, py, a));
                }
            }
        }
        assert_eq!(
            non_zero.len(),
            1,
            "1px binary dab at ({dx}, {dy}) must paint exactly 1 pixel, got {non_zero:?}"
        );
        assert_eq!(non_zero[0].0, 10);
        assert_eq!(non_zero[0].1, 10);
        assert!((i32::from(non_zero[0].2) - i32::from(f32_to_u16(0.20))).abs() <= 2);
    }
}

#[test]
fn m12_04_sai2_classic_8_pack_all_presets_calibrated_and_distinct() {
    use saier_brush::{
        apply_blur_dab, rasterize_dab_into_tile, BrushPreset, DabGenerator, StrokePoint,
    };
    use saier_scene::{TileBuffer, TileCoord};
    use std::collections::{HashMap, HashSet};

    let pack = BrushPreset::sai2_classic_pack();
    assert_eq!(pack.len(), 8);
    let ids: HashSet<&str> = pack.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids.len(), 8, "all 8 preset IDs must be distinct");

    let coord = TileCoord { x: 0, y: 0 };
    for preset in &pack {
        let roundtrip = BrushPreset::from_id(&preset.id, preset.base_radius);
        assert_eq!(roundtrip.id, preset.id);
        assert_eq!(roundtrip.binary_mode, preset.binary_mode);

        if preset.id == "sai2_blur" {
            let mut tiles = HashMap::new();
            let mut t = TileBuffer::new_empty();
            for y in 40..88 {
                for x in 40..64 {
                    t.blend_pixel_over(x, y, [1.0, 0.0, 0.0, 1.0], false);
                }
            }
            tiles.insert(coord, t);
            apply_blur_dab(
                &mut tiles,
                64.0,
                64.0,
                preset.base_radius,
                preset.opacity * preset.pressure_opacity.evaluate(0.8),
                preset.hardness,
                false,
                None,
            );
            assert!(tiles[&coord].get_pixel(64, 64)[3] > 0);
            continue;
        }

        let mut gen = DabGenerator::new();
        gen.begin_stroke();
        let mut dabs = gen.add_point(
            preset,
            [0.8, 0.2, 0.2, 1.0],
            StrokePoint {
                x: 40.0,
                y: 64.0,
                pressure: 0.4,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 0.0,
            },
        );
        dabs.extend(gen.add_point(
            preset,
            [0.8, 0.2, 0.2, 1.0],
            StrokePoint {
                x: 96.0,
                y: 64.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 16.0,
            },
        ));
        dabs.extend(gen.finish_stroke(preset, [0.8, 0.2, 0.2, 1.0]));
        assert!(!dabs.is_empty(), "preset {} produced no dabs", preset.id);
        let mut tile = TileBuffer::new_empty();
        for dab in &dabs {
            rasterize_dab_into_tile(&mut tile, coord, dab, false, false);
        }
        assert!(
            tile.get_pixel(64, 64)[3] > 0,
            "preset {} failed to paint center pixel",
            preset.id
        );
    }
}

#[test]
fn m12_04_codex_round10_fast_drag_intersection_eraser_hits_short_span_without_crossing() {
    use saier_brush::{erase_vector_strokes_along_segment, VectorEraseMode};
    use saier_scene::{VectorPoint, VectorStroke};
    use std::sync::Arc;

    let pt = |x: f32, y: f32| VectorPoint {
        x,
        y,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        corner: true,
        ..Default::default()
    };
    let mk = |id: u64, width: f32, pts: Vec<VectorPoint>| VectorStroke {
        id,
        brush_preset_id: "pen".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width,
        opacity: None,
        style: None,
        points: Arc::new(pts),
    };

    // 1. Fast 200px drag 0.75px above horizontal stroke with erase_radius=1.0 must erase 5px span [100, 105].
    let horiz = mk(1, 1.0, vec![pt(0.0, 50.0), pt(200.0, 50.0)]);
    let cross_a = mk(2, 1.0, vec![pt(100.0, 0.0), pt(100.0, 100.0)]);
    let cross_b = mk(3, 1.0, vec![pt(105.0, 0.0), pt(105.0, 100.0)]);
    let mut next_id = 100;
    let fast_res = erase_vector_strokes_along_segment(
        &[horiz, cross_a, cross_b],
        [0.0, 49.25],
        [200.0, 49.25],
        1.0,
        VectorEraseMode::UpToIntersection,
        &mut next_id,
    );
    let kept_horiz: Vec<&VectorStroke> =
        fast_res.iter().filter(|s| s.id != 2 && s.id != 3).collect();
    assert!(
        kept_horiz.is_empty(),
        "fast drag over 5px span between crossings must erase all three horizontal spans, got {kept_horiz:?}"
    );

    // 2. Diagonal non-crossing large-radius drag on the left of a junction still preserves the far side [20, 40].
    let h_junc = mk(10, 2.0, vec![pt(0.0, 50.0), pt(40.0, 50.0)]);
    let v_junc = mk(11, 2.0, vec![pt(20.0, 0.0), pt(20.0, 100.0)]);
    let diag_res = erase_vector_strokes_along_segment(
        &[h_junc, v_junc],
        [10.0, 40.0],
        [18.0, 60.0],
        12.0,
        VectorEraseMode::UpToIntersection,
        &mut next_id,
    );
    let kept_diag: Vec<&VectorStroke> = diag_res.iter().filter(|s| s.id != 11).collect();
    assert_eq!(kept_diag.len(), 1);
    assert!((kept_diag[0].points[0].x - 20.0).abs() < 1e-2);
    assert!((kept_diag[0].points.last().unwrap().x - 40.0).abs() < 1e-2);
}

#[test]
fn m12_05_codex_round11_segment_eraser_preserves_untouched_smooth_anchors() {
    use saier_brush::{erase_vector_strokes_along_segment, VectorEraseMode};
    use saier_scene::{VectorPoint, VectorStroke};
    use std::sync::Arc;

    let pt = |x: f32, y: f32| VectorPoint {
        x,
        y,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        corner: false,
        ..Default::default()
    };
    let smooth = VectorStroke {
        id: 1,
        brush_preset_id: "pen".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width: 2.0,
        opacity: None,
        style: None,
        points: Arc::new(vec![
            pt(10.0, 50.0),
            pt(40.0, 30.0),
            pt(70.0, 70.0),
            pt(100.0, 30.0),
            pt(130.0, 50.0),
            pt(170.0, 50.0),
        ]),
    };

    let mut next_id = 100;
    // Erase across only the trailing span (130..170), leaving anchors 0..=4 untouched.
    let res = erase_vector_strokes_along_segment(
        &[smooth],
        [150.0, 30.0],
        [150.0, 70.0],
        4.0,
        VectorEraseMode::Segment,
        &mut next_id,
    );
    let trimmed = res.iter().find(|s| s.id == 1).expect("left piece survives");
    assert!(!trimmed.points[0].corner);
    assert!(!trimmed.points[1].corner);
    assert!(!trimmed.points[2].corner);
    assert!(!trimmed.points[3].corner);
    assert!(!trimmed.points[4].corner);
    assert!(
        trimmed.points.len() <= 12,
        "untouched smooth spans must not be subdivided: len={}",
        trimmed.points.len()
    );
    assert!((trimmed.points[1].x - 40.0).abs() < 1e-4);
    assert!((trimmed.points[4].x - 130.0).abs() < 1e-4);
}

#[test]
fn m12_05_abr_importer_decodes_v1_v6_v10_and_rejects_corrupt_buffers() {
    use saier_brush::{parse_abr_bytes, AbrExtractOptions, AbrParseError};

    fn push_be_i32(buf: &mut Vec<u8>, v: i32) {
        buf.extend_from_slice(&v.to_be_bytes());
    }
    fn packbits_literal_row(row: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(row.len() + 1);
        out.push((row.len() - 1) as u8);
        out.extend_from_slice(row);
        out
    }

    // 1. Corrupt / short / unsupported ABR errors.
    assert_eq!(
        parse_abr_bytes(&[0, 1], &AbrExtractOptions::default()),
        Err(AbrParseError::TooShort)
    );
    let mut bad_ver = vec![0u8; 16];
    bad_ver[0..2].copy_from_slice(&99u16.to_be_bytes());
    assert_eq!(
        parse_abr_bytes(&bad_ver, &AbrExtractOptions::default()),
        Err(AbrParseError::UnsupportedVersion(99))
    );
    let mut no_samp = vec![0u8; 24];
    no_samp[0..2].copy_from_slice(&6u16.to_be_bytes());
    no_samp[2..4].copy_from_slice(&2u16.to_be_bytes());
    assert_eq!(
        parse_abr_bytes(&no_samp, &AbrExtractOptions::default()),
        Err(AbrParseError::MissingSampleSection)
    );

    // 2. ABR v1 raw 8-bit sampled brush (4x4).
    let mut v1 = Vec::new();
    v1.extend_from_slice(&1u16.to_be_bytes());
    v1.extend_from_slice(&1u16.to_be_bytes()); // count = 1
    v1.extend_from_slice(&2u16.to_be_bytes()); // sampled brush type 2
    let mut body_v1 = vec![0u8; 10];
    push_be_i32(&mut body_v1, 0);
    push_be_i32(&mut body_v1, 0);
    push_be_i32(&mut body_v1, 4);
    push_be_i32(&mut body_v1, 4);
    body_v1.extend_from_slice(&8i16.to_be_bytes());
    body_v1.push(0); // uncompressed
    let v1_pixels: Vec<u8> = (0..16).map(|i| (i as u8) * 16).collect();
    body_v1.extend_from_slice(&v1_pixels);
    v1.extend_from_slice(&(body_v1.len() as u32).to_be_bytes());
    v1.extend_from_slice(&body_v1);

    let res_v1 = parse_abr_bytes(&v1, &AbrExtractOptions::default()).expect("v1 ABR parses");
    assert_eq!(res_v1.version, 1);
    assert_eq!(res_v1.tips.len(), 1);
    assert_eq!(res_v1.presets.len(), 1);
    assert_eq!(res_v1.tips[0].width, 4);
    assert_eq!(res_v1.tips[0].height, 4);
    assert_eq!(res_v1.tips[0].alpha, v1_pixels);
    assert_eq!(res_v1.presets[0].group.as_deref(), Some("Imported · ABR"));

    // 3. ABR v6 & v10 16-bit PackBits RLE in 8BIMsamp section.
    let mut samp_entry = vec![0u8; 47];
    push_be_i32(&mut samp_entry, 0);
    push_be_i32(&mut samp_entry, 0);
    push_be_i32(&mut samp_entry, 4);
    push_be_i32(&mut samp_entry, 4);
    samp_entry.extend_from_slice(&16i16.to_be_bytes());
    samp_entry.push(1); // PackBits
    let mut encoded_rows = Vec::new();
    let mut row_lens = Vec::new();
    for y in 0..4u8 {
        let mut raw_row = Vec::new();
        for x in 0..4u8 {
            let val16 = u16::from((y * 4 + x + 1) * 15) << 8;
            raw_row.extend_from_slice(&val16.to_be_bytes());
        }
        let packed = packbits_literal_row(&raw_row);
        row_lens.push(packed.len() as u16);
        encoded_rows.extend_from_slice(&packed);
    }
    for rl in row_lens {
        samp_entry.extend_from_slice(&rl.to_be_bytes());
    }
    samp_entry.extend_from_slice(&encoded_rows);

    let mut samp_section = Vec::new();
    samp_section.extend_from_slice(&(samp_entry.len() as u32).to_be_bytes());
    samp_section.extend_from_slice(&samp_entry);
    while samp_section.len() % 4 != 0 {
        samp_section.push(0);
    }

    for ver in [6u16, 10u16] {
        let mut abr = Vec::new();
        abr.extend_from_slice(&ver.to_be_bytes());
        abr.extend_from_slice(&2u16.to_be_bytes());
        abr.extend_from_slice(b"8BIMsamp");
        abr.extend_from_slice(&(samp_section.len() as u32).to_be_bytes());
        abr.extend_from_slice(&samp_section);
        let parsed = parse_abr_bytes(&abr, &AbrExtractOptions::default()).expect("8BIMsamp parses");
        assert_eq!(parsed.version, ver);
        assert_eq!(parsed.tips.len(), 1);
        assert_eq!(parsed.tips[0].alpha[0], 15);
        assert_eq!(parsed.tips[0].alpha[15], 240);
    }
}

#[test]
fn m12_05_sai2_ini_bmp_png_and_path_traversal_safety() {
    use saier_brush::{
        decode_bmp_grayscale, decode_sai2_text, normalize_sai2_tip_alpha, parse_sai2_brush_ini,
        resolve_sai2_asset_relative_path, rgba8_to_grayscale_normalized,
    };

    // 1. UTF-16LE BOM decoding + percent/ratio parsing.
    let ini_src = "name = Soft Ink\nTool = Watercolor\nsize = 24px\nminsize = 25%\ndensity = 80\nblending = 45\ndilution = 30%\npersistence = 82\nkeep_opacity = 1\nelemap = bristle_tip\npapertex = cold_paper\ntexture_depth = 65%\n";
    let mut utf16le = vec![0xFFu8, 0xFEu8];
    for u in ini_src.encode_utf16() {
        utf16le.extend_from_slice(&u.to_le_bytes());
    }
    let decoded_txt = decode_sai2_text(&utf16le);
    let parsed = parse_sai2_brush_ini(&decoded_txt, "Fallback", None).expect("SAI2 ini parses");
    assert_eq!(parsed.preset.name, "Soft Ink");
    assert!((parsed.preset.base_radius - 12.0).abs() < 1e-4);
    assert!((parsed.preset.pressure_size.min - 0.25).abs() < 1e-4);
    assert!((parsed.preset.opacity - 0.80).abs() < 1e-4);
    assert!((parsed.preset.blending - 0.45).abs() < 1e-4);
    assert!((parsed.preset.dilution - 0.30).abs() < 1e-4);
    assert!((parsed.preset.persistence - 0.82).abs() < 1e-4);
    assert!(parsed.preset.keep_opacity);
    assert!((parsed.preset.texture_strength - 0.65).abs() < 1e-4);
    assert_eq!(parsed.tip_asset_ref.as_deref(), Some("bristle_tip"));
    assert_eq!(parsed.texture_asset_ref.as_deref(), Some("cold_paper"));

    // 2. BMP 24-bit decode (dark ink center on white 4x4 background) & tip alpha inversion.
    let mut bmp = vec![0u8; 54 + 4 * 12];
    bmp[0..2].copy_from_slice(b"BM");
    let total_sz = bmp.len() as u32;
    bmp[2..6].copy_from_slice(&total_sz.to_le_bytes());
    bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
    bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
    bmp[18..22].copy_from_slice(&4i32.to_le_bytes());
    bmp[22..26].copy_from_slice(&4i32.to_le_bytes());
    bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
    bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
    for y in 0..4usize {
        for x in 0..4usize {
            let off = 54 + y * 12 + x * 3;
            let v = if (1..=2).contains(&x) && (1..=2).contains(&y) {
                0u8
            } else {
                255u8
            };
            bmp[off..off + 3].copy_from_slice(&[v, v, v]);
        }
    }
    let (bw, bh, gray) = decode_bmp_grayscale(&bmp, 256).expect("24-bit BMP decodes");
    assert_eq!((bw, bh), (4, 4));
    let tip_alpha = normalize_sai2_tip_alpha(bw, bh, &gray);
    assert_eq!(tip_alpha[0], 0);
    assert_eq!(tip_alpha[5], 255);

    // 3. PNG-style transparent RGBA8 -> grayscale extraction.
    let rgba = [
        0u8, 0, 0, 0, // transparent corner
        0, 0, 0, 255, // opaque black stroke
        0, 0, 0, 128, // semi-opaque stroke
        0, 0, 0, 0,
    ];
    let (rw, rh, rgray) = rgba8_to_grayscale_normalized(2, 2, &rgba, 64).expect("RGBA8 normalizes");
    assert_eq!((rw, rh), (2, 2));
    assert_eq!(rgray[0], 255);
    assert_eq!(rgray[1], 0);

    // 4. Path traversal, Windows drive letter, and symlink escape containment.
    let tmp = std::env::temp_dir().join(format!("saier-sai2-path-sec-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let sai2_root = tmp.join("SAI2");
    let brushf = sai2_root.join("brushf");
    let elemap = sai2_root.join("elemap");
    let outside_dir = tmp.join("Outside");
    std::fs::create_dir_all(&brushf).unwrap();
    std::fs::create_dir_all(&elemap).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();
    let valid_tip = elemap.join("bristle_tip.bmp");
    std::fs::write(&valid_tip, &bmp).unwrap();
    let secret_outside = outside_dir.join("secret.bmp");
    std::fs::write(&secret_outside, &bmp).unwrap();

    assert!(
        resolve_sai2_asset_relative_path(&brushf, "bristle_tip", &["elemap"]).is_some(),
        "must resolve extensionless sibling elemap asset"
    );
    assert!(
        resolve_sai2_asset_relative_path(&brushf, "../Outside/secret.bmp", &["elemap"]).is_none()
    );
    assert!(resolve_sai2_asset_relative_path(&brushf, "/etc/passwd", &["elemap"]).is_none());
    assert!(
        resolve_sai2_asset_relative_path(&brushf, r"C:\Windows\secret.bmp", &["elemap"]).is_none()
    );

    #[cfg(unix)]
    {
        let symlink_escape = elemap.join("escape.bmp");
        std::os::unix::fs::symlink(&secret_outside, &symlink_escape).unwrap();
        assert!(
            resolve_sai2_asset_relative_path(&brushf, "escape.bmp", &["elemap"]).is_none(),
            "canonicalize containment must reject symlinks pointing outside SAI2 root"
        );
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn m12_05_multi_preset_saierbrush_preserves_group_sort_and_custom_texture() {
    use saier_brush::{export_brush_package_with_assets, parse_brush_package_json, BrushPreset};

    let tex = CustomBrushTexture::new("Washi Grain", 4, 4, vec![180u8; 16]).unwrap();
    let mut p1 = BrushPreset::default_pen(3.0);
    p1.id = "custom-a".to_owned();
    p1.name = "Line A".to_owned();
    p1.group = Some("Inking".to_owned());
    p1.sort_order = 1;

    let mut p2 = BrushPreset::default_pencil(8.0);
    p2.id = "custom-b".to_owned();
    p2.name = "Pencil B".to_owned();
    p2.group = Some("Sketch".to_owned());
    p2.sort_order = 2;
    p2.texture_id = Some("tex-washi".to_owned());
    p2.texture_strength = 0.72;

    let json =
        export_brush_package_with_assets("Artist Pack", &[p1, p2], &[], &[("tex-washi", &tex)])
            .expect("export multi-preset pack with texture");
    let decoded = parse_brush_package_json(&json).expect("decode multi-preset pack");
    assert_eq!(decoded.presets.len(), 2);
    assert_eq!(decoded.presets[0].group.as_deref(), Some("Inking"));
    assert_eq!(decoded.presets[0].sort_order, 1);
    assert_eq!(decoded.presets[1].group.as_deref(), Some("Sketch"));
    assert_eq!(decoded.presets[1].sort_order, 2);
    assert_eq!(decoded.presets[1].texture_id.as_deref(), Some("tex-washi"));
    assert_eq!(decoded.texture_ids, vec!["tex-washi".to_owned()]);
    assert_eq!(decoded.textures.len(), 1);
    assert_eq!(decoded.textures[0].name, "Washi Grain");
    assert_eq!(decoded.textures[0].alpha, vec![180u8; 16]);
}

#[test]
fn m12_05_codex_round12_abr_v2_long_utf16_name_and_strict_packbits() {
    use saier_brush::{parse_abr_bytes, AbrExtractOptions, AbrParseError};

    fn push_be_i32(buf: &mut Vec<u8>, v: i32) {
        buf.extend_from_slice(&v.to_be_bytes());
    }

    // 1. ABR v2 with 40-char UTF-16BE name (> 64-byte fixed probe window) preserves name & pixels.
    let brush_name = "My Very Long Photoshop Sampled Brush Tip";
    assert!(brush_name.len() == 40);
    let mut units: Vec<u16> = brush_name.encode_utf16().collect();
    units.push(0); // Photoshop v2 NUL terminator
    let mut body_v2 = Vec::new();
    body_v2.extend_from_slice(&[0u8; 4]); // misc
    body_v2.extend_from_slice(&25u16.to_be_bytes()); // spacing
    body_v2.extend_from_slice(&(units.len() as u32).to_be_bytes());
    for u in units {
        body_v2.extend_from_slice(&u.to_be_bytes());
    }
    body_v2.push(1); // antialiasing
    body_v2.extend_from_slice(&[0u8; 8]); // short bounds (t, l, b, r)
    push_be_i32(&mut body_v2, 0);
    push_be_i32(&mut body_v2, 0);
    push_be_i32(&mut body_v2, 4);
    push_be_i32(&mut body_v2, 4);
    body_v2.extend_from_slice(&8i16.to_be_bytes()); // 8-bit
    body_v2.push(0); // uncompressed
    let expected_pixels: Vec<u8> = (0..16u8).map(|i| i * 15 + 5).collect();
    body_v2.extend_from_slice(&expected_pixels);

    let mut abr_v2 = Vec::new();
    abr_v2.extend_from_slice(&2u16.to_be_bytes());
    abr_v2.extend_from_slice(&1u16.to_be_bytes());
    abr_v2.extend_from_slice(&2u16.to_be_bytes());
    abr_v2.extend_from_slice(&(body_v2.len() as u32).to_be_bytes());
    abr_v2.extend_from_slice(&body_v2);

    let parsed_v2 =
        parse_abr_bytes(&abr_v2, &AbrExtractOptions::default()).expect("long-name v2 ABR parses");
    assert_eq!(parsed_v2.version, 2);
    assert_eq!(parsed_v2.tips.len(), 1);
    assert_eq!(parsed_v2.tips[0].name, brush_name);
    assert_eq!(parsed_v2.presets[0].name, brush_name);
    assert_eq!(parsed_v2.tips[0].alpha, expected_pixels);

    // 2. Truncated PackBits row (declared row_len exceeds sample end) & short decoded width reject.
    let build_v6_packbits = |row_lengths: [u16; 4], row_payload: &[u8]| -> Vec<u8> {
        let mut samp_entry = vec![0u8; 47];
        push_be_i32(&mut samp_entry, 0);
        push_be_i32(&mut samp_entry, 0);
        push_be_i32(&mut samp_entry, 4);
        push_be_i32(&mut samp_entry, 4);
        samp_entry.extend_from_slice(&8i16.to_be_bytes());
        samp_entry.push(1);
        for rl in row_lengths {
            samp_entry.extend_from_slice(&rl.to_be_bytes());
        }
        samp_entry.extend_from_slice(row_payload);
        let mut samp_section = Vec::new();
        samp_section.extend_from_slice(&(samp_entry.len() as u32).to_be_bytes());
        samp_section.extend_from_slice(&samp_entry);
        while samp_section.len() % 4 != 0 {
            samp_section.push(0);
        }
        let mut abr = Vec::new();
        abr.extend_from_slice(&6u16.to_be_bytes());
        abr.extend_from_slice(&2u16.to_be_bytes());
        abr.extend_from_slice(b"8BIMsamp");
        abr.extend_from_slice(&(samp_section.len() as u32).to_be_bytes());
        abr.extend_from_slice(&samp_section);
        abr
    };

    // Row 0 claims 50 encoded bytes past sample_end; only 2 bytes exist.
    let truncated_abr = build_v6_packbits([50, 2, 2, 2], &[0u8, 255]);
    assert_eq!(
        parse_abr_bytes(&truncated_abr, &AbrExtractOptions::default()),
        Err(AbrParseError::NoReadableTips)
    );

    // Each row fits cleanly in 2 bytes, but literal run (n=1 -> 2 pixels) is shorter than width=4.
    let short_width_abr = build_v6_packbits(
        [3, 3, 3, 3],
        &[
            1, 200, 200, // row 0: only 2 bytes for width 4
            1, 200, 200, // row 1
            1, 200, 200, // row 2
            1, 200, 200, // row 3
        ],
    );
    assert_eq!(
        parse_abr_bytes(&short_width_abr, &AbrExtractOptions::default()),
        Err(AbrParseError::NoReadableTips)
    );
}

#[test]
fn m12_05_codex_round13_sai2_explicit_percent_and_abr_truncation() {
    use saier_brush::{parse_abr_bytes, parse_sai2_brush_ini, AbrExtractOptions};

    // 1. Explicit `%` suffix always scales by 1/100 even when numeric value <= 4.0 or <= 16.0.
    let ini_pct = "\
name = Percent Precision
spacing = 2%
texture = paper.bmp
texture_scale = 10%
";
    let parsed_pct = parse_sai2_brush_ini(ini_pct, "Fallback", None).unwrap();
    assert!((parsed_pct.preset.spacing - 0.02).abs() < 1e-6);
    assert!((parsed_pct.preset.texture_scale - 0.1).abs() < 1e-6);

    let ini_mixed = "\
name = Percent Mixed
spacing = 25
texture = paper.bmp
texture_scale = 250%
";
    let parsed_mixed = parse_sai2_brush_ini(ini_mixed, "Fallback", None).unwrap();
    assert!((parsed_mixed.preset.spacing - 0.25).abs() < 1e-6);
    assert!((parsed_mixed.preset.texture_scale - 2.5).abs() < 1e-6);

    // 2. ABR v6 & v1 with 35 samples under default 32-tip limit disclose truncation cleanly.
    let mut samp_section = Vec::new();
    for i in 0..35u8 {
        let mut entry = vec![0u8; 47];
        for v in [0i32, 0, 4, 4] {
            entry.extend_from_slice(&v.to_be_bytes());
        }
        entry.extend_from_slice(&8i16.to_be_bytes());
        entry.push(0); // uncompressed
        entry.extend_from_slice(&[200u8.wrapping_add(i); 16]);
        samp_section.extend_from_slice(&(entry.len() as u32).to_be_bytes());
        samp_section.extend_from_slice(&entry);
        while samp_section.len() % 4 != 0 {
            samp_section.push(0);
        }
    }
    let mut abr_v6 = Vec::new();
    abr_v6.extend_from_slice(&6u16.to_be_bytes());
    abr_v6.extend_from_slice(&2u16.to_be_bytes());
    abr_v6.extend_from_slice(b"8BIMsamp");
    abr_v6.extend_from_slice(&(samp_section.len() as u32).to_be_bytes());
    abr_v6.extend_from_slice(&samp_section);

    let res_v6 = parse_abr_bytes(&abr_v6, &AbrExtractOptions::default()).unwrap();
    assert_eq!(res_v6.tips.len(), 32);
    assert_eq!(res_v6.truncated_samples, 3);
    assert!(
        res_v6
            .warnings
            .iter()
            .any(|w| w.contains("truncated") && w.contains("3")),
        "expected v6 ABR truncation warning, got {:?}",
        res_v6.warnings
    );

    let mut abr_v1 = Vec::new();
    abr_v1.extend_from_slice(&1u16.to_be_bytes());
    abr_v1.extend_from_slice(&35u16.to_be_bytes());
    for i in 0..35u8 {
        let mut body = vec![0u8; 10];
        for v in [0i32, 0, 4, 4] {
            body.extend_from_slice(&v.to_be_bytes());
        }
        body.extend_from_slice(&8i16.to_be_bytes());
        body.push(0);
        body.extend_from_slice(&[180u8.wrapping_add(i); 16]);
        abr_v1.extend_from_slice(&2u16.to_be_bytes());
        abr_v1.extend_from_slice(&(body.len() as u32).to_be_bytes());
        abr_v1.extend_from_slice(&body);
    }
    let res_v1 = parse_abr_bytes(&abr_v1, &AbrExtractOptions::default()).unwrap();
    assert_eq!(res_v1.tips.len(), 32);
    assert_eq!(res_v1.truncated_samples, 3);
    assert!(res_v1
        .warnings
        .iter()
        .any(|w| w.contains("truncated") && w.contains("3")));
}

#[test]
fn m12_05_codex_round14_legacy_vector_stamp_ini_zero_strength_and_zero_sort_order() {
    use std::sync::Arc;

    use saier_brush::{
        export_brush_package_with_assets, parse_brush_package_json, parse_sai2_brush_ini,
        rasterize_vector_strokes_to_tiles, BrushPreset,
    };
    use saier_scene::{TileCoord, VectorPoint, VectorStroke, VectorStrokeStyle};

    // 1. Legacy vector stroke (`style: None`, `stamp_v2 = false`) preserves pre-M12-04 0.5px floor
    //    even after adding a new `stamp_v2 = true` stroke to the same vector layer.
    let legacy_stroke = VectorStroke {
        id: 1,
        brush_preset_id: "pen".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width: 1.0,
        opacity: Some(1.0),
        style: None,
        points: Arc::new(vec![
            VectorPoint {
                x: 16.0,
                y: 20.0,
                pressure: 0.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                corner: false,
                ..Default::default()
            },
            VectorPoint {
                x: 40.0,
                y: 20.0,
                pressure: 0.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                corner: false,
                ..Default::default()
            },
        ]),
    };
    let legacy_alone =
        rasterize_vector_strokes_to_tiles(std::slice::from_ref(&legacy_stroke), false);
    let legacy_px = |y: u32| -> u16 {
        legacy_alone
            .get(&TileCoord { x: 0, y: 0 })
            .map(|t| (16..40).map(|x| t.get_pixel(x, y)[3]).max().unwrap_or(0))
            .unwrap_or(0)
    };
    let max_legacy = legacy_px(20);

    let v2_same_geom = VectorStroke {
        id: 2,
        style: Some(VectorStrokeStyle {
            stamp_v2: true,
            ..Default::default()
        }),
        points: Arc::new(vec![
            VectorPoint {
                x: 16.0,
                y: 80.0,
                pressure: 0.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                corner: false,
                ..Default::default()
            },
            VectorPoint {
                x: 40.0,
                y: 80.0,
                pressure: 0.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                corner: false,
                ..Default::default()
            },
        ]),
        ..legacy_stroke.clone()
    };
    let combined = rasterize_vector_strokes_to_tiles(&[legacy_stroke, v2_same_geom], false);
    let combined_tile = combined.get(&TileCoord { x: 0, y: 0 }).unwrap();
    let max_legacy_after = (16..40)
        .map(|x| combined_tile.get_pixel(x, 20)[3])
        .max()
        .unwrap_or(0);
    let max_v2_after = (16..40)
        .map(|x| combined_tile.get_pixel(x, 80)[3])
        .max()
        .unwrap_or(0);
    assert_eq!(max_legacy_after, max_legacy);
    assert!(
        max_legacy_after > max_v2_after * 4,
        "legacy vector stroke must preserve 0.5px floor vs stamp_v2 subpixel taper: legacy={max_legacy_after}, v2={max_v2_after}"
    );

    // 2. SAI2 INI explicit `texture_strength = 0` holds regardless of key ordering.
    let before_ini = "name = Zero First\ntexture_strength = 0\ntexture = paper.bmp\n";
    let after_ini = "name = Zero After\ntexture = paper.bmp\ntexture_strength = 0\n";
    let default_ini = "name = Omitted Strength\ntexture = paper.bmp\n";
    assert_eq!(
        parse_sai2_brush_ini(before_ini, "Fallback", None)
            .unwrap()
            .preset
            .texture_strength,
        0.0
    );
    assert_eq!(
        parse_sai2_brush_ini(after_ini, "Fallback", None)
            .unwrap()
            .preset
            .texture_strength,
        0.0
    );
    assert!(
        (parse_sai2_brush_ini(default_ini, "Fallback", None)
            .unwrap()
            .preset
            .texture_strength
            - 0.55)
            .abs()
            < 1e-6
    );

    // 3. Zero sort_order is serialized explicitly so `[1, 0]` stays `[1, 0]` on import.
    let mut p_one = BrushPreset::default_pen(4.0);
    p_one.id = "ord-1".to_owned();
    p_one.sort_order = 1;
    let mut p_zero = BrushPreset::default_pen(4.0);
    p_zero.id = "ord-0".to_owned();
    p_zero.sort_order = 0;
    let json = export_brush_package_with_assets("ZeroSort", &[p_one, p_zero], &[], &[]).unwrap();
    let decoded = parse_brush_package_json(&json).unwrap();
    assert_eq!(decoded.presets[0].sort_order, 1);
    assert_eq!(decoded.presets[1].sort_order, 0);
}

#[test]
fn m12_05_codex_round15_blur_package_exports_web_smudge_engine_and_preserves_tool_hint() {
    use saier_brush::{export_single_preset_package, parse_brush_package_json};

    let mut blur = BrushPreset::default_sai2_blur(14.0);
    blur.id = "studio-blur-custom".to_owned();
    blur.name = "Studio Blur".to_owned();

    let json = export_single_preset_package(&blur, None).expect("export blur package");
    let raw: serde_json::Value = serde_json::from_str(&json).expect("valid package json");
    let raw_preset = &raw["presets"][0];
    assert_eq!(
        raw_preset["engine"].as_str(),
        Some("smudge"),
        "exported Studio Blur must use supported web engine 'smudge', got {:?}",
        raw_preset["engine"]
    );
    assert_eq!(raw_preset["toolHint"].as_str(), Some("blur"));

    let reparsed = parse_brush_package_json(&json).expect("reparse blur package");
    assert_eq!(reparsed.presets[0].tool_hint.as_deref(), Some("blur"));
}

#[test]
fn m12_05_codex_round16_transparent_png_tip_ini_pressure_order_and_abr_dims() {
    use saier_brush::{
        parse_abr_bytes, parse_sai2_brush_ini, rgba8_to_tip_alpha_normalized, AbrExtractOptions,
    };

    // 1. Transparent RGBA PNG brush tip with black diagonal reaching corners (0,0) and (3,3)
    // must preserve its alpha cutout instead of inverting based on dark corners.
    let mut diag_rgba = vec![0u8; 4 * 4 * 4];
    for y in 0..4usize {
        for x in 0..4usize {
            let idx = (y * 4 + x) * 4;
            if x == y {
                diag_rgba[idx..idx + 4].copy_from_slice(&[0, 0, 0, 255]);
            }
        }
    }
    let (tw, th, tip_alpha) =
        rgba8_to_tip_alpha_normalized(4, 4, &diag_rgba, 256).expect("transparent tip");
    assert_eq!((tw, th), (4, 4));
    for y in 0..4usize {
        for x in 0..4usize {
            let expected = if x == y { 255 } else { 0 };
            assert_eq!(tip_alpha[y * 4 + x], expected, "pixel ({x}, {y}) inverted");
        }
    }

    // Opaque black-on-white bitmap still auto-inverts using SAI2 luminance polarity rules.
    let mut opaque_rgba = vec![255u8; 4 * 4 * 4];
    let center_idx = (4 + 1) * 4;
    opaque_rgba[center_idx..center_idx + 4].copy_from_slice(&[0, 0, 0, 255]);
    let (_, _, opaque_alpha) =
        rgba8_to_tip_alpha_normalized(4, 4, &opaque_rgba, 256).expect("opaque tip");
    assert_eq!(opaque_alpha[0], 0);
    assert_eq!(opaque_alpha[5], 255);

    // 2. INI pressure toggles apply identically regardless of key order relative to min_size / min_density.
    let ini_a = "name = OrderTest\npressure_size = false\nmin_size = 25%\npressure_density = false\nmin_density = 20%\n";
    let ini_b = "name = OrderTest\nmin_size = 25%\npressure_size = false\nmin_density = 20%\npressure_density = false\n";
    let parsed_a = parse_sai2_brush_ini(ini_a, "OrderTest", None).unwrap();
    let parsed_b = parse_sai2_brush_ini(ini_b, "OrderTest", None).unwrap();
    assert_eq!(parsed_a.preset.pressure_size, parsed_b.preset.pressure_size);
    assert_eq!(
        parsed_a.preset.pressure_opacity,
        parsed_b.preset.pressure_opacity
    );
    assert!((parsed_a.preset.pressure_size.min - 1.0).abs() < 1e-6);
    assert!((parsed_a.preset.pressure_opacity.min - 1.0).abs() < 1e-6);

    // 3. Synthetic ABR samples with identical alpha bytes but swapped dimensions (4x2 vs 2x4)
    // produce distinct tip.id and preset.id.
    let make_abr_v6 = |w: i32, h: i32, pixels: &[u8]| -> Vec<u8> {
        let mut samp_entry = vec![0u8; 47];
        samp_entry.extend_from_slice(&0i32.to_be_bytes());
        samp_entry.extend_from_slice(&0i32.to_be_bytes());
        samp_entry.extend_from_slice(&h.to_be_bytes()); // bottom
        samp_entry.extend_from_slice(&w.to_be_bytes()); // right
        samp_entry.extend_from_slice(&8i16.to_be_bytes());
        samp_entry.push(0); // uncompressed 8-bit
        samp_entry.extend_from_slice(pixels);

        let mut samp_section = Vec::new();
        samp_section.extend_from_slice(&(samp_entry.len() as u32).to_be_bytes());
        samp_section.extend_from_slice(&samp_entry);
        while samp_section.len() % 4 != 0 {
            samp_section.push(0);
        }

        let mut abr = Vec::new();
        abr.extend_from_slice(&6u16.to_be_bytes());
        abr.extend_from_slice(&2u16.to_be_bytes());
        abr.extend_from_slice(b"8BIMsamp");
        abr.extend_from_slice(&(samp_section.len() as u32).to_be_bytes());
        abr.extend_from_slice(&samp_section);
        abr
    };
    let solid = vec![255u8; 8];
    let opts = AbrExtractOptions {
        id_prefix: "shape".to_owned(),
        ..AbrExtractOptions::default()
    };
    let res_wide = parse_abr_bytes(&make_abr_v6(4, 2, &solid), &opts).unwrap();
    let res_tall = parse_abr_bytes(&make_abr_v6(2, 4, &solid), &opts).unwrap();
    assert_ne!(res_wide.tips[0].id, res_tall.tips[0].id);
    assert_ne!(res_wide.presets[0].id, res_tall.presets[0].id);
}

#[test]
fn m12_05_codex_round17_vector_custom_texture_package_limits_and_ungrouped() {
    use saier_brush::{
        export_brush_package_with_assets, parse_brush_package_json,
        rasterize_vector_strokes_to_tiles, BrushPackageError, CustomBrushTip,
        MAX_BRUSH_ASSETS_PER_KIND,
    };
    use saier_scene::{VectorPoint, VectorStroke, VectorStrokeStyle, VectorStrokeTexture};
    use std::sync::Arc;

    // 1. Vector stroke rasterization preserves `VectorStrokeStyle::custom_texture`.
    let checker: Vec<u8> = (0..(4 * 4))
        .map(|i| if ((i % 4) + (i / 4)) % 2 == 0 { 255 } else { 0 })
        .collect();
    let base_stroke = VectorStroke {
        id: 1,
        brush_preset_id: "pen".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width: 12.0,
        opacity: Some(1.0),
        points: Arc::new(vec![
            VectorPoint {
                x: 16.0,
                y: 32.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                corner: false,
                ..Default::default()
            },
            VectorPoint {
                x: 48.0,
                y: 32.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                corner: false,
                ..Default::default()
            },
        ]),
        style: None,
    };
    let mut tex_stroke = base_stroke.clone();
    tex_stroke.style = Some(VectorStrokeStyle {
        texture_strength: Some(0.95),
        texture_scale: Some(1.0),
        custom_texture: Some(VectorStrokeTexture {
            width: 4,
            height: 4,
            alpha: Arc::new(checker),
        }),
        stamp_v2: true,
        ..Default::default()
    });
    let plain_tiles = rasterize_vector_strokes_to_tiles(&[base_stroke], false);
    let tex_tiles = rasterize_vector_strokes_to_tiles(&[tex_stroke], false);
    let coord = TileCoord { x: 0, y: 0 };
    assert_ne!(
        plain_tiles.get(&coord).unwrap().as_pixels(),
        tex_tiles.get(&coord).unwrap().as_pixels(),
        "vector strokes with custom paper texture must modulate rasterized tile pixels"
    );

    // 2. Portable package limits: >32 tips, >32 textures, >4 MiB JSON, >512px dims.
    let mut base_preset = BrushPreset::default_pen(8.0);
    base_preset.id = "ungrouped-pen".to_owned();
    base_preset.group = None;

    let too_many_tips: Vec<CustomBrushTip> = (0..=MAX_BRUSH_ASSETS_PER_KIND)
        .map(|i| {
            CustomBrushTip::new(format!("tip-{i}"), format!("Tip {i}"), 2, 2, vec![255; 4]).unwrap()
        })
        .collect();
    let tip_refs: Vec<&CustomBrushTip> = too_many_tips.iter().collect();
    assert!(matches!(
        export_brush_package_with_assets(
            "TooManyTips",
            std::slice::from_ref(&base_preset),
            &tip_refs,
            &[],
        ),
        Err(BrushPackageError::PackageLimitExceeded(_))
    ));

    let too_many_tex: Vec<(String, CustomBrushTexture)> = (0..=MAX_BRUSH_ASSETS_PER_KIND)
        .map(|i| {
            (
                format!("tex-{i}"),
                CustomBrushTexture::new(format!("Tex {i}"), 2, 2, vec![128; 4]).unwrap(),
            )
        })
        .collect();
    let tex_refs: Vec<(&str, &CustomBrushTexture)> = too_many_tex
        .iter()
        .map(|(id, t)| (id.as_str(), t))
        .collect();
    assert!(matches!(
        export_brush_package_with_assets(
            "TooManyTex",
            std::slice::from_ref(&base_preset),
            &[],
            &tex_refs,
        ),
        Err(BrushPackageError::PackageLimitExceeded(_))
    ));

    // Oversized asset (>512px) rejected with InvalidAsset.
    let mut oversize_tip = CustomBrushTip::new("tiny", "Tiny", 2, 2, vec![255; 4]).unwrap();
    oversize_tip.width = 513;
    oversize_tip.height = 1;
    oversize_tip.alpha = vec![255; 513];
    assert!(matches!(
        export_brush_package_with_assets(
            "OversizeDim",
            std::slice::from_ref(&base_preset),
            &[&oversize_tip],
            &[],
        ),
        Err(BrushPackageError::InvalidAsset(_))
    ));

    // >4 MiB serialized JSON limit: 15 distinct 512x512 raw-gray8-base64 bitmaps (~5.2 MiB base64).
    let oversized_pkg_tips: Vec<CustomBrushTip> = (0..15)
        .map(|i| {
            CustomBrushTip::new(
                format!("big-tip-{i}"),
                format!("Big {i}"),
                512,
                512,
                vec![(i * 17) as u8; 512 * 512],
            )
            .unwrap()
        })
        .collect();
    let big_refs: Vec<&CustomBrushTip> = oversized_pkg_tips.iter().collect();
    assert!(matches!(
        export_brush_package_with_assets(
            "Over4MiB",
            std::slice::from_ref(&base_preset),
            &big_refs,
            &[],
        ),
        Err(BrushPackageError::PackageLimitExceeded(_))
    ));

    // 3. Preserving Ungrouped (`group: None`) instead of rewriting to `"Custom"`.
    let json = export_brush_package_with_assets(
        "UngroupedPack",
        std::slice::from_ref(&base_preset),
        &[],
        &[],
    )
    .unwrap();
    assert!(!json.contains("\"Custom\""));
    let decoded = parse_brush_package_json(&json).unwrap();
    assert_eq!(decoded.presets[0].group, None);
}

#[test]
fn m12_05_codex_round17_sai2_case_insensitive_asset_resolution_and_non_binary_ini() {
    use saier_brush::{
        parse_sai2_brush_ini, pick_unique_case_insensitive_match, resolve_sai2_asset_relative_path,
    };

    // 1. Pure matching helper: exact preference, unambiguous CI match, ambiguity rejection.
    assert_eq!(
        pick_unique_case_insensitive_match("Grain.bmp", ["grain.bmp", "Grain.bmp"]),
        Some("Grain.bmp")
    );
    assert_eq!(
        pick_unique_case_insensitive_match("GRAIN.BMP", ["Grain.bmp", "Other.bmp"]),
        Some("Grain.bmp")
    );
    assert_eq!(
        pick_unique_case_insensitive_match("GRAIN.bmp", ["Grain.bmp", "grain.BMP"]),
        None
    );

    // 2. Disk resolution handles case-mismatched folder & filename within allowed subtree.
    let tmp = std::env::temp_dir().join(format!("saier_m12_r17_sai2_ci_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let brush_dir = tmp.join("brushtip");
    let paper_dir = tmp.join("Papertex");
    std::fs::create_dir_all(&brush_dir).unwrap();
    std::fs::create_dir_all(&paper_dir).unwrap();
    std::fs::write(paper_dir.join("Grain.BMP"), b"stub").unwrap();
    std::fs::write(tmp.join("outside.bmp"), b"stub").unwrap();

    let resolved_ext =
        resolve_sai2_asset_relative_path(&brush_dir, "grain.bmp", &["papertex", "papertex"])
            .unwrap();
    assert!(resolved_ext
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .eq_ignore_ascii_case("Grain.BMP"));
    let resolved_no_ext =
        resolve_sai2_asset_relative_path(&brush_dir, "GRAIN", &["papertex"]).unwrap();
    assert_eq!(resolved_ext, resolved_no_ext);
    assert!(
        resolve_sai2_asset_relative_path(&brush_dir, "../outside.bmp", &["papertex"]).is_none()
    );
    let _ = std::fs::remove_dir_all(&tmp);

    // 3. INI with `type = binary` + `aa_off = 0` resolves as non-binary Pen.
    let parsed =
        parse_sai2_brush_ini("type = binary\naa_off = 0\nsize = 6\n", "SoftBinary", None).unwrap();
    assert!(!parsed.preset.binary_mode);
    assert_eq!(parsed.preset.tool_hint.as_deref(), Some("pen"));
}

#[test]
fn m12_05_codex_round18_pressure_curve_gamma_roundtrip() {
    use saier_brush::{export_brush_package_with_assets, parse_brush_package_json};

    let blur = BrushPreset::default_sai2_blur(14.0);
    let mut custom = BrushPreset::default_pen(10.0);
    custom.id = "custom-gamma-pen".to_owned();
    custom.name = "Calibrated Pen".to_owned();
    custom.pressure_size.min = 0.25;
    custom.pressure_size.max = 1.25;
    custom.pressure_size.gamma = 1.85;
    custom.pressure_opacity.min = 0.15;
    custom.pressure_opacity.max = 0.95;
    custom.pressure_opacity.gamma = 0.65;

    let json = export_brush_package_with_assets("GammaPack", &[blur, custom], &[], &[]).unwrap();
    assert!(json.contains("\"sizeCurve\""));
    assert!(json.contains("\"opacityCurve\""));

    let decoded = parse_brush_package_json(&json).unwrap();
    assert_eq!(decoded.presets.len(), 2);
    let reparsed_blur = &decoded.presets[0];
    assert!(
        (reparsed_blur.pressure_opacity.gamma - 1.15).abs() < 1e-4,
        "SAI2 Blur opacity gamma must survive .saierbrush export/import"
    );
    let reparsed_custom = &decoded.presets[1];
    assert!((reparsed_custom.pressure_size.gamma - 1.85).abs() < 1e-4);
    assert!((reparsed_custom.pressure_size.min - 0.25).abs() < 1e-4);
    assert!((reparsed_custom.pressure_size.max - 1.25).abs() < 1e-4);
    assert!((reparsed_custom.pressure_opacity.gamma - 0.65).abs() < 1e-4);
    assert!((reparsed_custom.pressure_opacity.min - 0.15).abs() < 1e-4);
    assert!((reparsed_custom.pressure_opacity.max - 0.95).abs() < 1e-4);
}

#[test]
fn m12_05_codex_round19_scurve_package_roundtrip_and_evaluation() {
    use saier_brush::{export_brush_package_with_assets, parse_brush_package_json};

    let json = r#"{
        "format": "saier.brush-package.v1",
        "version": 1,
        "packageId": "scurve-pack",
        "name": "S-Curve Pack",
        "license": "CC0-1.0",
        "presets": [{
            "id": "scurve-pen",
            "name": "S-Curve Pen",
            "engine": "simple",
            "tipId": "round-hard",
            "size": 16,
            "opacity": 1.0,
            "spacing": 0.12,
            "hardness": 0.9,
            "minSizeRatio": 0.0,
            "maxSizeRatio": 1.0,
            "minOpacity": 0.0,
            "maxOpacity": 1.0,
            "sizeCurve": "s-curve",
            "opacityCurve": "ease-in-out"
        }]
    }"#;

    let decoded = parse_brush_package_json(json).unwrap();
    let p = &decoded.presets[0];
    assert!(p.pressure_size.s_curve, "expected size s_curve == true");
    assert!(
        p.pressure_opacity.s_curve,
        "expected opacity s_curve == true"
    );
    assert!((p.pressure_size.evaluate(0.25) - 0.125).abs() < 1e-4);
    assert!((p.pressure_size.evaluate(0.5) - 0.5).abs() < 1e-4);
    assert!((p.pressure_size.evaluate(0.75) - 0.875).abs() < 1e-4);
    assert!((p.pressure_opacity.evaluate(0.25) - 0.125).abs() < 1e-4);

    let reexported =
        export_brush_package_with_assets("SCurve", std::slice::from_ref(p), &[], &[]).unwrap();
    assert!(
        reexported.contains("\"sizeCurve\":\"s-curve\"")
            || reexported.contains("\"sizeCurve\": \"s-curve\""),
        "reexported .saierbrush must keep s-curve: {reexported}"
    );
    let reparsed = parse_brush_package_json(&reexported).unwrap();
    assert_eq!(reparsed.presets[0].pressure_size, p.pressure_size);
    assert_eq!(reparsed.presets[0].pressure_opacity, p.pressure_opacity);

    // Also round-trip s_curve + non-unit gamma cleanly.
    let mut shaped = p.clone();
    shaped.pressure_size.gamma = 1.6;
    shaped.pressure_size.min = 0.2;
    shaped.pressure_size.max = 0.9;
    let shaped_json =
        export_brush_package_with_assets("ShapedSCurve", &[shaped.clone()], &[], &[]).unwrap();
    let reparsed_shaped = parse_brush_package_json(&shaped_json).unwrap();
    assert!(reparsed_shaped.presets[0].pressure_size.s_curve);
    assert!((reparsed_shaped.presets[0].pressure_size.gamma - 1.6).abs() < 1e-4);
    assert!((reparsed_shaped.presets[0].pressure_size.min - 0.2).abs() < 1e-4);
    assert!((reparsed_shaped.presets[0].pressure_size.max - 0.9).abs() < 1e-4);
}

#[test]
fn m12_05_codex_round20_peaked_point_curves_and_non_cc0_import_license() {
    use saier_brush::{
        export_brush_package_with_assets, parse_abr_bytes, parse_brush_package_json,
        parse_sai2_brush_ini, AbrExtractOptions,
    };

    // 1. Non-monotonic peaked Points curve [0 -> 1 -> 0] preserves mid-pressure peak (never collapses to 0).
    let json = r#"{
        "format": "saier.brush-package.v1",
        "version": 1,
        "packageId": "peaked-curve",
        "name": "Peaked Curve",
        "presets": [{
            "id": "tent-brush",
            "name": "Tent Opacity",
            "engine": "simple",
            "tipId": "round-hard",
            "size": 16,
            "opacity": 1.0,
            "spacing": 0.12,
            "hardness": 0.9,
            "opacityCurve": [
                { "x": 0.0, "y": 0.0 },
                { "x": 0.5, "y": 1.0 },
                { "x": 1.0, "y": 0.0 }
            ]
        }]
    }"#;
    let decoded = parse_brush_package_json(json).unwrap();
    assert_eq!(decoded.package.license, "custom");
    let tent = &decoded.presets[0];
    assert_eq!(tent.license.as_deref(), Some("custom"));
    assert!((tent.pressure_opacity.evaluate(0.0) - 0.0).abs() < 1e-4);
    assert!((tent.pressure_opacity.evaluate(0.25) - 0.5).abs() < 1e-4);
    assert!((tent.pressure_opacity.evaluate(0.5) - 1.0).abs() < 1e-4);
    assert!((tent.pressure_opacity.evaluate(0.75) - 0.5).abs() < 1e-4);
    assert!((tent.pressure_opacity.evaluate(1.0) - 0.0).abs() < 1e-4);

    let reexported =
        export_brush_package_with_assets("TentPack", std::slice::from_ref(tent), &[], &[]).unwrap();
    let reparsed = parse_brush_package_json(&reexported).unwrap();
    assert_eq!(reparsed.presets[0].pressure_opacity, tent.pressure_opacity);
    assert!((reparsed.presets[0].pressure_opacity.evaluate(0.5) - 1.0).abs() < 1e-4);

    // 2. Imported ABR and SAI2 INI brushes export as "custom" license rather than claiming CC0-1.0.
    let mut v1_abr = Vec::new();
    v1_abr.extend_from_slice(&1u16.to_be_bytes());
    v1_abr.extend_from_slice(&1u16.to_be_bytes());
    v1_abr.extend_from_slice(&2u16.to_be_bytes());
    let mut body = vec![0u8; 10];
    body.extend_from_slice(&0i32.to_be_bytes());
    body.extend_from_slice(&0i32.to_be_bytes());
    body.extend_from_slice(&2i32.to_be_bytes());
    body.extend_from_slice(&2i32.to_be_bytes());
    body.extend_from_slice(&8i16.to_be_bytes());
    body.push(0);
    body.extend_from_slice(&[255, 128, 128, 255]);
    v1_abr.extend_from_slice(&(body.len() as u32).to_be_bytes());
    v1_abr.extend_from_slice(&body);

    let abr_res = parse_abr_bytes(&v1_abr, &AbrExtractOptions::default()).unwrap();
    assert_eq!(abr_res.presets[0].license.as_deref(), Some("custom"));
    let abr_pkg_json =
        export_brush_package_with_assets("ImportedABR", &abr_res.presets, &[&abr_res.tips[0]], &[])
            .unwrap();
    let abr_pkg = parse_brush_package_json(&abr_pkg_json).unwrap();
    assert_eq!(abr_pkg.package.license, "custom");

    let sai2_ini = parse_sai2_brush_ini("type = pen\nsize = 12\n", "MySai2Pen", None).unwrap();
    assert_eq!(sai2_ini.preset.license.as_deref(), Some("custom"));

    // Explicit author license is still preserved verbatim.
    let mut cc_by = BrushPreset::default_pen(10.0);
    cc_by.license = Some("CC-BY-4.0".to_owned());
    let cc_by_json = export_brush_package_with_assets("Attributed", &[cc_by], &[], &[]).unwrap();
    let cc_by_pkg = parse_brush_package_json(&cc_by_json).unwrap();
    assert_eq!(cc_by_pkg.package.license, "CC-BY-4.0");
}

#[test]
fn m12_05_codex_round21_binary_vector_assets_curves_engine_and_mixed_license() {
    use saier_brush::{
        export_brush_package_with_assets, parse_brush_package_json,
        rasterize_vector_strokes_to_tiles, BrushPackageError, MAX_BRUSH_ASSETS_PER_KIND,
    };
    use saier_scene::{
        TileCoord, VectorPoint, VectorStroke, VectorStrokeStyle, VectorStrokeTexture,
        VectorStrokeTip,
    };
    use std::sync::Arc;

    // 1. Binary vector strokes keep custom bitmap tip shapes & custom paper textures with strictly binary alpha.
    let mut ring_tip = vec![255u8; 8 * 8];
    for y in 2..6 {
        for x in 2..6 {
            ring_tip[y * 8 + x] = 0;
        }
    }
    let center_dot = vec![VectorPoint {
        x: 32.0,
        y: 32.0,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        corner: false,
        ..Default::default()
    }];
    let mut tip_stroke = VectorStroke {
        id: 1,
        brush_preset_id: "binary_pen".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width: 16.0,
        opacity: Some(1.0),
        points: Arc::new(center_dot),
        style: Some(VectorStrokeStyle {
            stamp_v2: true,
            tip: Some(VectorStrokeTip::Bitmap {
                width: 8,
                height: 8,
                alpha: Arc::new(ring_tip),
            }),
            ..Default::default()
        }),
    };
    let tip_tiles = rasterize_vector_strokes_to_tiles(&[tip_stroke.clone()], false);
    let tile = tip_tiles.get(&TileCoord { x: 0, y: 0 }).unwrap();
    let px_at = |x: usize, y: usize| tile.as_pixels()[y * 256 + x][3];
    assert_eq!(
        px_at(32, 32),
        0,
        "hollow-center bitmap tip must keep center unfilled even in binary mode"
    );
    let mut opaque_count = 0usize;
    for &px in tile.as_pixels() {
        assert!(px[3] == 0 || px[3] == u16::MAX);
        if px[3] == u16::MAX {
            opaque_count += 1;
        }
    }
    assert!(opaque_count > 0);

    // Check binary vector texture modulation against plain binary_pen.
    tip_stroke.style = Some(VectorStrokeStyle {
        stamp_v2: true,
        texture_strength: Some(1.0),
        texture_scale: Some(1.0),
        custom_texture: Some(VectorStrokeTexture {
            width: 2,
            height: 2,
            alpha: Arc::new(vec![255, 0, 0, 255]),
        }),
        ..Default::default()
    });
    let mut plain_stroke = tip_stroke.clone();
    plain_stroke.style = Some(VectorStrokeStyle {
        stamp_v2: true,
        ..Default::default()
    });
    let tex_tiles = rasterize_vector_strokes_to_tiles(&[tip_stroke], false);
    let plain_tiles = rasterize_vector_strokes_to_tiles(&[plain_stroke], false);
    let tex_tile = tex_tiles.get(&TileCoord { x: 0, y: 0 }).unwrap();
    for &px in tex_tile.as_pixels() {
        assert!(px[3] == 0 || px[3] == u16::MAX);
    }
    assert_ne!(
        tex_tile.as_pixels(),
        plain_tiles
            .get(&TileCoord { x: 0, y: 0 })
            .unwrap()
            .as_pixels(),
        "binary vector stroke must apply custom_texture modulation"
    );

    // 2. Explicit sizeCurve/opacityCurve are never overridden by shared pressureCurve points,
    // and omitted minimum bounds clamp to curve ceiling.
    let pkg_json = r#"{
        "format": "saier.brush-package.v1",
        "version": 1,
        "packageId": "curves-and-roles",
        "name": "Curves & Roles",
        "presets": [
            {
                "id": "explicit-linear",
                "name": "Explicit Linear",
                "engine": "airbrush",
                "tipId": "round-hard",
                "size": 12,
                "opacity": 1.0,
                "spacing": 0.2,
                "hardness": 0.8,
                "pressureCurve": [
                    { "x": 0.0, "y": 0.0 },
                    { "x": 0.5, "y": 1.0 },
                    { "x": 1.0, "y": 0.2 }
                ],
                "sizeCurve": "linear",
                "opacityCurve": { "kind": "gamma", "gamma": 2.0, "max": 0.3 }
            },
            {
                "id": "legacy-smudge",
                "name": "Legacy Smudge",
                "engine": "smudge",
                "tipId": "round-soft",
                "size": 18,
                "opacity": 0.8,
                "spacing": 0.15,
                "hardness": 0.5,
                "colorAmount": 0.0
            },
            {
                "id": "legacy-wc",
                "name": "Legacy WC",
                "engine": "smudge",
                "tipId": "round-soft",
                "size": 18,
                "opacity": 0.8,
                "spacing": 0.15,
                "hardness": 0.5,
                "colorAmount": 0.4,
                "wetEdge": 0.7
            },
            {
                "id": "legacy-cal",
                "name": "Legacy Cal",
                "engine": "calligraphy",
                "tipId": "round-hard",
                "size": 14,
                "opacity": 1.0,
                "spacing": 0.15,
                "hardness": 0.6
            }
        ]
    }"#;
    let parsed = parse_brush_package_json(pkg_json).unwrap();
    let linear = &parsed.presets[0];
    assert!(linear.pressure_size.points.is_none());
    assert!((linear.pressure_size.gamma - 1.0).abs() < 1e-4);
    assert!(linear.pressure_opacity.points.is_none());
    assert!(linear.pressure_opacity.min <= 0.3 + 1e-6);
    assert!((linear.pressure_opacity.max - 0.3).abs() < 1e-4);
    assert_eq!(linear.tool_hint.as_deref(), Some("airbrush"));
    assert_eq!(parsed.presets[1].tool_hint.as_deref(), Some("smudge"));
    assert_eq!(parsed.presets[2].tool_hint.as_deref(), Some("watercolor"));
    assert_eq!(parsed.presets[3].tool_hint.as_deref(), Some("calligraphy"));

    let role_export = export_brush_package_with_assets("Roles", &parsed.presets, &[], &[]).unwrap();
    let role_val: serde_json::Value = serde_json::from_str(&role_export).unwrap();
    assert_eq!(role_val["presets"][0]["engine"].as_str(), Some("airbrush"));
    assert_eq!(
        role_val["presets"][3]["engine"].as_str(),
        Some("calligraphy")
    );

    // 3. Mixed-license exports keep package license neutral "custom" and do not propagate CC0.
    let mut cc0 = BrushPreset::default_pen(10.0);
    cc0.id = "cc0-brush".to_owned();
    cc0.license = Some("CC0-1.0".to_owned());
    let mut unlicensed = BrushPreset::default_pen(10.0);
    unlicensed.id = "unlicensed-brush".to_owned();
    unlicensed.license = None;
    let mixed_json =
        export_brush_package_with_assets("MixedPack", &[cc0, unlicensed], &[], &[]).unwrap();
    let reparsed_mixed = parse_brush_package_json(&mixed_json).unwrap();
    assert_eq!(reparsed_mixed.package.license, "custom");
    assert_eq!(
        reparsed_mixed.presets[0].license.as_deref(),
        Some("CC0-1.0")
    );
    assert_eq!(reparsed_mixed.presets[1].license.as_deref(), Some("custom"));

    // 4. Import enforces MAX_BRUSH_ASSETS_PER_KIND on assets.tips.
    let too_many_tips: Vec<serde_json::Value> = (0..=MAX_BRUSH_ASSETS_PER_KIND)
        .map(|i| {
            serde_json::json!({
                "id": format!("t-{i}"),
                "name": format!("T {i}"),
                "kind": "tip",
                "width": 1,
                "height": 1,
                "sha256": "0",
                "encoding": "raw-gray8-base64",
                "data": "/w=="
            })
        })
        .collect();
    let over_assets = serde_json::json!({
        "format": "saier.brush-package.v1",
        "version": 1,
        "packageId": "over-assets",
        "name": "Over Assets",
        "license": "custom",
        "presets": [{
            "id": "p",
            "name": "P",
            "engine": "simple",
            "tipId": "round-hard",
            "size": 10,
            "opacity": 1.0,
            "spacing": 0.2,
            "hardness": 0.9
        }],
        "assets": { "tips": too_many_tips }
    });
    assert!(matches!(
        parse_brush_package_json(&over_assets.to_string()),
        Err(BrushPackageError::PackageLimitExceeded(_))
    ));
}

#[test]
fn m12_05_codex_round22_ease_in_out_web_parity_and_smudge_defaults() {
    use saier_brush::{export_brush_package_with_assets, parse_brush_package_json};

    // 1. Named easing presets match @saier/core (`ease-in` == p^2, `ease-out` == 1 - (1 - p)^2,
    // while `soft` == p^0.65 and `firm` == p^1.6 remain distinct).
    let json = r#"{
        "format": "saier.brush-package.v1",
        "version": 1,
        "packageId": "easing-parity",
        "name": "Easing Parity",
        "presets": [
            {
                "id": "p-ease-in",
                "name": "Ease In",
                "engine": "simple",
                "tipId": "round-hard",
                "size": 10,
                "opacity": 1.0,
                "spacing": 0.2,
                "hardness": 0.9,
                "minSizeRatio": 0.0,
                "maxSizeRatio": 1.0,
                "sizeCurve": "ease-in",
                "opacityCurve": "ease-out",
                "minOpacity": 0.0,
                "maxOpacity": 1.0
            },
            {
                "id": "p-soft-firm",
                "name": "Soft Firm",
                "engine": "simple",
                "tipId": "round-hard",
                "size": 10,
                "opacity": 1.0,
                "spacing": 0.2,
                "hardness": 0.9,
                "minSizeRatio": 0.0,
                "maxSizeRatio": 1.0,
                "sizeCurve": "soft",
                "opacityCurve": "firm",
                "minOpacity": 0.0,
                "maxOpacity": 1.0
            },
            {
                "id": "p-ease-out-gamma",
                "name": "Ease Out Gamma",
                "engine": "simple",
                "tipId": "round-hard",
                "size": 10,
                "opacity": 1.0,
                "spacing": 0.2,
                "hardness": 0.9,
                "sizeCurve": { "kind": "ease-out", "gamma": 2.0, "min": 0.0, "max": 1.0 }
            },
            {
                "id": "p-smudge-default",
                "name": "Smudge Default",
                "engine": "smudge",
                "tipId": "round-soft",
                "size": 16,
                "opacity": 0.8,
                "spacing": 0.2,
                "hardness": 0.5,
                "colorAmount": 0.0
            }
        ]
    }"#;
    let parsed = parse_brush_package_json(json).unwrap();
    let ease_p = &parsed.presets[0];
    assert!((ease_p.pressure_size.evaluate(0.5) - 0.25).abs() < 1e-4);
    assert!((ease_p.pressure_opacity.evaluate(0.5) - 0.75).abs() < 1e-4);
    assert!((ease_p.pressure_opacity.evaluate(0.25) - 0.4375).abs() < 1e-4);

    let sf_p = &parsed.presets[1];
    assert!((sf_p.pressure_size.evaluate(0.5) - 0.5_f32.powf(0.65)).abs() < 1e-4);
    assert!((sf_p.pressure_opacity.evaluate(0.5) - 0.5_f32.powf(1.6)).abs() < 1e-4);

    let eg_p = &parsed.presets[2];
    assert!(eg_p.pressure_size.ease_out);
    assert!((eg_p.pressure_size.evaluate(0.5) - 0.75_f32.powf(2.0)).abs() < 1e-4);

    let reexported = export_brush_package_with_assets(
        "EaseOutExport",
        &[ease_p.clone(), eg_p.clone()],
        &[],
        &[],
    )
    .unwrap();
    let val: serde_json::Value = serde_json::from_str(&reexported).unwrap();
    assert_eq!(val["presets"][0]["opacityCurve"].as_str(), Some("ease-out"));
    assert_eq!(
        val["presets"][1]["sizeCurve"]["kind"].as_str(),
        Some("ease-out")
    );
    let reparsed = parse_brush_package_json(&reexported).unwrap();
    assert_eq!(
        reparsed.presets[0].pressure_opacity,
        ease_p.pressure_opacity
    );
    assert_eq!(reparsed.presets[1].pressure_size, eg_p.pressure_size);

    // 2. Legacy Web smudge preset omitting `blending`/`smudge` defaults blending to 1.0.
    assert!((parsed.presets[3].blending - 1.0).abs() < 1e-4);
}

#[test]
fn m12_05_codex_round25_smudge_zero_blending_survives_package_roundtrip() {
    let mut preset = BrushPreset::default_sai2_smudge(14.0);
    preset.id = "zero-blend-smudge".to_owned();
    preset.name = "Zero Blend Smudge".to_owned();
    preset.tool_hint = Some("smudge".to_owned());
    preset.blending = 0.0;
    preset.pressure_blending = 0.0;

    let exported = saier_brush::export_brush_package_with_assets(
        "ZeroBlendPack",
        std::slice::from_ref(&preset),
        &[],
        &[],
    )
    .unwrap();
    let val: serde_json::Value = serde_json::from_str(&exported).unwrap();
    assert_eq!(val["presets"][0]["engine"].as_str(), Some("smudge"));
    assert_eq!(val["presets"][0]["blending"].as_f64(), Some(0.0));

    let reparsed = saier_brush::parse_brush_package_json(&exported).unwrap();
    assert_eq!(reparsed.presets[0].tool_hint.as_deref(), Some("smudge"));
    assert!(
        reparsed.presets[0].blending.abs() < 1e-6,
        "explicit zero blending must survive export/import roundtrip without reverting to 1.0, got {}",
        reparsed.presets[0].blending
    );
}

#[test]
fn m12_05_codex_round29_abr_warns_on_truncated_samples() {
    use saier_brush::{parse_abr_bytes, AbrExtractOptions};

    let mut valid_v6_entry = vec![0u8; 47];
    for v in [0i32, 0, 4, 4] {
        valid_v6_entry.extend_from_slice(&v.to_be_bytes());
    }
    valid_v6_entry.extend_from_slice(&8i16.to_be_bytes());
    valid_v6_entry.push(0); // uncompressed
    valid_v6_entry.extend_from_slice(&[220u8; 16]);

    let wrap_v6_samp = |samp_section: Vec<u8>, declared_len: Option<u32>| {
        let mut abr = Vec::new();
        abr.extend_from_slice(&6u16.to_be_bytes());
        abr.extend_from_slice(&2u16.to_be_bytes());
        abr.extend_from_slice(b"8BIMsamp");
        abr.extend_from_slice(
            &declared_len
                .unwrap_or(samp_section.len() as u32)
                .to_be_bytes(),
        );
        abr.extend_from_slice(&samp_section);
        abr
    };

    // (a) Modern v6 valid sample #1 followed by truncated sample #2.
    let mut samp_trunc = Vec::new();
    samp_trunc.extend_from_slice(&(valid_v6_entry.len() as u32).to_be_bytes());
    samp_trunc.extend_from_slice(&valid_v6_entry);
    while samp_trunc.len() % 4 != 0 {
        samp_trunc.push(0);
    }
    samp_trunc.extend_from_slice(&128u32.to_be_bytes());
    samp_trunc.extend_from_slice(&[1u8; 10]);
    let res_trunc = parse_abr_bytes(
        &wrap_v6_samp(samp_trunc, None),
        &AbrExtractOptions::default(),
    )
    .expect("valid sample #1 still decodes");
    assert_eq!(res_trunc.tips.len(), 1);
    assert!(
        res_trunc
            .warnings
            .iter()
            .any(|w| w.contains("truncated sample #2")),
        "expected truncated sample warning, got {:?}",
        res_trunc.warnings
    );

    // (b) Modern v6 valid sample #1 followed by zero-size sample #2.
    let mut samp_zero = Vec::new();
    samp_zero.extend_from_slice(&(valid_v6_entry.len() as u32).to_be_bytes());
    samp_zero.extend_from_slice(&valid_v6_entry);
    while samp_zero.len() % 4 != 0 {
        samp_zero.push(0);
    }
    samp_zero.extend_from_slice(&0u32.to_be_bytes());
    let res_zero = parse_abr_bytes(
        &wrap_v6_samp(samp_zero, None),
        &AbrExtractOptions::default(),
    )
    .expect("valid sample #1 still decodes");
    assert_eq!(res_zero.tips.len(), 1);
    assert!(
        res_zero
            .warnings
            .iter()
            .any(|w| w.contains("empty sample size")),
        "expected zero-size sample warning, got {:?}",
        res_zero.warnings
    );

    // (c) Modern v6 section header declares more bytes than file provides with cut-off length prefix.
    let mut samp_sec_trunc = Vec::new();
    samp_sec_trunc.extend_from_slice(&(valid_v6_entry.len() as u32).to_be_bytes());
    samp_sec_trunc.extend_from_slice(&valid_v6_entry);
    while samp_sec_trunc.len() % 4 != 0 {
        samp_sec_trunc.push(0);
    }
    samp_sec_trunc.extend_from_slice(&[0u8, 128]);
    let res_sec_trunc = parse_abr_bytes(
        &wrap_v6_samp(
            samp_sec_trunc.clone(),
            Some((samp_sec_trunc.len() + 64) as u32),
        ),
        &AbrExtractOptions::default(),
    )
    .expect("valid sample #1 still decodes");
    assert_eq!(res_sec_trunc.tips.len(), 1);
    assert!(
        res_sec_trunc
            .warnings
            .iter()
            .any(|w| w.contains("truncated 8BIMsamp section")),
        "expected truncated section warning, got {:?}",
        res_sec_trunc.warnings
    );

    // (d) Legacy v1 valid brush #1 followed by truncated brush #2.
    let mut abr_v1 = Vec::new();
    abr_v1.extend_from_slice(&1u16.to_be_bytes());
    abr_v1.extend_from_slice(&2u16.to_be_bytes());
    let mut body1 = vec![0u8; 10];
    for v in [0i32, 0, 4, 4] {
        body1.extend_from_slice(&v.to_be_bytes());
    }
    body1.extend_from_slice(&8i16.to_be_bytes());
    body1.push(0);
    body1.extend_from_slice(&[200u8; 16]);
    abr_v1.extend_from_slice(&2u16.to_be_bytes());
    abr_v1.extend_from_slice(&(body1.len() as u32).to_be_bytes());
    abr_v1.extend_from_slice(&body1);
    abr_v1.extend_from_slice(&2u16.to_be_bytes());
    abr_v1.extend_from_slice(&100u32.to_be_bytes());
    abr_v1.extend_from_slice(&[0u8; 8]);
    let res_v1 = parse_abr_bytes(&abr_v1, &AbrExtractOptions::default())
        .expect("legacy v1 brush #1 still decodes");
    assert_eq!(res_v1.tips.len(), 1);
    assert!(
        res_v1
            .warnings
            .iter()
            .any(|w| w.contains("truncated entry #2")),
        "expected legacy v1 truncation warning, got {:?}",
        res_v1.warnings
    );
}

#[test]
fn m12_05_codex_round32_vector_eraser_preserves_untouched_catmull_rom_geometry() {
    use saier_brush::{
        erase_vector_strokes_along_segment, evaluate_vector_stroke_samples, join_vector_strokes,
        transform_vector_stroke, VectorEraseMode,
    };
    use saier_scene::{VectorPoint, VectorStroke};
    use std::sync::Arc;

    let pt = |x: f32, y: f32| VectorPoint {
        x,
        y,
        pressure: 1.0,
        ..Default::default()
    };
    let mk = |id: u64, pts: Vec<VectorPoint>| VectorStroke {
        id,
        brush_preset_id: "pen".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width: 2.0,
        opacity: None,
        style: None,
        points: Arc::new(pts),
    };

    // 1. Wide 90-degree smooth bend where cutting span 2 `(200,0)->(200,200)` used to pull the
    // untouched span 1 `(100,0)->(200,0)` midpoint off the curve by ~9+ px.
    let bend = mk(
        1,
        vec![
            pt(0.0, 0.0),
            pt(100.0, 0.0),
            pt(200.0, 0.0),
            pt(200.0, 200.0),
        ],
    );
    let orig_samples = evaluate_vector_stroke_samples(&bend.points, 6);
    let mut next_id = 100;
    let erased = erase_vector_strokes_along_segment(
        &[bend],
        [180.0, 140.0],
        [220.0, 140.0],
        6.0,
        VectorEraseMode::Segment,
        &mut next_id,
    );
    assert_eq!(erased.len(), 2);
    assert!(!erased[0].points[0].corner);
    assert!(!erased[0].points[1].corner);
    assert!(!erased[0].points[2].corner);
    let left_eval = evaluate_vector_stroke_samples(&erased[0].points, 6);
    for (idx, orig_s) in orig_samples.iter().enumerate() {
        if orig_s.x <= 200.0 && orig_s.y <= 0.0 + 1e-3 && idx <= 12 {
            let min_d = left_eval
                .iter()
                .map(|p| (p.x - orig_s.x).hypot(p.y - orig_s.y))
                .fold(f32::INFINITY, f32::min);
            assert!(
                min_d < 1e-3,
                "untouched left bend sample {idx} ({}, {}) moved by {min_d}px",
                orig_s.x,
                orig_s.y
            );
        }
    }

    // 2. Cutting right next to `(200, 0)` (in sub_idx == 0) still keeps span 1 exact AND makes
    // sure transform & join preserve virtual control offsets cleanly.
    let bend2 = mk(
        2,
        vec![
            pt(0.0, 0.0),
            pt(100.0, 0.0),
            pt(200.0, 0.0),
            pt(200.0, 200.0),
        ],
    );
    let cut_near_anchor = erase_vector_strokes_along_segment(
        &[bend2],
        [180.0, 12.0],
        [220.0, 12.0],
        6.0,
        VectorEraseMode::Segment,
        &mut next_id,
    );
    assert!(!cut_near_anchor.is_empty());
    let cut_near_eval = evaluate_vector_stroke_samples(&cut_near_anchor[0].points, 6);
    for (idx, orig_s) in orig_samples.iter().take(13).enumerate() {
        let min_d = cut_near_eval
            .iter()
            .map(|p| (p.x - orig_s.x).hypot(p.y - orig_s.y))
            .fold(f32::INFINITY, f32::min);
        assert!(
            min_d < 1e-3,
            "near-anchor cut bent untouched left span at sample {idx}: {min_d}px"
        );
    }

    // 3. Symmetric right-side untouched span when cutting span 0 `(0, 200) -> (0, 0)` on a 90-degree bend.
    let rev_bend = mk(
        3,
        vec![pt(0.0, 200.0), pt(0.0, 0.0), pt(100.0, 0.0), pt(200.0, 0.0)],
    );
    let rev_orig = evaluate_vector_stroke_samples(&rev_bend.points, 6);
    let rev_erased = erase_vector_strokes_along_segment(
        &[rev_bend],
        [-20.0, 140.0],
        [20.0, 140.0],
        6.0,
        VectorEraseMode::Segment,
        &mut next_id,
    );
    assert_eq!(rev_erased.len(), 2);
    let rev_right_eval = evaluate_vector_stroke_samples(&rev_erased[1].points, 6);
    for (idx, orig_s) in rev_orig.iter().enumerate().skip(6) {
        let min_d = rev_right_eval
            .iter()
            .map(|p| (p.x - orig_s.x).hypot(p.y - orig_s.y))
            .fold(f32::INFINITY, f32::min);
        assert!(
            min_d < 1e-3,
            "untouched right bend sample {idx} ({}, {}) moved by {min_d}px",
            orig_s.x,
            orig_s.y
        );
    }

    // 4. Cutting both outer spans on `[0,200]->[100,0]->[200,0]->[300,200]` keeps middle span
    // `(100,0)->(200,0)` bit-accurate; and a 2-point curved slice `[P1(out), P2(in)]` preserves
    // full Catmull-Rom curvature.
    let four = mk(
        4,
        vec![
            pt(0.0, 200.0),
            pt(100.0, 0.0),
            pt(200.0, 0.0),
            pt(300.0, 200.0),
        ],
    );
    let four_orig = evaluate_vector_stroke_samples(&four.points, 6);
    let left_wiped = erase_vector_strokes_along_segment(
        std::slice::from_ref(&four),
        [-20.0, 140.0],
        [40.0, 140.0],
        70.0,
        VectorEraseMode::Segment,
        &mut next_id,
    );
    let both_wiped = erase_vector_strokes_along_segment(
        &left_wiped,
        [260.0, 140.0],
        [320.0, 140.0],
        70.0,
        VectorEraseMode::Segment,
        &mut next_id,
    );
    let middle_piece = both_wiped
        .iter()
        .find(|s| {
            s.points
                .iter()
                .any(|p| (p.x - 100.0).abs() < 1e-3 && p.y.abs() < 1e-3)
                && s.points
                    .iter()
                    .any(|p| (p.x - 200.0).abs() < 1e-3 && p.y.abs() < 1e-3)
        })
        .expect("middle surviving curved piece exists");
    let mid_eval = evaluate_vector_stroke_samples(&middle_piece.points, 6);
    for orig_s in &four_orig {
        if orig_s.x >= 100.0 - 1e-3 && orig_s.x <= 200.0 + 1e-3 {
            let min_d = mid_eval
                .iter()
                .map(|p| (p.x - orig_s.x).hypot(p.y - orig_s.y))
                .fold(f32::INFINITY, f32::min);
            assert!(
                min_d < 1e-3,
                "middle span sample ({}, {}) lost Catmull-Rom curvature: min_d={min_d}",
                orig_s.x,
                orig_s.y
            );
        }
    }

    let two_pt_curved = mk(
        40,
        vec![
            VectorPoint {
                out_ctrl_offset: Some([-100.0, 200.0]),
                ..pt(100.0, 0.0)
            },
            VectorPoint {
                in_ctrl_offset: Some([100.0, 200.0]),
                ..pt(200.0, 0.0)
            },
        ],
    );
    let two_pt_eval = evaluate_vector_stroke_samples(&two_pt_curved.points, 6);
    for orig_s in &four_orig {
        if orig_s.x >= 100.0 - 1e-3 && orig_s.x <= 200.0 + 1e-3 {
            let min_d = two_pt_eval
                .iter()
                .map(|p| (p.x - orig_s.x).hypot(p.y - orig_s.y))
                .fold(f32::INFINITY, f32::min);
            assert!(
                min_d < 1e-3,
                "2-point curved piece lost Catmull-Rom curvature at ({}, {}): {min_d}",
                orig_s.x,
                orig_s.y
            );
        }
    }

    // 5. Transform & reverse-join preserve transformed Catmull-Rom control offsets.
    let origin = [150.0, 50.0];
    let xformed = transform_vector_stroke(middle_piece, origin, 25.0, -10.0, 1.5, 0.75, 0.4);
    let xformed_orig = transform_vector_stroke(&four, origin, 25.0, -10.0, 1.5, 0.75, 0.4);
    let xformed_mid_eval = evaluate_vector_stroke_samples(&xformed.points, 6);
    let xformed_orig_eval = evaluate_vector_stroke_samples(&xformed_orig.points, 6);
    for orig_s in xformed_orig_eval.iter().skip(6).take(7) {
        let min_d = xformed_mid_eval
            .iter()
            .map(|p| (p.x - orig_s.x).hypot(p.y - orig_s.y))
            .fold(f32::INFINITY, f32::min);
        assert!(
            min_d < 1e-3,
            "transformed middle curve drifted by {min_d}px"
        );
    }

    let joined_rev = join_vector_strokes(
        &erased[0],
        false,
        &mk(99, vec![pt(0.0, 0.0), pt(-80.0, 40.0)]),
        false,
    );
    assert!(joined_rev.points.iter().all(|p| {
        p.in_ctrl_offset
            .is_none_or(|o| o[0].is_finite() && o[1].is_finite())
            && p.out_ctrl_offset
                .is_none_or(|o| o[0].is_finite() && o[1].is_finite())
    }));
}

#[test]
fn m12_05_codex_round32_export_wet_brush_preserves_explicit_zero_dilution_and_persistence() {
    use saier_brush::{export_brush_package_with_assets, parse_brush_package_json, BrushPreset};

    let mut dry_wet = BrushPreset::default_watercolor(12.0);
    dry_wet.id = "zero-wet-wc".to_owned();
    dry_wet.name = "Zero Wet WC".to_owned();
    dry_wet.blending = 0.5;
    dry_wet.color_amount = 0.5;
    dry_wet.dilution = 0.0;
    dry_wet.persistence = 0.0;

    let mut pressure_only = BrushPreset::default_pen(10.0);
    pressure_only.id = "zero-pblend-smudge".to_owned();
    pressure_only.name = "Pressure Smudge Only".to_owned();
    pressure_only.blending = 0.0;
    pressure_only.smudge = 0.0;
    pressure_only.pressure_blending = 0.7;
    pressure_only.dilution = 0.0;
    pressure_only.persistence = 0.0;

    let blur = BrushPreset::default_sai2_blur(14.0);

    let json = export_brush_package_with_assets(
        "ExplicitZeroWetPack",
        &[dry_wet, pressure_only, blur],
        &[],
        &[],
    )
    .expect("export succeeds");
    let raw: serde_json::Value = serde_json::from_str(&json).expect("valid json");
    let presets_json = raw["presets"].as_array().expect("presets array");

    assert_eq!(presets_json[0]["engine"].as_str(), Some("smudge"));
    assert_eq!(presets_json[0]["dilution"].as_f64(), Some(0.0));
    assert_eq!(presets_json[0]["persistence"].as_f64(), Some(0.0));

    assert_eq!(presets_json[1]["engine"].as_str(), Some("smudge"));
    assert_eq!(presets_json[1]["dilution"].as_f64(), Some(0.0));
    assert_eq!(presets_json[1]["persistence"].as_f64(), Some(0.0));
    assert_eq!(presets_json[1]["blending"].as_f64(), Some(0.0));

    assert_eq!(presets_json[2]["engine"].as_str(), Some("smudge"));
    assert_eq!(presets_json[2]["toolHint"].as_str(), Some("blur"));
    assert!(presets_json[2]["dilution"].is_null());
    assert!(presets_json[2]["persistence"].is_null());
    assert!(presets_json[2].get("blending").is_none());

    let parsed = parse_brush_package_json(&json).expect("reparse succeeds");
    assert_eq!(parsed.presets[0].dilution, 0.0);
    assert_eq!(parsed.presets[0].persistence, 0.0);
    assert_eq!(parsed.presets[1].dilution, 0.0);
    assert_eq!(parsed.presets[1].persistence, 0.0);
    assert_eq!(parsed.presets[1].blending, 0.0);
    assert_eq!(parsed.presets[1].pressure_blending, 0.7);
}

#[test]
fn m12_05_codex_round33_oversized_point_curve_resamples_full_pressure_domain() {
    use saier_brush::parse_brush_package_json;

    let size_pts: Vec<serde_json::Value> = (0..1024)
        .map(|i| {
            let p = i as f32 / 1023.0;
            serde_json::json!({ "x": p, "y": p })
        })
        .collect();
    let opacity_pts: Vec<serde_json::Value> = (0..1024)
        .map(|i| {
            let p = i as f32 / 1023.0;
            let y = (1.0 - (p - 0.75).abs() * 4.0).clamp(0.1, 1.0);
            serde_json::json!({ "x": p, "y": y })
        })
        .collect();

    let pkg_json = serde_json::json!({
        "format": "saier.brush-package.v1",
        "version": 1,
        "packageId": "oversized-curve-pkg",
        "name": "Oversized Curve Pack",
        "license": "CC0-1.0",
        "presets": [{
            "id": "curve-1024",
            "name": "Curve 1024",
            "engine": "simple",
            "tipId": "round-hard",
            "size": 12.0,
            "opacity": 1.0,
            "spacing": 0.25,
            "hardness": 1.0,
            "sizeCurve": size_pts,
            "opacityCurve": opacity_pts
        }]
    })
    .to_string();

    let parsed = parse_brush_package_json(&pkg_json).expect("oversized curve package parses");
    let preset = &parsed.presets[0];
    let s_pts = preset.pressure_size.points.as_ref().expect("size points");
    let o_pts = preset
        .pressure_opacity
        .points
        .as_ref()
        .expect("opacity points");
    assert_eq!(s_pts.len(), 256);
    assert_eq!(o_pts.len(), 256);
    assert_eq!(s_pts[0], [0.0, 0.0]);
    assert_eq!(s_pts[255], [1.0, 1.0]);

    for p in [0.0_f32, 0.25, 0.5, 0.75, 1.0] {
        let out = preset.pressure_size.evaluate(p);
        assert!(
            (out - p).abs() < 1e-2,
            "linear 1024-pt curve must evaluate across full domain at p={p}: got {out}"
        );
    }
    let peak = preset.pressure_opacity.evaluate(0.75);
    assert!(
        peak > 0.98,
        "peak at p=0.75 must be preserved after downsampling: got {peak}"
    );
}

#[test]
fn m12_05_codex_round34_smudge_default_color_amount_and_piecewise_gamma_export() {
    use saier_brush::{
        export_single_preset_package, parse_brush_package_json, BrushPreset, PressureCurve,
    };

    // 1. Omitted `colorAmount` on `engine: "smudge"` defaults to 0.0 (not 1.0) and exports cleanly.
    let smudge_pkg = serde_json::json!({
        "format": "saier.brush-package.v1",
        "version": 1,
        "packageId": "smudge-default-load",
        "name": "Smudge Default Load",
        "license": "CC0-1.0",
        "presets": [
            {
                "id": "smudge-omitted",
                "name": "Pure Smudge",
                "engine": "smudge",
                "tipId": "round-soft",
                "size": 16.0,
                "opacity": 1.0,
                "spacing": 0.25,
                "hardness": 0.5
            },
            {
                "id": "smudge-explicit",
                "name": "Paint Mix",
                "engine": "smudge",
                "tipId": "round-soft",
                "size": 16.0,
                "opacity": 1.0,
                "spacing": 0.25,
                "hardness": 0.5,
                "colorAmount": 0.4
            },
            {
                "id": "simple-omitted",
                "name": "Simple Pen",
                "engine": "simple",
                "tipId": "round-hard",
                "size": 8.0,
                "opacity": 1.0,
                "spacing": 0.2,
                "hardness": 1.0
            }
        ]
    })
    .to_string();

    let parsed = parse_brush_package_json(&smudge_pkg).expect("package parses");
    assert_eq!(parsed.presets[0].tool_hint.as_deref(), Some("smudge"));
    assert_eq!(parsed.presets[0].color_amount, 0.0);
    assert!((parsed.presets[1].color_amount - 0.4).abs() < 1e-6);
    assert_eq!(parsed.presets[2].color_amount, 1.0);

    let reexported = export_single_preset_package(&parsed.presets[0], None).unwrap();
    let val: serde_json::Value = serde_json::from_str(&reexported).unwrap();
    assert_eq!(val["presets"][0]["engine"].as_str(), Some("smudge"));
    assert_eq!(val["presets"][0]["colorAmount"].as_f64(), Some(0.0));

    // 2. Non-unit `gamma` combined with piecewise `points` must bake gamma cleanly on export.
    let cases = [
        (2.0_f32, vec![[0.0, 0.0], [1.0, 1.0]]),
        (2.0_f32, vec![[0.0, 0.0], [0.25, 0.8], [1.0, 1.0]]),
        (0.25_f32, vec![[0.0, 0.0], [1.0, 1.0]]),
    ];
    for (gamma, points) in cases {
        let mut preset = BrushPreset::default_pen(10.0);
        preset.pressure_size = PressureCurve {
            gamma,
            min: 0.0,
            max: 1.0,
            s_curve: false,
            ease_out: false,
            points: Some(points),
        };
        let exported = export_single_preset_package(&preset, None).expect("export succeeds");
        let reimported = parse_brush_package_json(&exported).expect("reimport succeeds");
        let rep = &reimported.presets[0];
        let rep_pts = rep
            .pressure_size
            .points
            .as_ref()
            .expect("piecewise points preserved");
        assert!(
            rep_pts.len() <= 256,
            "baked curve length must be <= 256, got {}",
            rep_pts.len()
        );
        for p in [0.0_f32, 0.01, 0.05, 0.1, 0.25, 0.5, 0.75, 0.9, 1.0] {
            let expected = preset.pressure_size.evaluate(p);
            let actual = rep.pressure_size.evaluate(p);
            assert!(
                (actual - expected).abs() < 0.01,
                "gamma={gamma} mismatch at p={p}: expected={expected}, actual={actual}"
            );
        }
    }
}

#[test]
fn m12_05_codex_round35_sai2_none_texture_explicit_zero_blending_and_relative_sibling_assets() {
    use saier_brush::{
        export_single_preset_package, parse_brush_package_json, parse_sai2_brush_ini,
        resolve_sai2_asset_relative_path, BrushPreset, BrushTextureKind,
    };
    use std::path::Path;

    // 1. SAI2 Pencil with Texture=None (and after prior Texture=) clears inherited PaperGrain & ref.
    let ini_override = "\
        Name=Clean Pencil\n\
        Type=Pencil\n\
        Diameter=8.0\n\
        Texture=grain.bmp\n\
        Texture=None\n\
        TextureDepth=50\n\
        elemap=tip.bmp\n\
        elemap=None\n";
    let parsed_override =
        parse_sai2_brush_ini(ini_override, "Clean Pencil", None).expect("ini parses");
    assert_eq!(parsed_override.texture_asset_ref, None);
    assert_eq!(parsed_override.tip_asset_ref, None);
    assert_eq!(parsed_override.preset.texture_kind, BrushTextureKind::None);
    assert_eq!(parsed_override.preset.texture_id, None);
    assert_eq!(parsed_override.preset.texture_strength, 0.0);

    let ini_only_none = "Name=NoTex Pencil\nType=Pencil\nDiameter=6.0\nTexture=None\n";
    let parsed_only_none =
        parse_sai2_brush_ini(ini_only_none, "NoTex Pencil", None).expect("ini parses");
    assert_eq!(parsed_only_none.texture_asset_ref, None);
    assert_eq!(parsed_only_none.preset.texture_kind, BrushTextureKind::None);
    assert_eq!(parsed_only_none.preset.texture_strength, 0.0);

    // 2. Explicit zero `blending` is preserved on export & reimport even when `smudge` is nonzero,
    // while `default_sai2_blur` keeps `blending` omitted.
    let zero_blend_pkg = serde_json::json!({
        "format": "saier.brush-package.v1",
        "version": 1,
        "packageId": "pkg-r35-zero-blend",
        "name": "Zero Blend",
        "license": "CC0-1.0",
        "presets": [{
            "id": "zero-blend-smudge",
            "name": "Zero Blend With Legacy Smudge",
            "engine": "smudge",
            "tipId": "round-soft",
            "size": 16.0,
            "opacity": 1.0,
            "spacing": 0.25,
            "hardness": 0.5,
            "smudge": 0.8,
            "blending": 0.0,
            "dilution": 0.0,
            "persistence": 0.8
        }]
    })
    .to_string();
    let p_in = parse_brush_package_json(&zero_blend_pkg).expect("parses");
    assert_eq!(p_in.presets[0].smudge, 0.8);
    assert_eq!(p_in.presets[0].blending, 0.0);
    let exported = export_single_preset_package(&p_in.presets[0], None).unwrap();
    let exported_val: serde_json::Value = serde_json::from_str(&exported).unwrap();
    assert_eq!(exported_val["presets"][0]["blending"].as_f64(), Some(0.0));
    let p_reimported = parse_brush_package_json(&exported).expect("reparses");
    assert_eq!(p_reimported.presets[0].blending, 0.0);
    assert_eq!(p_reimported.presets[0].smudge, 0.8);

    let blur_exported =
        export_single_preset_package(&BrushPreset::default_sai2_blur(12.0), None).unwrap();
    let blur_val: serde_json::Value = serde_json::from_str(&blur_exported).unwrap();
    assert!(blur_val["presets"][0].get("blending").is_none());

    // 3. Single-component relative `base_dir` (`"src"`, whose `parent()` is `""`) resolves sibling `tests/brush_tests.rs`.
    let rel_base = Path::new("src");
    assert_eq!(rel_base.parent(), Some(Path::new("")));
    let resolved = resolve_sai2_asset_relative_path(rel_base, "brush_tests.rs", &["tests"])
        .expect("single-component relative dir resolves sibling directory");
    assert!(resolved.ends_with(Path::new("tests").join("brush_tests.rs")));
}

#[test]
fn m12_05_codex_round36_watercolor_default_blending_binary_hint_and_unrelated_ini_rejection() {
    use saier_brush::{
        export_single_preset_package, parse_brush_package_json, parse_sai2_brush_ini,
        Sai2BrushError,
    };

    // 1. Watercolor inferred from `engine: "smudge"` + `colorAmount: 0.4` (no smudge/blending)
    // defaults `blending = 1.0` so wet mixing and `engine: "smudge"` survive round-trip.
    let wc_pkg = serde_json::json!({
        "format": "saier.brush-package.v1",
        "version": 1,
        "packageId": "pkg-r36-wc",
        "name": "Wet Watercolor",
        "license": "CC0-1.0",
        "presets": [
            {
                "id": "wc-default-blend",
                "name": "WC Default Blend",
                "engine": "smudge",
                "tipId": "round-soft",
                "size": 16.0,
                "opacity": 1.0,
                "spacing": 0.25,
                "hardness": 0.5,
                "colorAmount": 0.4
            },
            {
                "id": "wc-zero-blend",
                "name": "WC Explicit Zero Blend",
                "engine": "smudge",
                "tipId": "round-soft",
                "size": 16.0,
                "opacity": 1.0,
                "spacing": 0.25,
                "hardness": 0.5,
                "colorAmount": 0.4,
                "blending": 0.0
            }
        ]
    })
    .to_string();

    let parsed_wc = parse_brush_package_json(&wc_pkg).expect("wc package parses");
    assert_eq!(
        parsed_wc.presets[0].tool_hint.as_deref(),
        Some("watercolor")
    );
    assert_eq!(parsed_wc.presets[0].blending, 1.0);
    assert_eq!(parsed_wc.presets[1].blending, 0.0);

    let reexported = export_single_preset_package(&parsed_wc.presets[0], None).unwrap();
    let val: serde_json::Value = serde_json::from_str(&reexported).unwrap();
    assert_eq!(val["presets"][0]["engine"].as_str(), Some("smudge"));
    assert_eq!(val["presets"][0]["blending"].as_f64(), Some(1.0));

    // 2. Binary `toolHint` implies `binary_mode: true` when `binaryMode` is omitted,
    // while explicit `"binaryMode": false` still overrides.
    let bin_pkg = serde_json::json!({
        "format": "saier.brush-package.v1",
        "version": 1,
        "packageId": "pkg-r36-bin-hint",
        "name": "Binary Hint Pack",
        "license": "CC0-1.0",
        "presets": [
            {
                "id": "custom-ink-nib",
                "name": "Custom Ink Nib",
                "engine": "simple",
                "toolHint": "binary_pen",
                "tipId": "round-hard",
                "size": 4.0,
                "opacity": 1.0,
                "spacing": 0.25,
                "hardness": 1.0
            },
            {
                "id": "custom-soft-nib",
                "name": "Custom Soft Nib",
                "engine": "simple",
                "toolHint": "binary_pen",
                "binaryMode": false,
                "tipId": "round-hard",
                "size": 4.0,
                "opacity": 1.0,
                "spacing": 0.25,
                "hardness": 1.0
            }
        ]
    })
    .to_string();
    let parsed_bin = parse_brush_package_json(&bin_pkg).expect("bin hint pkg parses");
    assert!(parsed_bin.presets[0].binary_mode);
    assert!(!parsed_bin.presets[1].binary_mode);

    // 3. Unrelated `.ini` files lacking recognized brush type or brush parameters are rejected.
    let unrelated_a = "[Application]\nName=Example\nGroup=Misc\nType=Desktop\n";
    let unrelated_b = "[Settings]\nTitle=Config\nCategory=General\n";
    assert!(matches!(
        parse_sai2_brush_ini(unrelated_a, "Example", None),
        Err(Sai2BrushError::InvalidIni(_))
    ));
    assert!(matches!(
        parse_sai2_brush_ini(unrelated_b, "Config", None),
        Err(Sai2BrushError::InvalidIni(_))
    ));
}

#[test]
fn m12_05_codex_round37_vector_stamp_v2_preserves_05px_width_over_preset_floor() {
    use saier_brush::preset_for_vector_stroke;
    use saier_scene::{VectorPoint, VectorStroke, VectorStrokeStyle};

    for preset_id in ["sai2_marker", "airbrush", "watercolor"] {
        let stroke_v2 = VectorStroke {
            id: 1,
            brush_preset_id: preset_id.to_owned(),
            color: [0.0, 0.0, 0.0, 1.0],
            width: 1.0,
            opacity: Some(1.0),
            style: Some(VectorStrokeStyle {
                stamp_v2: true,
                ..Default::default()
            }),
            points: vec![
                VectorPoint {
                    x: 10.0,
                    y: 10.0,
                    pressure: 1.0,
                    ..Default::default()
                },
                VectorPoint {
                    x: 20.0,
                    y: 10.0,
                    pressure: 1.0,
                    ..Default::default()
                },
            ]
            .into(),
        };
        let p_v2 = preset_for_vector_stroke(&stroke_v2);
        assert!(
            (p_v2.base_radius - 0.5).abs() < 1e-6,
            "stamp_v2 vector stroke for {preset_id} width=1.0 must have base_radius=0.5, got {}",
            p_v2.base_radius
        );
    }

    let legacy_airbrush = VectorStroke {
        id: 2,
        brush_preset_id: "airbrush".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width: 1.0,
        opacity: Some(1.0),
        style: None,
        points: vec![VectorPoint {
            x: 10.0,
            y: 10.0,
            pressure: 1.0,
            ..Default::default()
        }]
        .into(),
    };
    let p_legacy = preset_for_vector_stroke(&legacy_airbrush);
    assert!(p_legacy.legacy_dab_radius);
    assert!((p_legacy.base_radius - 1.0).abs() < 1e-6);
}

#[test]
fn sai2_watercolor_defaults_to_rgb_mixing_without_green_shift() {
    use saier_brush::{apply_mixing_dab, SmudgeConfig, SmudgeState};
    use saier_scene::{f32_to_u16, u16_to_f32};
    use std::collections::HashMap;

    let sai2_wc = BrushPreset::default_sai2_watercolor(18.0);
    let sai_blend = BrushPreset::default_sai_watercolor_blend(18.0);
    let plain_wc = BrushPreset::default_watercolor(18.0);
    let imported_wc = saier_brush::parse_sai2_brush_ini("type=watercolor\nsize=20", "wc", None)
        .unwrap()
        .preset;

    assert_eq!(sai2_wc.pigment_mix, 0.0);
    assert_eq!(sai_blend.pigment_mix, 0.0);
    assert_eq!(plain_wc.pigment_mix, 0.0);
    assert_eq!(imported_wc.pigment_mix, 0.0);
    assert_eq!(sai2_wc.color_mix_space, saier_brush::ColorMixSpace::Srgb);
    assert_eq!(sai_blend.color_mix_space, saier_brush::ColorMixSpace::Srgb);
    assert_eq!(
        imported_wc.color_mix_space,
        saier_brush::ColorMixSpace::Srgb
    );
    assert_eq!(plain_wc.color_mix_space, saier_brush::ColorMixSpace::Linear);

    let pkg_json = saier_brush::export_single_preset_package(&sai2_wc, None).unwrap();
    let decoded = saier_brush::parse_brush_package_json(&pkg_json).unwrap();
    assert_eq!(
        decoded.presets[0].color_mix_space,
        saier_brush::ColorMixSpace::Srgb
    );

    let pigment_wc = BrushPreset::default_pigment_watercolor(18.0);
    let wet_wc = BrushPreset::default_wet_watercolor(18.0);
    assert_eq!(pigment_wc.pigment_mix, 1.0);
    assert_eq!(wet_wc.pigment_mix, 1.0);

    let paint_blue_over_yellow = |pigment_mix: f32| -> [f32; 3] {
        let mut tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
        let mut base = TileBuffer::new_empty();
        for y in 0..64 {
            for x in 0..64 {
                base.set_pixel(
                    x,
                    y,
                    [f32_to_u16(1.0), f32_to_u16(0.85), 0, f32_to_u16(1.0)],
                );
            }
        }
        tiles.insert(TileCoord { x: 0, y: 0 }, base);

        let cfg = SmudgeConfig {
            persistence: sai2_wc.persistence,
            strength: 0.5,
            hardness: sai2_wc.hardness,
            blending: sai2_wc.blending,
            dilution: sai2_wc.dilution,
            pigment_mix,
            pigment_luminance_preserve: sai2_wc.pigment_luminance_preserve,
            paint_load: [0.0, 0.15, 0.95, sai2_wc.color_amount],
            ..SmudgeConfig::default()
        };
        let mut state = SmudgeState::new();
        let dab = BrushDab {
            x: 32.0,
            y: 32.0,
            radius: 14.0,
            opacity: 0.5,
            hardness: sai2_wc.hardness,
            color: [0.0, 0.15, 0.95, 1.0],
            ..BrushDab::default()
        };
        apply_mixing_dab(
            &mut tiles, None, &mut state, &cfg, &dab, false, None, None, None,
        );
        let px = tiles
            .get(&TileCoord { x: 0, y: 0 })
            .unwrap()
            .get_pixel(32, 32);
        [u16_to_f32(px[0]), u16_to_f32(px[1]), u16_to_f32(px[2])]
    };

    let rgb_mix = paint_blue_over_yellow(sai2_wc.pigment_mix);
    let km_mix = paint_blue_over_yellow(pigment_wc.pigment_mix);

    assert!(
        !(rgb_mix[1] > rgb_mix[0] && rgb_mix[1] > rgb_mix[2]),
        "default SAI2 watercolor RGB mix should not be green-dominant, got {rgb_mix:?}"
    );
    assert!(
        km_mix[1] > km_mix[0] && km_mix[1] > km_mix[2],
        "pigment_watercolor KM mix should be green-dominant, got {km_mix:?}"
    );
}
