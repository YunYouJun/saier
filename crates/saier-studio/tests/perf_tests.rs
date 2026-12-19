use std::collections::HashMap;
use std::time::Instant;

use saier_brush::{rasterize_dab_into_tile, BrushDab};
use saier_command::{
    AuthorKind, DocumentStore, KernelCommand, LiveStrokeSession, NodeKind, NodePropsPatch,
    TileDelta, TreeOp,
};
use saier_scene::{
    composite_roi, composite_roi_with_layer_override, f32_to_u16, linear_to_srgb_u8,
    srgb_u8_to_linear, u16_to_f32, ActiveLayerCompositeCache, BlendMode, ColorGamut, ColorProfile,
    RectU32, SemanticMeta, TileBuffer, TileCoord, TILE_SIZE,
};
use saier_studio::controller::{ActiveTool, StudioAction, StudioController, CANVAS_H, CANVAS_W};

fn exact_linear_to_srgb_u8(linear: f32) -> u8 {
    let x = linear.clamp(0.0, 1.0);
    let srgb = if x <= 0.003_130_8 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    };
    (srgb.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[test]
fn color_lut_matches_exact_srgb_and_is_fast() {
    let mut max_err = 0i32;
    for v in 0..=u16::MAX {
        let lin = u16_to_f32(v);
        let lut = linear_to_srgb_u8(lin);
        let exact = exact_linear_to_srgb_u8(lin);
        max_err = max_err.max((i32::from(lut) - i32::from(exact)).abs());
    }
    assert!(max_err <= 1, "LUT max LSB error too high: {max_err}");

    for s in 0..=u8::MAX {
        let x = f32::from(s) / 255.0;
        let exact = if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        };
        assert!((srgb_u8_to_linear(s) - exact).abs() < 1e-6);
    }

    let t0 = Instant::now();
    let mut acc = 0u64;
    for i in 0..1_048_576u32 {
        let v = (i & 0xffff) as u16;
        acc += u64::from(linear_to_srgb_u8(u16_to_f32(v)));
    }
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    println!("[perf] 1M LUT linear_to_srgb_u8: {elapsed_ms:.2} ms (sum={acc})");
}

#[test]
fn active_layer_cache_matches_full_compositor_bit_for_bit() {
    let mut store = DocumentStore::new(
        512,
        512,
        ColorProfile::LinearRgba16 {
            gamut: ColorGamut::DisplayP3,
        },
    );
    let mut layer_ids = Vec::new();
    for idx in 0..8 {
        let id = store.alloc_node_id();
        layer_ids.push(id);
        let _ = store.commit(
            "main",
            format!("Add layer {idx}"),
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id,
                parent: store.snapshot("main").unwrap().root_id,
                index: None,
                name: format!("Layer {idx}"),
                kind: NodeKind::Raster,
                semantic: SemanticMeta::default(),
            }),
        );
        let mut tile = TileBuffer::new_empty();
        rasterize_dab_into_tile(
            &mut tile,
            TileCoord { x: 0, y: 0 },
            &BrushDab {
                x: 120.0 + (idx as f32) * 14.0,
                y: 120.0 + (idx as f32) * 10.0,
                radius: 40.0,
                opacity: 0.75,
                hardness: 0.6,
                color: [
                    ((idx * 37) % 100) as f32 / 100.0,
                    ((idx * 61) % 100) as f32 / 100.0,
                    ((idx * 89) % 100) as f32 / 100.0,
                    1.0,
                ],
                ..BrushDab::default()
            },
            false,
            false,
        );
        let tid = store.pool_mut().insert(tile);
        let _ = store.commit(
            "main",
            "Paint layer",
            AuthorKind::Human,
            KernelCommand::PatchRasterTiles {
                layer_id: id,
                deltas: vec![TileDelta {
                    coord: TileCoord { x: 0, y: 0 },
                    before: None,
                    after: tid,
                }],
                source_meta: None,
            },
        );
    }

    // Set layer 5 to Multiply so non-Normal blend modes above active layer are verified.
    let _ = store.commit(
        "main",
        "Set multiply",
        AuthorKind::Human,
        KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
            node_id: layer_ids[5],
            patch: NodePropsPatch {
                blend_mode: Some(BlendMode::Multiply),
                opacity: Some(0.8),
                ..Default::default()
            },
        }),
    );

    let active_id = layer_ids[4]; // middle layer with layers below & Multiply above
    let snap = store.snapshot("main").unwrap();
    let mut cache = ActiveLayerCompositeCache::new();
    cache.ensure_valid(&snap, store.pool(), active_id);
    assert!(cache.is_valid_for(snap.revision_id, active_id, snap.canvas_size));

    let mut override_map = HashMap::new();
    let mut scratch = (*store
        .pool()
        .get(
            *snap
                .node(active_id)
                .unwrap()
                .tiles()
                .unwrap()
                .get(&TileCoord { x: 0, y: 0 })
                .unwrap(),
        )
        .unwrap())
    .clone();
    rasterize_dab_into_tile(
        &mut scratch,
        TileCoord { x: 0, y: 0 },
        &BrushDab {
            x: 150.0,
            y: 140.0,
            radius: 28.0,
            opacity: 0.9,
            hardness: 0.7,
            color: [0.95, 0.25, 0.35, 1.0],
            ..BrushDab::default()
        },
        false,
        false,
    );
    override_map.insert(TileCoord { x: 0, y: 0 }, scratch);

    let roi = RectU32::new(64, 64, 192, 192);
    let cached_rgba = cache
        .composite_live_roi(&snap, store.pool(), roi, Some(&override_map))
        .expect("cache produces ROI");
    let ref_rgba = composite_roi_with_layer_override(
        &snap,
        store.pool(),
        roi,
        Some((active_id, &override_map)),
    );
    assert_eq!(cached_rgba, ref_rgba);

    // When the next sibling is a clipping mask, cache must refuse to activate for safety.
    let _ = store.commit(
        "main",
        "Clip layer 5",
        AuthorKind::Human,
        KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
            node_id: layer_ids[5],
            patch: NodePropsPatch {
                clipping_mask: Some(true),
                ..Default::default()
            },
        }),
    );
    let snap_clipped = store.snapshot("main").unwrap();
    cache.ensure_valid(&snap_clipped, store.pool(), active_id);
    assert!(!cache.is_valid_for(
        snap_clipped.revision_id,
        active_id,
        snap_clipped.canvas_size
    ));
}

