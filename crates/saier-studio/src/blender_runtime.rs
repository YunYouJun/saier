use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::prefs::blender_install_dir;
use crate::updater::{
    configure_silent_command, download_url_to_path_with_timeout, is_safe_http_url, TargetPlatform,
};

const EMBEDDED_ADDON_FILES: &[(&str, &[u8])] = &[
    (
        "saier_studio_bridge/blender_manifest.toml",
        include_bytes!("../../../addons/blender-saier-bridge/blender_manifest.toml"),
    ),
    (
        "saier_studio_bridge/__init__.py",
        include_bytes!("../../../addons/blender-saier-bridge/__init__.py"),
    ),
    (
        "saier_studio_bridge/bridge_client.py",
        include_bytes!("../../../addons/blender-saier-bridge/bridge_client.py"),
    ),
    (
        "saier_studio_bridge/camera_sync.py",
        include_bytes!("../../../addons/blender-saier-bridge/camera_sync.py"),
    ),
    (
        "saier_studio_bridge/render_passes.py",
        include_bytes!("../../../addons/blender-saier-bridge/render_passes.py"),
    ),
];

/// Provenance of a detected Blender executable.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlenderInstallSource {
    Custom,
    Managed,
    System,
    Path,
}

impl BlenderInstallSource {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Custom => "custom",
            Self::Managed => "managed",
            Self::System => "system",
            Self::Path => "path",
        }
    }
}

/// Resolved Blender binary and parsed version metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlenderInstallation {
    pub executable: PathBuf,
    pub version: Option<String>,
    pub source: BlenderInstallSource,
}

/// Complete detection snapshot including whether `saier_studio_bridge` is installed in Blender.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlenderDetectionReport {
    pub installation: Option<BlenderInstallation>,
    pub extension_installed: bool,
}

fn is_detection_disabled_by_env() -> bool {
    let Ok(val) = std::env::var("SAIER_DISABLE_BLENDER_DETECT") else {
        return false;
    };
    let trimmed = val.trim();
    !trimmed.is_empty() && trimmed != "0" && !trimmed.eq_ignore_ascii_case("false")
}

/// Normalizes a user-supplied path: supports `.app` bundle roots on macOS or direct binary paths.
fn normalize_blender_candidate(path: &Path) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        if path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("app"))
        {
            let bin = path.join("Contents").join("MacOS").join("Blender");
            if bin.is_file() {
                return Some(bin);
            }
        }
    }
    if path.is_file() {
        Some(path.to_path_buf())
    } else {
        None
    }
}

fn find_blender_in_dir(dir: &Path) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let direct = dir
            .join("Blender.app")
            .join("Contents")
            .join("MacOS")
            .join("Blender");
        if direct.is_file() {
            return Some(direct);
        }
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir()
                    && p.file_name()
                        .and_then(|s| s.to_str())
                        .is_some_and(|n| n.starts_with("Blender") && n.ends_with(".app"))
                {
                    let bin = p.join("Contents").join("MacOS").join("Blender");
                    if bin.is_file() {
                        return Some(bin);
                    }
                }
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        let direct = dir.join("blender.exe");
        if direct.is_file() {
            return Some(direct);
        }
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    let candidate = p.join("blender.exe");
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let direct = dir.join("blender");
        if direct.is_file() {
            return Some(direct);
        }
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    let candidate = p.join("blender");
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
    }
    None
}

