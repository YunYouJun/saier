use std::ffi::{CStr, CString};
use std::ptr;
use std::slice;

use saier_merch_ffi::{
    merch_copy_delivery_filename, merch_copy_state_json, merch_copy_templates_json,
    merch_dispatch_command_json, merch_engine_create, merch_engine_destroy, merch_export_guide_svg,
    merch_export_print_bundle_zip, merch_export_print_pdf, merch_export_print_psd,
    merch_export_sheet_png, merch_export_stage_png, merch_free_bytes, merch_free_f32,
    merch_free_string, merch_get_state_revision, merch_load_project_bytes, merch_motion_is_active,
    merch_motion_scrub, merch_motion_set_dragging, merch_motion_tick,
    merch_render_motion_frame_rgba, merch_render_turntable_frame_rgba, merch_save_project_bytes,
    merch_set_artwork_rgba, merch_synthesize_soundtrack_pcm, merch_turntable_tick,
    SaierMerchFrameEvents,
};

unsafe fn take_string(ptr: *mut std::ffi::c_char) -> String {
    assert!(!ptr.is_null());
    let s = CStr::from_ptr(ptr).to_string_lossy().into_owned();
    merch_free_string(ptr);
    s
}

#[test]
fn ffi_full_lifecycle_export_motion_and_project_round_trip() {
    unsafe {
        let handle = merch_engine_create();
        assert!(!handle.is_null());

        let templates_json = take_string(merch_copy_templates_json());
        let templates: serde_json::Value = serde_json::from_str(&templates_json).unwrap();
        assert_eq!(templates.as_array().unwrap().len(), 28);

        let rev0 = merch_get_state_revision(handle);
        // Upload a 64x80 synthetic keychain silhouette with transparent margins.
        let (w, h) = (64usize, 80usize);
        let mut rgba = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let nx = (x as f64 + 0.5 - w as f64 * 0.5) / (w as f64 * 0.25);
                let ny = (y as f64 + 0.5 - h as f64 * 0.58) / (h as f64 * 0.25);
                if nx * nx + ny * ny <= 1.0 {
                    let off = (y * w + x) * 4;
                    rgba[off] = 120;
                    rgba[off + 1] = 185;
                    rgba[off + 2] = 240;
                    rgba[off + 3] = 255;
                }
            }
        }
        let art_name = CString::new("yun_demo.png").unwrap();
        assert!(merch_set_artwork_rgba(
            handle,
            rgba.as_ptr(),
            w as u32,
            h as u32,
            art_name.as_ptr()
        ));
        assert!(merch_get_state_revision(handle) > rev0);

        // Select keychain template and lower DPI for fast CPU PNG test export.
        let cmd_sel =
            CString::new(r#"{"cmd":"select_template","id":"acrylic_keychain_6cm"}"#).unwrap();
        let state_after_sel: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, cmd_sel.as_ptr()),
        ))
        .unwrap();
        assert_eq!(state_after_sel["spec"]["id"], "acrylic_keychain_6cm");
        assert!(state_after_sel["preflight"].is_object());

        let cmd_dpi = CString::new(r#"{"cmd":"update_spec","patch":{"dpi":72}}"#).unwrap();
        let _ = take_string(merch_dispatch_command_json(handle, cmd_dpi.as_ptr()));

        // Undo restores original DPI (350) -> redo puts back 72.
        let cmd_undo = CString::new(r#"{"cmd":"undo"}"#).unwrap();
        let undone: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, cmd_undo.as_ptr()),
        ))
        .unwrap();
        assert_eq!(undone["spec"]["dpi"], 350.0);

        let cmd_redo = CString::new(r#"{"cmd":"redo"}"#).unwrap();
        let redone: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, cmd_redo.as_ptr()),
        ))
        .unwrap();
        assert_eq!(redone["spec"]["dpi"], 72.0);

        // Export guide SVG and print/trim PNGs.
        let svg = take_string(merch_export_guide_svg(handle));
        assert!(svg.contains("<svg"));
        assert!(svg.contains("data-role=\"punch\""));
        assert!(svg.contains("data-role=\"contour\""));

        let mut png_ptr: *mut u8 = ptr::null_mut();
        let mut png_len: usize = 0;
        let kind_print = CString::new("print").unwrap();
        assert!(merch_export_sheet_png(
            handle,
            kind_print.as_ptr(),
            &mut png_ptr,
            &mut png_len
        ));
        let png_bytes = slice::from_raw_parts(png_ptr, png_len);
        assert_eq!(&png_bytes[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert!(png_bytes.windows(4).any(|w| w == b"pHYs"));
        merch_free_bytes(png_ptr, png_len);

        // Offscreen motion frame render at t = 1.5s and stage PNG exports (requires GPU adapter).
        let has_gpu = match saier_merch_render::MerchGpuRenderer::new_headless() {
            Ok(_) => true,
            Err(saier_merch_render::MerchRenderError::NoAdapter)
                if std::env::var_os("SAIER_MERCH_REQUIRE_GPU").is_none() =>
            {
                false
            }
            Err(e) => panic!("GPU adapter init failed: {e}"),
        };
        if has_gpu {
            let mut frame_ptr: *mut u8 = ptr::null_mut();
            let mut frame_len: usize = 0;
            let mut events = SaierMerchFrameEvents::default();
            assert!(merch_render_motion_frame_rgba(
                handle,
                1.5,
                120,
                160,
                &mut frame_ptr,
                &mut frame_len,
                &mut events
            ));
            assert_eq!(frame_len, 120 * 160 * 4);
            assert!(events.pose_amount > 0.0);
            merch_free_bytes(frame_ptr, frame_len);

            // Offscreen stage PNG exports (mockup3d and booth).
            for mode in ["mockup3d", "booth"] {
                let mode_c = CString::new(mode).unwrap();
                let mut sp: *mut u8 = ptr::null_mut();
                let mut sl: usize = 0;
                assert!(merch_export_stage_png(
                    handle,
                    mode_c.as_ptr(),
                    160,
                    200,
                    &mut sp,
                    &mut sl
                ));
                let sbytes = slice::from_raw_parts(sp, sl);
                assert_eq!(&sbytes[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
                merch_free_bytes(sp, sl);
            }
        }

        let mut pcm_ptr: *mut f32 = ptr::null_mut();
        let mut pcm_len: usize = 0;
        assert!(merch_synthesize_soundtrack_pcm(
            handle,
            &mut pcm_ptr,
            &mut pcm_len
        ));
        assert_eq!(pcm_len, 48_000 * 6);
        merch_free_f32(pcm_ptr, pcm_len);

        // Compare tilt + reset thickness commands.
        let cmd_tilt = CString::new(r#"{"cmd":"set_compare_tilt","degrees":42.5}"#).unwrap();
        let tilted: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, cmd_tilt.as_ptr()),
        ))
        .unwrap();
        assert_eq!(tilted["compareTiltDeg"], 42.5);

        let cmd_thick = CString::new(r#"{"cmd":"set_thickness","mm":4.2}"#).unwrap();
        let custom: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, cmd_thick.as_ptr()),
        ))
        .unwrap();
        assert_eq!(custom["exampleThickness"], false);
        let cmd_reset_t = CString::new(r#"{"cmd":"reset_thickness"}"#).unwrap();
        let reset_t: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, cmd_reset_t.as_ptr()),
        ))
        .unwrap();
        assert_eq!(reset_t["exampleThickness"], true);

        // Save .saiermerch archive and restore into a brand new handle.
        let mut proj_ptr: *mut u8 = ptr::null_mut();
        let mut proj_len: usize = 0;
        assert!(merch_save_project_bytes(
            handle,
            &mut proj_ptr,
            &mut proj_len
        ));
        let proj_bytes = slice::from_raw_parts(proj_ptr, proj_len).to_vec();
        merch_free_bytes(proj_ptr, proj_len);

        let handle2 = merch_engine_create();
        assert!(merch_load_project_bytes(
            handle2,
            proj_bytes.as_ptr(),
            proj_bytes.len()
        ));
        let restored: serde_json::Value =
            serde_json::from_str(&take_string(merch_copy_state_json(handle2))).unwrap();
        assert_eq!(restored["spec"]["id"], "acrylic_keychain_6cm");
        assert_eq!(restored["spec"]["dpi"], 72.0);
        assert_eq!(restored["hasArtwork"], true);
        assert_eq!(restored["artworkSize"], serde_json::json!([64, 80]));

        merch_engine_destroy(handle2);
        merch_engine_destroy(handle);
    }
}

