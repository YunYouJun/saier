//! Thin C-ABI bridge exposing [`MerchController`] to native Apple (SwiftUI/Metal) and Windows
//! (WinUI 3/DX12) shells.

pub mod controller;

use std::ffi::{c_char, c_void, CStr, CString};
use std::ptr;
use std::slice;

use saier_merch_core::audio::{synthesize_cue_pcm, AudioCue};
use saier_merch_core::delivery::DeliveryKind;
use saier_merch_core::export::ExportKind;
use saier_merch_core::template::builtin_print_templates;
use saier_merch_render::{MerchFrameEvents, StageViewMode};

use crate::controller::MerchController;

/// Opaque handle owned by the native host shell.
pub struct SaierMerchHandle {
    ctrl: MerchController,
}

/// C-ABI mirror of [`MerchFrameEvents`].
#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
pub struct SaierMerchFrameEvents {
    pub pose_amount: f64,
    pub pose_velocity: f64,
    pub star_x: f64,
    pub star_touching: bool,
    pub star_impact_triggered: bool,
    pub peel_delta: f64,
    pub audio_cue: i32,
}

/// C-ABI camera pose returned by [`merch_turntable_tick`].
#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
pub struct SaierMerchCameraPose {
    pub yaw_rad: f32,
    pub pitch_rad: f32,
    pub zoom: f32,
    pub playing: bool,
}

impl SaierMerchFrameEvents {
    fn from_pair(ev: MerchFrameEvents, cue: AudioCue) -> Self {
        Self {
            pose_amount: ev.pose_amount,
            pose_velocity: ev.pose_velocity,
            star_x: ev.star_x,
            star_touching: ev.star_touching,
            star_impact_triggered: ev.star_impact_triggered,
            peel_delta: ev.peel_delta,
            audio_cue: cue as i32,
        }
    }
}

fn into_c_string(s: String) -> *mut c_char {
    CString::new(s)
        .unwrap_or_else(|_| CString::new("{}").expect("static fallback"))
        .into_raw()
}

fn write_owned_bytes(bytes: Vec<u8>, out_ptr: *mut *mut u8, out_len: *mut usize) -> bool {
    if out_ptr.is_null() || out_len.is_null() {
        return false;
    }
    let mut boxed = bytes.into_boxed_slice();
    let len = boxed.len();
    let ptr = boxed.as_mut_ptr();
    std::mem::forget(boxed);
    unsafe {
        *out_ptr = ptr;
        *out_len = len;
    }
    true
}

#[no_mangle]
pub extern "C" fn merch_engine_create() -> *mut SaierMerchHandle {
    Box::into_raw(Box::new(SaierMerchHandle {
        ctrl: MerchController::new(),
    }))
}

/// # Safety
/// `handle` must come from [`merch_engine_create`] and not be used afterward.
#[no_mangle]
pub unsafe extern "C" fn merch_engine_destroy(handle: *mut SaierMerchHandle) {
    if !handle.is_null() {
        drop(Box::from_raw(handle));
    }
}

/// # Safety
/// `handle` must be valid; `ca_metal_layer` must be a valid `CAMetalLayer*` kept alive until detach.
#[no_mangle]
pub unsafe extern "C" fn merch_attach_metal_layer(
    handle: *mut SaierMerchHandle,
    ca_metal_layer: *mut c_void,
    pixel_w: u32,
    pixel_h: u32,
) -> bool {
    let Some(h) = handle.as_mut() else {
        return false;
    };
    h.ctrl.attach_metal_layer(ca_metal_layer, pixel_w, pixel_h)
}

/// # Safety
/// `handle` must be valid; `swapchain_panel` must be a valid `ISwapChainPanelNative*` COM pointer.
#[no_mangle]
pub unsafe extern "C" fn merch_attach_swapchain_panel(
    handle: *mut SaierMerchHandle,
    swapchain_panel: *mut c_void,
    pixel_w: u32,
    pixel_h: u32,
) -> bool {
    let Some(h) = handle.as_mut() else {
        return false;
    };
    h.ctrl
        .attach_swapchain_panel(swapchain_panel, pixel_w, pixel_h)
}

