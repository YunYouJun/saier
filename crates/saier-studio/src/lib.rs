//! Saier Studio core controller, theme skins, configurable keymaps, and plugin host.

/// Primary Chinese display name for the native desktop app.
pub const APP_NAME_ZH: &str = "云绘";
/// Canonical English / open-source brand name.
pub const APP_NAME_EN: &str = "Saier";
/// Active user-facing display name shown in OS metadata, window title, and top bar.
pub const APP_DISPLAY_NAME: &str = APP_NAME_ZH;
/// Reverse-DNS application identifier for OS app metadata.
pub const APP_IDENTIFIER: &str = "fun.yunle.saier";

pub mod ai_cleanup;
pub mod blender_runtime;
pub mod bridge;
pub mod components;
pub mod controller;
pub use controller::CloudSnapshotExport;
pub mod cursor;
pub mod diagnostics;
pub mod display_metrics;
pub mod filters;
pub mod frame_pacing;
pub mod i18n;
pub mod keymap;
pub mod native_dialog;
pub mod os_clipboard;
pub mod perspective;
pub mod platform_ux;
pub mod plugin;
pub mod pointer_filter;
pub mod prefs;
pub mod rulers;
pub use rulers::RulerHandleKind;
pub mod scratchpad;
pub mod single_instance;
pub mod stylus_backend;
pub mod sync_library;
pub mod text_edit;
pub mod text_render;
pub mod theme;
pub mod updater;

/// Removes stale temporary staged project directories left behind by crashed processes.
pub fn cleanup_stale_cloud_staging(max_age: std::time::Duration) -> usize {
    saier_storage::StagedProjectDir::cleanup_stale_in_temp(max_age)
}

/// Returns the active Saier Studio version string, preferring `SAIER_STUDIO_VERSION` at build time.
#[must_use]
pub const fn app_version() -> &'static str {
    match option_env!("SAIER_STUDIO_VERSION") {
        Some(v) if !v.is_empty() => v,
        _ => env!("CARGO_PKG_VERSION"),
    }
}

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

const KNOWN_SUBCOMMANDS: [&str; 5] = [
    "self-check",
    "mcp-stdio",
    "bridge-serve",
    "desktop",
    "export-icon",
];

fn is_supported_initial_open_file(arg: &str) -> bool {
    let p = std::path::Path::new(arg);
    if p.is_file() {
        return true;
    }
    p.extension().and_then(|s| s.to_str()).is_some_and(|ext| {
        matches!(
            ext.to_ascii_lowercase().as_str(),
            "saier"
                | "sai2"
                | "saierbrush"
                | "saierbrushes"
                | "abr"
                | "ini"
                | "png"
                | "jpg"
                | "jpeg"
                | "webp"
                | "bmp"
                | "psd"
        )
    })
}

/// Resolves the `saier-studio` execution mode from CLI arguments and bundle/OS context.
#[must_use]
pub fn resolve_launch_mode(
    args: &[String],
    default_to_desktop: bool,
    desktop_enabled: bool,
) -> String {
    if let Some(arg) = args.iter().find(|a| !a.starts_with("-psn_")) {
        if desktop_enabled
            && !KNOWN_SUBCOMMANDS.contains(&arg.as_str())
            && is_supported_initial_open_file(arg)
        {
            return "desktop".to_owned();
        }
        return arg.clone();
    }
    if default_to_desktop && desktop_enabled {
        "desktop".to_owned()
    } else {
        "self-check".to_owned()
    }
}

/// Extracts an initial project/image file path passed via OS file association or CLI args.
#[must_use]
pub fn extract_initial_open_file(args: &[String]) -> Option<std::path::PathBuf> {
    let arg = args.iter().find(|a| !a.starts_with("-psn_"))?;
    if KNOWN_SUBCOMMANDS.contains(&arg.as_str()) || !is_supported_initial_open_file(arg) {
        return None;
    }
    Some(std::path::PathBuf::from(arg))
}

/// Decodes raw PNG bytes into straight RGBA8 `(width, height, pixels)`.
#[must_use]
pub fn decode_png_rgba_bytes(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let buf_size = reader.output_buffer_size()?;
    let mut buf = vec![0u8; buf_size];
    let info = reader.next_frame(&mut buf).ok()?;
    let raw = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => raw
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|px| [px[0], px[1], px[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => raw
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|px| [px[0], px[0], px[0], px[1]])
            .collect(),
        png::ColorType::Grayscale => raw.iter().flat_map(|&v| [v, v, v, 255]).collect(),
        _ => return None,
    };
    Some((info.width, info.height, rgba))
}

