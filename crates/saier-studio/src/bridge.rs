use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use saier_mcp::{decode_png_to_rgba, encode_rgba_to_png};
use saier_scene::BlendMode;
use serde::{Deserialize, Serialize};

use crate::perspective::CameraSpec;

pub const DEFAULT_BRIDGE_PORT: u16 = 47392;
pub const BRIDGE_PROTOCOL_VERSION: &str = "saier.blender-bridge.v1";
const MAX_HTTP_BODY_BYTES: usize = 32 * 1024 * 1024;

/// Resolves the configured bridge port from `SAIER_BRIDGE_PORT` or [`DEFAULT_BRIDGE_PORT`].
#[must_use]
pub fn configured_bridge_port() -> u16 {
    std::env::var("SAIER_BRIDGE_PORT")
        .ok()
        .and_then(|s| s.trim().parse::<u16>().ok())
        .filter(|&p| p > 0)
        .unwrap_or(DEFAULT_BRIDGE_PORT)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BridgePassKind {
    Shaded,
    LineArt,
    Depth,
    Normal,
    #[serde(rename = "shadow_ao")]
    ShadowAo,
    Emission,
    #[serde(rename = "object_id")]
    ObjectId,
}

impl BridgePassKind {
    #[must_use]
    pub const fn slot_key(self) -> &'static str {
        match self {
            Self::Shaded => "blender:shaded",
            Self::LineArt => "blender:lineart",
            Self::Depth => "blender:depth",
            Self::Normal => "blender:normal",
            Self::ShadowAo => "blender:shadow_ao",
            Self::Emission => "blender:emission",
            Self::ObjectId => "blender:object_id",
        }
    }

    #[must_use]
    pub const fn default_layer_name(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::Shaded, true) => "Blender · 白模光影",
            (Self::Shaded, false) => "Blender · Shaded",
            (Self::LineArt, true) => "Blender · 线稿参考",
            (Self::LineArt, false) => "Blender · Line Art",
            (Self::Depth, true) => "Blender · 深度通道",
            (Self::Depth, false) => "Blender · Depth",
            (Self::Normal, true) => "Blender · 法线通道",
            (Self::Normal, false) => "Blender · Normal",
            (Self::ShadowAo, true) => "Blender · 阴影与环境遮蔽",
            (Self::ShadowAo, false) => "Blender · Shadow & AO",
            (Self::Emission, true) => "Blender · 自发光溢出",
            (Self::Emission, false) => "Blender · Emission Glow",
            (Self::ObjectId, true) => "Blender · 物体选区 ID",
            (Self::ObjectId, false) => "Blender · Object ID",
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BridgePassBlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    #[serde(alias = "Add")]
    AddGlow,
}

