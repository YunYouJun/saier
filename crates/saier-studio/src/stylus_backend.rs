use serde::{Deserialize, Serialize};

use crate::prefs::StylusBackendPref;

/// Active OS stylus driver backend actually serving tablet pen events.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActiveStylusDriver {
    /// Platform-native SDL3 pen subsystem (macOS NSEvent / Linux libinput / fallback).
    #[default]
    SdlNative,
    /// Windows `WM_POINTER` + `GetPointerPenInfoHistory` (Windows Ink).
    WindowsInk,
    /// Windows native `wintab32.dll` packet queue (`WTInfoW` / `WTOpenW` / `WTPacketsGet`).
    Wintab,
}

impl ActiveStylusDriver {
    /// Localized display label for UI telemetry and diagnostics.
    #[must_use]
    pub const fn label(self, zh: bool) -> &'static str {
        match self {
            Self::SdlNative => {
                if zh {
                    "系统原生笔"
                } else {
                    "System Native"
                }
            }
            Self::WindowsInk => "Windows Ink",
            Self::Wintab => {
                if zh {
                    "Wintab 原生"
                } else {
                    "Wintab Native"
                }
            }
        }
    }
}

/// Live stylus driver & tablet capability snapshot shown in UI and diagnostic bundles.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StylusRuntimeInfo {
    pub requested_pref: StylusBackendPref,
    pub active_driver: ActiveStylusDriver,
    pub wintab_dll_loaded: bool,
    pub device_name: String,
    pub max_pressure: u32,
    pub supports_tilt: bool,
    pub supports_rotation: bool,
    pub reported_rate_hz: u32,
    pub measured_rate_hz: f32,
    pub ink_feedback_suppressed: bool,
    pub fallback_reason: Option<String>,
}

impl StylusRuntimeInfo {
    /// Builds an initial baseline snapshot for the current compilation platform.
    #[must_use]
    pub fn for_current_platform(pref: StylusBackendPref) -> Self {
        #[cfg(target_os = "windows")]
        let active_driver = resolve_windows_driver(pref, false).0;
        #[cfg(not(target_os = "windows"))]
        let active_driver = ActiveStylusDriver::SdlNative;

        Self {
            requested_pref: pref,
            active_driver,
            wintab_dll_loaded: false,
            device_name: String::new(),
            max_pressure: 0,
            supports_tilt: false,
            supports_rotation: false,
            reported_rate_hz: 0,
            measured_rate_hz: 0.0,
            ink_feedback_suppressed: false,
            fallback_reason: None,
        }
    }

    /// Formats a concise one-line summary for the Brush & Tool panel and diagnostics.
    #[must_use]
    pub fn summary_label(&self, zh: bool) -> String {
        let driver = self.active_driver.label(zh);
        let mut parts: Vec<String> = vec![driver.to_owned()];

        if !self.device_name.trim().is_empty() {
            parts.push(self.device_name.trim().to_owned());
        }
        if self.max_pressure > 0 {
            parts.push(format!("{}L", self.max_pressure));
        }
        if self.measured_rate_hz >= 1.0 {
            parts.push(format!("{:.0}Hz", self.measured_rate_hz));
        } else if self.reported_rate_hz > 0 {
            parts.push(format!("{}Hz", self.reported_rate_hz));
        }
        if self.supports_tilt {
            parts.push(if zh { "倾角" } else { "Tilt" }.to_owned());
        }
        if let Some(reason) = &self.fallback_reason {
            if !reason.trim().is_empty() {
                parts.push(if zh {
                    format!("已回退: {reason}")
                } else {
                    format!("Fallback: {reason}")
                });
            }
        }
        parts.join(" · ")
    }
}

/// High-frequency stylus packet or state transition emitted by the native Windows tablet host.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum WindowsTabletEvent {
    Proximity {
        in_range: bool,
        eraser: bool,
        timestamp_ms: f64,
        driver: ActiveStylusDriver,
    },
    Sample {
        screen_x: f64,
        screen_y: f64,
        client_origin_px: Option<(i32, i32)>,
        scale_factor: Option<f32>,
        pressure: f32,
        tilt_x_deg: f32,
        tilt_y_deg: f32,
        twist_deg: f32,
        in_contact: bool,
        fresh_contact_start: bool,
        eraser: bool,
        buttons: u32,
        timestamp_ms: f64,
        driver: ActiveStylusDriver,
    },
    DeviceChanged,
    Deactivated {
        driver: Option<ActiveStylusDriver>,
    },
    QueueOverflowed {
        driver: Option<ActiveStylusDriver>,
    },
}

impl WindowsTabletEvent {
    /// Returns `true` when this event belongs to `expected` (or is a driver-neutral topology notice)
    /// and should be preserved across a driver switch.
    #[must_use]
    pub fn keep_for_driver(&self, expected: ActiveStylusDriver) -> bool {
        match *self {
            Self::Sample { driver, .. } | Self::Proximity { driver, .. } => driver == expected,
            Self::Deactivated { driver } | Self::QueueOverflowed { driver } => match driver {
                Some(d) => d == expected,
                None => false,
            },
            Self::DeviceChanged => true,
        }
    }
}

/// Returns the stylus driver choices genuinely supported by the active platform backend.
#[must_use]
pub const fn supported_backends() -> &'static [StylusBackendPref] {
    #[cfg(target_os = "windows")]
    {
        &[
            StylusBackendPref::Auto,
            StylusBackendPref::WindowsInk,
            StylusBackendPref::Wintab,
        ]
    }
    #[cfg(not(target_os = "windows"))]
    {
        &[StylusBackendPref::Auto]
    }
}

/// Resolves the Windows active driver and optional fallback explanation from user preference
/// and runtime availability of `wintab32.dll` + an attached Wintab digitizer context.
#[must_use]
pub const fn resolve_windows_driver(
    pref: StylusBackendPref,
    wintab_available: bool,
) -> (ActiveStylusDriver, Option<&'static str>) {
    match pref {
        StylusBackendPref::Auto | StylusBackendPref::WindowsInk => {
            (ActiveStylusDriver::WindowsInk, None)
        }
        StylusBackendPref::Wintab => {
            if wintab_available {
                (ActiveStylusDriver::Wintab, None)
            } else {
                (
                    ActiveStylusDriver::WindowsInk,
                    Some(
                        "wintab32.dll unavailable or no tablet detected; fell back to Windows Ink",
                    ),
                )
            }
        }
    }
}

/// Resolves the effective stylus driver preference for the current host OS.
#[must_use]
pub const fn resolve_effective_backend(pref: StylusBackendPref) -> StylusBackendPref {
    #[cfg(target_os = "windows")]
    {
        pref
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = pref;
        StylusBackendPref::Auto
    }
}

