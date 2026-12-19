use std::collections::HashMap;

use bytemuck::Zeroable;
use saier_brush::{
    apply_liquify_dab, apply_mixing_dab, rasterize_dab_into_tile, rasterize_dab_into_tile_with_tip,
    BrushDab, BrushTextureKind, CustomBrushTexture, CustomBrushTip, LiquifyMode, LiquifyParams,
    SmudgeConfig, SmudgeState, DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
};
use saier_gpu::{
    coalesce_overlapping_rects, effective_physical_zoom, gpu_blend_mode_id, mip_dimensions,
    mip_level_count_for_size, propagate_dirty_mip_rect, viewport_samples_nonzero_mip,
    FrameTelemetry, GpuConfig, GpuEngine, GpuError, GpuFilterSpec, GpuLiquifyDab, GpuLiveDab,
    GpuTransformUniformData, PendingLiquifyTile, PresentUniforms, TileAtlasManager,
    PROPOSAL_MODE_RED_BLUE,
};
use saier_scene::{
    compute_tile_bounds, f32_to_u16, linear_to_srgb_f32, srgb_to_linear_f32, u16_to_f32, BlendMode,
    ColorProfile, DocumentSnapshot, NodeContent, NodeId, RectU32, SceneNode, SelectionMask,
    SemanticMeta, TileBuffer, TileCoord, TileId, TilePool, DEFAULT_WATERCOLOR_FRINGE_RADIUS,
    TILE_SIZE,
};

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
    let gpu_bin = engine
        .try_dispatch_brush_dabs_on_tile(
            &TileBuffer::new_empty(),
            coord,
            &[binary_dab],
            false,
            false,
        )
        .expect("WGSL compute binary dab dispatch");
    let mut cpu_bin = TileBuffer::new_empty();
    rasterize_dab_into_tile(&mut cpu_bin, coord, &binary_dab, false, false);
    assert_tile_parity(&cpu_bin, &gpu_bin, 256, "binary_dab");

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

    // M6-02: Verify procedural textures, elliptical rotation, wet_edge, dilution,
    // custom paper grain, custom bitmap tips, and multi-tile batched compute dispatch.
    for tex_kind in [
        BrushTextureKind::PaperGrain,
        BrushTextureKind::WatercolorColdPress,
        BrushTextureKind::CanvasWeave,
        BrushTextureKind::CharcoalGrain,
    ] {
        let dab = BrushDab {
            x: 128.0,
            y: 128.0,
            radius: 36.0,
            opacity: 0.85,
            hardness: 0.55,
            color: [0.35, 0.55, 0.25, 1.0],
            texture_kind: tex_kind,
            texture_strength: 0.78,
            texture_scale: 1.15,
            texture_edge_only: 0.45,
            roundness: 0.52,
            rotation: 0.68,
            wet_edge: 0.55,
            dilution: 0.15,
            binary_mode: false,
            ..BrushDab::default()
        };
        let mut cpu_tex = TileBuffer::new_empty();
        rasterize_dab_into_tile_with_tip(&mut cpu_tex, coord, &dab, false, false, None, None, None);
        let gpu_tex = engine
            .try_dispatch_brush_dabs_on_tile(&TileBuffer::new_empty(), coord, &[dab], false, false)
            .expect("textured/elliptical GPU compute dispatch");
        assert_tile_parity(&cpu_tex, &gpu_tex, 512, &format!("{tex_kind:?}"));
    }

    let custom_paper = CustomBrushTexture::new(
        "checker-grain",
        8,
        8,
        (0..64)
            .map(|i| {
                if ((i / 8) + (i % 8)) % 2 == 0 {
                    230
                } else {
                    90
                }
            })
            .collect(),
    )
    .unwrap();
    for tip_id in ["bristle", "flat_bristle"] {
        let tip = CustomBrushTip::builtin_by_id(tip_id).unwrap();
        let dabs_multi = [
            BrushDab {
                x: 245.0,
                y: 128.0,
                radius: 34.0,
                opacity: 0.80,
                hardness: 0.5,
                color: [0.85, 0.25, 0.15, 1.0],
                texture_kind: BrushTextureKind::PaperGrain,
                texture_strength: 0.6,
                texture_scale: 1.0,
                texture_edge_only: 0.3,
                roundness: 0.65,
                rotation: 0.42,
                wet_edge: 0.35,
                dilution: 0.1,
                binary_mode: false,
                ..BrushDab::default()
            },
            BrushDab {
                x: 262.0,
                y: 132.0,
                radius: 32.0,
                opacity: 0.75,
                hardness: 0.5,
                color: [0.15, 0.35, 0.85, 1.0],
                texture_kind: BrushTextureKind::PaperGrain,
                texture_strength: 0.6,
                texture_scale: 1.0,
                texture_edge_only: 0.3,
                roundness: 0.65,
                rotation: 0.42,
                wet_edge: 0.35,
                dilution: 0.1,
                binary_mode: false,
                ..BrushDab::default()
            },
        ];
        let coord0 = TileCoord { x: 0, y: 0 };
        let coord1 = TileCoord { x: 1, y: 0 };
        let mut cpu_t0 = TileBuffer::new_empty();
        let mut cpu_t1 = TileBuffer::new_empty();
        for dab in &dabs_multi {
            rasterize_dab_into_tile_with_tip(
                &mut cpu_t0,
                coord0,
                dab,
                false,
                false,
                None,
                Some(&custom_paper),
                Some(&tip),
            );
            rasterize_dab_into_tile_with_tip(
                &mut cpu_t1,
                coord1,
                dab,
                false,
                false,
                None,
                Some(&custom_paper),
                Some(&tip),
            );
        }
        let gpu_batch = engine
            .dispatch_brush_dabs_on_tiles_batch(
                &[
                    (coord0, TileBuffer::new_empty()),
                    (coord1, TileBuffer::new_empty()),
                ],
                &dabs_multi,
                false,
                false,
                Some(&custom_paper),
                Some(&tip),
            )
            .expect("batched custom tip+paper GPU dispatch");
        assert_tile_parity(&cpu_t0, &gpu_batch[0].1, 512, &format!("{tip_id}_t0"));
        assert_tile_parity(&cpu_t1, &gpu_batch[1].1, 512, &format!("{tip_id}_t1"));
    }
}

fn assert_tile_parity(cpu: &TileBuffer, gpu: &TileBuffer, max_tol: i32, label: &str) {
    let mut max_diff = 0i32;
    let mut worst = (0u32, 0u32, [0u16; 4], [0u16; 4]);
    for y in 0..TILE_SIZE {
        for x in 0..TILE_SIZE {
            let c = cpu.get_pixel(x, y);
            let g = gpu.get_pixel(x, y);
            for ch in 0..4 {
                let d = (i32::from(c[ch]) - i32::from(g[ch])).abs();
                if d > max_diff {
                    max_diff = d;
                    worst = (x, y, c, g);
                }
            }
        }
    }
    assert!(
        max_diff <= max_tol,
        "[{label}] GPU/CPU parity diff {max_diff} > {max_tol} at ({}, {}): cpu={:?} gpu={:?}",
        worst.0,
        worst.1,
        worst.2,
        worst.3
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
        let mut tiled_renderer = engine.create_present_renderer(fmt, limit + 1, 512).unwrap();
        assert!(tiled_renderer.is_tiled_atlas_mode());
        assert!(tiled_renderer
            .resize_canvas_for_test(&engine.device, &engine.queue, limit + 1024, 512)
            .unwrap());
        assert!(matches!(
            engine.create_present_renderer(fmt, saier_gpu::MAX_TILED_CANVAS_DIM + 1, 512),
            Err(GpuError::CanvasDimensionsExceedDeviceLimit { .. })
        ));
        assert!(matches!(
            renderer.resize_canvas_for_test(
                &engine.device,
                &engine.queue,
                saier_gpu::MAX_TILED_CANVAS_DIM + 1,
                512,
            ),
            Err(GpuError::CanvasDimensionsExceedDeviceLimit { .. })
        ));
        assert!(renderer.mip_level_count() >= 10);
    }
}

fn centered_uniforms(
    cw: u32,
    ch: u32,
    vw: u32,
    vh: u32,
    zoom: f32,
    rotation_rad: f32,
) -> PresentUniforms {
    PresentUniforms {
        viewport_size: [vw as f32, vh as f32],
        canvas_size: [cw as f32, ch as f32],
        pan: [
            vw as f32 * 0.5 - cw as f32 * 0.5 * zoom,
            vh as f32 * 0.5 - ch as f32 * 0.5 * zoom,
        ],
        zoom,
        proposal_opacity: 0.0,
        split_x: -1.0,
        show_proposal: 0,
        dark_theme: 0,
        rotation_rad,
        flip_h: 0,
        show_grid: 0,
        surface_is_srgb: 1,
        _pad1: 0,
    }
}

fn doc_to_screen(doc_x: f32, doc_y: f32, uniforms: &PresentUniforms) -> (f32, f32) {
    let cx_doc = uniforms.canvas_size[0] * 0.5;
    let cy_doc = uniforms.canvas_size[1] * 0.5;
    let ux = doc_x - cx_doc;
    let uy = doc_y - cy_doc;
    let (s, c) = uniforms.rotation_rad.sin_cos();
    let dx = ux * c - uy * s;
    let dy = ux * s + uy * c;
    (
        uniforms.pan[0] + cx_doc * uniforms.zoom + dx * uniforms.zoom,
        uniforms.pan[1] + cy_doc * uniforms.zoom + dy * uniforms.zoom,
    )
}

#[test]
fn mipmap_dimensions_and_dirty_rect_propagation_exact() {
    assert_eq!(mip_level_count_for_size(1, 1), 1);
    assert_eq!(mip_level_count_for_size(4096, 4096), 13);
    assert_eq!(mip_level_count_for_size(301, 195), 9);

    assert_eq!(mip_dimensions(301, 195, 0), (301, 195));
    assert_eq!(mip_dimensions(301, 195, 1), (150, 97));
    assert_eq!(mip_dimensions(301, 195, 8), (1, 1));

    assert_eq!(
        propagate_dirty_mip_rect([10, 20, 30, 40], 256, 256, 128, 128),
        [5, 10, 15, 20]
    );
    assert_eq!(
        propagate_dirty_mip_rect([0, 0, 1, 1], 5, 5, 2, 2),
        [0, 0, 1, 1]
    );
    assert_eq!(
        propagate_dirty_mip_rect([4, 4, 5, 5], 5, 5, 2, 2),
        [1, 1, 2, 2]
    );
}

#[test]
fn minified_and_rotated_thin_lineart_stays_continuous() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let cw = 256u32;
    let ch = 256u32;
    let mut canvas = vec![255u8; (cw * ch * 4) as usize];
    for i in 24..232u32 {
        let idx = ((i * cw + i) * 4) as usize;
        canvas[idx] = 0;
        canvas[idx + 1] = 0;
        canvas[idx + 2] = 0;
        canvas[idx + 3] = 255;
    }

    let cases = [
        (0.25_f32, 0.0_f32),
        (0.33_f32, 0.0_f32),
        (0.50_f32, 0.0_f32),
        (0.66_f32, 0.0_f32),
        (0.50_f32, 15.0_f32.to_radians()),
        (0.50_f32, 45.0_f32.to_radians()),
    ];

    for fmt in [
        wgpu::TextureFormat::Bgra8UnormSrgb,
        wgpu::TextureFormat::Bgra8Unorm,
    ] {
        let mut renderer = engine.create_present_renderer(fmt, cw, ch).unwrap();
        for &(zoom, rot) in &cases {
            let vw = 256u32;
            let vh = 256u32;
            let uniforms = centered_uniforms(cw, ch, vw, vh, zoom, rot);
            let (out, _) = renderer.render_committed_offscreen_for_test(
                &engine.device,
                &engine.queue,
                &canvas,
                None,
                &uniforms,
                vw,
                vh,
            );

            for step in 0..=80 {
                let d = 32.0 + (step as f32 / 80.0) * 192.0;
                let (sx, sy) = doc_to_screen(d, d, &uniforms);
                let cx = sx.round() as i32;
                let cy = sy.round() as i32;
                let mut min_luma = 255u8;
                for oy in -1..=1 {
                    for ox in -1..=1 {
                        let px = (cx + ox).clamp(0, vw as i32 - 1) as u32;
                        let py = (cy + oy).clamp(0, vh as i32 - 1) as u32;
                        let idx = ((py * vw + px) * 4) as usize;
                        min_luma = min_luma.min(out[idx]);
                    }
                }
                assert!(
                    min_luma < 248,
                    "broken lineart gap at fmt={fmt:?} zoom={zoom} rot={rot} step={step} min_luma={min_luma}"
                );
            }
        }
    }
}

#[test]
fn incremental_dirty_subrect_mipmap_matches_full_upload() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let cw = 256u32;
    let ch = 256u32;
    let mut base = vec![245u8; (cw * ch * 4) as usize];
    for y in 0..ch {
        for x in 0..cw {
            let idx = ((y * cw + x) * 4) as usize;
            base[idx + 3] = 255;
            if x == y {
                base[idx] = 20;
                base[idx + 1] = 20;
                base[idx + 2] = 20;
            }
        }
    }

    let (sx, sy, sw, sh) = (96u32, 80u32, 64u32, 64u32);
    let mut sub = vec![0u8; (sw * sh * 4) as usize];
    let mut updated = base.clone();
    for ly in 0..sh {
        for lx in 0..sw {
            let r = ((lx * 4) % 256) as u8;
            let g = ((ly * 4) % 256) as u8;
            let b = if (lx + ly) % 8 < 2 { 25 } else { 200 };
            let sub_idx = ((ly * sw + lx) * 4) as usize;
            sub[sub_idx..sub_idx + 4].copy_from_slice(&[r, g, b, 255]);
            let full_idx = (((sy + ly) * cw + (sx + lx)) * 4) as usize;
            updated[full_idx..full_idx + 4].copy_from_slice(&[r, g, b, 255]);
        }
    }

    let uniforms = centered_uniforms(cw, ch, 128, 128, 0.25, 0.0);

    let mut r_inc = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, cw, ch)
        .unwrap();
    let (out_inc, _) = r_inc.render_committed_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &base,
        Some((sx, sy, sw, sh, &sub)),
        &uniforms,
        128,
        128,
    );

    let mut r_full = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, cw, ch)
        .unwrap();
    let (out_full, _) = r_full.render_committed_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &updated,
        None,
        &uniforms,
        128,
        128,
    );

    let max_diff = out_inc
        .iter()
        .zip(out_full.iter())
        .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
        .max()
        .unwrap_or(0);
    assert!(
        max_diff <= 1,
        "incremental mipmap update differed from full upload by max_diff={max_diff}"
    );
}

#[test]
fn npot_canvas_and_transparent_edges_are_halo_free() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    // Part A: Odd NPOT solid color remains uniform at zoom = 0.25 (no border darkening).
    let npot_w = 301u32;
    let npot_h = 195u32;
    let mut solid = Vec::with_capacity((npot_w * npot_h * 4) as usize);
    for _ in 0..(npot_w * npot_h) {
        solid.extend_from_slice(&[90, 140, 210, 255]);
    }
    let mut npot_renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, npot_w, npot_h)
        .unwrap();
    let (npot_out, _) = npot_renderer.render_committed_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &solid,
        None,
        &centered_uniforms(npot_w, npot_h, 128, 128, 0.25, 0.0),
        128,
        128,
    );
    let center = ((64 * 128 + 64) * 4) as usize;
    let ref_px = &npot_out[center..center + 3];
    for y in 48..80u32 {
        for x in 34..94u32 {
            let idx = ((y * 128 + x) * 4) as usize;
            for ch in 0..3 {
                let diff = (i32::from(npot_out[idx + ch]) - i32::from(ref_px[ch])).abs();
                assert!(
                    diff <= 2,
                    "NPOT minification color drift at ({x},{y}) ch={ch}: got {} vs ref {}",
                    npot_out[idx + ch],
                    ref_px[ch]
                );
            }
        }
    }

    // Part B: Opaque black next to transparent white (255,255,255,0) produces zero white halo.
    let cw = 256u32;
    let ch = 256u32;
    let mut seam = vec![0u8; (cw * ch * 4) as usize];
    for y in 0..ch {
        for x in 0..cw {
            let idx = ((y * cw + x) * 4) as usize;
            if x < 128 {
                seam[idx..idx + 4].copy_from_slice(&[0, 0, 0, 255]);
            } else {
                seam[idx..idx + 4].copy_from_slice(&[255, 255, 255, 0]);
            }
        }
    }
    let mut seam_renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, cw, ch)
        .unwrap();
    let (seam_out, _) = seam_renderer.render_committed_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &seam,
        None,
        &centered_uniforms(cw, ch, 128, 128, 0.25, 0.0),
        128,
        128,
    );
    // Checkerboard bright square in sRGB is <= 246; no pixel near the seam may brighten above it.
    for y in 40..88u32 {
        for x in 60..68u32 {
            let idx = ((y * 128 + x) * 4) as usize;
            assert!(
                seam_out[idx] <= 246,
                "transparent-white halo detected at ({x},{y}): r={}",
                seam_out[idx]
            );
        }
    }

    // Part C: Opaque white next to transparent black (0,0,0,0) produces zero dark fringe
    // across both sRGB and linear/unorm surface formats at 0.5 and 0.25 zoom.
    let mut white_seam = vec![0u8; (cw * ch * 4) as usize];
    for y in 0..ch {
        for x in 0..cw {
            let idx = ((y * cw + x) * 4) as usize;
            if x < 128 {
                white_seam[idx..idx + 4].copy_from_slice(&[255, 255, 255, 255]);
            } else {
                white_seam[idx..idx + 4].copy_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    for (fmt, min_checker_r) in [
        (wgpu::TextureFormat::Bgra8UnormSrgb, 235u8),
        (wgpu::TextureFormat::Bgra8Unorm, 213u8),
    ] {
        let mut r = engine.create_present_renderer(fmt, cw, ch).unwrap();
        for zoom in [0.5_f32, 0.25_f32] {
            let (out, _) = r.render_committed_offscreen_for_test(
                &engine.device,
                &engine.queue,
                &white_seam,
                None,
                &centered_uniforms(cw, ch, 128, 128, zoom, 0.0),
                128,
                128,
            );
            for y in 40..88u32 {
                for x in 60..68u32 {
                    let idx = ((y * 128 + x) * 4) as usize;
                    assert!(
                        out[idx] >= min_checker_r,
                        "dark transparent-black fringe at fmt={fmt:?} zoom={zoom} ({x},{y}): r={} < {min_checker_r}",
                        out[idx]
                    );
                }
            }
        }
    }
}

#[test]
fn retina_2x_physical_zoom_preserves_pixel_aligned_crispness() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let cw = 256u32;
    let ch = 256u32;
    let mut canvas = vec![255u8; (cw * ch * 4) as usize];
    let p_idx = ((128 * cw + 128) * 4) as usize;
    canvas[p_idx..p_idx + 4].copy_from_slice(&[255, 0, 0, 255]);

    // 2x Retina: logical viewport 128x128 @ zoom 0.5 renders to physical 256x256 (1:1 physical texels).
    let uniforms = centered_uniforms(cw, ch, 128, 128, 0.5, 0.0);
    assert!((effective_physical_zoom(&uniforms, 256, 256) - 1.0).abs() < 1e-4);

    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, cw, ch)
        .unwrap();
    let (out, _) = renderer.render_committed_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &canvas,
        None,
        &uniforms,
        256,
        256,
    );
    assert_eq!(&out[p_idx..p_idx + 3], &[255, 0, 0]);
    let neighbor_idx = ((128 * cw + 127) * 4) as usize;
    assert_eq!(&out[neighbor_idx..neighbor_idx + 3], &[255, 255, 255]);
    assert!(renderer.has_pending_dirty_mips());
}

#[test]
fn disjoint_dirty_rects_preserved_and_deferred_at_high_zoom() {
    let mut rects = vec![
        [0, 0, 16, 16],
        [4000, 0, 4016, 16],
        [0, 4000, 16, 4016],
        [4000, 4000, 4016, 4016],
    ];
    coalesce_overlapping_rects(&mut rects);
    assert_eq!(rects.len(), 4);

    let mut touching = vec![[0, 0, 16, 16], [16, 0, 32, 16], [100, 100, 116, 116]];
    coalesce_overlapping_rects(&mut touching);
    assert_eq!(touching.len(), 2);
    assert!(touching.contains(&[0, 0, 32, 16]));

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let cw = 256u32;
    let ch = 256u32;
    let base = vec![240u8; (cw * ch * 4) as usize];
    let mut sub = vec![0u8; (64 * 64 * 4) as usize];
    let mut updated = base.clone();
    for ly in 0..64u32 {
        for lx in 0..64u32 {
            let px = [20u8, ((lx * 4) % 255) as u8, 180u8, 255u8];
            let s_idx = ((ly * 64 + lx) * 4) as usize;
            sub[s_idx..s_idx + 4].copy_from_slice(&px);
            let f_idx = (((80 + ly) * cw + (96 + lx)) * 4) as usize;
            updated[f_idx..f_idx + 4].copy_from_slice(&px);
        }
    }

    let mut r_def = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, cw, ch)
        .unwrap();
    // Present at 1.0 and 0.90 physical zoom -> mip regeneration must stay deferred (LOD <= 0).
    let u_100 = centered_uniforms(cw, ch, 256, 256, 1.0, 0.0);
    assert!(!viewport_samples_nonzero_mip(&u_100, 256, 256));
    let _ = r_def.render_committed_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &base,
        Some((96, 80, 64, 64, &sub)),
        &u_100,
        256,
        256,
    );
    assert!(r_def.has_pending_dirty_mips());

    let u_90 = centered_uniforms(cw, ch, 256, 256, 0.90, 0.0);
    assert!(!viewport_samples_nonzero_mip(&u_90, 256, 256));
    let _ =
        r_def.render_existing_offscreen_for_test(&engine.device, &engine.queue, &u_90, 256, 256);
    assert!(r_def.has_pending_dirty_mips());

    // Now zoom out to 0.25 -> pending mips must flush and match full upload.
    let u_25 = centered_uniforms(cw, ch, 128, 128, 0.25, 0.0);
    assert!(viewport_samples_nonzero_mip(&u_25, 128, 128));
    let (out_def, _) =
        r_def.render_existing_offscreen_for_test(&engine.device, &engine.queue, &u_25, 128, 128);
    assert!(!r_def.has_pending_dirty_mips());

    let mut r_full = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, cw, ch)
        .unwrap();
    let (out_full, _) = r_full.render_committed_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &updated,
        None,
        &centered_uniforms(cw, ch, 128, 128, 0.25, 0.0),
        128,
        128,
    );
    let max_diff = out_def
        .iter()
        .zip(out_full.iter())
        .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
        .max()
        .unwrap_or(0);
    assert!(
        max_diff <= 1,
        "deferred mipmap flush differed from full upload by {max_diff}"
    );
}

