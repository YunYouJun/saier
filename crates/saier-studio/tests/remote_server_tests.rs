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
        br#"{"proposal_id":"proposal/alpha"}"#,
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
        br#"{"proposal_id":"proposal/beta"}"#,
    );
    assert_eq!(discard.status, 200);
    let st_after_discard: serde_json::Value = serde_json::from_slice(
        &http_request(addr, "GET", "/v1/status", Some(TOKEN), None, &[]).body,
    )
    .unwrap();
    assert_eq!(st_after_discard["has_active_proposal"], false);

    server.stop();
}

fn project_server(width: u32, path: Option<&std::path::Path>) -> RemoteHeadlessServer {
    RemoteHeadlessServer::start(RemoteServeOptions {
        bind: "127.0.0.1:0".into(),
        token: None,
        width,
        height: 80,
        timelapse_enabled: false,
        hover_trajectory_enabled: false,
        project_path: path.map(std::path::Path::to_owned),
        autosave: path.is_some(),
        ..Default::default()
    })
    .unwrap()
}

fn get(addr: SocketAddr, endpoint: &str) -> RawHttpResponse {
    let response = http_request(addr, "GET", endpoint, None, None, &[]);
    assert_eq!(response.status, 200, "GET {endpoint}");
    response
}

fn status(addr: SocketAddr) -> serde_json::Value {
    serde_json::from_slice(&get(addr, "/v1/status").body).unwrap()
}

fn post_json(addr: SocketAddr, path: &str, body: serde_json::Value) -> RawHttpResponse {
    http_request(
        addr,
        "POST",
        path,
        None,
        Some("application/json"),
        body.to_string().as_bytes(),
    )
}

fn call_tool(addr: SocketAddr, name: &str, arguments: serde_json::Value) -> serde_json::Value {
    let response = post_json(
        addr,
        "/v1/mcp",
        serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        }),
    );
    assert_eq!(
        response.status,
        200,
        "MCP {name}: {}",
        String::from_utf8_lossy(&response.body)
    );
    let rpc: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    assert_eq!(rpc["result"]["isError"], false, "{rpc}");
    serde_json::from_str(rpc["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
}

fn begin_proposal(addr: SocketAddr, id: &str) {
    call_tool(
        addr,
        "proposal_begin",
        serde_json::json!({"proposal_id": id, "title": id}),
    );
}

fn draw_stroke(addr: SocketAddr, branch: &str) {
    let outline = call_tool(
        addr,
        "scene_get_outline",
        serde_json::json!({"branch": branch}),
    );
    call_tool(
        addr,
        "raster_draw_strokes",
        serde_json::json!({
            "branch": branch, "layer_id": outline["root"]["children"][0]["id"],
            "radius": 5.0, "color": [0.8, 0.2, 0.1, 1.0],
            "points": [{"x": 15.0, "y": 15.0, "pressure": 1.0}, {"x": 65.0, "y": 40.0, "pressure": 1.0}]
        }),
    );
}

fn project_bytes(width: u32) -> Vec<u8> {
    let server = project_server(width, None);
    get(server.bound_addr(), "/v1/project").body
}

fn upload(addr: SocketAddr, bytes: &[u8]) -> RawHttpResponse {
    http_request(
        addr,
        "POST",
        "/v1/project",
        None,
        Some("application/octet-stream"),
        bytes,
    )
}

#[test]
fn autosave_upload_and_later_edits_survive_restarts_for_new_and_existing_projects() {
    let original = project_bytes(96);
    let replacement = project_bytes(144);
    for existing in [false, true] {
        let dir = saier_storage::StagedProjectDir::create().unwrap();
        let path = dir.db_path();
        if existing {
            std::fs::write(&path, &original).unwrap();
        }
        let server = project_server(96, Some(&path));
        let addr = server.bound_addr();
        assert_eq!(upload(addr, &replacement).status, 200);
        assert_eq!(status(addr)["canvas_width"], 144);
        assert!(path.is_file(), "upload must be durable before HTTP success");
        let reopened = project_server(96, Some(&path));
        assert_eq!(status(reopened.bound_addr())["canvas_width"], 144);
        drop(reopened);
        draw_stroke(addr, "main");
        let painted = get(addr, "/v1/preview").body;
        drop(server);

        let restarted = project_server(96, Some(&path));
        let addr = restarted.bound_addr();
        assert_eq!(status(addr)["canvas_width"], 144);
        assert_eq!(status(addr)["trajectory_stroke_count"], 1);
        assert_eq!(get(addr, "/v1/preview").body, painted);
    }
}

#[test]
fn autosave_proposal_actions_survive_restart_of_existing_project() {
    let original = project_bytes(96);
    for action in ["accept", "discard"] {
        let dir = saier_storage::StagedProjectDir::create().unwrap();
        let path = dir.db_path();
        std::fs::write(&path, &original).unwrap();
        let server = project_server(96, Some(&path));
        let addr = server.bound_addr();
        begin_proposal(addr, "a");
        draw_stroke(addr, "proposal/a");
        let response = post_json(
            addr,
            &format!("/v1/proposal/{action}"),
            serde_json::json!({"proposal_id":"proposal/a"}),
        );
        assert_eq!(response.status, 200);
        let after = get(addr, "/v1/preview").body;
        drop(server);

        let restarted = project_server(96, Some(&path));
        let addr = restarted.bound_addr();
        let current = status(addr);
        assert_eq!(current["has_active_proposal"], false, "{action}");
        assert_eq!(
            current["trajectory_stroke_count"],
            u64::from(action == "accept")
        );
        assert_eq!(get(addr, "/v1/preview").body, after);
    }
}

#[test]
fn autosave_rejects_invalid_or_conflicting_upload_without_replacing_the_live_session() {
    let dir = saier_storage::StagedProjectDir::create().unwrap();
    let path = dir.db_path();
    let original = project_bytes(96);
    let external = project_bytes(112);
    let upload_bytes = project_bytes(144);
    std::fs::write(&path, &original).unwrap();
    let server = project_server(96, Some(&path));
    let addr = server.bound_addr();
    let before = status(addr);
    assert_eq!(upload(addr, b"not a project").status, 400);
    assert_eq!(std::fs::read(&path).unwrap(), original);
    std::fs::write(&path, &external).unwrap();
    assert_eq!(upload(addr, &upload_bytes).status, 409);
    assert_eq!(status(addr), before);
    assert_eq!(std::fs::read(&path).unwrap(), external);
}

#[test]
fn autosave_errors_are_reported_and_the_live_document_can_still_be_downloaded() {
    let dir = saier_storage::StagedProjectDir::create().unwrap();
    let path = dir.db_path();
    std::fs::write(&path, project_bytes(96)).unwrap();
    let external = project_bytes(112);
    let server = project_server(96, Some(&path));
    let addr = server.bound_addr();
    let original_revision = status(addr)["revision"].as_u64().unwrap();
    std::fs::write(&path, &external).unwrap();

    let response = post_json(
        addr,
        "/v1/mcp",
        serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name":"proposal_begin","arguments":{"proposal_id":"a","title":"draft"}}
        }),
    );
    assert_eq!(response.status, 409);
    assert!(String::from_utf8_lossy(&response.body).contains("autosave failed"));
    let current = status(addr);
    assert_eq!(current["revision"], original_revision + 1);
    assert_eq!(current["active_proposal_id"], "proposal/a");
    let recovery = get(addr, "/v1/project");
    let recovered = project_server(80, None);
    assert_eq!(upload(recovered.bound_addr(), &recovery.body).status, 200);
    assert_eq!(
        status(recovered.bound_addr())["active_proposal_id"],
        "proposal/a"
    );

    let response = post_json(
        addr,
        "/v1/proposal/discard",
        serde_json::json!({"proposal_id":"proposal/a"}),
    );
    assert_eq!(response.status, 409);
    assert!(String::from_utf8_lossy(&response.body).contains("autosave failed"));
    assert_eq!(status(addr)["has_active_proposal"], false);
    assert_eq!(std::fs::read(&path).unwrap(), external);
}