/// Returns validated SDL3 environment hint `(key, value)` pairs configuring the active stylus backend.
#[must_use]
pub fn sdl_stylus_hints(pref: StylusBackendPref) -> Vec<(&'static str, &'static str)> {
    let _ = resolve_effective_backend(pref);
    // Real SDL3 hint key (`SDL_HINT_PEN_MOUSE_EVENTS` = "SDL_PEN_MOUSE_EVENTS"): disable synthetic
    // legacy mouse-from-pen events so Saier handles pure tablet pen streams without double input.
    vec![("SDL_PEN_MOUSE_EVENTS", "0")]
}

/// Applies SDL3 stylus driver environment hints before `sdl3::init()`.
pub fn apply_sdl_stylus_hints(pref: StylusBackendPref) {
    for (k, v) in sdl_stylus_hints(pref) {
        std::env::set_var(k, v);
    }
}

/// Deterministic Wintab packet -> virtual desktop screen pixel coordinate mapper.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct WintabCoordMapping {
    pub out_org_x: i32,
    pub out_org_y: i32,
    pub out_ext_x: i32,
    pub out_ext_y: i32,
    pub sys_org_x: i32,
    pub sys_org_y: i32,
    pub sys_ext_x: i32,
    pub sys_ext_y: i32,
}

const fn resolve_wintab_axis_origin(
    ctx_org: i32,
    ctx_ext: i32,
    virt_org: i32,
    virt_ext: i32,
) -> i32 {
    let virt_max = (virt_org as i64) + (virt_ext as i64).abs();
    let ctx_span = (ctx_ext as i64).abs();
    if ctx_org == 0 && virt_org < 0 && ctx_span > virt_max {
        virt_org
    } else {
        ctx_org
    }
}

impl WintabCoordMapping {
    /// Builds a mapping from a Wintab `LOGCONTEXT` and Win32 virtual screen bounds, falling back
    /// to virtual screen bounds if the driver reports zero `sys_ext_x`/`sys_ext_y`.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub const fn from_context_and_virtual_screen(
        out_org_x: i32,
        out_org_y: i32,
        out_ext_x: i32,
        out_ext_y: i32,
        ctx_sys_org_x: i32,
        ctx_sys_org_y: i32,
        ctx_sys_ext_x: i32,
        ctx_sys_ext_y: i32,
        virt_org_x: i32,
        virt_org_y: i32,
        virt_ext_x: i32,
        virt_ext_y: i32,
    ) -> Self {
        let use_ctx_sys = ctx_sys_ext_x != 0 && ctx_sys_ext_y != 0;
        Self {
            out_org_x,
            out_org_y,
            out_ext_x,
            out_ext_y,
            sys_org_x: if use_ctx_sys {
                resolve_wintab_axis_origin(ctx_sys_org_x, ctx_sys_ext_x, virt_org_x, virt_ext_x)
            } else {
                virt_org_x
            },
            sys_org_y: if use_ctx_sys {
                resolve_wintab_axis_origin(ctx_sys_org_y, ctx_sys_ext_y, virt_org_y, virt_ext_y)
            } else {
                virt_org_y
            },
            sys_ext_x: if use_ctx_sys {
                ctx_sys_ext_x
            } else {
                virt_ext_x.abs()
            },
            sys_ext_y: if use_ctx_sys {
                ctx_sys_ext_y.abs()
            } else {
                virt_ext_y.abs()
            },
        }
    }

    /// Maps a raw Wintab `(pkX, pkY)` coordinate into virtual desktop physical pixels (`f64`).
    ///
    /// Win32 virtual desktop screen Y is strictly top-down (`[sys_org_y .. sys_org_y + |sys_ext_y|]`),
    /// whereas Wintab drivers inconsistently populate `lcSysExtY` as either positive
    /// `+SM_CYVIRTUALSCREEN` (Wacom `PressureTest.cpp` / Wine / Windows Wintab services) or negative
    /// `-SM_CYVIRTUALSCREEN`. Because screen Y always increases downward, vertical inversion
    /// depends strictly on `out_ext_y` sign (`invert_y = out_ext_y > 0` for bottom-up packet axes,
    /// `false` for top-down `out_ext_y < 0` contexts). Horizontal orientation follows signed Wintab
    /// rules (`(out_ext_x < 0) ^ (sys_ext_x < 0)`).
    #[must_use]
    pub fn map_packet_to_screen_px(&self, pk_x: i32, pk_y: i32) -> (f64, f64) {
        let sx = if self.out_ext_x == 0 || self.sys_ext_x == 0 {
            f64::from(pk_x)
        } else {
            let raw_nx =
                (f64::from(pk_x) - f64::from(self.out_org_x)) / f64::from(self.out_ext_x).abs();
            let invert_x = (self.out_ext_x < 0) ^ (self.sys_ext_x < 0);
            let nx = if invert_x { 1.0 - raw_nx } else { raw_nx };
            f64::from(self.sys_org_x) + nx * f64::from(self.sys_ext_x).abs()
        };

        let sy = if self.out_ext_y == 0 || self.sys_ext_y == 0 {
            f64::from(pk_y)
        } else {
            let raw_ny =
                (f64::from(pk_y) - f64::from(self.out_org_y)) / f64::from(self.out_ext_y).abs();
            let invert_y = self.out_ext_y > 0;
            let ny = if invert_y { 1.0 - raw_ny } else { raw_ny };
            f64::from(self.sys_org_y) + ny * f64::from(self.sys_ext_y).abs()
        };

        (sx, sy)
    }
}

/// Converts virtual-desktop screen pixels `(screen_x, screen_y)` into `egui` / `StudioController`
/// logical coordinates using the window's physical client origin and current `scale_factor`.
#[must_use]
pub fn screen_px_to_logical(
    screen_x: f64,
    screen_y: f64,
    client_origin_px: (i32, i32),
    scale_factor: f32,
) -> (f32, f32) {
    let scale = if scale_factor.is_finite() && scale_factor > 0.05 {
        f64::from(scale_factor)
    } else {
        1.0
    };
    let lx = ((screen_x - f64::from(client_origin_px.0)) / scale) as f32;
    let ly = ((screen_y - f64::from(client_origin_px.1)) / scale) as f32;
    (lx, ly)
}

/// Converts a queued `WindowsTabletEvent::Sample` into logical window coordinates, preferring the
/// capture-time `(captured_origin_px, captured_scale_factor)` snapshot so window moves or DPI
/// switches between queuing and SDL wakeup cannot misalign buffered pen packets.
#[must_use]
pub fn sample_screen_px_to_logical(
    screen_x: f64,
    screen_y: f64,
    captured_origin_px: Option<(i32, i32)>,
    captured_scale_factor: Option<f32>,
    fallback_origin_px: (i32, i32),
    fallback_scale_factor: f32,
) -> (f32, f32) {
    let origin = captured_origin_px.unwrap_or(fallback_origin_px);
    let scale = captured_scale_factor
        .filter(|s| s.is_finite() && (0.25..=8.0).contains(s))
        .unwrap_or(fallback_scale_factor);
    screen_px_to_logical(screen_x, screen_y, origin, scale)
}