#[test]
fn ffi_turntable_presets_tick_and_render_seamless_loop() {
    unsafe {
        let handle = merch_engine_create();
        assert!(!handle.is_null());

        let cmd_mode = CString::new(r#"{"cmd":"set_view_mode","mode":"mockup3d"}"#).unwrap();
        let _ = take_string(merch_dispatch_command_json(handle, cmd_mode.as_ptr()));

        let cmd_tt = CString::new(
            r#"{"cmd":"set_turntable","turntable":{"preset":"orbit","speed":"fast","videoShape":"square"},"autoplay":true}"#,
        )
        .unwrap();
        let state: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, cmd_tt.as_ptr()),
        ))
        .unwrap();
        assert_eq!(state["turntable"]["preset"], "orbit");
        assert_eq!(state["turntable"]["speed"], "fast");
        assert_eq!(state["turntable"]["videoShape"], "square");
        assert_eq!(state["turntablePlaying"], true);

        let pose0 = merch_turntable_tick(handle, 0.05);
        assert!(pose0.playing);
        let pose1 = merch_turntable_tick(handle, 0.05);
        assert!((pose1.yaw_rad - pose0.yaw_rad).abs() > 0.01);

        let cmd_pause = CString::new(r#"{"cmd":"set_turntable_playing","playing":false}"#).unwrap();
        let paused: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, cmd_pause.as_ptr()),
        ))
        .unwrap();
        assert_eq!(paused["turntablePlaying"], false);

        let has_gpu = match saier_merch_render::MerchGpuRenderer::new_headless() {
            Ok(_) => true,
            Err(saier_merch_render::MerchRenderError::NoAdapter)
                if std::env::var_os("SAIER_MERCH_REQUIRE_GPU").is_none() =>
            {
                false
            }
            Err(e) => panic!("GPU adapter init failed: {e}"),
        };
        if has_gpu {
            let render = |phase: f64| -> Vec<u8> {
                let mut ptr_out: *mut u8 = ptr::null_mut();
                let mut len_out: usize = 0;
                assert!(merch_render_turntable_frame_rgba(
                    handle,
                    phase,
                    120,
                    160,
                    &mut ptr_out,
                    &mut len_out
                ));
                assert_eq!(len_out, 120 * 160 * 4);
                let out = slice::from_raw_parts(ptr_out, len_out).to_vec();
                merch_free_bytes(ptr_out, len_out);
                out
            };

            let f0 = render(0.0);
            let f25 = render(0.25);
            let f100 = render(1.0);
            assert_eq!(f0, f100);
            assert_ne!(f0, f25);
        }

        merch_engine_destroy(handle);
    }
}

