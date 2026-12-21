//! Lightweight diagnostics snapshot, stylus/mouse input trace ring buffer, runtime error/warning
//! log ring buffer with rotating log file, local panic/shell crash capture, privacy redaction,
//! Support `schema: 2` bundle builder, diagnostic bundle export, and Support/GitHub URL builders.

use std::backtrace::Backtrace;
use std::borrow::Cow;
use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::app_version;
use crate::prefs::app_data_dir;
use crate::stylus_backend::StylusRuntimeInfo;
use crate::updater::is_safe_http_url;

/// Canonical YunLeFun Support origin.
pub const SUPPORT_ORIGIN: &str = "https://support.yunle.fun";
/// Registered product slug for 云绘 Saier in YunLeFun Support.
pub const SUPPORT_PRODUCT_ID: &str = "saier";
/// Support contact / ticket submission web URL.
pub const SUPPORT_CONTACT_URL: &str = "https://support.yunle.fun/contact";
/// GitHub new-issue URL (legacy fallback / developer reference).
pub const GITHUB_ISSUES_NEW_URL: &str = "https://github.com/YunYouJun/saier/issues/new";
/// Maximum number of recent pointer/stylus events kept in memory.
pub const INPUT_TRACE_CAPACITY: usize = 512;
/// Maximum number of recent runtime log entries kept in memory.
pub const APP_LOG_CAPACITY: usize = 200;
/// Maximum size in bytes of `logs/saier-studio.log` before rotating to `.1.log`.
pub const MAX_LOG_FILE_BYTES: u64 = 512 * 1024;
/// Maximum serialized byte size of a Support `schema: 2` diagnostic attachment (leaves headroom under 64 KiB server cap).
pub const MAX_SUPPORT_DIAGNOSTICS_BYTES: usize = 60_000;
/// Maximum number of retained `crash-*.log` files in the crashes directory.
pub const MAX_CRASH_REPORTS: usize = 10;
/// Safe URL length cap (under Windows shell / `rundll32` URL limits).
pub const MAX_ISSUE_URL_LEN: usize = 1900;

const UNSEEN_MARKER_FILE: &str = "last_unseen_crash.txt";
const APP_LOG_FILE: &str = "saier-studio.log";
const APP_LOG_BACKUP_FILE: &str = "saier-studio.1.log";

/// Severity level for structured runtime diagnostics logs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppLogLevel {
    Info,
    Warn,
    Error,
    Fatal,
}

impl AppLogLevel {
    /// Parses a case-insensitive log level string, defaulting to `Info`.
    #[must_use]
    pub fn from_label(label: &str) -> Self {
        match label.trim().to_ascii_lowercase().as_str() {
            "warn" | "warning" => Self::Warn,
            "error" | "err" => Self::Error,
            "fatal" | "critical" | "panic" => Self::Fatal,
            _ => Self::Info,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
            Self::Fatal => "fatal",
        }
    }
}

/// Redacted runtime log entry retained in memory and persisted to `logs/saier-studio.log`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppLogEntry {
    pub time: u64,
    pub level: AppLogLevel,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub message: String,
}

/// Display, DPI scaling, and GPU backend metadata recorded by the desktop shell.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RuntimeDisplayInfo {
    pub window_logical_size: [u32; 2],
    pub window_pixel_size: [u32; 2],
    pub scale_factor: f32,
    pub gpu_backend: String,
    pub gpu_adapter: String,
}

impl Default for RuntimeDisplayInfo {
    fn default() -> Self {
        Self {
            window_logical_size: [0, 0],
            window_pixel_size: [0, 0],
            scale_factor: 1.0,
            gpu_backend: "unknown".to_owned(),
            gpu_adapter: "unknown".to_owned(),
        }
    }
}

/// Single pointer/stylus/modifier trace sample stored in the diagnostic ring buffer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InputTraceEntry {
    pub t_ms: u64,
    pub kind: Cow<'static, str>,
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
    pub flags: Cow<'static, str>,
    pub outcome: Cow<'static, str>,
}

/// Canvas, active brush, and performance state captured into a diagnostic snapshot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CanvasDiagnosticState {
    pub canvas_size: [u32; 2],
    pub zoom: f32,
    pub pan: [f32; 2],
    pub rotation_deg: f32,
    pub flip_h: bool,
    pub tool: String,
    pub brush_radius: f32,
    pub stabilizer_label: String,
    pub layer_count: usize,
    pub fps: f32,
    pub p95_frame_ms: f32,
    pub shift_held: bool,
    pub drawing_active: bool,
}

/// Complete diagnostic snapshot exported for debugging or Support bug reports.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticSnapshot {
    pub app_version: String,
    pub os: String,
    pub arch: String,
    pub locale: String,
    pub timestamp_unix_secs: u64,
    pub display: RuntimeDisplayInfo,
    #[serde(default)]
    pub stylus: StylusRuntimeInfo,
    pub canvas: CanvasDiagnosticState,
    pub latest_crash_summary: Option<String>,
    pub recent_input_events: Vec<InputTraceEntry>,
    #[serde(default)]
    pub recent_logs: Vec<AppLogEntry>,
}