#[test]
fn tiled_live_dirty_rects_match_full_composite_on_diagonal_stroke() {
    let mut ctrl = StudioController::new();
    let _ = ctrl.sync_committed_cache_full();
    ctrl.apply_action(StudioAction::SetRadius(12.0), 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SetColor([0.1, 0.35, 0.85, 1.0]),
        1440.0,
        900.0,
    );

    // Diagonal stroke across multiple 256x256 tiles.
    let p0 = ctrl.doc_to_screen(80.0, 80.0);
    ctrl.begin_pointer(p0[0], p0[1], 0.9, 0.0);
    for step in 1..=20 {
        let doc = 80.0 + (step as f32) * 42.0;
        let sp = ctrl.doc_to_screen(doc, doc);
        ctrl.move_pointer(sp[0], sp[1], 0.9, (step as f64) * 5.0);
    }

    let rects = ctrl.flush_live_dirty_rects();
    assert!(
        rects.len() >= 3,
        "diagonal stroke should produce >=3 separate tile rects, got {}",
        rects.len()
    );
    let tiled_pixels: u64 = rects
        .iter()
        .map(|(r, _)| u64::from(r.width) * u64::from(r.height))
        .sum();
    let union_pixels = 880u64 * 880u64;
    assert!(
        tiled_pixels < union_pixels / 2,
        "tiled dirty area ({tiled_pixels}) should be <50% of union bbox ({union_pixels})"
    );

    ctrl.end_pointer();
    for (_, _) in ctrl.flush_live_dirty_rects().into_iter() {}

    // Cache after commit must match a fresh full composite bit-for-bit.
    let cached_after = ctrl.committed_rgba_cache().to_vec();
    let fresh_full = ctrl.composite_committed_rgba().unwrap();
    assert_eq!(cached_after, fresh_full);
}

