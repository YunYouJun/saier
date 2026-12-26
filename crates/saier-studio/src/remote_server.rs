//! Headless HTTP remote worker node (`saier-studio serve`) implementing `saier.remote-headless.v1`.
//!
//! Exposes a lightweight, zero-extra-dependency HTTP/1.1 API so macOS (SwiftUI/Metal)
//! and Windows (WinUI 3/DX12) native clients can monitor AI/MCP painting sessions,
//! inspect/accept/discard proposals, push/pull `.saier` project snapshots, and offload
//! headless workloads to a Linux host while keeping interactive painting local.

use std::collections::{hash_map::RandomState, HashMap};
use std::hash::BuildHasher;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use saier_command::{AuthorKind, DocumentStore, KernelCommand, NodeKind, TreeOp};
use saier_gpu::{GpuConfig, GpuEngine};
use saier_mcp::{
    encode_rgba_to_png, handle_json_rpc_line, CanvasCaptureViewParams, McpError, McpToolRouter,
    ProjectIoAction, ProjectIoParams, RecordingExportKind, RecordingExportParams,
    RecordingGetStatusParams,
};
use saier_scene::{ColorGamut, ColorProfile, NodeId, SemanticMeta, SemanticRole};
use saier_timelapse::{TimelapseConfig, TimelapseRecorder};
use serde::{Deserialize, Serialize};

pub const DEFAULT_REMOTE_PORT: u16 = 47393;
pub const REMOTE_PROTOCOL_VERSION: &str = "saier.remote-headless.v1";

const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_JSON_BODY_BYTES: usize = 32 * 1024 * 1024;
const MAX_PROJECT_BODY_BYTES: usize = 128 * 1024 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(15);

/// Parsed CLI & environment configuration for `saier-studio serve`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteServeOptions {
    pub bind: String,
    pub token: Option<String>,
    pub allow_insecure_no_auth: bool,
    pub width: u32,
    pub height: u32,
    pub timelapse_enabled: bool,
    pub timelapse_max_dim: u32,
    pub trajectory_enabled: bool,
    pub hover_trajectory_enabled: bool,
    pub project_path: Option<PathBuf>,
    pub autosave: bool,
}

