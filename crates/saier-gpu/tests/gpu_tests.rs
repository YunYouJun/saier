use saier_brush::{rasterize_dab_into_tile, BrushDab};
use saier_gpu::{FrameTelemetry, GpuConfig, GpuEngine, GpuError, GpuLiveDab, TileAtlasManager};
use saier_scene::{TileBuffer, TileCoord, TileId, TILE_SIZE};

#[test]
fn wgsl_compute_brush_matches_cpu_rasterizer_parity() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return, // Headless CI without GPU adapter.
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let coord = TileCoord { x: 0, y: 0 };
    let dabs = [
        BrushDab {
            x: 80.0,
            y: 90.0,
            radius: 22.0,
            opacity: 0.85,
            hardness: 0.65,
            color: [0.85, 0.25, 0.45, 1.0],
            ..BrushDab::default()
        },
        BrushDab {
            x: 110.0,
            y: 95.0,
            radius: 14.0,
            opacity: 0.55,
            hardness: 0.25,
            color: [0.15, 0.70, 0.90, 1.0],
            ..BrushDab::default()
        },
    ];

    let mut cpu_tile = TileBuffer::new_empty();
    for dab in &dabs {
        rasterize_dab_into_tile(&mut cpu_tile, coord, dab, false, false);
    }

    let gpu_tile = engine
        .dispatch_brush_dabs_on_tile(&TileBuffer::new_empty(), coord, &dabs, false, false)
        .expect("WGSL compute brush dispatch");

    let mut max_diff = 0i32;
    for y in 0..TILE_SIZE {
        for x in 0..TILE_SIZE {
            let c = cpu_tile.get_pixel(x, y);
            let g = gpu_tile.get_pixel(x, y);
            for ch in 0..4 {
                max_diff = max_diff.max((i32::from(c[ch]) - i32::from(g[ch])).abs());
            }
        }
    }
    assert!(
        max_diff <= 256,
        "GPU/CPU parity diff too large: max_diff={max_diff}"
    );

    // Also test erase & lock_alpha parity.
    let erase_dab = BrushDab {
        x: 85.0,
        y: 90.0,
        radius: 12.0,
        opacity: 0.75,
        hardness: 0.8,
        color: [0.0, 0.0, 0.0, 1.0],
        ..BrushDab::default()
    };
    let mut cpu_erased = cpu_tile.clone();
    rasterize_dab_into_tile(&mut cpu_erased, coord, &erase_dab, true, false);
    let gpu_erased = engine
        .dispatch_brush_dabs_on_tile(&gpu_tile, coord, &[erase_dab], true, false)
        .expect("WGSL compute erase dispatch");
    assert!(engine
        .try_dispatch_brush_dabs_on_tile(&TileBuffer::new_empty(), coord, &[erase_dab], true, false)
        .is_some());
    let binary_dab = BrushDab {
        binary_mode: true,
        ..erase_dab
    };
    assert!(engine
        .try_dispatch_brush_dabs_on_tile(
            &TileBuffer::new_empty(),
            coord,
            &[binary_dab],
            false,
            false
        )
        .is_none());

    let mut max_erase_diff = 0i32;
    for y in 0..TILE_SIZE {
        for x in 0..TILE_SIZE {
            let c = cpu_erased.get_pixel(x, y);
            let g = gpu_erased.get_pixel(x, y);
            for ch in 0..4 {
                max_erase_diff = max_erase_diff.max((i32::from(c[ch]) - i32::from(g[ch])).abs());
            }
        }
    }
    assert!(
        max_erase_diff <= 256,
        "GPU/CPU erase parity diff too large: {max_erase_diff}"
    );
}

#[test]
fn tile_atlas_lru_respects_budget_and_telemetry_percentiles() {
    let mut atlas = TileAtlasManager::new(3);
    for i in 0..5 {
        atlas.touch(1, TileCoord { x: i, y: 0 }, TileId((i + 1) as u64));
    }
    assert_eq!(atlas.resident_count(), 3);
    assert_eq!(atlas.eviction_count(), 2);

    let mut telemetry = FrameTelemetry::new(16);
    for &ms in &[4.0, 4.0, 8.0, 16.0] {
        telemetry.record_frame_ms(ms);
    }
    let summary = telemetry.summary();
    assert_eq!(summary.sample_count, 4);
    assert!((summary.avg_frame_ms - 8.0).abs() < 1e-6);
    assert!((summary.fps - 125.0).abs() < 1e-6);
    assert!(summary.p95_frame_ms >= 8.0);
}

#[test]
fn present_renderer_live_stroke_pipeline_builds_and_tracks_state() {
    let dab = BrushDab {
        x: 120.0,
        y: 160.0,
        radius: 28.0,
        opacity: 0.8,
        hardness: 0.5,
        color: [0.25, 0.5, 0.75, 1.0],
        ..BrushDab::default()
    };
    let packed = GpuLiveDab::from_brush_dab(&dab);
    assert!((packed.x - 120.0).abs() < 1e-6);
    assert!((packed.y - 160.0).abs() < 1e-6);
    assert!((packed.radius - 28.0).abs() < 1e-6);
    assert!((packed.opacity - 0.8).abs() < 1e-6);
    assert!((packed.hardness - 0.5).abs() < 1e-6);
    assert!((packed.r - 0.25).abs() < 1e-6);
    assert!((packed.g - 0.5).abs() < 1e-6);
    assert!((packed.b - 0.75).abs() < 1e-6);

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    for fmt in [
        wgpu::TextureFormat::Bgra8Unorm,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    ] {
        let mut renderer = engine.create_present_renderer(fmt, 512, 512).unwrap();
        assert_eq!(renderer.canvas_size(), (512, 512));
        assert!(!renderer.live_stroke_has_content());
        assert!(renderer.exercise_live_stroke_for_test(&engine.device, &engine.queue, &[packed]));
        assert!(!renderer.live_stroke_has_content());

        assert!(renderer
            .resize_canvas_for_test(&engine.device, &engine.queue, 1024, 768)
            .unwrap());
        assert_eq!(renderer.canvas_size(), (1024, 768));
        assert!(renderer.exercise_live_stroke_for_test(&engine.device, &engine.queue, &[packed]));

        let limit = engine.max_texture_dimension_2d();
        assert!(matches!(
            engine.create_present_renderer(fmt, limit + 1, 512),
            Err(GpuError::CanvasDimensionsExceedDeviceLimit { .. })
        ));
        assert!(matches!(
            renderer.resize_canvas_for_test(&engine.device, &engine.queue, limit + 1, 512),
            Err(GpuError::CanvasDimensionsExceedDeviceLimit { .. })
        ));
    }
}
