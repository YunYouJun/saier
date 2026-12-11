use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};

static DOWNLOAD_STAGE_SEQ: AtomicU64 = AtomicU64::new(1);

pub const DEFAULT_MANIFEST_URLS: &[&str] = &[
    "https://dl.yunle.fun/saier/studio-latest.json",
    "https://cdn.jsdelivr.net/gh/YunYouJun/saier@release-meta/studio-latest.json",
    "https://raw.githubusercontent.com/YunYouJun/saier/release-meta/studio-latest.json",
];

pub const DEFAULT_RELEASES_URL: &str = "https://github.com/YunYouJun/saier/releases";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseAsset {
    pub name: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseManifestV1 {
    pub schema_version: u32,
    pub product: String,
    pub tag: String,
    pub version: String,
    pub prerelease: bool,
    pub published_at: String,
    pub homepage: String,
    pub release_url: String,
    pub checksums_url: String,
    #[serde(default)]
    pub assets: BTreeMap<String, ReleaseAsset>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetPlatform {
    WindowsX64,
    MacosArm64,
    MacosX64,
    LinuxX64,
    Other,
}

impl TargetPlatform {
    #[must_use]
    pub const fn current() -> Self {
        #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
        {
            Self::WindowsX64
        }
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            Self::MacosArm64
        }
        #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
        {
            Self::MacosX64
        }
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        {
            Self::LinuxX64
        }
        #[cfg(not(any(
            all(target_os = "windows", target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64"),
            all(target_os = "macos", target_arch = "x86_64"),
            all(target_os = "linux", target_arch = "x86_64")
        )))]
        {
            Self::Other
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub tag: String,
    pub published_at: String,
    pub release_url: String,
    pub homepage: String,
    pub asset: Option<ReleaseAsset>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadProgress {
    Transferring(u64),
    Verifying,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking {
        manual: bool,
    },
    UpToDate {
        checked_version: String,
    },
    Available(UpdateInfo),
    Downloading {
        info: UpdateInfo,
        progress: DownloadProgress,
    },
    ReadyToInstall {
        info: UpdateInfo,
        installer_path: PathBuf,
    },
    Failed(String),
    DownloadFailed {
        info: UpdateInfo,
        error: String,
    },
}

#[derive(Clone, Debug)]
pub enum UpdateJobEvent {
    CheckFinished {
        manual: bool,
        result: Result<ReleaseManifestV1, String>,
    },
    DownloadProgress(DownloadProgress),
    DownloadFinished {
        info: UpdateInfo,
        result: Result<PathBuf, String>,
    },
}

fn resolve_manifest_urls(override_url: Option<&str>) -> (Vec<String>, bool) {
    if let Some(custom) = override_url {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return (vec![trimmed.to_owned()], false);
        }
    }
    (
        DEFAULT_MANIFEST_URLS
            .iter()
            .map(|s| (*s).to_owned())
            .collect(),
        true,
    )
}

fn is_default_manifest_url_list(urls: &[String]) -> bool {
    urls.len() == DEFAULT_MANIFEST_URLS.len()
        && urls
            .iter()
            .zip(DEFAULT_MANIFEST_URLS.iter())
            .all(|(a, b)| a == b)
}

/// Returns the manifest URLs to query in priority order.
#[must_use]
pub fn manifest_urls() -> Vec<String> {
    let custom = std::env::var("SAIER_UPDATE_MANIFEST_URL").ok();
    resolve_manifest_urls(custom.as_deref()).0
}

/// Returns `true` when automatic update checks are disabled via `SAIER_DISABLE_AUTO_UPDATE`.
#[must_use]
pub fn is_auto_update_disabled_by_env() -> bool {
    let Ok(val) = std::env::var("SAIER_DISABLE_AUTO_UPDATE") else {
        return false;
    };
    let trimmed = val.trim();
    !trimmed.is_empty() && trimmed != "0" && !trimmed.eq_ignore_ascii_case("false")
}

/// Returns `true` for safe HTTPS URLs or local loopback HTTP test URLs without whitespace/control chars.
#[must_use]
pub fn is_safe_http_url(url: &str) -> bool {
    if url.is_empty() || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    if url.starts_with("https://") {
        return url.len() > "https://".len();
    }
    if let Some(rest) = url.strip_prefix("http://") {
        let host_port = rest.split(['/', '?', '#']).next().unwrap_or("");
        let host = host_port.split(':').next().unwrap_or("");
        return host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost");
    }
    false
}

fn is_valid_asset_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && !name.chars().any(char::is_control)
}

/// Validates that a version string is a strict SemVer 2.0.0 string and safe as a single path segment.
#[must_use]
pub fn is_safe_version_path_segment(version: &str) -> bool {
    if version.is_empty()
        || version == "."
        || version == ".."
        || version.contains("..")
        || version.contains('/')
        || version.contains('\\')
        || version.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return false;
    }
    SemVer::parse(version).is_some()
}

