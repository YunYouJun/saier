use saier_studio::theme::ThemeSpec;

/// Converts an `[r, g, b, a]` color into a Win32 `COLORREF` (`0x00BBGGRR`).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[must_use]
pub const fn rgb_to_win32_colorref(rgba: [u8; 4]) -> u32 {
    (rgba[0] as u32) | ((rgba[1] as u32) << 8) | ((rgba[2] as u32) << 16)
}

/// Normalizes an `[r, g, b, a]` sRGB byte color into `[0.0, 1.0]` floating-point channels.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[must_use]
pub fn srgb_rgba_to_unit_f64(rgba: [u8; 4]) -> [f64; 4] {
    [
        f64::from(rgba[0]) / 255.0,
        f64::from(rgba[1]) / 255.0,
        f64::from(rgba[2]) / 255.0,
        f64::from(rgba[3]) / 255.0,
    ]
}

/// Detects the OS-preferred appearance theme (`Some(true)` = Light, `Some(false)` = Dark).
#[must_use]
pub fn detect_system_prefers_light() -> Option<bool> {
    let theme = unsafe { sdl3::sys::video::SDL_GetSystemTheme() };
    if theme == sdl3::sys::video::SDL_SystemTheme::LIGHT {
        Some(true)
    } else if theme == sdl3::sys::video::SDL_SystemTheme::DARK {
        Some(false)
    } else {
        None
    }
}

/// Synchronizes native OS window chrome (titlebar appearance, caption & border colors)
/// with the active studio [`ThemeSpec`]. Called only when the active theme changes.
pub fn sync_native_window_chrome(window: &sdl3::video::Window, spec: &ThemeSpec) {
    #[cfg(target_os = "windows")]
    windows_impl::apply(window, spec);
    #[cfg(target_os = "macos")]
    macos_impl::apply(window, spec);
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let _ = (window, spec);
}

#[cfg(target_os = "windows")]
mod windows_impl {
    use core::ffi::c_void;

    use wgpu::rwh::{HasWindowHandle, RawWindowHandle};

    use super::rgb_to_win32_colorref;
    use saier_studio::theme::ThemeSpec;

    const DWMWA_USE_IMMERSIVE_DARK_MODE_BEFORE_20H1: u32 = 19;
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWA_CAPTION_COLOR: u32 = 35;
    const DWMWA_TEXT_COLOR: u32 = 36;
    const DWMWCP_ROUND: i32 = 2;

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: *mut c_void,
            dw_attribute: u32,
            pv_attribute: *const c_void,
            cb_attribute: u32,
        ) -> i32;
    }

    pub fn apply(window: &sdl3::video::Window, spec: &ThemeSpec) {
        let Ok(handle) = window.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(win32) = handle.as_raw() else {
            return;
        };
        let hwnd = win32.hwnd.get() as *mut c_void;

        let dark_val: i32 = i32::from(spec.is_dark);
        unsafe {
            let hr = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const dark_val).cast(),
                size_of::<i32>() as u32,
            );
            if hr < 0 {
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE_BEFORE_20H1,
                    (&raw const dark_val).cast(),
                    size_of::<i32>() as u32,
                );
            }

            let corner = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const corner).cast(),
                size_of::<i32>() as u32,
            );

            let caption_col = rgb_to_win32_colorref(spec.toolbar_bg);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_CAPTION_COLOR,
                (&raw const caption_col).cast(),
                size_of::<u32>() as u32,
            );

            let text_col = rgb_to_win32_colorref(spec.text_primary);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_TEXT_COLOR,
                (&raw const text_col).cast(),
                size_of::<u32>() as u32,
            );

            let border_col = rgb_to_win32_colorref(spec.divider_color());
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                (&raw const border_col).cast(),
                size_of::<u32>() as u32,
            );
        }
    }
}

#[cfg(target_os = "macos")]
mod macos_impl {
    use core::ffi::{c_char, c_void};

    use wgpu::rwh::{HasWindowHandle, RawWindowHandle};

    use super::srgb_rgba_to_unit_f64;
    use saier_studio::theme::ThemeSpec;