/// Maps Windows `POINTER_INFO` HIMETRIC coordinates `(himetric_x, himetric_y)` into subpixel
/// virtual-desktop screen pixels using `GetPointerDeviceRects` device and display bounds,
/// falling back to `fallback_pixel` when bounds are invalid or the driver reports a stale jump.
#[must_use]
pub fn map_himetric_to_screen_px(
    himetric_x: i32,
    himetric_y: i32,
    dev_rect: (i32, i32, i32, i32),
    display_rect: (i32, i32, i32, i32),
    fallback_pixel: (i32, i32),
) -> (f64, f64) {
    let fb = (f64::from(fallback_pixel.0), f64::from(fallback_pixel.1));
    let dev_w = i64::from(dev_rect.2) - i64::from(dev_rect.0);
    let dev_h = i64::from(dev_rect.3) - i64::from(dev_rect.1);
    let disp_w = i64::from(display_rect.2) - i64::from(display_rect.0);
    let disp_h = i64::from(display_rect.3) - i64::from(display_rect.1);
    if dev_w <= 0 || dev_h <= 0 || disp_w <= 0 || disp_h <= 0 {
        return fb;
    }

    let nx = (f64::from(himetric_x) - f64::from(dev_rect.0)) / (dev_w as f64);
    let ny = (f64::from(himetric_y) - f64::from(dev_rect.1)) / (dev_h as f64);
    let sx = f64::from(display_rect.0) + nx * (disp_w as f64);
    let sy = f64::from(display_rect.1) + ny * (disp_h as f64);

    if !sx.is_finite() || !sy.is_finite() || (sx - fb.0).abs() > 4.0 || (sy - fb.1).abs() > 4.0 {
        return fb;
    }

    (sx, sy)
}

/// Wintab 1.4 `TU_CIRCLE` angular axis unit identifier.
pub const WINTAB_TU_CIRCLE: u32 = 3;

/// Converts Wintab `ORIENTATION` `(orAzimuth, orAltitude)` into `(tilt_x_deg, tilt_y_deg, inverted_eraser)`,
/// honoring driver-reported angular `axUnits` (`TU_CIRCLE`) and `FIX32` `axResolution` when available
/// so pens with restricted tilt cones (e.g. `0..60°`) do not stretch into `0..90°`.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn wintab_orientation_to_tilt_deg_with_res(
    azimuth_raw: i32,
    altitude_raw: i32,
    azimuth_max: i32,
    altitude_max: i32,
    azimuth_units: u32,
    azimuth_resolution: u32,
    altitude_units: u32,
    altitude_resolution: u32,
) -> (f32, f32, bool) {
    if azimuth_max <= 0 || altitude_max <= 0 {
        return (0.0, 0.0, altitude_raw < 0);
    }
    let inverted = altitude_raw < 0;
    let alt_clamped = f64::from(altitude_raw.abs().min(altitude_max));
    let alt_per_rev = if altitude_units == WINTAB_TU_CIRCLE && altitude_resolution > 0 {
        f64::from(altitude_resolution) / 65536.0
    } else {
        0.0
    };
    let alt_rad = if alt_per_rev >= 1.0 {
        ((alt_clamped / alt_per_rev) * core::f64::consts::TAU)
            .clamp(0.0, core::f64::consts::FRAC_PI_2)
    } else {
        (alt_clamped / f64::from(altitude_max)) * core::f64::consts::FRAC_PI_2
    };

    let az_per_rev = if azimuth_units == WINTAB_TU_CIRCLE && azimuth_resolution > 0 {
        f64::from(azimuth_resolution) / 65536.0
    } else {
        0.0
    };
    let az_rad = if az_per_rev >= 1.0 {
        (f64::from(azimuth_raw).rem_euclid(az_per_rev) / az_per_rev) * core::f64::consts::TAU
    } else {
        (f64::from(azimuth_raw.rem_euclid(azimuth_max)) / f64::from(azimuth_max))
            * core::f64::consts::TAU
    };

    let cos_alt = alt_rad.cos();
    let sin_alt = alt_rad.sin().max(1e-6);
    let vx = cos_alt * az_rad.sin();
    let vy = -cos_alt * az_rad.cos();

    let tilt_x = vx.atan2(sin_alt).to_degrees().clamp(-90.0, 90.0) as f32;
    let tilt_y = vy.atan2(sin_alt).to_degrees().clamp(-90.0, 90.0) as f32;
    (tilt_x, tilt_y, inverted)
}

/// Converts Wintab `ORIENTATION` `(orAzimuth, orAltitude)` into `(tilt_x_deg, tilt_y_deg, inverted_eraser)`
/// assuming full-range `0..=azimuth_max` (`0..360°`) and `0..=altitude_max` (`0..90°`).
#[must_use]
pub fn wintab_orientation_to_tilt_deg(
    azimuth_raw: i32,
    altitude_raw: i32,
    azimuth_max: i32,
    altitude_max: i32,
) -> (f32, f32, bool) {
    wintab_orientation_to_tilt_deg_with_res(
        azimuth_raw,
        altitude_raw,
        azimuth_max,
        altitude_max,
        0,
        0,
        0,
        0,
    )
}

/// Converts Wintab `ORIENTATION.orTwist` into degrees `[0, 360)`, honoring `TU_CIRCLE` `axResolution`
/// when reported by the driver.
#[must_use]
pub fn wintab_twist_to_deg(
    twist_raw: i32,
    twist_max: i32,
    twist_units: u32,
    twist_resolution: u32,
) -> f32 {
    if twist_max <= 0 {
        return 0.0;
    }
    if twist_units == WINTAB_TU_CIRCLE && twist_resolution > 0 {
        let per_rev = f64::from(twist_resolution) / 65536.0;
        if per_rev >= 1.0 {
            return ((f64::from(twist_raw).rem_euclid(per_rev) / per_rev) * 360.0) as f32;
        }
    }
    (twist_raw.rem_euclid(twist_max) as f32 / (twist_max as f32)) * 360.0
}

/// Normalizes a raw Wintab pressure value using device `[min_p, max_p]` bounds into `[0.0, 1.0]`.
#[must_use]
pub fn normalize_wintab_pressure(raw: u32, min_p: i32, max_p: i32) -> f32 {
    if max_p <= min_p {
        return 0.0;
    }
    let norm = (f64::from(raw) - f64::from(min_p)) / (f64::from(max_p) - f64::from(min_p));
    norm.clamp(0.0, 1.0) as f32
}

/// Normalizes Windows `POINTER_PEN_INFO.pressure` (`0..=1024`) into `[0.0, 1.0]`.
#[must_use]
pub fn normalize_win_ink_pressure(raw_0_1024: u32) -> f32 {
    (raw_0_1024.min(1024) as f32 / 1024.0).clamp(0.0, 1.0)
}

/// Returns `true` when Wintab's logical tip button (`bit 0`) is pressed, honoring driver tip
/// press/release thresholds instead of treating sub-threshold hover pressure as stroke contact.
#[must_use]
pub const fn wintab_tip_in_contact(pk_buttons: u32) -> bool {
    (pk_buttons & 1) != 0
}