impl Default for RemoteServeOptions {
    fn default() -> Self {
        let bind = std::env::var("SAIER_REMOTE_BIND")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("127.0.0.1:{DEFAULT_REMOTE_PORT}"));
        let token = std::env::var("SAIER_REMOTE_TOKEN")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        Self {
            bind,
            token,
            allow_insecure_no_auth: false,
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

impl RemoteServeOptions {
    /// Parses CLI flags passed to `saier-studio serve` and validates bind/auth rules.
    pub fn parse(raw_args: &[String]) -> Result<Self, String> {
        let mut opts = Self::default();
        let filtered: Vec<&str> = raw_args
            .iter()
            .map(String::as_str)
            .filter(|a| !a.starts_with("-psn_"))
            .collect();
        let flags = if filtered.first() == Some(&"serve") {
            &filtered[1..]
        } else {
            &filtered[..]
        };

        let mut bind_explicit = false;
        let mut i = 0;
        const USAGE: &str = "Usage: saier-studio serve [--bind <ip:port>] [--port <port>] [--token <secret>] [--allow-insecure-no-auth] [--width <px>] [--height <px>] [--timelapse-max-dim <px>] [--no-timelapse] [--no-trajectory] [--no-hover] [--project <path.saier>] [--autosave]";

        while i < flags.len() {
            match flags[i] {
                "--bind" => {
                    let val = flags
                        .get(i + 1)
                        .ok_or_else(|| format!("--bind requires an ip:port value. {USAGE}"))?;
                    opts.bind = val.trim().to_owned();
                    bind_explicit = true;
                    i += 2;
                }
                "--port" => {
                    let val = flags
                        .get(i + 1)
                        .ok_or_else(|| format!("--port requires a value. {USAGE}"))?;
                    let port: u16 = val
                        .parse()
                        .map_err(|_| format!("Invalid --port '{val}'. {USAGE}"))?;
                    if !bind_explicit {
                        opts.bind = format!("127.0.0.1:{port}");
                    }
                    i += 2;
                }
                "--token" => {
                    let val = flags
                        .get(i + 1)
                        .ok_or_else(|| format!("--token requires a value. {USAGE}"))?;
                    let trimmed = val.trim();
                    opts.token = if trimmed.is_empty() {
                        None
                    } else {
                        Some(trimmed.to_owned())
                    };
                    i += 2;
                }
                "--allow-insecure-no-auth" => {
                    opts.allow_insecure_no_auth = true;
                    i += 1;
                }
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
                    opts.project_path = Some(PathBuf::from(val));
                    i += 2;
                }
                "--autosave" => {
                    opts.autosave = true;
                    i += 1;
                }
                other => {
                    return Err(format!("Unknown serve flag '{other}'. {USAGE}"));
                }
            }
        }

        let addr: SocketAddr = opts
            .bind
            .parse()
            .map_err(|err| format!("Invalid --bind address '{}': {err}", opts.bind))?;
        if !addr.ip().is_loopback() && opts.token.is_none() && !opts.allow_insecure_no_auth {
            return Err(format!(
                "Refusing to bind non-loopback address {addr} without authentication. \
                 Pass --token <secret> (or set SAIER_REMOTE_TOKEN), use --allow-insecure-no-auth, \
                 or bind to 127.0.0.1 and forward via SSH: ssh -L {port}:127.0.0.1:{port} user@host",
                port = addr.port()
            ));
        }
        Ok(opts)
    }

    pub fn parsed_bind_addr(&self) -> Result<SocketAddr, String> {
        self.bind
            .parse()
            .map_err(|err| format!("Invalid --bind address '{}': {err}", self.bind))
    }
}

#[derive(Clone, Debug, Serialize)]
struct NodeStatusPayload {
    ok: bool,
    protocol: &'static str,
    version: &'static str,
    os: &'static str,
    arch: &'static str,
    gpu_backend: String,
    gpu_adapter: String,
    revision: u64,
    canvas_width: u32,
    canvas_height: u32,
    layer_count: usize,
    has_active_proposal: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    active_proposal_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    project_path: Option<String>,
    trajectory_stroke_count: usize,
}

#[derive(Deserialize)]
struct ProposalActionBody {
    proposal_id: String,
    expected_revision: Option<u64>,
}

struct SharedRemoteState {
    router: Mutex<McpToolRouter>,
    revision: AtomicU64,
    token: Option<String>,
    gpu_backend: String,
    gpu_adapter: String,
    project_path: Option<PathBuf>,
    autosave: bool,
    loaded_existing: bool,
}

/// Running headless HTTP server hosting a single authoritative [`McpToolRouter`].
pub struct RemoteHeadlessServer {
    addr: SocketAddr,
    auth_required: bool,
    shutdown: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl RemoteHeadlessServer {
    /// Starts the headless remote server on the configured bind address.
    pub fn start(opts: RemoteServeOptions) -> Result<Self, String> {
        let addr = opts.parsed_bind_addr()?;
        let listener = TcpListener::bind(addr)
            .map_err(|err| format!("Failed to bind remote server to {addr}: {err}"))?;
        let bound_addr = listener
            .local_addr()
            .map_err(|err| format!("Failed to inspect bound address: {err}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|err| format!("Failed to configure non-blocking listener: {err}"))?;

        let (router, loaded_existing) = build_router_from_opts(&opts)?;
        let (gpu_backend, gpu_adapter) = match GpuEngine::new_headless(GpuConfig::default()) {
            Ok(engine) => (engine.backend_name, engine.adapter_name),
            Err(_) => ("cpu-fallback".to_owned(), "none".to_owned()),
        };

        let auth_required = opts.token.is_some();
        // Start each node in a fresh revision range so a preview from an earlier
        // process cannot match the same edit count. Leave headroom below JS's 2^53.
        let initial_revision = (RandomState::new().hash_one(()) >> 12) + 1;
        let state = Arc::new(SharedRemoteState {
            router: Mutex::new(router),
            revision: AtomicU64::new(initial_revision),
            token: opts.token,
            gpu_backend,
            gpu_adapter,
            project_path: opts.project_path,
            autosave: opts.autosave,
            loaded_existing,
        });

        let shutdown = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&shutdown);
        let join = thread::Builder::new()
            .name("saier-remote-serve".to_owned())
            .spawn(move || {
                while !stop_flag.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _peer)) => {
                            let state = Arc::clone(&state);
                            let _ = thread::Builder::new()
                                .name("saier-remote-conn".to_owned())
                                .spawn(move || handle_connection(stream, &state));
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(20));
                        }
                        Err(_) => {
                            if stop_flag.load(Ordering::Relaxed) {
                                break;
                            }
                            thread::sleep(Duration::from_millis(25));
                        }
                    }
                }
            })
            .map_err(|err| format!("Failed to spawn remote server thread: {err}"))?;

        Ok(Self {
            addr: bound_addr,
            auth_required,
            shutdown,
            join: Some(join),
        })
    }

    #[must_use]
    pub const fn bound_addr(&self) -> SocketAddr {
        self.addr
    }

    #[must_use]
    pub const fn auth_required(&self) -> bool {
        self.auth_required
    }

    /// Signals the accept loop to stop and joins the background listener thread.
    pub fn stop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for RemoteHeadlessServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn build_router_from_opts(opts: &RemoteServeOptions) -> Result<(McpToolRouter, bool), String> {
    let loaded_existing = opts.project_path.as_ref().is_some_and(|p| p.is_file());
    let mut router = if let Some(ref project_path) = opts.project_path {
        if loaded_existing {
            let store = DocumentStore::new(
                opts.width,
                opts.height,
                ColorProfile::LinearRgba16 {
                    gamut: ColorGamut::DisplayP3,
                },
            );
            let mut router = McpToolRouter::new(store);
            if opts.timelapse_enabled {
                router.attach_timelapse(TimelapseConfig {
                    target_max_dim: opts.timelapse_max_dim,
                    record_branch: "main".to_owned(),
                    queue_capacity: 64,
                });
            }
            router
                .project_io(ProjectIoParams {
                    action: ProjectIoAction::Load,
                    path: project_path.to_string_lossy().into_owned(),
                })
                .map_err(|err| {
                    format!(
                        "Failed to load remote project '{}': {err}",
                        project_path.display()
                    )
                })?;
            router
        } else {
            init_fresh_router(opts)
        }
    } else {
        init_fresh_router(opts)
    };

    if opts.autosave {
        if let Some(ref project_path) = opts.project_path {
            router
                .bind_autosave_target(project_path, loaded_existing)
                .map_err(|err| {
                    format!(
                        "Failed to bind remote autosave project '{}': {err}",
                        project_path.display()
                    )
                })?;
        }
    }

    router.set_trajectory_enabled(opts.trajectory_enabled);
    router.set_hover_trajectory_enabled(opts.hover_trajectory_enabled);
    Ok((router, loaded_existing))
}