/// Unacknowledged crash log discovered on startup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingCrashReport {
    pub path: PathBuf,
    pub summary: String,
}

#[derive(Serialize)]
struct ExportedDiagnosticBundle<'a> {
    snapshot: &'a DiagnosticSnapshot,
    latest_crash_report: Option<&'a str>,
}

struct GlobalTelemetry {
    display: RuntimeDisplayInfo,
    stylus: StylusRuntimeInfo,
    input_trace: VecDeque<InputTraceEntry>,
    app_logs: VecDeque<AppLogEntry>,
}

impl Default for GlobalTelemetry {
    fn default() -> Self {
        Self {
            display: RuntimeDisplayInfo::default(),
            stylus: StylusRuntimeInfo::default(),
            input_trace: VecDeque::with_capacity(INPUT_TRACE_CAPACITY),
            app_logs: VecDeque::with_capacity(APP_LOG_CAPACITY),
        }
    }
}

static TELEMETRY: OnceLock<Mutex<GlobalTelemetry>> = OnceLock::new();
static PANIC_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);
static CRASH_FILE_SEQ: AtomicU64 = AtomicU64::new(0);
static LOG_FILE_LOCK: Mutex<()> = Mutex::new(());

fn telemetry() -> &'static Mutex<GlobalTelemetry> {
    TELEMETRY.get_or_init(|| Mutex::new(GlobalTelemetry::default()))
}

fn unix_timestamp_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn unix_timestamp_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Updates the current window/DPI/GPU metadata stored in process telemetry.
pub fn record_display_info(info: RuntimeDisplayInfo) {
    if let Ok(mut guard) = telemetry().lock() {
        guard.display = info;
    }
}

/// Returns the most recently recorded window/DPI/GPU metadata.
#[must_use]
pub fn current_display_info() -> RuntimeDisplayInfo {
    telemetry()
        .lock()
        .map(|g| g.display.clone())
        .unwrap_or_default()
}

/// Updates the active stylus driver/device capability metadata stored in process telemetry.
pub fn record_stylus_info(info: StylusRuntimeInfo) {
    if let Ok(mut guard) = telemetry().lock() {
        guard.stylus = info;
    }
}

/// Returns the most recently recorded stylus driver/device capability metadata.
#[must_use]
pub fn current_stylus_info() -> StylusRuntimeInfo {
    telemetry()
        .lock()
        .map(|g| g.stylus.clone())
        .unwrap_or_default()
}

/// Appends an input event into the bounded in-memory diagnostic ring buffer.
pub fn record_input_event(entry: InputTraceEntry) {
    if let Ok(mut guard) = telemetry().lock() {
        while guard.input_trace.len() >= INPUT_TRACE_CAPACITY {
            guard.input_trace.pop_front();
        }
        guard.input_trace.push_back(entry);
    }
}

/// Returns up to `limit` most recent input trace entries (oldest-to-newest).
#[must_use]
pub fn recent_input_events(limit: usize) -> Vec<InputTraceEntry> {
    if limit == 0 {
        return Vec::new();
    }
    let Ok(guard) = telemetry().lock() else {
        return Vec::new();
    };
    let len = guard.input_trace.len();
    let skip = len.saturating_sub(limit);
    guard.input_trace.iter().skip(skip).cloned().collect()
}

/// Clears the in-memory input trace ring buffer.
pub fn clear_input_trace() {
    if let Ok(mut guard) = telemetry().lock() {
        guard.input_trace.clear();
    }
}

/// Directory where rotating runtime error/warning logs are persisted.
#[must_use]
pub fn logs_dir() -> PathBuf {
    app_data_dir().join("logs")
}

/// Sanitizes a log source identifier to match Support's `schema: 2` pattern (`^[a-zA-Z0-9_.:-]+$`).
fn sanitize_log_source(source: &str) -> Option<String> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return None;
    }
    let cleaned: String = trimmed
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-'))
        .take(48)
        .collect();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// Redacts local usernames in OS paths, tokens/secrets, email addresses, and URL queries/fragments.
#[must_use]
pub fn redact_diagnostic_text(input: &str) -> String {
    let mut s = input.to_owned();
    s = redact_path_segment(&s, "\\Users\\", '\\');
    s = redact_path_segment(&s, "/Users/", '/');
    s = redact_path_segment(&s, "/home/", '/');
    s = redact_bearer_tokens(&s);
    s = redact_kv_secrets(&s);
    s = redact_jwt_tokens(&s);
    s = redact_url_queries(&s);
    s = redact_emails(&s);
    s
}

