//! Lightweight diagnostics snapshot, stylus/mouse input trace ring buffer, local panic
//! crash log capture, diagnostic bundle export, and GitHub issue pre-fill URL builder.

use std::backtrace::Backtrace;
use std::borrow::Cow;
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::app_version;
use crate::prefs::app_data_dir;
use crate::stylus_backend::StylusRuntimeInfo;
use crate::updater::is_safe_http_url;

/// GitHub new-issue URL used when reporting bugs or crashes from the desktop app.
pub const GITHUB_ISSUES_NEW_URL: &str = "https://github.com/YunYouJun/saier/issues/new";
/// Maximum number of recent pointer/stylus events kept in memory.
pub const INPUT_TRACE_CAPACITY: usize = 512;
/// Maximum number of retained `crash-*.log` files in the crashes directory.
pub const MAX_CRASH_REPORTS: usize = 10;
/// Safe URL length cap (under Windows shell / `rundll32` URL limits).
pub const MAX_ISSUE_URL_LEN: usize = 1900;

const UNSEEN_MARKER_FILE: &str = "last_unseen_crash.txt";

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

/// Complete diagnostic snapshot exported for debugging or GitHub bug reports.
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
}

impl Default for GlobalTelemetry {
    fn default() -> Self {
        Self {
            display: RuntimeDisplayInfo::default(),
            stylus: StylusRuntimeInfo::default(),
            input_trace: VecDeque::with_capacity(INPUT_TRACE_CAPACITY),
        }
    }
}

static TELEMETRY: OnceLock<Mutex<GlobalTelemetry>> = OnceLock::new();
static PANIC_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);
static CRASH_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

fn telemetry() -> &'static Mutex<GlobalTelemetry> {
    TELEMETRY.get_or_init(|| Mutex::new(GlobalTelemetry::default()))
}

fn unix_timestamp_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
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
