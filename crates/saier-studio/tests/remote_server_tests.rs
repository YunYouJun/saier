use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};

use saier_studio::remote_server::{
    RemoteHeadlessServer, RemoteServeOptions, REMOTE_PROTOCOL_VERSION,
};

struct RawHttpResponse {
    status: u16,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn http_request(
    addr: SocketAddr,
    method: &str,
    target: &str,
    token: Option<&str>,
    content_type: Option<&str>,
    body: &[u8],
) -> RawHttpResponse {
    let mut stream = TcpStream::connect(addr).expect("connect to remote server");
    let mut req = format!(
        "{method} {target} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    if let Some(t) = token {
        req.push_str(&format!("Authorization: Bearer {t}\r\n"));
    }
    if let Some(ct) = content_type {
        req.push_str(&format!("Content-Type: {ct}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).unwrap();
    if !body.is_empty() {
        stream.write_all(body).unwrap();
    }
    stream.flush().unwrap();

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let header_end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("HTTP response header terminator");
    let header_str = std::str::from_utf8(&raw[..header_end]).unwrap();
    let mut lines = header_str.split("\r\n");
    let status_line = lines.next().unwrap();
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        }
    }
    RawHttpResponse {
        status,
        headers,
        body: raw[header_end + 4..].to_vec(),
    }
}

fn start_test_server(token: &str) -> RemoteHeadlessServer {
    RemoteHeadlessServer::start(RemoteServeOptions {
        bind: "127.0.0.1:0".to_owned(),
        token: Some(token.to_owned()),
        allow_insecure_no_auth: false,
        width: 256,
        height: 256,
        timelapse_enabled: false,
        timelapse_max_dim: 256,
        trajectory_enabled: true,
        hover_trajectory_enabled: false,
        project_path: None,
        autosave: false,
    })
    .expect("start remote headless server")
}

#[test]
fn parse_validates_non_loopback_auth_and_flags() {
    let err = RemoteServeOptions::parse(&[
        "serve".to_owned(),
        "--bind".to_owned(),
        "0.0.0.0:47393".to_owned(),
    ])
    .unwrap_err();
    assert!(err.contains("Refusing to bind non-loopback"));

    let ok_remote = RemoteServeOptions::parse(&[
        "serve".to_owned(),
        "--bind".to_owned(),
        "0.0.0.0:47393".to_owned(),
        "--token".to_owned(),
        "super-secret".to_owned(),
        "--width".to_owned(),
        "1024".to_owned(),
        "--height".to_owned(),
        "768".to_owned(),
    ])
    .unwrap();
    assert_eq!(ok_remote.token.as_deref(), Some("super-secret"));
    assert_eq!(ok_remote.width, 1024);
    assert_eq!(ok_remote.height, 768);

    let ok_insecure = RemoteServeOptions::parse(&[
        "serve".to_owned(),
        "--bind".to_owned(),
        "0.0.0.0:47393".to_owned(),
        "--allow-insecure-no-auth".to_owned(),
    ])
    .unwrap();
    assert!(ok_insecure.allow_insecure_no_auth);

    let ok_port = RemoteServeOptions::parse(&[
        "serve".to_owned(),
        "--port".to_owned(),
        "49999".to_owned(),
        "--no-timelapse".to_owned(),
    ])
    .unwrap();
    assert_eq!(ok_port.bind, "127.0.0.1:49999");
    assert!(!ok_port.timelapse_enabled);
}

#[test]
fn remote_headless_health_auth_mcp_preview_project_and_trajectory() {
    const TOKEN: &str = "test-remote-token";
    let mut server = start_test_server(TOKEN);
    let addr = server.bound_addr();

    // Unauthenticated health probe succeeds.
    let health = http_request(addr, "GET", "/v1/health", None, None, &[]);
    assert_eq!(health.status, 200);
    let health_json: serde_json::Value = serde_json::from_slice(&health.body).unwrap();
    assert_eq!(health_json["ok"], true);
    assert_eq!(health_json["protocol"], REMOTE_PROTOCOL_VERSION);
    assert_eq!(health_json["auth_required"], true);

    // Status rejects missing or wrong token.
    assert_eq!(
        http_request(addr, "GET", "/v1/status", None, None, &[]).status,
        401
    );
    assert_eq!(
        http_request(addr, "GET", "/v1/status", Some("wrong"), None, &[]).status,
        401
    );

    let status0 = http_request(addr, "GET", "/v1/status", Some(TOKEN), None, &[]);
    assert_eq!(status0.status, 200);
    let status0_json: serde_json::Value = serde_json::from_slice(&status0.body).unwrap();
    let rev0 = status0_json["revision"].as_u64().unwrap();
    assert_eq!(status0_json["canvas_width"], 256);
    assert_eq!(status0_json["canvas_height"], 256);
    assert_eq!(status0_json["has_active_proposal"], false);

    // Query scene outline via /v1/mcp to get layer ID.
    let outline_req = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "scene_get_outline",
            "arguments": { "branch": "main" }
        }
    })
    .to_string();
    let outline_resp = http_request(
        addr,
        "POST",
        "/v1/mcp",
        Some(TOKEN),
        Some("application/json"),
        outline_req.as_bytes(),
    );
    assert_eq!(outline_resp.status, 200);
    let outline_rpc: serde_json::Value = serde_json::from_slice(&outline_resp.body).unwrap();
    let outline_text = outline_rpc["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    let outline_data: serde_json::Value = serde_json::from_str(outline_text).unwrap();
    let layer_id = outline_data["root"]["children"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| {
            n["kind"]
                .as_str()
                .is_some_and(|k| k.eq_ignore_ascii_case("raster"))
        })
        .unwrap()["id"]
        .as_u64()
        .unwrap();

    // Draw a raster stroke via /v1/mcp and confirm revision bumps.
    let draw_req = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {
            "name": "raster_draw_strokes",
            "arguments": {
                "branch": "main",
                "layer_id": layer_id,
                "radius": 10.0,
                "color": [0.9, 0.2, 0.1, 1.0],
                "points": [
                    { "x": 32.0, "y": 32.0, "pressure": 1.0 },
                    { "x": 180.0, "y": 140.0, "pressure": 1.0 }
                ]
            }
        }
    })
    .to_string();
    let draw_resp = http_request(
        addr,
        "POST",
        "/v1/mcp",
        Some(TOKEN),
        Some("application/json"),
        draw_req.as_bytes(),
    );
    assert_eq!(draw_resp.status, 200);
    let draw_rpc: serde_json::Value = serde_json::from_slice(&draw_resp.body).unwrap();
    assert_eq!(draw_rpc["result"]["isError"], false);

    let rev_after_draw: u64 = draw_resp.headers["x-saier-revision"].parse().unwrap();
    assert!(rev_after_draw > rev0);

    // Fetch preview PNG.
    let preview = http_request(
        addr,
        "GET",
        "/v1/preview?max_dim=128",
        Some(TOKEN),
        None,
        &[],
    );
    assert_eq!(preview.status, 200);
    assert_eq!(preview.headers["content-type"], "image/png");
    assert_eq!(
        preview.headers["x-saier-revision"].parse::<u64>().unwrap(),
        rev_after_draw
    );
    assert!(preview.body.starts_with(b"\x89PNG\r\n\x1a\n"));

    // Export trajectory JSON.
    let traj = http_request(addr, "GET", "/v1/trajectory", Some(TOKEN), None, &[]);
    assert_eq!(traj.status, 200);
    let traj_str = std::str::from_utf8(&traj.body).unwrap();
    assert!(traj_str.contains("saier.trajectory.v1"));

    // Download .saier project archive and upload it back.
    let proj_dl = http_request(addr, "GET", "/v1/project", Some(TOKEN), None, &[]);
    assert_eq!(proj_dl.status, 200);
    assert!(proj_dl.body.len() > 100);
    assert!(proj_dl.body.starts_with(b"SQLite format 3\0"));

    let proj_ul = http_request(
        addr,
        "POST",
        "/v1/project",
        Some(TOKEN),
        Some("application/octet-stream"),
        &proj_dl.body,
    );
    assert_eq!(proj_ul.status, 200);
    let proj_ul_json: serde_json::Value = serde_json::from_slice(&proj_ul.body).unwrap();
    assert_eq!(proj_ul_json["ok"], true);
    assert!(proj_ul_json["revision"].as_u64().unwrap() > rev_after_draw);

    server.stop();
}