/// # Safety
/// `handle` must be valid or null.
#[no_mangle]
pub unsafe extern "C" fn merch_detach_surface(handle: *mut SaierMerchHandle) {
    if let Some(h) = handle.as_mut() {
        h.ctrl.detach_surface();
    }
}

/// # Safety
/// `handle` must be valid or null.
#[no_mangle]
pub unsafe extern "C" fn merch_resize_viewport(
    handle: *mut SaierMerchHandle,
    pixel_w: u32,
    pixel_h: u32,
) {
    if let Some(h) = handle.as_mut() {
        h.ctrl.resize_viewport(pixel_w, pixel_h);
    }
}

/// # Safety
/// `handle` must be valid or null.
#[no_mangle]
pub unsafe extern "C" fn merch_render_frame(handle: *mut SaierMerchHandle) -> bool {
    match handle.as_mut() {
        Some(h) => h.ctrl.render_frame(),
        None => false,
    }
}

/// # Safety
/// `handle` must be valid or null.
#[no_mangle]
pub unsafe extern "C" fn merch_get_presented_frames(handle: *const SaierMerchHandle) -> u64 {
    match handle.as_ref() {
        Some(h) => h.ctrl.presented_frames(),
        None => 0,
    }
}

/// # Safety
/// `handle` must be valid or null.
#[no_mangle]
pub unsafe extern "C" fn merch_get_state_revision(handle: *const SaierMerchHandle) -> u64 {
    match handle.as_ref() {
        Some(h) => h.ctrl.state_revision(),
        None => 0,
    }
}

