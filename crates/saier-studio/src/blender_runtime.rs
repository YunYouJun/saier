use std::collections::hash_map::RandomState;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::hash::BuildHasher;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use saier_storage::sha256_hex;
use serde::{Deserialize, Serialize};

use crate::prefs::blender_install_dir;
use crate::updater::{
    configure_silent_command, download_url_to_path_with_timeout, fetch_url_text, is_safe_http_url,
    TargetPlatform,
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
    (
        "saier_studio_bridge/mockup_render.py",
        include_bytes!("../../../addons/blender-saier-bridge/mockup_render.py"),
    ),
];

/// Embedded pure-Python procedural 3D print mockup renderer executed headlessly by Blender.
pub const EMBEDDED_MOCKUP_SCRIPT: &str =
    include_str!("../../../addons/blender-saier-bridge/mockup_render.py");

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

    if let Some(exe) =
        crate::components::managed_component_entry_path(crate::components::COMPONENT_ID_BLENDER)
    {
        return Some(BlenderInstallation {
            executable: exe,
            version: None,
            source: BlenderInstallSource::Managed,
        });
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

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn create_private_probe_dir(base: &Path) -> std::io::Result<TempDirGuard> {
    static NEXT_PROBE_ID: AtomicU64 = AtomicU64::new(0);
    let pid = std::process::id();
    let hasher_state = RandomState::new();
    for attempt in 0u64..32 {
        let seq = NEXT_PROBE_ID.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        let nonce = hasher_state.hash_one((pid, seq, nanos, attempt));
        let candidate = base.join(format!("saier_probe_{pid}_{seq}_{nonce:016x}"));
        #[cfg(unix)]
        let mut builder = DirBuilder::new();
        #[cfg(not(unix))]
        let builder = DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&candidate) {
            Ok(()) => return Ok(TempDirGuard(candidate)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        ErrorKind::AlreadyExists,
        "exhausted unique probe directory names",
    ))
}

fn create_exclusive_probe_file(path: &Path) -> std::io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)
}

fn read_capped_temp_file(path: &Path) -> Vec<u8> {
    const MAX_CAPTURE_BYTES: u64 = 512 * 1024;
    let Ok(file) = File::open(path) else {
        return Vec::new();
    };
    let mut buf = Vec::new();
    let _ = file.take(MAX_CAPTURE_BYTES).read_to_end(&mut buf);
    buf
}

#[cfg(unix)]
fn terminate_probe_process_tree(child: &mut std::process::Child) {
    extern "C" {
        fn kill(pid: core::ffi::c_int, sig: core::ffi::c_int) -> core::ffi::c_int;
    }
    const SIGKILL: core::ffi::c_int = 9;
    if let Ok(pgid) = core::ffi::c_int::try_from(child.id()) {
        if pgid > 0 {
            // SAFETY: `child` was spawned in its own process group (`pgid == child.id()`)
            // and has not been reaped yet (`try_wait` has not returned `Ok(Some(_))`), so
            // `-pgid` targets the live probe process group.
            unsafe {
                let _ = kill(-pgid, SIGKILL);
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(windows)]
mod windows_job {
    use core::ffi::c_void;
    use std::os::windows::io::AsRawHandle;

    type Handle = *mut c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(security_attrs: *const c_void, name: *const u16) -> Handle;
        fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
        fn TerminateJobObject(job: Handle, exit_code: u32) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
    }

    pub(super) struct ProbeJob {
        handle: Handle,
        disarmed: bool,
    }

    impl ProbeJob {
        pub(super) fn attach(child: &std::process::Child) -> Option<Self> {
            // SAFETY: Win32 calls with null/process handle valid for the lifetime of `child`.
            unsafe {
                let handle = CreateJobObjectW(core::ptr::null(), core::ptr::null());
                if handle.is_null() {
                    return None;
                }
                if AssignProcessToJobObject(handle, child.as_raw_handle()) == 0 {
                    let _ = CloseHandle(handle);
                    return None;
                }
                Some(Self {
                    handle,
                    disarmed: false,
                })
            }
        }

        pub(super) fn disarm(&mut self) {
            self.disarmed = true;
        }

        pub(super) fn terminate(&mut self) {
            if !self.handle.is_null() {
                unsafe {
                    let _ = TerminateJobObject(self.handle, 1);
                }
            }
            self.disarmed = true;
        }
    }

    impl Drop for ProbeJob {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe {
                    if !self.disarmed {
                        let _ = TerminateJobObject(self.handle, 1);
                    }
                    let _ = CloseHandle(self.handle);
                }
                self.handle = core::ptr::null_mut();
            }
        }
    }
}