#[test]
fn proposal_review_cannot_be_reused_after_node_restart() {
    let server = project_server(96, None);
    let addr = server.bound_addr();
    begin_proposal(addr, "alpha");
    let reviewed = status(addr);
    drop(server);

    // A different document can have the same proposal name and number of edits.
    let restarted = project_server(144, None);
    let addr = restarted.bound_addr();
    begin_proposal(addr, "alpha");
    let fresh = status(addr);
    assert!(fresh["revision"].as_u64().unwrap() < (1_u64 << 53));
    let stale = serde_json::json!({
        "proposal_id": reviewed["active_proposal_id"], "expected_revision": reviewed["revision"]
    });
    assert_eq!(post_json(addr, "/v1/proposal/accept", stale).status, 409);
    assert_eq!(status(addr), fresh);
}

#[test]
fn proposal_review_requires_an_id_and_never_applies_a_stale_preview() {
    for action in ["accept", "discard"] {
        let server = project_server(96, None);
        let addr = server.bound_addr();
        begin_proposal(addr, "alpha");
        let reviewed = status(addr);
        let preview = get(addr, "/v1/preview?branch=proposal");
        assert_eq!(
            preview.headers["x-saier-revision"],
            reviewed["revision"].to_string()
        );
        let route = format!("/v1/proposal/{action}");
        let request = serde_json::json!({
            "proposal_id": reviewed["active_proposal_id"], "expected_revision": reviewed["revision"]
        });
        for missing in [
            serde_json::json!({}),
            serde_json::json!({"proposal_id":" "}),
        ] {
            assert_eq!(post_json(addr, &route, missing).status, 400);
        }
        assert_eq!(status(addr), reviewed);

        // A second reviewer changes the contents of the same proposal.
        draw_stroke(addr, "proposal/alpha");
        let edited = status(addr);
        assert_eq!(post_json(addr, &route, request.clone()).status, 409);
        assert_eq!(status(addr), edited);

        // They discard it and replace it with a different proposal.
        call_tool(
            addr,
            "proposal_discard",
            serde_json::json!({"proposal_id":"alpha"}),
        );
        begin_proposal(addr, "beta");
        let replaced = status(addr);
        assert_eq!(post_json(addr, &route, request.clone()).status, 409);
        assert_eq!(
            post_json(addr, &route, serde_json::json!({"proposal_id":"alpha"})).status,
            409
        );
        assert_eq!(status(addr), replaced);

        // Even a new proposal with the original name must be reviewed again.
        begin_proposal(addr, "alpha");
        let fresh = status(addr);
        assert_eq!(fresh["active_proposal_id"], "proposal/alpha");
        assert_eq!(post_json(addr, &route, request).status, 409);
        assert_eq!(status(addr), fresh);
        let current = serde_json::json!({"proposal_id": fresh["active_proposal_id"], "expected_revision": fresh["revision"]});
        assert_eq!(post_json(addr, &route, current).status, 200);
        assert_eq!(status(addr)["active_proposal_id"], "proposal/beta");
    }
}