fn find_blender_on_path() -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    let exe_name = if cfg!(target_os = "windows") {
        "blender.exe"
    } else {
        "blender"
    };
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(exe_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn find_system_blender() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let mut dirs = vec![
            PathBuf::from("/Applications"),
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ];
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(PathBuf::from(home).join("Applications"));
        }
        for dir in dirs {
            if dir.ends_with("bin") {
                let bin = dir.join("blender");
                if bin.is_file() {
                    return Some(bin);
                }
            } else if let Some(found) = find_blender_in_dir(&dir) {
                return Some(found);
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        let roots = [
            std::env::var_os("ProgramFiles").map(PathBuf::from),
            Some(PathBuf::from(r"C:\Program Files")),
        ];
        for root in roots.into_iter().flatten() {
            let foundation = root.join("Blender Foundation");
            if let Some(found) = find_blender_in_dir(&foundation) {
                return Some(found);
            }
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        for bin in [
            Path::new("/usr/bin/blender"),
            Path::new("/usr/local/bin/blender"),
            Path::new("/snap/bin/blender"),
        ] {
            if bin.is_file() {
                return Some(bin.to_path_buf());
            }
        }
    }
    None
}

/// Fast, filesystem-only Blender binary detection (never spawns subprocesses).
#[must_use]
pub fn detect_blender_fast(custom_path: Option<&str>) -> Option<BlenderInstallation> {
    if is_detection_disabled_by_env() {
        return None;
    }

    if let Ok(env_path) = std::env::var("SAIER_BLENDER_PATH") {
        let trimmed = env_path.trim();
        if !trimmed.is_empty() {
            if let Some(exe) = normalize_blender_candidate(Path::new(trimmed)) {
                return Some(BlenderInstallation {
                    executable: exe,
                    version: None,
                    source: BlenderInstallSource::Custom,
                });
            }
        }
    }

    if let Some(raw) = custom_path.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(exe) = normalize_blender_candidate(Path::new(raw)) {
            return Some(BlenderInstallation {
                executable: exe,
                version: None,
                source: BlenderInstallSource::Custom,
            });
        }
    }

    let managed_dir = blender_install_dir();
    if let Some(exe) = find_blender_in_dir(&managed_dir) {
        return Some(BlenderInstallation {
            executable: exe,
            version: None,
            source: BlenderInstallSource::Managed,
        });
    }

    if let Some(exe) = find_system_blender() {
        return Some(BlenderInstallation {
            executable: exe,
            version: None,
            source: BlenderInstallSource::System,
        });
    }

    find_blender_on_path().map(|exe| BlenderInstallation {
        executable: exe,
        version: None,
        source: BlenderInstallSource::Path,
    })
}

/// Parses `"Blender 5.3.0"` or `"Blender 4.5.2 LTS"` output from `blender --version`.
#[must_use]
pub fn parse_blender_version(stdout: &str) -> Option<String> {
    for line in stdout.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Blender ") {
            let ver = rest.split_whitespace().next()?.trim();
            if !ver.is_empty() {
                return Some(ver.to_owned());
            }
        }
    }
    None
}

/// Spawns `<blender_exe> --version` silently to read its version string.
#[must_use]
pub fn probe_blender_version(executable: &Path) -> Option<String> {
    let mut cmd = Command::new(executable);
    configure_silent_command(&mut cmd);
    let out = cmd.arg("--version").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_blender_version(&text)
}

fn parse_manifest_version(toml_str: &str) -> Option<String> {
    for line in toml_str.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("version") {
            let rest = rest.trim_start();
            if let Some(after_eq) = rest.strip_prefix('=') {
                let val = after_eq.trim();
                if let Some(inner) = val.strip_prefix('"').and_then(|s| s.split('"').next()) {
                    if !inner.is_empty() {
                        return Some(inner.to_owned());
                    }
                }
            }
        }
    }
    None
}

fn bundled_bridge_extension_version() -> &'static str {
    const FALLBACK: &str = "0.2.0";
    for &(rel_path, content) in EMBEDDED_ADDON_FILES {
        if rel_path.ends_with("blender_manifest.toml") {
            if let Ok(text) = std::str::from_utf8(content) {
                if let Some(ver) = parse_manifest_version(text) {
                    return Box::leak(ver.into_boxed_str());
                }
            }
        }
    }
    FALLBACK
}