fn run_command_output_with_timeout(cmd: &mut Command, timeout: Duration) -> Option<Output> {
    let probe_dir = create_private_probe_dir(&std::env::temp_dir()).ok()?;
    let out_path = probe_dir.0.join("out.tmp");
    let err_path = probe_dir.0.join("err.tmp");
    let out_file = create_exclusive_probe_file(&out_path).ok()?;
    let err_file = create_exclusive_probe_file(&err_path).ok()?;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(err_file));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn().ok()?;
    #[cfg(windows)]
    let mut job = windows_job::ProbeJob::attach(&child);
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                #[cfg(windows)]
                if let Some(ref mut j) = job {
                    j.disarm();
                }
                break st;
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    #[cfg(windows)]
                    if let Some(ref mut j) = job {
                        j.terminate();
                    }
                    #[cfg(unix)]
                    terminate_probe_process_tree(&mut child);
                    #[cfg(not(unix))]
                    {
                        let _ = child.kill();
                        let _ = child.wait();
                    }
                    return None;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                #[cfg(windows)]
                if let Some(ref mut j) = job {
                    j.terminate();
                }
                #[cfg(unix)]
                terminate_probe_process_tree(&mut child);
                #[cfg(not(unix))]
                {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                return None;
            }
        }
    };
    Some(Output {
        status,
        stdout: read_capped_temp_file(&out_path),
        stderr: read_capped_temp_file(&err_path),
    })
}

/// Spawns `<blender_exe> --version` silently to read its version string.
#[must_use]
pub fn probe_blender_version(executable: &Path) -> Option<String> {
    let mut cmd = Command::new(executable);
    configure_silent_command(&mut cmd);
    cmd.arg("--version");
    let out = run_command_output_with_timeout(&mut cmd, Duration::from_secs(5))?;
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
    cmd.env("PYTHONDONTWRITEBYTECODE", "1")
        .env("SAIER_EXT_EXPECTED_VER", expected_version)
        .args([
            "--background",
            "--python-exit-code",
            "1",
            "--python-expr",
            py_expr,
        ]);
    let Some(out) = run_command_output_with_timeout(&mut cmd, Duration::from_secs(12)) else {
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

/// Supported desktop platforms for automatic latest Blender LTS resolution and download.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlenderPlatform {
    MacosArm64,
    MacosX64,
    WindowsX64,
    WindowsArm64,
    LinuxX64,
}

impl BlenderPlatform {
    #[must_use]
    pub const fn current() -> Option<Self> {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            Some(Self::MacosArm64)
        }
        #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
        {
            Some(Self::MacosX64)
        }
        #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
        {
            Some(Self::WindowsX64)
        }
        #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
        {
            Some(Self::WindowsArm64)
        }
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        {
            Some(Self::LinuxX64)
        }
        #[cfg(not(any(
            all(target_os = "macos", target_arch = "aarch64"),
            all(target_os = "macos", target_arch = "x86_64"),
            all(target_os = "windows", target_arch = "x86_64"),
            all(target_os = "windows", target_arch = "aarch64"),
            all(target_os = "linux", target_arch = "x86_64"),
        )))]
        {
            None
        }
    }

    #[must_use]
    pub const fn from_target_platform(platform: TargetPlatform) -> Option<Self> {
        match platform {
            TargetPlatform::MacosArm64 => Some(Self::MacosArm64),
            TargetPlatform::MacosX64 => Some(Self::MacosX64),
            TargetPlatform::WindowsX64 => Some(Self::WindowsX64),
            TargetPlatform::LinuxX64 => Some(Self::LinuxX64),
            TargetPlatform::Other => None,
        }
    }

    /// Official LTS branch series supported on this platform.
    /// Intel macOS (`macos-x64`) stays on 4.5 LTS because Blender 5.x requires Apple Silicon.
    #[must_use]
    pub const fn lts_series(self) -> &'static str {
        match self {
            Self::MacosX64 => "4.5",
            Self::MacosArm64 | Self::WindowsX64 | Self::WindowsArm64 | Self::LinuxX64 => "5.2",
        }
    }

    /// Verified fallback LTS patch version used when mirror directory listings are unreachable.
    #[must_use]
    pub const fn fallback_lts_version(self) -> &'static str {
        match self {
            Self::MacosX64 => "4.5.18",
            Self::MacosArm64 | Self::WindowsX64 | Self::WindowsArm64 | Self::LinuxX64 => "5.2.6",
        }
    }

    /// Archive filename suffix matching the official Blender release directory layout.
    #[must_use]
    pub const fn archive_suffix(self) -> &'static str {
        match self {
            Self::MacosArm64 => "-macos-arm64.dmg",
            Self::MacosX64 => "-macos-x64.dmg",
            Self::WindowsX64 => "-windows-x64.zip",
            Self::WindowsArm64 => "-windows-arm64.zip",
            Self::LinuxX64 => "-linux-x64.tar.xz",
        }
    }
}