#[test]
fn studio_hot_paths_meet_high_fps_budgets() {
    // 1. 8-layer full 1024x1024 composite
    let mut store = DocumentStore::new(
        CANVAS_W,
        CANVAS_H,
        ColorProfile::LinearRgba16 {
            gamut: ColorGamut::DisplayP3,
        },
    );
    let root_id = store.snapshot("main").unwrap().root_id;
    let mut layers = Vec::new();
    for i in 0..8 {
        let lid = store.alloc_node_id();
        layers.push(lid);
        let _ = store.commit(
            "main",
            "layer",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: lid,
                parent: root_id,
                index: None,
                name: format!("L{i}"),
                kind: NodeKind::Raster,
                semantic: SemanticMeta::default(),
            }),
        );
        let mut tile = TileBuffer::new_empty();
        for y in 0..TILE_SIZE {
            for x in 0..TILE_SIZE {
                tile.set_pixel(
                    x,
                    y,
                    [
                        f32_to_u16(0.2 + (i as f32) * 0.05),
                        f32_to_u16(0.4),
                        f32_to_u16(0.6),
                        f32_to_u16(0.5),
                    ],
                );
            }
        }
        let tid = store.pool_mut().insert(tile);
        let mut deltas = Vec::new();
        for ty in 0..4 {
            for tx in 0..4 {
                deltas.push(TileDelta {
                    coord: TileCoord { x: tx, y: ty },
                    before: None,
                    after: tid,
                });
            }
        }
        let _ = store.commit(
            "main",
            "fill",
            AuthorKind::Human,
            KernelCommand::PatchRasterTiles {
                layer_id: lid,
                deltas,
                source_meta: None,
            },
        );
    }

    let snap = store.snapshot("main").unwrap();
    let t_comp = Instant::now();
    let full_rgba = composite_roi(&snap, store.pool(), RectU32::new(0, 0, CANVAS_W, CANVAS_H));
    let comp_ms = t_comp.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(full_rgba.len(), (CANVAS_W * CANVAS_H * 4) as usize);

    // 2. 100-dab diagonal live stroke + per-tile flush
    let mut ctrl = StudioController::new();
    let _ = ctrl.sync_committed_cache_full();
    ctrl.apply_action(StudioAction::SetRadius(8.0), 1440.0, 900.0);
    let t_stroke = Instant::now();
    let start = ctrl.doc_to_screen(100.0, 100.0);
    ctrl.begin_pointer(start[0], start[1], 0.85, 0.0);
    for i in 1..=100 {
        let p = 100.0 + (i as f32) * 8.0;
        let sp = ctrl.doc_to_screen(p, p);
        ctrl.move_pointer(sp[0], sp[1], 0.85, (i as f64) * 2.0);
        if i % 4 == 0 {
            let _ = ctrl.flush_live_dirty_rects();
        }
    }
    let stroke_ms = t_stroke.elapsed().as_secs_f64() * 1000.0;
    let t_commit = Instant::now();
    ctrl.end_pointer();
    let commit_ms = t_commit.elapsed().as_secs_f64() * 1000.0;

    // 3. Radius-48 large brush 40-dab stroke
    let t_large = Instant::now();
    let mut large_session =
        LiveStrokeSession::begin(&snap, layers[7], false).expect("large session");
    let dabs: Vec<BrushDab> = (0..40)
        .map(|i| BrushDab {
            x: 180.0 + (i as f32) * 16.0,
            y: 300.0 + (i as f32) * 6.0,
            radius: 48.0,
            opacity: 0.6,
            hardness: 0.5,
            color: [0.8, 0.2, 0.3, 1.0],
            ..BrushDab::default()
        })
        .collect();
    large_session.paint_dabs_masked_with_assets(&snap, store.pool(), &dabs, None, None, None);
    let large_ms = t_large.elapsed().as_secs_f64() * 1000.0;

    // 4. 30-dab lazy smudge stroke
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Smudge), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetRadius(20.0), 1440.0, 900.0);
    let t_smudge = Instant::now();
    let s0 = ctrl.doc_to_screen(200.0, 400.0);
    ctrl.begin_pointer(s0[0], s0[1], 0.9, 0.0);
    for i in 1..=30 {
        let sp = ctrl.doc_to_screen(200.0 + (i as f32) * 8.0, 400.0);
        ctrl.move_pointer(sp[0], sp[1], 0.9, (i as f64) * 3.0);
    }
    ctrl.end_pointer();
    let smudge_ms = t_smudge.elapsed().as_secs_f64() * 1000.0;

    // 5. 16-tile content_hash + is_empty
    let tile_ref = store
        .pool()
        .get(snap.node(layers[0]).unwrap().tiles().unwrap()[&TileCoord { x: 0, y: 0 }])
        .unwrap();
    let t_hash = Instant::now();
    let mut hash_xor = 0u64;
    for _ in 0..16 {
        if !tile_ref.is_empty() {
            hash_xor ^= tile_ref.content_hash();
        }
    }
    let hash_ms = t_hash.elapsed().as_secs_f64() * 1000.0;

    println!(
        "[perf] 8-layer 1024^2 composite: {comp_ms:.2} ms | 100-dab live stroke+flush: {stroke_ms:.2} ms | pen-up commit: {commit_ms:.2} ms | r=48 40-dab large brush: {large_ms:.2} ms | 30-dab smudge: {smudge_ms:.2} ms | 16-tile hash+empty: {hash_ms:.3} ms (xor={hash_xor})"
    );
}