fn is_valid_sha256_hex(hex: &str) -> bool {
    hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Parses and validates an `app-release-manifest.v1` JSON document.
pub fn parse_release_manifest(raw: &str) -> Result<ReleaseManifestV1, String> {
    let mut manifest: ReleaseManifestV1 =
        serde_json::from_str(raw).map_err(|e| format!("invalid manifest JSON: {e}"))?;
    if manifest.schema_version != 1 {
        return Err(format!(
            "unsupported manifest schemaVersion {}",
            manifest.schema_version
        ));
    }
    if manifest.product.trim().is_empty()
        || manifest.tag.trim().is_empty()
        || manifest.version.trim().is_empty()
        || manifest.release_url.trim().is_empty()
    {
        return Err("manifest missing required fields".to_owned());
    }
    if !is_safe_version_path_segment(&manifest.version) {
        return Err(format!(
            "manifest version '{}' is not a valid safe SemVer string",
            manifest.version
        ));
    }
    if !is_safe_http_url(&manifest.release_url) {
        return Err("manifest releaseUrl is not a safe HTTP(S) URL".to_owned());
    }
    if !manifest.homepage.is_empty() && !is_safe_http_url(&manifest.homepage) {
        return Err("manifest homepage is not a safe HTTP(S) URL".to_owned());
    }
    if !manifest.checksums_url.is_empty() && !is_safe_http_url(&manifest.checksums_url) {
        return Err("manifest checksumsUrl is not a safe HTTP(S) URL".to_owned());
    }
    manifest.assets.retain(|_, asset| {
        is_valid_asset_name(&asset.name)
            && is_safe_http_url(&asset.url)
            && is_valid_sha256_hex(&asset.sha256)
    });
    if manifest.assets.is_empty() {
        return Err("manifest contains no valid release assets".to_owned());
    }
    Ok(manifest)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PrereleaseIdent {
    Numeric(u64),
    Alpha(String),
}

impl Ord for PrereleaseIdent {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.cmp(b),
            (Self::Numeric(_), Self::Alpha(_)) => std::cmp::Ordering::Less,
            (Self::Alpha(_), Self::Numeric(_)) => std::cmp::Ordering::Greater,
            (Self::Alpha(a), Self::Alpha(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PrereleaseIdent {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    prerelease: Vec<PrereleaseIdent>,
}

impl SemVer {
    fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let stripped = trimmed
            .strip_prefix("studio-v")
            .or_else(|| trimmed.strip_prefix('v'))
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);
        let (without_build, build_str) = match stripped.split_once('+') {
            Some((before, build)) => {
                if build.is_empty() {
                    return None;
                }
                for ident in build.split('.') {
                    if ident.is_empty()
                        || !ident
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    {
                        return None;
                    }
                }
                (before, Some(build))
            }
            None => (stripped, None),
        };
        let _ = build_str;
        let (core, pre_str) = match without_build.split_once('-') {
            Some((c, p)) => {
                if p.is_empty() {
                    return None;
                }
                (c, Some(p))
            }
            None => (without_build, None),
        };

        let parse_core_num = |part: &str| -> Option<u64> {
            if part.is_empty()
                || !part.bytes().all(|b| b.is_ascii_digit())
                || (part.len() > 1 && part.starts_with('0'))
            {
                return None;
            }
            part.parse::<u64>().ok()
        };
        let mut core_parts = core.split('.');
        let major = parse_core_num(core_parts.next()?)?;
        let minor = parse_core_num(core_parts.next()?)?;
        let patch = parse_core_num(core_parts.next()?)?;
        if core_parts.next().is_some() {
            return None;
        }

        let mut prerelease = Vec::new();
        if let Some(pre) = pre_str {
            for ident in pre.split('.') {
                if ident.is_empty()
                    || !ident
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                {
                    return None;
                }
                if ident.bytes().all(|b| b.is_ascii_digit()) {
                    if ident.len() > 1 && ident.starts_with('0') {
                        return None;
                    } else if let Ok(num) = ident.parse::<u64>() {
                        prerelease.push(PrereleaseIdent::Numeric(num));
                    } else {
                        prerelease.push(PrereleaseIdent::Alpha(ident.to_owned()));
                    }
                } else {
                    prerelease.push(PrereleaseIdent::Alpha(ident.to_owned()));
                }
            }
        }

        Some(Self {
            major,
            minor,
            patch,
            prerelease,
        })
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let core_cmp =
            (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch));
        if core_cmp != std::cmp::Ordering::Equal {
            return core_cmp;
        }
        match (self.prerelease.is_empty(), other.prerelease.is_empty()) {
            (true, true) => std::cmp::Ordering::Equal,
            (true, false) => std::cmp::Ordering::Greater,
            (false, true) => std::cmp::Ordering::Less,
            (false, false) => self.prerelease.cmp(&other.prerelease),
        }
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Returns `true` when `candidate` is strictly newer than `current` under SemVer 2.0.0 rules.
#[must_use]
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    let Some(cur) = SemVer::parse(current) else {
        return false;
    };
    let Some(cand) = SemVer::parse(candidate) else {
        return false;
    };
    cand > cur
}

/// Selects the recommended downloadable artifact for `platform` and shell without cross-shell
/// or cross-architecture downgrades (returning `None` so callers fall back to `releaseUrl`).
#[must_use]
pub fn pick_platform_asset_for_shell(
    manifest: &ReleaseManifestV1,
    platform: TargetPlatform,
    prefer_macos_native: bool,
) -> Option<ReleaseAsset> {
    let keys: &[&str] = match platform {
        TargetPlatform::WindowsX64 => &["windowsX64Installer", "windowsX64Zip", "windowsX64Cli"],
        TargetPlatform::MacosArm64 if prefer_macos_native => {
            &["macosNativeArm64Dmg", "macosNativeArm64Zip"]
        }
        TargetPlatform::MacosArm64 => &["macosArm64Dmg", "macosArm64Zip"],
        TargetPlatform::MacosX64 if prefer_macos_native => {
            &["macosNativeX64Dmg", "macosNativeX64Zip"]
        }
        TargetPlatform::MacosX64 => &["macosX64Dmg", "macosX64Zip"],
        TargetPlatform::LinuxX64 => &["linuxX64AppImage", "linuxX64Cli"],
        TargetPlatform::Other => &[],
    };
    for key in keys {
        if let Some(asset) = manifest.assets.get(*key) {
            return Some(asset.clone());
        }
    }
    None
}

/// Selects the recommended downloadable artifact for `platform` (SDL3 cross-platform default).
#[must_use]
pub fn pick_platform_asset(
    manifest: &ReleaseManifestV1,
    platform: TargetPlatform,
) -> Option<ReleaseAsset> {
    pick_platform_asset_for_shell(manifest, platform, false)
}

/// Formats byte sizes cleanly into `B`, `KB`, or `MB`.
#[must_use]
pub fn format_byte_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", (bytes as f64) / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", (bytes as f64) / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

pub use saier_storage::Sha256;

/// Computes lowercase SHA-256 hex digest of an in-memory byte slice.
#[must_use]
pub fn sha256_bytes(data: &[u8]) -> String {
    Sha256::digest_hex(data)
}

/// Computes lowercase SHA-256 hex digest of a file on disk using streaming reads.
pub fn sha256_file_hex(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("open {} failed: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("read {} failed: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize_hex())
}

pub(crate) fn configure_silent_command(cmd: &mut Command) -> &mut Command {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Fetches UTF-8 text from an HTTP(S) endpoint using OS-native tooling without console popups.
pub fn fetch_url_text(url: &str) -> Result<String, String> {
    if !is_safe_http_url(url) {
        return Err(format!("refused unsafe update URL: {url}"));
    }

    #[cfg(not(target_os = "windows"))]
    {
        let mut last_err = String::from("curl unavailable");
        for bin in ["/usr/bin/curl", "curl"] {
            let mut cmd = Command::new(bin);
            configure_silent_command(&mut cmd);
            match cmd
                .args([
                    "-fsSL",
                    "--connect-timeout",
                    "8",
                    "--max-time",
                    "15",
                    "-H",
                    "Accept: application/json",
                    "--",
                    url,
                ])
                .output()
            {
                Ok(out) if out.status.success() => {
                    return String::from_utf8(out.stdout)
                        .map_err(|e| format!("response was not valid UTF-8: {e}"));
                }
                Ok(out) => {
                    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                    last_err = if stderr.is_empty() {
                        format!("{bin} exited with {}", out.status)
                    } else {
                        stderr
                    };
                }
                Err(e) => {
                    last_err = format!("{bin} spawn failed: {e}");
                }
            }
        }
        Err(last_err)
    }

    #[cfg(target_os = "windows")]
    {
        let mut curl = Command::new("curl.exe");
        configure_silent_command(&mut curl);
        let curl_err = match curl
            .args([
                "-fsSL",
                "--connect-timeout",
                "8",
                "--max-time",
                "15",
                "-H",
                "Accept: application/json",
                "--",
                url,
            ])
            .output()
        {
            Ok(out) if out.status.success() => {
                return String::from_utf8(out.stdout)
                    .map_err(|e| format!("response was not valid UTF-8: {e}"));
            }
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                if stderr.is_empty() {
                    format!("curl.exe exited with {}", out.status)
                } else {
                    stderr
                }
            }
            Err(e) => format!("curl.exe unavailable: {e}"),
        };

        let mut ps = Command::new("powershell");
        configure_silent_command(&mut ps);
        let script = "$ErrorActionPreference = 'Stop'; \
             $ProgressPreference = 'SilentlyContinue'; \
             [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false); \
             (Invoke-WebRequest -UseBasicParsing -TimeoutSec 15 -Headers @{ Accept = 'application/json' } -Uri $env:SAIER_FETCH_URL).Content";
        match ps
            .env("SAIER_FETCH_URL", url)
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .output()
        {
            Ok(out) if out.status.success() => String::from_utf8(out.stdout)
                .map_err(|e| format!("PowerShell response was not valid UTF-8: {e}")),
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                Err(if stderr.is_empty() { curl_err } else { stderr })
            }
            Err(e) => Err(format!("{curl_err}; powershell failed: {e}")),
        }
    }
}

fn url_expects_prerelease(url: &str) -> bool {
    let base = url.split(['?', '#']).next().unwrap_or(url);
    base.ends_with("-prerelease.json")
}

pub(crate) fn fetch_manifest_with<F>(
    urls: &[String],
    enforce_stable_channel: bool,
    mut fetcher: F,
) -> Result<ReleaseManifestV1, String>
where
    F: FnMut(&str) -> Result<String, String>,
{
    if urls.is_empty() {
        return Err("no update manifest URLs configured".to_owned());
    }
    let mut last_err = String::from("no manifest URL succeeded");
    for url in urls {
        if !is_safe_http_url(url) {
            last_err = format!("refused unsafe update URL: {url}");
            continue;
        }
        let allow_prerelease = !enforce_stable_channel || url_expects_prerelease(url);
        let result = fetcher(url)
            .and_then(|raw| parse_release_manifest(&raw))
            .and_then(|manifest| {
                if !allow_prerelease && manifest.prerelease {
                    Err("manifest is marked prerelease on a stable channel".to_owned())
                } else {
                    Ok(manifest)
                }
            });
        match result {
            Ok(manifest) => return Ok(manifest),
            Err(err) => last_err = err,
        }
    }
    Err(last_err)
}

/// Fetches and validates the first reachable release manifest from `urls`.
pub fn fetch_manifest(urls: &[String]) -> Result<ReleaseManifestV1, String> {
    let enforce_stable_channel = is_default_manifest_url_list(urls);
    fetch_manifest_with(urls, enforce_stable_channel, fetch_url_text)
}

pub(crate) fn download_url_to_path_with_timeout(
    url: &str,
    dest: &Path,
    max_time_secs: u64,
) -> Result<(), String> {
    if !is_safe_http_url(url) {
        return Err(format!("refused unsafe download URL: {url}"));
    }
    let max_time_str = max_time_secs.max(15).to_string();
    #[cfg(not(target_os = "windows"))]
    {
        let mut last_err = String::from("curl unavailable");
        for bin in ["/usr/bin/curl", "curl"] {
            let mut cmd = Command::new(bin);
            configure_silent_command(&mut cmd);
            match cmd
                .args([
                    "-fsSL",
                    "--connect-timeout",
                    "10",
                    "--max-time",
                    &max_time_str,
                    "-o",
                ])
                .arg(dest)
                .args(["--", url])
                .output()
            {
                Ok(out) if out.status.success() => return Ok(()),
                Ok(out) => {
                    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                    last_err = if stderr.is_empty() {
                        format!("{bin} exited with {}", out.status)
                    } else {
                        stderr
                    };
                }
                Err(e) => last_err = format!("{bin} spawn failed: {e}"),
            }
        }
        Err(last_err)
    }

    #[cfg(target_os = "windows")]
    {
        let mut curl = Command::new("curl.exe");
        configure_silent_command(&mut curl);
        let curl_err = match curl
            .args([
                "-fsSL",
                "--connect-timeout",
                "10",
                "--max-time",
                &max_time_str,
                "-o",
            ])
            .arg(dest)
            .args(["--", url])
            .output()
        {
            Ok(out) if out.status.success() => return Ok(()),
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                if stderr.is_empty() {
                    format!("curl.exe exited with {}", out.status)
                } else {
                    stderr
                }
            }
            Err(e) => format!("curl.exe unavailable: {e}"),
        };

        let mut ps = Command::new("powershell");
        configure_silent_command(&mut ps);
        let script = "$ErrorActionPreference = 'Stop'; \
             $ProgressPreference = 'SilentlyContinue'; \
             Invoke-WebRequest -UseBasicParsing -TimeoutSec ([int]$env:SAIER_FETCH_TIMEOUT) -Uri $env:SAIER_FETCH_URL -OutFile $env:SAIER_FETCH_DEST";
        match ps
            .env("SAIER_FETCH_URL", url)
            .env("SAIER_FETCH_DEST", dest)
            .env("SAIER_FETCH_TIMEOUT", &max_time_str)
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .output()
        {
            Ok(out) if out.status.success() => Ok(()),
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                Err(if stderr.is_empty() { curl_err } else { stderr })
            }
            Err(e) => Err(format!("{curl_err}; powershell failed: {e}")),
        }
    }
}