fn redact_path_segment(input: &str, marker: &str, sep: char) -> String {
    let lower_marker = marker.to_ascii_lowercase();
    let lower_input = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0;
    while let Some(rel) = lower_input[cursor..].find(&lower_marker) {
        let start = cursor + rel;
        let marker_end = start + marker.len();
        out.push_str(&input[cursor..marker_end]);
        let rest = &input[marker_end..];
        let seg_end = rest
            .find(|c: char| {
                c == sep
                    || c == '/'
                    || c == '\\'
                    || c.is_whitespace()
                    || matches!(c, '"' | '\'' | '<' | '>' | ',' | ';' | ')' | ']')
            })
            .unwrap_or(rest.len());
        if seg_end > 0 && &rest[..seg_end] != "<redacted>" {
            out.push_str("<redacted>");
            cursor = marker_end + seg_end;
        } else {
            out.push_str(&rest[..seg_end]);
            cursor = marker_end + seg_end;
        }
    }
    out.push_str(&input[cursor..]);
    out
}

fn redact_bearer_tokens(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let needle = "bearer ";
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0;
    while let Some(rel) = lower[cursor..].find(needle) {
        let start = cursor + rel;
        let tok_start = start + needle.len();
        out.push_str(&input[cursor..tok_start]);
        let rest = &input[tok_start..];
        let tok_end = rest
            .find(|c: char| {
                !(c.is_ascii_alphanumeric() || matches!(c, '.' | '~' | '+' | '/' | '=' | '-' | '_'))
            })
            .unwrap_or(rest.len());
        if tok_end > 0 {
            out.push_str("[redacted]");
            cursor = tok_start + tok_end;
        } else {
            cursor = tok_start;
        }
    }
    out.push_str(&input[cursor..]);
    out
}

fn redact_kv_secrets(input: &str) -> String {
    const KEYS: &[&str] = &[
        "access_token",
        "access-token",
        "refresh_token",
        "refresh-token",
        "password",
        "passwd",
        "secret",
        "cookie",
        "session",
        "q-signature",
        "signature",
        "token",
    ];
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0;
    while cursor < input.len() {
        let mut best: Option<(usize, usize)> = None;
        for key in KEYS {
            if let Some(rel) = lower[cursor..].find(key) {
                let abs = cursor + rel;
                let end = abs + key.len();
                let valid_prefix = abs == 0 || !lower.as_bytes()[abs - 1].is_ascii_alphanumeric();
                if !valid_prefix {
                    continue;
                }
                if best.is_none_or(|(b, _)| abs < b) {
                    best = Some((abs, end));
                }
            }
        }
        let Some((_key_start, key_end)) = best else {
            out.push_str(&input[cursor..]);
            break;
        };
        let rest = &input[key_end..];
        let mut idx = 0;
        let bytes = rest.as_bytes();
        // Skip optional closing quote after key
        if idx < bytes.len() && (bytes[idx] == b'"' || bytes[idx] == b'\'') {
            idx += 1;
        }
        while idx < bytes.len() && bytes[idx].is_ascii_whitespace() {
            idx += 1;
        }
        if idx >= bytes.len() || (bytes[idx] != b'=' && bytes[idx] != b':') {
            out.push_str(&input[cursor..key_end]);
            cursor = key_end;
            continue;
        }
        idx += 1;
        while idx < bytes.len() && bytes[idx].is_ascii_whitespace() {
            idx += 1;
        }
        out.push_str(&input[cursor..key_end + idx]);
        let val_rest = &rest[idx..];
        if val_rest.starts_with('"') || val_rest.starts_with('\'') {
            let quote = val_rest.as_bytes()[0] as char;
            out.push(quote);
            let inner = &val_rest[1..];
            if let Some(close_rel) = inner.find(quote) {
                out.push_str("[redacted]");
                out.push(quote);
                cursor = key_end + idx + 1 + close_rel + 1;
            } else {
                out.push_str("[redacted]");
                cursor = input.len();
            }
        } else {
            let val_end = val_rest
                .find(|c: char| {
                    c.is_whitespace() || matches!(c, ',' | ';' | '&' | '}' | ']' | '"' | '\'')
                })
                .unwrap_or(val_rest.len());
            out.push_str("[redacted]");
            cursor = key_end + idx + val_end;
        }
    }
    out
}

fn redact_jwt_tokens(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0;
    while let Some(rel) = input[cursor..].find("eyJ") {
        let start = cursor + rel;
        let rest = &input[start..];
        let tok_end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')))
            .unwrap_or(rest.len());
        let candidate = &rest[..tok_end];
        let dots = candidate.bytes().filter(|&b| b == b'.').count();
        if dots == 2 && candidate.len() >= 36 {
            out.push_str(&input[cursor..start]);
            out.push_str("[redacted-token]");
            cursor = start + tok_end;
        } else {
            out.push_str(&input[cursor..start + 3]);
            cursor = start + 3;
        }
    }
    out.push_str(&input[cursor..]);
    out
}