/// Official Blender Foundation release mirrors serving direct HTTPS downloads without JS challenges.
pub const BLENDER_RELEASE_MIRRORS: &[&str] = &[
    "https://ftp.nluug.nl/pub/graphics/blender/release",
    "https://mirrors.ocf.berkeley.edu/blender/release",
    "https://mirrors.aliyun.com/blender/release",
];

/// Resolved download attempt (direct mirror archive URL + optional SHA-256 manifest URL).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlenderDownloadCandidate {
    pub version: Option<String>,
    pub filename: String,
    pub url: String,
    pub sha256_url: Option<String>,
}

/// Parses the highest numeric patch archive matching `blender-<series>.<patch><suffix>` from an HTML index.
#[must_use]
pub fn parse_latest_blender_archive_from_index(
    html: &str,
    series: &str,
    suffix: &str,
) -> Option<(String, String)> {
    let prefix = format!("blender-{series}.");
    let mut best: Option<(u32, String, String)> = None;
    let mut search_start = 0;

    while let Some(rel_idx) = html[search_start..].find(&prefix) {
        let abs_start = search_start + rel_idx;
        let after_prefix = &html[abs_start + prefix.len()..];
        let digit_len = after_prefix
            .bytes()
            .take_while(|b| b.is_ascii_digit())
            .count();
        search_start = abs_start + prefix.len();

        if digit_len == 0 {
            continue;
        }
        let patch_str = &after_prefix[..digit_len];
        let rest = &after_prefix[digit_len..];
        if !rest.starts_with(suffix) {
            continue;
        }
        // Ensure suffix is cleanly delimited (not e.g. `.dmg.sig`).
        let trailing = &rest[suffix.len()..];
        if trailing
            .as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'.' || *b == b'_' || *b == b'-')
        {
            continue;
        }
        let Ok(patch_num) = patch_str.parse::<u32>() else {
            continue;
        };
        let version = format!("{series}.{patch_str}");
        let filename = format!("{prefix}{patch_str}{suffix}");
        if best.as_ref().is_none_or(|(b, _, _)| patch_num > *b) {
            best = Some((patch_num, version, filename));
        }
    }

    best.map(|(_, version, filename)| (version, filename))
}

/// Parses the lowercase 64-char SHA-256 hex digest for an exact `filename` from a `.sha256` manifest.
#[must_use]
pub fn parse_sha256_for_filename(checksum_text: &str, filename: &str) -> Option<String> {
    for line in checksum_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(digest) = parts.next() else {
            continue;
        };
        let Some(entry_name) = parts.next() else {
            continue;
        };
        let normalized_name = entry_name.strip_prefix('*').unwrap_or(entry_name);
        if normalized_name == filename
            && digest.len() == 64
            && digest.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Some(digest.to_ascii_lowercase());
        }
    }
    None
}

/// Official fallback Blender LTS download archive URL for `platform` (includes Windows ARM64).
#[must_use]
pub const fn default_blender_download_url_for_platform(platform: BlenderPlatform) -> &'static str {
    match platform {
        BlenderPlatform::MacosArm64 => {
            "https://ftp.nluug.nl/pub/graphics/blender/release/Blender5.2/blender-5.2.6-macos-arm64.dmg"
        }
        BlenderPlatform::MacosX64 => {
            "https://ftp.nluug.nl/pub/graphics/blender/release/Blender4.5/blender-4.5.18-macos-x64.dmg"
        }
        BlenderPlatform::WindowsX64 => {
            "https://ftp.nluug.nl/pub/graphics/blender/release/Blender5.2/blender-5.2.6-windows-x64.zip"
        }
        BlenderPlatform::WindowsArm64 => {
            "https://ftp.nluug.nl/pub/graphics/blender/release/Blender5.2/blender-5.2.6-windows-arm64.zip"
        }
        BlenderPlatform::LinuxX64 => {
            "https://ftp.nluug.nl/pub/graphics/blender/release/Blender5.2/blender-5.2.6-linux-x64.tar.xz"
        }
    }
}

/// Official Blender LTS download archive URL for `platform`.
#[must_use]
pub fn default_blender_download_url(platform: TargetPlatform) -> Option<&'static str> {
    BlenderPlatform::from_target_platform(platform).map(default_blender_download_url_for_platform)
}

fn active_blender_mirrors() -> Vec<String> {
    if let Ok(custom_base) = std::env::var("SAIER_BLENDER_MIRROR_BASE") {
        let trimmed = custom_base.trim().trim_end_matches('/');
        if !trimmed.is_empty() && is_safe_http_url(trimmed) {
            return vec![trimmed.to_owned()];
        }
    }
    BLENDER_RELEASE_MIRRORS
        .iter()
        .map(|s| (*s).to_owned())
        .collect()
}

fn extract_url_filename(url: &str) -> String {
    url.split('?')
        .next()
        .and_then(|s| s.rsplit('/').next())
        .filter(|s| !s.is_empty())
        .unwrap_or("blender-package")
        .to_owned()
}