#[test]
fn ffi_shaker_motion_ticks_clinks_soundtrack_and_renders() {
    unsafe {
        let handle = merch_engine_create();
        assert!(!handle.is_null());

        let cmd_motion = CString::new(
            r#"{"cmd":"set_motion","motion":{"action":"shaker","videoShape":"portrait","cutout":false}}"#,
        )
        .unwrap();
        let state: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, cmd_motion.as_ptr()),
        ))
        .unwrap();
        assert_eq!(state["motion"]["action"], "shaker");

        // Dragging holds the shaker tilt while beads keep stepping; releasing settles to idle.
        merch_motion_set_dragging(handle, true);
        let held = merch_motion_scrub(handle, 0.65, f64::NAN, 0.0);
        assert!((held.pose_amount - 0.65).abs() < 1e-9);
        assert!(merch_motion_is_active(handle));
        let held_after = merch_motion_tick(handle, 1.0 / 60.0);
        assert!(
            (held_after.pose_amount - 0.65).abs() < 1e-9,
            "spring must not fight active drag"
        );
        merch_motion_set_dragging(handle, false);
        let mut last = SaierMerchFrameEvents::default();
        for _ in 0..420 {
            last = merch_motion_tick(handle, 1.0 / 60.0);
        }
        assert!(
            !merch_motion_is_active(handle),
            "released shaker should eventually report idle (amount={} vel={})",
            last.pose_amount,
            last.pose_velocity
        );

        // Drag the shaker left, release, and let the spring + bead physics run.
        let ev = merch_motion_scrub(handle, -0.8, f64::NAN, 0.0);
        assert!((ev.pose_amount + 0.8).abs() < 1e-9);
        let mut saw_clink = false;
        let mut amounts = Vec::new();
        for _ in 0..90 {
            let ev = merch_motion_tick(handle, 1.0 / 60.0);
            assert!(ev.pose_amount.is_finite() && ev.pose_velocity.is_finite());
            if ev.star_impact_triggered {
                assert_eq!(ev.audio_cue, 6);
                saw_clink = true;
            }
            amounts.push(ev.pose_amount);
        }
        assert!(saw_clink, "released shaker must rattle beads into clinks");
        assert!(
            amounts.last().unwrap().abs() < 0.8,
            "spring returns toward rest"
        );

        // Timeline playback through the dramatic sweep.
        let cmd_play = CString::new(r#"{"cmd":"set_motion_playing","playing":true}"#).unwrap();
        let _ = take_string(merch_dispatch_command_json(handle, cmd_play.as_ptr()));
        let mut min_amount = 0.0_f64;
        let mut max_amount = 0.0_f64;
        for _ in 0..240 {
            let ev = merch_motion_tick(handle, 1.0 / 60.0);
            min_amount = min_amount.min(ev.pose_amount);
            max_amount = max_amount.max(ev.pose_amount);
        }
        assert!(min_amount < -0.8 && max_amount > 0.85);

        let mut pcm_ptr: *mut f32 = ptr::null_mut();
        let mut pcm_len: usize = 0;
        assert!(merch_synthesize_soundtrack_pcm(
            handle,
            &mut pcm_ptr,
            &mut pcm_len
        ));
        assert_eq!(pcm_len, 48_000 * 6);
        let pcm = slice::from_raw_parts(pcm_ptr, pcm_len);
        assert!(pcm
            .iter()
            .all(|s| s.is_finite() && (-1.0..=1.0).contains(s)));
        assert!(pcm.iter().any(|s| s.abs() > 1e-4));
        merch_free_f32(pcm_ptr, pcm_len);

        let has_gpu = match saier_merch_render::MerchGpuRenderer::new_headless() {
            Ok(_) => true,
            Err(saier_merch_render::MerchRenderError::NoAdapter)
                if std::env::var_os("SAIER_MERCH_REQUIRE_GPU").is_none() =>
            {
                false
            }
            Err(e) => panic!("GPU adapter init failed: {e}"),
        };
        if has_gpu {
            let render = |t: f64| -> (Vec<u8>, SaierMerchFrameEvents) {
                let mut ptr_out: *mut u8 = ptr::null_mut();
                let mut len_out: usize = 0;
                let mut events = SaierMerchFrameEvents::default();
                assert!(merch_render_motion_frame_rgba(
                    handle,
                    t,
                    120,
                    160,
                    &mut ptr_out,
                    &mut len_out,
                    &mut events
                ));
                assert_eq!(len_out, 120 * 160 * 4);
                let out = slice::from_raw_parts(ptr_out, len_out).to_vec();
                merch_free_bytes(ptr_out, len_out);
                (out, events)
            };
            let (f0, _) = render(0.0);
            let (_, ev_mid) = render(2.6);
            assert!(ev_mid.pose_amount > 0.5);
            let (f6, _) = render(6.0);
            assert_eq!(f0, f6, "shaker export must loop seamlessly");
        }

        let cmd_reset = CString::new(r#"{"cmd":"reset_motion"}"#).unwrap();
        let reset: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, cmd_reset.as_ptr()),
        ))
        .unwrap();
        assert_eq!(reset["motionPose"]["amount"], 0.0);

        merch_engine_destroy(handle);
    }
}