fn init_fresh_router(opts: &RemoteServeOptions) -> McpToolRouter {
    let mut store = DocumentStore::new(
        opts.width,
        opts.height,
        ColorProfile::LinearRgba16 {
            gamut: ColorGamut::DisplayP3,
        },
    );
    let timelapse = opts.timelapse_enabled.then(|| {
        let tl = Arc::new(TimelapseRecorder::start(TimelapseConfig {
            target_max_dim: opts.timelapse_max_dim,
            record_branch: "main".to_owned(),
            queue_capacity: 64,
        }));
        store.add_observer(tl.clone());
        tl
    });
    let base_id = store.alloc_node_id();
    let _ = store.commit(
        "main",
        "Create default raster layer",
        AuthorKind::Human,
        KernelCommand::MutateSceneTree(TreeOp::CreateNode {
            id: base_id,
            parent: NodeId(0),
            index: None,
            name: "Layer 1".to_owned(),
            kind: NodeKind::Raster,
            semantic: SemanticMeta {
                role: SemanticRole::BaseColor,
                ..Default::default()
            },
        }),
    );

    let router = McpToolRouter::new(store);
    if let Some(tl) = timelapse {
        router.with_timelapse(tl)
    } else {
        router
    }
}

fn handle_connection(mut stream: TcpStream, state: &SharedRemoteState) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));

    let req = match read_http_request(&mut stream) {
        Ok(r) => r,
        Err((status, msg)) => {
            write_json_error(&mut stream, status, &msg);
            return;
        }
    };

    let (path, query) = match req.target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (req.target.as_str(), ""),
    };

    if req.method == "GET" && path == "/v1/health" {
        let body = serde_json::json!({
            "ok": true,
            "protocol": REMOTE_PROTOCOL_VERSION,
            "version": crate::app_version(),
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "gpu_backend": state.gpu_backend,
            "gpu_adapter": state.gpu_adapter,
            "auth_required": state.token.is_some(),
        })
        .to_string();
        let _ = write_http_response(
            &mut stream,
            "200 OK",
            "application/json",
            &[],
            body.as_bytes(),
        );
        return;
    }

    if !is_authorized(&req.headers, state.token.as_deref()) {
        write_json_error(&mut stream, "401 Unauthorized", "unauthorized");
        return;
    }

    match (req.method.as_str(), path) {
        ("GET", "/v1/status") => {
            let Ok(router) = state.router.lock() else {
                write_json_error(&mut stream, "500 Internal Server Error", "router poisoned");
                return;
            };
            let status = build_status_payload(&router, state);
            match serde_json::to_string(&status) {
                Ok(body) => {
                    let _ = write_http_response(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        &[],
                        body.as_bytes(),
                    );
                }
                Err(err) => write_json_error(
                    &mut stream,
                    "500 Internal Server Error",
                    &format!("serialize status failed: {err}"),
                ),
            }
        }
        ("GET", "/v1/preview") => {
            let max_dim = query_param(query, "max_dim")
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(512)
                .clamp(64, 2048);
            let requested_branch = query_param(query, "branch").unwrap_or("main");
            let as_json = query_param(query, "format") == Some("json");

            let Ok(router) = state.router.lock() else {
                write_json_error(&mut stream, "500 Internal Server Error", "router poisoned");
                return;
            };
            let branch = resolve_preview_branch(&router, requested_branch);
            let revision = state.revision.load(Ordering::Relaxed);
            match router.canvas_capture_view_with_rgba(CanvasCaptureViewParams {
                branch,
                roi: None,
                max_dim: Some(max_dim),
                grid_step_px: None,
                draw_bounds_overlay: false,
                include_png_base64: false,
            }) {
                Ok((meta, rgba)) => match encode_rgba_to_png(&rgba, meta.width, meta.height) {
                    Ok(png_bytes) => {
                        let rev_header = revision.to_string();
                        let extra = [("X-Saier-Revision", rev_header.as_str())];
                        if as_json {
                            let body = serde_json::json!({
                                "ok": true,
                                "revision": revision,
                                "width": meta.width,
                                "height": meta.height,
                                "png_base64": BASE64.encode(&png_bytes),
                            })
                            .to_string();
                            let _ = write_http_response(
                                &mut stream,
                                "200 OK",
                                "application/json",
                                &extra,
                                body.as_bytes(),
                            );
                        } else {
                            let _ = write_http_response(
                                &mut stream,
                                "200 OK",
                                "image/png",
                                &extra,
                                &png_bytes,
                            );
                        }
                    }
                    Err(err) => write_json_error(
                        &mut stream,
                        "500 Internal Server Error",
                        &format!("PNG encode failed: {err}"),
                    ),
                },
                Err(err) => {
                    write_json_error(&mut stream, "400 Bad Request", &err.to_string());
                }
            }
        }
        ("GET", "/v1/project") => {
            let (bytes, revision) = {
                let Ok(router) = state.router.lock() else {
                    write_json_error(&mut stream, "500 Internal Server Error", "router poisoned");
                    return;
                };
                (
                    router.export_project_snapshot(),
                    state.revision.load(Ordering::Relaxed),
                )
            };
            match bytes {
                Ok(data) => {
                    let rev = revision.to_string();
                    let extra = [
                        ("X-Saier-Revision", rev.as_str()),
                        (
                            "Content-Disposition",
                            "attachment; filename=\"remote-session.saier\"",
                        ),
                    ];
                    let _ = write_http_response(
                        &mut stream,
                        "200 OK",
                        "application/octet-stream",
                        &extra,
                        &data,
                    );
                }
                Err(err) => write_json_error(
                    &mut stream,
                    "500 Internal Server Error",
                    &format!("failed to read saved snapshot: {err}"),
                ),
            }
        }
        ("POST", "/v1/project") => {
            if req.body.is_empty() {
                write_json_error(&mut stream, "400 Bad Request", "empty .saier body");
                return;
            }
            let response = {
                let Ok(mut router) = state.router.lock() else {
                    write_json_error(&mut stream, "500 Internal Server Error", "router poisoned");
                    return;
                };
                match router.import_project_snapshot(&req.body) {
                    Ok(()) => {
                        let rev = state.revision.fetch_add(1, Ordering::Relaxed) + 1;
                        let (cw, ch, layers) = main_canvas_meta(&router);
                        Ok(serde_json::json!({
                            "ok": true,
                            "revision": rev,
                            "canvas_width": cw,
                            "canvas_height": ch,
                            "layer_count": layers,
                        })
                        .to_string())
                    }
                    Err(err) => Err(err),
                }
            };
            match response {
                Ok(body) => {
                    let _ = write_http_response(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        &[],
                        body.as_bytes(),
                    );
                }
                Err(err) => {
                    let status = match &err {
                        McpError::Io(_) | McpError::Storage(saier_storage::StorageError::Io(_)) => {
                            "500 Internal Server Error"
                        }
                        McpError::Storage(saier_storage::StorageError::ExternalConflict {
                            ..
                        }) => "409 Conflict",
                        _ => "400 Bad Request",
                    };
                    write_json_error(&mut stream, status, &err.to_string());
                }
            }
        }
        ("GET", "/v1/trajectory") => {
            let Ok(router) = state.router.lock() else {
                write_json_error(&mut stream, "500 Internal Server Error", "router poisoned");
                return;
            };
            match router.recording_export(RecordingExportParams {
                kind: RecordingExportKind::TrajectoryJson,
                branch: "main".to_owned(),
                output_path: None,
                max_dim: None,
                target_seconds: None,
                end_hold_secs: None,
                fps: None,
                progress: None,
                paper_rgba: None,
                include_png_base64: false,
                show_cursor: true,
                include_hover: true,
                animate_fills: true,
            }) {
                Ok(result) => match serde_json::to_string(&result.trajectory) {
                    Ok(body) => {
                        let _ = write_http_response(
                            &mut stream,
                            "200 OK",
                            "application/json",
                            &[],
                            body.as_bytes(),
                        );
                    }
                    Err(err) => write_json_error(
                        &mut stream,
                        "500 Internal Server Error",
                        &format!("trajectory serialize failed: {err}"),
                    ),
                },
                Err(err) => {
                    write_json_error(&mut stream, "500 Internal Server Error", &err.to_string())
                }
            }
        }
        ("POST", "/v1/mcp") => {
            let body_str = match std::str::from_utf8(&req.body) {
                Ok(s) => s,
                Err(_) => {
                    write_json_error(&mut stream, "400 Bad Request", "request body must be UTF-8");
                    return;
                }
            };
            let reply = {
                let Ok(mut router) = state.router.lock() else {
                    write_json_error(&mut stream, "500 Internal Server Error", "router poisoned");
                    return;
                };
                let before_fp = state_fingerprint(&router);
                let out = handle_json_rpc_line(&mut router, crate::app_version(), body_str);
                let after_fp = state_fingerprint(&router);
                if before_fp != after_fp {
                    state.revision.fetch_add(1, Ordering::Relaxed);
                    if let Err(err) = maybe_autosave(&mut router, state) {
                        write_autosave_error(&mut stream, &err);
                        return;
                    }
                }
                out
            };
            match reply {
                Some(json) => {
                    let rev = state.revision.load(Ordering::Relaxed).to_string();
                    let extra = [("X-Saier-Revision", rev.as_str())];
                    let _ = write_http_response(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        &extra,
                        json.as_bytes(),
                    );
                }
                None => {
                    let _ =
                        write_http_response(&mut stream, "204 No Content", "text/plain", &[], &[]);
                }
            }
        }
        ("POST", "/v1/proposal/accept") => {
            handle_proposal_action(&mut stream, state, &req.body, true);
        }
        ("POST", "/v1/proposal/discard") => {
            handle_proposal_action(&mut stream, state, &req.body, false);
        }
        _ => write_json_error(
            &mut stream,
            "404 Not Found",
            &format!("unknown route: {} {path}", req.method),
        ),
    }
}