/// Dynamically resolves the latest Blender LTS patch archive candidates across official mirrors.
pub fn resolve_blender_download_candidates(
    platform: Option<BlenderPlatform>,
) -> Result<Vec<BlenderDownloadCandidate>, String> {
    if let Ok(custom) = std::env::var("SAIER_BLENDER_DOWNLOAD_URL") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            if !is_safe_http_url(trimmed) {
                return Err(format!(
                    "refused unsafe SAIER_BLENDER_DOWNLOAD_URL: {trimmed}"
                ));
            }
            return Ok(vec![BlenderDownloadCandidate {
                version: None,
                filename: extract_url_filename(trimmed),
                url: trimmed.to_owned(),
                sha256_url: None,
            }]);
        }
    }

    let plat = platform
        .ok_or_else(|| "unsupported OS/architecture for automatic Blender download".to_owned())?;
    let series = plat.lts_series();
    let suffix = plat.archive_suffix();
    let mirrors = active_blender_mirrors();

    let mut discovered: Option<(String, String)> = None;
    for base in &mirrors {
        let index_url = format!("{base}/Blender{series}/");
        if let Ok(html) = fetch_url_text(&index_url) {
            if let Some(found) = parse_latest_blender_archive_from_index(&html, series, suffix) {
                discovered = Some(found);
                break;
            }
        }
    }

    let (version, filename) = discovered.unwrap_or_else(|| {
        let v = plat.fallback_lts_version().to_owned();
        let f = format!("blender-{v}{suffix}");
        (v, f)
    });

    Ok(mirrors
        .into_iter()
        .map(|base| BlenderDownloadCandidate {
            version: Some(version.clone()),
            filename: filename.clone(),
            url: format!("{base}/Blender{series}/{filename}"),
            sha256_url: Some(format!("{base}/Blender{series}/blender-{version}.sha256")),
        })
        .collect())
}

fn cleanup_stale_blender_extract_dirs(install_root: &Path) {
    let Ok(entries) = fs::read_dir(install_root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if name.eq_ignore_ascii_case("downloads") {
            continue;
        }
        if name.to_ascii_lowercase().starts_with("blender-") {
            let _ = fs::remove_dir_all(&path);
        }
    }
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

/// Downloads and installs the latest Blender LTS for the current platform into
/// `app_data_dir()/blender/` without admin privileges (with multi-mirror fallback and SHA-256
/// verification), then installs the bundled `saier_studio_bridge` extension.
pub fn install_blender_on_demand() -> Result<BlenderInstallation, String> {
    let candidates = resolve_blender_download_candidates(BlenderPlatform::current())?;
    let install_root = blender_install_dir();
    let downloads_dir = install_root.join("downloads");
    fs::create_dir_all(&downloads_dir).map_err(|e| format!("create downloads dir failed: {e}"))?;

    let mut last_err = String::from("no Blender download mirrors available");
    let mut downloaded: Option<(String, PathBuf)> = None;

    for candidate in &candidates {
        let archive_path = downloads_dir.join(&candidate.filename);
        let part_path = downloads_dir.join(format!("{}.part", candidate.filename));
        let _ = fs::remove_file(&part_path);

        if let Err(err) = download_url_to_path_with_timeout(&candidate.url, &part_path, 900) {
            let _ = fs::remove_file(&part_path);
            last_err = format!("{} ({err})", candidate.url);
            continue;
        }

        if let Some(sha_url) = &candidate.sha256_url {
            if let Ok(checksum_text) = fetch_url_text(sha_url) {
                if let Some(expected_sha) =
                    parse_sha256_for_filename(&checksum_text, &candidate.filename)
                {
                    let bytes = match fs::read(&part_path) {
                        Ok(b) => b,
                        Err(e) => {
                            let _ = fs::remove_file(&part_path);
                            last_err = format!("read downloaded archive failed: {e}");
                            continue;
                        }
                    };
                    let actual_sha = sha256_hex(&bytes);
                    if actual_sha != expected_sha {
                        let _ = fs::remove_file(&part_path);
                        last_err = format!(
                            "SHA-256 mismatch for {} from {} (expected {expected_sha}, got {actual_sha})",
                            candidate.filename, candidate.url
                        );
                        continue;
                    }
                }
            }
        }

        if archive_path.exists() {
            let _ = fs::remove_file(&archive_path);
        }
        fs::rename(&part_path, &archive_path)
            .map_err(|e| format!("finalize downloaded Blender archive failed: {e}"))?;
        downloaded = Some((candidate.filename.clone(), archive_path));
        break;
    }

    let (filename, archive_path) =
        downloaded.ok_or_else(|| format!("download Blender failed: {last_err}"))?;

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
        cleanup_stale_blender_extract_dirs(&install_root);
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
        cleanup_stale_blender_extract_dirs(&install_root);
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

/// Supported procedural 3D print mockup templates rendered headlessly by Blender.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlenderMockupTemplate {
    #[default]
    FoldedCard,
    DoubleSidedCard,
    AcrylicStand,
    RoundBadge,
    HeartBadge,
    BookCover,
}

impl BlenderMockupTemplate {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FoldedCard => "folded_card",
            Self::DoubleSidedCard => "double_sided_card",
            Self::AcrylicStand => "acrylic_stand",
            Self::RoundBadge => "round_badge",
            Self::HeartBadge => "heart_badge",
            Self::BookCover => "book_cover",
        }
    }

    #[must_use]
    pub fn from_wire(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "double_sided_card" | "card" => Self::DoubleSidedCard,
            "acrylic_stand" | "acrylic_standee" | "acrylic" => Self::AcrylicStand,
            "round_badge" | "badge" => Self::RoundBadge,
            "heart_badge" => Self::HeartBadge,
            "book_cover" | "book" => Self::BookCover,
            _ => Self::FoldedCard,
        }
    }
}