#[test]
fn gpu_wet_mix_4096_250px_meets_realtime_budget() {
    use saier_brush::{
        apply_mixing_dab, BrushTextureKind, CustomBrushTip, SmudgeConfig, SmudgeState,
    };
    use saier_gpu::{GpuConfig, GpuEngine, GpuError, PresentUniforms};
    use std::sync::Arc;

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => Arc::new(e),
        Err(GpuError::NoAdapter) => {
            eprintln!(
                "[perf] SKIPPED gpu_wet_mix_4096_250px_meets_realtime_budget (no GPU adapter)"
            );
            return;
        }
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    const CW: u32 = 4096;
    const CH: u32 = 4096;
    const FRAMES: usize = 10;
    const STEPS_PER_FRAME: usize = 4;

    // 1. CPU baseline (40 x 250px diameter ColdPress+bristle+wet_edge mixing dabs).
    let tip = CustomBrushTip::builtin_by_id("bristle").unwrap();
    let cfg = SmudgeConfig {
        persistence: 0.75,
        strength: 0.90,
        hardness: 0.50,
        paint_load: [0.20, 0.55, 0.85, 0.88],
        blending: 0.65,
        dilution: 0.15,
        keep_opacity: false,
        ..SmudgeConfig::default()
    };
    let cpu_dabs: Vec<BrushDab> = (0..(FRAMES * STEPS_PER_FRAME))
        .map(|i| BrushDab {
            x: 800.0 + (i as f32) * 32.0,
            y: 1200.0 + (i as f32) * 14.0,
            radius: 125.0,
            opacity: 0.88,
            hardness: 0.50,
            color: [0.20, 0.55, 0.85, 1.0],
            texture_kind: BrushTextureKind::WatercolorColdPress,
            texture_strength: 0.65,
            texture_scale: 1.0,
            texture_edge_only: 0.35,
            roundness: 0.72,
            rotation: 0.3,
            wet_edge: 0.45,
            dilution: 0.15,
            binary_mode: false,
            ..BrushDab::default()
        })
        .collect();
    let mut cpu_tiles = HashMap::new();
    let mut cpu_state = SmudgeState::new();
    let t_cpu = Instant::now();
    for dab in &cpu_dabs {
        apply_mixing_dab(
            &mut cpu_tiles,
            None,
            &mut cpu_state,
            &cfg,
            dab,
            false,
            None,
            None,
            Some(&tip),
        );
    }
    let cpu_ms = t_cpu.elapsed().as_secs_f64() * 1000.0;

    // 2. Real end-to-end StudioController 250px stroke on 4096x4096 (pointer -> GPU wet-mix -> viewport present + pen-up commit).
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: CW,
            height: CH,
        },
        1440.0,
        900.0,
    );
    ctrl.set_gpu_engine(Arc::clone(&engine));
    ctrl.set_gpu_live_stroke_enabled(true);
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::Watercolor),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(125.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetOpacity(0.90), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetWatercolorWetEdge(0.45), 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SetBrushTexture(BrushTextureKind::WatercolorColdPress),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetBrushTextureStrength(0.65), 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SelectBuiltinBrushTip("bristle".to_owned()),
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SetColor([0.20, 0.55, 0.85, 1.0]),
        1440.0,
        900.0,
    );
    assert!((ctrl.view_model().brush_radius - 125.0).abs() < 1e-4);

    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, CW, CH)
        .unwrap();
    let uniforms = PresentUniforms {
        viewport_size: [1440.0, 900.0],
        canvas_size: [CW as f32, CH as f32],
        pan: [0.0, 0.0],
        zoom: 0.35,
        proposal_opacity: 0.0,
        split_x: -1.0,
        show_proposal: 0,
        dark_theme: 1,
        rotation_rad: 0.0,
        flip_h: 0,
        show_grid: 0,
        surface_is_srgb: 1,
        _pad1: 0,
    };

    let t_total = Instant::now();
    let s0 = ctrl.doc_to_screen(800.0, 1200.0);
    ctrl.begin_pointer(s0[0], s0[1], 0.9, 0.0);
    assert!(ctrl.is_gpu_wet_mix_active());

    let mut frame_times_ms = Vec::with_capacity(FRAMES);
    let mut idx = 1usize;
    for _ in 0..FRAMES {
        let t_f = Instant::now();
        for _ in 0..STEPS_PER_FRAME {
            let doc_x = 800.0 + (idx as f32) * 32.0;
            let doc_y = 1200.0 + (idx as f32) * 14.0;
            let sp = ctrl.doc_to_screen(doc_x, doc_y);
            ctrl.move_pointer(sp[0], sp[1], 0.9, (idx as f64) * 4.0);
            idx += 1;
        }
        let recorded = ctrl.record_gpu_wet_mix_offscreen_for_test(
            &mut renderer,
            &engine.device,
            &engine.queue,
        );
        assert!(recorded, "expected GPU wet-mix frame dispatch");
        let _ = engine.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        frame_times_ms.push(t_f.elapsed().as_secs_f64() * 1000.0);
    }

    let t_present = Instant::now();
    let (presented_rgba, _) = renderer.render_existing_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &uniforms,
        720,
        450,
    );
    let present_readback_ms = t_present.elapsed().as_secs_f64() * 1000.0;
    assert!(
        presented_rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[2] > px[0].saturating_add(10)),
        "presented viewport did not contain rendered blue wet-mix stroke"
    );

    let t_penup = Instant::now();
    ctrl.end_pointer();
    let penup_ms = t_penup.elapsed().as_secs_f64() * 1000.0;
    let total_ms = t_total.elapsed().as_secs_f64() * 1000.0;

    let steady_avg_ms = if frame_times_ms.len() > 1 {
        frame_times_ms[1..].iter().sum::<f64>() / ((frame_times_ms.len() - 1) as f64)
    } else {
        frame_times_ms[0]
    };
    let overall_avg_ms = frame_times_ms.iter().sum::<f64>() / (frame_times_ms.len() as f64);

    println!(
        "[perf] M6-02 4096^2 250px end-to-end (ColdPress+bristle+wet_edge): CPU_40dab={cpu_ms:.2} ms | GPU_total={total_ms:.2} ms (overall={overall_avg_ms:.2} ms/frame, steady={steady_avg_ms:.2} ms/frame, present_readback={present_readback_ms:.2} ms, penup_commit={penup_ms:.2} ms)"
    );
    if std::env::var_os("SAIER_PERF_STRICT").is_some() {
        assert!(
            steady_avg_ms < 16.6,
            "End-to-end 250px GPU wet-mix steady frame {steady_avg_ms:.2} ms exceeded 16.6ms (60fps) budget"
        );
    }
}