#[test]
fn ffi_delivery_bundle_pdf_psd_and_bleed_fill_undo() {
    unsafe {
        let handle = merch_engine_create();
        let art = vec![180u8; 32 * 32 * 4];
        let name = CString::new("测试稿.png").unwrap();
        assert!(merch_set_artwork_rgba(
            handle,
            art.as_ptr(),
            32,
            32,
            name.as_ptr()
        ));
        let cmd_dpi = CString::new(r#"{"cmd":"update_spec","patch":{"dpi":72}}"#).unwrap();
        let _ = take_string(merch_dispatch_command_json(handle, cmd_dpi.as_ptr()));

        let cmd_bleed = CString::new(r#"{"cmd":"set_bleed_fill","mode":"mirror"}"#).unwrap();
        let st: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, cmd_bleed.as_ptr()),
        ))
        .unwrap();
        assert_eq!(st["bleedFill"], "mirror");

        let kind = CString::new("bundle").unwrap();
        let filename = take_string(merch_copy_delivery_filename(handle, kind.as_ptr()));
        assert!(filename.contains("送印包") && filename.ends_with(".zip"));

        let (mut ptr_out, mut len_out) = (ptr::null_mut(), 0usize);
        assert!(merch_export_print_bundle_zip(
            handle,
            &mut ptr_out,
            &mut len_out
        ));
        assert_eq!(
            &slice::from_raw_parts(ptr_out, len_out)[0..4],
            &0x0403_4B50u32.to_le_bytes()
        );
        merch_free_bytes(ptr_out, len_out);

        let (mut ptr_out, mut len_out) = (ptr::null_mut(), 0usize);
        assert!(merch_export_print_pdf(
            handle,
            true,
            &mut ptr_out,
            &mut len_out
        ));
        assert!(slice::from_raw_parts(ptr_out, len_out).starts_with(b"%PDF-1.4"));
        merch_free_bytes(ptr_out, len_out);

        let (mut ptr_out, mut len_out) = (ptr::null_mut(), 0usize);
        assert!(merch_export_print_psd(
            handle,
            false,
            &mut ptr_out,
            &mut len_out
        ));
        assert!(slice::from_raw_parts(ptr_out, len_out).starts_with(b"8BPS"));
        merch_free_bytes(ptr_out, len_out);

        let cmd_undo = CString::new(r#"{"cmd":"undo"}"#).unwrap();
        let undone: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, cmd_undo.as_ptr()),
        ))
        .unwrap();
        assert_eq!(undone["bleedFill"], "none");

        merch_engine_destroy(handle);
    }
}