fn extension_dir_has_current_version(ext_dir: &Path) -> bool {
    if !ext_dir.join("__init__.py").is_file() {
        return false;
    }
    let manifest_path = ext_dir.join("blender_manifest.toml");
    let Ok(manifest_text) = fs::read_to_string(&manifest_path) else {
        return false;
    };
    let expected = bundled_bridge_extension_version();
    parse_manifest_version(&manifest_text).as_deref() == Some(expected)
}

fn blender_user_base_dirs() -> Vec<PathBuf> {
    let mut base_dirs: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        base_dirs.push(
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("Blender"),
        );
    }
    #[cfg(target_os = "windows")]
    if let Some(appdata) = std::env::var_os("APPDATA") {
        base_dirs.push(
            PathBuf::from(appdata)
                .join("Blender Foundation")
                .join("Blender"),
        );
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    if let Some(home) = std::env::var_os("HOME") {
        base_dirs.push(PathBuf::from(home).join(".config").join("blender"));
    }
    base_dirs
}

/// Checks whether the current version of `saier_studio_bridge` is installed in any standard user extension path.
#[must_use]
pub fn is_bridge_extension_installed() -> bool {
    if let Ok(custom_ext) = std::env::var("BLENDER_USER_EXTENSIONS") {
        let ext_dir = PathBuf::from(custom_ext)
            .join("user_default")
            .join("saier_studio_bridge");
        if extension_dir_has_current_version(&ext_dir) {
            return true;
        }
    }

    for base in blender_user_base_dirs() {
        let Ok(entries) = fs::read_dir(&base) else {
            continue;
        };
        for entry in entries.flatten() {
            let ver_dir = entry.path();
            if !ver_dir.is_dir() {
                continue;
            }
            let ext_dir = ver_dir
                .join("extensions")
                .join("user_default")
                .join("saier_studio_bridge");
            let legacy_dir = ver_dir
                .join("scripts")
                .join("addons")
                .join("saier_studio_bridge");
            if extension_dir_has_current_version(&ext_dir)
                || extension_dir_has_current_version(&legacy_dir)
            {
                return true;
            }
        }
    }
    false
}

fn probe_bridge_extension_enabled_current(blender_exe: &Path, expected_version: &str) -> bool {
    if !blender_exe.is_file() {
        return false;
    }
    let py_expr = r##"import addon_utils, os, sys
expected = os.environ.get("SAIER_EXT_EXPECTED_VER", "")
def read_manifest_ver(init_file):
    try:
        mpath = os.path.join(os.path.dirname(init_file), "blender_manifest.toml")
        with open(mpath, "r", encoding="utf-8") as f:
            for line in f:
                s = line.strip()
                if s.startswith("#"):
                    continue
                if s.startswith("version"):
                    _, _, rhs = s.partition("=")
                    rhs = rhs.strip()
                    if rhs.startswith('"'):
                        ver = rhs[1:].split('"', 1)[0]
                        if ver:
                            return ver
    except Exception:
        pass
    return None

for m in addon_utils.modules():
    name = getattr(m, "__name__", "")
    if name == "saier_studio_bridge" or name.endswith(".saier_studio_bridge"):
        loaded_default, loaded_state = addon_utils.check(name)
        mfile = getattr(m, "__file__", None)
        ver = read_manifest_ver(mfile) if mfile else None
        if loaded_default and loaded_state and ver == expected:
            print("SAIER_BRIDGE_EXT_ENABLED_OK")
            sys.exit(0)
sys.exit(1)
"##;
    let mut cmd = Command::new(blender_exe);
    configure_silent_command(&mut cmd);
    let Ok(out) = cmd
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env("SAIER_EXT_EXPECTED_VER", expected_version)
        .args([
            "--background",
            "--python-exit-code",
            "1",
            "--python-expr",
            py_expr,
        ])
        .output()
    else {
        return false;
    };
    out.status.success()
        && String::from_utf8_lossy(&out.stdout).contains("SAIER_BRIDGE_EXT_ENABLED_OK")
}