#[test]
fn live_stroke_matches_committed_sharpness_at_high_zoom() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let cw = 64u32;
    let ch = 64u32;
    let canvas = vec![255u8; (cw * ch * 4) as usize];
    let dab = GpuLiveDab {
        x: 32.5,
        y: 32.5,
        radius: 0.5,
        opacity: 1.0,
        hardness: 0.99,
        r: 1.0,
        g: 0.0,
        b: 0.0,
        ..GpuLiveDab::default()
    };

    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, cw, ch)
        .unwrap();
    let out_4x = renderer.render_live_dab_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &canvas,
        &[dab],
        &centered_uniforms(cw, ch, 256, 256, 4.0, 0.0),
        256,
        256,
    );

    // Magnified texel (32,32) interior [129..131, 129..131] must stay crisp red without bilinear blur.
    for sy in 129..131u32 {
        for sx in 129..131u32 {
            let idx = ((sy * 256 + sx) * 4) as usize;
            assert_eq!(
                &out_4x[idx..idx + 3],
                &[255, 0, 0],
                "live stroke blurred at ({sx},{sy}) at 4x zoom"
            );
        }
    }
}

#[test]
fn live_stroke_matches_committed_minification_at_low_zoom() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let cw = 256u32;
    let ch = 256u32;
    let canvas = vec![255u8; (cw * ch * 4) as usize];
    let dabs: Vec<GpuLiveDab> = (24..232u32)
        .map(|i| GpuLiveDab {
            x: i as f32 + 0.5,
            y: i as f32 + 0.5,
            radius: 0.5,
            opacity: 1.0,
            hardness: 0.9,
            r: 0.0,
            g: 0.0,
            b: 0.0,
            ..GpuLiveDab::default()
        })
        .collect();

    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, cw, ch)
        .unwrap();
    let vw = 128u32;
    let vh = 128u32;
    let uniforms = centered_uniforms(cw, ch, vw, vh, 0.25, 0.0);
    let out = renderer.render_live_dab_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &canvas,
        &dabs,
        &uniforms,
        vw,
        vh,
    );
    assert!(!renderer.has_pending_dirty_mips());

    for step in 0..=60 {
        let d = 32.0 + (step as f32 / 60.0) * 192.0;
        let (sx, sy) = doc_to_screen(d, d, &uniforms);
        let cx = sx.round() as i32;
        let cy = sy.round() as i32;
        let mut min_luma = 255u8;
        for oy in -1..=1 {
            for ox in -1..=1 {
                let px = (cx + ox).clamp(0, vw as i32 - 1) as u32;
                let py = (cy + oy).clamp(0, vh as i32 - 1) as u32;
                min_luma = min_luma.min(out[((py * vw + px) * 4) as usize]);
            }
        }
        assert!(
            min_luma < 248,
            "thin live stroke disappeared at 0.25 zoom step={step} min_luma={min_luma}"
        );
    }
}

#[test]
fn four_k_thin_diagonal_and_45deg_rotation_stay_continuous() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let cw = 4096u32;
    let ch = 4096u32;
    let mut canvas = vec![255u8; (cw * ch * 4) as usize];
    for i in 128..3968u32 {
        let idx = ((i * cw + i) * 4) as usize;
        canvas[idx] = 0;
        canvas[idx + 1] = 0;
        canvas[idx + 2] = 0;
        canvas[idx + 3] = 255;
    }

    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, cw, ch)
        .unwrap();
    let vw = 1024u32;
    let vh = 1024u32;
    let cases = [
        (0.25_f32, 0.0_f32),
        (0.33_f32, 0.0_f32),
        (0.50_f32, 0.0_f32),
        (0.66_f32, 0.0_f32),
        (0.25_f32, 15.0_f32.to_radians()),
        (0.25_f32, 45.0_f32.to_radians()),
    ];

    for (idx_case, &(zoom, rot)) in cases.iter().enumerate() {
        let uniforms = centered_uniforms(cw, ch, vw, vh, zoom, rot);
        let (out, _) = if idx_case == 0 {
            renderer.render_committed_offscreen_for_test(
                &engine.device,
                &engine.queue,
                &canvas,
                None,
                &uniforms,
                vw,
                vh,
            )
        } else {
            renderer.render_existing_offscreen_for_test(
                &engine.device,
                &engine.queue,
                &uniforms,
                vw,
                vh,
            )
        };
        for step in 0..=80 {
            let d = 1750.0 + (step as f32 / 80.0) * 600.0;
            let (sx, sy) = doc_to_screen(d, d, &uniforms);
            let cx = sx.round() as i32;
            let cy = sy.round() as i32;
            let mut min_luma = 255u8;
            for oy in -1..=1 {
                for ox in -1..=1 {
                    let px = (cx + ox).clamp(0, vw as i32 - 1) as u32;
                    let py = (cy + oy).clamp(0, vh as i32 - 1) as u32;
                    min_luma = min_luma.min(out[((py * vw + px) * 4) as usize]);
                }
            }
            assert!(
                min_luma < 248,
                "4K lineart gap at zoom={zoom} rot={rot} step={step} min_luma={min_luma}"
            );
        }
    }
}

#[test]
fn one_to_one_and_zoomed_in_views_stay_crisp() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let cw = 64u32;
    let ch = 64u32;
    let mut canvas = vec![255u8; (cw * ch * 4) as usize];
    let p_idx = ((32 * cw + 32) * 4) as usize;
    canvas[p_idx..p_idx + 4].copy_from_slice(&[255, 0, 0, 255]);

    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, cw, ch)
        .unwrap();

    let (out_1x, _) = renderer.render_committed_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &canvas,
        None,
        &centered_uniforms(cw, ch, 64, 64, 1.0, 0.0),
        64,
        64,
    );
    assert_eq!(&out_1x[p_idx..p_idx + 3], &[255, 0, 0]);
    let neighbor_idx = ((32 * cw + 31) * 4) as usize;
    assert_eq!(&out_1x[neighbor_idx..neighbor_idx + 3], &[255, 255, 255]);

    let (out_4x, _) = renderer.render_committed_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &canvas,
        None,
        &centered_uniforms(cw, ch, 256, 256, 4.0, 0.0),
        256,
        256,
    );
    // Texel (32,32) at 4x zoom spans [128..132, 128..132]; its interior pixels must remain crisp red.
    for sy in 129..131u32 {
        for sx in 129..131u32 {
            let idx = ((sy * 256 + sx) * 4) as usize;
            assert_eq!(&out_4x[idx..idx + 3], &[255, 0, 0]);
        }
    }
}

#[test]
fn dirty_subrect_mipmap_update_4k_smoke() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let cw = 4096u32;
    let ch = 4096u32;
    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, cw, ch)
        .unwrap();
    assert_eq!(renderer.mip_level_count(), 13);

    let base = vec![255u8; (cw * ch * 4) as usize];
    let mut sub = Vec::with_capacity((128 * 128 * 4) as usize);
    for _ in 0..(128 * 128) {
        sub.extend_from_slice(&[32, 32, 32, 255]);
    }
    let uniforms = centered_uniforms(cw, ch, 1024, 1024, 0.25, 0.0);

    let (out, elapsed_ms) = renderer.render_committed_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &base,
        Some((1024, 1024, 128, 128, &sub)),
        &uniforms,
        1024,
        1024,
    );
    assert_eq!(out.len(), (1024 * 1024 * 4) as usize);
    let center_idx = ((272 * 1024 + 272) * 4) as usize;
    assert!(out[center_idx] < 120);
    let amortized_mip_ms = renderer.benchmark_incremental_mipmap_ms_for_test(
        &engine.device,
        &engine.queue,
        128,
        128,
        20,
    );
    println!("[perf] 4K amortized incremental 128x128 mipmap: {amortized_mip_ms:.3} ms");
    println!("[perf] 4K incremental 128x128 mipmap+present+readback: {elapsed_ms:.2} ms");
}

#[test]
fn visible_tile_range_handles_pan_zoom_rotation_flip() {
    let cw = 10_000;
    let ch = 10_000;
    // Zoomed 1:1 onto top-left tile corner.
    let top_left = PresentUniforms {
        viewport_size: [512.0, 512.0],
        canvas_size: [cw as f32, ch as f32],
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
    assert_eq!(
        saier_gpu::visible_tile_range(&top_left, cw, ch, 0),
        Some((0, 0, 1, 1))
    );

    // Horizontally flipped + 45 deg rotated around canvas center includes center tile (19, 19).
    let rotated = PresentUniforms {
        pan: [512.0 * 0.5 - 5000.0, 512.0 * 0.5 - 5000.0],
        rotation_rad: std::f32::consts::FRAC_PI_4,
        flip_h: 1,
        ..top_left
    };
    let (x0, y0, x1, y1) = saier_gpu::visible_tile_range(&rotated, cw, ch, 0).unwrap();
    assert!((x0..=x1).contains(&19) && (y0..=y1).contains(&19));

    // Completely offscreen viewport returns None.
    let offscreen = PresentUniforms {
        pan: [-20_000.0, -20_000.0],
        ..top_left
    };
    assert_eq!(saier_gpu::visible_tile_range(&offscreen, cw, ch, 0), None);
}

#[test]
fn tiled_atlas_10000x10000_exceeds_device_limit_and_renders_readback() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let cw = 10_000u32;
    let ch = 10_000u32;
    let mut renderer = engine
        .create_tiled_present_renderer(
            wgpu::TextureFormat::Bgra8UnormSrgb,
            cw,
            ch,
            saier_gpu::TileAtlasBudget { max_slots: 16 },
        )
        .unwrap();
    assert!(renderer.is_tiled_atlas_mode());
    assert_eq!(renderer.overview_size(), (2048, 2048));

    // Upload more tiles than slot budget (16) across interior + right/bottom partial edge tile (39, 39) of size 16x16.
    renderer.begin_tile_frame_for_test(0, 0, 4, 4);
    for i in 0..18u32 {
        let tx = i % 5;
        let ty = i / 5;
        let rgba = [200u8, 40, 40, 255].repeat(256 * 256);
        renderer.upload_committed_tile_for_test(&engine.queue, tx, ty, 256, 256, &rgba);
    }
    let stats_mid = renderer.physical_atlas_stats();
    assert_eq!(stats_mid.slot_count, 16);
    assert_eq!(stats_mid.resident_slots, 16);
    assert!(stats_mid.evictions >= 2);
    assert_eq!(stats_mid.tiles_x, 40);
    assert_eq!(stats_mid.tiles_y, 40);

    // Paint distinct blue tile at (10, 10) and distinct green edge tile at (39, 39) [16x16].
    let blue_tile = [20u8, 80, 240, 255].repeat(256 * 256);
    let green_edge = [30u8, 220, 60, 255].repeat(16 * 16);
    renderer.begin_tile_frame_for_test(10, 10, 39, 39);
    renderer.upload_committed_tile_for_test(&engine.queue, 10, 10, 256, 256, &blue_tile);
    renderer.upload_committed_tile_for_test(&engine.queue, 39, 39, 16, 16, &green_edge);

    // Pan viewport 1:1 over tile (10, 10) at doc (2560..2816, 2560..2816).
    let view_tile_10 = PresentUniforms {
        viewport_size: [256.0, 256.0],
        canvas_size: [cw as f32, ch as f32],
        pan: [-2560.0, -2560.0],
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
    let (out_blue, _) = renderer.render_existing_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &view_tile_10,
        256,
        256,
    );
    let mid_blue = ((128 * 256 + 128) * 4) as usize;
    assert!(
        out_blue[mid_blue + 2] > 200 && out_blue[mid_blue] < 50,
        "expected blue interior tile readback, got {:?}",
        &out_blue[mid_blue..mid_blue + 4]
    );

    // Pan viewport over partial edge tile (39, 39) at doc (9984..10000, 9984..10000).
    let view_edge = PresentUniforms {
        viewport_size: [64.0, 64.0],
        pan: [-9984.0, -9984.0],
        ..view_tile_10
    };
    let (out_edge, _) = renderer.render_existing_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &view_edge,
        64,
        64,
    );
    let edge_px = ((8 * 64 + 8) * 4) as usize;
    assert!(
        out_edge[edge_px + 1] > 180 && out_edge[edge_px] < 60,
        "expected green 16x16 edge tile readback, got {:?}",
        &out_edge[edge_px..edge_px + 4]
    );

    // Also verify zoomed-out overview fallback renders the coarse overview cleanly at zoom=0.05.
    let zoomed_out = centered_uniforms(cw, ch, 512, 512, 0.05, 0.0);
    let (out_ov, _) = renderer.render_existing_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &zoomed_out,
        512,
        512,
    );
    assert_eq!(out_ov.len(), 512 * 512 * 4);

    // Cross-tile fractional zoom (1.5x) across (0,0)/(1,0) boundary blends adjacent tiles smoothly.
    let left_red = [240u8, 20, 20, 255].repeat(256 * 256);
    let right_blue = [20u8, 20, 240, 255].repeat(256 * 256);
    renderer.begin_tile_frame_for_test(0, 0, 1, 0);
    renderer.upload_committed_tile_for_test(&engine.queue, 0, 0, 256, 256, &left_red);
    renderer.upload_committed_tile_for_test(&engine.queue, 1, 0, 256, 256, &right_blue);
    let frac_boundary = PresentUniforms {
        viewport_size: [64.0, 64.0],
        canvas_size: [cw as f32, ch as f32],
        pan: [32.0 - 256.0 * 1.5, 32.0 - 128.0 * 1.5],
        zoom: 1.5,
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
    let (out_frac, _) = renderer.render_existing_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &frac_boundary,
        64,
        64,
    );
    let border_px = ((32 * 64 + 32) * 4) as usize;
    assert!(
        out_frac[border_px] > 80 && out_frac[border_px + 2] > 80,
        "expected cross-tile bilinear blend across boundary at 1.5x zoom, got {:?}",
        &out_frac[border_px..border_px + 4]
    );
}

#[test]
fn gpu_wet_mix_session_matches_cpu_mixing_parity() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    eprintln!("Wet mixing adapter: {}", engine.adapter_name);
    // Pre-seed two adjacent tiles with red on left (0,0) and blue on right (1,0).
    let mut seed0 = TileBuffer::new_empty();
    let mut seed1 = TileBuffer::new_empty();
    rasterize_dab_into_tile(
        &mut seed0,
        TileCoord { x: 0, y: 0 },
        &BrushDab {
            x: 190.0,
            y: 128.0,
            radius: 90.0,
            opacity: 1.0,
            hardness: 0.9,
            color: [0.9, 0.12, 0.12, 1.0],
            ..BrushDab::default()
        },
        false,
        false,
    );
    rasterize_dab_into_tile(
        &mut seed1,
        TileCoord { x: 1, y: 0 },
        &BrushDab {
            x: 310.0,
            y: 128.0,
            radius: 90.0,
            opacity: 1.0,
            hardness: 0.9,
            color: [0.12, 0.25, 0.92, 1.0],
            ..BrushDab::default()
        },
        false,
        false,
    );

    let tip = CustomBrushTip::builtin_by_id("bristle").unwrap();
    let wc_config = SmudgeConfig {
        persistence: 0.72,
        strength: 0.88,
        hardness: 0.45,
        paint_load: [0.15, 0.75, 0.35, 0.85],
        blending: 0.65,
        dilution: 0.20,
        keep_opacity: false,
        ..SmudgeConfig::default()
    };
    let stroke_dabs: Vec<BrushDab> = (0..12)
        .map(|i| BrushDab {
            pressure: [0.2, 0.6, 1.0, 0.0][i % 4],
            x: 170.0 + (i as f32) * 14.0,
            y: 128.0 + (i as f32) * 2.0,
            radius: 44.0,
            opacity: 0.88,
            hardness: 0.45,
            color: [0.15, 0.75, 0.35, 1.0],
            texture_kind: BrushTextureKind::PaperGrain,
            texture_strength: 0.55,
            texture_scale: 1.0,
            texture_edge_only: 0.35,
            roundness: 0.72,
            rotation: 0.25,
            wet_edge: 0.4,
            dilution: 0.20,
            binary_mode: false,
            ..BrushDab::default()
        })
        .collect();

    // Case 1: Watercolor mixing crossing (0,0) -> (1,0) boundary.
    for (pressure_color_load, pressure_blending, pressure_dilution) in [
        (0.0, 0.0, 0.0),
        (1e-5, 2e-5, 3e-5),
        (0.85, 0.55, 0.3),
        (1.0, 0.75, 0.45),
    ] {
        let wc_config = SmudgeConfig {
            pressure_color_load,
            pressure_blending,
            pressure_dilution,
            ..wc_config
        };
        let mut cpu_tiles = HashMap::new();
        cpu_tiles.insert(TileCoord { x: 0, y: 0 }, seed0.clone());
        cpu_tiles.insert(TileCoord { x: 1, y: 0 }, seed1.clone());
        let mut cpu_state = SmudgeState::new();
        for dab in &stroke_dabs {
            apply_mixing_dab(
                &mut cpu_tiles,
                None,
                &mut cpu_state,
                &wc_config,
                dab,
                false,
                None,
                None,
                Some(&tip),
            );
        }

        let run_batch = |batch_size| {
            let mut session =
                engine.begin_wet_mix_session(512, 256, wc_config, false, false, None, Some(&tip));
            for (x, seed) in [(0, &seed0), (1, &seed1)] {
                assert!(session.ensure_tile_uploaded(
                    TileCoord { x, y: 0 },
                    Some(seed),
                    None,
                    None
                ));
            }
            for batch in stroke_dabs.chunks(batch_size) {
                session.submit_dabs(batch);
            }
            session.finish_and_readback().unwrap()
        };
        // Each dab must sample the preceding stamp even when both are in one pass.
        let (gpu_tiles_vec, gpu_state) = run_batch(6);
        let (single_tiles, single_state) = run_batch(1);
        assert_eq!(gpu_state.bucket_rgba, single_state.bucket_rgba);
        assert_eq!(gpu_tiles_vec.len(), single_tiles.len());
        for ((coord, batch), (single_coord, single)) in gpu_tiles_vec.iter().zip(&single_tiles) {
            assert_eq!(coord, single_coord);
            assert!(batch == single, "batch changed wet-mix pixels at {coord:?}");
        }
        let gpu_tiles: HashMap<TileCoord, TileBuffer> = gpu_tiles_vec.into_iter().collect();

        assert!(gpu_state.initialized && cpu_state.initialized);
        for ch in 0..4 {
            assert!(
                (gpu_state.bucket_rgba[ch] - cpu_state.bucket_rgba[ch]).abs() <= 0.02,
                "bucket mismatch ch={ch}: cpu={:?} gpu={:?}",
                cpu_state.bucket_rgba,
                gpu_state.bucket_rgba
            );
        }
        for coord in [TileCoord { x: 0, y: 0 }, TileCoord { x: 1, y: 0 }] {
            assert_tile_parity(
                &cpu_tiles[&coord],
                &gpu_tiles[&coord],
                768,
                &format!("wet_mix_wc_{}_{}", coord.x, coord.y),
            );
        }
    }

    // Case 2: Pure smudge with keep_opacity + sample_all = true.
    let smudge_cfg = SmudgeConfig {
        persistence: 0.78,
        strength: 0.90,
        hardness: 0.5,
        paint_load: [0.0, 0.0, 0.0, 0.0],
        blending: 1.0,
        dilution: 0.0,
        keep_opacity: true,
        ..SmudgeConfig::default()
    };
    let mut cpu_active = HashMap::new();
    cpu_active.insert(TileCoord { x: 0, y: 0 }, seed0.clone());
    cpu_active.insert(TileCoord { x: 1, y: 0 }, TileBuffer::new_empty());
    let mut sample_src = HashMap::new();
    sample_src.insert(TileCoord { x: 0, y: 0 }, seed0.clone());
    sample_src.insert(TileCoord { x: 1, y: 0 }, seed1.clone());
    let mut smudge_cpu_state = SmudgeState::new();
    for dab in &stroke_dabs {
        apply_mixing_dab(
            &mut cpu_active,
            Some(&sample_src),
            &mut smudge_cpu_state,
            &smudge_cfg,
            dab,
            false,
            None,
            None,
            None,
        );
    }

    let mut smudge_gpu =
        engine.begin_wet_mix_session(512, 256, smudge_cfg, false, true, None, None);
    assert!(smudge_gpu.ensure_tile_uploaded(
        TileCoord { x: 0, y: 0 },
        Some(&seed0),
        Some(&seed0),
        None
    ));
    let empty_tile = TileBuffer::new_empty();
    assert!(smudge_gpu.ensure_tile_uploaded(
        TileCoord { x: 1, y: 0 },
        Some(&empty_tile),
        Some(&seed1),
        None
    ));
    smudge_gpu.submit_dabs(&stroke_dabs);
    let (smudge_gpu_vec, smudge_gpu_state) = smudge_gpu.finish_and_readback().unwrap();
    let smudge_gpu_map: HashMap<TileCoord, TileBuffer> = smudge_gpu_vec.into_iter().collect();
    for ch in 0..4 {
        assert!(
            (smudge_gpu_state.bucket_rgba[ch] - smudge_cpu_state.bucket_rgba[ch]).abs() <= 0.02,
            "smudge sample_all bucket mismatch ch={ch}"
        );
    }
    assert_tile_parity(
        &cpu_active[&TileCoord { x: 0, y: 0 }],
        &smudge_gpu_map[&TileCoord { x: 0, y: 0 }],
        768,
        "wet_mix_smudge_keep_opacity",
    );
}