#[test]
fn ffi_select_template_same_id_is_noop_and_switch_is_atomic_undo() {
    unsafe {
        let handle = merch_engine_create();
        assert!(!handle.is_null());

        let templates_json = take_string(merch_copy_templates_json());
        let templates: serde_json::Value = serde_json::from_str(&templates_json).unwrap();
        let arr = templates.as_array().unwrap();
        assert_eq!(arr.len(), 28);
        assert_eq!(arr[0]["spec"]["id"], "badge_58_circle");
        assert_eq!(
            arr[0]["spec"]["recommended_soft_proof"],
            "japan_color_2001_coated"
        );
        assert!(arr.iter().all(|p| p["catalog"].is_object()));

        // Select 6cm keychain, override DPI to 300, then re-select 6cm keychain -> no-op.
        let sel6 =
            CString::new(r#"{"cmd":"select_template","id":"acrylic_keychain_6cm"}"#).unwrap();
        take_string(merch_dispatch_command_json(handle, sel6.as_ptr()));
        let dpi300 = CString::new(r#"{"cmd":"update_spec","patch":{"dpi":300}}"#).unwrap();
        take_string(merch_dispatch_command_json(handle, dpi300.as_ptr()));
        let rev_before = merch_get_state_revision(handle);
        let after_noop: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, sel6.as_ptr()),
        ))
        .unwrap();
        assert_eq!(after_noop["spec"]["dpi"], 300.0);
        assert_eq!(merch_get_state_revision(handle), rev_before);

        // Switching 6cm -> 8cm is one atomic undo step restoring 6cm and custom DPI 300.
        let sel8 =
            CString::new(r#"{"cmd":"select_template","id":"acrylic_keychain_8cm"}"#).unwrap();
        let after_8: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, sel8.as_ptr()),
        ))
        .unwrap();
        assert_eq!(after_8["spec"]["id"], "acrylic_keychain_8cm");
        assert_eq!(after_8["canUndo"], true);

        let undo_cmd = CString::new(r#"{"cmd":"undo"}"#).unwrap();
        let after_undo: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, undo_cmd.as_ptr()),
        ))
        .unwrap();
        assert_eq!(after_undo["spec"]["id"], "acrylic_keychain_6cm");
        assert_eq!(after_undo["spec"]["dpi"], 300.0);

        merch_engine_destroy(handle);
    }
}