    type ObjcId = *mut c_void;
    type ObjcSel = *const c_void;

    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> ObjcId;
        fn sel_registerName(name: *const c_char) -> ObjcSel;
        fn objc_msgSend();
        fn objc_autoreleasePoolPush() -> *mut c_void;
        fn objc_autoreleasePoolPop(pool: *mut c_void);
    }

    #[link(name = "AppKit", kind = "framework")]
    extern "C" {}

    pub fn apply(window: &sdl3::video::Window, spec: &ThemeSpec) {
        let Ok(handle) = window.window_handle() else {
            return;
        };
        let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
            return;
        };
        let ns_view = appkit.ns_view.as_ptr();
        if ns_view.is_null() {
            return;
        }

        unsafe {
            let pool = objc_autoreleasePoolPush();
            apply_in_pool(ns_view, spec);
            objc_autoreleasePoolPop(pool);
        }
    }

    unsafe fn apply_in_pool(ns_view: ObjcId, spec: &ThemeSpec) {
        let msg_send_ptr = objc_msgSend as *const c_void;
        let send_obj: unsafe extern "C" fn(ObjcId, ObjcSel) -> ObjcId =
            core::mem::transmute(msg_send_ptr);
        let send_ptr_arg: unsafe extern "C" fn(ObjcId, ObjcSel, *const c_char) -> ObjcId =
            core::mem::transmute(msg_send_ptr);
        let send_id_arg: unsafe extern "C" fn(ObjcId, ObjcSel, ObjcId) -> ObjcId =
            core::mem::transmute(msg_send_ptr);
        let send_void_id: unsafe extern "C" fn(ObjcId, ObjcSel, ObjcId) =
            core::mem::transmute(msg_send_ptr);
        let send_void_bool: unsafe extern "C" fn(ObjcId, ObjcSel, i8) =
            core::mem::transmute(msg_send_ptr);
        let send_srgb: unsafe extern "C" fn(ObjcId, ObjcSel, f64, f64, f64, f64) -> ObjcId =
            core::mem::transmute(msg_send_ptr);

        let ns_window = send_obj(ns_view, sel_registerName(c"window".as_ptr()));
        if ns_window.is_null() {
            return;
        }

        let ns_string_cls = objc_getClass(c"NSString".as_ptr());
        let ns_appearance_cls = objc_getClass(c"NSAppearance".as_ptr());
        if !ns_string_cls.is_null() && !ns_appearance_cls.is_null() {
            let appearance_cstr = if spec.is_dark {
                c"NSAppearanceNameDarkAqua"
            } else {
                c"NSAppearanceNameAqua"
            };
            let ns_name = send_ptr_arg(
                ns_string_cls,
                sel_registerName(c"stringWithUTF8String:".as_ptr()),
                appearance_cstr.as_ptr(),
            );
            if !ns_name.is_null() {
                let appearance = send_id_arg(
                    ns_appearance_cls,
                    sel_registerName(c"appearanceNamed:".as_ptr()),
                    ns_name,
                );
                if !appearance.is_null() {
                    send_void_id(
                        ns_window,
                        sel_registerName(c"setAppearance:".as_ptr()),
                        appearance,
                    );
                }
            }
        }

        let ns_color_cls = objc_getClass(c"NSColor".as_ptr());
        if !ns_color_cls.is_null() {
            let [r, g, b, _] = srgb_rgba_to_unit_f64(spec.toolbar_bg);
            let bg_color = send_srgb(
                ns_color_cls,
                sel_registerName(c"colorWithSRGBRed:green:blue:alpha:".as_ptr()),
                r,
                g,
                b,
                1.0,
            );
            if !bg_color.is_null() {
                send_void_bool(
                    ns_window,
                    sel_registerName(c"setTitlebarAppearsTransparent:".as_ptr()),
                    1,
                );
                send_void_id(
                    ns_window,
                    sel_registerName(c"setBackgroundColor:".as_ptr()),
                    bg_color,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{rgb_to_win32_colorref, srgb_rgba_to_unit_f64};

    #[test]
    fn win32_colorref_packs_bgr_bytes_correctly() {
        assert_eq!(rgb_to_win32_colorref([0x21, 0x23, 0x28, 255]), 0x0028_2321);
        assert_eq!(rgb_to_win32_colorref([0xee, 0xf0, 0xf4, 255]), 0x00f4_f0ee);
    }

    #[test]
    fn srgb_rgba_to_unit_f64_converts_endpoints_and_midtones() {
        let zero = srgb_rgba_to_unit_f64([0, 0, 0, 0]);
        assert_eq!(zero, [0.0, 0.0, 0.0, 0.0]);

        let white = srgb_rgba_to_unit_f64([255, 255, 255, 255]);
        assert_eq!(white, [1.0, 1.0, 1.0, 1.0]);

        let chrome = srgb_rgba_to_unit_f64([0xe8, 0xe9, 0xec, 255]);
        assert!((chrome[0] - (232.0 / 255.0)).abs() < 1e-12);
        assert!((chrome[1] - (233.0 / 255.0)).abs() < 1e-12);
        assert!((chrome[2] - (236.0 / 255.0)).abs() < 1e-12);
        assert!((chrome[3] - 1.0).abs() < 1e-12);
    }

    #[test]
    fn dwm_border_colorref_matches_theme_divider_color() {
        let light_div = saier_studio::theme::ThemeSpec::saier_light().divider_color();
        let expected_light =
            (light_div[0] as u32) | ((light_div[1] as u32) << 8) | ((light_div[2] as u32) << 16);
        assert_eq!(rgb_to_win32_colorref(light_div), expected_light);

        let dark_div = saier_studio::theme::ThemeSpec::saier_dark().divider_color();
        let expected_dark =
            (dark_div[0] as u32) | ((dark_div[1] as u32) << 8) | ((dark_div[2] as u32) << 16);
        assert_eq!(rgb_to_win32_colorref(dark_div), expected_dark);
    }
}