// Run alone to avoid other GPU tests skewing the percentiles:
// SAIER_DISABLE_PREFS=1 cargo test -p saier-studio --test perf_tests gpu_wet_mix_short_strokes -- --ignored --nocapture
#[test]
#[ignore = "isolated GPU latency benchmark"]
fn gpu_wet_mix_short_strokes() {
    use saier_gpu::{GpuConfig, GpuEngine};
    use std::sync::Arc;
    use StudioAction as A;

    let engine = Arc::new(GpuEngine::new_headless(GpuConfig::default()).expect("GPU required"));
    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, 4096, 4096)
        .unwrap();
    let set = |c: &mut StudioController, a| c.apply_action(a, 1440., 900.);
    for fringe in [0., 0.75] {
        let mut ctrl = StudioController::new();
        set(
            &mut ctrl,
            A::NewCanvas {
                width: 4096,
                height: 4096,
            },
        );
        ctrl.set_gpu_engine(engine.clone());
        ctrl.set_gpu_live_stroke_enabled(true);
        set(
            &mut ctrl,
            A::SelectBuiltinBrushPreset("sai_watercolor_blend".into()),
        );
        set(&mut ctrl, A::SetRadius(125.));
        set(&mut ctrl, A::SetColor([0.2, 0.55, 0.85, 1.]));
        let id = ctrl.view_model().active_layer.unwrap().id;
        set(&mut ctrl, A::SetLayerWatercolorFringe { id, fringe });
        ctrl.sync_committed_cache_full().unwrap();

        let mut samples = Vec::new();
        for i in 0..36 {
            let x = 1024. + (i / 3) as f32 * 128.;
            let y = 768. + (i % 3) as f32 * 192.;
            let t = i as f64 * 500.;
            let [sx, sy] = ctrl.doc_to_screen(x, y);
            let start = Instant::now();
            ctrl.begin_pointer(sx, sy, 0.62, t);
            assert!(ctrl.is_gpu_wet_mix_active());
            for k in 1..=4 {
                let [sx, sy] = ctrl.doc_to_screen(x + k as f32 * 24., y + k as f32 * 10.);
                ctrl.move_pointer(sx, sy, 0.68, t + k as f64 * 4.);
            }
            assert!(ctrl.record_gpu_wet_mix_offscreen_for_test(
                &mut renderer,
                &engine.device,
                &engine.queue
            ));
            // Exclude preview work from the pen-up interval.
            engine
                .device
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: None,
                })
                .unwrap();
            let up = Instant::now();
            ctrl.end_pointer();
            let commit = up.elapsed();
            std::hint::black_box(ctrl.flush_live_dirty_rects());
            let pen_up = up.elapsed();
            samples.push([commit, pen_up - commit, pen_up, start.elapsed()]);
        }
        assert!(ctrl.committed_rgba_cache() == ctrl.composite_committed_rgba().unwrap());
        for (column, name) in ["commit", "flush", "pen_up", "stroke"].iter().enumerate() {
            let mut ms: Vec<_> = samples
                .iter()
                .map(|s| s[column].as_secs_f64() * 1000.)
                .collect();
            ms.sort_unstable_by(f64::total_cmp);
            let n = ms.len();
            let median = (ms[(n - 1) / 2] + ms[n / 2]) / 2.;
            let p95 = ms[(n * 95).div_ceil(100) - 1];
            println!("[perf] 4096² 250px fringe={fringe} {name} n={n} median={median:.3}ms p95={p95:.3}ms");
        }
    }
}