/// Returns `true` when a Windows `WM_POINTER` pen sample represents primary stroke contact
/// (`POINTER_FLAG_INCONTACT | POINTER_FLAG_FIRSTBUTTON`) rather than a barrel-button action.
#[must_use]
pub const fn win_ink_primary_contact(pointer_flags: u32, is_up_or_leave: bool) -> bool {
    const POINTER_FLAG_INCONTACT: u32 = 0x0000_0004;
    const POINTER_FLAG_FIRSTBUTTON: u32 = 0x0000_0010;
    !is_up_or_leave
        && (pointer_flags & POINTER_FLAG_INCONTACT) != 0
        && (pointer_flags & POINTER_FLAG_FIRSTBUTTON) != 0
}

/// Returns `true` when Windows Ink reports physical tip contact (`POINTER_FLAG_INCONTACT`),
/// including when a barrel button replaces `FIRSTBUTTON` with `SECONDBUTTON` (e.g. Temp Eraser).
#[must_use]
pub const fn win_ink_tip_in_contact(pointer_flags: u32, is_up_or_leave: bool) -> bool {
    const POINTER_FLAG_INCONTACT: u32 = 0x0000_0004;
    !is_up_or_leave && (pointer_flags & POINTER_FLAG_INCONTACT) != 0
}

/// Returns `true` when Windows Ink aborted or canceled the pointer (`POINTER_FLAG_CANCELED`).
#[must_use]
pub const fn win_ink_pointer_canceled(pointer_flags: u32) -> bool {
    const POINTER_FLAG_CANCELED: u32 = 0x0000_8000;
    (pointer_flags & POINTER_FLAG_CANCELED) != 0
}

/// Returns `true` when `WM_POINTERLEAVE` should be ignored because the pen tip is still physically
/// in contact (e.g. crossing a window edge mid-stroke) and was not canceled.
#[must_use]
pub const fn win_ink_leave_preserves_contact(pointer_flags: u32) -> bool {
    !win_ink_pointer_canceled(pointer_flags) && win_ink_tip_in_contact(pointer_flags, false)
}

/// Returns `true` when Win32 `GetMessageExtraInfo()` carries the Windows Pen/Touch
/// signature (`0xFF515700`, masking the upper 24 bits).
#[must_use]
pub const fn is_win32_tablet_extra_info(extra_info: usize) -> bool {
    (extra_info & 0xFFFF_FF00) == 0xFF51_5700
}

/// Bit flag tagging a 32-bit Wintab `pkTime` millisecond timestamp stored in a `u64` atomic so it
/// can be compared directly against Win32 `GetMessageTime()` instead of drain-time QPC clocks.
pub const WINTAB_TS_PKTIME_TAG: u64 = 1u64 << 63;

/// Encodes a Wintab packet transition timestamp for lock-free correlation with `GetMessageTime()`.
///
/// Prefers real packet hardware `pk_time` when non-zero; falls back to `fallback_qpc_ms` only when
/// the driver does not populate `pkTime`.
#[must_use]
pub const fn encode_wintab_transition_ts(pk_time: u32, fallback_qpc_ms: u64) -> u64 {
    if pk_time != 0 {
        WINTAB_TS_PKTIME_TAG | (pk_time as u64)
    } else {
        fallback_qpc_ms & !WINTAB_TS_PKTIME_TAG
    }
}

/// Returns `true` when an untagged Win32 mouse-down correlates in input time (`<= 50 ms`) and
/// virtual-screen coordinates (`<= 6 px`) with a fresh Wintab button/tip transition.
#[must_use]
pub const fn wintab_mouse_matches_transition(
    click_screen_px: (i32, i32),
    pen_screen_px: (i32, i32),
    transition_ts: u64,
    msg_time_ms: u32,
    now_qpc_ms: u64,
) -> bool {
    if transition_ts == 0
        || (click_screen_px.0 - pen_screen_px.0).abs() > 6
        || (click_screen_px.1 - pen_screen_px.1).abs() > 6
    {
        return false;
    }
    if (transition_ts & WINTAB_TS_PKTIME_TAG) != 0 {
        let pk_time = (transition_ts & 0xFFFF_FFFF) as u32;
        let delta = msg_time_ms.wrapping_sub(pk_time) as i32;
        delta >= 0 && delta <= 50
    } else {
        now_qpc_ms.saturating_sub(transition_ts) <= 50
    }
}

/// Maps Windows Ink `pointer_flags` and `pen_flags` into Saier's `(buttons, eraser)` pair.
///
/// `PEN_FLAG_ERASER` (`0x04`) maps to barrel button `2` (`1 << 2`) to match SDL3's Windows Ink
/// button numbering for configurable pen side-switch bindings, whereas only physical pen inversion
/// (`PEN_FLAG_INVERTED`, `0x02`) activates automatic tail-eraser tool switching.
#[must_use]
pub const fn map_win_ink_buttons_and_eraser(
    pointer_flags: u32,
    pen_flags: u32,
    is_up_or_leave: bool,
) -> (u32, bool) {
    const POINTER_FLAG_FIRSTBUTTON: u32 = 0x0000_0010;
    const POINTER_FLAG_SECONDBUTTON: u32 = 0x0000_0020;
    const POINTER_FLAG_THIRDBUTTON: u32 = 0x0000_0040;
    const PEN_FLAG_BARREL: u32 = 0x0000_0001;
    const PEN_FLAG_INVERTED: u32 = 0x0000_0002;
    const PEN_FLAG_ERASER: u32 = 0x0000_0004;

    let eraser = (pen_flags & PEN_FLAG_INVERTED) != 0;
    let mut buttons = 0u32;
    if (pointer_flags & POINTER_FLAG_FIRSTBUTTON) != 0 && !is_up_or_leave {
        buttons |= 1 << 0;
    }
    if (pen_flags & PEN_FLAG_BARREL) != 0 || (pointer_flags & POINTER_FLAG_SECONDBUTTON) != 0 {
        buttons |= 1 << 1;
    }
    if (!eraser && (pen_flags & PEN_FLAG_ERASER) != 0)
        || (pointer_flags & POINTER_FLAG_THIRDBUTTON) != 0
    {
        buttons |= 1 << 2;
    }
    (buttons, eraser)
}

/// Edge transition emitted by [`TabletButtonTracker`] when a stylus barrel side button changes state.
/// Logical button masks inside Wintab `pkButtons` resolved via `WTI_CURSORS`
/// (`CSR_BUTTONS`, `CSR_NPBUTTON`, `CSR_BUTTONMAP`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct WintabCursorButtonBits {
    pub tip_mask: u32,
    pub barrel1_mask: u32,
    pub barrel2_mask: u32,
}

impl Default for WintabCursorButtonBits {
    fn default() -> Self {
        Self {
            tip_mask: 1 << 0,
            barrel1_mask: 1 << 1,
            barrel2_mask: 1 << 2,
        }
    }
}