#[cfg(any(target_os = "macos", test))]
fn parse_codesign_team_id(output: &str) -> Option<String> {
    for line in output.lines() {
        if let Some(rest) = line.strip_prefix("TeamIdentifier=") {
            let trimmed = rest.trim();
            if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("not set") {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Debug, PartialEq, Eq)]
enum RunningAppSigningState {
    DeveloperId(String),
    AdHocOrUnsigned,
}

#[cfg(any(target_os = "macos", test))]
fn classify_codesign_output(success: bool, output: &str) -> Result<RunningAppSigningState, String> {
    if !success {
        if output
            .to_ascii_lowercase()
            .contains("code object is not signed at all")
        {
            return Ok(RunningAppSigningState::AdHocOrUnsigned);
        }
        return Err(format!(
            "failed to inspect running app code signature: {}",
            output.trim()
        ));
    }
    if let Some(team) = parse_codesign_team_id(output) {
        return Ok(RunningAppSigningState::DeveloperId(team));
    }
    let has_adhoc_marker = output.lines().any(|line| {
        line.trim().eq_ignore_ascii_case("Signature=adhoc")
            || line.trim().eq_ignore_ascii_case("TeamIdentifier=not set")
    });
    if has_adhoc_marker {
        return Ok(RunningAppSigningState::AdHocOrUnsigned);
    }
    Err("unable to determine running app Developer ID or ad-hoc signing status".to_owned())
}

#[cfg(target_os = "macos")]
fn codesign_team_id_for_path(path: &Path) -> Option<String> {
    let out = Command::new("/usr/bin/codesign")
        .args(["-dvv"])
        .arg(path)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    // codesign prints signature metadata to stderr.
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    parse_codesign_team_id(&text)
}

#[cfg(target_os = "macos")]
fn inspect_running_app_signing_state() -> Result<RunningAppSigningState, String> {
    let current_exe =
        std::env::current_exe().map_err(|e| format!("failed to locate running executable: {e}"))?;
    let out = Command::new("/usr/bin/codesign")
        .args(["-dvv"])
        .arg(&current_exe)
        .output()
        .map_err(|e| format!("failed to invoke codesign for running app: {e}"))?;
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    classify_codesign_output(out.status.success(), &text)
}

/// On Developer-ID-signed macOS builds, verifies that a downloaded `.dmg` or `.zip` matches the
/// running app's Apple Team ID, contains no unexpected zip payloads, and passes Gatekeeper assessment.
fn verify_downloaded_artifact_publisher(path: &Path, asset_name: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let expected_team = match inspect_running_app_signing_state()? {
            RunningAppSigningState::AdHocOrUnsigned => {
                // Positively confirmed ad-hoc / unsigned local or MVP build: SHA-256 verification only.
                return Ok(());
            }
            RunningAppSigningState::DeveloperId(team) => team,
        };
        let lower_name = asset_name.to_ascii_lowercase();
        if lower_name.ends_with(".dmg") {
            let verify_out = Command::new("/usr/bin/codesign")
                .args(["--verify", "--verbose=2"])
                .arg(path)
                .output()
                .map_err(|e| format!("failed to run codesign verify: {e}"))?;
            if !verify_out.status.success() {
                return Err("downloaded DMG failed Apple code signature verification".to_owned());
            }
            let Some(actual_team) = codesign_team_id_for_path(path) else {
                return Err(
                    "downloaded DMG is missing a Developer ID TeamIdentifier signature".to_owned(),
                );
            };
            if actual_team != expected_team {
                return Err(format!(
                    "downloaded DMG TeamIdentifier '{actual_team}' does not match app publisher '{expected_team}'"
                ));
            }
            let spctl_out = Command::new("/usr/sbin/spctl")
                .args([
                    "--assess",
                    "--type",
                    "open",
                    "--context",
                    "context:primary-signature",
                ])
                .arg(path)
                .output()
                .map_err(|e| format!("failed to run spctl assessment: {e}"))?;
            if !spctl_out.status.success() {
                return Err(
                    "downloaded DMG failed macOS Gatekeeper / notarization assessment".to_owned(),
                );
            }
        } else if lower_name.ends_with(".zip") {
            let seq = DOWNLOAD_STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
            let verify_dir =
                std::env::temp_dir().join(format!("saier-verify-zip-{}-{seq}", std::process::id()));
            let _ = fs::remove_dir_all(&verify_dir);
            fs::create_dir_all(&verify_dir)
                .map_err(|e| format!("failed to create zip verification dir: {e}"))?;
            let verify_res = (|| -> Result<(), String> {
                let ditto_out = Command::new("/usr/bin/ditto")
                    .args(["-x", "-k"])
                    .arg(path)
                    .arg(&verify_dir)
                    .output()
                    .map_err(|e| format!("failed to extract zip for signature check: {e}"))?;
                if !ditto_out.status.success() {
                    return Err("failed to extract downloaded zip for verification".to_owned());
                }
                let entries: Vec<PathBuf> = fs::read_dir(&verify_dir)
                    .map_err(|e| format!("read zip verify dir failed: {e}"))?
                    .filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|p| {
                        p.file_name()
                            .and_then(|n| n.to_str())
                            .is_none_or(|n| n != "__MACOSX")
                    })
                    .collect();
                if entries.len() != 1 {
                    return Err(format!(
                        "downloaded zip must contain exactly one .app bundle (found {} top-level entries)",
                        entries.len()
                    ));
                }
                let app_bundle = &entries[0];
                if !app_bundle.is_dir()
                    || !app_bundle
                        .extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
                {
                    return Err("downloaded zip top-level entry is not a .app bundle".to_owned());
                }
                let verify_out = Command::new("/usr/bin/codesign")
                    .args(["--verify", "--deep", "--strict", "--verbose=2"])
                    .arg(app_bundle)
                    .output()
                    .map_err(|e| format!("failed to run codesign verify: {e}"))?;
                if !verify_out.status.success() {
                    return Err(
                        "downloaded app bundle failed Apple code signature verification".to_owned(),
                    );
                }
                let Some(actual_team) = codesign_team_id_for_path(app_bundle) else {
                    return Err(
                        "downloaded app bundle is missing a Developer ID TeamIdentifier".to_owned(),
                    );
                };
                if actual_team != expected_team {
                    return Err(format!(
                        "downloaded app TeamIdentifier '{actual_team}' does not match app publisher '{expected_team}'"
                    ));
                }
                let spctl_out = Command::new("/usr/sbin/spctl")
                    .args(["--assess", "--type", "exec"])
                    .arg(app_bundle)
                    .output()
                    .map_err(|e| format!("failed to run spctl assessment: {e}"))?;
                if !spctl_out.status.success() {
                    return Err(
                        "downloaded app bundle failed macOS Gatekeeper / notarization assessment"
                            .to_owned(),
                    );
                }
                Ok(())
            })();
            let _ = fs::remove_dir_all(&verify_dir);
            verify_res?;
        } else {
            return Err(format!(
                "refused unsupported macOS update artifact format '{asset_name}'"
            ));
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (path, asset_name);
    }
    Ok(())
}

/// Downloads `asset` into `dest_dir` and verifies its SHA-256 digest (and macOS publisher
/// signature when running a Developer-ID-signed build) before returning the final path.
pub fn download_and_verify_asset(asset: &ReleaseAsset, dest_dir: &Path) -> Result<PathBuf, String> {
    download_and_verify_asset_inner(asset, dest_dir, None)
}

pub(crate) fn download_and_verify_asset_with_progress(
    asset: &ReleaseAsset,
    dest_dir: &Path,
    report: impl Fn(DownloadProgress) + Sync,
) -> Result<PathBuf, String> {
    download_and_verify_asset_inner(asset, dest_dir, Some(&report))
}

fn download_and_verify_asset_inner(
    asset: &ReleaseAsset,
    dest_dir: &Path,
    report: Option<&(dyn Fn(DownloadProgress) + Sync)>,
) -> Result<PathBuf, String> {
    if !is_valid_asset_name(&asset.name) {
        return Err(format!("invalid release asset filename '{}'", asset.name));
    }
    if !is_safe_http_url(&asset.url) {
        return Err(format!("refused unsafe asset URL '{}'", asset.url));
    }
    if !is_valid_sha256_hex(&asset.sha256) {
        return Err("invalid asset SHA-256 digest in manifest".to_owned());
    }

    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("create updates dir {} failed: {e}", dest_dir.display()))?;

    let final_path = dest_dir.join(&asset.name);
    if final_path.is_file() {
        if let Some(report) = report {
            report(DownloadProgress::Verifying);
        }
        if let Ok(existing_hash) = sha256_file_hex(&final_path) {
            if existing_hash == asset.sha256
                && verify_downloaded_artifact_publisher(&final_path, &asset.name).is_ok()
            {
                return Ok(final_path);
            }
        }
    }

    let seq = DOWNLOAD_STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
    let part_path = dest_dir.join(format!(".part.{}.{seq}.{}", std::process::id(), asset.name));
    let _ = fs::remove_file(&part_path);

    let download = if let Some(report) = report {
        report(DownloadProgress::Transferring(0));
        // The platform downloader writes directly to the staging file. Sample its length
        // off the UI thread so the same progress reporting works for curl and PowerShell.
        std::thread::scope(|scope| {
            let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
            let stage = part_path.as_path();
            let _ = std::thread::Builder::new()
                .name("saier-update-progress".to_owned())
                .spawn_scoped(scope, move || {
                    let mut last_bytes = 0;
                    while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
                        done_rx.recv_timeout(Duration::from_millis(250))
                    {
                        let bytes = fs::metadata(stage).map_or(0, |metadata| metadata.len());
                        if bytes != last_bytes {
                            last_bytes = bytes;
                            report(DownloadProgress::Transferring(bytes));
                        }
                    }
                });
            let result = download_url_to_path_with_timeout(&asset.url, stage, 300);
            drop(done_tx);
            result
        })
    } else {
        download_url_to_path_with_timeout(&asset.url, &part_path, 300)
    };
    if let Err(err) = download {
        let _ = fs::remove_file(&part_path);
        return Err(err);
    }
    if let Some(report) = report {
        report(DownloadProgress::Verifying);
    }

    let actual_hash = match sha256_file_hex(&part_path) {
        Ok(h) => h,
        Err(err) => {
            let _ = fs::remove_file(&part_path);
            return Err(err);
        }
    };
    if actual_hash != asset.sha256 {
        let _ = fs::remove_file(&part_path);
        return Err(format!(
            "SHA-256 mismatch for {}: expected {}, got {actual_hash}",
            asset.name, asset.sha256
        ));
    }

    if let Err(err) = verify_downloaded_artifact_publisher(&part_path, &asset.name) {
        let _ = fs::remove_file(&part_path);
        return Err(err);
    }

    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&part_path, &final_path).map_err(|e| {
        let _ = fs::remove_file(&part_path);
        format!("finalize downloaded update failed: {e}")
    })?;

    Ok(final_path)
}

