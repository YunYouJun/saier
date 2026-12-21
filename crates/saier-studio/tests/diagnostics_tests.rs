use std::borrow::Cow;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use saier_studio::controller::{StudioAction, StudioController};
use saier_studio::diagnostics::{
    append_log_line_to_dir, build_github_issue_url, build_support_contact_url,
    build_support_diagnostics_v2_json, clear_app_logs, clear_input_trace,
    detect_unseen_crash_in_dir, format_crash_report, mark_crash_seen_in_dir,
    percent_encode_query_component, recent_app_logs, recent_input_events, record_app_log,
    record_display_info, record_input_event, redact_diagnostic_text, write_crash_report_to_dir,
    AppLogLevel, InputTraceEntry, RuntimeDisplayInfo, APP_LOG_CAPACITY, GITHUB_ISSUES_NEW_URL,
    INPUT_TRACE_CAPACITY, MAX_CRASH_REPORTS, MAX_ISSUE_URL_LEN, MAX_LOG_FILE_BYTES,
    MAX_SUPPORT_DIAGNOSTICS_BYTES, SUPPORT_CONTACT_URL,
};
use saier_studio::updater::is_safe_http_url;

static TRACE_TEST_LOCK: Mutex<()> = Mutex::new(());

fn temp_dir_for(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "saier_diag_test_{label}_{}_{nanos}",
        std::process::id()
    ));
    let _ = fs::create_dir_all(&dir);
    dir
}

#[test]
fn input_trace_ring_buffer_caps_at_capacity_and_preserves_latest() {
    let _guard = TRACE_TEST_LOCK.lock().unwrap();
    clear_input_trace();

    let total = INPUT_TRACE_CAPACITY + 37;
    for i in 0..total {
        record_input_event(InputTraceEntry {
            t_ms: i as u64,
            kind: Cow::Borrowed("PenMotion"),
            x: i as f32,
            y: (i * 2) as f32,
            pressure: 0.5,
            flags: Cow::Borrowed("draw"),
            outcome: Cow::Borrowed("accepted"),
        });
    }

    let events = recent_input_events(INPUT_TRACE_CAPACITY + 10);
    assert_eq!(events.len(), INPUT_TRACE_CAPACITY);
    assert_eq!(events.first().unwrap().t_ms, 37);
    assert_eq!(events.last().unwrap().t_ms, (total - 1) as u64);
}