/// Checks whether the selected `blender_exe` already has the current bundled version of
/// `saier_studio_bridge` installed on disk AND enabled inside Blender.
#[must_use]
pub fn is_bridge_extension_up_to_date(blender_exe: &Path) -> bool {
    let disk_has_current = if let Ok(custom_ext) = std::env::var("BLENDER_USER_EXTENSIONS") {
        let ext_dir = PathBuf::from(custom_ext)
            .join("user_default")
            .join("saier_studio_bridge");
        extension_dir_has_current_version(&ext_dir)
    } else if let Some(full_ver) = probe_blender_version(blender_exe) {
        let mut parts = full_ver.split('.');
        match (parts.next(), parts.next()) {
            (Some(major), Some(minor)) => {
                let series = format!("{major}.{minor}");
                blender_user_base_dirs().into_iter().any(|base| {
                    let ver_dir = base.join(&series);
                    let ext_dir = ver_dir
                        .join("extensions")
                        .join("user_default")
                        .join("saier_studio_bridge");
                    let legacy_dir = ver_dir
                        .join("scripts")
                        .join("addons")
                        .join("saier_studio_bridge");
                    extension_dir_has_current_version(&ext_dir)
                        || extension_dir_has_current_version(&legacy_dir)
                })
            }
            _ => false,
        }
    } else {
        false
    };

    if !disk_has_current {
        return false;
    }
    probe_bridge_extension_enabled_current(blender_exe, bundled_bridge_extension_version())
}

/// Full Blender detection including `--version` probing and extension presence check.
#[must_use]
pub fn detect_blender_full(custom_path: Option<&str>) -> BlenderDetectionReport {
    let mut installation = detect_blender_fast(custom_path);
    if let Some(inst) = installation.as_mut() {
        inst.version = probe_blender_version(&inst.executable);
    }
    let extension_installed = match &installation {
        Some(inst) => is_bridge_extension_up_to_date(&inst.executable),
        None => is_bridge_extension_installed(),
    };
    BlenderDetectionReport {
        installation,
        extension_installed,
    }
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

/// Writes the bundled `saier_studio_bridge` Blender Extension archive to `dest`.
pub fn write_embedded_bridge_extension_zip(dest: &Path) -> Result<PathBuf, String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("create zip parent dir {} failed: {e}", parent.display()))?;
    }

    let mut out = Vec::<u8>::new();
    struct CentralRecord {
        name: Vec<u8>,
        crc: u32,
        size: u32,
        local_offset: u32,
    }
    let mut records = Vec::with_capacity(EMBEDDED_ADDON_FILES.len());

    for &(rel_path, content) in EMBEDDED_ADDON_FILES {
        let name = rel_path.as_bytes().to_vec();
        let name_len = u16::try_from(name.len()).map_err(|_| "zip filename too long".to_owned())?;
        let size = u32::try_from(content.len()).map_err(|_| "zip entry too large".to_owned())?;
        let local_offset =
            u32::try_from(out.len()).map_err(|_| "zip offset overflow".to_owned())?;
        let crc = crc32_ieee(content);

        // Local file header (STORED, method = 0)
        out.extend_from_slice(&0x0403_4b50_u32.to_le_bytes());
        out.extend_from_slice(&20_u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0x0800_u16.to_le_bytes()); // UTF-8 filename flag
        out.extend_from_slice(&0_u16.to_le_bytes()); // compression method: stored
        out.extend_from_slice(&0_u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0x5421_u16.to_le_bytes()); // mod date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes()); // extra len
        out.extend_from_slice(&name);
        out.extend_from_slice(content);

        records.push(CentralRecord {
            name,
            crc,
            size,
            local_offset,
        });
    }

    let cd_offset = u32::try_from(out.len()).map_err(|_| "zip CD offset overflow".to_owned())?;
    for rec in &records {
        let name_len = rec.name.len() as u16;
        out.extend_from_slice(&0x0201_4b50_u32.to_le_bytes());
        out.extend_from_slice(&0x031e_u16.to_le_bytes()); // version made by (unix + 3.0)
        out.extend_from_slice(&20_u16.to_le_bytes());
        out.extend_from_slice(&0x0800_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0x5421_u16.to_le_bytes());
        out.extend_from_slice(&rec.crc.to_le_bytes());
        out.extend_from_slice(&rec.size.to_le_bytes());
        out.extend_from_slice(&rec.size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0x81a4_0000_u32.to_le_bytes()); // -rw-r--r--
        out.extend_from_slice(&rec.local_offset.to_le_bytes());
        out.extend_from_slice(&rec.name);
    }

    let cd_size =
        u32::try_from(out.len()).map_err(|_| "zip CD size overflow".to_owned())? - cd_offset;
    let count = records.len() as u16;
    out.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());

    let mut file =
        File::create(dest).map_err(|e| format!("create zip {} failed: {e}", dest.display()))?;
    file.write_all(&out)
        .map_err(|e| format!("write zip {} failed: {e}", dest.display()))?;
    Ok(dest.to_path_buf())
}