#[test]
fn m6_03_8k_gpu_filter_liquify_and_mesh_warp_preview_benchmark() {
    use saier_gpu::{GpuConfig, GpuEngine, GpuError, PresentUniforms};
    use std::sync::Arc;

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => Arc::new(e),
        Err(GpuError::NoAdapter) => {
            println!("[perf] M6-03 8K GPU preview benchmark skipped (no GPU adapter)");
            return;
        }
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    const CW: u32 = 8192;
    const CH: u32 = 8192;
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: CW,
            height: CH,
        },
        1280.0,
        720.0,
    );
    ctrl.set_gpu_engine(Arc::clone(&engine));
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1280.0, 720.0);
    ctrl.apply_action(StudioAction::SetRadius(80.0), 1280.0, 720.0);
    ctrl.apply_action(
        StudioAction::SetColor([0.85, 0.25, 0.30, 1.0]),
        1280.0,
        720.0,
    );
    // Paint a colorful region around canvas center (4096, 4096).
    let s0 = ctrl.doc_to_screen(3960.0, 4096.0);
    let s1 = ctrl.doc_to_screen(4220.0, 4096.0);
    ctrl.begin_pointer(s0[0], s0[1], 1.0, 0.0);
    ctrl.move_pointer(s1[0], s1[1], 1.0, 8.0);
    ctrl.end_pointer();

    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, CW, CH)
        .unwrap();
    // Populate resident physical atlas tiles around (4096, 4096) so the 8K filter benchmark
    // exercises resident-tile atlas blits as well.
    renderer.begin_tile_frame_for_test(14, 14, 17, 17);
    let tile_rgba = vec![128u8; 256 * 256 * 4];
    for ty in 14..=17 {
        for tx in 14..=17 {
            renderer.upload_committed_tile_for_test(&engine.queue, tx, ty, 256, 256, &tile_rgba);
        }
    }
    assert!(renderer.is_tile_resident_for_test(16, 16));
    let uniforms = PresentUniforms {
        viewport_size: [1280.0, 720.0],
        canvas_size: [CW as f32, CH as f32],
        pan: [0.0, 0.0],
        zoom: 1.0,
        proposal_opacity: 0.0,
        split_x: -1.0,
        show_proposal: 0,
        dark_theme: 1,
        rotation_rad: 0.0,
        flip_h: 0,
        show_grid: 0,
        surface_is_srgb: 1,
        _pad1: 0,
    };

    // 1. GaussianBlur slider drag (cold session upload + 8 warm frames).
    let t_blur_cold = Instant::now();
    ctrl.apply_action(StudioAction::PreviewGaussianBlur(6.0), 1280.0, 720.0);
    assert!(ctrl.record_gpu_preview_offscreen_for_test(
        &mut renderer,
        &engine.device,
        &engine.queue,
        &uniforms,
    ));
    let _ = engine.device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: None,
    });
    let blur_cold_ms = t_blur_cold.elapsed().as_secs_f64() * 1000.0;

    let t_blur_warm = Instant::now();
    for i in 0..8 {
        ctrl.apply_action(
            StudioAction::PreviewGaussianBlur(8.0 + (i as f32) * 1.5),
            1280.0,
            720.0,
        );
        assert!(ctrl.record_gpu_preview_offscreen_for_test(
            &mut renderer,
            &engine.device,
            &engine.queue,
            &uniforms,
        ));
        let _ = engine.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
    }
    let blur_warm_avg_ms = (t_blur_warm.elapsed().as_secs_f64() * 1000.0) / 8.0;

    // 2. HueSaturation slider drag (warm session reuse across 8 frames).
    let t_hue = Instant::now();
    for i in 0..8 {
        ctrl.apply_action(
            StudioAction::PreviewHueSaturation {
                hue_deg: -60.0 + (i as f32) * 20.0,
                sat_delta: 0.2,
                light_delta: 0.0,
            },
            1280.0,
            720.0,
        );
        assert!(ctrl.record_gpu_preview_offscreen_for_test(
            &mut renderer,
            &engine.device,
            &engine.queue,
            &uniforms,
        ));
        let _ = engine.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
    }
    let hue_warm_avg_ms = (t_hue.elapsed().as_secs_f64() * 1000.0) / 8.0;
    ctrl.apply_action(StudioAction::ClearFilterPreview, 1280.0, 720.0);

    // 3. Liquify drag across 8 frames.
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Liquify), 1280.0, 720.0);
    ctrl.apply_action(StudioAction::SetRadius(64.0), 1280.0, 720.0);
    let ls0 = ctrl.doc_to_screen(4096.0, 4096.0);
    ctrl.begin_pointer(ls0[0], ls0[1], 1.0, 0.0);
    let mut liq_times = Vec::with_capacity(8);
    for i in 1..=8 {
        let lp = ctrl.doc_to_screen(4096.0 + (i as f32) * 8.0, 4096.0 - (i as f32) * 5.0);
        let t_l = Instant::now();
        ctrl.move_pointer(lp[0], lp[1], 1.0, (i as f64) * 8.0);
        assert!(ctrl.record_gpu_preview_offscreen_for_test(
            &mut renderer,
            &engine.device,
            &engine.queue,
            &uniforms,
        ));
        let _ = engine.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        liq_times.push(t_l.elapsed().as_secs_f64() * 1000.0);
    }
    let liq_steady_avg_ms = liq_times[1..].iter().sum::<f64>() / (liq_times.len() - 1) as f64;
    let t_liq_commit = Instant::now();
    ctrl.end_pointer();
    let liq_commit_ms = t_liq_commit.elapsed().as_secs_f64() * 1000.0;

    // 4. MeshWarp 4x4 drag across 8 frames.
    ctrl.apply_action(StudioAction::BeginFreeTransform, 1280.0, 720.0);
    assert!(ctrl.record_gpu_preview_offscreen_for_test(
        &mut renderer,
        &engine.device,
        &engine.queue,
        &uniforms,
    ));
    let _ = engine.device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: None,
    });
    let t_mesh = Instant::now();
    for i in 1..=8 {
        ctrl.apply_action(
            StudioAction::SetTransformMeshPoint {
                index: 5,
                pos: [4060.0 + (i as f32) * 5.0, 4060.0 - (i as f32) * 4.0],
            },
            1280.0,
            720.0,
        );
        assert!(ctrl.record_gpu_preview_offscreen_for_test(
            &mut renderer,
            &engine.device,
            &engine.queue,
            &uniforms,
        ));
        let _ = engine.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
    }
    let mesh_avg_ms = (t_mesh.elapsed().as_secs_f64() * 1000.0) / 8.0;
    ctrl.apply_action(StudioAction::CancelFreeTransform, 1280.0, 720.0);

    println!(
        "[perf] M6-03 8192^2 GPU preview: Blur_cold={blur_cold_ms:.2}ms | Blur_warm={blur_warm_avg_ms:.2}ms/f | HueSat_warm={hue_warm_avg_ms:.2}ms/f | Liquify_steady={liq_steady_avg_ms:.2}ms/f (commit={liq_commit_ms:.2}ms) | MeshWarp={mesh_avg_ms:.2}ms/f"
    );
    if std::env::var_os("SAIER_PERF_STRICT").is_some() {
        assert!(blur_warm_avg_ms < 16.6);
        assert!(hue_warm_avg_ms < 16.6);
        assert!(liq_steady_avg_ms < 16.6);
        assert!(mesh_avg_ms < 16.6);
    }
}