#[test]
fn remote_headless_proposal_accept_and_discard() {
    const TOKEN: &str = "proposal-token";
    let mut server = start_test_server(TOKEN);
    let addr = server.bound_addr();

    // Begin proposal A and accept it.
    let begin_a = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "proposal_begin",
            "arguments": {
                "proposal_id": "alpha",
                "title": "Alpha test"
            }
        }
    })
    .to_string();
    let resp_a = http_request(
        addr,
        "POST",
        "/v1/mcp",
        Some(TOKEN),
        Some("application/json"),
        begin_a.as_bytes(),
    );
    assert_eq!(resp_a.status, 200);

    let st_a: serde_json::Value = serde_json::from_slice(
        &http_request(addr, "GET", "/v1/status", Some(TOKEN), None, &[]).body,
    )
    .unwrap();
    assert_eq!(st_a["has_active_proposal"], true);
    assert_eq!(st_a["active_proposal_id"], "proposal/alpha");

    let accept = http_request(
        addr,
        "POST",
        "/v1/proposal/accept",
        Some(TOKEN),
        Some("application/json"),
        b"{}",
    );
    assert_eq!(accept.status, 200);
    let st_after_accept: serde_json::Value = serde_json::from_slice(
        &http_request(addr, "GET", "/v1/status", Some(TOKEN), None, &[]).body,
    )
    .unwrap();
    assert_eq!(st_after_accept["has_active_proposal"], false);

    // Begin proposal B and discard it.
    let begin_b = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {
            "name": "proposal_begin",
            "arguments": {
                "proposal_id": "beta",
                "title": "Beta test"
            }
        }
    })
    .to_string();
    assert_eq!(
        http_request(
            addr,
            "POST",
            "/v1/mcp",
            Some(TOKEN),
            Some("application/json"),
            begin_b.as_bytes(),
        )
        .status,
        200
    );
    let discard = http_request(
        addr,
        "POST",
        "/v1/proposal/discard",
        Some(TOKEN),
        Some("application/json"),
        b"{}",
    );
    assert_eq!(discard.status, 200);
    let st_after_discard: serde_json::Value = serde_json::from_slice(
        &http_request(addr, "GET", "/v1/status", Some(TOKEN), None, &[]).body,
    )
    .unwrap();
    assert_eq!(st_after_discard["has_active_proposal"], false);

    server.stop();
}
