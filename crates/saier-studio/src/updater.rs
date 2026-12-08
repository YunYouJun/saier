use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

pub const DEFAULT_MANIFEST_URLS: &[&str] = &[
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
    Downloading(UpdateInfo),
    ReadyToInstall {
        info: UpdateInfo,
        installer_path: PathBuf,
    },
    Failed(String),
}

#[derive(Clone, Debug)]
pub enum UpdateJobEvent {
    CheckFinished {
        manual: bool,
        result: Result<ReleaseManifestV1, String>,
    },
    DownloadFinished {
        info: UpdateInfo,
        result: Result<PathBuf, String>,
    },
}

/// Returns the manifest URLs to query in priority order.
#[must_use]
pub fn manifest_urls() -> Vec<String> {
    if let Ok(custom) = std::env::var("SAIER_UPDATE_MANIFEST_URL") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return vec![trimmed.to_owned()];
        }
    }
    DEFAULT_MANIFEST_URLS
        .iter()
        .map(|s| (*s).to_owned())
        .collect()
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
        let without_build = stripped.split('+').next()?;
        let (core, pre_str) = match without_build.split_once('-') {
            Some((c, p)) => {
                if p.is_empty() {
                    return None;
                }
                (c, Some(p))
            }
            None => (without_build, None),
        };

        let mut core_parts = core.split('.');
        let major = core_parts.next()?.parse::<u64>().ok()?;
        let minor = core_parts.next()?.parse::<u64>().ok()?;
        let patch = core_parts.next()?.parse::<u64>().ok()?;
        if core_parts.next().is_some() {
            return None;
        }

        let mut prerelease = Vec::new();
        if let Some(pre) = pre_str {
            for ident in pre.split('.') {
                if ident.is_empty() {
                    return None;
                }
                if ident.bytes().all(|b| b.is_ascii_digit()) {
                    if ident.len() > 1 && ident.starts_with('0') {
                        prerelease.push(PrereleaseIdent::Alpha(ident.to_owned()));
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

/// Selects the recommended downloadable artifact for `platform`.
#[must_use]
pub fn pick_platform_asset(
    manifest: &ReleaseManifestV1,
    platform: TargetPlatform,
) -> Option<ReleaseAsset> {
    let keys: &[&str] = match platform {
        TargetPlatform::WindowsX64 => &["windowsX64Installer", "windowsX64Zip", "windowsX64Cli"],
        TargetPlatform::MacosArm64 => &["macosArm64Dmg", "macosArm64Zip"],
        TargetPlatform::MacosX64 => &["macosX64Dmg", "macosArm64Dmg", "macosArm64Zip"],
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

/// Pure-Rust FIPS 180-4 SHA-256 streaming hasher.
#[derive(Clone, Debug)]
pub struct Sha256 {
    state: [u32; 8],
    bit_len: u64,
    buffer: [u8; 64],
    buf_len: usize,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];

    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: [
                0x6a09_e667,
                0xbb67_ae85,
                0x3c6e_f372,
                0xa54f_f53a,
                0x510e_527f,
                0x9b05_688c,
                0x1f83_d9ab,
                0x5be0_cd19,
            ],
            bit_len: 0,
            buffer: [0; 64],
            buf_len: 0,
        }
    }

    pub fn update(&mut self, data: &[u8]) {
        self.bit_len = self.bit_len.wrapping_add((data.len() as u64) * 8);
        let mut idx = 0;

        if self.buf_len > 0 {
            let need = 64 - self.buf_len;
            if data.len() < need {
                self.buffer[self.buf_len..self.buf_len + data.len()].copy_from_slice(data);
                self.buf_len += data.len();
                return;
            }
            self.buffer[self.buf_len..64].copy_from_slice(&data[..need]);
            let block = self.buffer;
            self.compress(&block);
            self.buf_len = 0;
            idx = need;
        }

        while idx + 64 <= data.len() {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[idx..idx + 64]);
            self.compress(&block);
            idx += 64;
        }

        if idx < data.len() {
            let rem = data.len() - idx;
            self.buffer[..rem].copy_from_slice(&data[idx..]);
            self.buf_len = rem;
        }
    }

    #[must_use]
    pub fn finalize_hex(mut self) -> String {
        self.buffer[self.buf_len] = 0x80;
        self.buf_len += 1;

        if self.buf_len > 56 {
            self.buffer[self.buf_len..64].fill(0);
            let block = self.buffer;
            self.compress(&block);
            self.buf_len = 0;
        }

        self.buffer[self.buf_len..56].fill(0);
        self.buffer[56..64].copy_from_slice(&self.bit_len.to_be_bytes());
        let block = self.buffer;
        self.compress(&block);

        let mut hex = String::with_capacity(64);
        for word in self.state {
            for b in word.to_be_bytes() {
                const HEX: &[u8; 16] = b"0123456789abcdef";
                hex.push(HEX[(b >> 4) as usize] as char);
                hex.push(HEX[(b & 0x0f) as usize] as char);
            }
        }
        hex
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (i, slot) in w.iter_mut().enumerate().take(16) {
            let j = i * 4;
            *slot = u32::from_be_bytes([block[j], block[j + 1], block[j + 2], block[j + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for (&k_i, &w_i) in Self::K.iter().zip(w.iter()) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(k_i)
                .wrapping_add(w_i);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
        self.state[5] = self.state[5].wrapping_add(f);
        self.state[6] = self.state[6].wrapping_add(g);
        self.state[7] = self.state[7].wrapping_add(h);
    }
}

/// Computes lowercase SHA-256 hex digest of an in-memory byte slice.
#[must_use]
pub fn sha256_bytes(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize_hex()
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

/// Fetches and validates the first reachable release manifest from `urls`.
pub fn fetch_manifest(urls: &[String]) -> Result<ReleaseManifestV1, String> {
    if urls.is_empty() {
        return Err("no update manifest URLs configured".to_owned());
    }
    let mut last_err = String::from("no manifest URL succeeded");
    for url in urls {
        match fetch_url_text(url).and_then(|raw| parse_release_manifest(&raw)) {
            Ok(manifest) => return Ok(manifest),
            Err(err) => last_err = err,
        }
    }
    Err(last_err)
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

fn download_url_to_path(url: &str, dest: &Path) -> Result<(), String> {
    download_url_to_path_with_timeout(url, dest, 300)
}

/// Downloads `asset` into `dest_dir` and verifies its SHA-256 digest before returning the final path.
pub fn download_and_verify_asset(asset: &ReleaseAsset, dest_dir: &Path) -> Result<PathBuf, String> {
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
        if let Ok(existing_hash) = sha256_file_hex(&final_path) {
            if existing_hash == asset.sha256 {
                return Ok(final_path);
            }
        }
    }

    let part_path = dest_dir.join(format!("{}.part", asset.name));
    let _ = fs::remove_file(&part_path);

    if let Err(err) = download_url_to_path(&asset.url, &part_path) {
        let _ = fs::remove_file(&part_path);
        return Err(err);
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
    fn byte_size_formatting_is_human_readable() {
        assert_eq!(format_byte_size(512), "512 B");
        assert_eq!(format_byte_size(2048), "2.0 KB");
        assert_eq!(format_byte_size(10 * 1024 * 1024), "10.0 MB");
    }
}
