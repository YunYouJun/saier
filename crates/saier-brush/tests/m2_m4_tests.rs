use std::collections::HashMap;
use std::sync::Arc;

use saier_brush::{
    apply_smudge_dab, erase_vector_strokes_at, SmudgeConfig, SmudgeState, SpscRingBuffer,
    StrokePoint, StrokePredictor, VectorEraseMode,
};
use saier_scene::{u16_to_f32, TileBuffer, TileCoord, VectorPoint, VectorStroke};

#[test]
fn spsc_ring_buffer_preserves_order_across_threads() {
    let rb = SpscRingBuffer::new(64);
    let (prod, cons) = rb.split();

    let writer = std::thread::spawn(move || {
        for i in 0..10_000_u32 {
            let mut v = i;
            while let Err(ret) = prod.try_push(v) {
                v = ret;
                std::hint::spin_loop();
            }
        }
    });

    let mut received = Vec::with_capacity(10_000);
    while received.len() < 10_000 {
        if cons.drain_into(&mut received) == 0 {
            std::hint::spin_loop();
        }
    }
    writer.join().unwrap();

    for (expected, actual) in received.into_iter().enumerate() {
        assert_eq!(expected as u32, actual);
    }
}

#[test]
fn stroke_predictor_extrapolates_and_clamps_displacement() {
    let mut predictor = StrokePredictor::new();
    for i in 0..3 {
        predictor.push(StrokePoint {
            x: 100.0 + (i as f32) * 20.0,
            y: 50.0,
            pressure: 0.8,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: (i as f64) * 4.0,
        });
    }

    let pred = predictor.predict_ahead(3, 4.0, 15.0);
    assert!(!pred.is_empty());
    let last_x = pred.last().unwrap().x;
    assert!(last_x > 140.0);
    assert!(last_x <= 155.0 + 1e-4);
}

#[test]
fn smudge_drags_pigment_across_tile_boundary() {
    let mut tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
    let mut left_tile = TileBuffer::new_empty();
    for y in 40..80 {
        for x in 230..256 {
            left_tile.blend_pixel_over(x, y, [1.0, 0.0, 0.0, 1.0], false);
        }
    }
    let mut right_tile = TileBuffer::new_empty();
    for y in 40..80 {
        for x in 0..40 {
            right_tile.blend_pixel_over(x, y, [1.0, 1.0, 1.0, 1.0], false);
        }
    }
    tiles.insert(TileCoord { x: 0, y: 0 }, left_tile);
    tiles.insert(TileCoord { x: 1, y: 0 }, right_tile);

    let mut state = SmudgeState::new();
    let cfg = SmudgeConfig::default();
    for x in (246..=268).step_by(2) {
        apply_smudge_dab(&mut tiles, &mut state, &cfg, x as f32, 60.0, 6.0, false);
    }

    // Tile (1, 0) at local x=10 (doc x=266) originally had pure white [1,1,1];
    // dragging red into it lowers green/blue channels noticeably!
    let px = tiles
        .get(&TileCoord { x: 1, y: 0 })
        .unwrap()
        .get_pixel(10, 60);
    let r = u16_to_f32(px[0]);
    let g = u16_to_f32(px[1]);
    assert!(r > g + 0.1, "expected red-tinted smudge, got r={r}, g={g}");
}

#[test]
fn vector_intersection_eraser_trims_only_dangling_arm() {
    let horiz = VectorStroke {
        id: 1,
        brush_preset_id: "pen".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width: 4.0,
        opacity: None,
        style: None,
        points: Arc::new(vec![
            VectorPoint {
                x: 0.0,
                y: 50.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                corner: false,
                ..Default::default()
            },
            VectorPoint {
                x: 100.0,
                y: 50.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                corner: false,
                ..Default::default()
            },
        ]),
    };
    let vert = VectorStroke {
        id: 2,
        brush_preset_id: "pen".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width: 4.0,
        opacity: None,
        style: None,
        points: Arc::new(vec![
            VectorPoint {
                x: 50.0,
                y: 0.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                corner: false,
                ..Default::default()
            },
            VectorPoint {
                x: 50.0,
                y: 100.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                corner: false,
                ..Default::default()
            },
        ]),
    };

    let mut next_id = 3;
    let updated = erase_vector_strokes_at(
        &[horiz, vert],
        [80.0, 50.0],
        8.0,
        VectorEraseMode::UpToIntersection,
        &mut next_id,
    );

    assert_eq!(updated.len(), 2);
    // Horizontal stroke was trimmed to [0..50] at the intersection!
    let trimmed = updated.iter().find(|s| s.id == 1).unwrap();
    assert!((trimmed.points.first().unwrap().x - 0.0).abs() < 1e-3);
    assert!((trimmed.points.last().unwrap().x - 50.0).abs() < 1e-3);
    // Vertical crossing stroke stays intact!
    let untouched = updated.iter().find(|s| s.id == 2).unwrap();
    assert!((untouched.points.last().unwrap().y - 100.0).abs() < 1e-3);
}

#[test]
fn sai2_watercolor_wet_mixing_blends_paint_load_with_canvas() {
    let mut tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
    let mut base_tile = TileBuffer::new_empty();
    for y in 40..80 {
        for x in 40..80 {
            base_tile.blend_pixel_over(x, y, [0.0, 0.0, 1.0, 1.0], false);
        }
    }
    tiles.insert(TileCoord { x: 0, y: 0 }, base_tile);

    let mut state = SmudgeState::new();
    let cfg = SmudgeConfig {
        persistence: 0.78,
        strength: 0.85,
        hardness: 0.45,
        paint_load: [1.0, 0.0, 0.0, 0.7],
        ..SmudgeConfig::default()
    };

    for x in (48..=72).step_by(3) {
        apply_smudge_dab(&mut tiles, &mut state, &cfg, x as f32, 60.0, 6.0, false);
    }

    let px = tiles
        .get(&TileCoord { x: 0, y: 0 })
        .unwrap()
        .get_pixel(68, 60);
    let r = u16_to_f32(px[0]);
    let b = u16_to_f32(px[2]);
    assert!(
        r > 0.45 && b > 0.15,
        "expected wet purple blend of red load + blue canvas, got r={r}, b={b}"
    );
}