fn handle_proposal_action(
    stream: &mut TcpStream,
    state: &SharedRemoteState,
    body: &[u8],
    accept: bool,
) {
    let parsed: ProposalActionBody = match serde_json::from_slice(body) {
        Ok(p) => p,
        Err(err) => {
            write_json_error(
                stream,
                "400 Bad Request",
                &format!("invalid proposal action: {err}"),
            );
            return;
        }
    };
    let proposal_id = parsed.proposal_id;
    if proposal_id.trim().is_empty() {
        write_json_error(stream, "400 Bad Request", "proposal_id is required");
        return;
    }
    let branch = if proposal_id.starts_with("proposal/") {
        proposal_id.clone()
    } else {
        format!("proposal/{proposal_id}")
    };

    let Ok(mut router) = state.router.lock() else {
        write_json_error(stream, "500 Internal Server Error", "router poisoned");
        return;
    };
    // Check and act under the same lock. Never fall back to another reviewer's proposal.
    if parsed
        .expected_revision
        .is_some_and(|rev| rev != state.revision.load(Ordering::Relaxed))
        || router.store().head_commit_id(&branch).is_err()
    {
        write_json_error(
            stream,
            "409 Conflict",
            "Proposal changed. Refresh the preview and review it again.",
        );
        return;
    }

    // Use the same change tracking as MCP tools, including the bound autosave target.
    let tool = if accept {
        "proposal_commit"
    } else {
        "proposal_discard"
    };
    match router.dispatch(tool, serde_json::json!({ "proposal_id": proposal_id })) {
        Ok(_) => {
            let rev = state.revision.fetch_add(1, Ordering::Relaxed) + 1;
            if let Err(err) = maybe_autosave(&mut router, state) {
                write_autosave_error(stream, &err);
                return;
            }
            let resp = serde_json::json!({
                "ok": true,
                "action": if accept { "accepted" } else { "discarded" },
                "proposal_id": proposal_id,
                "revision": rev,
            })
            .to_string();
            let _ = write_http_response(stream, "200 OK", "application/json", &[], resp.as_bytes());
        }
        Err(err) => write_json_error(stream, "400 Bad Request", &err.to_string()),
    }
}