fn redact_url_queries(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0;
    while cursor < input.len() {
        let next_https = input[cursor..].find("https://");
        let next_http = input[cursor..].find("http://");
        let next = match (next_https, next_http) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let Some(rel) = next else {
            out.push_str(&input[cursor..]);
            break;
        };
        let start = cursor + rel;
        out.push_str(&input[cursor..start]);
        let rest = &input[start..];
        let end = rest
            .find(|c: char| {
                c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ',' | ';')
            })
            .unwrap_or(rest.len());
        let url_str = &rest[..end];
        if let Some(q_idx) = url_str.find(['?', '#']) {
            out.push_str(&url_str[..q_idx]);
            out.push_str("?[redacted]");
        } else {
            out.push_str(url_str);
        }
        cursor = start + end;
    }
    out
}

fn redact_emails(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for token in input.split_inclusive(|c: char| {
        c.is_whitespace() || matches!(c, ',' | ';' | '"' | '\'' | '(' | ')' | '<' | '>')
    }) {
        let trimmed_end = token.trim_end_matches(|c: char| {
            c.is_whitespace() || matches!(c, ',' | ';' | '"' | '\'' | '(' | ')' | '<' | '>')
        });
        let suffix = &token[trimmed_end.len()..];
        if let Some(at) = trimmed_end.find('@') {
            let local = &trimmed_end[..at];
            let domain = &trimmed_end[at + 1..];
            if !local.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
                && local.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'%' | b'+' | b'-')
                })
                && domain
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
            {
                out.push_str("[redacted-email]");
                out.push_str(suffix);
                continue;
            }
        }
        out.push_str(token);
    }
    out
}

/// Records a redacted runtime log entry into memory and (when prefs are enabled) appends to `logs/saier-studio.log`.
pub fn record_app_log(level: AppLogLevel, source: &str, message: &str) {
    let redacted = truncate_chars(&redact_diagnostic_text(message.trim()), 480);
    if redacted.is_empty() {
        return;
    }
    let clean_source = sanitize_log_source(source);
    let entry = AppLogEntry {
        time: unix_timestamp_ms(),
        level,
        source: clean_source.clone(),
        message: redacted.clone(),
    };
    if let Ok(mut guard) = telemetry().lock() {
        while guard.app_logs.len() >= APP_LOG_CAPACITY {
            guard.app_logs.pop_front();
        }
        guard.app_logs.push_back(entry);
    }
    if std::env::var_os("SAIER_DISABLE_PREFS").is_none() {
        let _ = append_log_line_to_dir(&logs_dir(), level, clean_source.as_deref(), &redacted);
    }
}

/// Appends a single log line to `dir/saier-studio.log`, rotating to `saier-studio.1.log` above [`MAX_LOG_FILE_BYTES`].
pub fn append_log_line_to_dir(
    dir: &Path,
    level: AppLogLevel,
    source: Option<&str>,
    message: &str,
) -> Result<(), String> {
    let _guard = LOG_FILE_LOCK
        .lock()
        .map_err(|_| "log lock poisoned".to_owned())?;
    fs::create_dir_all(dir)
        .map_err(|e| format!("failed to create logs dir {}: {e}", dir.display()))?;
    let log_path = dir.join(APP_LOG_FILE);
    if let Ok(meta) = fs::metadata(&log_path) {
        if meta.len() >= MAX_LOG_FILE_BYTES {
            let backup_path = dir.join(APP_LOG_BACKUP_FILE);
            let _ = fs::remove_file(&backup_path);
            let _ = fs::rename(&log_path, &backup_path);
        }
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|e| format!("failed to open log {}: {e}", log_path.display()))?;
    let ts = unix_timestamp_secs();
    let src = source.unwrap_or("studio");
    let line = format!(
        "[{ts}] [{}] [{src}] {message}\n",
        level.as_str().to_ascii_uppercase()
    );
    file.write_all(line.as_bytes())
        .map_err(|e| format!("failed to write log {}: {e}", log_path.display()))?;
    Ok(())
}

/// Returns up to `limit` most recent runtime log entries (oldest-to-newest).
#[must_use]
pub fn recent_app_logs(limit: usize) -> Vec<AppLogEntry> {
    if limit == 0 {
        return Vec::new();
    }
    let Ok(guard) = telemetry().lock() else {
        return Vec::new();
    };
    let len = guard.app_logs.len();
    let skip = len.saturating_sub(limit);
    guard.app_logs.iter().skip(skip).cloned().collect()
}

/// Clears the in-memory runtime log ring buffer.
pub fn clear_app_logs() {
    if let Ok(mut guard) = telemetry().lock() {
        guard.app_logs.clear();
    }
}

/// Persists a native shell crash report (e.g. WinUI unhandled exception) into `crashes/` and records a fatal log entry.
pub fn write_shell_crash_report(
    source: &str,
    message: &str,
    detail: &str,
) -> Result<PathBuf, String> {
    let clean_msg = redact_diagnostic_text(message);
    let clean_detail = redact_diagnostic_text(detail);
    record_app_log(AppLogLevel::Fatal, source, &clean_msg);
    if std::env::var_os("SAIER_DISABLE_PREFS").is_some() {
        return Err("prefs disabled".to_owned());
    }
    let report = format_crash_report(&clean_msg, Some(source), &clean_detail);
    write_crash_report_to_dir(&crashes_dir(), &report)
}