/// Resolves Wintab `pkButtons` masks for tip contact and two barrel buttons from `CSR_BUTTONS`,
/// `CSR_NPBUTTON`, and `CSR_BUTTONMAP`.
#[must_use]
pub fn resolve_wintab_cursor_button_bits(
    n_buttons: u8,
    np_button: Option<u8>,
    button_map: Option<&[u8]>,
) -> WintabCursorButtonBits {
    let count = usize::from(n_buttons).min(32);
    if count == 0 {
        return WintabCursorButtonBits::default();
    }

    let button_map = button_map
        .filter(|map| !(count > 1 && map[..count.min(map.len())].iter().all(|&entry| entry == 0)));

    let logical_mask = |phys: usize| -> u32 {
        let log_idx = button_map
            .and_then(|map| map.get(phys).copied())
            .unwrap_or(phys as u8);
        if log_idx < 32 {
            1u32 << log_idx
        } else {
            0
        }
    };

    let tip_phys = usize::from(np_button.unwrap_or(0));
    let tip_phys = if tip_phys < count { tip_phys } else { 0 };
    let tip_mask = logical_mask(tip_phys);

    let mut barrel1_mask = 0u32;
    let mut barrel2_mask = 0u32;
    for phys in 0..count {
        if phys == tip_phys {
            continue;
        }
        let mask = logical_mask(phys);
        if mask == 0 || (mask & tip_mask) != 0 {
            continue;
        }
        if barrel1_mask == 0 {
            barrel1_mask = mask;
        } else if barrel2_mask == 0 && (mask & barrel1_mask) == 0 {
            barrel2_mask = mask;
            break;
        }
    }

    WintabCursorButtonBits {
        tip_mask,
        barrel1_mask,
        barrel2_mask,
    }
}

/// Translates a driver-specific Wintab `pkButtons` bitmask into Saier's canonical button bitmask
/// (`bit 0` = tip contact, `bit 1` = lower barrel button, `bit 2` = upper barrel button).
#[must_use]
pub const fn remap_wintab_buttons(pk_buttons: u32, bits: WintabCursorButtonBits) -> u32 {
    let mut out = 0u32;
    if (pk_buttons & bits.tip_mask) != 0 {
        out |= 1 << 0;
    }
    if (pk_buttons & bits.barrel1_mask) != 0 {
        out |= 1 << 1;
    }
    if (pk_buttons & bits.barrel2_mask) != 0 {
        out |= 1 << 2;
    }
    out
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TabletButtonTransition {
    /// 1-based stylus barrel button index (`1` = lower barrel button, `2` = upper barrel button).
    pub button: u8,
    pub pressed: bool,
}

/// Tracks stylus button bitmasks across consecutive samples to synthesize clean press/release edges.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct TabletButtonTracker {
    prev_buttons: u32,
    suppressed_buttons: u32,
    reconcile_on_next_sample: bool,
}

impl TabletButtonTracker {
    /// Updates the tracked bitmask (`bit 1` = side button 1, `bit 2` = side button 2) and returns
    /// any barrel button transitions since the previous sample.
    pub fn update(&mut self, buttons: u32) -> Vec<TabletButtonTransition> {
        let barrel_mask = (1u32 << 1) | (1u32 << 2);
        if self.reconcile_on_next_sample {
            self.reconcile_on_next_sample = false;
            self.suppressed_buttons |= buttons & barrel_mask;
        }
        let mut out = Vec::new();
        for (bit_mask, btn_idx) in [(1u32 << 1, 1u8), (1u32 << 2, 2u8)] {
            let raw_now = (buttons & bit_mask) != 0;
            if (self.suppressed_buttons & bit_mask) != 0 {
                if !raw_now {
                    self.suppressed_buttons &= !bit_mask;
                }
                self.prev_buttons &= !bit_mask;
                continue;
            }
            let was = (self.prev_buttons & bit_mask) != 0;
            if was != raw_now {
                out.push(TabletButtonTransition {
                    button: btn_idx,
                    pressed: raw_now,
                });
            }
            if raw_now {
                self.prev_buttons |= bit_mask;
            } else {
                self.prev_buttons &= !bit_mask;
            }
        }
        self.prev_buttons &= barrel_mask;
        out
    }

    /// Suppresses ONLY barrel buttons currently known to be held in `prev_buttons` until physically
    /// released (safe for focus loss / deactivation without absorbing fresh presses after refocus).
    pub fn suppress_held_until_release(&mut self) {
        let barrel_mask = (1u32 << 1) | (1u32 << 2);
        self.suppressed_buttons |= self.prev_buttons & barrel_mask;
        self.prev_buttons = 0;
    }

    /// Suppresses held barrel buttons AND reconciles any held button on the first sample from a new
    /// driver backend (handling different canonical bit numbering between Wintab and Windows Ink)
    /// when a barrel button was actually held prior to the switch.
    pub fn suppress_held_on_driver_switch(&mut self) {
        let barrel_mask = (1u32 << 1) | (1u32 << 2);
        let had_held =
            (self.prev_buttons & barrel_mask) != 0 || (self.suppressed_buttons & barrel_mask) != 0;
        self.suppress_held_until_release();
        self.reconcile_on_next_sample = had_held;
    }

    pub fn reset(&mut self) {
        self.prev_buttons = 0;
        self.suppressed_buttons = 0;
        self.reconcile_on_next_sample = false;
    }
}

/// Deterministic rolling-window packet rate estimator (`Hz`) from monotonic millisecond timestamps.
#[derive(Clone, Debug, Default)]
pub struct SampleRateEstimator {
    timestamps_ms: std::collections::VecDeque<f64>,
}

impl SampleRateEstimator {
    const WINDOW_MS: f64 = 400.0;
    const MAX_SAMPLES: usize = 256;

    pub fn record(&mut self, timestamp_ms: f64) {
        if !timestamp_ms.is_finite() {
            return;
        }
        if let Some(&last) = self.timestamps_ms.back() {
            if timestamp_ms < last {
                self.timestamps_ms.clear();
            }
        }
        self.timestamps_ms.push_back(timestamp_ms);
        while self.timestamps_ms.len() > Self::MAX_SAMPLES {
            self.timestamps_ms.pop_front();
        }
        while self.timestamps_ms.len() > 2 {
            let Some(&first) = self.timestamps_ms.front() else {
                break;
            };
            if timestamp_ms - first > Self::WINDOW_MS {
                self.timestamps_ms.pop_front();
            } else {
                break;
            }
        }
    }

    #[must_use]
    pub fn hz(&self) -> f32 {
        if self.timestamps_ms.len() < 2 {
            return 0.0;
        }
        let Some(&first) = self.timestamps_ms.front() else {
            return 0.0;
        };
        let Some(&last) = self.timestamps_ms.back() else {
            return 0.0;
        };
        let dt_ms = last - first;
        if dt_ms <= 1.0 {
            return 0.0;
        }
        let intervals = (self.timestamps_ms.len() - 1) as f64;
        ((intervals * 1000.0) / dt_ms) as f32
    }