#[test]
fn crash_log_write_detect_mark_seen_and_prune() {
    let dir = temp_dir_for("crash_logs");

    for i in 0..(MAX_CRASH_REPORTS + 3) {
        let report = format_crash_report(
            &format!("simulated panic #{i}"),
            Some("desktop.rs:123:5"),
            "0: backtrace_frame",
        );
        let written = write_crash_report_to_dir(&dir, &report).expect("write crash report");
        assert!(written.is_file());
    }

    let log_count = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .filter(|e| {
            e.path()
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n.starts_with("crash-") && n.ends_with(".log"))
        })
        .count();
    assert_eq!(log_count, MAX_CRASH_REPORTS);

    let pending = detect_unseen_crash_in_dir(&dir).expect("unseen crash detected");
    assert!(pending.summary.contains("simulated panic #"));
    assert!(pending.path.is_file());

    mark_crash_seen_in_dir(&dir);
    assert!(detect_unseen_crash_in_dir(&dir).is_none());
    assert!(pending.path.is_file());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn controller_exports_json_and_text_diagnostic_bundles() {
    let _guard = TRACE_TEST_LOCK.lock().unwrap();
    clear_input_trace();

    record_display_info(RuntimeDisplayInfo {
        window_logical_size: [1440, 900],
        window_pixel_size: [2160, 1350],
        scale_factor: 1.5,
        gpu_backend: "Vulkan".to_owned(),
        gpu_adapter: "Test GPU".to_owned(),
    });
    record_input_event(InputTraceEntry {
        t_ms: 42,
        kind: Cow::Borrowed("PenDown"),
        x: 512.0,
        y: 384.0,
        pressure: 0.75,
        flags: Cow::Borrowed("tip"),
        outcome: Cow::Borrowed("accepted"),
    });

    let dir = temp_dir_for("export_bundle");
    let json_path = dir.join("diag.json");
    let txt_path = dir.join("diag.txt");

    let mut ctrl = StudioController::new();
    let snap = ctrl.build_diagnostic_snapshot();
    assert_eq!(snap.display.gpu_backend, "Vulkan");
    assert_eq!(snap.display.scale_factor, 1.5);
    assert!(snap
        .recent_input_events
        .iter()
        .any(|e| e.kind == "PenDown" && e.t_ms == 42));

    ctrl.apply_action(
        StudioAction::ExportDiagnosticsTo(json_path.clone()),
        1440.0,
        900.0,
    );
    let json_raw = fs::read_to_string(&json_path).expect("json bundle written");
    let parsed: serde_json::Value = serde_json::from_str(&json_raw).expect("valid json");
    assert_eq!(parsed["snapshot"]["display"]["gpu_backend"], "Vulkan");
    assert_eq!(
        parsed["snapshot"]["recent_input_events"][0]["kind"],
        "PenDown"
    );

    ctrl.apply_action(
        StudioAction::ExportDiagnosticsTo(txt_path.clone()),
        1440.0,
        900.0,
    );
    let txt_raw = fs::read_to_string(&txt_path).expect("txt bundle written");
    assert!(txt_raw.contains("# Saier Studio Diagnostics Report"));
    assert!(txt_raw.contains("Vulkan (Test GPU)"));
    assert!(txt_raw.contains("PenDown"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn github_issue_url_is_safe_encoded_and_within_length_limit() {
    let _guard = TRACE_TEST_LOCK.lock().unwrap();
    clear_input_trace();

    record_display_info(RuntimeDisplayInfo {
        window_logical_size: [1440, 900],
        window_pixel_size: [2880, 1800],
        scale_factor: 2.0,
        gpu_backend: "Dx12".to_owned(),
        gpu_adapter: "Radeon & Co GPU".to_owned(),
    });

    let ctrl = StudioController::new();
    let snap = ctrl.build_diagnostic_snapshot();

    let encoded = percent_encode_query_component("落笔 直线 & test\nline2");
    assert!(!encoded.contains(' '));
    assert!(!encoded.contains('&'));
    assert!(!encoded.contains('\n'));
    assert!(encoded.contains("%26"));

    let huge_crash = "panic at brush::stroke: ".to_owned() + &"x".repeat(4000);
    let url = build_github_issue_url(&snap, Some(&huge_crash));
    assert!(url.starts_with(GITHUB_ISSUES_NEW_URL));
    assert!(url.len() <= MAX_ISSUE_URL_LEN);
    assert!(is_safe_http_url(&url));
    assert!(url.contains(&percent_encode_query_component(&snap.app_version)));
}

#[test]
fn redacts_paths_tokens_emails_and_url_queries() {
    let raw = r#"Failed reading C:\Users\Alice\art.saier and /Users/bob/file and /home/carol/x with Bearer secret123 token="abc" email artist@example.com https://api.yunle.fun/v1?access_token=xyz"#;
    let clean = redact_diagnostic_text(raw);
    assert!(!clean.contains("Alice"));
    assert!(!clean.contains("/Users/bob/"));
    assert!(!clean.contains("/home/carol/"));
    assert!(!clean.contains("secret123"));
    assert!(!clean.contains("\"abc\""));
    assert!(!clean.contains("artist@example.com"));
    assert!(!clean.contains("access_token=xyz"));
    assert!(clean.contains("<redacted>"));
}

#[test]
fn app_log_ring_buffer_rotates_and_builds_support_v2_payload() {
    let _guard = TRACE_TEST_LOCK.lock().unwrap();
    clear_app_logs();

    for i in 0..(APP_LOG_CAPACITY + 10) {
        record_app_log(
            AppLogLevel::Error,
            "wintab.init",
            &format!("err #{i} C:\\Users\\Painter\\work.saier"),
        );
    }
    let logs = recent_app_logs(APP_LOG_CAPACITY + 5);
    assert_eq!(logs.len(), APP_LOG_CAPACITY);
    assert!(!logs.last().unwrap().message.contains("Painter"));

    let dir = temp_dir_for("log_rotate");
    let big = "x".repeat((MAX_LOG_FILE_BYTES as usize / 2) + 128);
    append_log_line_to_dir(&dir, AppLogLevel::Warn, Some("gpu"), &big).unwrap();
    append_log_line_to_dir(&dir, AppLogLevel::Error, Some("gpu"), &big).unwrap();
    append_log_line_to_dir(&dir, AppLogLevel::Error, Some("gpu"), "after rotate").unwrap();
    assert!(dir.join("saier-studio.log").is_file());
    assert!(dir.join("saier-studio.1.log").is_file());
    let _ = fs::remove_dir_all(&dir);

    let ctrl = StudioController::new();
    let snap = ctrl.build_diagnostic_snapshot();
    let support_url =
        build_support_contact_url("saier-windows", &snap.app_version, Some("desktop_crash"));
    assert!(support_url.starts_with(SUPPORT_CONTACT_URL));
    assert!(support_url.contains("product=saier"));
    assert!(support_url.contains("source=saier-windows"));
    assert!(is_safe_http_url(&support_url));

    let v2_raw = build_support_diagnostics_v2_json(
        &snap,
        "windows-x86_64",
        &snap.app_version,
        Some("Panic at C:\\Users\\Alice\\src\\lib.rs:42"),
    );
    assert!(v2_raw.len() <= MAX_SUPPORT_DIAGNOSTICS_BYTES);
    let v2: serde_json::Value = serde_json::from_str(&v2_raw).expect("valid v2 json");
    assert_eq!(v2["schema"], 2);
    assert_eq!(v2["platform"], "windows-x86_64");
    assert!(v2["environment"]["os_arch"].is_string());
    assert!(!v2["crashSummary"].as_str().unwrap().contains("Alice"));
    assert!(v2["logs"].as_array().unwrap().len() <= 120);
}