#[test]
fn ffi_die_cut_sticker_exports_contour_without_white_ink_and_clear_card_stays_fixed() {
    unsafe {
        let handle = merch_engine_create();
        assert!(!handle.is_null());

        // Upload a 64x64 transparent silhouette with a centered opaque circle.
        let (w, h) = (64usize, 64usize);
        let mut rgba = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let dx = (x as f64 + 0.5 - w as f64 * 0.5) / (w as f64 * 0.25);
                let dy = (y as f64 + 0.5 - h as f64 * 0.5) / (h as f64 * 0.25);
                if dx * dx + dy * dy <= 1.0 {
                    let off = (y * w + x) * 4;
                    rgba[off] = 240;
                    rgba[off + 1] = 140;
                    rgba[off + 2] = 180;
                    rgba[off + 3] = 255;
                }
            }
        }
        let name = CString::new("chibi.png").unwrap();
        assert!(merch_set_artwork_rgba(
            handle,
            rgba.as_ptr(),
            w as u32,
            h as u32,
            name.as_ptr()
        ));

        // 1. Die-cut sticker uses automatic contour, 0.32mm thickness, SVG contour, and no white-ink PNG in ZIP.
        let sel_sticker =
            CString::new(r#"{"cmd":"select_template","id":"paper_sticker_7cm"}"#).unwrap();
        let st_sticker: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, sel_sticker.as_ptr()),
        ))
        .unwrap();
        assert_eq!(st_sticker["preflight"]["cut"]["kind"], "automatic");
        assert!((st_sticker["thicknessMm"].as_f64().unwrap() - 0.32).abs() < 1e-3);
        let svg_sticker = take_string(merch_export_guide_svg(handle));
        assert!(svg_sticker.contains("data-role=\"contour\""));

        // Adjust sticker border margin to 3mm.
        let patch_3mm = CString::new(
            r#"{"cmd":"update_spec","patch":{"cut_policy":{"default_mode":"alpha","allow_alpha":true,"margin_mm":3}}}"#,
        )
        .unwrap();
        let st_3mm: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, patch_3mm.as_ptr()),
        ))
        .unwrap();
        assert_eq!(st_3mm["spec"]["cut_policy"]["margin_mm"], 3.0);
        assert_eq!(st_3mm["preflight"]["cut"]["kind"], "automatic");

        // 2. Clear card remains fixed template cut (no automatic contour!).
        let sel_clear =
            CString::new(r#"{"cmd":"select_template","id":"paper_clear_card"}"#).unwrap();
        let st_clear: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, sel_clear.as_ptr()),
        ))
        .unwrap();
        assert_eq!(st_clear["preflight"]["cut"]["kind"], "template");
        let svg_clear = take_string(merch_export_guide_svg(handle));
        assert!(!svg_clear.contains("data-role=\"contour\""));

        // 3. Bleed fill is coerced to `none` on alpha die-cut stickers.
        let sel_sticker_again =
            CString::new(r#"{"cmd":"select_template","id":"paper_sticker_7cm"}"#).unwrap();
        take_string(merch_dispatch_command_json(
            handle,
            sel_sticker_again.as_ptr(),
        ));
        let set_mirror = CString::new(r#"{"cmd":"set_bleed_fill","mode":"mirror"}"#).unwrap();
        let st_mirror: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, set_mirror.as_ptr()),
        ))
        .unwrap();
        assert_eq!(st_mirror["bleedFill"], "none");

        // 4. Authoritative SVG export refreshes sticker contour after live transform edits.
        let svg_before = take_string(merch_export_guide_svg(handle));
        assert!(svg_before.contains("data-role=\"contour\""));
        let live_tx = CString::new(
            r#"{"cmd":"set_transform","transform":{"offsetX":0.25,"offsetY":0.0,"scale":0.6,"rotation":0.0},"live":true}"#,
        )
        .unwrap();
        take_string(merch_dispatch_command_json(handle, live_tx.as_ptr()));
        let svg_after = take_string(merch_export_guide_svg(handle));
        assert!(svg_after.contains("data-role=\"contour\""));
        assert_ne!(svg_before, svg_after);

        // 5. Native offscreen visual export refreshes stale contour after live transform.
        let live_tx2 = CString::new(
            r#"{"cmd":"set_transform","transform":{"offsetX":-0.2,"offsetY":0.1,"scale":0.5,"rotation":0.0},"live":true}"#,
        )
        .unwrap();
        take_string(merch_dispatch_command_json(handle, live_tx2.as_ptr()));
        let mode_c = CString::new("mockup3d").unwrap();
        let (mut sp, mut sl) = (ptr::null_mut(), 0usize);
        let stage_ok = merch_export_stage_png(handle, mode_c.as_ptr(), 160, 160, &mut sp, &mut sl);
        if stage_ok {
            let sbytes = slice::from_raw_parts(sp, sl);
            assert_eq!(&sbytes[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
            merch_free_bytes(sp, sl);
        }
        let svg_after_stage = take_string(merch_export_guide_svg(handle));
        assert_ne!(svg_after_stage, svg_after);

        merch_engine_destroy(handle);
    }
}

