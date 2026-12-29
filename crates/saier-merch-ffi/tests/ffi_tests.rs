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
        assert_eq!(templates.as_array().unwrap().len(), 21);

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
        let has_gpu = saier_merch_render::MerchGpuRenderer::new_headless().is_ok();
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

        if saier_merch_render::MerchGpuRenderer::new_headless().is_ok() {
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

        if saier_merch_render::MerchGpuRenderer::new_headless().is_ok() {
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