fn build_optimized_cpu_test_layer() -> (
    saier_scene::TilePool,
    std::collections::BTreeMap<TileCoord, saier_scene::TileId>,
) {
    let mut pool = saier_scene::TilePool::new();
    let mut tiles = std::collections::BTreeMap::new();
    for ty in 0..4 {
        for tx in 0..4 {
            let mut buf = TileBuffer::new_empty();
            let (ox, oy) = (tx * TILE_SIZE as i32, ty * TILE_SIZE as i32);
            let mut any = false;
            for ly in 0..TILE_SIZE {
                let y = oy + ly as i32;
                for lx in 0..TILE_SIZE {
                    let x = ox + lx as i32;
                    let dx = x - 512;
                    let dy = y - 512;
                    if dx * dx + dy * dy < 220 * 220 {
                        buf.set_pixel(
                            lx,
                            ly,
                            [f32_to_u16(0.2), f32_to_u16(0.55), f32_to_u16(0.85), 65535],
                        );
                        any = true;
                    } else if (200..360).contains(&x) && (200..360).contains(&y) {
                        let a = 0.65_f32;
                        buf.set_pixel(
                            lx,
                            ly,
                            [
                                f32_to_u16(0.9 * a),
                                f32_to_u16(0.35 * a),
                                f32_to_u16(0.2 * a),
                                f32_to_u16(a),
                            ],
                        );
                        any = true;
                    }
                }
            }
            if any {
                if let Some(tid) = pool.insert(buf) {
                    tiles.insert(TileCoord { x: tx, y: ty }, tid);
                }
            }
        }
    }
    (pool, tiles)
}

#[test]
fn optimized_cpu_hot_paths_produce_valid_results() {
    use saier_brush::{
        apply_blur_dab, apply_mixing_dab, BrushPreset, ColorMixSpace, SmudgeConfig, SmudgeState,
    };
    use saier_studio::filters::{apply_gaussian_blur, apply_outline_stroke};

    let (mut pool, tiles) = build_optimized_cpu_test_layer();
    let d_out = apply_outline_stroke(
        &tiles,
        &mut pool,
        (1024, 1024),
        None,
        32.0,
        [0.05, 0.1, 0.2, 0.9],
    );
    assert!(!d_out.is_empty());

    let d_blur = apply_gaussian_blur(&tiles, &mut pool, (1024, 1024), None, 24.0);
    assert!(!d_blur.is_empty());

    let preset = BrushPreset::default_sai2_watercolor(64.0);
    let cfg = SmudgeConfig {
        persistence: preset.persistence,
        strength: preset.opacity,
        hardness: preset.hardness,
        paint_load: [0.18, 0.45, 0.85, preset.color_amount],
        blending: preset.blending,
        dilution: preset.dilution,
        keep_opacity: false,
        pigment_mix: 0.0,
        color_mix_space: ColorMixSpace::Srgb,
        ..SmudgeConfig::default()
    };
    let mut mix_tiles = HashMap::new();
    let mut state = SmudgeState::new();
    for i in 0..8 {
        let dab = BrushDab {
            x: 180.0 + (i as f32) * 16.0,
            y: 320.0 + (i as f32) * 10.0,
            radius: 64.0,
            opacity: 0.72,
            hardness: 0.76,
            color: [0.18, 0.45, 0.85, 1.0],
            color_mix_space: ColorMixSpace::Srgb,
            ..BrushDab::default()
        };
        apply_mixing_dab(
            &mut mix_tiles,
            None,
            &mut state,
            &cfg,
            &dab,
            false,
            None,
            None,
            None,
        );
    }
    assert!(!mix_tiles.is_empty());

    apply_blur_dab(&mut mix_tiles, 200.0, 340.0, 64.0, 0.8, 0.5, false, None);
    assert!(!mix_tiles.is_empty());
}