#[test]
fn present_renderer_textured_live_dab_and_wet_mix_blit_succeed() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let cw = 512u32;
    let ch = 256u32;
    let tip = CustomBrushTip::builtin_by_id("bristle").unwrap();
    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, cw, ch)
        .unwrap();
    renderer.set_live_brush_assets_for_test(&engine.device, &engine.queue, Some(&tip), None);

    let canvas = vec![255u8; (cw * ch * 4) as usize];
    let live_dab = GpuLiveDab::from_brush_dab(&BrushDab {
        x: 128.0,
        y: 128.0,
        radius: 36.0,
        opacity: 0.95,
        hardness: 0.5,
        color: [0.1, 0.2, 0.9, 1.0],
        texture_kind: BrushTextureKind::PaperGrain,
        texture_strength: 0.65,
        texture_scale: 1.0,
        texture_edge_only: 0.0,
        roundness: 0.55,
        rotation: 0.7,
        wet_edge: 0.35,
        dilution: 0.0,
        binary_mode: false,
        ..BrushDab::default()
    });
    let live_out = renderer.render_live_dab_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &canvas,
        &[live_dab],
        &centered_uniforms(cw, ch, cw, ch, 1.0, 0.0),
        cw,
        ch,
    );
    let live_idx = ((128 * cw + 128) * 4) as usize;
    let mut max_blue_delta = 0i32;
    let mut min_blue_delta = i32::MAX;
    for y in 116..=140u32 {
        for x in 116..=140u32 {
            let idx = ((y * cw + x) * 4) as usize;
            let delta = i32::from(live_out[idx + 2]) - i32::from(live_out[idx]);
            max_blue_delta = max_blue_delta.max(delta);
            min_blue_delta = min_blue_delta.min(delta);
        }
    }
    assert!(
        max_blue_delta >= 50 && min_blue_delta < max_blue_delta,
        "expected spatially modulated blue bristle+grain live dab, got min={min_blue_delta} max={max_blue_delta} center={:?}",
        &live_out[live_idx..live_idx + 4]
    );

    // Multi-frame wet-mix blit test (verifies blit_base > 0 across 2 consecutive frames!).
    let cfg = SmudgeConfig {
        persistence: 0.75,
        strength: 0.95,
        hardness: 0.6,
        paint_load: [0.9, 0.15, 0.15, 0.95],
        blending: 0.5,
        dilution: 0.0,
        keep_opacity: false,
        ..SmudgeConfig::default()
    };
    let mut session = engine.begin_wet_mix_session(cw, ch, cfg, false, false, None, None);
    let white_below = vec![255u8; (TILE_SIZE * TILE_SIZE * 4) as usize];
    assert!(session.ensure_tile_uploaded(TileCoord { x: 0, y: 0 }, None, None, Some(&white_below)));
    assert!(session.ensure_tile_uploaded(TileCoord { x: 1, y: 0 }, None, None, Some(&white_below)));

    let frame1_dab = BrushDab {
        x: 96.0,
        y: 128.0,
        radius: 30.0,
        opacity: 0.95,
        hardness: 0.6,
        color: [0.9, 0.15, 0.15, 1.0],
        ..BrushDab::default()
    };
    let frame2_dab = BrushDab {
        x: 340.0,
        y: 128.0,
        radius: 30.0,
        opacity: 0.95,
        hardness: 0.6,
        color: [0.9, 0.15, 0.15, 1.0],
        ..BrushDab::default()
    };
    renderer.set_live_brush_assets_for_test(&engine.device, &engine.queue, None, None);
    renderer.apply_wet_mix_for_test(&engine.device, &engine.queue, &mut session, &[frame1_dab]);
    renderer.apply_wet_mix_for_test(&engine.device, &engine.queue, &mut session, &[frame2_dab]);

    let (rendered, _) = renderer.render_existing_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &centered_uniforms(cw, ch, cw, ch, 1.0, 0.0),
        cw,
        ch,
    );
    let idx_t0 = ((128 * cw + 96) * 4) as usize;
    let idx_t1 = ((128 * cw + 340) * 4) as usize;
    assert!(
        rendered[idx_t0] > rendered[idx_t0 + 1] + 80
            && rendered[idx_t1] > 200
            && rendered[idx_t1] > rendered[idx_t1 + 1] + 80,
        "expected frame-1 and frame-2 wet-mix blit on committed_tex, t0={:?} t1={:?}",
        &rendered[idx_t0..idx_t0 + 4],
        &rendered[idx_t1..idx_t1 + 4]
    );
    let _ = session.finish_and_readback().unwrap();
}

#[test]
fn wet_mix_recycled_buffers_match_fresh_empty_paint_and_underlay() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };
    let size = TILE_SIZE;
    let begin = || {
        engine.begin_wet_mix_session(
            size,
            size,
            SmudgeConfig::default(),
            false,
            false,
            None,
            None,
        )
    };
    let coord = TileCoord { x: 0, y: 0 };
    let mut painted = begin();
    let active = fill_solid_tile([1., 0., 0., 1.]);
    let below = [0, 0, 255, 255].repeat((size * size) as usize);
    assert!(painted.ensure_tile_uploaded(coord, Some(&active), None, Some(&below)));
    let (tiles, _) = painted.finish_and_readback().unwrap();
    assert!(tiles[0].1 == active);

    // Check out both sessions before either finishes. Only the first can reuse the pair.
    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, size, size)
        .unwrap();
    let uniforms = centered_uniforms(size, size, size, size, 1., 0.);
    let dab = BrushDab {
        x: 96.,
        y: 96.,
        radius: 24.,
        opacity: 1.,
        ..Default::default()
    };
    let mut previews = Vec::new();
    for mut session in [begin(), begin()] {
        assert!(session.ensure_tile_uploaded(coord, None, None, None));
        renderer.apply_wet_mix_for_test(&engine.device, &engine.queue, &mut session, &[dab]);
        let (preview, _) = renderer.render_existing_offscreen_for_test(
            &engine.device,
            &engine.queue,
            &uniforms,
            size,
            size,
        );
        previews.push(preview);
        let (tiles, _) = session.finish_and_readback().unwrap();
        assert!(tiles[0].1 == TileBuffer::new_empty());
    }
    assert!(
        previews[0] == previews[1],
        "previous underlay leaked into a later stroke"
    );
}

#[test]
fn wet_mix_tracked_rows_match_full_readback_with_tail_and_partial_bottom_tiles() {
    use saier_gpu::PendingWetMixTile;

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };
    let begin = || {
        let config = SmudgeConfig {
            paint_load: [0.9, 0.15, 0.25, 1.],
            blending: 0.2,
            ..Default::default()
        };
        engine.begin_wet_mix_session(768, 300, config, false, false, None, None)
    };
    let left = TileCoord { x: 0, y: 1 };
    let neighbour = TileCoord { x: 1, y: 1 };
    let right = TileCoord { x: 2, y: 1 };
    let seed = fill_solid_tile([0.2, 0.5, 0.8, 1.]);
    let first = BrushDab {
        x: 100.,
        y: 271.,
        radius: 7.,
        opacity: 1.,
        rotation: 0.5,
        ..Default::default()
    };
    let last = BrushDab {
        x: 600.,
        y: 297.,
        ..first
    };
    let pending = || {
        vec![PendingWetMixTile {
            coord: right,
            active_tile: None,
            sample_tile: None,
            below_rgba8: None,
        }]
    };
    let preview = || {
        let mut session = begin();
        assert!(session.ensure_tile_uploaded(left, Some(&seed), None, None));
        assert!(session.ensure_tile_uploaded(neighbour, Some(&seed), None, None));
        session.submit_dabs(&[first]);
        session
    };
    let (full, state) = preview()
        .finish_with_tail_readback(pending(), &[last])
        .unwrap();
    assert_eq!(full.len(), 3);
    assert!(full[0].1 != seed && full[1].1 == seed);
    assert!(full[2].1 != TileBuffer::new_empty());

    let mut session = preview();
    assert!(session.track_dab_damage(left, &first, false));
    assert!(session.track_dab_damage(right, &last, false));
    let damage = session.take_stroke_damage();
    let (tracked, tracked_state) = session
        .finish_tracked_with_tail_readback(pending(), &[last], &damage, |coord| {
            if coord == left {
                Some(seed.clone())
            } else {
                assert_eq!(coord, right);
                Some(TileBuffer::new_empty())
            }
        })
        .unwrap();
    assert_eq!(tracked.len(), 2);
    assert!(tracked[0] == full[0] && tracked[1] == full[2]);
    assert_eq!(tracked_state.bucket_rgba, state.bucket_rgba);
    assert_eq!(tracked_state.initialized, state.initialized);

    // Missing original rows must not be replaced with transparent pixels.
    assert!(matches!(
        preview().finish_tracked_with_tail_readback(pending(), &[last], &damage, |_| None),
        Err(GpuError::BufferMap(_))
    ));
    let (tiles, state) = begin().finish_and_readback().unwrap();
    assert!(tiles.is_empty() && !state.initialized);
}

#[test]
fn wet_mix_fringe_reads_adjacent_pages_without_changing_raw_paint() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };
    let (w, h) = (512, 256);
    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, w, h)
        .unwrap();
    let mut session =
        engine.begin_wet_mix_session(w, h, SmudgeConfig::default(), false, false, None, None);
    session.set_watercolor_fringe_params(1.0, 1.0);
    let left = fill_solid_tile([1.; 4]);
    let mut right = TileBuffer::new_empty();
    for y in 0..128 {
        for x in 0..64 {
            right.set_pixel(x, y, [u16::MAX; 4]);
        }
    }
    for (x, tile) in [(0, &left), (1, &right)] {
        assert!(session.ensure_tile_uploaded(TileCoord { x, y: 0 }, Some(tile), None, None));
    }
    let dab = BrushDab {
        x: 255.,
        y: 80.,
        radius: 8.,
        opacity: 1.,
        ..Default::default()
    };
    renderer.apply_wet_mix_for_test(&engine.device, &engine.queue, &mut session, &[dab]);
    // Sample document pixel centres at 3x so even the corner is clear of the
    // viewport's one-screen-pixel canvas border.
    let (preview, _) = renderer.render_existing_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &centered_uniforms(w, h, 3 * w, 3 * h, 3.0, 0.0),
        3 * w,
        3 * h,
    );
    let red = |x: usize, y: usize| preview[((3 * y + 1) * (3 * w as usize) + 3 * x + 1) * 4];
    assert_eq!(red(0, 0), 255);
    assert_eq!(red(255, 32), 255);
    assert_eq!(red(256, 32), 255);
    // White over transparent concentrates to encoded ~0.7968 (sRGB 203) only on the inside at radius=1.0.
    assert!(red(255, 160).abs_diff(203) <= 2, "got {}", red(255, 160));
    assert_eq!(red(254, 160), 255);

    // Seed a contrasting background. A clipped blit must update both sides
    // of the seam while leaving pixels outside the dab envelope untouched.
    let uniforms = centered_uniforms(w, h, w, h, 1., 0.);
    let black = [0, 0, 0, 255].repeat((w * h) as usize);
    let _ = renderer.render_committed_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &black,
        None,
        &uniforms,
        w,
        h,
    );
    for x in 0..2 {
        assert!(session.track_dab_damage(TileCoord { x, y: 0 }, &dab, false));
    }
    renderer.apply_wet_mix_for_test(&engine.device, &engine.queue, &mut session, &[dab]);
    let (cropped, _) =
        renderer.render_existing_offscreen_for_test(&engine.device, &engine.queue, &uniforms, w, h);
    let at = |x: usize, y: usize| cropped[(y * w as usize + x) * 4];
    assert_eq!(at(255, 71), 255);
    assert_eq!(at(256, 71), 255);
    assert_eq!(at(243, 80), 0);
    assert_eq!(at(267, 80), 0);
    assert_eq!(at(255, 92), 0);
    let (tiles, _) = session.finish_and_readback().unwrap();
    let (_, raw) = tiles.iter().find(|(coord, _)| coord.x == 0).unwrap();
    assert_eq!(raw.get_pixel(255, 160), [u16::MAX; 4]);
}

#[test]
fn gpu_wet_mix_watercolor_fringe_matches_cpu_across_radii() {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };
    let (w, h) = (512u32, 256u32);
    let below_white = vec![255u8; (TILE_SIZE * TILE_SIZE * 4) as usize];
    let peach_lin = [
        f32_to_u16(srgb_to_linear_f32(1.0)),
        f32_to_u16(srgb_to_linear_f32(0.78)),
        f32_to_u16(srgb_to_linear_f32(0.65)),
        u16::MAX,
    ];
    let mut tile0 = TileBuffer::new_empty();
    let mut tile1 = TileBuffer::new_empty();
    for y in 40..200u32 {
        for x in 128..256u32 {
            tile0.set_pixel(x, y, peach_lin);
        }
        for x in 0..128u32 {
            tile1.set_pixel(x, y, peach_lin);
        }
    }

    for radius in [1.0_f32, 6.0, 12.0] {
        let mut renderer = engine
            .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, w, h)
            .unwrap();
        let cfg = SmudgeConfig {
            persistence: 0.72,
            strength: 0.85,
            hardness: 0.65,
            paint_load: [
                srgb_to_linear_f32(0.95),
                srgb_to_linear_f32(0.55),
                srgb_to_linear_f32(0.60),
                0.9,
            ],
            blending: 0.45,
            dilution: 0.15,
            ..SmudgeConfig::default()
        };
        let mut session = engine.begin_wet_mix_session(w, h, cfg, false, false, None, None);
        session.set_watercolor_fringe_params(0.85, radius);
        for (tx, tile) in [(0, &tile0), (1, &tile1)] {
            assert!(session.ensure_tile_uploaded(
                TileCoord { x: tx, y: 0 },
                Some(tile),
                None,
                Some(&below_white)
            ));
        }
        let dab = BrushDab {
            x: 255.0,
            y: 120.0,
            radius: 18.0,
            opacity: 0.9,
            hardness: 0.65,
            color: cfg.paint_load,
            ..Default::default()
        };
        // Full-tile damage on both tiles so the entire block edge is blitted cleanly.
        for tx in 0..2 {
            session.track_dab_damage(TileCoord { x: tx, y: 0 }, &dab, true);
        }
        renderer.apply_wet_mix_for_test(&engine.device, &engine.queue, &mut session, &[dab]);
        let (gpu_rgba, _) = renderer.render_existing_offscreen_for_test(
            &engine.device,
            &engine.queue,
            &centered_uniforms(w, h, 3 * w, 3 * h, 3.0, 0.0),
            3 * w,
            3 * h,
        );

        let (readback, _) = session.finish_and_readback().unwrap();
        let mut pool = TilePool::new();
        let white_tid = pool.insert(fill_solid_tile([1.0; 4])).unwrap();
        let base_tiles = BTreeMap::from([
            (TileCoord { x: 0, y: 0 }, white_tid),
            (TileCoord { x: 1, y: 0 }, white_tid),
        ]);
        let mut layer_tiles = BTreeMap::new();
        for (coord, buf) in readback {
            if let Some(tid) = pool.insert(buf) {
                layer_tiles.insert(coord, tid);
            }
        }
        let mut snap = DocumentSnapshot::new_empty(w, h, ColorProfile::default());
        let root_id = snap.root_id;
        let nodes = Arc::make_mut(&mut snap.nodes);
        Arc::make_mut(nodes.get_mut(&root_id).unwrap()).children = vec![NodeId(1), NodeId(2)];
        nodes.insert(
            NodeId(1),
            Arc::new(SceneNode {
                id: NodeId(1),
                name: "WhiteBase".to_owned(),
                parent: Some(root_id),
                children: Vec::new(),
                visible: true,
                opacity: 1.0,
                blend_mode: BlendMode::Normal,
                clipping_mask: false,
                lock_alpha: false,
                transform: saier_scene::Affine2D::IDENTITY,
                bounds: compute_tile_bounds(&base_tiles),
                mask_tiles: None,
                media_tiles: None,
                mask_enabled: true,
                watercolor_fringe: 0.0,
                watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
                locked: false,
                selection_source: false,
                paper_texture: None,
                semantic: SemanticMeta::default(),
                content: NodeContent::Raster {
                    tiles: Arc::new(base_tiles),
                },
            }),
        );
        nodes.insert(
            NodeId(2),
            Arc::new(SceneNode {
                id: NodeId(2),
                name: "Fringed".to_owned(),
                parent: Some(root_id),
                children: Vec::new(),
                visible: true,
                opacity: 1.0,
                blend_mode: BlendMode::Normal,
                clipping_mask: false,
                lock_alpha: false,
                transform: saier_scene::Affine2D::IDENTITY,
                bounds: compute_tile_bounds(&layer_tiles),
                mask_tiles: None,
                media_tiles: None,
                mask_enabled: true,
                watercolor_fringe: 0.85,
                watercolor_fringe_radius: radius,
                locked: false,
                selection_source: false,
                paper_texture: None,
                semantic: SemanticMeta::default(),
                content: NodeContent::Raster {
                    tiles: Arc::new(layer_tiles),
                },
            }),
        );

        let cpu_rgba = saier_scene::composite_roi(&snap, &pool, RectU32::new(0, 0, w, h));
        let mut max_diff = 0u8;
        let mut max_coord = (0u32, 0u32);
        // Sample inside the safe interior away from the unmapped bottom tile boundary (`y >= 256 - 15`).
        for y in 20..220u32 {
            for x in 100..410u32 {
                let gi = ((3 * y + 1) * (3 * w) + 3 * x + 1) as usize * 4;
                let ci = (y * w + x) as usize * 4;
                for ch in 0..3 {
                    let diff = gpu_rgba[gi + ch].abs_diff(cpu_rgba[ci + ch]);
                    if diff > max_diff {
                        max_diff = diff;
                        max_coord = (x, y);
                    }
                }
            }
        }
        assert!(
            max_diff <= 2,
            "GPU vs CPU watercolor fringe mismatch at radius={radius}: max_diff={max_diff} at {max_coord:?}"
        );
        if radius >= 12.0 {
            // Confirm 6px inside the top edge (y=46, x=255) is visibly shaded in GPU preview too.
            let interior_gi = ((3 * 120 + 1) * (3 * w) + 3 * 180 + 1) as usize * 4;
            let band_gi = ((3 * 46 + 1) * (3 * w) + 3 * 255 + 1) as usize * 4;
            assert!(
                gpu_rgba[band_gi + 1] < gpu_rgba[interior_gi + 1] - 4,
                "expected 6px inward shading at radius=12: band={:?}, interior={:?}",
                &gpu_rgba[band_gi..band_gi + 3],
                &gpu_rgba[interior_gi..interior_gi + 3]
            );
        }
    }
}

#[test]
fn gpu_wet_mix_grows_past_64_tiles_without_validation_error() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    const CW: u32 = 4096;
    const CH: u32 = 4096;
    let below_white = vec![255u8; (TILE_SIZE * TILE_SIZE * 4) as usize];

    for sample_all in [false, true] {
        let cfg = SmudgeConfig {
            persistence: 0.72,
            strength: 0.85,
            hardness: 0.5,
            paint_load: [0.2, 0.4, 0.9, 0.9],
            blending: 0.6,
            dilution: 0.1,
            keep_opacity: false,
            ..SmudgeConfig::default()
        };
        let mut session = engine.begin_wet_mix_session(CW, CH, cfg, false, sample_all, None, None);
        let mut uploaded = 0usize;
        'outer: for ty in 0..9i32 {
            for tx in 0..8i32 {
                let coord = TileCoord { x: tx, y: ty };
                let mut active = TileBuffer::new_empty();
                // Tile centres are outside the dab, even on the four adjacent pages.
                active.set_pixel(128, 128, [tx as u16, ty as u16, 0, u16::MAX]);
                let sample = sample_all.then(TileBuffer::new_empty);
                assert!(
                    session.ensure_tile_uploaded(
                        coord,
                        Some(&active),
                        sample.as_ref(),
                        Some(&below_white)
                    ),
                    "failed uploading tile #{uploaded} (sample_all={sample_all})"
                );
                uploaded += 1;
                if uploaded >= 70 {
                    break 'outer;
                }
            }
        }
        assert!(uploaded >= 70);
        session.submit_dabs(&[BrushDab {
            x: 1024.0,
            y: 1024.0,
            radius: 125.0,
            opacity: 0.9,
            hardness: 0.5,
            color: [0.2, 0.4, 0.9, 1.0],
            ..BrushDab::default()
        }]);
        let (out_tiles, _) = session.finish_and_readback().unwrap();
        assert_eq!(out_tiles.len(), uploaded);
        for (coord, tile) in out_tiles {
            assert_eq!(
                tile.get_pixel(128, 128),
                [coord.x as u16, coord.y as u16, 0, u16::MAX],
                "lost tile {coord:?} during growth (sample_all={sample_all})"
            );
        }
    }
}

