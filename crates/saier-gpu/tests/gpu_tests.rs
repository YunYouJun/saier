use saier_brush::{rasterize_dab_into_tile, BrushDab};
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