/// Installs or updates the bundled `saier_studio_bridge` extension into `blender_exe`.
pub fn install_bridge_extension(blender_exe: &Path) -> Result<String, String> {
    if !blender_exe.is_file() {
        return Err(format!(
            "Blender binary does not exist: {}",
            blender_exe.display()
        ));
    }
    let zip_path = blender_install_dir().join("saier-studio-blender-bridge.zip");
    write_embedded_bridge_extension_zip(&zip_path)?;

    // Official Blender 4.2+/5.x CLI extension install
    let mut cmd = Command::new(blender_exe);
    configure_silent_command(&mut cmd);
    let cli_out = cmd
        .args([
            "--command",
            "extension",
            "install-file",
            "-r",
            "user_default",
            "-e",
        ])
        .arg(&zip_path)
        .output();

    if let Ok(out) = &cli_out {
        if out.status.success() {
            return Ok(format!(
                "Installed saier_studio_bridge via Blender CLI ({})",
                zip_path.display()
            ));
        }
    }

    // Fallback via headless bpy.ops.extensions.package_install_files
    let mut py_cmd = Command::new(blender_exe);
    configure_silent_command(&mut py_cmd);
    let py_expr = "import os, bpy; bpy.ops.extensions.package_install_files(filepath=os.environ['SAIER_EXT_ZIP'], repo='user_default', enable_on_install=True); bpy.ops.wm.save_userpref(); print('SAIER_BRIDGE_EXT_INSTALL_OK')";
    let py_out = py_cmd
        .env("SAIER_EXT_ZIP", &zip_path)
        .args([
            "--background",
            "--factory-startup",
            "--python-exit-code",
            "1",
            "--python-expr",
            py_expr,
        ])
        .output()
        .map_err(|e| format!("failed to run Blender for extension install: {e}"))?;

    if py_out.status.success()
        && String::from_utf8_lossy(&py_out.stdout).contains("SAIER_BRIDGE_EXT_INSTALL_OK")
    {
        return Ok(format!(
            "Installed saier_studio_bridge via Blender background bpy ({})",
            zip_path.display()
        ));
    }

    let cli_err = cli_out
        .as_ref()
        .map(|o| String::from_utf8_lossy(&o.stderr).trim().to_owned())
        .unwrap_or_default();
    let py_err = String::from_utf8_lossy(&py_out.stderr).trim().to_owned();
    Err(format!(
        "Blender extension install failed (cli: {cli_err}; bpy: {py_err})"
    ))
}