/// Directory where panic crash reports are persisted.
#[must_use]
pub fn crashes_dir() -> PathBuf {
    app_data_dir().join("crashes")
}

/// Formats a complete, human-readable crash report including display/GPU info and recent input trace.
#[must_use]
pub fn format_crash_report(panic_msg: &str, location: Option<&str>, backtrace: &str) -> String {
    let ts = unix_timestamp_secs();
    let display = current_display_info();
    let stylus = current_stylus_info();
    let trace = recent_input_events(64);
    let mut out = String::with_capacity(2048);
    let _ = writeln!(out, "Saier Studio Crash Report");
    let _ = writeln!(out, "Version: {}", app_version());
    let _ = writeln!(
        out,
        "OS/Arch: {}/{}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let _ = writeln!(out, "Timestamp (UTC unix secs): {ts}");
    let _ = writeln!(out, "Panic: {panic_msg}");
    if let Some(loc) = location {
        let _ = writeln!(out, "Location: {loc}");
    }
    let _ = writeln!(
        out,
        "Display: logical={}x{}, pixel={}x{}, scale={:.2}, gpu={} ({})",
        display.window_logical_size[0],
        display.window_logical_size[1],
        display.window_pixel_size[0],
        display.window_pixel_size[1],
        display.scale_factor,
        display.gpu_backend,
        display.gpu_adapter,
    );
    let _ = writeln!(out, "Stylus: {}", stylus.summary_label(false));
    let _ = writeln!(out);
    let _ = writeln!(out, "Recent Input Events ({}):", trace.len());
    for ev in &trace {
        let _ = writeln!(
            out,
            "  [{:>8} ms] {:<14} ({:>7.2}, {:>7.2}) p={:.3} flags={} -> {}",
            ev.t_ms, ev.kind, ev.x, ev.y, ev.pressure, ev.flags, ev.outcome
        );
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "Backtrace:\n{backtrace}");
    out
}

/// Writes `content` to a timestamped `crash-*.log` file in `dir`, updates the unseen marker,
/// and prunes older crash logs beyond [`MAX_CRASH_REPORTS`].
pub fn write_crash_report_to_dir(dir: &Path, content: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(dir)
        .map_err(|e| format!("failed to create crashes dir {}: {e}", dir.display()))?;
    let ts = unix_timestamp_secs();
    let pid = std::process::id();
    let base_name = format!("crash-{ts}-{pid}.log");
    let mut file_name = base_name;
    let mut target = dir.join(&file_name);
    if target.exists() {
        let seq = CRASH_FILE_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
        file_name = format!("crash-{ts}-{pid}-{seq}.log");
        target = dir.join(&file_name);
    }
    fs::write(&target, content)
        .map_err(|e| format!("failed to write crash report {}: {e}", target.display()))?;
    let _ = fs::write(dir.join(UNSEEN_MARKER_FILE), &file_name);
    prune_old_crash_logs(dir, MAX_CRASH_REPORTS);
    Ok(target)
}

fn prune_old_crash_logs(dir: &Path, keep: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut logs: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_name()?.to_str()?;
            if !(name.starts_with("crash-") && name.ends_with(".log") && path.is_file()) {
                return None;
            }
            let modified = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(UNIX_EPOCH);
            Some((modified, path))
        })
        .collect();
    if logs.len() <= keep {
        return;
    }
    logs.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let remove_count = logs.len().saturating_sub(keep);
    for (_, path) in logs.into_iter().take(remove_count) {
        let _ = fs::remove_file(path);
    }
}

fn extract_crash_summary(text: &str) -> String {
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Panic:") {
            let msg = rest.trim();
            if !msg.is_empty() {
                return truncate_chars(msg, 160);
            }
        }
    }
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            return truncate_chars(trimmed, 160);
        }
    }
    "Unexpected panic".to_owned()
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Checks `dir` for an unseen crash report marker and validates that its target log exists inside `dir`.
#[must_use]
pub fn detect_unseen_crash_in_dir(dir: &Path) -> Option<PendingCrashReport> {
    let marker = dir.join(UNSEEN_MARKER_FILE);
    let raw_name = fs::read_to_string(&marker).ok()?;
    let trimmed = raw_name.trim();
    if trimmed.is_empty() || trimmed.contains(['/', '\\']) {
        return None;
    }
    let safe_name = Path::new(trimmed).file_name()?.to_str()?;
    if safe_name != trimmed || !safe_name.ends_with(".log") {
        return None;
    }
    let target = dir.join(safe_name);
    if !target.is_file() {
        return None;
    }
    let text = fs::read_to_string(&target).ok()?;
    let summary = extract_crash_summary(&text);
    Some(PendingCrashReport {
        path: target,
        summary,
    })
}

/// Removes the unseen crash marker while keeping the `.log` file in `dir`.
pub fn mark_crash_seen_in_dir(dir: &Path) {
    let _ = fs::remove_file(dir.join(UNSEEN_MARKER_FILE));
}