fn state_fingerprint(router: &McpToolRouter) -> (Vec<(String, u64)>, u64) {
    let mut branches = router.store().branches();
    branches.sort();
    let heads = branches
        .into_iter()
        .map(|b| {
            let id = router.store().head_commit_id(&b).map(|c| c.0).unwrap_or(0);
            (b, id)
        })
        .collect();
    (heads, router.trajectory().revision())
}

fn first_active_proposal(router: &McpToolRouter) -> Option<String> {
    router
        .store()
        .branches()
        .into_iter()
        .filter(|b| b.starts_with("proposal/"))
        .min()
}

fn resolve_preview_branch(router: &McpToolRouter, requested: &str) -> String {
    if requested == "proposal" {
        return first_active_proposal(router).unwrap_or_else(|| "main".to_owned());
    }
    requested.to_owned()
}

fn main_canvas_meta(router: &McpToolRouter) -> (u32, u32, usize) {
    router
        .store()
        .snapshot("main")
        .map(|snap| {
            let (w, h) = snap.canvas_size;
            (w, h, snap.nodes.len().saturating_sub(1))
        })
        .unwrap_or((0, 0, 0))
}

fn build_status_payload(router: &McpToolRouter, state: &SharedRemoteState) -> NodeStatusPayload {
    let (canvas_width, canvas_height, layer_count) = main_canvas_meta(router);
    let active_proposal_id = first_active_proposal(router);
    let has_active_proposal = active_proposal_id.is_some();
    let trajectory_stroke_count = router
        .recording_get_status(RecordingGetStatusParams {
            flush: false,
            include_strokes: false,
            include_zstd_base64: false,
        })
        .map(|s| s.trajectory.stroke_count)
        .unwrap_or(0);

    NodeStatusPayload {
        ok: true,
        protocol: REMOTE_PROTOCOL_VERSION,
        version: crate::app_version(),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        gpu_backend: state.gpu_backend.clone(),
        gpu_adapter: state.gpu_adapter.clone(),
        revision: state.revision.load(Ordering::Relaxed),
        canvas_width,
        canvas_height,
        layer_count,
        has_active_proposal,
        active_proposal_id,
        project_path: state
            .project_path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned()),
        trajectory_stroke_count,
    }
}