    pub fn clear(&mut self) {
        self.timestamps_ms.clear();
    }
}

/// Queried capability summary for a single physical Wintab device (`WTI_DEVICES + i`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WintabDeviceCaps {
    pub device_name: String,
    pub min_pressure: i32,
    pub max_pressure: i32,
    pub azimuth_max: i32,
    pub azimuth_units: u32,
    pub azimuth_resolution: u32,
    pub altitude_max: i32,
    pub altitude_units: u32,
    pub altitude_resolution: u32,
    pub twist_max: i32,
    pub twist_units: u32,
    pub twist_resolution: u32,
    pub pkt_rate_hz: u32,
    pub supports_orient: bool,
    pub first_cursor: u32,
    pub num_cursors: u32,
}

/// Resolves Wintab capabilities for a packet's `pk_cursor` ID against known physical devices.
#[must_use]
pub fn resolve_wintab_caps_for_cursor<'a>(
    pk_cursor: u32,
    devices: &'a [WintabDeviceCaps],
    fallback: &'a WintabDeviceCaps,
) -> &'a WintabDeviceCaps {
    devices
        .iter()
        .find(|dev| {
            dev.num_cursors > 0
                && pk_cursor >= dev.first_cursor
                && pk_cursor < dev.first_cursor.saturating_add(dev.num_cursors)
        })
        .unwrap_or(fallback)
}

/// Resolves Wintab device capabilities for `WTI_DEFSYSCTX.lc_device`, handling virtual merged
/// default contexts (`lc_device == u32::MAX`) by picking the highest-resolution contributing device.
#[must_use]
pub fn select_wintab_device_caps(
    lc_device: u32,
    devices: &[WintabDeviceCaps],
) -> Option<WintabDeviceCaps> {
    if devices.is_empty() {
        return None;
    }
    if lc_device != u32::MAX {
        if let Some(exact) = devices.get(lc_device as usize) {
            return Some(exact.clone());
        }
    }

    let mut best = devices
        .iter()
        .enumerate()
        .max_by_key(|(idx, caps)| {
            let span = (i64::from(caps.max_pressure) - i64::from(caps.min_pressure)).max(0);
            (span, caps.supports_orient, core::cmp::Reverse(*idx))
        })?
        .1
        .clone();

    if !(best.supports_orient && best.azimuth_max > 0 && best.altitude_max > 0) {
        if let Some(orient_dev) = devices
            .iter()
            .find(|c| c.supports_orient && c.azimuth_max > 0 && c.altitude_max > 0)
        {
            best.supports_orient = true;
            best.azimuth_max = orient_dev.azimuth_max;
            best.azimuth_units = orient_dev.azimuth_units;
            best.azimuth_resolution = orient_dev.azimuth_resolution;
            best.altitude_max = orient_dev.altitude_max;
            best.altitude_units = orient_dev.altitude_units;
            best.altitude_resolution = orient_dev.altitude_resolution;
            if best.twist_max <= 0 {
                best.twist_max = orient_dev.twist_max;
                best.twist_units = orient_dev.twist_units;
                best.twist_resolution = orient_dev.twist_resolution;
            }
        }
    }
    Some(best)
}

/// Returns `true` when `pkt_serial` has reached or passed `target_serial` (32-bit wrap-safe).
#[must_use]
pub const fn wintab_serial_reached(pkt_serial: u32, target_serial: u32) -> bool {
    (pkt_serial.wrapping_sub(target_serial) as i32) >= 0
}

/// Returns `true` when a Wintab `pkTime` (32-bit Win32 millisecond clock) occurred at or
/// before the current Win32 mouse message timestamp (`GetMessageTime()`), handling 32-bit wraparound.
#[must_use]
pub const fn wintab_packet_not_after_msg(pk_time: u32, msg_time: u32) -> bool {
    pk_time != 0 && (pk_time.wrapping_sub(msg_time) as i32) <= 0
}

/// Tracks whether pen tip contact remained down after a canvas barrel-button gesture
/// (`PanCanvas` / `BrushResize` / `Eyedropper` / `Undo`). Returns `(next_anchor, suppress_contact)`:
/// - When `!in_contact`, clears the anchor and does not suppress (`(None, false)`).
/// - When `in_contact` and an anchor exists, suppresses starting a new stroke until the pen
///   actually moves at least `1.5` logical pixels away from the anchor (`(Some(anchor), true)`),
///   preventing a stationary barrel release + tip-up from leaving a stray paint dot.
#[must_use]
pub fn resolve_post_barrel_contact(
    interrupted_pos: Option<[f32; 2]>,
    x: f32,
    y: f32,
    in_contact: bool,
    allow_resume_draw: bool,
) -> (Option<[f32; 2]>, bool) {
    const RESUME_MOVE_THRESHOLD_PX: f32 = 1.5;
    if !in_contact {
        return (None, false);
    }
    match interrupted_pos {
        Some([ax, ay])
            if !allow_resume_draw || (x - ax).hypot(y - ay) < RESUME_MOVE_THRESHOLD_PX =>
        {
            (Some([ax, ay]), true)
        }
        _ => (None, false),
    }
}

/// Pairs unpredicted `ptHimetricLocationRaw` with unpredicted `ptPixelLocationRaw` from Win32
/// `POINTER_INFO` so Windows' motion prediction on `ptPixelLocation` cannot trigger false >4 px
/// fallback kinks during fast strokes (falling back to predicted coords only when raw fields are
/// unpopulated).
#[must_use]
pub const fn select_win_ink_raw_coords(
    himetric_raw: (i32, i32),
    himetric_pred: (i32, i32),
    pixel_raw: (i32, i32),
    pixel_pred: (i32, i32),
) -> ((i32, i32), (i32, i32)) {
    let has_raw_px = pixel_raw.0 != 0
        || pixel_raw.1 != 0
        || (pixel_pred.0.abs() <= 16 && pixel_pred.1.abs() <= 16);
    let px = if has_raw_px { pixel_raw } else { pixel_pred };
    let has_raw_hm = himetric_raw.0 != 0 || himetric_raw.1 != 0;
    let hm = if has_raw_hm {
        himetric_raw
    } else {
        himetric_pred
    };
    (hm, px)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum WintabSysRefreshAction {
    /// Keep the live context mapping (`live_sys` is fresh or intentional monitor/area unchanged).
    KeepLive,
    /// Reopen the Wintab context because the driver's default context updated its system rect.
    Reopen,
}

/// Tracks whether held pen contact must be suppressed after a driver switch, overflow, or focus loss
/// until physical lift (`!in_contact`) or a verified fresh contact edge.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum TipSuppressionMode {
    #[default]
    None,
    /// Suppresses continuing held contact until physical lift OR a verified fresh contact edge.
    UntilReleaseOrFreshContact,
}