impl BridgePassBlendMode {
    #[must_use]
    pub const fn to_scene_blend(self) -> BlendMode {
        match self {
            Self::Normal => BlendMode::Normal,
            Self::Multiply => BlendMode::Multiply,
            Self::Screen => BlendMode::Screen,
            Self::Overlay => BlendMode::Overlay,
            Self::AddGlow => BlendMode::AddGlow,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BridgeCameraPayload {
    pub focal_length_mm: f32,
    pub sensor_width_mm: f32,
    pub sensor_height_mm: f32,
    pub location: [f32; 3],
    pub rotation_matrix_3x3: [[f32; 3]; 3],
    pub resolution: [u32; 2],
    #[serde(default = "default_projection_type")]
    pub projection_type: String,
}

fn default_projection_type() -> String {
    "PERSP".to_owned()
}

impl BridgeCameraPayload {
    #[must_use]
    pub fn to_camera_spec(&self) -> CameraSpec {
        CameraSpec {
            focal_length_mm: self.focal_length_mm.max(4.0),
            sensor_width_mm: self.sensor_width_mm.max(1.0),
            sensor_height_mm: self.sensor_height_mm.max(1.0),
            location: self.location,
            rotation_3x3: self.rotation_matrix_3x3,
            z_up: true,
            ortho: self.projection_type.eq_ignore_ascii_case("ORTHO"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BridgePassPayload {
    pub kind: BridgePassKind,
    pub png_base64: String,
    #[serde(default)]
    pub auto_white_to_alpha: bool,
    #[serde(default = "default_opacity")]
    pub opacity: f32,
    #[serde(default)]
    pub blend_mode: BridgePassBlendMode,
    #[serde(default)]
    pub slot_name: Option<String>,
    #[serde(default)]
    pub layer_name: Option<String>,
    #[serde(default)]
    pub insert_above_active: bool,
}

const fn default_opacity() -> f32 {
    1.0
}

const fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BridgeSyncRequest {
    pub scene_name: String,
    #[serde(default)]
    pub blender_version: Option<String>,
    #[serde(default)]
    pub frame: Option<i32>,
    #[serde(default)]
    pub camera: Option<BridgeCameraPayload>,
    pub passes: Vec<BridgePassPayload>,
    #[serde(default = "default_true")]
    pub auto_perspective_guide: bool,
    #[serde(default)]
    pub ref_plane_depth_norm: Option<f32>,
}

/// Already-decoded pass image delivered to [`crate::controller::StudioController`].
#[derive(Clone, Debug)]
pub struct BridgeDecodedPass {
    pub kind: BridgePassKind,
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub auto_white_to_alpha: bool,
    pub opacity: f32,
    pub blend_mode: BlendMode,
    pub slot_name: Option<String>,
    pub layer_name: Option<String>,
    pub insert_above_active: bool,
}

/// Decoded Blender sync message ready for non-blocking main-thread layer application.
#[derive(Clone, Debug)]
pub struct BridgeDecodedSync {
    pub scene_name: String,
    pub blender_version: Option<String>,
    pub frame: Option<i32>,
    pub camera: Option<CameraSpec>,
    pub source_resolution: Option<[u32; 2]>,
    pub passes: Vec<BridgeDecodedPass>,
    pub auto_perspective_guide: bool,
    pub ref_plane_depth_norm: Option<f32>,
}

/// Latest exported RGBA snapshots served on `GET /v1/canvas` for Saier -> Blender pull.
#[derive(Clone, Debug)]
pub struct BridgeExportSnapshot {
    pub width: u32,
    pub height: u32,
    pub composite_rgba: Vec<u8>,
    pub active_layer_rgba: Vec<u8>,
    pub art_2d_rgba: Vec<u8>,
}

impl BridgeExportSnapshot {
    #[must_use]
    pub fn empty(width: u32, height: u32) -> Self {
        let len = (width as usize) * (height as usize) * 4;
        Self {
            width,
            height,
            composite_rgba: vec![0u8; len],
            active_layer_rgba: vec![0u8; len],
            art_2d_rgba: vec![0u8; len],
        }
    }
}

/// Thread-safe loopback HTTP/1.1 bridge server (`127.0.0.1`) for Blender 5.2 LTS live sync.
pub struct BridgeServer {
    addr: SocketAddr,
    shutdown: Arc<AtomicBool>,
    sync_count: Arc<AtomicU64>,
    client_active: Arc<AtomicBool>,
    last_scene: Arc<Mutex<Option<String>>>,
    rx: Mutex<mpsc::Receiver<BridgeDecodedSync>>,
    join_handle: Option<JoinHandle<()>>,
}

impl BridgeServer {
    pub fn start(
        port: u16,
        canvas_size: (u32, u32),
        export_cache: Arc<Mutex<BridgeExportSnapshot>>,
    ) -> Result<Self, String> {
        let listener = TcpListener::bind(("127.0.0.1", port))
            .map_err(|e| format!("无法绑定 Blender 桥接端口 127.0.0.1:{port}: {e}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("无法设置桥接监听器非阻塞模式: {e}"))?;
        let addr = listener
            .local_addr()
            .map_err(|e| format!("无法读取桥接监听地址: {e}"))?;

        let shutdown = Arc::new(AtomicBool::new(false));
        let sync_count = Arc::new(AtomicU64::new(0));
        let client_active = Arc::new(AtomicBool::new(false));
        let last_scene = Arc::new(Mutex::new(None));
        let (tx, rx) = mpsc::channel();

        let thread_shutdown = Arc::clone(&shutdown);
        let thread_sync_count = Arc::clone(&sync_count);
        let thread_client_active = Arc::clone(&client_active);
        let thread_last_scene = Arc::clone(&last_scene);

        let handle = thread::Builder::new()
            .name("saier-blender-bridge".to_owned())
            .spawn(move || {
                while !thread_shutdown.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _peer)) => {
                            let _ = stream.set_nonblocking(false);
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                            let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                            handle_connection(
                                stream,
                                addr.port(),
                                canvas_size,
                                &export_cache,
                                &tx,
                                &thread_sync_count,
                                &thread_client_active,
                                &thread_last_scene,
                            );
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(25));
                        }
                        Err(_) => {
                            thread::sleep(Duration::from_millis(50));
                        }
                    }
                }
            })
            .map_err(|e| format!("无法启动 Blender 桥接线程: {e}"))?;

        Ok(Self {
            addr,
            shutdown,
            sync_count,
            client_active,
            last_scene,
            rx: Mutex::new(rx),
            join_handle: Some(handle),
        })
    }

    #[must_use]
    pub const fn addr(&self) -> SocketAddr {
        self.addr
    }

    #[must_use]
    pub const fn port(&self) -> u16 {
        self.addr.port()
    }

    #[must_use]
    pub fn sync_count(&self) -> u64 {
        self.sync_count.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn has_active_client(&self) -> bool {
        self.client_active.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn last_scene(&self) -> Option<String> {
        self.last_scene.lock().ok().and_then(|g| g.clone())
    }

    /// Non-blocking drain of all decoded Blender sync events queued since the previous poll.
    #[must_use]
    pub fn poll_events(&self) -> Vec<BridgeDecodedSync> {
        let mut out = Vec::new();
        if let Ok(rx) = self.rx.lock() {
            while let Ok(ev) = rx.try_recv() {
                out.push(ev);
            }
        }
        out
    }

    pub fn stop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for BridgeServer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_connection(
    mut stream: TcpStream,
    port: u16,
    canvas_size: (u32, u32),
    export_cache: &Arc<Mutex<BridgeExportSnapshot>>,
    tx: &mpsc::Sender<BridgeDecodedSync>,
    sync_count: &Arc<AtomicU64>,
    client_active: &Arc<AtomicBool>,
    last_scene: &Arc<Mutex<Option<String>>>,
) {
    let req = match read_http_request(&mut stream) {
        Ok(r) => r,
        Err((status, msg)) => {
            let body = serde_json::json!({ "ok": false, "error": msg }).to_string();
            let _ = write_http_response(&mut stream, status, "application/json", body.as_bytes());
            return;
        }
    };

    let (path, query) = req
        .target
        .split_once('?')
        .map_or((req.target.as_str(), ""), |(p, q)| (p, q));

    match (req.method.as_str(), path) {
        ("GET", "/v1/health") => {
            client_active.store(true, Ordering::Relaxed);
            let scene = last_scene.lock().ok().and_then(|g| g.clone());
            let body = serde_json::json!({
                "ok": true,
                "protocol": BRIDGE_PROTOCOL_VERSION,
                "app": crate::APP_NAME_EN,
                "port": port,
                "canvas_size": [canvas_size.0, canvas_size.1],
                "sync_count": sync_count.load(Ordering::Relaxed),
                "last_scene": scene,
            })
            .to_string();
            let _ = write_http_response(&mut stream, "200 OK", "application/json", body.as_bytes());
        }
        ("POST", "/v1/sync") => {
            client_active.store(true, Ordering::Relaxed);
            let parsed: BridgeSyncRequest = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(err) => {
                    let body = serde_json::json!({
                        "ok": false,
                        "error": format!("invalid sync JSON: {err}")
                    })
                    .to_string();
                    let _ = write_http_response(
                        &mut stream,
                        "400 Bad Request",
                        "application/json",
                        body.as_bytes(),
                    );
                    return;
                }
            };
            if parsed.passes.is_empty() {
                let body = serde_json::json!({
                    "ok": false,
                    "error": "passes array must contain at least one pass"
                })
                .to_string();
                let _ = write_http_response(
                    &mut stream,
                    "400 Bad Request",
                    "application/json",
                    body.as_bytes(),
                );
                return;
            }

            let mut decoded_passes = Vec::with_capacity(parsed.passes.len());
            for pass in &parsed.passes {
                let png_bytes = match BASE64.decode(pass.png_base64.trim()) {
                    Ok(b) => b,
                    Err(err) => {
                        let body = serde_json::json!({
                            "ok": false,
                            "error": format!("invalid pass base64: {err}")
                        })
                        .to_string();
                        let _ = write_http_response(
                            &mut stream,
                            "400 Bad Request",
                            "application/json",
                            body.as_bytes(),
                        );
                        return;
                    }
                };
                let (rgba, width, height) = match decode_png_to_rgba(&png_bytes) {
                    Ok(v) => v,
                    Err(err) => {
                        let body = serde_json::json!({
                            "ok": false,
                            "error": format!("invalid pass PNG: {err}")
                        })
                        .to_string();
                        let _ = write_http_response(
                            &mut stream,
                            "400 Bad Request",
                            "application/json",
                            body.as_bytes(),
                        );
                        return;
                    }
                };
                decoded_passes.push(BridgeDecodedPass {
                    kind: pass.kind,
                    rgba,
                    width,
                    height,
                    auto_white_to_alpha: pass.auto_white_to_alpha,
                    opacity: pass.opacity.clamp(0.0, 1.0),
                    blend_mode: pass.blend_mode.to_scene_blend(),
                    slot_name: pass.slot_name.clone(),
                    layer_name: pass.layer_name.clone(),
                    insert_above_active: pass.insert_above_active,
                });
            }

            let count = decoded_passes.len();
            let has_camera = parsed.camera.is_some();
            let source_resolution = parsed.camera.as_ref().map(|c| c.resolution);
            let event = BridgeDecodedSync {
                scene_name: parsed.scene_name.clone(),
                blender_version: parsed.blender_version,
                frame: parsed.frame,
                camera: parsed
                    .camera
                    .as_ref()
                    .map(BridgeCameraPayload::to_camera_spec),
                source_resolution,
                passes: decoded_passes,
                auto_perspective_guide: parsed.auto_perspective_guide,
                ref_plane_depth_norm: parsed.ref_plane_depth_norm,
            };

            if tx.send(event).is_err() {
                let body = serde_json::json!({
                    "ok": false,
                    "error": "bridge receiver closed"
                })
                .to_string();
                let _ = write_http_response(
                    &mut stream,
                    "503 Service Unavailable",
                    "application/json",
                    body.as_bytes(),
                );
                return;
            }

            sync_count.fetch_add(1, Ordering::Relaxed);
            if let Ok(mut guard) = last_scene.lock() {
                *guard = Some(parsed.scene_name);
            }

            let resp = serde_json::json!({
                "ok": true,
                "received_passes": count,
                "has_camera": has_camera,
                "message": "synced to Saier Studio"
            })
            .to_string();
            let _ = write_http_response(&mut stream, "200 OK", "application/json", resp.as_bytes());
        }
        ("GET", "/v1/canvas") => {
            client_active.store(true, Ordering::Relaxed);
            let mode_str = match query_param(query, "mode") {
                Some("active_layer") => "active_layer",
                Some("all_2d") => "all_2d",
                _ => "composite",
            };
            let as_json = query_param(query, "format") == Some("json");
            let snapshot = export_cache
                .lock()
                .map(|g| g.clone())
                .unwrap_or_else(|_| BridgeExportSnapshot::empty(canvas_size.0, canvas_size.1));
            let pixels = match mode_str {
                "active_layer" => &snapshot.active_layer_rgba,
                "all_2d" => &snapshot.art_2d_rgba,
                _ => &snapshot.composite_rgba,
            };
            match encode_rgba_to_png(pixels, snapshot.width, snapshot.height) {
                Ok(png_bytes) => {
                    if as_json {
                        let body = serde_json::json!({
                            "ok": true,
                            "width": snapshot.width,
                            "height": snapshot.height,
                            "mode": mode_str,
                            "png_base64": BASE64.encode(&png_bytes),
                        })
                        .to_string();
                        let _ = write_http_response(
                            &mut stream,
                            "200 OK",
                            "application/json",
                            body.as_bytes(),
                        );
                    } else {
                        let _ = write_http_response(&mut stream, "200 OK", "image/png", &png_bytes);
                    }
                }
                Err(err) => {
                    let body = serde_json::json!({
                        "ok": false,
                        "error": format!("PNG encode failed: {err}")
                    })
                    .to_string();
                    let _ = write_http_response(
                        &mut stream,
                        "500 Internal Server Error",
                        "application/json",
                        body.as_bytes(),
                    );
                }
            }
        }
        _ => {
            let body = serde_json::json!({
                "ok": false,
                "error": format!("unknown route: {} {}", req.method, path)
            })
            .to_string();
            let _ = write_http_response(
                &mut stream,
                "404 Not Found",
                "application/json",
                body.as_bytes(),
            );
        }
    }
}

struct HttpRequest {
    method: String,
    target: String,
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
        if buf.len() > 64 * 1024 {
            return Err((
                "431 Request Header Fields Too Large",
                "headers too large".to_owned(),
            ));
        }
        if started.elapsed() > Duration::from_secs(5) {
            return Err(("408 Request Timeout", "header read timeout".to_owned()));
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Err(("400 Bad Request", "unexpected EOF in headers".to_owned())),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) => return Err(("400 Bad Request", format!("socket read error: {e}"))),
        }
    }

    let header_str = std::str::from_utf8(&buf[..header_end])
        .map_err(|_| ("400 Bad Request", "non-UTF8 HTTP headers".to_owned()))?;
    let mut lines = header_str.split("\r\n");
    let req_line = lines
        .next()
        .ok_or(("400 Bad Request", "missing HTTP request line".to_owned()))?;
    let mut req_parts = req_line.split_whitespace();
    let method = req_parts
        .next()
        .ok_or(("400 Bad Request", "missing HTTP method".to_owned()))?
        .to_ascii_uppercase();
    let target = req_parts
        .next()
        .ok_or(("400 Bad Request", "missing HTTP target".to_owned()))?
        .to_owned();

    let mut content_length = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_length = v
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| ("400 Bad Request", "invalid Content-Length".to_owned()))?;
            }
        }
    }

