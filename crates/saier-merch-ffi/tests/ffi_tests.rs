use std::ffi::{CStr, CString};
use std::ptr;
use std::slice;

use saier_merch_ffi::{
    merch_copy_state_json, merch_copy_templates_json, merch_dispatch_command_json,
    merch_engine_create, merch_engine_destroy, merch_export_guide_svg, merch_export_sheet_png,
    merch_export_stage_png, merch_free_bytes, merch_free_f32, merch_free_string,
    merch_get_state_revision, merch_load_project_bytes, merch_render_motion_frame_rgba,
    merch_save_project_bytes, merch_set_artwork_rgba, merch_synthesize_soundtrack_pcm,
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