#[test]
fn rotated_opaque_square_custom_tip_matches_preview_and_commit() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let square_tip =
        CustomBrushTip::new("opaque-square", "Square", 16, 16, vec![255u8; 256]).unwrap();
    let dab = BrushDab {
        x: 244.0,
        y: 128.0,
        radius: 28.0,
        opacity: 1.0,
        hardness: 1.0,
        color: [0.05, 0.15, 0.95, 1.0],
        rotation: std::f32::consts::FRAC_PI_4,
        ..BrushDab::default()
    };

    let c0 = TileCoord { x: 0, y: 0 };
    let c1 = TileCoord { x: 1, y: 0 };
    let mut cpu_t0 = TileBuffer::new_empty();
    let mut cpu_t1 = TileBuffer::new_empty();
    rasterize_dab_into_tile_with_tip(
        &mut cpu_t0,
        c0,
        &dab,
        false,
        false,
        None,
        None,
        Some(&square_tip),
    );
    rasterize_dab_into_tile_with_tip(
        &mut cpu_t1,
        c1,
        &dab,
        false,
        false,
        None,
        None,
        Some(&square_tip),
    );

    let gpu_batch = engine
        .dispatch_brush_dabs_on_tiles_batch(
            &[(c0, TileBuffer::new_empty()), (c1, TileBuffer::new_empty())],
            &[dab],
            false,
            false,
            None,
            Some(&square_tip),
        )
        .unwrap();
    assert_tile_parity(&cpu_t0, &gpu_batch[0].1, 512, "rotated_square_t0");
    assert_tile_parity(&cpu_t1, &gpu_batch[1].1, 512, "rotated_square_t1");

    // Verify rotated 45-degree corner at x = 244 + 28 * sqrt(2) * 0.95 (~281, in tile (1,0)) is preserved
    // identically across CPU, GPU commit, AND GPU live preview at both 1.0x and 0.5x zoom!
    let corner_x = 281u32;
    let corner_y = 128u32;
    assert!(
        gpu_batch[1].1.get_pixel(corner_x - 256, corner_y)[3] > 50_000,
        "rotated square corner outside radius was clipped on commit"
    );

    let cw = 512u32;
    let ch = 256u32;
    let canvas = vec![255u8; (cw * ch * 4) as usize];
    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, cw, ch)
        .unwrap();
    renderer.set_live_brush_assets_for_test(&engine.device, &engine.queue, Some(&square_tip), None);
    let live_dab = GpuLiveDab::from_brush_dab(&dab);

    let out_1x = renderer.render_live_dab_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &canvas,
        &[live_dab],
        &centered_uniforms(cw, ch, cw, ch, 1.0, 0.0),
        cw,
        ch,
    );
    let idx_1x = ((corner_y * cw + corner_x) * 4) as usize;
    assert!(
        out_1x[idx_1x + 2] > 200
            && out_1x[idx_1x] < 80
            && out_1x[idx_1x + 2] > out_1x[idx_1x] + 150,
        "rotated square corner missing in 1x live preview: {:?}",
        &out_1x[idx_1x..idx_1x + 4]
    );

    let u_half = centered_uniforms(cw, ch, 256, 128, 0.5, 0.0);
    let (sx, sy) = doc_to_screen(corner_x as f32 + 0.5, corner_y as f32 + 0.5, &u_half);
    let out_half = renderer
        .render_existing_offscreen_for_test(&engine.device, &engine.queue, &u_half, 256, 128)
        .0;
    let idx_h = (((sy.floor() as u32) * 256 + (sx.floor() as u32)) * 4) as usize;
    assert!(
        out_half[idx_h + 2] > out_half[idx_h] + 60,
        "rotated square corner mipmap dirty rect omitted at 0.5x zoom: {:?}",
        &out_half[idx_h..idx_h + 4]
    );
}

#[test]
fn gpu_wet_mix_partial_edge_tile_matches_cpu() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    // 300x300 canvas -> partial edge tile (1, 1) covers [256..300, 256..300],
    // while CPU stamping near (285, 285) writes past 300 into the 256x256 tile buffer.
    let c00 = TileCoord { x: 0, y: 0 };
    let c10 = TileCoord { x: 1, y: 0 };
    let c01 = TileCoord { x: 0, y: 1 };
    let c11 = TileCoord { x: 1, y: 1 };
    let mut seed11 = TileBuffer::new_empty();
    rasterize_dab_into_tile(
        &mut seed11,
        c11,
        &BrushDab {
            x: 280.0,
            y: 280.0,
            radius: 26.0,
            opacity: 1.0,
            hardness: 0.9,
            color: [0.85, 0.2, 0.15, 1.0],
            ..BrushDab::default()
        },
        false,
        false,
    );

    let cfg = SmudgeConfig {
        persistence: 0.72,
        strength: 0.88,
        hardness: 0.55,
        paint_load: [0.15, 0.65, 0.9, 0.8],
        blending: 0.65,
        dilution: 0.1,
        keep_opacity: false,
        ..SmudgeConfig::default()
    };
    let dabs = [
        BrushDab {
            x: 285.0,
            y: 285.0,
            radius: 30.0,
            opacity: 0.88,
            hardness: 0.55,
            color: [0.15, 0.65, 0.9, 1.0],
            ..BrushDab::default()
        },
        BrushDab {
            x: 292.0,
            y: 290.0,
            radius: 30.0,
            opacity: 0.88,
            hardness: 0.55,
            color: [0.15, 0.65, 0.9, 1.0],
            ..BrushDab::default()
        },
    ];

    let mut cpu_tiles = HashMap::from([(c11, seed11.clone())]);
    let mut cpu_state = SmudgeState::new();
    for dab in &dabs {
        apply_mixing_dab(
            &mut cpu_tiles,
            None,
            &mut cpu_state,
            &cfg,
            dab,
            false,
            None,
            None,
            None,
        );
    }

    let mut gpu = engine.begin_wet_mix_session(300, 300, cfg, false, false, None, None);
    for coord in [c00, c10, c01] {
        assert!(gpu.ensure_tile_uploaded(coord, None, None, None));
    }
    assert!(gpu.ensure_tile_uploaded(c11, Some(&seed11), None, None));
    gpu.submit_dabs(&dabs);
    let (gpu_vec, gpu_state) = gpu.finish_and_readback().unwrap();
    let gpu_map: HashMap<TileCoord, TileBuffer> = gpu_vec.into_iter().collect();

    for ch in 0..4 {
        assert!((gpu_state.bucket_rgba[ch] - cpu_state.bucket_rgba[ch]).abs() <= 0.02);
    }
    assert_tile_parity(&cpu_tiles[&c11], &gpu_map[&c11], 768, "partial_edge_1_1");
}

#[test]
fn gpu_filter_preview_matches_cpu_reference_within_tolerance() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let w = 128u32;
    let h = 128u32;
    let mut src_u16 = vec![0u16; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            let fx = x as f32 / (w - 1) as f32;
            let fy = y as f32 / (h - 1) as f32;
            // Inner colored square [24..104, 24..104] on transparent periphery for blur/shadow/outline.
            if (24..104).contains(&x) && (24..104).contains(&y) {
                let a = if (32..96).contains(&x) && (32..96).contains(&y) {
                    0.95_f32
                } else {
                    0.6_f32
                };
                let r = srgb_to_linear_f32(0.15 + 0.75 * fx) * a;
                let g = srgb_to_linear_f32(0.2 + 0.65 * fy) * a;
                let b = srgb_to_linear_f32(0.75 - 0.5 * fx) * a;
                src_u16[idx] = f32_to_u16(r);
                src_u16[idx + 1] = f32_to_u16(g);
                src_u16[idx + 2] = f32_to_u16(b);
                src_u16[idx + 3] = f32_to_u16(a);
            }
        }
    }

    let below_rgba8 = vec![240u8; (w * h * 4) as usize];
    let mut sel_alpha = vec![255u8; (w * h) as usize];
    for y in 0..h {
        for x in 0..16 {
            sel_alpha[(y * w + x) as usize] = 0;
        }
    }

    let session = engine.begin_filter_preview_session(
        RectU32::new(0, 0, w, h),
        (w, h),
        (w, h),
        &src_u16,
        &below_rgba8,
        None,
        Some(&sel_alpha),
        gpu_blend_mode_id(BlendMode::Normal).unwrap(),
        1.0,
    );

    // 1. InvertColors exact sRGB-space parity.
    let inv_out = session.run_and_readback_linear_u16_for_test(&GpuFilterSpec::invert_colors());
    let center = ((64 * w + 64) * 4) as usize;
    let center_a = u16_to_f32(src_u16[center + 3]).max(1e-5);
    for ch in 0..3 {
        let srgb = linear_to_srgb_f32(u16_to_f32(src_u16[center + ch]) / center_a);
        let expected = srgb_to_linear_f32(1.0 - srgb) * center_a;
        let got = u16_to_f32(inv_out[center + ch]);
        assert!(
            (expected - got).abs() < 0.005,
            "invert mismatch ch {ch}: exp={expected}, got={got}"
        );
    }
    // Outside selection remains untouched.
    assert_eq!(&inv_out[0..4], &src_u16[0..4]);

    // 2. ToneCurves identity LUT parity.
    let mut id_luts = vec![0.0_f32; 4 * 256];
    for table in 0..4 {
        for i in 0..256 {
            id_luts[table * 256 + i] = i as f32 / 255.0;
        }
    }
    let tc_id = session.run_and_readback_linear_u16_for_test(&GpuFilterSpec::tone_curves(id_luts));
    for (idx, (&a, &b)) in src_u16.iter().zip(tc_id.iter()).enumerate() {
        assert!(
            (i32::from(a) - i32::from(b)).abs() <= 350,
            "identity tone curve mismatch at {idx}: src={a}, got={b}"
        );
    }

    // 3. HueSaturation shifts color meaningfully and preserves alpha.
    let hs_out = session
        .run_and_readback_linear_u16_for_test(&GpuFilterSpec::hue_saturation(90.0, 0.25, 0.0));
    assert!((i32::from(hs_out[center + 3]) - i32::from(src_u16[center + 3])).abs() <= 64);
    assert!(
        (i32::from(hs_out[center]) - i32::from(src_u16[center])).abs() > 2000,
        "hue_saturation had negligible effect"
    );

    // 4. BrightnessContrast & Levels.
    let bc_out = session
        .run_and_readback_linear_u16_for_test(&GpuFilterSpec::brightness_contrast(0.25, 0.35));
    assert_ne!(bc_out[center..center + 3], src_u16[center..center + 3]);

    let lv_out =
        session.run_and_readback_linear_u16_for_test(&GpuFilterSpec::levels(0.1, 1.4, 0.9));
    assert_ne!(lv_out[center..center + 3], src_u16[center..center + 3]);

    // 5. GaussianBlur spreads alpha outside original square [24..104] -> [18, 64].
    let blur_out = session.run_and_readback_linear_u16_for_test(&GpuFilterSpec::gaussian_blur(6.0));
    let outside_idx = ((64 * w + 20) * 4) as usize;
    assert_eq!(src_u16[outside_idx + 3], 0);
    assert!(
        u16_to_f32(blur_out[outside_idx + 3]) > 0.05,
        "gaussian_blur failed to spread alpha into halo: {}",
        u16_to_f32(blur_out[outside_idx + 3])
    );

    // 6. OutlineStroke & DropShadow emit colored pixels in halo around [24..104].
    let outline_out = session.run_and_readback_linear_u16_for_test(&GpuFilterSpec::outline_stroke(
        4.0,
        [1.0, 0.0, 0.0, 1.0],
    ));
    let outline_edge = ((64 * w + 22) * 4) as usize;
    assert!(u16_to_f32(outline_out[outline_edge + 3]) > 0.5);
    assert!(
        u16_to_f32(outline_out[outline_edge]) > u16_to_f32(outline_out[outline_edge + 1]) + 0.3
    );

    let shadow_out = session.run_and_readback_linear_u16_for_test(&GpuFilterSpec::drop_shadow(
        8.0,
        8.0,
        4.0,
        [0.0, 0.0, 0.2, 0.9],
    ));
    let shadow_tail = ((108 * w + 108) * 4) as usize;
    assert!(
        u16_to_f32(shadow_out[shadow_tail + 3]) > 0.1,
        "drop shadow missing in offset halo"
    );

    // 7. FilmGrain, ChromaticAberration, HalftoneDots.
    let grain_out =
        session.run_and_readback_linear_u16_for_test(&GpuFilterSpec::film_grain(0.5, false, 42));
    assert_eq!(grain_out[center + 3], src_u16[center + 3]);

    let ca_out = session
        .run_and_readback_linear_u16_for_test(&GpuFilterSpec::chromatic_aberration(4.0, false));
    assert_ne!(ca_out[center..center + 3], src_u16[center..center + 3]);

    let ht_out =
        session.run_and_readback_linear_u16_for_test(&GpuFilterSpec::halftone_dots(8.0, 0.5, 45.0));
    assert_ne!(ht_out[center..center + 3], src_u16[center..center + 3]);

    // 8. Verify blit + PresentRenderer path produces inverted pixels at center.
    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, w, h)
        .unwrap();
    renderer.apply_filter_preview_for_test(
        &engine.device,
        &engine.queue,
        &session,
        &GpuFilterSpec::invert_colors(),
    );
    let u = centered_uniforms(w, h, w, h, 1.0, 0.0);
    let (rendered, _) =
        renderer.render_existing_offscreen_for_test(&engine.device, &engine.queue, &u, w, h);
    let p90 = ((90 * w + 90) * 4) as usize;
    let b_diff = (i32::from(rendered[p90 + 2]) - i32::from(rendered[p90])).abs();
    assert!(
        b_diff > 40 && rendered[p90 + 2] > rendered[p90],
        "present blit failed to draw inverted pixels at (90, 90): {:?}",
        &rendered[p90..p90 + 4]
    );
}

#[test]
fn gpu_liquify_matches_cpu_reference_across_modes_lock_alpha_and_selection() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let cw = 320u32;
    let ch = 320u32;
    let c00 = TileCoord { x: 0, y: 0 };
    let c10 = TileCoord { x: 1, y: 0 };
    let c01 = TileCoord { x: 0, y: 1 };
    let c11 = TileCoord { x: 1, y: 1 };

    let mut seed_tiles = HashMap::new();
    for &c in &[c00, c10, c01, c11] {
        let mut buf = TileBuffer::new_empty();
        rasterize_dab_into_tile(
            &mut buf,
            c,
            &BrushDab {
                x: 256.0,
                y: 256.0,
                radius: 42.0,
                opacity: 0.9,
                hardness: 0.7,
                color: [0.85, 0.25, 0.15, 1.0],
                ..BrushDab::default()
            },
            false,
            false,
        );
        rasterize_dab_into_tile(
            &mut buf,
            c,
            &BrushDab {
                x: 242.0,
                y: 246.0,
                radius: 22.0,
                opacity: 0.95,
                hardness: 0.85,
                color: [0.1, 0.75, 0.9, 1.0],
                ..BrushDab::default()
            },
            false,
            false,
        );
        seed_tiles.insert(c, buf);
    }

    let mut sel = SelectionMask::new_empty(cw, ch);
    sel.paint_disk(256.0, 256.0, 48.0, 0.9, false);

    let dabs = vec![
        GpuLiquifyDab {
            center: [252.0, 252.0],
            delta: [6.0, -4.0],
            params: LiquifyParams {
                mode: LiquifyMode::Push,
                radius: 36.0,
                strength: 0.75,
            },
        },
        GpuLiquifyDab {
            center: [256.0, 256.0],
            delta: [0.0, 0.0],
            params: LiquifyParams {
                mode: LiquifyMode::Bloat,
                radius: 32.0,
                strength: 0.55,
            },
        },
        GpuLiquifyDab {
            center: [256.0, 256.0],
            delta: [0.0, 0.0],
            params: LiquifyParams {
                mode: LiquifyMode::Pinch,
                radius: 30.0,
                strength: 0.5,
            },
        },
        GpuLiquifyDab {
            center: [254.0, 258.0],
            delta: [0.0, 0.0],
            params: LiquifyParams {
                mode: LiquifyMode::TwirlCw,
                radius: 34.0,
                strength: 0.6,
            },
        },
        GpuLiquifyDab {
            center: [258.0, 254.0],
            delta: [0.0, 0.0],
            params: LiquifyParams {
                mode: LiquifyMode::TwirlCcw,
                radius: 34.0,
                strength: 0.5,
            },
        },
    ];

    for lock_alpha in [false, true] {
        let mut cpu_tiles = seed_tiles.clone();
        for dab in &dabs {
            apply_liquify_dab(
                &mut cpu_tiles,
                dab.center,
                dab.delta,
                dab.params,
                Some(&sel),
                lock_alpha,
                (cw, ch),
            );
        }

        let mut session = engine.begin_liquify_session(
            (cw, ch),
            (cw, ch),
            true,
            lock_alpha,
            false,
            gpu_blend_mode_id(BlendMode::Normal).unwrap(),
            1.0,
        );
        for &c in &[c00, c10, c01, c11] {
            let (ox, oy) = c.pixel_origin();
            let tw = cw.saturating_sub(ox as u32).min(TILE_SIZE);
            let th = ch.saturating_sub(oy as u32).min(TILE_SIZE);
            let mut sel_tile = vec![0u8; (TILE_SIZE * TILE_SIZE) as usize];
            for ly in 0..th {
                for lx in 0..tw {
                    sel_tile[(ly * TILE_SIZE + lx) as usize] =
                        (sel.alpha_at(ox + lx as i32, oy + ly as i32) * 255.0).round() as u8;
                }
            }
            let uploaded = session.ensure_tile_uploaded_with_encoder(
                None,
                PendingLiquifyTile {
                    coord: c,
                    active_tile: seed_tiles.get(&c).cloned(),
                    below_rgba8: Some(vec![255u8; (tw * th * 4) as usize]),
                    above_rgba8: None,
                    selection_tile: Some(sel_tile),
                },
            );
            assert!(uploaded);
        }

        let mut renderer = engine
            .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, cw, ch)
            .unwrap();
        renderer.apply_liquify_for_test(&engine.device, &engine.queue, &mut session, &dabs);
        let gpu_vec = session.finish_and_readback_tiles().unwrap();
        let gpu_map: HashMap<TileCoord, TileBuffer> = gpu_vec.into_iter().collect();

        for &c in &[c00, c10, c01, c11] {
            // Tolerance <= 520 / 65535 (~2/255 sRGB step across multi-dab bilinear warps).
            assert_tile_parity(
                &cpu_tiles[&c],
                &gpu_map[&c],
                520,
                &format!("liq_{lock_alpha}_{c:?}"),
            );
        }
        // Pixel outside selection (200, 200 in c00) must remain completely untouched.
        assert_eq!(
            gpu_map[&c00].get_pixel(200, 200),
            seed_tiles[&c00].get_pixel(200, 200)
        );
    }
}

fn solve_homography_3x3(src: [[f32; 2]; 4], dst: [[f32; 2]; 4]) -> Option<[[f32; 3]; 3]> {
    let mut a = [[0.0_f64; 9]; 8];
    for i in 0..4 {
        let (x, y) = (f64::from(src[i][0]), f64::from(src[i][1]));
        let (u, v) = (f64::from(dst[i][0]), f64::from(dst[i][1]));
        a[2 * i] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u];
        a[2 * i + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v];
    }
    for col in 0..8 {
        let mut piv = col;
        for r in (col + 1)..8 {
            if a[r][col].abs() > a[piv][col].abs() {
                piv = r;
            }
        }
        if a[piv][col].abs() < 1e-10 {
            return None;
        }
        a.swap(col, piv);
        let div = a[col][col];
        for v in &mut a[col][col..9] {
            *v /= div;
        }
        for r in 0..8 {
            if r != col {
                let f = a[r][col];
                let (piv_row, target_row) = if r < col {
                    let (top, bot) = a.split_at_mut(col);
                    (&bot[0], &mut top[r])
                } else {
                    let (top, bot) = a.split_at_mut(r);
                    (&top[col], &mut bot[0])
                };
                for (dst, src) in target_row[col..9].iter_mut().zip(&piv_row[col..9]) {
                    *dst -= f * *src;
                }
            }
        }
    }
    let h = [
        a[0][8], a[1][8], a[2][8], a[3][8], a[4][8], a[5][8], a[6][8], a[7][8], 1.0,
    ];
    Some([
        [h[0] as f32, h[1] as f32, h[2] as f32],
        [h[3] as f32, h[4] as f32, h[5] as f32],
        [h[6] as f32, h[7] as f32, h[8] as f32],
    ])
}