/// Output artifact produced by the headless Blender mockup renderer.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlenderMockupOutputMode {
    #[default]
    TurntableMp4,
    PreviewPng,
    Usdz3d,
    OpenBlender,
}

impl BlenderMockupOutputMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TurntableMp4 => "turntable_mp4",
            Self::PreviewPng => "preview_png",
            Self::Usdz3d => "usdz_3d",
            Self::OpenBlender => "open_blender",
        }
    }

    #[must_use]
    pub const fn file_extension(self) -> &'static str {
        match self {
            Self::TurntableMp4 => "mp4",
            Self::PreviewPng => "png",
            Self::Usdz3d => "usdz",
            Self::OpenBlender => "blend",
        }
    }

    #[must_use]
    pub fn from_wire(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "preview_png" | "png" => Self::PreviewPng,
            "usdz_3d" | "usdz" => Self::Usdz3d,
            "open_blender" | "blend" => Self::OpenBlender,
            _ => Self::TurntableMp4,
        }
    }
}

/// Metallic foil finish applied to masked regions in the Blender PBR shader.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlenderMockupFoilFinish {
    #[default]
    Gold,
    Silver,
    RoseGold,
    Holographic,
}

impl BlenderMockupFoilFinish {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Gold => "gold",
            Self::Silver => "silver",
            Self::RoseGold => "rose_gold",
            Self::Holographic => "holographic",
        }
    }

    #[must_use]
    pub fn from_wire(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "silver" => Self::Silver,
            "rose_gold" | "rosegold" => Self::RoseGold,
            "holographic" | "holo" => Self::Holographic,
            _ => Self::Gold,
        }
    }
}

/// Target surface(s) for generic foil/UV mask layers when not explicitly front/back named.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlenderMockupFoilSide {
    #[default]
    Auto,
    Front,
    Back,
    Both,
}

impl BlenderMockupFoilSide {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Front => "front",
            Self::Back => "back",
            Self::Both => "both",
        }
    }

    #[must_use]
    pub fn from_wire(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "front" => Self::Front,
            "back" => Self::Back,
            "both" => Self::Both,
            _ => Self::Auto,
        }
    }
}

/// Paper stock PBR preset controlling base roughness, paper bump, and clearcoat.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlenderMockupPaperStock {
    #[default]
    MatteArt,
    TexturedCotton,
    GlossyCoated,
}

impl BlenderMockupPaperStock {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MatteArt => "matte_art",
            Self::TexturedCotton => "textured_cotton",
            Self::GlossyCoated => "glossy_coated",
        }
    }

    #[must_use]
    pub fn from_wire(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "textured_cotton" | "cotton" => Self::TexturedCotton,
            "glossy_coated" | "glossy" => Self::GlossyCoated,
            _ => Self::MatteArt,
        }
    }
}

/// Serialized job config passed to `mockup_render.py -- --config <job.json>`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlenderMockupJobConfig {
    pub template: BlenderMockupTemplate,
    pub output_mode: BlenderMockupOutputMode,
    pub output_path: PathBuf,
    pub front_color: PathBuf,
    pub back_color: Option<PathBuf>,
    pub front_foil_mask: Option<PathBuf>,
    pub back_foil_mask: Option<PathBuf>,
    pub front_uv_mask: Option<PathBuf>,
    pub back_uv_mask: Option<PathBuf>,
    pub aspect_ratio: f32,
    pub foil_finish: BlenderMockupFoilFinish,
    pub paper_stock: BlenderMockupPaperStock,
    pub fold_angle_deg: f32,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub duration_sec: f32,
}