/// Loads a PNG icon from `path` and resizes it with bilinear center-crop to `target_size x target_size`.
pub fn decode_custom_icon_png(
    path: &std::path::Path,
    target_size: u32,
) -> Result<(u32, u32, Vec<u8>), String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let (src_w, src_h, src) =
        decode_png_rgba_bytes(&bytes).ok_or_else(|| "invalid PNG image".to_owned())?;
    if src_w == 0 || src_h == 0 {
        return Err("empty PNG image".to_owned());
    }
    let out_size = target_size.clamp(16, 128);
    if src_w == out_size && src_h == out_size {
        return Ok((out_size, out_size, src));
    }

    let side = src_w.min(src_h) as f32;
    let crop_x0 = ((src_w as f32) - side) * 0.5;
    let crop_y0 = ((src_h as f32) - side) * 0.5;
    let mut out = vec![0u8; (out_size as usize) * (out_size as usize) * 4];
    for dy in 0..out_size {
        let v = (dy as f32 + 0.5) / (out_size as f32);
        let fy = (crop_y0 + v * side - 0.5).clamp(0.0, (src_h - 1) as f32);
        let y0 = fy.floor() as u32;
        let y1 = (y0 + 1).min(src_h - 1);
        let ty = fy - y0 as f32;
        for dx in 0..out_size {
            let u = (dx as f32 + 0.5) / (out_size as f32);
            let fx = (crop_x0 + u * side - 0.5).clamp(0.0, (src_w - 1) as f32);
            let x0 = fx.floor() as u32;
            let x1 = (x0 + 1).min(src_w - 1);
            let tx = fx - x0 as f32;

            let px = |x: u32, y: u32| -> [f32; 4] {
                let i = ((y * src_w + x) as usize) * 4;
                [
                    f32::from(src[i]),
                    f32::from(src[i + 1]),
                    f32::from(src[i + 2]),
                    f32::from(src[i + 3]),
                ]
            };
            let p00 = px(x0, y0);
            let p10 = px(x1, y0);
            let p01 = px(x0, y1);
            let p11 = px(x1, y1);
            let dst_idx = ((dy * out_size + dx) as usize) * 4;
            for c in 0..4 {
                let top = p00[c] + (p10[c] - p00[c]) * tx;
                let bot = p01[c] + (p11[c] - p01[c]) * tx;
                out[dst_idx + c] = (top + (bot - top) * ty).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Ok((out_size, out_size, out))
}

/// Parsed CLI configuration for `saier-studio mcp-stdio`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpStdioOptions {
    pub width: u32,
    pub height: u32,
    pub timelapse_enabled: bool,
    pub timelapse_max_dim: u32,
    pub trajectory_enabled: bool,
    pub hover_trajectory_enabled: bool,
    pub project_path: Option<std::path::PathBuf>,
    pub autosave: bool,
}

impl Default for McpStdioOptions {
    fn default() -> Self {
        Self {
            width: 2048,
            height: 2048,
            timelapse_enabled: true,
            timelapse_max_dim: 1024,
            trajectory_enabled: true,
            hover_trajectory_enabled: true,
            project_path: None,
            autosave: false,
        }
    }
}

impl McpStdioOptions {
    /// Parses CLI flags passed to `saier-studio mcp-stdio`.
    pub fn parse(raw_args: &[String]) -> Result<Self, String> {
        const USAGE: &str = "Usage: saier-studio mcp-stdio [--width <px>] [--height <px>] [--timelapse-max-dim <px>] [--no-timelapse] [--no-trajectory] [--no-hover] [--project <path.saier>] [--autosave]";

        let filtered: Vec<&str> = raw_args
            .iter()
            .map(String::as_str)
            .filter(|a| !a.starts_with("-psn_"))
            .collect();
        let flags = if filtered.first() == Some(&"mcp-stdio") {
            &filtered[1..]
        } else {
            &filtered[..]
        };

        let mut opts = Self::default();
        let mut i = 0;
        while i < flags.len() {
            match flags[i] {
                "--width" => {
                    let val = flags
                        .get(i + 1)
                        .ok_or_else(|| format!("--width requires a value. {USAGE}"))?;
                    let w: u32 = val
                        .parse()
                        .map_err(|_| format!("Invalid --width '{val}'. {USAGE}"))?;
                    if !(16..=65536).contains(&w) {
                        return Err(format!("--width must be in 16..=65536, got {w}. {USAGE}"));
                    }
                    opts.width = w;
                    i += 2;
                }
                "--height" => {
                    let val = flags
                        .get(i + 1)
                        .ok_or_else(|| format!("--height requires a value. {USAGE}"))?;
                    let h: u32 = val
                        .parse()
                        .map_err(|_| format!("Invalid --height '{val}'. {USAGE}"))?;
                    if !(16..=65536).contains(&h) {
                        return Err(format!("--height must be in 16..=65536, got {h}. {USAGE}"));
                    }
                    opts.height = h;
                    i += 2;
                }
                "--timelapse-max-dim" => {
                    let val = flags
                        .get(i + 1)
                        .ok_or_else(|| format!("--timelapse-max-dim requires a value. {USAGE}"))?;
                    let d: u32 = val
                        .parse()
                        .map_err(|_| format!("Invalid --timelapse-max-dim '{val}'. {USAGE}"))?;
                    if d < 64 {
                        return Err(format!(
                            "--timelapse-max-dim must be >= 64, got {d}. {USAGE}"
                        ));
                    }
                    opts.timelapse_max_dim = d;
                    i += 2;
                }
                "--no-timelapse" => {
                    opts.timelapse_enabled = false;
                    i += 1;
                }
                "--no-trajectory" => {
                    opts.trajectory_enabled = false;
                    i += 1;
                }
                "--no-hover" => {
                    opts.hover_trajectory_enabled = false;
                    i += 1;
                }
                "--project" => {
                    let val = flags
                        .get(i + 1)
                        .ok_or_else(|| format!("--project requires a path. {USAGE}"))?;
                    if val.trim().is_empty() {
                        return Err(format!("--project path must not be empty. {USAGE}"));
                    }
                    opts.project_path = Some(std::path::PathBuf::from(val));
                    i += 2;
                }
                "--autosave" => {
                    opts.autosave = true;
                    i += 1;
                }
                other => {
                    return Err(format!("Unknown mcp-stdio flag '{other}'. {USAGE}"));
                }
            }
        }
        Ok(opts)
    }
}