#[test]
fn gpu_transform_preview_matches_cpu_for_affine_perspective_and_mesh_warp() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let cw = 256u32;
    let ch = 256u32;
    let bw = 64u32;
    let bh = 64u32;
    let mut src_u16 = vec![0u16; (bw * bh * 4) as usize];
    for i in 0..(bw * bh) as usize {
        src_u16[i * 4] = f32_to_u16(srgb_to_linear_f32(0.95));
        src_u16[i * 4 + 1] = f32_to_u16(srgb_to_linear_f32(0.15));
        src_u16[i * 4 + 2] = f32_to_u16(srgb_to_linear_f32(0.15));
        src_u16[i * 4 + 3] = u16::MAX;
    }

    let mut session = engine.begin_transform_preview_session(&src_u16);
    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, cw, ch)
        .unwrap();
    let white_bg = vec![255u8; (cw * ch * 4) as usize];
    let u = centered_uniforms(cw, ch, cw, ch, 1.0, 0.0);
    let _ = renderer.render_committed_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &white_bg,
        None,
        &u,
        cw,
        ch,
    );

    // 1. ScaleRotate: translate to (140, 140), scale 1.2x.
    let mut td = bytemuck::Zeroable::zeroed();
    let set_base = |d: &mut GpuTransformUniformData, mode: u32| {
        d.mode = mode;
        d.orig_bounds = [32, 32, bw, bh];
        d.canvas_size = [cw, ch];
        d.overlay_size = [cw, ch];
        d.dirty_rect = [0, 0, cw, ch];
    };
    set_base(&mut td, 0);
    td.center = [140.0, 140.0];
    td.scale = [1.2, 1.2];
    td.rot_sin_cos = [0.0, 1.0];
    renderer.apply_transform_preview_for_test(&engine.device, &engine.queue, &mut session, td);
    let (out0, _) =
        renderer.render_existing_offscreen_for_test(&engine.device, &engine.queue, &u, cw, ch);
    let p_affine = ((140 * cw + 140) * 4) as usize;
    assert!(
        i32::from(out0[p_affine]) > i32::from(out0[p_affine + 2]) + 150,
        "affine preview should draw red at (140, 140), got {:?}",
        &out0[p_affine..p_affine + 4]
    );

    // 2. PerspectiveDeform: quad shifted to [60..140, 60..140].
    let dst_quad = [[60.0, 60.0], [140.0, 60.0], [140.0, 140.0], [60.0, 140.0]];
    let src_quad = [
        [0.0, 0.0],
        [bw as f32, 0.0],
        [bw as f32, bh as f32],
        [0.0, bh as f32],
    ];
    let h = solve_homography_3x3(dst_quad, src_quad).unwrap();
    let mut td1 = GpuTransformUniformData::zeroed();
    set_base(&mut td1, 1);
    td1.inv_h0 = [h[0][0], h[0][1], h[0][2], 0.0];
    td1.inv_h1 = [h[1][0], h[1][1], h[1][2], 0.0];
    td1.inv_h2 = [h[2][0], h[2][1], h[2][2], 0.0];
    td1.has_inv_h = 1;
    renderer.apply_transform_preview_for_test(&engine.device, &engine.queue, &mut session, td1);
    let (out1, _) =
        renderer.render_existing_offscreen_for_test(&engine.device, &engine.queue, &u, cw, ch);
    let p_persp = ((100 * cw + 100) * 4) as usize;
    assert!(i32::from(out1[p_persp]) > i32::from(out1[p_persp + 2]) + 150);
    // Previously affine-occupied (155, 155) must have cleared back to white!
    let p_old = ((155 * cw + 155) * 4) as usize;
    assert!(out1[p_old] > 240 && out1[p_old + 2] > 240);

    // 3. MeshWarp 4x4 grid shifted to [80..200, 80..200].
    let mut td2 = GpuTransformUniformData::zeroed();
    set_base(&mut td2, 2);
    td2.mesh_cols = 4;
    td2.mesh_rows = 4;
    let cw_src = bw as f32 / 3.0;
    let ch_src = bh as f32 / 3.0;
    for r in 0..4 {
        for c in 0..4 {
            td2.mesh_points[r * 4 + c] = [80.0 + c as f32 * 40.0, 80.0 + r as f32 * 40.0, 0.0, 0.0];
        }
    }
    for r in 0..3 {
        for c in 0..3 {
            let p00 = td2.mesh_points[r * 4 + c];
            let p10 = td2.mesh_points[r * 4 + c + 1];
            let p11 = td2.mesh_points[(r + 1) * 4 + c + 1];
            let p01 = td2.mesh_points[(r + 1) * 4 + c];
            let hm = solve_homography_3x3(
                [
                    [p00[0], p00[1]],
                    [p10[0], p10[1]],
                    [p11[0], p11[1]],
                    [p01[0], p01[1]],
                ],
                [[0.0, 0.0], [cw_src, 0.0], [cw_src, ch_src], [0.0, ch_src]],
            )
            .unwrap();
            let base = (r * 3 + c) * 3;
            td2.mesh_inv_h[base] = [hm[0][0], hm[0][1], hm[0][2], 0.0];
            td2.mesh_inv_h[base + 1] = [hm[1][0], hm[1][1], hm[1][2], 0.0];
            td2.mesh_inv_h[base + 2] = [hm[2][0], hm[2][1], hm[2][2], 1.0];
        }
    }
    renderer.apply_transform_preview_for_test(&engine.device, &engine.queue, &mut session, td2);
    let (out2, _) =
        renderer.render_existing_offscreen_for_test(&engine.device, &engine.queue, &u, cw, ch);
    let p_mesh = ((180 * cw + 180) * 4) as usize;
    assert!(i32::from(out2[p_mesh]) > i32::from(out2[p_mesh + 2]) + 150);

    // 4. Clear overlay cleanly back to white background.
    renderer.clear_transform_preview_for_test(&engine.device, &engine.queue, &mut session);
    let (out3, _) =
        renderer.render_existing_offscreen_for_test(&engine.device, &engine.queue, &u, cw, ch);
    assert!(out3[p_mesh] > 240 && out3[p_mesh + 1] > 240 && out3[p_mesh + 2] > 240);
}

#[test]
fn gpu_filter_preview_uses_separate_x_and_y_scales_for_nonsquare_roi() {
    use saier_scene::RectU32;

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    // Non-square ROI: 65x256 downsampled into 16x64 (scale_x = 16/65 = 0.24615, scale_y = 64/256 = 0.25).
    // A stripe near the bottom (rows 220..248) must stay aligned vertically without shifting/dropping.
    let cw = 256u32;
    let ch = 256u32;
    let roi = RectU32::new(0, 0, 65, 256);
    let (bw, bh) = (16u32, 64u32);
    let mut src_u16 = vec![0u16; (bw * bh * 4) as usize];
    let below_rgba8 = vec![255u8; (bw * bh * 4) as usize];
    for by in 55..62u32 {
        for bx in 0..bw {
            let idx = ((by * bw + bx) * 4) as usize;
            src_u16[idx] = 65_535;
            src_u16[idx + 3] = 65_535;
        }
    }

    let session = engine.begin_filter_preview_session(
        roi,
        (bw, bh),
        (cw, ch),
        &src_u16,
        &below_rgba8,
        None,
        None,
        0,
        1.0,
    );
    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, cw, ch)
        .unwrap();
    renderer.apply_filter_preview_for_test(
        &engine.device,
        &engine.queue,
        &session,
        &GpuFilterSpec::brightness_contrast(0.0, 0.0),
    );
    let u = centered_uniforms(cw, ch, 256, 256, 1.0, 0.0);
    let (out, _) =
        renderer.render_existing_offscreen_for_test(&engine.device, &engine.queue, &u, cw, ch);
    // Check pixel at (32, 232) inside the bottom stripe [220..248]: must still be red, not white.
    let idx = ((232 * cw + 32) * 4) as usize;
    assert!(
        out[idx] > 200 && out[idx + 1] < 40 && out[idx + 2] < 40,
        "bottom stripe of non-square ROI shifted/missing at (32, 232): {:?}",
        &out[idx..idx + 4]
    );
}

fn fill_solid_tile(rgba: [f32; 4]) -> TileBuffer {
    let px = [
        f32_to_u16(rgba[0] * rgba[3]),
        f32_to_u16(rgba[1] * rgba[3]),
        f32_to_u16(rgba[2] * rgba[3]),
        f32_to_u16(rgba[3]),
    ];
    TileBuffer::from_raw_pixels(vec![px; (TILE_SIZE as usize) * (TILE_SIZE as usize)])
        .expect("solid tile pixel count matches")
}

fn rgb_hsv_saturation(r: f32, g: f32, b: f32) -> f32 {
    let max_c = r.max(g).max(b);
    let min_c = r.min(g).min(b);
    if max_c <= 1e-6 {
        0.0
    } else {
        (max_c - min_c) / max_c
    }
}

#[test]
fn gpu_wet_mix_pigment_mode_matches_cpu_and_mixes_yellow_blue_to_green() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let c0 = TileCoord { x: 0, y: 0 };
    let c1 = TileCoord { x: 1, y: 0 };
    let yellow_tile = fill_solid_tile([1.0, 0.85, 0.0, 1.0]);
    let blue_tile = fill_solid_tile([0.0, 0.15, 0.95, 1.0]);

    let dabs: Vec<BrushDab> = (0..16)
        .map(|i| BrushDab {
            x: 180.0 + (i as f32) * 10.0,
            y: 128.0,
            radius: 36.0,
            opacity: 0.88,
            hardness: 0.55,
            color: [0.0, 0.15, 0.95, 1.0],
            ..BrushDab::default()
        })
        .collect();

    // Case A: Pure smudge sweeping left-to-right across yellow (0,0) -> blue (1,0) seam.
    let km_smudge_cfg = SmudgeConfig {
        persistence: 0.72,
        strength: 0.88,
        hardness: 0.55,
        paint_load: [0.0, 0.0, 0.0, 0.0],
        blending: 0.85,
        dilution: 0.0,
        keep_opacity: false,
        pigment_mix: 1.0,
        pigment_luminance_preserve: DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
        ..SmudgeConfig::default()
    };
    let rgb_smudge_cfg = SmudgeConfig {
        pigment_mix: 0.0,
        ..km_smudge_cfg
    };

    let mut cpu_km_tiles = HashMap::from([(c0, yellow_tile.clone()), (c1, blue_tile.clone())]);
    let mut cpu_km_state = SmudgeState::new();
    for dab in &dabs {
        apply_mixing_dab(
            &mut cpu_km_tiles,
            None,
            &mut cpu_km_state,
            &km_smudge_cfg,
            dab,
            false,
            None,
            None,
            None,
        );
    }

    let mut gpu_km_session =
        engine.begin_wet_mix_session(512, 256, km_smudge_cfg, false, false, None, None);
    assert!(gpu_km_session.ensure_tile_uploaded(c0, Some(&yellow_tile), None, None));
    assert!(gpu_km_session.ensure_tile_uploaded(c1, Some(&blue_tile), None, None));
    gpu_km_session.submit_dabs(&dabs[..8]);
    gpu_km_session.submit_dabs(&dabs[8..]);
    let (gpu_km_vec, gpu_km_state) = gpu_km_session.finish_and_readback().unwrap();
    let gpu_km_map: HashMap<TileCoord, TileBuffer> = gpu_km_vec.into_iter().collect();

    assert!(gpu_km_state.initialized && cpu_km_state.initialized);
    for ch in 0..4 {
        assert!(
            (gpu_km_state.bucket_rgba[ch] - cpu_km_state.bucket_rgba[ch]).abs() <= 0.02,
            "KM smudge bucket mismatch ch={ch}: cpu={:?} gpu={:?}",
            cpu_km_state.bucket_rgba,
            gpu_km_state.bucket_rgba
        );
    }
    // <= 2/255 in 16-bit (2 * 257 = 514).
    assert_tile_parity(&cpu_km_tiles[&c0], &gpu_km_map[&c0], 514, "wet_mix_km_t0");
    assert_tile_parity(&cpu_km_tiles[&c1], &gpu_km_map[&c1], 514, "wet_mix_km_t1");

    // Reference standard RGB sweep on GPU for saturation comparison.
    let mut gpu_rgb_session =
        engine.begin_wet_mix_session(512, 256, rgb_smudge_cfg, false, false, None, None);
    assert!(gpu_rgb_session.ensure_tile_uploaded(c0, Some(&yellow_tile), None, None));
    assert!(gpu_rgb_session.ensure_tile_uploaded(c1, Some(&blue_tile), None, None));
    gpu_rgb_session.submit_dabs(&dabs);
    let (gpu_rgb_vec, _) = gpu_rgb_session.finish_and_readback().unwrap();
    let gpu_rgb_map: HashMap<TileCoord, TileBuffer> = gpu_rgb_vec.into_iter().collect();

    let mut green_pixels = 0usize;
    let mut max_km_sat = 0.0_f32;
    let mut max_sat_gain = 0.0_f32;
    for lx in 0..48u32 {
        let km_px = gpu_km_map[&c1].get_pixel(lx, 128);
        let rgb_px = gpu_rgb_map[&c1].get_pixel(lx, 128);
        let kr = u16_to_f32(km_px[0]);
        let kg = u16_to_f32(km_px[1]);
        let kb = u16_to_f32(km_px[2]);
        let lr = u16_to_f32(rgb_px[0]);
        let lg = u16_to_f32(rgb_px[1]);
        let lb = u16_to_f32(rgb_px[2]);
        if kg > kr + 0.05 && kg > kb + 0.05 {
            green_pixels += 1;
            let sat_km = rgb_hsv_saturation(kr, kg, kb);
            let sat_rgb = rgb_hsv_saturation(lr, lg, lb);
            max_km_sat = max_km_sat.max(sat_km);
            max_sat_gain = max_sat_gain.max(sat_km - sat_rgb);
        }
    }
    assert!(
        green_pixels >= 12 && max_km_sat >= 0.45 && max_sat_gain >= 0.30,
        "expected vivid green transition band across yellow/blue seam: green_pixels={green_pixels}, max_km_sat={max_km_sat:.3}, max_sat_gain={max_sat_gain:.3}"
    );

    // Case B: Watercolor paint_load + pigment_mix = 1.0 exercises all 3 bucket mix branches.
    let wc_km_cfg = SmudgeConfig {
        persistence: 0.65,
        strength: 0.85,
        hardness: 0.5,
        paint_load: [0.0, 0.15, 0.95, 0.70],
        blending: 0.65,
        dilution: 0.15,
        keep_opacity: false,
        pigment_mix: 1.0,
        pigment_luminance_preserve: DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
        ..SmudgeConfig::default()
    };
    let mut cpu_wc_tiles = HashMap::from([(c0, yellow_tile.clone()), (c1, blue_tile.clone())]);
    let mut cpu_wc_state = SmudgeState::new();
    for dab in &dabs {
        apply_mixing_dab(
            &mut cpu_wc_tiles,
            None,
            &mut cpu_wc_state,
            &wc_km_cfg,
            dab,
            false,
            None,
            None,
            None,
        );
    }
    let mut gpu_wc_session =
        engine.begin_wet_mix_session(512, 256, wc_km_cfg, false, false, None, None);
    assert!(gpu_wc_session.ensure_tile_uploaded(c0, Some(&yellow_tile), None, None));
    assert!(gpu_wc_session.ensure_tile_uploaded(c1, Some(&blue_tile), None, None));
    gpu_wc_session.submit_dabs(&dabs);
    let (gpu_wc_vec, gpu_wc_state) = gpu_wc_session.finish_and_readback().unwrap();
    let gpu_wc_map: HashMap<TileCoord, TileBuffer> = gpu_wc_vec.into_iter().collect();
    for ch in 0..4 {
        assert!(
            (gpu_wc_state.bucket_rgba[ch] - cpu_wc_state.bucket_rgba[ch]).abs() <= 0.02,
            "KM watercolor bucket mismatch ch={ch}: cpu={:?} gpu={:?}",
            cpu_wc_state.bucket_rgba,
            gpu_wc_state.bucket_rgba
        );
    }
    assert_tile_parity(
        &cpu_wc_tiles[&c0],
        &gpu_wc_map[&c0],
        514,
        "wet_mix_wc_km_t0",
    );
    assert_tile_parity(
        &cpu_wc_tiles[&c1],
        &gpu_wc_map[&c1],
        514,
        "wet_mix_wc_km_t1",
    );
}

#[test]
fn gpu_brush_stamp_pigment_overlay_matches_cpu() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let coord = TileCoord { x: 0, y: 0 };
    let yellow_base = fill_solid_tile([1.0, 0.85, 0.0, 1.0]);

    let dab_km = BrushDab {
        x: 128.0,
        y: 128.0,
        radius: 28.0,
        opacity: 0.55,
        hardness: 0.70,
        color: [0.0, 0.15, 0.95, 1.0],
        pigment_mix: 1.0,
        pigment_luminance_preserve: DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
        ..BrushDab::default()
    };
    let dab_rgb = BrushDab {
        pigment_mix: 0.0,
        ..dab_km
    };

    let packed_km = GpuLiveDab::from_brush_dab(&dab_km);
    assert_eq!((packed_km.flags >> 8) & 0xff, 255);
    assert_eq!(
        (packed_km.flags >> 16) & 0xff,
        (DEFAULT_PIGMENT_LUMINANCE_PRESERVE * 255.0).round() as u32
    );
    let packed_rgb = GpuLiveDab::from_brush_dab(&dab_rgb);
    assert_eq!((packed_rgb.flags >> 8) & 0xff, 0);

    // 1. Pigment KM overlay on yellow base matches CPU and renders green.
    let mut cpu_km = yellow_base.clone();
    rasterize_dab_into_tile_with_tip(&mut cpu_km, coord, &dab_km, false, false, None, None, None);
    let gpu_km = engine
        .dispatch_brush_dabs_on_tile(&yellow_base, coord, &[dab_km], false, false)
        .expect("WGSL brush_stamp pigment KM dispatch");
    assert_tile_parity(&cpu_km, &gpu_km, 514, "brush_stamp_pigment_km");

    // 2. Standard RGB overlay (pigment_mix = 0.0) matches CPU identically.
    let mut cpu_rgb = yellow_base.clone();
    rasterize_dab_into_tile_with_tip(
        &mut cpu_rgb,
        coord,
        &dab_rgb,
        false,
        false,
        None,
        None,
        None,
    );
    let gpu_rgb = engine
        .dispatch_brush_dabs_on_tile(&yellow_base, coord, &[dab_rgb], false, false)
        .expect("WGSL brush_stamp standard RGB dispatch");
    assert_tile_parity(&cpu_rgb, &gpu_rgb, 256, "brush_stamp_pigment_off");

    let c_km = gpu_km.get_pixel(128, 128);
    let c_rgb = gpu_rgb.get_pixel(128, 128);
    let (kr, kg, kb) = (
        u16_to_f32(c_km[0]),
        u16_to_f32(c_km[1]),
        u16_to_f32(c_km[2]),
    );
    let (rr, rg, rb) = (
        u16_to_f32(c_rgb[0]),
        u16_to_f32(c_rgb[1]),
        u16_to_f32(c_rgb[2]),
    );
    assert!(
        kg > kr && kg > kb,
        "expected KM overlay center to be green, got ({kr:.3}, {kg:.3}, {kb:.3})"
    );
    assert!(
        rgb_hsv_saturation(kr, kg, kb) > rgb_hsv_saturation(rr, rg, rb) + 0.4,
        "expected KM green saturation significantly higher than standard RGB ({kr:.3},{kg:.3},{kb:.3}) vs ({rr:.3},{rg:.3},{rb:.3})"
    );

    // 3. Also verify lock_alpha parity on semi-transparent yellow base.
    let semi_yellow = fill_solid_tile([1.0, 0.85, 0.0, 0.6]);
    let mut cpu_lock = semi_yellow.clone();
    rasterize_dab_into_tile_with_tip(&mut cpu_lock, coord, &dab_km, false, true, None, None, None);
    let gpu_lock = engine
        .dispatch_brush_dabs_on_tile(&semi_yellow, coord, &[dab_km], false, true)
        .expect("WGSL brush_stamp pigment KM lock_alpha dispatch");
    assert_tile_parity(
        &cpu_lock,
        &gpu_lock,
        514,
        "brush_stamp_pigment_km_lock_alpha",
    );
}

#[test]
fn gpu_dab_packing_preserves_low_active_pigment_mix() {
    let dab_low = BrushDab {
        x: 128.0,
        y: 128.0,
        radius: 20.0,
        opacity: 0.6,
        hardness: 0.8,
        color: [0.0, 0.15, 0.95, 1.0],
        pigment_mix: 0.0019,
        pigment_luminance_preserve: DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
        ..BrushDab::default()
    };
    let packed_low = GpuLiveDab::from_brush_dab(&dab_low);
    assert_eq!(
        (packed_low.flags >> 8) & 0xff,
        1,
        "low active pigment_mix=0.0019 (>1e-4) must pack to non-zero unorm8=1"
    );

    let dab_inactive = BrushDab {
        pigment_mix: 0.0001,
        ..dab_low
    };
    let packed_inactive = GpuLiveDab::from_brush_dab(&dab_inactive);
    assert_eq!(
        (packed_inactive.flags >> 8) & 0xff,
        0,
        "pigment_mix<=1e-4 must pack to 0"
    );

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };
    let coord = TileCoord { x: 0, y: 0 };
    let yellow_base = fill_solid_tile([1.0, 0.85, 0.0, 1.0]);
    let mut cpu_low = yellow_base.clone();
    rasterize_dab_into_tile_with_tip(
        &mut cpu_low,
        coord,
        &dab_low,
        false,
        false,
        None,
        None,
        None,
    );
    let gpu_low = engine
        .dispatch_brush_dabs_on_tile(&yellow_base, coord, &[dab_low], false, false)
        .expect("WGSL brush_stamp low active pigment dispatch");
    assert_tile_parity(&cpu_low, &gpu_low, 514, "brush_stamp_low_active_pigment");
}

