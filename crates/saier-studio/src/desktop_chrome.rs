use saier_studio::theme::ThemeSpec;

/// Converts an `[r, g, b, a]` color into a Win32 `COLORREF` (`0x00BBGGRR`).
#[must_use]
pub const fn rgb_to_win32_colorref(rgba: [u8; 4]) -> u32 {
    (rgba[0] as u32) | ((rgba[1] as u32) << 8) | ((rgba[2] as u32) << 16)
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

/// Synchronizes native OS window chrome (titlebar dark mode, rounded corners, caption & border colors)
/// with the active studio [`ThemeSpec`]. Called only when the active theme changes.
pub fn sync_native_window_chrome(window: &sdl3::video::Window, spec: &ThemeSpec) {
    #[cfg(target_os = "windows")]
    windows_impl::apply(window, spec);
    #[cfg(not(target_os = "windows"))]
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

            let border_rgba = if spec.is_dark {
                [
                    spec.panel_bg[0].saturating_add(18),
                    spec.panel_bg[1].saturating_add(18),
                    spec.panel_bg[2].saturating_add(20),
                    255,
                ]
            } else {
                [
                    spec.panel_bg[0].saturating_sub(26),
                    spec.panel_bg[1].saturating_sub(24),
                    spec.panel_bg[2].saturating_sub(20),
                    255,
                ]
            };
            let border_col = rgb_to_win32_colorref(border_rgba);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                (&raw const border_col).cast(),
                size_of::<u32>() as u32,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::rgb_to_win32_colorref;

    #[test]
    fn win32_colorref_packs_bgr_bytes_correctly() {
        assert_eq!(rgb_to_win32_colorref([0x21, 0x23, 0x28, 255]), 0x0028_2321);
        assert_eq!(rgb_to_win32_colorref([0xee, 0xf0, 0xf4, 255]), 0x00f4_f0ee);
    }
}