#[test]
fn ffi_live_gestures_coalesce_into_single_undo_step() {
    use saier_merch_ffi::{merch_commit_gesture, merch_pan_artwork};
    unsafe {
        let handle = merch_engine_create();
        let art = vec![200u8; 32 * 32 * 4];
        let name = CString::new("gesture.png").unwrap();
        assert!(merch_set_artwork_rgba(
            handle,
            art.as_ptr(),
            32,
            32,
            name.as_ptr()
        ));

        let initial: serde_json::Value =
            serde_json::from_str(&take_string(merch_copy_state_json(handle))).unwrap();
        let init_ox = initial["transform"]["offsetX"].as_f64().unwrap();
        assert_eq!(initial["canUndo"], false);

        // 10 live pan ticks + commit_gesture must yield exactly 1 undo step.
        for _ in 0..10 {
            merch_pan_artwork(handle, 0.01, 0.0);
        }
        merch_commit_gesture(handle);

        let after_pan: serde_json::Value =
            serde_json::from_str(&take_string(merch_copy_state_json(handle))).unwrap();
        assert_eq!(after_pan["canUndo"], true);
        assert!(
            (after_pan["transform"]["offsetX"].as_f64().unwrap() - (init_ox + 0.1)).abs() < 1e-6
        );

        let cmd_undo = CString::new(r#"{"cmd":"undo"}"#).unwrap();
        let undone_pan: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, cmd_undo.as_ptr()),
        ))
        .unwrap();
        assert!((undone_pan["transform"]["offsetX"].as_f64().unwrap() - init_ox).abs() < 1e-9);
        assert_eq!(undone_pan["canUndo"], false);

        // 5 live set_transform calls + 1 non-live set_transform must yield exactly 1 undo step.
        for i in 1..=5 {
            let cmd = CString::new(format!(
                r#"{{"cmd":"set_transform","transform":{{"offsetX":{},"offsetY":0.0,"scale":1.0,"rotation":0.0}},"live":true}}"#,
                f64::from(i) * 0.02
            ))
            .unwrap();
            let _ = take_string(merch_dispatch_command_json(handle, cmd.as_ptr()));
        }
        let cmd_commit = CString::new(
            r#"{"cmd":"set_transform","transform":{"offsetX":0.12,"offsetY":0.0,"scale":1.0,"rotation":0.0},"live":false}"#,
        )
        .unwrap();
        let after_tx: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, cmd_commit.as_ptr()),
        ))
        .unwrap();
        assert_eq!(after_tx["canUndo"], true);
        assert!((after_tx["transform"]["offsetX"].as_f64().unwrap() - 0.12).abs() < 1e-9);

        let undone_tx: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, cmd_undo.as_ptr()),
        ))
        .unwrap();
        assert!((undone_tx["transform"]["offsetX"].as_f64().unwrap() - init_ox).abs() < 1e-9);
        assert_eq!(undone_tx["canUndo"], false);
        assert_eq!(undone_tx["canRedo"], true);

        // Live edit after undo immediately flips canUndo/canRedo, and returning to start restores them.
        let cmd_live_diff = CString::new(format!(
            r#"{{"cmd":"set_transform","transform":{{"offsetX":{},"offsetY":0.0,"scale":1.0,"rotation":0.0}},"live":true}}"#,
            init_ox + 0.05
        ))
        .unwrap();
        let live_diff: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, cmd_live_diff.as_ptr()),
        ))
        .unwrap();
        assert_eq!(live_diff["canUndo"], true);
        assert_eq!(live_diff["canRedo"], false);

        let cmd_live_back = CString::new(format!(
            r#"{{"cmd":"set_transform","transform":{{"offsetX":{init_ox},"offsetY":0.0,"scale":1.0,"rotation":0.0}},"live":true}}"#
        ))
        .unwrap();
        let live_back: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, cmd_live_back.as_ptr()),
        ))
        .unwrap();
        assert_eq!(live_back["canUndo"], false);
        assert_eq!(live_back["canRedo"], true);
        merch_commit_gesture(handle);

        // Trackpad rotation stays within the signed (-180, 180] inspector slider range.
        saier_merch_ffi::merch_rotate_artwork(handle, -15.0);
        merch_commit_gesture(handle);
        let rot_neg: serde_json::Value =
            serde_json::from_str(&take_string(merch_copy_state_json(handle))).unwrap();
        assert!((rot_neg["transform"]["rotation"].as_f64().unwrap() - (-15.0)).abs() < 1e-9);

        saier_merch_ffi::merch_rotate_artwork(handle, 15.0);
        saier_merch_ffi::merch_rotate_artwork(handle, 200.0);
        merch_commit_gesture(handle);
        let rot_wrap: serde_json::Value =
            serde_json::from_str(&take_string(merch_copy_state_json(handle))).unwrap();
        assert!((rot_wrap["transform"]["rotation"].as_f64().unwrap() - (-160.0)).abs() < 1e-9);

        // Reset to clean undo=false, redo=true state, then apply canceling FP pan deltas.
        let cmd_reset_rot = CString::new(
            r#"{"cmd":"set_transform","transform":{"offsetX":0.0,"offsetY":0.0,"scale":1.0,"rotation":0.0},"live":false}"#,
        )
        .unwrap();
        let _ = take_string(merch_dispatch_command_json(handle, cmd_reset_rot.as_ptr()));
        let cmd_push = CString::new(
            r#"{"cmd":"set_transform","transform":{"offsetX":0.5,"offsetY":0.0,"scale":1.0,"rotation":0.0},"live":false}"#,
        )
        .unwrap();
        let _ = take_string(merch_dispatch_command_json(handle, cmd_push.as_ptr()));
        let _ = take_string(merch_dispatch_command_json(handle, cmd_undo.as_ptr()));
        let base: serde_json::Value =
            serde_json::from_str(&take_string(merch_copy_state_json(handle))).unwrap();
        let base_ox = base["transform"]["offsetX"].as_f64().unwrap();
        assert_eq!(base["canRedo"], true);

        merch_pan_artwork(handle, 0.1, 0.0);
        merch_pan_artwork(handle, 0.2, 0.0);
        merch_pan_artwork(handle, -0.3, 0.0);
        let drifted: serde_json::Value =
            serde_json::from_str(&take_string(merch_copy_state_json(handle))).unwrap();
        assert_eq!(drifted["canRedo"], true);
        merch_commit_gesture(handle);
        let after_drift: serde_json::Value =
            serde_json::from_str(&take_string(merch_copy_state_json(handle))).unwrap();
        assert_eq!(
            after_drift["transform"]["offsetX"].as_f64().unwrap(),
            base_ox
        );
        assert_eq!(after_drift["canRedo"], true);

        // No-op, invalid, and preflight commands mid-gesture must not split the undo step.
        let cur_tpl = after_drift["spec"]["id"].as_str().unwrap().to_owned();
        let cmd_live_01 = CString::new(
            r#"{"cmd":"set_transform","transform":{"offsetX":0.1,"offsetY":0.0,"scale":1.0,"rotation":0.0},"live":true}"#,
        )
        .unwrap();
        let _ = take_string(merch_dispatch_command_json(handle, cmd_live_01.as_ptr()));
        let cmd_same =
            CString::new(format!(r#"{{"cmd":"select_template","id":"{cur_tpl}"}}"#)).unwrap();
        let _ = take_string(merch_dispatch_command_json(handle, cmd_same.as_ptr()));
        let cmd_bad = CString::new(r#"{"cmd":"select_template","id":"missing_id"}"#).unwrap();
        let bad_resp: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, cmd_bad.as_ptr()),
        ))
        .unwrap();
        assert!(bad_resp.get("error").is_some());
        let cmd_pf = CString::new(r#"{"cmd":"run_preflight"}"#).unwrap();
        let _ = take_string(merch_dispatch_command_json(handle, cmd_pf.as_ptr()));
        let cmd_live_02 = CString::new(
            r#"{"cmd":"set_transform","transform":{"offsetX":0.2,"offsetY":0.0,"scale":1.0,"rotation":0.0},"live":false}"#,
        )
        .unwrap();
        let _ = take_string(merch_dispatch_command_json(handle, cmd_live_02.as_ptr()));
        let undone_split: serde_json::Value = serde_json::from_str(&take_string(
            merch_dispatch_command_json(handle, cmd_undo.as_ptr()),
        ))
        .unwrap();
        assert!((undone_split["transform"]["offsetX"].as_f64().unwrap() - base_ox).abs() < 1e-9);

        merch_engine_destroy(handle);
    }
}