/// Pure helper gating pen tip contact after a backend driver switch (`Wintab <-> Windows Ink`),
/// queue overflow, or focus loss so holding the tip down continuously cannot synthesize a spurious
/// fresh stroke until lifted, while a verified fresh contact edge is accepted.
///
/// Returns `(next_mode, suppress_this_sample)`.
#[must_use]
pub const fn step_driver_switch_tip_suppression(
    mode: TipSuppressionMode,
    in_contact: bool,
    fresh_contact_start: bool,
) -> (TipSuppressionMode, bool) {
    match mode {
        TipSuppressionMode::None => (TipSuppressionMode::None, false),
        TipSuppressionMode::UntilReleaseOrFreshContact => {
            if in_contact && !fresh_contact_start {
                (TipSuppressionMode::UntilReleaseOrFreshContact, true)
            } else {
                (TipSuppressionMode::None, false)
            }
        }
    }
}

/// Normalizes a raw Wintab `lcSys*` rectangle `(org_x, org_y, ext_x, ext_y)` against
/// `virtual_screen` using [`WintabCoordMapping`] rules, ignoring driver `lcSysExtY` sign differences.
#[must_use]
pub const fn normalize_wintab_sys_rect(
    sys: Option<(i32, i32, i32, i32)>,
    virtual_screen: (i32, i32, i32, i32),
) -> Option<(i32, i32, i32, i32)> {
    let Some((ox, oy, ex, ey)) = sys else {
        return None;
    };
    if ex == 0 || ey == 0 {
        return None;
    }
    let m = WintabCoordMapping::from_context_and_virtual_screen(
        0,
        0,
        1,
        -1,
        ox,
        oy,
        ex,
        ey,
        virtual_screen.0,
        virtual_screen.1,
        virtual_screen.2,
        virtual_screen.3,
    );
    Some((m.sys_org_x, m.sys_org_y, m.sys_ext_x, m.sys_ext_y))
}

/// Decides how an open Wintab context should refresh its `lcSys*` bounds after a display, DPI,
/// or topology change, preserving explicit pen-display / single-monitor mappings whenever `live`
/// agrees with the driver's default context.
#[must_use]
pub const fn resolve_wintab_sys_refresh(
    new_virtual_screen: (i32, i32, i32, i32),
    live_sys: Option<(i32, i32, i32, i32)>,
    default_sys: Option<(i32, i32, i32, i32)>,
) -> WintabSysRefreshAction {
    let live_norm = normalize_wintab_sys_rect(live_sys, new_virtual_screen);
    let default_norm = normalize_wintab_sys_rect(default_sys, new_virtual_screen);
    if let (Some(live), Some(def)) = (live_norm, default_norm) {
        if live.0 != def.0 || live.1 != def.1 || live.2 != def.2 || live.3 != def.3 {
            return WintabSysRefreshAction::Reopen;
        }
    }

    WintabSysRefreshAction::KeepLive
}

/// Deferral window (ms) for ambiguous untagged `WM_LBUTTONDOWN` events while Wintab is active so
/// late-arriving Wintab tip-contact packets cancel emulated mouse marks before they begin a stroke.
pub const WINTAB_AMBIGUOUS_MOUSE_DOWN_DEFER_MS: u64 = 25;

/// Logical pixel drag threshold beyond which a deferred mouse press commits immediately as a real mouse drag.
pub const WINTAB_AMBIGUOUS_MOUSE_DOWN_MOVE_PX: f32 = 4.0;

/// Maximum motion samples buffered inside [`PendingWintabMouseDown`] before a deferred stroke commits.
pub const WINTAB_DEFERRED_MOUSE_MAX_MOVES: usize = 64;

/// Identifies which mouse button (`Left` / `Right` / `Middle`) is buffered during ambiguous Wintab classification.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum WintabMouseButton {
    Left,
    Right,
    Middle,
}

impl WintabMouseButton {
    /// Zero-based slot index (`0..3`) for fixed `[Option<PendingWintabMouseDown>; 3]` storage.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Left => 0,
            Self::Right => 1,
            Self::Middle => 2,
        }
    }
}

/// Returns `true` when upgrading a merged `u32::MAX` Wintab context to per-device contexts
/// preserves full coverage of all attached tablets without losing orientation support.
#[must_use]
pub const fn should_upgrade_merged_wintab_to_per_device(
    expected_dev_count: usize,
    opened_per_dev: usize,
    merged_has_orient: bool,
    any_per_dev_has_orient: bool,
) -> bool {
    expected_dev_count > 0
        && opened_per_dev == expected_dev_count
        && (!merged_has_orient || any_per_dev_has_orient)
        && (expected_dev_count > 1 || (!merged_has_orient && any_per_dev_has_orient))
}

/// Returns `true` when upgrading a Basic merged `u32::MAX` Wintab context to per-device
/// contexts preserves full coverage of all attached tablets and gains orientation support.
#[must_use]
pub const fn should_replace_merged_wintab_ctx(
    expected_dev_count: usize,
    opened_per_dev: usize,
    any_has_orientation: bool,
) -> bool {
    expected_dev_count > 0 && opened_per_dev == expected_dev_count && any_has_orientation
}

/// Returns `true` when a merged multi-tablet Wintab context (`WTI_DEFSYSCTX`, `u32::MAX`)
/// should ignore a `WT_PROXIMITY` exit while another tablet's pen is actively contacting the canvas.
#[must_use]
pub const fn should_ignore_merged_wintab_proximity_exit(
    is_merged_multi_tablet: bool,
    cursor_in_contact: bool,
) -> bool {
    is_merged_multi_tablet && cursor_in_contact
}

/// Grace period (ms) before a deferred merged-context `WT_PROXIMITY` exit retires active contact
/// ownership when the tracked pen stops producing packets (e.g. lost tracking without tip-up).
pub const WINTAB_MERGED_PROXIMITY_EXIT_GRACE_MS: u64 = 120;

/// Returns `true` when a merged multi-tablet Wintab context saw a proximity exit at least
/// [`WINTAB_MERGED_PROXIMITY_EXIT_GRACE_MS`] ago and the active owner has emitted no newer
/// samples since, indicating tracking was lost and ownership should be retired.
#[must_use]
pub const fn is_merged_wintab_contact_stale(
    exit_pending_ms: u64,
    last_owner_sample_ms: u64,
    now_ms: u64,
) -> bool {
    exit_pending_ms != 0
        && now_ms.saturating_sub(exit_pending_ms) >= WINTAB_MERGED_PROXIMITY_EXIT_GRACE_MS
        && now_ms.saturating_sub(last_owner_sample_ms) >= WINTAB_MERGED_PROXIMITY_EXIT_GRACE_MS
}

/// Spatial tolerance (logical px) for matching a native Wintab sample against a deferred mouse press.
pub const WINTAB_PENDING_MOUSE_MATCH_RADIUS_PX: f32 = 12.0;

/// Temporal window (ms) for matching a native Wintab sample against a deferred mouse press.
pub const WINTAB_PENDING_MOUSE_MATCH_WINDOW_MS: u64 = 50;