/// Installs a global panic hook that writes a local crash log before invoking the previous hook.
pub fn install_panic_hook() {
    if PANIC_HOOK_INSTALLED.swap(true, Ordering::SeqCst) {
        return;
    }
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if std::env::var_os("SAIER_DISABLE_PREFS").is_none() {
            let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
                (*s).to_owned()
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                "unknown panic payload".to_owned()
            };
            let loc = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
            let bt = Backtrace::force_capture().to_string();
            let report = format_crash_report(&msg, loc.as_deref(), &bt);
            let _ = write_crash_report_to_dir(&crashes_dir(), &report);
            record_app_log(
                AppLogLevel::Fatal,
                loc.as_deref().unwrap_or("rust.panic"),
                &msg,
            );
        }
        prev(info);
    }));
}

/// Exports `snapshot` (and optional `latest_crash_text`) as `.json` or human-readable `.txt`/`.md`.
pub fn export_diagnostic_bundle(
    path: &Path,
    snapshot: &DiagnosticSnapshot,
    latest_crash_text: Option<&str>,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create dir {}: {e}", parent.display()))?;
        }
    }

    let is_text = path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("txt") || ext.eq_ignore_ascii_case("md"));

    if is_text {
        let text = format_diagnostic_markdown(snapshot, latest_crash_text);
        fs::write(path, text)
            .map_err(|e| format!("failed to write diagnostics to {}: {e}", path.display()))
    } else {
        let bundle = ExportedDiagnosticBundle {
            snapshot,
            latest_crash_report: latest_crash_text,
        };
        let json = serde_json::to_string_pretty(&bundle)
            .map_err(|e| format!("failed to serialize diagnostics JSON: {e}"))?;
        fs::write(path, json)
            .map_err(|e| format!("failed to write diagnostics to {}: {e}", path.display()))
    }
}

fn format_diagnostic_markdown(
    snapshot: &DiagnosticSnapshot,
    latest_crash_text: Option<&str>,
) -> String {
    let mut out = String::with_capacity(2048);
    let _ = writeln!(out, "# Saier Studio Diagnostics Report");
    let _ = writeln!(out);
    let _ = writeln!(out, "- Version: {}", snapshot.app_version);
    let _ = writeln!(out, "- OS / Arch: {} / {}", snapshot.os, snapshot.arch);
    let _ = writeln!(out, "- Locale: {}", snapshot.locale);
    let _ = writeln!(
        out,
        "- Timestamp (UTC unix secs): {}",
        snapshot.timestamp_unix_secs
    );
    let _ = writeln!(
        out,
        "- Display: logical={}x{}, pixel={}x{}, scale={:.2}",
        snapshot.display.window_logical_size[0],
        snapshot.display.window_logical_size[1],
        snapshot.display.window_pixel_size[0],
        snapshot.display.window_pixel_size[1],
        snapshot.display.scale_factor
    );
    let _ = writeln!(
        out,
        "- GPU: {} ({})",
        snapshot.display.gpu_backend, snapshot.display.gpu_adapter
    );
    let _ = writeln!(out, "- Stylus: {}", snapshot.stylus.summary_label(false));
    let _ = writeln!(
        out,
        "- Canvas: {}x{}, zoom={:.3}, pan=[{:.1}, {:.1}], rot={:.1} deg, flip_h={}",
        snapshot.canvas.canvas_size[0],
        snapshot.canvas.canvas_size[1],
        snapshot.canvas.zoom,
        snapshot.canvas.pan[0],
        snapshot.canvas.pan[1],
        snapshot.canvas.rotation_deg,
        snapshot.canvas.flip_h
    );
    let _ = writeln!(
        out,
        "- Brush / Tool: {} (radius={:.1}, stabilizer={}, layers={}, drawing={}, shift={})",
        snapshot.canvas.tool,
        snapshot.canvas.brush_radius,
        snapshot.canvas.stabilizer_label,
        snapshot.canvas.layer_count,
        snapshot.canvas.drawing_active,
        snapshot.canvas.shift_held
    );
    let _ = writeln!(
        out,
        "- Perf: {:.1} FPS (P95 {:.2} ms)",
        snapshot.canvas.fps, snapshot.canvas.p95_frame_ms
    );
    if let Some(summary) = &snapshot.latest_crash_summary {
        let _ = writeln!(out, "- Latest Crash Summary: {summary}");
    }
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "## Recent Input Trace ({} events)",
        snapshot.recent_input_events.len()
    );
    let _ = writeln!(out, "| t_ms | kind | x | y | pressure | flags | outcome |");
    let _ = writeln!(out, "| ---: | :--- | ---: | ---: | ---: | :--- | :--- |");
    for ev in &snapshot.recent_input_events {
        let _ = writeln!(
            out,
            "| {} | {} | {:.2} | {:.2} | {:.3} | {} | {} |",
            ev.t_ms, ev.kind, ev.x, ev.y, ev.pressure, ev.flags, ev.outcome
        );
    }
    if let Some(crash) = latest_crash_text {
        let _ = writeln!(out);
        let _ = writeln!(out, "## Latest Crash Log");
        let _ = writeln!(out, "```text\n{crash}\n```");
    }
    out
}