/// Official Blender LTS download archive URL for `platform`.
#[must_use]
pub fn default_blender_download_url(platform: TargetPlatform) -> Option<&'static str> {
    match platform {
        TargetPlatform::MacosArm64 => {
            Some("https://download.blender.org/release/Blender4.5/blender-4.5.0-macos-arm64.dmg")
        }
        TargetPlatform::MacosX64 => {
            Some("https://download.blender.org/release/Blender4.5/blender-4.5.0-macos-x64.dmg")
        }
        TargetPlatform::WindowsX64 => {
            Some("https://download.blender.org/release/Blender4.5/blender-4.5.0-windows-x64.zip")
        }
        TargetPlatform::LinuxX64 => {
            Some("https://download.blender.org/release/Blender4.5/blender-4.5.0-linux-x64.tar.xz")
        }
        TargetPlatform::Other => None,
    }
}

fn resolve_blender_download_url() -> Result<String, String> {
    if let Ok(custom) = std::env::var("SAIER_BLENDER_DOWNLOAD_URL") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            if !is_safe_http_url(trimmed) {
                return Err(format!(
                    "refused unsafe SAIER_BLENDER_DOWNLOAD_URL: {trimmed}"
                ));
            }
            return Ok(trimmed.to_owned());
        }
    }
    default_blender_download_url(TargetPlatform::current())
        .map(str::to_owned)
        .ok_or_else(|| "unsupported OS/architecture for automatic Blender download".to_owned())
}

#[cfg(target_os = "macos")]
struct DmgMountGuard {
    mount_point: PathBuf,
}

#[cfg(target_os = "macos")]
impl Drop for DmgMountGuard {
    fn drop(&mut self) {
        let mut detach = Command::new("/usr/bin/hdiutil");
        let _ = detach
            .args(["detach"])
            .arg(&self.mount_point)
            .args(["-force", "-quiet"])
            .output();
        let _ = fs::remove_dir_all(&self.mount_point);
    }
}

