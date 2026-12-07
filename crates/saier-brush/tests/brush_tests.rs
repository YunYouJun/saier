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
    let mut dabs_b = gen_b.add_point(&preset, [0.1, 0.2, 0.3, 1.0], p0);
    dabs_b.extend(gen_b.add_point(&preset, [0.1, 0.2, 0.3, 1.0], p1));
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
        },
        VectorPoint {
            x: 30.0,
            y: 10.1,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
        },
        VectorPoint {
            x: 50.0,
            y: 10.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
        },
        VectorPoint {
            x: 70.0,
            y: 50.0,
            pressure: 0.6,
            tilt_x: 0.0,
            tilt_y: 0.0,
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
        points: Arc::new(simp),
    };
    assert_eq!(
        find_nearest_control_point(std::slice::from_ref(&stroke), [50.5, 10.2], 5.0),
        Some((1, 1))
    );
    assert!(
        find_nearest_stroke_segment(std::slice::from_ref(&stroke), [30.0, 10.0], 4.0).is_some()
    );

    let tiles = rasterize_vector_strokes_to_tiles(&[stroke], false);
    assert!(!tiles.is_empty());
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