/// Returns `true` when a native Wintab tip/barrel transition matches the timing and screen-logical
/// coordinates of an ambiguous deferred mouse press so real clicks elsewhere are not discarded.
#[must_use]
pub fn wintab_sample_matches_pending_mouse(
    pending: &PendingWintabMouseDown,
    sample_x: f32,
    sample_y: f32,
    now_ms: u64,
) -> bool {
    if now_ms.saturating_sub(pending.down_at_ms) > WINTAB_PENDING_MOUSE_MATCH_WINDOW_MS {
        return false;
    }
    let near_down =
        (sample_x - pending.x).hypot(sample_y - pending.y) <= WINTAB_PENDING_MOUSE_MATCH_RADIUS_PX;
    let near_last_move = pending.buffered_moves.last().is_some_and(|&(mx, my, _)| {
        (sample_x - mx).hypot(sample_y - my) <= WINTAB_PENDING_MOUSE_MATCH_RADIUS_PX
    });
    near_down || near_last_move
}

/// Returns `true` when an untagged right/middle mouse press at `(mouse_x, mouse_y, now_ms)` matches
/// a native Wintab barrel press edge delivered slightly earlier (within the same 50 ms / 12 px
/// correlation window used for the reverse delivery order).
#[must_use]
pub fn mouse_press_matches_recent_wintab_barrel(
    last_barrel_press: Option<(f32, f32, u64)>,
    mouse_x: f32,
    mouse_y: f32,
    now_ms: u64,
) -> bool {
    last_barrel_press.is_some_and(|(bx, by, bms)| {
        now_ms.saturating_sub(bms) <= WINTAB_PENDING_MOUSE_MATCH_WINDOW_MS
            && (mouse_x - bx).hypot(mouse_y - by) <= WINTAB_PENDING_MOUSE_MATCH_RADIUS_PX
    })
}

/// Keyboard modifier snapshot captured at the exact moment a Wintab-ambiguous mouse press arrived.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct DeferredMouseModifiers {
    pub alt: bool,
    pub shift: bool,
    pub ctrl: bool,
    pub gui: bool,
    pub space: bool,
}

/// Keyboard modifier release recorded at a specific point in `PendingWintabMouseDown::buffered_moves`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct DeferredMouseKeyUp {
    /// Number of `buffered_moves` samples recorded before this key-up occurred.
    pub before_move_index: usize,
    pub released_space: bool,
    pub modifiers: DeferredMouseModifiers,
}

/// Buffered mouse-down awaiting confirmation that no corresponding Wintab tip/barrel packet arrives.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingWintabMouseDown {
    pub button: WintabMouseButton,
    pub x: f32,
    pub y: f32,
    pub ts_ms: f64,
    pub down_at_ms: u64,
    pub canvas_eligible: bool,
    pub modifiers: DeferredMouseModifiers,
    pub buffered_moves: Vec<(f32, f32, f64)>,
    pub buffered_key_ups: Vec<DeferredMouseKeyUp>,
    pub pending_release: Option<(f32, f32, DeferredMouseModifiers)>,
}

impl PendingWintabMouseDown {
    /// Creates a newly deferred mouse press with an empty motion buffer.
    #[must_use]
    pub fn new(
        button: WintabMouseButton,
        x: f32,
        y: f32,
        ts_ms: f64,
        down_at_ms: u64,
        canvas_eligible: bool,
    ) -> Self {
        Self {
            button,
            x,
            y,
            ts_ms,
            down_at_ms,
            canvas_eligible,
            modifiers: DeferredMouseModifiers::default(),
            buffered_moves: Vec::new(),
            buffered_key_ups: Vec::new(),
            pending_release: None,
        }
    }

    /// Attaches the keyboard modifier snapshot captured when the physical mouse press arrived.
    #[must_use]
    pub const fn with_modifiers(mut self, modifiers: DeferredMouseModifiers) -> Self {
        self.modifiers = modifiers;
        self
    }

    /// Records a modifier release boundary so replayed motion honors released Shift/Alt/Space keys.
    pub fn record_key_up(&mut self, released_space: bool, modifiers: DeferredMouseModifiers) {
        if self.pending_release.is_some() {
            return;
        }
        let before_move_index = self.buffered_moves.len();
        if self.buffered_key_ups.len() < WINTAB_DEFERRED_MOUSE_MAX_MOVES {
            self.buffered_key_ups.push(DeferredMouseKeyUp {
                before_move_index,
                released_space,
                modifiers,
            });
        } else if let Some(last) = self.buffered_key_ups.last_mut() {
            last.released_space |= released_space;
            last.modifiers = modifiers;
        }
    }

    /// Buffers a physical mouse release that arrived before the deferral window elapsed so quick
    /// clicks still await Wintab tip/barrel cancellation before committing to the canvas/UI.
    pub fn record_release(&mut self, x: f32, y: f32, modifiers: DeferredMouseModifiers) {
        self.pending_release = Some((x, y, modifiers));
    }

    /// Buffers a sub-threshold motion sample so short strokes keep their geometry if committed.
    pub fn push_motion(&mut self, x: f32, y: f32, ts_ms: f64) {
        if self.pending_release.is_some() {
            return;
        }
        if self.buffered_moves.len() < WINTAB_DEFERRED_MOUSE_MAX_MOVES {
            self.buffered_moves.push((x, y, ts_ms));
        } else {
            if self
                .buffered_key_ups
                .last()
                .is_some_and(|ku| ku.before_move_index == self.buffered_moves.len())
            {
                return;
            }
            if let Some(last) = self.buffered_moves.last_mut() {
                *last = (x, y, ts_ms);
            }
        }
    }

    /// Returns remaining milliseconds until this deferred mouse-down commits to canvas.
    #[must_use]
    pub const fn remaining_wait_ms(&self, now_ms: u64) -> u64 {
        self.down_at_ms
            .saturating_add(WINTAB_AMBIGUOUS_MOUSE_DOWN_DEFER_MS)
            .saturating_sub(now_ms)
    }

    /// Returns `true` once the deferral window has elapsed without a Wintab tip packet cancelling it.
    #[must_use]
    pub const fn is_expired(&self, now_ms: u64) -> bool {
        self.remaining_wait_ms(now_ms) == 0
    }

    /// Returns `true` when the deferral timeout elapsed or a non-canvas UI drag moved far enough
    /// (`>= 4 px`).
    ///
    /// Canvas-eligible presses and presses with a buffered quick release hold off until timeout so
    /// delayed Wintab tip packets (even after hover jitter) can still cancel synthetic mouse events.
    #[must_use]
    pub fn should_flush_on_motion(&self, x: f32, y: f32, now_ms: u64) -> bool {
        if self.canvas_eligible || self.pending_release.is_some() {
            return self.is_expired(now_ms);
        }
        self.is_expired(now_ms)
            || (x - self.x).hypot(y - self.y) >= WINTAB_AMBIGUOUS_MOUSE_DOWN_MOVE_PX
    }
}