/// Downloads and installs Blender locally into `app_data_dir()/blender/` without admin privileges,
/// then installs the bundled `saier_studio_bridge` extension.
pub fn install_blender_on_demand() -> Result<BlenderInstallation, String> {
    let url = resolve_blender_download_url()?;
    let install_root = blender_install_dir();
    let downloads_dir = install_root.join("downloads");
    fs::create_dir_all(&downloads_dir).map_err(|e| format!("create downloads dir failed: {e}"))?;

    let filename = url
        .split('?')
        .next()
        .and_then(|s| s.rsplit('/').next())
        .filter(|s| !s.is_empty())
        .unwrap_or("blender-package");
    let archive_path = downloads_dir.join(filename);
    let part_path = downloads_dir.join(format!("{filename}.part"));
    let _ = fs::remove_file(&part_path);

    if let Err(err) = download_url_to_path_with_timeout(&url, &part_path, 900) {
        let _ = fs::remove_file(&part_path);
        return Err(format!("download Blender failed: {err}"));
    }
    if archive_path.exists() {
        let _ = fs::remove_file(&archive_path);
    }
    fs::rename(&part_path, &archive_path)
        .map_err(|e| format!("finalize downloaded Blender archive failed: {e}"))?;

    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".dmg") {
        #[cfg(target_os = "macos")]
        {
            let mnt = downloads_dir.join("mnt_blender");
            let _ = fs::remove_dir_all(&mnt);
            fs::create_dir_all(&mnt).map_err(|e| format!("create mountpoint failed: {e}"))?;
            let attach_out = Command::new("/usr/bin/hdiutil")
                .args(["attach"])
                .arg(&archive_path)
                .args(["-nobrowse", "-readonly", "-quiet", "-mountpoint"])
                .arg(&mnt)
                .output()
                .map_err(|e| format!("hdiutil attach failed: {e}"))?;
            if !attach_out.status.success() {
                let _ = fs::remove_dir_all(&mnt);
                return Err(format!(
                    "hdiutil attach failed: {}",
                    String::from_utf8_lossy(&attach_out.stderr).trim()
                ));
            }
            let _guard = DmgMountGuard {
                mount_point: mnt.clone(),
            };
            let src_app = mnt.join("Blender.app");
            if !src_app.is_dir() {
                return Err("mounted DMG does not contain Blender.app".to_owned());
            }
            let dst_app = install_root.join("Blender.app");
            if dst_app.exists() {
                let _ = fs::remove_dir_all(&dst_app);
            }
            let ditto_out = Command::new("/usr/bin/ditto")
                .arg(&src_app)
                .arg(&dst_app)
                .output()
                .map_err(|e| format!("ditto Blender.app failed: {e}"))?;
            if !ditto_out.status.success() {
                return Err(format!(
                    "ditto Blender.app failed: {}",
                    String::from_utf8_lossy(&ditto_out.stderr).trim()
                ));
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            return Err(".dmg installer is only supported on macOS".to_owned());
        }
    } else if lower.ends_with(".zip") {
        #[cfg(target_os = "windows")]
        {
            let mut ps = Command::new("powershell");
            configure_silent_command(&mut ps);
            let script = "$ErrorActionPreference = 'Stop'; Expand-Archive -Path $env:SAIER_ZIP_SRC -DestinationPath $env:SAIER_ZIP_DST -Force";
            let out = ps
                .env("SAIER_ZIP_SRC", &archive_path)
                .env("SAIER_ZIP_DST", &install_root)
                .args(["-NoProfile", "-NonInteractive", "-Command", script])
                .output()
                .map_err(|e| format!("Expand-Archive failed: {e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "Expand-Archive failed: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let out = Command::new("unzip")
                .args(["-oq"])
                .arg(&archive_path)
                .arg("-d")
                .arg(&install_root)
                .output()
                .map_err(|e| format!("unzip failed: {e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "unzip failed: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
        }
    } else if lower.ends_with(".tar.xz") || lower.ends_with(".tar.gz") {
        let mut cmd = Command::new("tar");
        configure_silent_command(&mut cmd);
        let flag = if lower.ends_with(".tar.xz") {
            "-xJf"
        } else {
            "-xzf"
        };
        let out = cmd
            .arg(flag)
            .arg(&archive_path)
            .arg("-C")
            .arg(&install_root)
            .output()
            .map_err(|e| format!("tar extract failed: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "tar extract failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
    } else {
        return Err(format!("unsupported Blender archive format: {filename}"));
    }

    let _ = fs::remove_file(&archive_path);
    let exe = find_blender_in_dir(&install_root).ok_or_else(|| {
        format!(
            "Blender extracted into {} but executable was not found",
            install_root.display()
        )
    })?;
    let version = probe_blender_version(&exe);
    let _ = install_bridge_extension(&exe);
    Ok(BlenderInstallation {
        executable: exe,
        version,
        source: BlenderInstallSource::Managed,
    })
}

/// Launches external Blender pre-wired to Saier Studio's local loopback bridge port and optionally
/// opens `blend_path`, automatically importing the user's 2D artwork layer onto `Saier_RefPlane`.
pub fn launch_blender_with_bridge(
    blender_exe: &Path,
    bridge_port: u16,
    canvas_size: (u32, u32),
    blend_path: Option<&Path>,
) -> Result<(), String> {
    if !blender_exe.is_file() {
        return Err(format!(
            "Blender executable not found: {}",
            blender_exe.display()
        ));
    }

    let boot_script = std::env::temp_dir().join("saier_blender_bootstrap.py");
    let configure_res = if blend_path.is_none() {
        "True"
    } else {
        "False"
    };
    let script_src = format!(
        r#"import bpy

def _saier_bootstrap():
    scene = getattr(bpy.context, "scene", None)
    if scene is None or not hasattr(scene, "saier_bridge"):
        return 0.25
    sb = scene.saier_bridge
    for attr, val in (
        ("host", "127.0.0.1"),
        ("port", {bridge_port}),
        ("pull_source", "all_2d"),
        ("pull_target", "REF_PLANE"),
        ("capture_mode", "RENDER"),
        ("split_collections", True),
        ("include_depth", True),
    ):
        try:
            setattr(sb, attr, val)
        except Exception:
            pass
    if {configure_res}:
        scene.render.resolution_x = {w}
        scene.render.resolution_y = {h}
    try:
        bpy.ops.saier.test_connection()
        bpy.ops.saier.pull_canvas()
    except Exception:
        pass
    return None

bpy.app.timers.register(_saier_bootstrap, first_interval=0.45)
"#,
        w = canvas_size.0.max(64),
        h = canvas_size.1.max(64),
    );
    fs::write(&boot_script, script_src)
        .map_err(|e| format!("write Blender bootstrap script failed: {e}"))?;

    let mut cmd = Command::new(blender_exe);
    if let Some(blend) = blend_path {
        cmd.arg(blend);
    }
    cmd.arg("--python")
        .arg(&boot_script)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("failed to launch Blender: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_blender_version_handles_release_and_lts_strings() {
        assert_eq!(
            parse_blender_version("Blender 5.3.0\n\tbuild date: 2026-11-10"),
            Some("5.3.0".to_owned())
        );
        assert_eq!(
            parse_blender_version("Blender 4.5.2 LTS\n"),
            Some("4.5.2".to_owned())
        );
        assert_eq!(parse_blender_version("not blender"), None);
    }

    #[test]
    fn embedded_bridge_zip_contains_all_extension_files() {
        let zip_path = std::env::temp_dir().join("saier_test_bridge_ext.zip");
        let _ = fs::remove_file(&zip_path);
        write_embedded_bridge_extension_zip(&zip_path).expect("write zip");
        let bytes = fs::read(&zip_path).expect("read zip");
        let _ = fs::remove_file(&zip_path);

        assert!(bytes.starts_with(b"PK\x03\x04"));
        let text = String::from_utf8_lossy(&bytes);
        for (rel, _) in EMBEDDED_ADDON_FILES {
            assert!(text.contains(rel), "zip missing {rel}");
        }
    }

    #[test]
    fn detect_blender_fast_prefers_valid_custom_path() {
        let dummy = std::env::temp_dir().join("saier_dummy_blender_bin");
        fs::write(&dummy, b"#!/bin/sh\necho Blender 5.3.0\n").expect("create dummy");
        let found = detect_blender_fast(Some(dummy.to_string_lossy().as_ref()));
        let _ = fs::remove_file(&dummy);
        if is_detection_disabled_by_env() {
            assert!(found.is_none());
        } else {
            let inst = found.expect("should detect custom executable");
            assert_eq!(inst.source, BlenderInstallSource::Custom);
            assert_eq!(inst.executable, dummy);
        }
    }

    #[test]
    fn default_blender_download_urls_are_safe_https() {
        for plat in [
            TargetPlatform::MacosArm64,
            TargetPlatform::MacosX64,
            TargetPlatform::WindowsX64,
            TargetPlatform::LinuxX64,
        ] {
            let url = default_blender_download_url(plat).expect("url for desktop plat");
            assert!(is_safe_http_url(url));
        }
    }

    #[test]
    fn extension_version_check_rejects_outdated_manifest_and_accepts_current() {
        let tmp = std::env::temp_dir().join(format!("saier_ext_ver_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        fs::write(tmp.join("__init__.py"), b"").unwrap();

        fs::write(tmp.join("blender_manifest.toml"), b"version = \"0.1.0\"\n").unwrap();
        assert!(!extension_dir_has_current_version(&tmp));

        let current_manifest = format!("version = \"{}\"\n", bundled_bridge_extension_version());
        fs::write(
            tmp.join("blender_manifest.toml"),
            current_manifest.as_bytes(),
        )
        .unwrap();
        assert!(extension_dir_has_current_version(&tmp));

        let _ = fs::remove_dir_all(&tmp);
    }
}