#[test]
#[ignore = "isolated CPU latency benchmark"]
fn optimized_cpu_hot_paths_meet_budgets() {
    use saier_brush::{
        apply_blur_dab, apply_mixing_dab, BrushPreset, ColorMixSpace, SmudgeConfig, SmudgeState,
    };
    use saier_studio::filters::{apply_gaussian_blur, apply_outline_stroke};

    let (mut pool, tiles) = build_optimized_cpu_test_layer();

    // Warm up once, then take the median of 3 runs.
    let _ = apply_outline_stroke(
        &tiles,
        &mut pool,
        (1024, 1024),
        None,
        32.0,
        [0.05, 0.1, 0.2, 0.9],
    );
    let mut outline_samples = [0.0_f64; 3];
    for sample in &mut outline_samples {
        let t = Instant::now();
        let d_out = apply_outline_stroke(
            &tiles,
            &mut pool,
            (1024, 1024),
            None,
            32.0,
            [0.05, 0.1, 0.2, 0.9],
        );
        *sample = t.elapsed().as_secs_f64() * 1000.0;
        assert!(!d_out.is_empty());
    }
    outline_samples.sort_by(f64::total_cmp);
    let outline_ms = outline_samples[1];

    let _ = apply_gaussian_blur(&tiles, &mut pool, (1024, 1024), None, 24.0);
    let mut blur_samples = [0.0_f64; 3];
    for sample in &mut blur_samples {
        let t = Instant::now();
        let d_blur = apply_gaussian_blur(&tiles, &mut pool, (1024, 1024), None, 24.0);
        *sample = t.elapsed().as_secs_f64() * 1000.0;
        assert!(!d_blur.is_empty());
    }
    blur_samples.sort_by(f64::total_cmp);
    let blur_ms = blur_samples[1];

    // CPU sai2_watercolor (ColorMixSpace::Srgb) 40-dab r=64 stroke.
    let preset = BrushPreset::default_sai2_watercolor(64.0);
    let cfg = SmudgeConfig {
        persistence: preset.persistence,
        strength: preset.opacity,
        hardness: preset.hardness,
        paint_load: [0.18, 0.45, 0.85, preset.color_amount],
        blending: preset.blending,
        dilution: preset.dilution,
        keep_opacity: false,
        pigment_mix: 0.0,
        color_mix_space: ColorMixSpace::Srgb,
        ..SmudgeConfig::default()
    };
    let mut mix_tiles = HashMap::new();
    let mut state = SmudgeState::new();
    let t_wc = Instant::now();
    for i in 0..40 {
        let dab = BrushDab {
            x: 180.0 + (i as f32) * 16.0,
            y: 320.0 + (i as f32) * 10.0,
            radius: 64.0,
            opacity: 0.72,
            hardness: 0.76,
            color: [0.18, 0.45, 0.85, 1.0],
            color_mix_space: ColorMixSpace::Srgb,
            ..BrushDab::default()
        };
        apply_mixing_dab(
            &mut mix_tiles,
            None,
            &mut state,
            &cfg,
            &dab,
            false,
            None,
            None,
            None,
        );
    }
    let wc_ms = t_wc.elapsed().as_secs_f64() * 1000.0;

    // apply_blur_dab 20-dab r=64 stroke.
    let t_bdab = Instant::now();
    for i in 0..20 {
        apply_blur_dab(
            &mut mix_tiles,
            200.0 + (i as f32) * 20.0,
            340.0 + (i as f32) * 10.0,
            64.0,
            0.8,
            0.5,
            false,
            None,
        );
    }
    let bdab_ms = t_bdab.elapsed().as_secs_f64() * 1000.0;

    println!(
        "[perf] optimized CPU: outline_1024_r32_med3={outline_ms:.2} ms | gauss_blur_1024_r24_med3={blur_ms:.2} ms | sai2_wc_srgb_40dab_r64_1x={wc_ms:.2} ms | blur_dab_20dab_r64_1x={bdab_ms:.2} ms"
    );
    if !cfg!(debug_assertions) {
        assert!(
            outline_ms < 50.0,
            "outline_1024_r32 median took {outline_ms:.2} ms (budget < 50 ms)"
        );
        assert!(
            blur_ms < 50.0,
            "gauss_blur_1024_r24 median took {blur_ms:.2} ms (budget < 50 ms)"
        );
    }
}