/// Launches the verified installer or reveals the downloaded archive in the OS file manager.
pub fn launch_downloaded_update(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!("update package not found at {}", path.display()));
    }

    let is_exe = path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
    let is_dmg = path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("dmg"));

    #[cfg(target_os = "windows")]
    {
        if is_exe {
            Command::new(path)
                .spawn()
                .map_err(|e| format!("failed to launch installer {}: {e}", path.display()))?;
        } else {
            let _ = is_dmg;
            Command::new("explorer.exe")
                .arg(format!("/select,{}", path.display()))
                .spawn()
                .map_err(|e| format!("failed to open Explorer for {}: {e}", path.display()))?;
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        let _ = is_exe;
        if is_dmg {
            Command::new("/usr/bin/open")
                .arg(path)
                .spawn()
                .map_err(|e| format!("failed to open disk image {}: {e}", path.display()))?;
        } else {
            Command::new("/usr/bin/open")
                .arg("-R")
                .arg(path)
                .spawn()
                .map_err(|e| format!("failed to reveal update in Finder: {e}"))?;
        }
        Ok(())
    }

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let _ = (is_exe, is_dmg);
        Command::new("xdg-open")
            .arg(path.parent().unwrap_or(path))
            .spawn()
            .map_err(|e| format!("failed to open download folder: {e}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_SHA256: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn sample_manifest_json() -> String {
        format!(
            r#"{{
  "schemaVersion": 1,
  "product": "Saier Studio",
  "tag": "studio-v0.2.0",
  "version": "0.2.0",
  "prerelease": false,
  "publishedAt": "2026-12-08T00:00:00Z",
  "homepage": "https://www.yunle.fun/apps/saier",
  "releaseUrl": "https://github.com/YunYouJun/saier/releases/tag/studio-v0.2.0",
  "checksumsUrl": "https://github.com/YunYouJun/saier/releases/download/studio-v0.2.0/SHA256SUMS.txt",
  "assets": {{
    "windowsX64Installer": {{
      "name": "Saier-Studio-windows-x86_64-setup.exe",
      "url": "https://github.com/YunYouJun/saier/releases/download/studio-v0.2.0/Saier-Studio-windows-x86_64-setup.exe",
      "size": 12345678,
      "sha256": "{SAMPLE_SHA256}"
    }},
    "macosArm64Dmg": {{
      "name": "Saier-Studio-macos-arm64.dmg",
      "url": "https://github.com/YunYouJun/saier/releases/download/studio-v0.2.0/Saier-Studio-macos-arm64.dmg",
      "size": 23456789,
      "sha256": "{SAMPLE_SHA256}"
    }},
    "badTraversalAsset": {{
      "name": "../evil.exe",
      "url": "https://github.com/YunYouJun/saier/releases/download/studio-v0.2.0/evil.exe",
      "size": 100,
      "sha256": "{SAMPLE_SHA256}"
    }},
    "badSchemeAsset": {{
      "name": "insecure.exe",
      "url": "http://example.com/insecure.exe",
      "size": 100,
      "sha256": "{SAMPLE_SHA256}"
    }},
    "badHashAsset": {{
      "name": "badhash.exe",
      "url": "https://github.com/YunYouJun/saier/releases/download/studio-v0.2.0/badhash.exe",
      "size": 100,
      "sha256": "not-a-valid-sha256"
    }}
  }}
}}"#
        )
    }

    #[test]
    fn semver_comparison_handles_prefixes_and_prereleases() {
        assert!(is_newer_version("0.1.0", "0.2.0"));
        assert!(is_newer_version("studio-v0.1.0", "v0.1.1"));
        assert!(is_newer_version("0.2.0-beta.1", "0.2.0"));
        assert!(is_newer_version("0.2.0-alpha.1", "0.2.0-beta.1"));
        assert!(is_newer_version("0.2.0-beta.2", "0.2.0-beta.10"));
        assert!(!is_newer_version("0.2.0", "0.2.0"));
        assert!(!is_newer_version("0.2.0", "0.2.0-beta.1"));
        assert!(!is_newer_version("0.2.0", "0.1.9"));
        assert!(!is_newer_version("0.1.0", "not-a-version"));
    }

    #[test]
    fn manifest_parsing_validates_fields_and_filters_unsafe_assets() {
        let parsed = parse_release_manifest(&sample_manifest_json()).expect("valid manifest");
        assert_eq!(parsed.version, "0.2.0");
        assert!(parsed.assets.contains_key("windowsX64Installer"));
        assert!(parsed.assets.contains_key("macosArm64Dmg"));
        assert!(!parsed.assets.contains_key("badTraversalAsset"));
        assert!(!parsed.assets.contains_key("badSchemeAsset"));
        assert!(!parsed.assets.contains_key("badHashAsset"));

        let win_asset = pick_platform_asset(&parsed, TargetPlatform::WindowsX64).unwrap();
        assert_eq!(win_asset.name, "Saier-Studio-windows-x86_64-setup.exe");
        let mac_asset = pick_platform_asset(&parsed, TargetPlatform::MacosArm64).unwrap();
        assert_eq!(mac_asset.name, "Saier-Studio-macos-arm64.dmg");
        assert!(pick_platform_asset(&parsed, TargetPlatform::Other).is_none());

        let mut with_native = parsed.clone();
        with_native.assets.insert(
            "macosNativeArm64Dmg".to_owned(),
            ReleaseAsset {
                name: "Saier-Native-macos-arm64.dmg".to_owned(),
                url: "https://dl.yunle.fun/saier/studio-v0.2.0/Saier-Native-macos-arm64.dmg"
                    .to_owned(),
                size: 11_000_000,
                sha256: "b".repeat(64),
            },
        );
        let native_mac =
            pick_platform_asset_for_shell(&with_native, TargetPlatform::MacosArm64, true).unwrap();
        assert_eq!(native_mac.name, "Saier-Native-macos-arm64.dmg");
        let sdl_mac =
            pick_platform_asset_for_shell(&with_native, TargetPlatform::MacosArm64, false).unwrap();
        assert_eq!(sdl_mac.name, "Saier-Studio-macos-arm64.dmg");
        // Native macOS shell must never downgrade to the SDL3 bundle in-place.
        assert!(pick_platform_asset_for_shell(&parsed, TargetPlatform::MacosArm64, true).is_none());
        // Intel macOS must never be offered an arm64 binary.
        assert!(
            pick_platform_asset_for_shell(&with_native, TargetPlatform::MacosX64, true).is_none()
        );
        assert!(
            pick_platform_asset_for_shell(&with_native, TargetPlatform::MacosX64, false).is_none()
        );

        // Manifest version must be a strict single-segment SemVer (reject path traversal / bad build metadata).
        assert!(is_safe_version_path_segment("0.2.0"));
        assert!(is_safe_version_path_segment("0.2.0-rc.1+build.42"));
        assert!(!is_safe_version_path_segment("0.2.0+../../evil"));
        assert!(!is_safe_version_path_segment("01.2.0"));
        assert!(!is_safe_version_path_segment("0.2.0-01"));
        assert!(!is_safe_version_path_segment("../0.2.0"));
        assert!(!is_safe_version_path_segment("0.2.0/evil"));
        let traversal_version = sample_manifest_json().replace(
            "\"version\": \"0.2.0\"",
            "\"version\": \"0.2.0+../../evil\"",
        );
        assert!(parse_release_manifest(&traversal_version).is_err());

        assert_eq!(
            parse_codesign_team_id(
                "Authority=Developer ID Application: Test\nTeamIdentifier=ABC123DEF4\n"
            ),
            Some("ABC123DEF4".to_owned())
        );
        assert_eq!(parse_codesign_team_id("TeamIdentifier=not set\n"), None);
        assert_eq!(
            classify_codesign_output(true, "TeamIdentifier=ABC123DEF4\n"),
            Ok(RunningAppSigningState::DeveloperId("ABC123DEF4".to_owned()))
        );
        assert_eq!(
            classify_codesign_output(true, "Signature=adhoc\nTeamIdentifier=not set\n"),
            Ok(RunningAppSigningState::AdHocOrUnsigned)
        );
        assert_eq!(
            classify_codesign_output(false, "/tmp/app: code object is not signed at all\n"),
            Ok(RunningAppSigningState::AdHocOrUnsigned)
        );
        assert!(classify_codesign_output(false, "codesign: permission denied").is_err());
        assert!(classify_codesign_output(true, "Format=Mach-O thin\n").is_err());

        let wrong_schema =
            sample_manifest_json().replace("\"schemaVersion\": 1", "\"schemaVersion\": 2");
        assert!(parse_release_manifest(&wrong_schema).is_err());

        let unsafe_release_url = sample_manifest_json().replace(
            "https://github.com/YunYouJun/saier/releases/tag/studio-v0.2.0",
            "file:///etc/passwd",
        );
        assert!(parse_release_manifest(&unsafe_release_url).is_err());
    }

    #[test]
    fn sha256_matches_nist_vectors_and_streams_files() {
        assert_eq!(
            sha256_bytes(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_bytes(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );

        let dir = std::env::temp_dir().join(format!("saier_sha256_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let file_path = dir.join("payload.bin");
        let payload = vec![b'S'; 150_000];
        fs::write(&file_path, &payload).unwrap();
        assert_eq!(sha256_file_hex(&file_path).unwrap(), sha256_bytes(&payload));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_reports_partial_bytes_before_verification() {
        use std::io::Write;
        use std::net::TcpListener;
        use std::sync::mpsc;
        use std::time::Instant;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let chunk = [b'S'; 64 * 1024];
        let mut payload = chunk.to_vec();
        payload.extend_from_slice(&chunk);
        let asset = ReleaseAsset {
            name: "fixture.bin".into(),
            url: format!("http://{}/fixture.bin", listener.local_addr().unwrap()),
            size: payload.len() as u64,
            sha256: sha256_bytes(&payload),
        };
        let dir =
            std::env::temp_dir().join(format!("saier_update_progress_{}", std::process::id()));
        let (partial_tx, partial_rx) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < deadline, "download request timed out");
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(err) => panic!("accept update request: {err}"),
                }
            };
            // Accepted connections can inherit nonblocking mode from the listener on Windows.
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            stream
                .set_write_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = [0; 4096];
            assert!(stream.read(&mut request).unwrap() > 0);
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                2 * chunk.len()
            )
            .unwrap();
            stream.write_all(&chunk).unwrap();
            let observed = partial_rx.recv_timeout(Duration::from_secs(5));
            stream.write_all(&chunk).unwrap();
            observed
        });
        let (verification_tx, verification_rx) = mpsc::channel();
        let result =
            download_and_verify_asset_with_progress(&asset, &dir, |progress| match progress {
                DownloadProgress::Transferring(bytes) if (1..asset.size).contains(&bytes) => {
                    let _ = partial_tx.send(bytes);
                }
                DownloadProgress::Verifying => {
                    let _ = verification_tx.send(());
                }
                DownloadProgress::Transferring(_) => {}
            });
        let checksum = result.as_ref().ok().map(|path| sha256_file_hex(path));
        let _ = fs::remove_dir_all(&dir);

        assert!(
            server.join().unwrap().is_ok(),
            "no partial progress reported"
        );
        assert!(verification_rx.try_recv().is_ok());
        assert_eq!(checksum, Some(Ok(asset.sha256)));
    }

    #[test]
    fn byte_size_formatting_is_human_readable() {
        assert_eq!(format_byte_size(512), "512 B");
        assert_eq!(format_byte_size(2048), "2.0 KB");
        assert_eq!(format_byte_size(10 * 1024 * 1024), "10.0 MB");
    }

    #[test]
    fn default_manifest_urls_follow_priority_order_and_pass_safety_check() {
        assert_eq!(
            DEFAULT_MANIFEST_URLS,
            &[
                "https://dl.yunle.fun/saier/studio-latest.json",
                "https://cdn.jsdelivr.net/gh/YunYouJun/saier@release-meta/studio-latest.json",
                "https://raw.githubusercontent.com/YunYouJun/saier/release-meta/studio-latest.json",
            ]
        );
        for url in DEFAULT_MANIFEST_URLS {
            assert!(is_safe_http_url(url), "expected safe URL: {url}");
        }
        assert!(is_safe_http_url("http://127.0.0.1:8080/studio-latest.json"));
        assert!(is_safe_http_url("http://localhost:3000/studio-latest.json"));
        assert!(!is_safe_http_url("javascript:alert(1)"));
        assert!(!is_safe_http_url("data:text/plain,hello"));
        assert!(!is_safe_http_url(
            "http://dl.yunle.fun/saier/studio-latest.json"
        ));
        assert!(!is_safe_http_url(
            "https://dl.yunle.fun/saier/studio latest.json"
        ));
    }

    #[test]
    fn parse_release_manifest_rejects_empty_assets_and_unsafe_urls() {
        let empty_assets = r#"{
  "schemaVersion": 1,
  "product": "Saier Studio",
  "tag": "studio-v0.2.0",
  "version": "0.2.0",
  "prerelease": false,
  "publishedAt": "2026-12-08T00:00:00Z",
  "homepage": "https://www.yunle.fun/apps/saier",
  "releaseUrl": "https://github.com/YunYouJun/saier/releases/tag/studio-v0.2.0",
  "checksumsUrl": "https://github.com/YunYouJun/saier/releases/download/studio-v0.2.0/SHA256SUMS.txt",
  "assets": {}
}"#;
        assert!(parse_release_manifest(empty_assets).is_err());

        let only_unsafe_assets = format!(
            r#"{{
  "schemaVersion": 1,
  "product": "Saier Studio",
  "tag": "studio-v0.2.0",
  "version": "0.2.0",
  "prerelease": false,
  "publishedAt": "2026-12-08T00:00:00Z",
  "homepage": "https://www.yunle.fun/apps/saier",
  "releaseUrl": "https://github.com/YunYouJun/saier/releases/tag/studio-v0.2.0",
  "checksumsUrl": "https://github.com/YunYouJun/saier/releases/download/studio-v0.2.0/SHA256SUMS.txt",
  "assets": {{
    "jsAsset": {{
      "name": "Saier.exe",
      "url": "javascript:alert(1)",
      "size": 100,
      "sha256": "{SAMPLE_SHA256}"
    }},
    "httpAsset": {{
      "name": "Saier.dmg",
      "url": "http://example.com/Saier.dmg",
      "size": 100,
      "sha256": "{SAMPLE_SHA256}"
    }}
  }}
}}"#
        );
        assert!(parse_release_manifest(&only_unsafe_assets).is_err());

        let js_homepage = sample_manifest_json()
            .replace("https://www.yunle.fun/apps/saier", "javascript:alert(1)");
        assert!(parse_release_manifest(&js_homepage).is_err());

        let http_checksums = sample_manifest_json().replace(
            "https://github.com/YunYouJun/saier/releases/download/studio-v0.2.0/SHA256SUMS.txt",
            "http://example.com/SHA256SUMS.txt",
        );
        assert!(parse_release_manifest(&http_checksums).is_err());
    }

    #[test]
    fn fetch_manifest_with_falls_back_on_corrupt_empty_and_prerelease_contamination() {
        let urls: Vec<String> = DEFAULT_MANIFEST_URLS
            .iter()
            .map(|s| (*s).to_owned())
            .collect();

        let empty_assets_json = r#"{
  "schemaVersion": 1,
  "product": "Saier Studio",
  "tag": "studio-v0.2.0",
  "version": "0.2.0",
  "prerelease": false,
  "publishedAt": "2026-12-08T00:00:00Z",
  "homepage": "https://www.yunle.fun/apps/saier",
  "releaseUrl": "https://github.com/YunYouJun/saier/releases/tag/studio-v0.2.0",
  "checksumsUrl": "https://github.com/YunYouJun/saier/releases/download/studio-v0.2.0/SHA256SUMS.txt",
  "assets": {}
}"#
        .to_owned();

        let mut queried = Vec::new();
        let res = fetch_manifest_with(&urls, true, |url| {
            queried.push(url.to_owned());
            if url.contains("dl.yunle.fun") {
                Ok("{corrupt-json".to_owned())
            } else if url.contains("cdn.jsdelivr.net") {
                Ok(empty_assets_json.clone())
            } else {
                Ok(sample_manifest_json())
            }
        })
        .expect("should fall back to third URL");
        assert_eq!(res.version, "0.2.0");
        assert_eq!(queried, urls);

        let prerelease_contaminated =
            sample_manifest_json().replace("\"prerelease\": false", "\"prerelease\": true");
        let mut queried_pre = Vec::new();
        let res_pre = fetch_manifest_with(&urls, true, |url| {
            queried_pre.push(url.to_owned());
            if url.contains("dl.yunle.fun") {
                Ok(prerelease_contaminated.clone())
            } else {
                Ok(sample_manifest_json())
            }
        })
        .expect("should reject prerelease on stable URL and fall back");
        assert!(!res_pre.prerelease);
        assert_eq!(queried_pre, urls[..2]);

        let prerelease_urls = vec!["https://dl.yunle.fun/saier/studio-prerelease.json".to_owned()];
        let pre_ok = fetch_manifest_with(&prerelease_urls, true, |_| {
            Ok(prerelease_contaminated.clone())
        })
        .expect("prerelease channel accepts prerelease manifest");
        assert!(pre_ok.prerelease);
    }

    #[test]
    fn custom_override_manifest_url_allows_prerelease_even_when_named_studio_latest() {
        let (default_urls, default_enforce_stable) = resolve_manifest_urls(None);
        assert!(default_enforce_stable);
        assert!(is_default_manifest_url_list(&default_urls));

        let prerelease_manifest = sample_manifest_json()
            .replace(
                "\"tag\": \"studio-v0.2.0\"",
                "\"tag\": \"studio-v0.2.0-rc.1\"",
            )
            .replace("\"version\": \"0.2.0\"", "\"version\": \"0.2.0-rc.1\"")
            .replace("\"prerelease\": false", "\"prerelease\": true");

        // Built-in default list still rejects prerelease on stable URLs.
        let default_err = fetch_manifest_with(&default_urls, default_enforce_stable, |_| {
            Ok(prerelease_manifest.clone())
        })
        .expect_err("default stable channel must reject prerelease manifest");
        assert!(default_err.contains("prerelease on a stable channel"));

        // Explicit SAIER_UPDATE_MANIFEST_URL override (even if filename is studio-latest.json)
        // disables stable-channel rejection so prerelease builds/snapshots can be tested.
        let custom_url =
            "https://github.com/YunYouJun/saier/releases/download/studio-v0.2.0-rc.1/studio-latest.json";
        let (custom_urls, custom_enforce_stable) = resolve_manifest_urls(Some(custom_url));
        assert!(!custom_enforce_stable);
        assert!(!is_default_manifest_url_list(&custom_urls));
        assert_eq!(custom_urls, vec![custom_url.to_owned()]);

        let custom_ok = fetch_manifest_with(&custom_urls, custom_enforce_stable, |_| {
            Ok(prerelease_manifest.clone())
        })
        .expect("explicit custom manifest URL must allow prerelease manifest");
        assert!(custom_ok.prerelease);
        assert_eq!(custom_ok.tag, "studio-v0.2.0-rc.1");
    }
}