    if content_length > MAX_HTTP_BODY_BYTES {
        return Err((
            "413 Payload Too Large",
            "payload exceeds 32 MiB limit".to_owned(),
        ));
    }

    let body_start = header_end + 4;
    let mut body = Vec::with_capacity(content_length);
    if buf.len() > body_start {
        let already = &buf[body_start..];
        let take = already.len().min(content_length);
        body.extend_from_slice(&already[..take]);
    }
    while body.len() < content_length {
        if started.elapsed() > Duration::from_secs(10) {
            return Err(("408 Request Timeout", "body read timeout".to_owned()));
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Err(("400 Bad Request", "unexpected EOF in body".to_owned())),
            Ok(n) => {
                let need = content_length - body.len();
                body.extend_from_slice(&chunk[..n.min(need)]);
            }
            Err(e) => return Err(("400 Bad Request", format!("body read error: {e}"))),
        }
    }

    Ok(HttpRequest {
        method,
        target,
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

fn write_http_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_sync_request_deserializes_legacy_and_extended_passes() {
        let json = r#"{
            "scene_name": "PosterScene",
            "passes": [
                {
                    "kind": "shaded",
                    "png_base64": "AAAA"
                },
                {
                    "kind": "depth",
                    "png_base64": "BBBB",
                    "opacity": 0.0
                },
                {
                    "kind": "shaded",
                    "png_base64": "CCCC",
                    "slot_name": "col:FG_Text",
                    "layer_name": "Blender · FG_Text",
                    "insert_above_active": true
                }
            ]
        }"#;
        let parsed: BridgeSyncRequest = serde_json::from_str(json).expect("valid bridge JSON");
        assert_eq!(parsed.passes.len(), 3);
        assert_eq!(parsed.passes[0].slot_name, None);
        assert!(!parsed.passes[0].insert_above_active);
        assert_eq!(parsed.passes[1].kind, BridgePassKind::Depth);
        assert_eq!(parsed.passes[2].slot_name.as_deref(), Some("col:FG_Text"));
        assert_eq!(
            parsed.passes[2].layer_name.as_deref(),
            Some("Blender · FG_Text")
        );
        assert!(parsed.passes[2].insert_above_active);
    }
}