/// # Safety
/// `handle` must be valid or null. Returned string must be freed with [`merch_free_string`].
#[no_mangle]
pub unsafe extern "C" fn merch_copy_state_json(handle: *const SaierMerchHandle) -> *mut c_char {
    match handle.as_ref() {
        Some(h) => into_c_string(h.ctrl.state_json()),
        None => ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn merch_copy_templates_json() -> *mut c_char {
    let presets = builtin_print_templates();
    into_c_string(serde_json::to_string(&presets).unwrap_or_else(|_| "[]".to_owned()))
}

/// # Safety
/// `handle` and `command_json` must be valid pointers. Returned string must be freed with [`merch_free_string`].
#[no_mangle]
pub unsafe extern "C" fn merch_dispatch_command_json(
    handle: *mut SaierMerchHandle,
    command_json: *const c_char,
) -> *mut c_char {
    let (Some(h), false) = (handle.as_mut(), command_json.is_null()) else {
        return ptr::null_mut();
    };
    let Ok(cmd_str) = CStr::from_ptr(command_json).to_str() else {
        return into_c_string("{\"ok\":false,\"error\":\"Invalid UTF-8 command\"}".to_owned());
    };
    match h.ctrl.dispatch_command(cmd_str) {
        Ok(state_json) => into_c_string(state_json),
        Err(err) => {
            let err_json = serde_json::json!({ "ok": false, "error": err }).to_string();
            into_c_string(err_json)
        }
    }
}

/// # Safety
/// `handle` and `rgba` must be valid pointers for `width * height * 4` bytes.
#[no_mangle]
pub unsafe extern "C" fn merch_set_artwork_rgba(
    handle: *mut SaierMerchHandle,
    rgba: *const u8,
    width: u32,
    height: u32,
    name: *const c_char,
) -> bool {
    let (Some(h), false) = (handle.as_mut(), rgba.is_null()) else {
        return false;
    };
    let Some(len) = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
    else {
        return false;
    };
    let slice = slice::from_raw_parts(rgba, len);
    let label = if name.is_null() {
        "artwork".to_owned()
    } else {
        CStr::from_ptr(name).to_string_lossy().into_owned()
    };
    h.ctrl.set_artwork_rgba(slice, width, height, label).is_ok()
}

/// # Safety
/// `handle` and `rgba` must be valid pointers for `width * height * 4` bytes.
#[no_mangle]
pub unsafe extern "C" fn merch_set_foil_mask_rgba(
    handle: *mut SaierMerchHandle,
    rgba: *const u8,
    width: u32,
    height: u32,
) -> bool {
    let (Some(h), false) = (handle.as_mut(), rgba.is_null()) else {
        return false;
    };
    let Some(len) = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
    else {
        return false;
    };
    let slice = slice::from_raw_parts(rgba, len);
    h.ctrl.set_foil_mask_rgba(slice, width, height).is_ok()
}

/// # Safety
/// `handle` must be valid or null.
#[no_mangle]
pub unsafe extern "C" fn merch_clear_foil_mask(handle: *mut SaierMerchHandle) {
    if let Some(h) = handle.as_mut() {
        h.ctrl.clear_foil_mask();
    }
}

/// # Safety
/// `handle` and `rgba` must be valid pointers for `width * height * 4` bytes.
#[no_mangle]
pub unsafe extern "C" fn merch_set_text_overlay_rgba(
    handle: *mut SaierMerchHandle,
    rgba: *const u8,
    width: u32,
    height: u32,
) -> bool {
    let (Some(h), false) = (handle.as_mut(), rgba.is_null()) else {
        return false;
    };
    let Some(len) = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
    else {
        return false;
    };
    let slice = slice::from_raw_parts(rgba, len);
    h.ctrl.set_text_overlay_rgba(slice, width, height).is_ok()
}

/// # Safety
/// `handle` must be valid or null.
#[no_mangle]
pub unsafe extern "C" fn merch_clear_text_overlay(handle: *mut SaierMerchHandle) {
    if let Some(h) = handle.as_mut() {
        h.ctrl.clear_text_overlay();
    }
}

/// # Safety
/// `handle` must be valid or null.
#[no_mangle]
pub unsafe extern "C" fn merch_pan_artwork(
    handle: *mut SaierMerchHandle,
    dx_frac: f64,
    dy_frac: f64,
) {
    if let Some(h) = handle.as_mut() {
        h.ctrl.pan_artwork(dx_frac, dy_frac);
    }
}

/// # Safety
/// `handle` must be valid or null.
#[no_mangle]
pub unsafe extern "C" fn merch_zoom_artwork(handle: *mut SaierMerchHandle, factor: f64) {
    if let Some(h) = handle.as_mut() {
        h.ctrl.zoom_artwork(factor);
    }
}

/// # Safety
/// `handle` must be valid or null.
#[no_mangle]
pub unsafe extern "C" fn merch_rotate_artwork(handle: *mut SaierMerchHandle, delta_deg: f64) {
    if let Some(h) = handle.as_mut() {
        h.ctrl.rotate_artwork(delta_deg);
    }
}

/// # Safety
/// `handle` must be valid or null.
#[no_mangle]
pub unsafe extern "C" fn merch_commit_gesture(handle: *mut SaierMerchHandle) {
    if let Some(h) = handle.as_mut() {
        h.ctrl.commit_gesture();
    }
}

/// # Safety
/// `handle` must be valid or null.
#[no_mangle]
pub unsafe extern "C" fn merch_set_camera(
    handle: *mut SaierMerchHandle,
    yaw_rad: f32,
    pitch_rad: f32,
    zoom: f32,
) {
    if let Some(h) = handle.as_mut() {
        h.ctrl.set_camera(yaw_rad, pitch_rad, zoom);
    }
}

/// # Safety
/// `handle` must be valid or null.
#[no_mangle]
pub unsafe extern "C" fn merch_set_styling_yaw(handle: *mut SaierMerchHandle, yaw_deg: f64) {
    if let Some(h) = handle.as_mut() {
        h.ctrl.set_styling_yaw(yaw_deg);
    }
}

/// # Safety
/// `handle` must be valid or null.
#[no_mangle]
pub unsafe extern "C" fn merch_set_compare_tilt(handle: *mut SaierMerchHandle, degrees: f32) {
    if let Some(h) = handle.as_mut() {
        h.ctrl.set_compare_tilt(degrees);
    }
}

/// # Safety
/// `handle` must be valid or null.
#[no_mangle]
pub unsafe extern "C" fn merch_motion_scrub(
    handle: *mut SaierMerchHandle,
    amount: f64,
    angle: f64,
    side: f64,
) -> SaierMerchFrameEvents {
    match handle.as_mut() {
        Some(h) => {
            let (ev, cue) = h.ctrl.motion_scrub(amount, angle, side);
            SaierMerchFrameEvents::from_pair(ev, cue)
        }
        None => SaierMerchFrameEvents::default(),
    }
}

/// # Safety
/// `handle` must be valid or null.
#[no_mangle]
pub unsafe extern "C" fn merch_motion_tick(
    handle: *mut SaierMerchHandle,
    dt_secs: f64,
) -> SaierMerchFrameEvents {
    match handle.as_mut() {
        Some(h) => {
            let (ev, cue) = h.ctrl.motion_tick(dt_secs);
            SaierMerchFrameEvents::from_pair(ev, cue)
        }
        None => SaierMerchFrameEvents::default(),
    }
}

/// # Safety
/// `handle` must be valid or null.
#[no_mangle]
pub unsafe extern "C" fn merch_motion_set_dragging(handle: *mut SaierMerchHandle, dragging: bool) {
    if let Some(h) = handle.as_mut() {
        h.ctrl.set_motion_dragging(dragging);
    }
}

/// # Safety
/// `handle` must be valid or null.
#[no_mangle]
pub unsafe extern "C" fn merch_motion_is_active(handle: *const SaierMerchHandle) -> bool {
    match handle.as_ref() {
        Some(h) => h.ctrl.is_motion_active(),
        None => false,
    }
}

/// # Safety
/// `handle` must be valid or null.
#[no_mangle]
pub unsafe extern "C" fn merch_turntable_tick(
    handle: *mut SaierMerchHandle,
    dt_secs: f64,
) -> SaierMerchCameraPose {
    match handle.as_mut() {
        Some(h) => {
            let (yaw_rad, pitch_rad, zoom, playing) = h.ctrl.turntable_tick(dt_secs);
            SaierMerchCameraPose {
                yaw_rad,
                pitch_rad,
                zoom,
                playing,
            }
        }
        None => SaierMerchCameraPose::default(),
    }
}

/// # Safety
/// `handle`, `kind`, `out_ptr`, and `out_len` must be valid pointers. Free output with [`merch_free_bytes`].
#[no_mangle]
pub unsafe extern "C" fn merch_export_sheet_png(
    handle: *mut SaierMerchHandle,
    kind: *const c_char,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> bool {
    let (Some(h), false) = (handle.as_mut(), kind.is_null()) else {
        return false;
    };
    let kind_val = match CStr::from_ptr(kind).to_str().unwrap_or("print") {
        "trim" => ExportKind::Trim,
        "proof" => ExportKind::Proof,
        _ => ExportKind::Print,
    };
    match h.ctrl.export_sheet_png(kind_val) {
        Ok(bytes) => write_owned_bytes(bytes, out_ptr, out_len),
        Err(_) => false,
    }
}

/// # Safety
/// `handle` must be valid or null. Returned string must be freed with [`merch_free_string`].
#[no_mangle]
pub unsafe extern "C" fn merch_export_guide_svg(handle: *mut SaierMerchHandle) -> *mut c_char {
    match handle.as_mut() {
        Some(h) => into_c_string(h.ctrl.export_guide_svg()),
        None => ptr::null_mut(),
    }
}

/// # Safety
/// `handle`, `out_ptr`, and `out_len` must be valid pointers. Free output with [`merch_free_bytes`].
#[no_mangle]
pub unsafe extern "C" fn merch_export_print_bundle_zip(
    handle: *mut SaierMerchHandle,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> bool {
    let Some(h) = handle.as_mut() else {
        return false;
    };
    match h.ctrl.export_print_bundle_zip() {
        Ok(bytes) => write_owned_bytes(bytes, out_ptr, out_len),
        Err(_) => false,
    }
}

/// # Safety
/// `handle`, `out_ptr`, and `out_len` must be valid pointers. Free output with [`merch_free_bytes`].
#[no_mangle]
pub unsafe extern "C" fn merch_export_print_pdf(
    handle: *mut SaierMerchHandle,
    cmyk: bool,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> bool {
    let Some(h) = handle.as_mut() else {
        return false;
    };
    match h.ctrl.export_print_pdf(cmyk) {
        Ok(bytes) => write_owned_bytes(bytes, out_ptr, out_len),
        Err(_) => false,
    }
}

/// # Safety
/// `handle`, `out_ptr`, and `out_len` must be valid pointers. Free output with [`merch_free_bytes`].
#[no_mangle]
pub unsafe extern "C" fn merch_export_print_psd(
    handle: *mut SaierMerchHandle,
    cmyk: bool,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> bool {
    let Some(h) = handle.as_mut() else {
        return false;
    };
    match h.ctrl.export_print_psd(cmyk) {
        Ok(bytes) => write_owned_bytes(bytes, out_ptr, out_len),
        Err(_) => false,
    }
}

/// # Safety
/// `handle` and `kind` must be valid pointers. Returned string must be freed with [`merch_free_string`].
#[no_mangle]
pub unsafe extern "C" fn merch_copy_delivery_filename(
    handle: *const SaierMerchHandle,
    kind: *const c_char,
) -> *mut c_char {
    let (Some(h), false) = (handle.as_ref(), kind.is_null()) else {
        return ptr::null_mut();
    };
    let kind_str = CStr::from_ptr(kind).to_str().unwrap_or("print");
    into_c_string(
        h.ctrl
            .delivery_filename(DeliveryKind::from_str_name(kind_str)),
    )
}

/// # Safety
/// `handle`, `out_ptr`, and `out_len` must be valid pointers. Free output with [`merch_free_bytes`].
#[no_mangle]
pub unsafe extern "C" fn merch_render_motion_frame_rgba(
    handle: *mut SaierMerchHandle,
    time_secs: f64,
    width: u32,
    height: u32,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
    out_events: *mut SaierMerchFrameEvents,
) -> bool {
    let Some(h) = handle.as_mut() else {
        return false;
    };
    match h.ctrl.render_motion_frame_rgba(time_secs, width, height) {
        Ok((rgba, events, cue)) => {
            if !out_events.is_null() {
                *out_events = SaierMerchFrameEvents::from_pair(events, cue);
            }
            write_owned_bytes(rgba, out_ptr, out_len)
        }
        Err(_) => false,
    }
}

/// # Safety
/// `handle`, `out_ptr`, and `out_len` must be valid pointers. Free output with [`merch_free_bytes`].
#[no_mangle]
pub unsafe extern "C" fn merch_render_turntable_frame_rgba(
    handle: *mut SaierMerchHandle,
    phase: f64,
    width: u32,
    height: u32,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> bool {
    let Some(h) = handle.as_mut() else {
        return false;
    };
    match h.ctrl.render_turntable_frame_rgba(phase, width, height) {
        Ok(rgba) => write_owned_bytes(rgba, out_ptr, out_len),
        Err(_) => false,
    }
}

fn write_owned_f32(samples: Vec<f32>, out_ptr: *mut *mut f32, out_len: *mut usize) -> bool {
    if out_ptr.is_null() || out_len.is_null() {
        return false;
    }
    let mut boxed = samples.into_boxed_slice();
    let len = boxed.len();
    let ptr = boxed.as_mut_ptr();
    std::mem::forget(boxed);
    unsafe {
        *out_ptr = ptr;
        *out_len = len;
    }
    true
}

/// # Safety
/// `handle`, `view_mode`, `out_ptr`, and `out_len` must be valid pointers. Free output with [`merch_free_bytes`].
#[no_mangle]
pub unsafe extern "C" fn merch_export_stage_png(
    handle: *mut SaierMerchHandle,
    view_mode: *const c_char,
    width: u32,
    height: u32,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> bool {
    let (Some(h), false) = (handle.as_mut(), view_mode.is_null()) else {
        return false;
    };
    let mode = match CStr::from_ptr(view_mode).to_str().unwrap_or("mockup3d") {
        "flat" => StageViewMode::Flat,
        "showcase" => StageViewMode::Showcase,
        "booth" => StageViewMode::Booth,
        "compare" => StageViewMode::Compare,
        "motion" => StageViewMode::Motion,
        _ => StageViewMode::Mockup3d,
    };
    match h.ctrl.export_stage_png(mode, width, height) {
        Ok(bytes) => write_owned_bytes(bytes, out_ptr, out_len),
        Err(_) => false,
    }
}

/// # Safety
/// `out_ptr` and `out_len` must be valid pointers. Free output with [`merch_free_f32`].
#[no_mangle]
pub unsafe extern "C" fn merch_synthesize_cue_pcm(
    cue_id: i32,
    amount: f64,
    out_ptr: *mut *mut f32,
    out_len: *mut usize,
) -> bool {
    let pcm = synthesize_cue_pcm(AudioCue::from_i32(cue_id), amount);
    write_owned_f32(pcm, out_ptr, out_len)
}

/// # Safety
/// `handle`, `out_ptr`, and `out_len` must be valid pointers. Free output with [`merch_free_f32`].
#[no_mangle]
pub unsafe extern "C" fn merch_synthesize_soundtrack_pcm(
    handle: *const SaierMerchHandle,
    out_ptr: *mut *mut f32,
    out_len: *mut usize,
) -> bool {
    let Some(h) = handle.as_ref() else {
        return false;
    };
    let pcm = h.ctrl.synthesize_soundtrack_pcm();
    write_owned_f32(pcm, out_ptr, out_len)
}

/// # Safety
/// `handle`, `out_ptr`, and `out_len` must be valid pointers. Free output with [`merch_free_bytes`].
#[no_mangle]
pub unsafe extern "C" fn merch_save_project_bytes(
    handle: *mut SaierMerchHandle,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> bool {
    let Some(h) = handle.as_mut() else {
        return false;
    };
    match h.ctrl.save_project_bytes() {
        Ok(bytes) => write_owned_bytes(bytes, out_ptr, out_len),
        Err(_) => false,
    }
}

/// # Safety
/// `handle` and `data` must be valid pointers for `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn merch_load_project_bytes(
    handle: *mut SaierMerchHandle,
    data: *const u8,
    len: usize,
) -> bool {
    let (Some(h), false) = (handle.as_mut(), data.is_null() || len == 0) else {
        return false;
    };
    let slice = slice::from_raw_parts(data, len);
    h.ctrl.load_project_bytes(slice).is_ok()
}

/// # Safety
/// `ptr` must have been returned by this library or be null.
#[no_mangle]
pub unsafe extern "C" fn merch_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(CString::from_raw(ptr));
    }
}

/// # Safety
/// `(ptr, len)` must have been returned by this library or be `(null, 0)`.
#[no_mangle]
pub unsafe extern "C" fn merch_free_bytes(ptr: *mut u8, len: usize) {
    if !ptr.is_null() {
        let slice_ptr = ptr::slice_from_raw_parts_mut(ptr, len);
        drop(Box::from_raw(slice_ptr));
    }
}

/// # Safety
/// `(ptr, len)` must have been returned by this library or be `(null, 0)`.
#[no_mangle]
pub unsafe extern "C" fn merch_free_f32(ptr: *mut f32, len: usize) {
    if !ptr.is_null() {
        let slice_ptr = ptr::slice_from_raw_parts_mut(ptr, len);
        drop(Box::from_raw(slice_ptr));
    }
}