fn maybe_autosave(router: &mut McpToolRouter, state: &SharedRemoteState) -> Result<(), McpError> {
    if state.autosave {
        if let Some(ref project_path) = state.project_path {
            router.autosave_project_if_changed(project_path, state.loaded_existing)?;
        }
    }
    Ok(())
}

fn write_autosave_error(stream: &mut TcpStream, err: &McpError) {
    let status = match err {
        McpError::Storage(saier_storage::StorageError::ExternalConflict { .. }) => "409 Conflict",
        _ => "500 Internal Server Error",
    };
    write_json_error(stream, status, &format!("Change applied in memory but autosave failed. Download /v1/project before restarting: {err}"));
}

fn is_authorized(headers: &HashMap<String, String>, expected_token: Option<&str>) -> bool {
    let Some(expected) = expected_token else {
        return true;
    };
    let Some(auth) = headers.get("authorization") else {
        return false;
    };
    let Some(provided) = auth
        .strip_prefix("Bearer ")
        .or_else(|| auth.strip_prefix("bearer "))
    else {
        return false;
    };
    constant_time_eq(provided.trim().as_bytes(), expected.as_bytes())
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

struct HttpRequest {
    method: String,
    target: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn read_http_request(stream: &mut TcpStream) -> Result<HttpRequest, (&'static str, String)> {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let started = Instant::now();
    let header_end;

    loop {
        if let Some(pos) = find_header_end(&buf) {
            header_end = pos;
            break;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return Err((
                "431 Request Header Fields Too Large",
                "headers too large".to_owned(),
            ));
        }
        if started.elapsed() > IO_TIMEOUT {
            return Err(("408 Request Timeout", "header read timeout".to_owned()));
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Err(("400 Bad Request", "empty request".to_owned())),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(err)
                if err.kind() == std::io::ErrorKind::WouldBlock
                    || err.kind() == std::io::ErrorKind::TimedOut =>
            {
                return Err(("408 Request Timeout", "header read timeout".to_owned()));
            }
            Err(err) => return Err(("400 Bad Request", format!("read failed: {err}"))),
        }
    }

    let header_str = std::str::from_utf8(&buf[..header_end])
        .map_err(|_| ("400 Bad Request", "invalid header UTF-8".to_owned()))?;
    let mut lines = header_str.split("\r\n");
    let request_line = lines
        .next()
        .ok_or(("400 Bad Request", "missing request line".to_owned()))?;
    let mut parts = request_line.split_whitespace();
    let method = parts
        .next()
        .ok_or(("400 Bad Request", "missing method".to_owned()))?
        .to_owned();
    let target = parts
        .next()
        .ok_or(("400 Bad Request", "missing target".to_owned()))?
        .to_owned();

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        }
    }

    let content_length: usize = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    let path_only = target.split_once('?').map_or(target.as_str(), |(p, _)| p);
    let max_body = if path_only == "/v1/project" {
        MAX_PROJECT_BODY_BYTES
    } else {
        MAX_JSON_BODY_BYTES
    };
    if content_length > max_body {
        return Err((
            "413 Payload Too Large",
            format!("body exceeds limit of {max_body} bytes"),
        ));
    }

    let body_start = header_end + 4;
    let mut body = Vec::with_capacity(content_length);
    if buf.len() > body_start {
        body.extend_from_slice(&buf[body_start..]);
    }
    while body.len() < content_length {
        if started.elapsed() > IO_TIMEOUT {
            return Err(("408 Request Timeout", "body read timeout".to_owned()));
        }
        let remain = content_length - body.len();
        let to_read = remain.min(chunk.len());
        match stream.read(&mut chunk[..to_read]) {
            Ok(0) => return Err(("400 Bad Request", "unexpected EOF in body".to_owned())),
            Ok(n) => body.extend_from_slice(&chunk[..n]),
            Err(err)
                if err.kind() == std::io::ErrorKind::WouldBlock
                    || err.kind() == std::io::ErrorKind::TimedOut =>
            {
                return Err(("408 Request Timeout", "body read timeout".to_owned()));
            }
            Err(err) => return Err(("400 Bad Request", format!("body read failed: {err}"))),
        }
    }
    body.truncate(content_length);

    Ok(HttpRequest {
        method,
        target,
        headers,
        body,
    })
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn query_param<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(v);
            }
        }
    }
    None
}

fn write_json_error(stream: &mut TcpStream, status: &str, message: &str) {
    let body = serde_json::json!({
        "ok": false,
        "error": message,
    })
    .to_string();
    let _ = write_http_response(stream, status, "application/json", &[], body.as_bytes());
}

fn write_http_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    extra_headers: &[(&str, &str)],
    body: &[u8],
) -> std::io::Result<()> {
    let mut header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra_headers {
        header.push_str(k);
        header.push_str(": ");
        header.push_str(v);
        header.push_str("\r\n");
    }
    header.push_str("\r\n");
    stream.write_all(header.as_bytes())?;
    if !body.is_empty() {
        stream.write_all(body)?;
    }
    stream.flush()
}