/// Returns a timestamped output path under `<app_data_dir>/exports/mockups/`.
#[must_use]
pub fn default_mockup_output_path(
    template: BlenderMockupTemplate,
    mode: BlenderMockupOutputMode,
) -> PathBuf {
    static MOCKUP_SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = MOCKUP_SEQ.fetch_add(1, Ordering::Relaxed);
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    crate::prefs::app_data_dir()
        .join("exports")
        .join("mockups")
        .join(format!(
            "saier-mockup-{}-{ts}-{seq}.{}",
            template.as_str(),
            mode.file_extension()
        ))
}

fn truncate_log_tail(bytes: &[u8], max_chars: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_owned()
    } else {
        let start = trimmed
            .char_indices()
            .rev()
            .nth(max_chars.saturating_sub(1))
            .map_or(0, |(idx, _)| idx);
        format!("…{}", &trimmed[start..])
    }
}

/// Executes the embedded procedural 3D mockup renderer headlessly in Blender.
pub fn run_blender_mockup_render(
    blender_exe: &Path,
    config: &BlenderMockupJobConfig,
) -> Result<PathBuf, String> {
    if !blender_exe.is_file() {
        return Err(format!(
            "Blender executable not found: {}",
            blender_exe.display()
        ));
    }
    if !config.front_color.is_file() {
        return Err(format!(
            "Mockup front texture not found: {}",
            config.front_color.display()
        ));
    }
    if let Some(parent) = config.output_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create mockup output dir failed: {e}"))?;
    }

    static JOB_SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = JOB_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let work_dir = std::env::temp_dir().join(format!(
        "saier-mockup-job-{}-{nanos}-{seq}",
        std::process::id()
    ));
    fs::create_dir_all(&work_dir).map_err(|e| format!("create mockup scratch dir failed: {e}"))?;

    struct ScratchGuard(PathBuf);
    impl Drop for ScratchGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _guard = ScratchGuard(work_dir.clone());

    let script_path = work_dir.join("mockup_render.py");
    let config_path = work_dir.join("job.json");
    fs::write(&script_path, EMBEDDED_MOCKUP_SCRIPT.as_bytes())
        .map_err(|e| format!("write mockup_render.py failed: {e}"))?;
    let json = serde_json::to_vec_pretty(config)
        .map_err(|e| format!("serialize mockup job config failed: {e}"))?;
    fs::write(&config_path, json).map_err(|e| format!("write mockup job.json failed: {e}"))?;

    let mut cmd = Command::new(blender_exe);
    configure_silent_command(&mut cmd);
    let output: Output = cmd
        .args(["--background", "--factory-startup", "--python"])
        .arg(&script_path)
        .args(["--", "--config"])
        .arg(&config_path)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("failed to execute Blender mockup renderer: {e}"))?;

    if !output.status.success() {
        let stderr_tail = truncate_log_tail(&output.stderr, 800);
        let stdout_tail = truncate_log_tail(&output.stdout, 400);
        let detail = if !stderr_tail.is_empty() {
            stderr_tail
        } else {
            stdout_tail
        };
        return Err(format!(
            "Blender mockup render exited with {}: {detail}",
            output.status
        ));
    }

    let meta = fs::metadata(&config.output_path).map_err(|e| {
        format!(
            "Blender finished but output file is missing ({}): {e}",
            config.output_path.display()
        )
    })?;
    if meta.len() == 0 {
        return Err(format!(
            "Blender produced an empty output file: {}",
            config.output_path.display()
        ));
    }

    Ok(config.output_path.clone())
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

    #[cfg(unix)]
    #[test]
    fn command_output_timeout_kills_stalled_child_and_captures_fast_output() {
        let mut fast = Command::new("/bin/sh");
        fast.args(["-c", "printf 'Blender 5.3.0\\n'"]);
        let out = run_command_output_with_timeout(&mut fast, Duration::from_secs(2))
            .expect("fast command should return output");
        assert!(out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stdout), "Blender 5.3.0\n");

        let start = Instant::now();
        let mut slow = Command::new("/bin/sh");
        slow.args(["-c", "sleep 5"]);
        let timed_out = run_command_output_with_timeout(&mut slow, Duration::from_millis(120));
        assert!(timed_out.is_none());
        assert!(start.elapsed() < Duration::from_secs(2));

        // Wrapper process that exits immediately while leaving a grandchild holding inherited stdio
        // file descriptors open must still return promptly with captured output (no pipe hang or
        // leaked reader threads).
        let wrapper_start = Instant::now();
        let mut wrapper = Command::new("/bin/sh");
        wrapper.args(["-c", "printf 'Blender 5.3.0\\n'; sleep 5 & exit 0"]);
        let wrapper_out = run_command_output_with_timeout(&mut wrapper, Duration::from_millis(500))
            .expect("wrapper output should return immediately after parent exits");
        assert!(wrapper_out.status.success());
        assert_eq!(
            String::from_utf8_lossy(&wrapper_out.stdout),
            "Blender 5.3.0\n"
        );
        assert!(wrapper_start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn m12_05_codex_round17_private_probe_dir_and_cleanup() {
        let dir_path = {
            let guard = create_private_probe_dir(&std::env::temp_dir()).unwrap();
            assert!(guard.0.is_dir());
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = fs::metadata(&guard.0).unwrap().permissions().mode() & 0o777;
                assert_eq!(mode, 0o700, "probe temp dir must be owner-only 0700");
            }
            let out = guard.0.join("out.tmp");
            let first = create_exclusive_probe_file(&out);
            assert!(first.is_ok());
            drop(first);
            let second = create_exclusive_probe_file(&out);
            assert_eq!(
                second.unwrap_err().kind(),
                ErrorKind::AlreadyExists,
                "exclusive creation must refuse existing file/symlink"
            );
            guard.0.clone()
        };
        assert!(
            !dir_path.exists(),
            "TempDirGuard drop must remove private probe directory"
        );
    }

    #[cfg(unix)]
    #[test]
    fn m12_05_codex_round24_timeout_terminates_probe_process_tree() {
        extern "C" {
            fn kill(pid: core::ffi::c_int, sig: core::ffi::c_int) -> core::ffi::c_int;
        }
        let pid_guard = create_private_probe_dir(&std::env::temp_dir()).unwrap();
        let pid_file = pid_guard.0.join("grandchild.pid");
        let pid_tmp = pid_guard.0.join("grandchild.pid.tmp");

        let script = "sleep 30 &\ngp=$!\nprintf '%s' \"$gp\" > \"$1\"\nmv \"$1\" \"$2\"\nwait\n";
        let mut cmd = Command::new("/bin/sh");
        cmd.args([
            "-c",
            script,
            "sh",
            &pid_tmp.to_string_lossy(),
            &pid_file.to_string_lossy(),
        ]);

        let out = run_command_output_with_timeout(&mut cmd, Duration::from_millis(300));
        assert!(out.is_none(), "hung launcher probe must time out");

        let pid_text = fs::read_to_string(&pid_file)
            .expect("launcher must record background child PID before timeout");
        let _ = fs::remove_file(&pid_file);
        let _ = fs::remove_file(&pid_tmp);
        let child_pid: core::ffi::c_int = pid_text
            .trim()
            .parse()
            .expect("grandchild PID should parse cleanly");
        assert!(child_pid > 0);

        let wait_deadline = Instant::now() + Duration::from_millis(600);
        let mut alive = true;
        while Instant::now() < wait_deadline {
            // SAFETY: signal 0 probes liveness without sending a signal.
            let rc = unsafe { kill(child_pid, 0) };
            if rc != 0 {
                alive = false;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if alive {
            // SAFETY: clean up leaked grandchild if the test failed before returning.
            unsafe {
                let _ = kill(child_pid, 9);
            }
        }
        assert!(
            !alive,
            "timed-out probe must terminate descendant processes in the probe process group"
        );
    }

    #[test]
    fn mockup_job_config_serializes_expected_fields() {
        let cfg = BlenderMockupJobConfig {
            template: BlenderMockupTemplate::FoldedCard,
            output_mode: BlenderMockupOutputMode::TurntableMp4,
            output_path: PathBuf::from("/tmp/out.mp4"),
            front_color: PathBuf::from("/tmp/front.png"),
            back_color: Some(PathBuf::from("/tmp/back.png")),
            front_foil_mask: None,
            back_foil_mask: Some(PathBuf::from("/tmp/foil.png")),
            front_uv_mask: None,
            back_uv_mask: None,
            aspect_ratio: 1.333,
            foil_finish: BlenderMockupFoilFinish::RoseGold,
            paper_stock: BlenderMockupPaperStock::TexturedCotton,
            fold_angle_deg: 28.0,
            width: 960,
            height: 720,
            fps: 24,
            duration_sec: 7.0,
        };
        let v = serde_json::to_value(&cfg).expect("serialize");
        assert_eq!(v["template"], "folded_card");
        assert_eq!(v["output_mode"], "turntable_mp4");
        assert_eq!(v["foil_finish"], "rose_gold");
        assert_eq!(v["paper_stock"], "textured_cotton");
        assert_eq!(BlenderMockupOutputMode::Usdz3d.file_extension(), "usdz");
        assert!(EMBEDDED_MOCKUP_SCRIPT.contains("SAIER_MOCKUP_OK"));
    }

    #[test]
    fn run_blender_mockup_render_rejects_missing_executable() {
        let cfg = BlenderMockupJobConfig {
            template: BlenderMockupTemplate::DoubleSidedCard,
            output_mode: BlenderMockupOutputMode::PreviewPng,
            output_path: std::env::temp_dir().join("saier_should_not_exist.png"),
            front_color: PathBuf::from("/tmp/missing_front.png"),
            back_color: None,
            front_foil_mask: None,
            back_foil_mask: None,
            front_uv_mask: None,
            back_uv_mask: None,
            aspect_ratio: 1.0,
            foil_finish: BlenderMockupFoilFinish::Gold,
            paper_stock: BlenderMockupPaperStock::MatteArt,
            fold_angle_deg: 0.0,
            width: 640,
            height: 640,
            fps: 24,
            duration_sec: 4.0,
        };
        let err = run_blender_mockup_render(Path::new("/nonexistent/blender-bin"), &cfg)
            .expect_err("must fail for missing binary");
        assert!(err.contains("Blender executable not found"));
    }

    #[test]
    fn parse_latest_blender_archive_picks_numeric_highest_patch_per_platform() {
        let html_52 = r#"
            <a href="blender-5.2.0-macos-arm64.dmg">blender-5.2.0-macos-arm64.dmg</a>
            <a href="blender-5.2.6-macos-arm64.dmg">blender-5.2.6-macos-arm64.dmg</a>
            <a href="blender-5.2.10-macos-arm64.dmg">blender-5.2.10-macos-arm64.dmg</a>
            <a href="blender-5.2.12-macos-arm64.dmg.sig">sig</a>
            <a href="blender-5.2.6-windows-arm64.zip">win-arm</a>
            <a href="blender-5.3.0-macos-arm64.dmg">non-lts</a>
        "#;
        assert_eq!(
            parse_latest_blender_archive_from_index(html_52, "5.2", "-macos-arm64.dmg"),
            Some((
                "5.2.10".to_owned(),
                "blender-5.2.10-macos-arm64.dmg".to_owned()
            ))
        );
        assert_eq!(
            parse_latest_blender_archive_from_index(html_52, "5.2", "-windows-arm64.zip"),
            Some((
                "5.2.6".to_owned(),
                "blender-5.2.6-windows-arm64.zip".to_owned()
            ))
        );

        let html_45 = r#"
            <a href="blender-4.5.14-macos-x64.dmg">4.5.14</a>
            <a href="blender-4.5.18-macos-x64.dmg">4.5.18</a>
            <a href="blender-4.5.2-macos-x64.dmg">4.5.2</a>
        "#;
        assert_eq!(
            parse_latest_blender_archive_from_index(html_45, "4.5", "-macos-x64.dmg"),
            Some((
                "4.5.18".to_owned(),
                "blender-4.5.18-macos-x64.dmg".to_owned()
            ))
        );
        assert_eq!(
            parse_latest_blender_archive_from_index(html_52, "5.2", "-macos-x64.dmg"),
            None
        );
    }

    #[test]
    fn parse_sha256_for_filename_matches_exact_entry_and_validates_hex() {
        let valid_a = "443a85db32d012141f7420a656f6eea6199a93e29fa32d306de087bb4b48abde";
        let valid_b = "005457c5228eb777adadc3587a8d8eef864cac730b92001f6cffd1918c1f033e";
        let text = format!(
            "{valid_a}  blender-5.2.6-macos-arm64.dmg\n\
             {valid_b} *blender-5.2.6-windows-x64.zip\n\
             not-a-hash  blender-5.2.6-linux-x64.tar.xz\n"
        );
        assert_eq!(
            parse_sha256_for_filename(&text, "blender-5.2.6-macos-arm64.dmg"),
            Some(valid_a.to_owned())
        );
        assert_eq!(
            parse_sha256_for_filename(&text, "blender-5.2.6-windows-x64.zip"),
            Some(valid_b.to_owned())
        );
        assert_eq!(
            parse_sha256_for_filename(&text, "blender-5.2.6-linux-x64.tar.xz"),
            None
        );
        assert_eq!(
            parse_sha256_for_filename(&text, "blender-5.2.6-macos-arm64.dmg.sig"),
            None
        );
    }

    #[test]
    fn per_platform_lts_fallback_urls_select_right_series() {
        for plat in [
            BlenderPlatform::MacosArm64,
            BlenderPlatform::WindowsX64,
            BlenderPlatform::WindowsArm64,
            BlenderPlatform::LinuxX64,
        ] {
            let url = default_blender_download_url_for_platform(plat);
            assert!(is_safe_http_url(url));
            assert!(
                url.contains("/Blender5.2/"),
                "expected 5.2 LTS for {plat:?}: {url}"
            );
            assert!(url.ends_with(plat.archive_suffix()));
        }
        let intel_url = default_blender_download_url_for_platform(BlenderPlatform::MacosX64);
        assert!(is_safe_http_url(intel_url));
        assert!(
            intel_url.contains("/Blender4.5/"),
            "Intel macOS must target 4.5 LTS: {intel_url}"
        );
        assert!(intel_url.ends_with("-macos-x64.dmg"));
    }
}