#[test]
fn gpu_wet_mix_pigment_4k_250px_perf_overhead() {
    use saier_brush::touched_tile_range_for_dab;
    use std::time::{Duration, Instant};

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    const CW: u32 = 4096;
    const CH: u32 = 4096;
    const MEASURE_FRAMES: usize = 16;
    const DABS_PER_FRAME: usize = 4;
    const TX_RANGE: std::ops::RangeInclusive<i32> = 2..=12;
    const TY_RANGE: std::ops::RangeInclusive<i32> = 3..=8;
    const EXPECTED_SLOTS: usize = 11 * 6;

    let tip = CustomBrushTip::builtin_by_id("bristle").unwrap();
    let base_yellow = fill_solid_tile([1.0, 0.85, 0.0, 1.0]);
    let below_white = vec![255u8; (TILE_SIZE * TILE_SIZE * 4) as usize];

    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, CW, CH)
        .unwrap();

    let make_cfg = |pigment_mix: f32| SmudgeConfig {
        persistence: 0.75,
        strength: 0.90,
        hardness: 0.50,
        paint_load: [0.0, 0.15, 0.95, 0.75],
        blending: 0.65,
        dilution: 0.15,
        keep_opacity: false,
        pigment_mix,
        pigment_luminance_preserve: DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
        ..SmudgeConfig::default()
    };

    let seed_session = |session: &mut saier_gpu::GpuWetMixSession| {
        for ty in TY_RANGE {
            for tx in TX_RANGE {
                assert!(session.ensure_tile_uploaded(
                    TileCoord { x: tx, y: ty },
                    Some(&base_yellow),
                    None,
                    Some(&below_white)
                ));
            }
        }
        assert_eq!(session.resident_coords().len(), EXPECTED_SLOTS);
        let _ = engine.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
    };

    let make_frame_dabs = |f: usize, pigment_mix: f32| -> Vec<BrushDab> {
        (0..DABS_PER_FRAME)
            .map(|j| {
                let step = f * DABS_PER_FRAME + j;
                BrushDab {
                    x: 720.0 + (step as f32) * 24.0,
                    y: 1120.0 + (step as f32) * 8.0,
                    radius: 125.0,
                    opacity: 0.88,
                    hardness: 0.50,
                    color: [0.0, 0.15, 0.95, 1.0],
                    texture_kind: BrushTextureKind::WatercolorColdPress,
                    texture_strength: 0.65,
                    texture_scale: 1.0,
                    texture_edge_only: 0.35,
                    roundness: 0.72,
                    rotation: 0.3,
                    wet_edge: 0.45,
                    dilution: 0.15,
                    binary_mode: false,
                    pigment_mix,
                    pigment_luminance_preserve: DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
                    ..BrushDab::default()
                }
            })
            .collect()
    };

    // 1. Sufficient GPU warmup (>= 150ms continuous submissions) reusing the shared PresentRenderer.
    {
        let mut warm_session =
            engine.begin_wet_mix_session(CW, CH, make_cfg(1.0), false, false, None, Some(&tip));
        seed_session(&mut warm_session);
        let warm_start = Instant::now();
        let mut warm_frame = 0usize;
        while warm_start.elapsed() < Duration::from_millis(150) || warm_frame < 6 {
            let dabs = make_frame_dabs(warm_frame % MEASURE_FRAMES, 1.0);
            if !renderer.is_tiled_atlas_mode() {
                renderer.apply_wet_mix_for_test(
                    &engine.device,
                    &engine.queue,
                    &mut warm_session,
                    &dabs,
                );
            } else {
                warm_session.submit_dabs(&dabs);
            }
            let _ = engine.device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            });
            warm_frame += 1;
        }
        assert_eq!(warm_session.resident_coords().len(), EXPECTED_SLOTS);
        let _ = warm_session.finish_and_readback().unwrap();
    }

    // 2. ABBA interleaved multi-round measurement: [0.0, 1.0, 1.0, 0.0] x 4 rounds.
    let mut rgb_samples_ms = Vec::with_capacity(MEASURE_FRAMES * 8);
    let mut km_samples_ms = Vec::with_capacity(MEASURE_FRAMES * 8);
    for _round in 0..4 {
        for &pigment_mix in &[0.0_f32, 1.0_f32, 1.0_f32, 0.0_f32] {
            let mut session = engine.begin_wet_mix_session(
                CW,
                CH,
                make_cfg(pigment_mix),
                false,
                false,
                None,
                Some(&tip),
            );
            seed_session(&mut session);

            for f in 0..MEASURE_FRAMES {
                let frame_dabs = make_frame_dabs(f, pigment_mix);
                for dab in &frame_dabs {
                    let (min_tx, max_tx, min_ty, max_ty) = touched_tile_range_for_dab(dab);
                    for ty in min_ty..=max_ty {
                        for tx in min_tx..=max_tx {
                            assert!(
                                session.has_tile(TileCoord { x: tx, y: ty }),
                                "dab at ({}, {}) touched unmapped tile ({tx}, {ty}) causing PAGE_UNMAPPED early exit",
                                dab.x,
                                dab.y
                            );
                        }
                    }
                    let rot_pad = (dab.radius * 1.45).ceil() as i32 + 1;
                    let pad_min_tx = (dab.x.floor() as i32 - rot_pad).div_euclid(TILE_SIZE as i32);
                    let pad_max_tx = (dab.x.ceil() as i32 + rot_pad).div_euclid(TILE_SIZE as i32);
                    let pad_min_ty = (dab.y.floor() as i32 - rot_pad).div_euclid(TILE_SIZE as i32);
                    let pad_max_ty = (dab.y.ceil() as i32 + rot_pad).div_euclid(TILE_SIZE as i32);
                    for ty in pad_min_ty..=pad_max_ty {
                        for tx in pad_min_tx..=pad_max_tx {
                            assert!(
                                session.has_tile(TileCoord { x: tx, y: ty }),
                                "rot_pad box touched unmapped tile ({tx}, {ty})"
                            );
                        }
                    }
                }

                let t0 = Instant::now();
                if !renderer.is_tiled_atlas_mode() {
                    renderer.apply_wet_mix_for_test(
                        &engine.device,
                        &engine.queue,
                        &mut session,
                        &frame_dabs,
                    );
                } else {
                    session.submit_dabs(&frame_dabs);
                }
                let _ = engine.device.poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: None,
                });
                let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
                assert_eq!(
                    session.resident_coords().len(),
                    EXPECTED_SLOTS,
                    "slot_count drifted during submission (unexpected PAGE_UNMAPPED or eviction)"
                );
                if pigment_mix <= 1e-4 {
                    rgb_samples_ms.push(elapsed_ms);
                } else {
                    km_samples_ms.push(elapsed_ms);
                }
            }
            let _ = session.finish_and_readback().unwrap();
        }
    }

    let stats = |samples: &mut Vec<f64>| -> (f64, f64) {
        let mean = samples.iter().sum::<f64>() / (samples.len() as f64);
        samples.sort_by(|a, b| a.total_cmp(b));
        let mid = samples.len() / 2;
        let median = if samples.len().is_multiple_of(2) {
            (samples[mid - 1] + samples[mid]) * 0.5
        } else {
            samples[mid]
        };
        (median, mean)
    };

    let (rgb_med_ms, rgb_mean_ms) = stats(&mut rgb_samples_ms);
    let (km_med_ms, km_mean_ms) = stats(&mut km_samples_ms);
    let overhead_ms = km_med_ms - rgb_med_ms;
    let overhead_pct = if rgb_med_ms > 1e-6 {
        (overhead_ms / rgb_med_ms) * 100.0
    } else {
        0.0
    };

    println!(
        "[perf] M9-01 4096x4096 250px ABBA x4 (4 dabs/frame, ColdPress+bristle+wet_edge, n={}): StandardRgb median={rgb_med_ms:.3} ms (mean={rgb_mean_ms:.3} ms) | PigmentKM median={km_med_ms:.3} ms (mean={km_mean_ms:.3} ms) | delta={overhead_ms:+.3} ms ({overhead_pct:+.1}%)",
        rgb_samples_ms.len()
    );

    if std::env::var("SAIER_PERF_STRICT").is_ok() {
        assert!(
            km_med_ms < 50.0,
            "4K 250px Pigment KM frame median {km_med_ms:.3} ms exceeded strict 50ms threshold"
        );
        assert!(
            overhead_ms < 25.0,
            "4K 250px Pigment KM overhead {overhead_ms:+.3} ms ({overhead_pct:+.1}%) exceeded strict budget"
        );
    }
}

#[test]
fn gpu_color_management_display_p3_and_cmyk_soft_proof_parity() {
    use saier_scene::{
        linear_to_srgb_u8, soft_proof_linear_rgb, srgb_u8_to_linear, ColorGamut, OutputColorSpace,
        SoftProofConfig, SoftProofProfile,
    };

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let (cw, ch) = (64u32, 64u32);
    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, cw, ch)
        .unwrap();

    // Neon green in Display P3 [0, 255, 0] -> outside sRGB; DisplayP3 output passes it intact while sRGB output clamps/shifts red channel upward.
    let mut rgba = vec![0u8; (cw * ch * 4) as usize];
    for px in rgba.as_chunks_mut::<4>().0 {
        px[0] = 0;
        px[1] = 255;
        px[2] = 0;
        px[3] = 255;
    }
    let u = centered_uniforms(cw, ch, cw, ch, 1.0, 0.0);

    // 1. DisplayP3 working -> DisplayP3 output: pass-through preserves [0, 255, 0].
    renderer.set_color_management(saier_gpu::GpuColorManagement {
        doc_gamut: ColorGamut::DisplayP3,
        output_space: OutputColorSpace::DisplayP3,
        soft_proof: SoftProofConfig::default(),
    });
    let (p3_out, _) = renderer.render_committed_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &rgba,
        None,
        &u,
        cw,
        ch,
    );
    let c_idx = ((32 * cw + 32) * 4) as usize;
    assert!(
        p3_out[c_idx] < 5 && p3_out[c_idx + 1] > 250,
        "Display P3 passthrough altered pixel: {:?}",
        &p3_out[c_idx..c_idx + 4]
    );

    // 2. DisplayP3 working -> sRGB output converts P3 green cleanly.
    renderer.set_color_management(saier_gpu::GpuColorManagement {
        doc_gamut: ColorGamut::DisplayP3,
        output_space: OutputColorSpace::Srgb,
        soft_proof: SoftProofConfig::default(),
    });
    let (srgb_out, _) =
        renderer.render_existing_offscreen_for_test(&engine.device, &engine.queue, &u, cw, ch);
    assert!(srgb_out[c_idx + 1] > 235);

    // 3. CMYK Soft Proofing matches CPU reference (`soft_proof_linear_rgb`).
    let proof_cfg = SoftProofConfig {
        profile: SoftProofProfile::JapanColor2001Coated,
        gamut_warning: false,
        simulate_paper_white: false,
        ..SoftProofConfig::default()
    };
    let mut blue_rgba = vec![0u8; (cw * ch * 4) as usize];
    for px in blue_rgba.as_chunks_mut::<4>().0 {
        px[0] = 0;
        px[1] = 60;
        px[2] = 255;
        px[3] = 255;
    }
    renderer.set_color_management(saier_gpu::GpuColorManagement {
        doc_gamut: ColorGamut::Srgb,
        output_space: OutputColorSpace::Srgb,
        soft_proof: proof_cfg,
    });
    let (gpu_proof, _) = renderer.render_committed_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &blue_rgba,
        None,
        &u,
        cw,
        ch,
    );
    let lin_in = [
        srgb_u8_to_linear(0),
        srgb_u8_to_linear(60),
        srgb_u8_to_linear(255),
    ];
    let (cpu_lin, oog) = soft_proof_linear_rgb(lin_in, ColorGamut::Srgb, proof_cfg);
    assert!(oog);
    let cpu_u8 = [
        linear_to_srgb_u8(cpu_lin[0]),
        linear_to_srgb_u8(cpu_lin[1]),
        linear_to_srgb_u8(cpu_lin[2]),
    ];
    for ch_i in 0..3 {
        let diff = (i32::from(gpu_proof[c_idx + ch_i]) - i32::from(cpu_u8[ch_i])).abs();
        assert!(
            diff <= 3,
            "GPU vs CPU CMYK soft proof mismatch on channel {ch_i}: gpu={} cpu={}",
            gpu_proof[c_idx + ch_i],
            cpu_u8[ch_i]
        );
    }

    // 4. Gamut Warning shifts out-of-gamut pixel toward warning overlay.
    renderer.set_color_management(saier_gpu::GpuColorManagement {
        doc_gamut: ColorGamut::Srgb,
        output_space: OutputColorSpace::Srgb,
        soft_proof: SoftProofConfig {
            gamut_warning: true,
            ..proof_cfg
        },
    });
    let (warn_out, _) =
        renderer.render_existing_offscreen_for_test(&engine.device, &engine.queue, &u, cw, ch);
    let total_diff = (i32::from(warn_out[c_idx]) - i32::from(gpu_proof[c_idx])).abs()
        + (i32::from(warn_out[c_idx + 1]) - i32::from(gpu_proof[c_idx + 1])).abs()
        + (i32::from(warn_out[c_idx + 2]) - i32::from(gpu_proof[c_idx + 2])).abs();
    assert!(
        total_diff > 60,
        "gamut warning should visibly mark out-of-gamut blue: warn={:?}, proof={:?}",
        &warn_out[c_idx..c_idx + 4],
        &gpu_proof[c_idx..c_idx + 4]
    );
}

#[test]
fn m9_02_gpu_watercolor_diffusion_matches_cpu_within_tolerance() {
    use saier_brush::{diffuse_watercolor_buffers, sample_paper_height, MediaPhysicsParams};

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let w = 128u32;
    let h = 128u32;
    let len = (w * h) as usize;

    let mut base_color = vec![[0.0_f32; 4]; len];
    let mut base_wet = vec![0.0_f32; len];
    let mut paper_height = vec![0.0_f32; len];

    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) as usize;
            paper_height[idx] = sample_paper_height(
                x as i32,
                y as i32,
                BrushTextureKind::WatercolorColdPress,
                1.0,
                None,
            );
            if (12..116).contains(&x) && (12..116).contains(&y) {
                let a = 0.85_f32;
                base_wet[idx] = 0.85;
                if x < 64 {
                    base_color[idx] = [0.95 * a, 0.80 * a, 0.05 * a, a];
                } else {
                    base_color[idx] = [0.05 * a, 0.15 * a, 0.90 * a, a];
                }
            }
        }
    }

    let params = MediaPhysicsParams {
        water_amount: 0.80,
        water_diffusion: 0.75,
        granulation: 0.60,
        backrun_strength: 0.65,
        pigment_mix: 1.0,
        pigment_luminance_preserve: DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
        ..MediaPhysicsParams::default()
    };

    for lock_alpha in [false, true] {
        let mut cpu_color = base_color.clone();
        let mut cpu_wet = base_wet.clone();
        diffuse_watercolor_buffers(
            &mut cpu_color,
            &mut cpu_wet,
            &paper_height,
            w as usize,
            h as usize,
            &params,
            lock_alpha,
        );

        let mut gpu_color = base_color.clone();
        let mut gpu_wet = base_wet.clone();
        engine
            .diffuse_watercolor_buffers(
                &mut gpu_color,
                &mut gpu_wet,
                &paper_height,
                w,
                h,
                &params,
                lock_alpha,
            )
            .expect("GPU watercolor diffusion dispatch");

        let mut max_color_err = 0.0_f32;
        let mut max_wet_err = 0.0_f32;
        for idx in 0..len {
            for ch in 0..4 {
                max_color_err = max_color_err.max((cpu_color[idx][ch] - gpu_color[idx][ch]).abs());
            }
            max_wet_err = max_wet_err.max((cpu_wet[idx] - gpu_wet[idx]).abs());
        }
        assert!(
            max_color_err < 0.005,
            "GPU/CPU watercolor color parity diff too large (lock_alpha={lock_alpha}): {max_color_err}"
        );
        assert!(
            max_wet_err < 0.005,
            "GPU/CPU watercolor wetness parity diff too large (lock_alpha={lock_alpha}): {max_wet_err}"
        );

        // Verify green KM pigment interface band around x = 64.
        let mut green_interface_count = 0usize;
        for x in 61..=66u32 {
            let px = gpu_color[(64 * w + x) as usize];
            if px[1] > px[0] + 0.02 && px[1] > px[2] + 0.02 {
                green_interface_count += 1;
            }
        }
        assert!(
            green_interface_count >= 2,
            "expected green KM interface band near x=64 (lock_alpha={lock_alpha}), count={green_interface_count}"
        );
    }

    // No-op fast path for inactive params / empty dimensions.
    let mut noop_color = base_color.clone();
    let mut noop_wet = base_wet.clone();
    engine
        .diffuse_watercolor_buffers(
            &mut noop_color,
            &mut noop_wet,
            &paper_height,
            w,
            h,
            &MediaPhysicsParams::default(),
            false,
        )
        .expect("inactive watercolor params should succeed as no-op");
    assert_eq!(noop_color, base_color);
    assert_eq!(noop_wet, base_wet);
}

#[test]
fn m9_02_gpu_impasto_relief_matches_cpu_within_tolerance() {
    use saier_scene::{apply_impasto_relief_to_buffer, ImpastoLighting};

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let w = 128usize;
    let h = 128usize;
    let pad_w = w + 2;
    let pad_h = h + 2;

    let mut base_color = vec![[0.0_f32; 4]; w * h];
    for y in 0..h {
        for x in 0..w {
            if x < 112 {
                let a = 0.90_f32;
                base_color[y * w + x] = [0.45 * a, 0.28 * a, 0.18 * a, a];
            }
        }
    }

    let build_height = |px_i: isize, py_i: isize| -> f32 {
        let fx = px_i.clamp(0, (w - 1) as isize) as usize;
        let fy = py_i.clamp(0, (h - 1) as isize) as usize;
        // Exact flat plateau in [0..24, 0..24] so Sobel gradient is zero -> zero shift.
        if fx < 24 && fy < 24 {
            return 0.50;
        }
        // Ridge + sinusoidal bristle texture across active area.
        let dx = fx as f32 - 64.0;
        let dy = fy as f32 - 64.0;
        let ridge = (1.0 - (dx * dx + dy * dy).sqrt() / 48.0).clamp(0.0, 1.0);
        let bristle = 0.18 * (fy as f32 * 0.45).sin() * (fx as f32 * 0.12).cos();
        (ridge * 0.75 + bristle + 0.15).clamp(0.0, 1.0)
    };
    let build_gloss = |px_i: isize, py_i: isize| -> f32 {
        let fx = px_i.clamp(0, (w - 1) as isize) as f32;
        let fy = py_i.clamp(0, (h - 1) as isize) as f32;
        (0.2 + 0.7 * ((fx + fy) / 256.0)).clamp(0.0, 1.0)
    };

    let mut height_unpadded = vec![0.0_f32; w * h];
    let mut gloss_unpadded = vec![0.0_f32; w * h];
    for y in 0..h {
        for x in 0..w {
            height_unpadded[y * w + x] = build_height(x as isize, y as isize);
            gloss_unpadded[y * w + x] = build_gloss(x as isize, y as isize);
        }
    }

    let mut height_padded = vec![0.0_f32; pad_w * pad_h];
    let mut gloss_padded = vec![0.0_f32; pad_w * pad_h];
    for py in 0..pad_h {
        for px in 0..pad_w {
            height_padded[py * pad_w + px] = build_height(px as isize - 1, py as isize - 1);
            gloss_padded[py * pad_w + px] = build_gloss(px as isize - 1, py as isize - 1);
        }
    }

    let lighting = ImpastoLighting {
        enabled: true,
        azimuth_deg: 315.0,
        elevation_deg: 42.0,
        strength: 1.35,
        specular: 0.85,
    };

    for (label, h_map, g_map) in [
        ("padded", height_padded.as_slice(), gloss_padded.as_slice()),
        (
            "unpadded",
            height_unpadded.as_slice(),
            gloss_unpadded.as_slice(),
        ),
        (
            "padded_h_unpadded_g",
            height_padded.as_slice(),
            gloss_unpadded.as_slice(),
        ),
    ] {
        let mut cpu_buf = base_color.clone();
        apply_impasto_relief_to_buffer(&mut cpu_buf, w, h, h_map, g_map, lighting);

        let mut gpu_buf = base_color.clone();
        engine
            .apply_impasto_relief_buffer(&mut gpu_buf, w as u32, h as u32, h_map, g_map, lighting)
            .expect("GPU impasto relief dispatch");

        let mut max_err = 0.0_f32;
        for idx in 0..(w * h) {
            for ch in 0..4 {
                max_err = max_err.max((cpu_buf[idx][ch] - gpu_buf[idx][ch]).abs());
            }
        }
        assert!(
            max_err <= 1.0 / 255.0,
            "GPU/CPU impasto parity diff too large ({label}): {max_err}"
        );

        // Exact zero shift on interior of flat plateau [2..20, 2..20].
        for y in 2..20 {
            for x in 2..20 {
                let idx = y * w + x;
                assert_eq!(
                    gpu_buf[idx], base_color[idx],
                    "flat plateau pixel shifted at ({x}, {y}) ({label})"
                );
            }
        }
        // Transparent pixels remain [0; 4].
        for y in 0..h {
            for x in 112..w {
                assert_eq!(gpu_buf[y * w + x], [0.0; 4]);
            }
        }
    }
}

