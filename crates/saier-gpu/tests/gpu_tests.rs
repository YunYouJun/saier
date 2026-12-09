use std::collections::HashMap;

use saier_brush::{
    apply_mixing_dab, rasterize_dab_into_tile, rasterize_dab_into_tile_with_tip, BrushDab,
    BrushTextureKind, CustomBrushTexture, CustomBrushTip, SmudgeConfig, SmudgeState,
};
use saier_gpu::{
    coalesce_overlapping_rects, effective_physical_zoom, mip_dimensions, mip_level_count_for_size,
    propagate_dirty_mip_rect, viewport_samples_nonzero_mip, FrameTelemetry, GpuConfig, GpuEngine,
    GpuError, GpuLiveDab, PresentUniforms, TileAtlasManager,
};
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
    };
    let stroke_dabs: Vec<BrushDab> = (0..12)
        .map(|i| BrushDab {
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
        })
        .collect();

    // Case 1: Watercolor mixing crossing (0,0) -> (1,0) boundary.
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

    let mut gpu_session =
        engine.begin_wet_mix_session(512, 256, wc_config, false, false, None, Some(&tip));
    assert!(gpu_session.ensure_tile_uploaded(TileCoord { x: 0, y: 0 }, Some(&seed0), None, None));
    assert!(gpu_session.ensure_tile_uploaded(TileCoord { x: 1, y: 0 }, Some(&seed1), None, None));
    gpu_session.submit_dabs(&stroke_dabs[..6]);
    gpu_session.submit_dabs(&stroke_dabs[6..]);
    let (gpu_tiles_vec, gpu_state) = gpu_session.finish_and_readback().unwrap();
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

    // Case 2: Pure smudge with keep_opacity + sample_all = true.
    let smudge_cfg = SmudgeConfig {
        persistence: 0.78,
        strength: 0.90,
        hardness: 0.5,
        paint_load: [0.0, 0.0, 0.0, 0.0],
        blending: 1.0,
        dilution: 0.0,
        keep_opacity: true,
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
        };
        let mut session = engine.begin_wet_mix_session(CW, CH, cfg, false, sample_all, None, None);
        let mut uploaded = 0usize;
        'outer: for ty in 0..9i32 {
            for tx in 0..8i32 {
                let coord = TileCoord { x: tx, y: ty };
                let active = TileBuffer::new_empty();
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