/// Percent-encodes a UTF-8 string for use in URL query parameters (RFC 3986 unreserved bytes preserved).
#[must_use]
pub fn percent_encode_query_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for byte in s.as_bytes() {
        let is_unreserved =
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if is_unreserved {
            out.push(char::from(*byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn truncate_str_to_byte_cap(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut idx = max_bytes;
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    &s[..idx]
}

/// Builds a safe Support contact URL with public context only (no logs or secrets).
#[must_use]
pub fn build_support_contact_url(source: &str, version: &str, error_code: Option<&str>) -> String {
    let mut url = format!(
        "{SUPPORT_CONTACT_URL}?v=1&product={SUPPORT_PRODUCT_ID}&type=ticket&source={}",
        percent_encode_query_component(source)
    );
    if !version.trim().is_empty() {
        let _ = write!(
            url,
            "&appVersion={}",
            percent_encode_query_component(version.trim())
        );
    }
    if let Some(code) = error_code.filter(|c| !c.trim().is_empty()) {
        let _ = write!(
            url,
            "&errorCode={}",
            percent_encode_query_component(&truncate_chars(code.trim(), 64))
        );
    }
    debug_assert!(is_safe_http_url(&url));
    url
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SupportDiagnosticsV2<'a> {
    schema: u8,
    version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    build: Option<String>,
    platform: String,
    environment: BTreeMap<&'static str, String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    logs: Vec<AppLogEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    crash_summary: Option<String>,
    #[serde(skip)]
    _phantom: std::marker::PhantomData<&'a ()>,
}

fn sanitize_version_token(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .trim()
        .trim_start_matches('v')
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '+' | '-'))
        .take(32)
        .collect();
    if cleaned.is_empty() {
        fallback.to_owned()
    } else {
        cleaned
    }
}

fn sanitize_platform_token(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '.' | '-'))
        .take(64)
        .collect();
    if cleaned.is_empty() {
        format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
    } else {
        cleaned
    }
}

/// Builds a redacted Support `schema: 2` diagnostics JSON payload guaranteed under [`MAX_SUPPORT_DIAGNOSTICS_BYTES`].
#[must_use]
pub fn build_support_diagnostics_v2_json(
    snapshot: &DiagnosticSnapshot,
    platform: &str,
    build: &str,
    latest_crash_text: Option<&str>,
) -> String {
    let mut env = BTreeMap::new();
    env.insert(
        "os_arch",
        truncate_chars(&format!("{}/{}", snapshot.os, snapshot.arch), 240),
    );
    env.insert("locale", truncate_chars(&snapshot.locale, 240));
    env.insert(
        "gpu_backend",
        truncate_chars(&redact_diagnostic_text(&snapshot.display.gpu_backend), 240),
    );
    env.insert(
        "gpu_adapter",
        truncate_chars(&redact_diagnostic_text(&snapshot.display.gpu_adapter), 240),
    );
    env.insert(
        "display",
        truncate_chars(
            &format!(
                "logical={}x{} pixel={}x{} scale={:.2}",
                snapshot.display.window_logical_size[0],
                snapshot.display.window_logical_size[1],
                snapshot.display.window_pixel_size[0],
                snapshot.display.window_pixel_size[1],
                snapshot.display.scale_factor
            ),
            240,
        ),
    );
    env.insert(
        "stylus",
        truncate_chars(
            &redact_diagnostic_text(&snapshot.stylus.summary_label(false)),
            240,
        ),
    );
    env.insert(
        "canvas",
        truncate_chars(
            &format!(
                "{}x{} layers={} zoom={:.2} rot={:.1}",
                snapshot.canvas.canvas_size[0],
                snapshot.canvas.canvas_size[1],
                snapshot.canvas.layer_count,
                snapshot.canvas.zoom,
                snapshot.canvas.rotation_deg
            ),
            240,
        ),
    );
    env.insert(
        "tool",
        truncate_chars(
            &format!(
                "{} r={:.1} stab={}",
                snapshot.canvas.tool,
                snapshot.canvas.brush_radius,
                snapshot.canvas.stabilizer_label
            ),
            240,
        ),
    );
    env.insert(
        "perf",
        truncate_chars(
            &format!(
                "{:.1}fps p95={:.1}ms",
                snapshot.canvas.fps, snapshot.canvas.p95_frame_ms
            ),
            240,
        ),
    );

    let now_ms = unix_timestamp_ms();
    let max_age_ms = 7 * 86_400_000_u64;
    let mut logs: Vec<AppLogEntry> = snapshot
        .recent_logs
        .iter()
        .filter(|entry| {
            entry.time > 0
                && entry.time <= now_ms + 300_000
                && now_ms.saturating_sub(entry.time) <= max_age_ms
        })
        .rev()
        .take(120)
        .cloned()
        .collect();
    logs.reverse();
    for entry in &mut logs {
        entry.message = truncate_chars(&redact_diagnostic_text(&entry.message), 480);
    }

    let mut crash_summary = latest_crash_text
        .or(snapshot.latest_crash_summary.as_deref())
        .map(|raw| truncate_chars(&redact_diagnostic_text(raw.trim()), 3500))
        .filter(|s| !s.is_empty());

    let version_clean = sanitize_version_token(&snapshot.app_version, "0.1.0");
    let build_clean = if build.trim().is_empty() {
        None
    } else {
        Some(sanitize_version_token(build, &version_clean))
    };
    let platform_clean = sanitize_platform_token(platform);

    loop {
        let payload = SupportDiagnosticsV2 {
            schema: 2,
            version: version_clean.clone(),
            build: build_clean.clone(),
            platform: platform_clean.clone(),
            environment: env.clone(),
            logs: logs.clone(),
            crash_summary: crash_summary.clone(),
            _phantom: std::marker::PhantomData,
        };
        let json = serde_json::to_string(&payload).unwrap_or_else(|_| {
            format!(
                r#"{{"schema":2,"version":"{version_clean}","platform":"{platform_clean}","environment":{{"os_arch":"{}/{}"}}}}"#,
                snapshot.os, snapshot.arch
            )
        });
        if json.len() <= MAX_SUPPORT_DIAGNOSTICS_BYTES {
            return json;
        }
        if !logs.is_empty() {
            let remove = (logs.len() / 4).max(1);
            logs.drain(..remove);
            continue;
        }
        if let Some(cs) = crash_summary.as_mut() {
            if cs.chars().count() > 256 {
                *cs = truncate_chars(cs, cs.chars().count() / 2);
                continue;
            }
            crash_summary = None;
            continue;
        }
        return json;
    }
}