#[test]
fn m9_02_gpu_media_physics_realtime_benchmark() {
    use saier_brush::{diffusion_step_count, sample_paper_height, MediaPhysicsParams};
    use saier_scene::ImpastoLighting;
    use std::time::Instant;

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let w = 512u32;
    let h = 512u32;
    let len = (w * h) as usize;

    let mut wc_color = vec![[0.0_f32; 4]; len];
    let mut wc_wet = vec![0.0_f32; len];
    let mut paper = vec![0.0_f32; len];
    let mut height_pad = vec![0.0_f32; ((w + 2) * (h + 2)) as usize];
    let mut gloss = vec![0.5_f32; len];

    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) as usize;
            paper[idx] = sample_paper_height(
                x as i32,
                y as i32,
                BrushTextureKind::WatercolorColdPress,
                1.0,
                None,
            );
            wc_wet[idx] = 0.8;
            wc_color[idx] = if x < w / 2 {
                [0.80, 0.65, 0.05, 0.85]
            } else {
                [0.05, 0.15, 0.80, 0.85]
            };
            gloss[idx] = (0.25 + 0.6 * ((x + y) as f32 / (w + h) as f32)).clamp(0.0, 1.0);
        }
    }
    for py in 0..(h + 2) {
        for px in 0..(w + 2) {
            let fx = px as f32 - 256.0;
            let fy = py as f32 - 256.0;
            height_pad[(py * (w + 2) + px) as usize] =
                (0.5 + 0.4 * (fx * 0.05).sin() * (fy * 0.05).cos()).clamp(0.0, 1.0);
        }
    }

    let wc_params = MediaPhysicsParams {
        water_amount: 0.8,
        water_diffusion: 0.75,
        granulation: 0.6,
        backrun_strength: 0.65,
        pigment_mix: 1.0,
        pigment_luminance_preserve: DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
        ..MediaPhysicsParams::default()
    };
    assert_eq!(diffusion_step_count(wc_params.water_diffusion), 4);
    let lighting = ImpastoLighting::default();

    // Warmup both pipelines.
    {
        let mut c_warm = wc_color.clone();
        let mut w_warm = wc_wet.clone();
        engine
            .diffuse_watercolor_buffers(&mut c_warm, &mut w_warm, &paper, w, h, &wc_params, false)
            .unwrap();
        engine
            .apply_impasto_relief_buffer(&mut c_warm, w, h, &height_pad, &gloss, lighting)
            .unwrap();
    }

    let mut c_bench = wc_color.clone();
    let mut w_bench = wc_wet.clone();
    let t_wc = Instant::now();
    engine
        .diffuse_watercolor_buffers(&mut c_bench, &mut w_bench, &paper, w, h, &wc_params, false)
        .unwrap();
    let wc_ms = t_wc.elapsed().as_secs_f64() * 1000.0;

    let t_imp = Instant::now();
    engine
        .apply_impasto_relief_buffer(&mut c_bench, w, h, &height_pad, &gloss, lighting)
        .unwrap();
    let imp_ms = t_imp.elapsed().as_secs_f64() * 1000.0;

    println!(
        "[perf] M9-02 512x512 GPU media physics: watercolor_diffusion(4 steps + gran/backrun)={wc_ms:.2} ms, impasto_relief={imp_ms:.2} ms"
    );

    assert!(
        wc_ms < 250.0,
        "512x512 GPU watercolor diffusion latency too high: {wc_ms:.2} ms"
    );
    assert!(
        imp_ms < 250.0,
        "512x512 GPU impasto relief latency too high: {imp_ms:.2} ms"
    );
    if std::env::var("SAIER_PERF_STRICT").is_ok() {
        assert!(
            wc_ms < 40.0,
            "strict 512x512 GPU watercolor diffusion exceeded 40 ms: {wc_ms:.2} ms"
        );
        assert!(
            imp_ms < 25.0,
            "strict 512x512 GPU impasto relief exceeded 25 ms: {imp_ms:.2} ms"
        );
    }
}

#[test]
fn m9_02_gpu_isolated_dab_conserves_alpha_and_matches_cpu() {
    use saier_brush::{diffuse_watercolor_buffers, MediaPhysicsParams};

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let w = 17u32;
    let h = 17u32;
    let len = (w * h) as usize;
    let mut cpu_color = vec![[0.0_f32; 4]; len];
    let mut cpu_wet = vec![0.0_f32; len];
    let paper = vec![0.0_f32; len];

    let center = (8 * w + 8) as usize;
    cpu_color[center] = [0.8, 0.2, 0.1, 1.0];
    cpu_wet[center] = 1.0;

    let before_alpha: f32 = cpu_color.iter().map(|c| c[3]).sum();
    let mut gpu_color = cpu_color.clone();
    let mut gpu_wet = cpu_wet.clone();

    let params = MediaPhysicsParams {
        water_amount: 1.0,
        water_diffusion: 1.0,
        granulation: 0.0,
        backrun_strength: 0.0,
        pigment_mix: 0.0,
        ..MediaPhysicsParams::default()
    };

    diffuse_watercolor_buffers(
        &mut cpu_color,
        &mut cpu_wet,
        &paper,
        w as usize,
        h as usize,
        &params,
        false,
    );
    engine
        .diffuse_watercolor_buffers(&mut gpu_color, &mut gpu_wet, &paper, w, h, &params, false)
        .expect("GPU isolated dab diffusion");

    let gpu_after_alpha: f32 = gpu_color.iter().map(|c| c[3]).sum();
    assert!(
        gpu_after_alpha <= before_alpha + 1e-3,
        "GPU isolated wet pixel must conserve total alpha: before={before_alpha}, after={gpu_after_alpha}"
    );
    assert!(
        gpu_color[center][3] < 1.0,
        "GPU center pixel must debit outgoing pigment to neighbors (got {})",
        gpu_color[center][3]
    );
    for idx in 0..len {
        for ch in 0..4 {
            assert!(
                (cpu_color[idx][ch] - gpu_color[idx][ch]).abs() < 1e-4,
                "CPU/GPU isolated dab mismatch at idx={idx}, ch={ch}: cpu={}, gpu={}",
                cpu_color[idx][ch],
                gpu_color[idx][ch]
            );
        }
    }
}

#[test]
fn m9_02_gpu_media_physics_rejects_oversized_buffers_cleanly() {
    use saier_brush::MediaPhysicsParams;
    use saier_scene::ImpastoLighting;

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let params = MediaPhysicsParams {
        water_amount: 0.8,
        water_diffusion: 0.5,
        ..MediaPhysicsParams::default()
    };
    let mut dummy_color = Vec::new();
    let mut dummy_wet = Vec::new();
    let dummy_paper = Vec::new();

    // 65536x65536 * 16 bytes = 64 GiB -> far exceeds max_storage_buffer_binding_size / max_buffer_size.
    let wc_res = engine.diffuse_watercolor_buffers(
        &mut dummy_color,
        &mut dummy_wet,
        &dummy_paper,
        65_536,
        65_536,
        &params,
        false,
    );
    assert!(
        matches!(wc_res, Err(GpuError::CanvasDimensionsExceedDeviceLimit { .. })),
        "expected CanvasDimensionsExceedDeviceLimit for oversized watercolor dispatch, got {wc_res:?}"
    );

    let imp_res = engine.apply_impasto_relief_buffer(
        &mut dummy_color,
        65_536,
        65_536,
        &dummy_paper,
        &dummy_paper,
        ImpastoLighting::default(),
    );
    assert!(
        matches!(imp_res, Err(GpuError::CanvasDimensionsExceedDeviceLimit { .. })),
        "expected CanvasDimensionsExceedDeviceLimit for oversized impasto dispatch, got {imp_res:?}"
    );
}

#[test]
fn m9_03_gpu_brush_stamp_dual_brush_all_modes_match_cpu() {
    use saier_brush::{rasterize_dab_into_tile_with_tips, DualBrushBlendMode};

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let primary_tip = CustomBrushTip::builtin_flat_bristle();
    let dual_tips = [
        ("charcoal_rough", CustomBrushTip::builtin_charcoal_rough()),
        ("speckle", CustomBrushTip::builtin_speckle()),
    ];
    let modes = [
        DualBrushBlendMode::Multiply,
        DualBrushBlendMode::Subtract,
        DualBrushBlendMode::Min,
        DualBrushBlendMode::Overlay,
    ];
    let coord = TileCoord { x: 0, y: 0 };

    for (dt_name, dual_tip) in &dual_tips {
        for mode in modes {
            let dab = BrushDab {
                x: 128.0,
                y: 128.0,
                radius: 38.0,
                opacity: 0.85,
                hardness: 0.55,
                color: [0.78, 0.28, 0.42, 1.0],
                roundness: 0.72,
                rotation: 0.45,
                wet_edge: 0.25,
                dilution: 0.1,
                dual_tip_strength: 0.82,
                dual_tip_scale: 0.85,
                dual_tip_rotation: 0.63,
                dual_tip_offset: [0.31, 0.67],
                dual_tip_blend: mode,
                ..BrushDab::default()
            };

            let mut cpu_tile = TileBuffer::new_empty();
            rasterize_dab_into_tile_with_tips(
                &mut cpu_tile,
                coord,
                &dab,
                false,
                false,
                None,
                None,
                Some(&primary_tip),
                Some(dual_tip),
            );

            let gpu_tile = engine
                .dispatch_brush_dabs_on_tile_with_dual_tip(
                    &TileBuffer::new_empty(),
                    coord,
                    &[dab],
                    false,
                    false,
                    None,
                    Some(&primary_tip),
                    Some(dual_tip),
                )
                .expect("GPU dual-brush stamp dispatch");

            assert_tile_parity(
                &cpu_tile,
                &gpu_tile,
                514,
                &format!("m9_03_dual_{dt_name}_{mode:?}"),
            );
        }
    }
}

#[test]
fn m9_03_gpu_wet_mix_dual_brush_and_color_dynamics_match_cpu() {
    use saier_brush::{
        apply_mixing_dab_with_dual_tip, BrushPreset, DabGenerator, DualBrushBlendMode, StrokePoint,
    };

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let mut preset = BrushPreset::default_foliage_dynamics(28.0);
    preset.seed = 42_007;
    preset.dual_tip_id = Some("charcoal_rough".to_owned());
    preset.dual_tip_scale = 0.90;
    preset.dual_tip_scatter = 0.35;
    preset.dual_tip_strength = 0.75;
    preset.dual_tip_blend = DualBrushBlendMode::Multiply;

    let primary_tip = CustomBrushTip::builtin_speckle();
    let dual_tip = CustomBrushTip::builtin_charcoal_rough();

    let fg = [0.18, 0.62, 0.24, 1.0];
    let bg = [0.85, 0.58, 0.14, 1.0];
    let points = [
        StrokePoint {
            x: 80.0,
            y: 120.0,
            pressure: 0.35,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
        StrokePoint {
            x: 115.0,
            y: 125.0,
            pressure: 0.72,
            tilt_x: 0.1,
            tilt_y: 0.0,
            time_ms: 16.0,
        },
        StrokePoint {
            x: 155.0,
            y: 132.0,
            pressure: 0.95,
            tilt_x: 0.0,
            tilt_y: -0.1,
            time_ms: 32.0,
        },
        StrokePoint {
            x: 190.0,
            y: 128.0,
            pressure: 0.55,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 48.0,
        },
    ];

    let mut gen = DabGenerator::new();
    let mut dabs = Vec::new();
    for pt in points {
        dabs.extend(gen.add_point_with_secondary(&preset, fg, Some(bg), pt));
    }
    dabs.extend(gen.finish_stroke_with_secondary(&preset, fg, Some(bg)));
    assert!(
        dabs.len() >= 4,
        "expected multi-dab stroke from foliage dynamics, got {}",
        dabs.len()
    );

    let mut seed0 = TileBuffer::new_empty();
    rasterize_dab_into_tile(
        &mut seed0,
        TileCoord { x: 0, y: 0 },
        &BrushDab {
            x: 140.0,
            y: 128.0,
            radius: 100.0,
            opacity: 1.0,
            hardness: 0.85,
            color: [0.85, 0.25, 0.2, 1.0],
            ..BrushDab::default()
        },
        false,
        false,
    );

    let wc_config = SmudgeConfig {
        persistence: 0.70,
        strength: 0.88,
        hardness: 0.5,
        paint_load: [0.22, 0.65, 0.28, 0.85],
        blending: 0.60,
        dilution: 0.15,
        keep_opacity: false,
        ..SmudgeConfig::default()
    };

    let mut cpu_tiles = HashMap::new();
    cpu_tiles.insert(TileCoord { x: 0, y: 0 }, seed0.clone());
    let mut cpu_state = SmudgeState::new();
    for dab in &dabs {
        apply_mixing_dab_with_dual_tip(
            &mut cpu_tiles,
            None,
            &mut cpu_state,
            &wc_config,
            dab,
            false,
            None,
            None,
            Some(&primary_tip),
            Some(&dual_tip),
        );
    }

    let mut gpu_session = engine.begin_wet_mix_session_with_dual_tip(
        256,
        256,
        wc_config,
        false,
        false,
        None,
        Some(&primary_tip),
        Some(&dual_tip),
    );
    assert!(gpu_session.ensure_tile_uploaded(TileCoord { x: 0, y: 0 }, Some(&seed0), None, None));
    gpu_session.submit_dabs(&dabs);
    let (gpu_tiles_vec, gpu_state) = gpu_session.finish_and_readback().unwrap();
    let gpu_tiles: HashMap<TileCoord, TileBuffer> = gpu_tiles_vec.into_iter().collect();

    assert!(gpu_state.initialized && cpu_state.initialized);
    assert_tile_parity(
        &cpu_tiles[&TileCoord { x: 0, y: 0 }],
        &gpu_tiles[&TileCoord { x: 0, y: 0 }],
        514,
        "m9_03_wet_mix_dual_brush",
    );
}

#[test]
fn m9_03_gpu_live_dab_dual_brush_and_inactive_fast_path() {
    use saier_brush::DualBrushBlendMode;

    assert_eq!(std::mem::size_of::<GpuLiveDab>(), 80);

    // Verify bit packing preserves existing bits and packs dual-tip blend & strength cleanly.
    let dab = BrushDab {
        x: 128.0,
        y: 128.0,
        radius: 36.0,
        opacity: 0.92,
        hardness: 0.5,
        color: [0.15, 0.35, 0.85, 1.0],
        texture_kind: BrushTextureKind::CharcoalGrain,
        binary_mode: true,
        pigment_mix: 0.4,
        pigment_luminance_preserve: 0.7,
        dual_tip_strength: 0.78,
        dual_tip_scale: 0.85,
        dual_tip_rotation: 0.42,
        dual_tip_offset: [0.25, 0.62],
        dual_tip_blend: DualBrushBlendMode::Overlay,
        ..BrushDab::default()
    };
    let packed = GpuLiveDab::from_brush_dab(&dab);
    assert_eq!(packed.flags & 0x0f, 4); // CharcoalGrain
    assert_ne!(packed.flags & 0x10, 0); // binary_mode
    assert_eq!(
        (packed.flags >> 5) & 0x3,
        DualBrushBlendMode::Overlay.to_u32()
    );
    assert_eq!((packed.flags >> 24) & 0xff, (0.78_f32 * 255.0 + 0.5) as u32);
    assert!((packed.dual_scale - 0.85).abs() < 1e-6);
    assert!((packed.dual_rotation - 0.42).abs() < 1e-6);
    assert!((packed.dual_offset_x - 0.25).abs() < 1e-6);
    assert!((packed.dual_offset_y - 0.62).abs() < 1e-6);

    // Inactive dual tip packs strength == 0.
    let inactive_packed = GpuLiveDab::from_brush_dab(&BrushDab::default());
    assert_eq!((inactive_packed.flags >> 24) & 0xff, 0);

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let cw = 256u32;
    let ch = 256u32;
    let primary_tip = CustomBrushTip::builtin_flat_bristle();
    let dual_tip = CustomBrushTip::builtin_charcoal_rough();
    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, cw, ch)
        .unwrap();
    renderer.set_live_brush_assets_with_dual_tip_for_test(
        &engine.device,
        &engine.queue,
        Some(&primary_tip),
        None,
        Some(&dual_tip),
    );

    let canvas = vec![255u8; (cw * ch * 4) as usize];
    let live_dab = GpuLiveDab::from_brush_dab(&BrushDab {
        x: 128.0,
        y: 128.0,
        radius: 40.0,
        opacity: 0.95,
        hardness: 0.5,
        color: [0.1, 0.25, 0.9, 1.0],
        roundness: 0.7,
        rotation: 0.3,
        dual_tip_strength: 0.85,
        dual_tip_scale: 0.75,
        dual_tip_rotation: 0.55,
        dual_tip_offset: [0.2, 0.4],
        dual_tip_blend: DualBrushBlendMode::Multiply,
        ..BrushDab::default()
    });
    let live_out = renderer.render_live_dab_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &canvas,
        &[live_dab],
        &centered_uniforms(cw, ch, cw, ch, 1.0, 0.0),
        cw,
        ch,
    );
    let mut min_blue_delta = i32::MAX;
    let mut max_blue_delta = 0i32;
    for y in 110..=146u32 {
        for x in 110..=146u32 {
            let idx = ((y * cw + x) * 4) as usize;
            let delta = i32::from(live_out[idx + 2]) - i32::from(live_out[idx]);
            min_blue_delta = min_blue_delta.min(delta);
            max_blue_delta = max_blue_delta.max(delta);
        }
    }
    assert!(
        max_blue_delta >= 40 && min_blue_delta < max_blue_delta,
        "expected dual-tip modulated blue live dab, got min={min_blue_delta} max={max_blue_delta}"
    );

    // Compare against primary-only render of the same dab to prove dual-tip actually cuts out.
    renderer.set_live_brush_assets_with_dual_tip_for_test(
        &engine.device,
        &engine.queue,
        Some(&primary_tip),
        None,
        None,
    );
    let primary_only_dab = GpuLiveDab::from_brush_dab(&BrushDab {
        x: 128.0,
        y: 128.0,
        radius: 40.0,
        opacity: 0.95,
        hardness: 0.5,
        color: [0.1, 0.25, 0.9, 1.0],
        roundness: 0.7,
        rotation: 0.3,
        ..BrushDab::default()
    });
    let primary_out = renderer.render_live_dab_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &canvas,
        &[primary_only_dab],
        &centered_uniforms(cw, ch, cw, ch, 1.0, 0.0),
        cw,
        ch,
    );
    let mut cutout_diff_pixels = 0usize;
    for y in 96..=160u32 {
        for x in 96..=160u32 {
            let idx = ((y * cw + x) * 4) as usize;
            if i32::from(live_out[idx]) > i32::from(primary_out[idx]) + 8 {
                cutout_diff_pixels += 1;
            }
        }
    }
    assert!(
        cutout_diff_pixels >= 100,
        "expected dual-tip to visibly cut out primary live dab, diff_pixels={cutout_diff_pixels}"
    );
}

#[test]
fn m9_03_gpu_wet_mix_color_dynamics_uses_per_dab_rgb() {
    use saier_brush::{apply_mixing_dab_with_dual_tip, SmudgeConfig, SmudgeState};

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let cfg = SmudgeConfig {
        persistence: 0.65,
        strength: 0.92,
        hardness: 0.85,
        paint_load: [0.0, 0.0, 0.0, 0.85],
        blending: 0.45,
        dilution: 0.0,
        keep_opacity: false,
        ..SmudgeConfig::default()
    };

    let dabs = vec![
        BrushDab {
            x: 64.0,
            y: 128.0,
            radius: 20.0,
            opacity: 0.95,
            hardness: 0.85,
            color: [0.95, 0.08, 0.08, 1.0],
            ..BrushDab::default()
        },
        BrushDab {
            x: 128.0,
            y: 128.0,
            radius: 20.0,
            opacity: 0.95,
            hardness: 0.85,
            color: [0.08, 0.9, 0.15, 1.0],
            ..BrushDab::default()
        },
        BrushDab {
            x: 192.0,
            y: 128.0,
            radius: 20.0,
            opacity: 0.95,
            hardness: 0.85,
            color: [0.08, 0.15, 0.95, 1.0],
            ..BrushDab::default()
        },
    ];

    let coord = TileCoord { x: 0, y: 0 };
    let mut cpu_tiles = HashMap::new();
    let mut cpu_state = SmudgeState::new();
    for dab in &dabs {
        apply_mixing_dab_with_dual_tip(
            &mut cpu_tiles,
            None,
            &mut cpu_state,
            &cfg,
            dab,
            false,
            None,
            None,
            None,
            None,
        );
    }

    let mut gpu_session =
        engine.begin_wet_mix_session_with_dual_tip(256, 256, cfg, false, false, None, None, None);
    assert!(gpu_session.ensure_tile_uploaded(coord, None, None, None));
    gpu_session.submit_dabs(&dabs);
    let (gpu_tiles_vec, gpu_state) = gpu_session.finish_and_readback().unwrap();
    let gpu_tiles: HashMap<TileCoord, TileBuffer> = gpu_tiles_vec.into_iter().collect();

    assert!(gpu_state.initialized && cpu_state.initialized);
    assert_tile_parity(
        &cpu_tiles[&coord],
        &gpu_tiles[&coord],
        514,
        "wet_mix_color_dynamics",
    );

    // Verify all 3 hue regions are distinct on the empty layer.
    let t = &gpu_tiles[&coord];
    let p_red = t.get_pixel(64, 128);
    let p_green = t.get_pixel(128, 128);
    let p_blue = t.get_pixel(192, 128);
    assert!(p_red[0] > p_red[1] && p_red[0] > p_red[2]);
    assert!(p_green[1] > p_green[0] && p_green[1] > p_green[2]);
    assert!(p_blue[2] > p_blue[0] && p_blue[2] > p_blue[1]);
}

