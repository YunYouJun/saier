use crate::prefs::StylusBackendPref;

/// Returns the stylus driver choices genuinely supported by the active platform backend.
///
/// Desktop builds currently rely on SDL3's native tablet/pen subsystem, which reads
/// `WM_POINTER` (Windows Ink) on Windows and native pen events on macOS/Linux without
/// directly loading `wintab32.dll`. Unsupported choices are hidden rather than exposed as no-ops.
#[must_use]
pub const fn supported_backends() -> &'static [StylusBackendPref] {
    #[cfg(target_os = "windows")]
    {
        &[StylusBackendPref::Auto, StylusBackendPref::WindowsInk]
    }
    #[cfg(not(target_os = "windows"))]
    {
        &[StylusBackendPref::Auto]
    }
}

/// Resolves the effective stylus driver backend for the current host OS.
#[must_use]
pub const fn resolve_effective_backend(pref: StylusBackendPref) -> StylusBackendPref {
    #[cfg(target_os = "windows")]
    {
        match pref {
            StylusBackendPref::Auto | StylusBackendPref::WindowsInk => {
                StylusBackendPref::WindowsInk
            }
            StylusBackendPref::Wintab => StylusBackendPref::WindowsInk,
        }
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