/// Builds a pre-filled GitHub `issues/new` URL within [`MAX_ISSUE_URL_LEN`].
#[must_use]
pub fn build_github_issue_url(
    snapshot: &DiagnosticSnapshot,
    crash_summary: Option<&str>,
) -> String {
    let title = if let Some(summary) = crash_summary {
        let short = truncate_chars(summary.trim(), 72);
        format!(
            "[Crash] v{} ({}/{}): {short}",
            snapshot.app_version, snapshot.os, snapshot.arch
        )
    } else {
        format!(
            "[Bug] Saier Studio v{} ({}/{})",
            snapshot.app_version, snapshot.os, snapshot.arch
        )
    };

    let mut body = String::with_capacity(1024);
    let _ = writeln!(body, "### Environment");
    let _ = writeln!(body, "- Version: {}", snapshot.app_version);
    let _ = writeln!(body, "- OS: {}/{}", snapshot.os, snapshot.arch);
    let _ = writeln!(
        body,
        "- GPU: {} ({})",
        snapshot.display.gpu_backend, snapshot.display.gpu_adapter
    );
    let _ = writeln!(
        body,
        "- Window: {}x{} (px {}x{}, scale {:.2})",
        snapshot.display.window_logical_size[0],
        snapshot.display.window_logical_size[1],
        snapshot.display.window_pixel_size[0],
        snapshot.display.window_pixel_size[1],
        snapshot.display.scale_factor
    );
    let _ = writeln!(
        body,
        "- Canvas: {}x{}, Tool: {}, Stabilizer: {}, Perf: {:.0} FPS ({:.1} ms)",
        snapshot.canvas.canvas_size[0],
        snapshot.canvas.canvas_size[1],
        snapshot.canvas.tool,
        snapshot.canvas.stabilizer_label,
        snapshot.canvas.fps,
        snapshot.canvas.p95_frame_ms
    );
    if let Some(summary) = crash_summary {
        let _ = writeln!(body, "- Crash: {}", truncate_chars(summary.trim(), 200));
    }
    let _ = writeln!(body);
    let _ = writeln!(body, "### Steps to Reproduce / 复现步骤");
    let _ = writeln!(body, "1. ");
    let _ = writeln!(body);
    let _ = writeln!(body, "### Expected / Actual");
    let _ = writeln!(
        body,
        "> Tip: You can attach the file exported from `Help -> Export Diagnostics...`."
    );

    let prefix = format!(
        "{GITHUB_ISSUES_NEW_URL}?labels=bug&title={}&body=",
        percent_encode_query_component(&title)
    );
    let remaining = MAX_ISSUE_URL_LEN.saturating_sub(prefix.len());
    let mut encoded_body = percent_encode_query_component(&body);
    if encoded_body.len() > remaining {
        // Shrink raw body iteratively until percent-encoded URL fits within MAX_ISSUE_URL_LEN.
        let mut raw_cap = (body.len() * remaining) / encoded_body.len().max(1);
        loop {
            let truncated = truncate_str_to_byte_cap(&body, raw_cap);
            encoded_body = percent_encode_query_component(truncated);
            if encoded_body.len() <= remaining || raw_cap == 0 {
                break;
            }
            raw_cap = raw_cap.saturating_sub(16);
        }
    }
    let url = format!("{prefix}{encoded_body}");
    debug_assert!(is_safe_http_url(&url));
    url
}