#[test]
fn m9_03_binary_mode_half_strength_dual_brush_matches_across_cpu_and_gpu() {
    use saier_brush::{
        apply_mixing_dab_with_dual_tip, rasterize_dab_into_tile_with_tips, DualBrushBlendMode,
        SmudgeConfig, SmudgeState,
    };

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let primary_tip = CustomBrushTip::new("solid1", "Solid", 1, 1, vec![255]).unwrap();
    let black_dual = CustomBrushTip::new("black1", "Black", 1, 1, vec![0]).unwrap();

    let dab = BrushDab {
        x: 128.0,
        y: 128.0,
        radius: 16.0,
        opacity: 1.0,
        hardness: 1.0,
        color: [0.9, 0.1, 0.1, 1.0],
        binary_mode: true,
        dual_tip_strength: 0.5,
        dual_tip_scale: 1.0,
        dual_tip_blend: DualBrushBlendMode::Multiply,
        ..BrushDab::default()
    };

    let coord = TileCoord { x: 0, y: 0 };

    // 1. CPU tile rasterize
    let mut cpu_tile = TileBuffer::new_empty();
    rasterize_dab_into_tile_with_tips(
        &mut cpu_tile,
        coord,
        &dab,
        false,
        false,
        None,
        None,
        Some(&primary_tip),
        Some(&black_dual),
    );
    assert_eq!(
        cpu_tile.get_pixel(128, 128)[3],
        0,
        "canonical strength=0.5 (128/255) with black secondary should fall below 0.5"
    );

    // 2. GPU tile compute
    let gpu_tile = engine
        .dispatch_brush_dabs_on_tile_with_dual_tip(
            &TileBuffer::new_empty(),
            coord,
            &[dab],
            false,
            false,
            None,
            Some(&primary_tip),
            Some(&black_dual),
        )
        .unwrap();
    assert_eq!(gpu_tile.get_pixel(128, 128)[3], 0);

    // 3. GPU live overlay
    let cw = 256u32;
    let ch = 256u32;
    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, cw, ch)
        .unwrap();
    renderer.set_live_brush_assets_with_dual_tip_for_test(
        &engine.device,
        &engine.queue,
        Some(&primary_tip),
        None,
        Some(&black_dual),
    );
    let canvas = vec![255u8; (cw * ch * 4) as usize];
    let live_out = renderer.render_live_dab_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &canvas,
        &[GpuLiveDab::from_brush_dab(&dab)],
        &centered_uniforms(cw, ch, cw, ch, 1.0, 0.0),
        cw,
        ch,
    );
    let center_idx = ((128 * cw + 128) * 4) as usize;
    assert_eq!(
        live_out[center_idx], 255,
        "live dab should also discard binary pixel at strength=0.5"
    );

    // 4. CPU vs GPU wet mix
    let cfg = SmudgeConfig {
        paint_load: [0.9, 0.1, 0.1, 1.0],
        strength: 1.0,
        ..SmudgeConfig::default()
    };
    let mut cpu_wet = HashMap::new();
    let mut cpu_state = SmudgeState::new();
    apply_mixing_dab_with_dual_tip(
        &mut cpu_wet,
        None,
        &mut cpu_state,
        &cfg,
        &dab,
        false,
        None,
        None,
        Some(&primary_tip),
        Some(&black_dual),
    );
    assert_eq!(
        cpu_wet.get(&coord).map_or(0, |t| t.get_pixel(128, 128)[3]),
        0
    );

    let mut gpu_wet = engine.begin_wet_mix_session_with_dual_tip(
        256,
        256,
        cfg,
        false,
        false,
        None,
        Some(&primary_tip),
        Some(&black_dual),
    );
    assert!(gpu_wet.ensure_tile_uploaded(coord, None, None, None));
    gpu_wet.submit_dabs(&[dab]);
    let (gpu_wet_vec, _) = gpu_wet.finish_and_readback().unwrap();
    let gpu_wet_map: HashMap<TileCoord, TileBuffer> = gpu_wet_vec.into_iter().collect();
    assert_eq!(
        gpu_wet_map
            .get(&coord)
            .map_or(0, |t| t.get_pixel(128, 128)[3]),
        0
    );
}

#[test]
fn present_renderer_red_blue_proposal_mode_tints_draft_cyan_and_proposal_red() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let cw = 64u32;
    let ch = 64u32;
    let mut committed = vec![0u8; (cw * ch * 4) as usize];
    let mut proposal = vec![0u8; (cw * ch * 4) as usize];

    for y in 8..56u32 {
        let draft_idx = ((y * cw + 16) * 4) as usize;
        committed[draft_idx] = 16;
        committed[draft_idx + 1] = 16;
        committed[draft_idx + 2] = 16;
        committed[draft_idx + 3] = 255;

        let prop_idx = ((y * cw + 20) * 4) as usize;
        proposal[prop_idx] = 20;
        proposal[prop_idx + 1] = 20;
        proposal[prop_idx + 2] = 20;
        proposal[prop_idx + 3] = 255;
    }
    for y in 28..36u32 {
        let overlap_idx = ((y * cw + 16) * 4) as usize;
        proposal[overlap_idx] = 20;
        proposal[overlap_idx + 1] = 20;
        proposal[overlap_idx + 2] = 20;
        proposal[overlap_idx + 3] = 255;
    }

    let luma = |px: &[u8]| -> f32 {
        0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2])
    };

    for format in [
        wgpu::TextureFormat::Rgba8UnormSrgb,
        wgpu::TextureFormat::Rgba8Unorm,
    ] {
        let mut renderer = engine.create_present_renderer(format, cw, ch).unwrap();
        renderer.upload_proposal_for_test(&engine.queue, &proposal);

        let mut uniforms = centered_uniforms(cw, ch, cw, ch, 1.0, 0.0);
        uniforms.show_proposal = PROPOSAL_MODE_RED_BLUE;
        uniforms.proposal_opacity = 1.0;
        uniforms.split_x = -1.0;

        let (out, _) = renderer.render_committed_offscreen_for_test(
            &engine.device,
            &engine.queue,
            &committed,
            None,
            &uniforms,
            cw,
            ch,
        );

        let px = |x: u32, y: u32| -> &[u8] {
            let idx = ((y * cw + x) * 4) as usize;
            &out[idx..idx + 4]
        };

        let draft_px = px(16, 12);
        let prop_px = px(20, 12);
        let bg_px = px(40, 40);
        let overlap_px = px(16, 32);

        assert!(
            i32::from(draft_px[2]) > i32::from(draft_px[0]) + 40,
            "[{format:?}] expected cyan-blue draft pixel at (16,12), got {draft_px:?}"
        );
        assert!(
            i32::from(prop_px[0]) > i32::from(prop_px[2]) + 40,
            "[{format:?}] expected vermilion-red proposal pixel at (20,12), got {prop_px:?}"
        );
        assert!(
            bg_px[0] > 230 && bg_px[1] > 230 && bg_px[2] > 230,
            "[{format:?}] expected near-white paper background at (40,40), got {bg_px:?}"
        );
        assert!(
            luma(overlap_px) < luma(draft_px) && luma(overlap_px) < luma(prop_px),
            "[{format:?}] expected overlap pixel {overlap_px:?} to be darker than draft {draft_px:?} and proposal {prop_px:?}"
        );
    }
}

#[test]
fn wet_mix_fringe_preview_excludes_fringe_only_neighbors_from_stroke_damage() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };
    let (w, h) = (512, 256);
    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, w, h)
        .unwrap();
    let mut session =
        engine.begin_wet_mix_session(w, h, SmudgeConfig::default(), false, false, None, None);
    session.set_watercolor_fringe_params(1.0, 12.0);
    let empty = TileBuffer::new_empty();
    let c0 = TileCoord { x: 0, y: 0 };
    let c1 = TileCoord { x: 1, y: 0 };
    for &c in &[c0, c1] {
        assert!(session.ensure_tile_uploaded(c, Some(&empty), None, None));
    }

    // Dab centered at x=250 with radius=4 lies strictly inside tile (0,0) (246..254),
    // while its 12px watercolor fringe reaches tile (1,0) (up to 266).
    let dab = BrushDab {
        x: 250.0,
        y: 128.0,
        radius: 4.0,
        opacity: 1.0,
        color: [0.9, 0.2, 0.2, 1.0],
        ..Default::default()
    };
    assert!(session.track_dab_damage(c0, &dab, false));
    session.track_preview_damage(c0, &dab, false);
    session.track_preview_damage(c1, &dab, false);
    renderer.apply_wet_mix_for_test(&engine.device, &engine.queue, &mut session, &[dab]);

    let damage = session.take_stroke_damage();
    assert!(
        damage.contains_key(&c0),
        "dab-touched tile (0,0) must remain in committed stroke damage"
    );
    assert!(
        !damage.contains_key(&c1),
        "fringe-only neighbor tile (1,0) must NOT be in committed stroke damage"
    );

    let display_dirty = session.expand_damage_for_display(&damage);
    assert!(
        display_dirty
            .iter()
            .any(|r| r.x + r.width >= 262 && r.x <= 246),
        "display invalidation must expand across the tile boundary by the 12px fringe halo: {display_dirty:?}"
    );
}

#[test]
fn m12_04_cpu_gpu_parity_subpixel_taper_binary_low_opacity_and_smudge_pressure() {
    use saier_brush::{apply_mixing_dab_with_dual_tip, SmudgeConfig, SmudgeState};

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };
    let coord = TileCoord { x: 0, y: 0 };

    // 1. CPU vs GPU compute parity for sub-pixel taper (r=0.15), true 1px (r=0.5),
    // and binary mode at low (0.25) & high (0.75) opacity.
    let dabs = [
        BrushDab {
            x: 40.5,
            y: 40.5,
            radius: 0.5,
            opacity: 1.0,
            hardness: 0.9,
            color: [0.1, 0.2, 0.8, 1.0],
            ..BrushDab::default()
        },
        BrushDab {
            x: 64.5,
            y: 40.5,
            radius: 0.15,
            opacity: 1.0,
            hardness: 0.9,
            color: [0.1, 0.2, 0.8, 1.0],
            ..BrushDab::default()
        },
        BrushDab {
            x: 112.5,
            y: 80.5,
            radius: 6.0,
            opacity: 0.25,
            hardness: 1.0,
            binary_mode: true,
            color: [0.85, 0.15, 0.15, 1.0],
            ..BrushDab::default()
        },
        BrushDab {
            x: 160.5,
            y: 80.5,
            radius: 6.0,
            opacity: 0.75,
            hardness: 1.0,
            binary_mode: true,
            color: [0.15, 0.75, 0.25, 1.0],
            ..BrushDab::default()
        },
    ];
    let mut cpu_tile = TileBuffer::new_empty();
    for dab in &dabs {
        rasterize_dab_into_tile(&mut cpu_tile, coord, dab, false, false);
    }
    let gpu_tile = engine
        .dispatch_brush_dabs_on_tile(&TileBuffer::new_empty(), coord, &dabs, false, false)
        .unwrap();
    assert_tile_parity(&cpu_tile, &gpu_tile, 256, "m12_04_compute_parity");
    assert_eq!(gpu_tile.get_pixel(40, 40)[3], 65535);
    assert_eq!(gpu_tile.get_pixel(40, 39)[3], 0);
    assert!(gpu_tile.get_pixel(64, 40)[3] > 0 && gpu_tile.get_pixel(64, 40)[3] < 32768);
    assert!((i32::from(gpu_tile.get_pixel(112, 80)[3]) - i32::from(f32_to_u16(0.25))).abs() <= 4);

    // 2. Live dab overlay shader matches sub-pixel taper and low-opacity binary output.
    let (cw, ch) = (256u32, 256u32);
    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, cw, ch)
        .unwrap();
    let white_bg = vec![255u8; (cw * ch * 4) as usize];
    let gpu_dabs: Vec<GpuLiveDab> = dabs.iter().map(GpuLiveDab::from_brush_dab).collect();
    let live_rgba = renderer.render_live_dab_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &white_bg,
        &gpu_dabs,
        &centered_uniforms(cw, ch, cw, ch, 1.0, 0.0),
        cw,
        ch,
    );
    let px = |x: u32, y: u32| -> [u8; 4] {
        let idx = ((y * cw + x) * 4) as usize;
        [
            live_rgba[idx],
            live_rgba[idx + 1],
            live_rgba[idx + 2],
            live_rgba[idx + 3],
        ]
    };
    assert_eq!(px(40, 39), [255, 255, 255, 255]);
    assert!(px(40, 40)[0] < 100 && px(40, 40)[2] > 200);
    assert!(px(64, 40)[0] < 245 && px(64, 40)[0] > 100);
    assert!(px(112, 80)[1] < 245 && px(112, 80)[1] > 180);

    // 3. Pure smudge (paint_load.a = 0) CPU vs GPU wet_mix parity for light vs firm pressure.
    let mut base_tile = TileBuffer::new_empty();
    for y in 96..160 {
        for x in 96..136 {
            base_tile.blend_pixel_over(x, y, [0.9, 0.05, 0.05, 1.0], false);
        }
    }
    let cfg = SmudgeConfig {
        persistence: 0.78,
        strength: 0.85,
        hardness: 0.40,
        blending: 1.0,
        dilution: 0.0,
        paint_load: [0.0, 0.0, 0.0, 0.0],
        ..SmudgeConfig::default()
    };
    let run_smudge = |dab_opacity: f32| -> TileBuffer {
        let smudge_dabs = [
            BrushDab {
                x: 128.0,
                y: 128.0,
                radius: 10.0,
                opacity: dab_opacity,
                hardness: 0.40,
                ..BrushDab::default()
            },
            BrushDab {
                x: 136.0,
                y: 128.0,
                radius: 10.0,
                opacity: dab_opacity,
                hardness: 0.40,
                ..BrushDab::default()
            },
            BrushDab {
                x: 144.0,
                y: 128.0,
                radius: 10.0,
                opacity: dab_opacity,
                hardness: 0.40,
                ..BrushDab::default()
            },
        ];
        let mut cpu_map = HashMap::from([(coord, base_tile.clone())]);
        let mut cpu_state = SmudgeState::new();
        for d in &smudge_dabs {
            apply_mixing_dab_with_dual_tip(
                &mut cpu_map,
                None,
                &mut cpu_state,
                &cfg,
                d,
                false,
                None,
                None,
                None,
                None,
            );
        }
        let mut gpu_session = engine
            .begin_wet_mix_session_with_dual_tip(256, 256, cfg, false, false, None, None, None);
        assert!(gpu_session.ensure_tile_uploaded(coord, Some(&base_tile), None, None));
        gpu_session.submit_dabs(&smudge_dabs);
        let (gpu_vec, _) = gpu_session.finish_and_readback().unwrap();
        let gpu_map: HashMap<TileCoord, TileBuffer> = gpu_vec.into_iter().collect();
        assert_tile_parity(
            &cpu_map[&coord],
            &gpu_map[&coord],
            512,
            &format!("smudge_pressure_{dab_opacity}"),
        );
        gpu_map.into_iter().next().unwrap().1
    };
    let light_res = run_smudge(0.20);
    let firm_res = run_smudge(0.85);
    assert!(
        firm_res.get_pixel(144, 128)[3] > light_res.get_pixel(144, 128)[3] + 5000,
        "firm smudge ({}) must deposit strictly more pigment than light smudge ({})",
        firm_res.get_pixel(144, 128)[3],
        light_res.get_pixel(144, 128)[3]
    );
}

#[test]
fn m12_04_codex_round10_gpu_binary_1px_subpixel_anchor_parity() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };
    let coord = TileCoord { x: 0, y: 0 };
    let (cw, ch) = (64u32, 64u32);
    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, cw, ch)
        .unwrap();
    let white_bg = vec![255u8; (cw * ch * 4) as usize];

    for &(dx, dy) in &[(10.0_f32, 10.0_f32), (10.0, 10.5), (10.5, 10.5)] {
        let dab = BrushDab {
            x: dx,
            y: dy,
            radius: 0.5,
            opacity: 0.35,
            hardness: 1.0,
            binary_mode: true,
            color: [0.0, 0.0, 0.0, 1.0],
            ..BrushDab::default()
        };
        let mut cpu_tile = TileBuffer::new_empty();
        rasterize_dab_into_tile(&mut cpu_tile, coord, &dab, false, false);
        let gpu_tile = engine
            .dispatch_brush_dabs_on_tile(&TileBuffer::new_empty(), coord, &[dab], false, false)
            .unwrap();
        assert_tile_parity(&cpu_tile, &gpu_tile, 256, "binary_1px_anchor");

        let mut compute_coords = Vec::new();
        for py in 8..=12 {
            for px in 8..=12 {
                if gpu_tile.get_pixel(px, py)[3] != 0 {
                    compute_coords.push((px, py));
                }
            }
        }
        assert_eq!(
            compute_coords,
            vec![(10, 10)],
            "compute binary 1px at ({dx}, {dy}) must paint exact single pixel (10,10)"
        );

        let live_rgba = renderer.render_live_dab_offscreen_for_test(
            &engine.device,
            &engine.queue,
            &white_bg,
            &[GpuLiveDab::from_brush_dab(&dab)],
            &centered_uniforms(cw, ch, cw, ch, 1.0, 0.0),
            cw,
            ch,
        );
        let mut live_coords = Vec::new();
        for py in 8..=12 {
            for px in 8..=12 {
                let idx = ((py * cw + px) * 4) as usize;
                if live_rgba[idx] < 250 {
                    live_coords.push((px, py));
                }
            }
        }
        assert_eq!(
            live_coords,
            vec![(10, 10)],
            "live overlay binary 1px at ({dx}, {dy}) must paint exact single pixel (10,10)"
        );
    }
}

#[test]
fn srgb_color_mix_space_matches_cpu_on_brush_stamp_and_wet_mix() {
    use saier_brush::{
        apply_mixing_dab, rasterize_dab_into_tile_with_tip, BrushDab, ColorMixSpace, SmudgeConfig,
        SmudgeState,
    };

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };
    let coord = TileCoord { x: 0, y: 0 };
    let yellow_base = fill_solid_tile([1.0, 1.0, 0.0, 1.0]);

    let dab_srgb = BrushDab {
        x: 128.0,
        y: 128.0,
        radius: 28.0,
        opacity: 0.5,
        hardness: 0.75,
        color: [0.0, 0.0, 1.0, 1.0],
        pigment_mix: 0.0,
        color_mix_space: ColorMixSpace::Srgb,
        ..BrushDab::default()
    };
    let packed = GpuLiveDab::from_brush_dab(&dab_srgb);
    assert_ne!(packed.flags & 0x80, 0, "expected sRGB mix flag bit 7 set");

    let mut cpu_stamp = yellow_base.clone();
    rasterize_dab_into_tile_with_tip(
        &mut cpu_stamp,
        coord,
        &dab_srgb,
        false,
        false,
        None,
        None,
        None,
    );
    let gpu_stamp = engine
        .dispatch_brush_dabs_on_tile(&yellow_base, coord, &[dab_srgb], false, false)
        .expect("WGSL brush_stamp sRGB mix dispatch");
    assert_tile_parity(&cpu_stamp, &gpu_stamp, 257, "brush_stamp_srgb_mix");

    let semi_yellow = fill_solid_tile([1.0, 1.0, 0.0, 0.5]);
    let mut cpu_lock = semi_yellow.clone();
    rasterize_dab_into_tile_with_tip(
        &mut cpu_lock,
        coord,
        &dab_srgb,
        false,
        true,
        None,
        None,
        None,
    );
    let gpu_lock = engine
        .dispatch_brush_dabs_on_tile(&semi_yellow, coord, &[dab_srgb], false, true)
        .expect("WGSL brush_stamp sRGB lock_alpha dispatch");
    assert_tile_parity(&cpu_lock, &gpu_lock, 257, "brush_stamp_srgb_lock_alpha");

    // Wet-mix compute parity for ColorMixSpace::Srgb.
    let cfg = SmudgeConfig {
        persistence: 0.72,
        strength: 0.82,
        hardness: 0.5,
        blending: 0.55,
        dilution: 0.42,
        pigment_mix: 0.0,
        color_mix_space: ColorMixSpace::Srgb,
        paint_load: [0.0, 0.0, 1.0, 0.8],
        ..SmudgeConfig::default()
    };
    let dabs = vec![
        BrushDab {
            x: 112.0,
            y: 128.0,
            radius: 18.0,
            opacity: 0.8,
            hardness: 0.5,
            color: [0.0, 0.0, 1.0, 1.0],
            color_mix_space: ColorMixSpace::Srgb,
            ..BrushDab::default()
        },
        BrushDab {
            x: 132.0,
            y: 128.0,
            radius: 18.0,
            opacity: 0.8,
            hardness: 0.5,
            color: [0.0, 0.0, 1.0, 1.0],
            color_mix_space: ColorMixSpace::Srgb,
            ..BrushDab::default()
        },
    ];
    let mut cpu_tiles = std::collections::HashMap::new();
    cpu_tiles.insert(coord, yellow_base.clone());
    let mut cpu_state = SmudgeState::new();
    for dab in &dabs {
        apply_mixing_dab(
            &mut cpu_tiles,
            None,
            &mut cpu_state,
            &cfg,
            dab,
            false,
            None,
            None,
            None,
        );
    }
    let mut session = engine.begin_wet_mix_session(256, 256, cfg, false, false, None, None);
    assert!(session.ensure_tile_uploaded(coord, Some(&yellow_base), None, None));
    session.submit_dabs(&dabs);
    let (gpu_tiles_vec, _final_state) = session
        .finish_and_readback()
        .expect("readback sRGB wet-mix");
    let gpu_tiles: HashMap<TileCoord, TileBuffer> = gpu_tiles_vec.into_iter().collect();
    let gpu_wet = gpu_tiles.get(&coord).expect("wet-mix tile present");
    assert_tile_parity(
        cpu_tiles.get(&coord).unwrap(),
        gpu_wet,
        257,
        "wet_mix_srgb_mix",
    );
}

#[test]
fn present_renderer_lazily_allocates_and_shrinks_aux_layer_textures() {
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => e,
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };
    let (w, h) = (1024u32, 1024u32);
    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, w, h)
        .expect("create renderer");

    // Only committed_tex allocates full canvas dimensions initially.
    assert_eq!(
        renderer.allocated_layer_dimensions_for_test(),
        [(w, h), (1, 1), (1, 1), (1, 1)]
    );

    // Zero-filled proposal upload must stay 1x1.
    let zero_buf = vec![0u8; (w as usize) * (h as usize) * 4];
    renderer.upload_proposal_for_test(&engine.queue, &zero_buf);
    assert_eq!(renderer.allocated_layer_dimensions_for_test()[2], (1, 1));

    // Non-zero proposal upload promotes proposal_tex to (w, h).
    let mut non_zero = zero_buf.clone();
    non_zero[3] = 255;
    renderer.upload_proposal_for_test(&engine.queue, &non_zero);
    assert_eq!(renderer.allocated_layer_dimensions_for_test()[2], (w, h));

    // Clearing proposal back to all-zero releases back to 1x1 placeholder.
    renderer.upload_proposal_for_test(&engine.queue, &zero_buf);
    assert_eq!(renderer.allocated_layer_dimensions_for_test()[2], (1, 1));

    // Drawing a live dab lazily promotes live_stroke to (w, h).
    let dab = GpuLiveDab::from_brush_dab(&saier_brush::BrushDab::default());
    let _ = renderer.exercise_live_stroke_for_test(&engine.device, &engine.queue, &[dab]);
    assert_eq!(renderer.allocated_layer_dimensions_for_test()[3], (w, h));
}
