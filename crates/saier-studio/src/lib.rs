//! Saier Studio core controller, theme skins, configurable keymaps, and plugin host.

/// Primary Chinese display name for the native desktop app.
pub const APP_NAME_ZH: &str = "云绘";
/// Canonical English / open-source brand name.
pub const APP_NAME_EN: &str = "Saier";
/// Active user-facing display name shown in OS metadata, window title, and top bar.
pub const APP_DISPLAY_NAME: &str = APP_NAME_ZH;
/// Reverse-DNS application identifier for OS app metadata.
pub const APP_IDENTIFIER: &str = "fun.yunle.saier";

pub mod bridge;
pub mod controller;
pub mod frame_pacing;
pub mod i18n;
pub mod keymap;
pub mod plugin;
pub mod theme;

/// Returns `true` when `exe_path` resides inside a macOS `.app/Contents/MacOS/<bin>` bundle.
#[must_use]
pub fn is_macos_app_bundle_exe(exe_path: &std::path::Path) -> bool {
    let Some(macos_dir) = exe_path.parent() else {
        return false;
    };
    if macos_dir.file_name().and_then(|s| s.to_str()) != Some("MacOS") {
        return false;
    }
    let Some(contents_dir) = macos_dir.parent() else {
        return false;
    };
    if contents_dir.file_name().and_then(|s| s.to_str()) != Some("Contents") {
        return false;
    }
    let Some(bundle_dir) = contents_dir.parent() else {
        return false;
    };
    bundle_dir
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
}

/// Resolves the `saier-studio` execution mode from CLI arguments and bundle context.
#[must_use]
pub fn resolve_launch_mode(
    args: &[String],
    in_macos_bundle: bool,
    desktop_enabled: bool,
) -> String {
    if let Some(arg) = args.iter().find(|a| !a.starts_with("-psn_")) {
        return arg.clone();
    }
    if in_macos_bundle && desktop_enabled {
        "desktop".to_owned()
    } else {
        "self-check".to_owned()
    }
}
