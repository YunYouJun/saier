use std::io::Cursor;
use std::sync::Arc;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;

use saier_command::{AuthorKind, DocumentStore, KernelCommand, NodeKind, TreeOp};
use saier_mcp::{
    decode_png_to_rgba, encode_rgba_to_png, serve_stdio, serve_stdio_with_version,
    CanvasCaptureViewParams, McpToolRouter,
};
use saier_scene::{ColorProfile, NodeContent, NodeId, SemanticMeta, SemanticRole};
use saier_timelapse::{TimelapseConfig, TimelapseRecorder, TrajectoryRecorder};

#[test]
fn mcp_stdio_server_full_session_and_all_tools() {
    let store = DocumentStore::new(256, 256, ColorProfile::default());
    let mut router = McpToolRouter::new(store);

    // Prepare a small 16x16 blue PNG encoded as base64 for raster_apply_patch.
    let mut patch_rgba = Vec::with_capacity(16 * 16 * 4);
    for _ in 0..(16 * 16) {
        patch_rgba.extend_from_slice(&[30, 120, 240, 255]);
    }
    let patch_png = encode_rgba_to_png(&patch_rgba, 16, 16).unwrap();
    let patch_b64 = BASE64.encode(patch_png);

    let requests = [
        serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
        serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        serde_json::json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": { "name": "proposal_begin", "arguments": { "proposal_id": "mcp-e2e", "title": "Full MCP pass" } }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 4, "method": "tools/call",
            "params": {
                "name": "layer_mutate",
                "arguments": { "branch": "proposal/mcp-e2e", "action": "create", "name": "Base", "kind": "raster", "semantic_role": "BaseColor" }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 5, "method": "tools/call",
            "params": {
                "name": "layer_mutate",
                "arguments": { "branch": "proposal/mcp-e2e", "action": "create", "name": "Lines", "kind": "vector", "semantic_role": "LineArt" }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 6, "method": "tools/call",
            "params": {
                "name": "vector_draw_strokes",
                "arguments": {
                    "branch": "proposal/mcp-e2e",
                    "layer_id": 2,
                    "brush_preset": "pen",
                    "radius": 3.0,
                    "color": [0.0, 0.0, 0.0, 1.0],
                    "keypoints": [[20.0, 60.0], [120.0, 60.0]]
                }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 7, "method": "tools/call",
            "params": {
                "name": "vector_draw_strokes",
                "arguments": {
                    "branch": "proposal/mcp-e2e",
                    "layer_id": 2,
                    "brush_preset": "pen",
                    "radius": 3.0,
                    "color": [0.0, 0.0, 0.0, 1.0],
                    "keypoints": [[70.0, 20.0], [70.0, 120.0]]
                }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 8, "method": "tools/call",
            "params": {
                "name": "vector_erase_intersection",
                "arguments": {
                    "branch": "proposal/mcp-e2e",
                    "layer_id": 2,
                    "center": [105.0, 60.0],
                    "radius": 8.0,
                    "mode": "up_to_intersection"
                }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 9, "method": "tools/call",
            "params": {
                "name": "smart_flood_fill",
                "arguments": {
                    "branch": "proposal/mcp-e2e",
                    "target_layer": 1,
                    "reference_layers": [2],
                    "seed_points": [[40, 40]],
                    "color": [0.9, 0.5, 0.2, 1.0],
                    "tolerance": 0.1,
                    "close_gap_px": 2
                }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 10, "method": "tools/call",
            "params": {
                "name": "raster_apply_patch",
                "arguments": {
                    "branch": "proposal/mcp-e2e",
                    "layer_id": 1,
                    "roi": { "x": 140, "y": 140, "width": 16, "height": 16 },
                    "png_base64": patch_b64,
                    "mask_feather_px": 2
                }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 11, "method": "tools/call",
            "params": {
                "name": "canvas_capture_view",
                "arguments": {
                    "branch": "proposal/mcp-e2e",
                    "max_dim": 128,
                    "grid_step_px": 32,
                    "draw_bounds_overlay": true
                }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 12, "method": "tools/call",
            "params": {
                "name": "proposal_commit",
                "arguments": { "proposal_id": "mcp-e2e", "strategy": "FailOnConflict" }
            }
        }),
    ];

    let input_str: String = requests.iter().map(|v| format!("{v}\n")).collect();
    let mut output_buf = Vec::new();
    serve_stdio_with_version(
        &mut router,
        "0.3.0-rc.1",
        Cursor::new(input_str.into_bytes()),
        &mut output_buf,
    )
    .unwrap();

    let out_str = String::from_utf8(output_buf).unwrap();
    let responses: Vec<serde_json::Value> = out_str
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();

    // 12 requests with ids (1 notification omitted).
    assert_eq!(responses.len(), 12);
    assert_eq!(
        responses[0]["result"]["serverInfo"]["version"],
        "0.3.0-rc.1"
    );
    assert_eq!(
        responses[1]["result"]["tools"].as_array().unwrap().len(),
        23
    );

    // Check canvas_capture_view returned a valid 128x128 PNG image block.
    let capture_resp = &responses[10]["result"];
    assert_eq!(capture_resp["isError"], false);
    let content = capture_resp["content"].as_array().unwrap();
    assert_eq!(content[0]["type"], "image");
    assert_eq!(content[0]["mimeType"], "image/png");
    let decoded_png = BASE64.decode(content[0]["data"].as_str().unwrap()).unwrap();
    let (_rgba, w, h) = decode_png_to_rgba(&decoded_png).unwrap();
    assert_eq!((w, h), (128, 128));

    // Confirm proposal merged into main.
    assert_eq!(router.store().snapshot("main").unwrap().nodes.len(), 3);
}

#[test]
fn mcp_stdio_headless_drawing_with_timelapse_trajectory_and_project_io() {
    let mut store = DocumentStore::new(256, 256, ColorProfile::default());
    let base_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create Base",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: base_id,
                parent: NodeId(0),
                index: None,
                name: "Base".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta {
                    role: SemanticRole::BaseColor,
                    ..Default::default()
                },
            }),
        )
        .unwrap();

    let mut router = McpToolRouter::new(store);
    router.attach_timelapse(TimelapseConfig {
        target_max_dim: 128,
        record_branch: "main".to_owned(),
        queue_capacity: 32,
    });

    let tmp_dir = std::env::temp_dir().join(format!("saier-mcp-rec-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let traj_json_path = tmp_dir.join("trajectory.json");
    let traj_zstd_path = tmp_dir.join("trajectory.zst");
    let traj_png_path = tmp_dir.join("replay.png");
    let traj_video_path = tmp_dir.join("trajectory.mp4");
    let tl_png_dir = tmp_dir.join("tl-frames");
    let tl_video_path = tmp_dir.join("timelapse.mp4");
    let proj_dir = tmp_dir.join("proj");
    let project_path = proj_dir.join("project.saier");

    let requests = [
        serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
        // 1. Draw raster stroke via keypoints on main.
        serde_json::json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": {
                "name": "raster_draw_strokes",
                "arguments": {
                    "branch": "main",
                    "layer_id": base_id.0,
                    "brush_preset": "pen",
                    "radius": 6.0,
                    "color": [0.9, 0.2, 0.2, 1.0],
                    "keypoints": [[30.0, 30.0], [100.0, 50.0], [180.0, 40.0]]
                }
            }
        }),
        // 2. Draw raster stroke via explicit pressure points + erase stroke on main.
        serde_json::json!({
            "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": {
                "name": "raster_draw_strokes",
                "arguments": {
                    "branch": "main",
                    "layer_id": base_id.0,
                    "brush_preset": "pencil",
                    "radius": 5.0,
                    "color": [0.1, 0.3, 0.9, 1.0],
                    "points": [
                        { "x": 40.0, "y": 90.0, "pressure": 0.4, "time_ms": 0.0 },
                        { "x": 90.0, "y": 110.0, "pressure": 0.9, "time_ms": 8.0 },
                        { "x": 150.0, "y": 100.0, "pressure": 0.6, "time_ms": 16.0 }
                    ]
                }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 4, "method": "tools/call",
            "params": {
                "name": "raster_draw_strokes",
                "arguments": {
                    "branch": "main",
                    "layer_id": base_id.0,
                    "brush_preset": "pen",
                    "radius": 4.0,
                    "erase": true,
                    "keypoints": [[80.0, 25.0], [80.0, 65.0]]
                }
            }
        }),
        // 3. Create vector layer on main and draw a stroke.
        serde_json::json!({
            "jsonrpc": "2.0", "id": 5, "method": "tools/call",
            "params": {
                "name": "layer_mutate",
                "arguments": {
                    "branch": "main",
                    "action": "create",
                    "name": "Lines",
                    "kind": "vector",
                    "semantic_role": "LineArt"
                }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 6, "method": "tools/call",
            "params": {
                "name": "vector_draw_strokes",
                "arguments": {
                    "branch": "main",
                    "layer_id": 2,
                    "brush_preset": "pen",
                    "radius": 3.0,
                    "color": [0.0, 0.0, 0.0, 1.0],
                    "keypoints": [[30.0, 150.0], [180.0, 170.0]]
                }
            }
        }),
        // 4. Proposal that gets discarded: must NOT enter main trajectory or timelapse.
        serde_json::json!({
            "jsonrpc": "2.0", "id": 7, "method": "tools/call",
            "params": {
                "name": "proposal_begin",
                "arguments": { "proposal_id": "rejected-pass", "title": "Rejected" }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 8, "method": "tools/call",
            "params": {
                "name": "raster_draw_strokes",
                "arguments": {
                    "branch": "proposal/rejected-pass",
                    "layer_id": base_id.0,
                    "brush_preset": "pen",
                    "radius": 8.0,
                    "color": [0.2, 0.8, 0.2, 1.0],
                    "keypoints": [[190.0, 190.0], [220.0, 220.0]]
                }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 9, "method": "tools/call",
            "params": {
                "name": "proposal_discard",
                "arguments": { "proposal_id": "rejected-pass" }
            }
        }),
        // 5. Proposal that gets committed: staged strokes promote to main trajectory and timelapse captures merge.
        serde_json::json!({
            "jsonrpc": "2.0", "id": 10, "method": "tools/call",
            "params": {
                "name": "proposal_begin",
                "arguments": { "proposal_id": "accepted-pass", "title": "Accepted" }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 11, "method": "tools/call",
            "params": {
                "name": "raster_draw_strokes",
                "arguments": {
                    "branch": "proposal/accepted-pass",
                    "layer_id": base_id.0,
                    "brush_preset": "marker",
                    "radius": 6.0,
                    "color": [0.6, 0.1, 0.8, 1.0],
                    "keypoints": [[40.0, 200.0], [160.0, 210.0]]
                }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 12, "method": "tools/call",
            "params": {
                "name": "proposal_commit",
                "arguments": { "proposal_id": "accepted-pass", "strategy": "FailOnConflict" }
            }
        }),
        // 6. Inspect status with strokes & zstd.
        serde_json::json!({
            "jsonrpc": "2.0", "id": 13, "method": "tools/call",
            "params": {
                "name": "recording_get_status",
                "arguments": {
                    "flush": true,
                    "include_strokes": true,
                    "include_zstd_base64": true
                }
            }
        }),
        // 7. Export all formats.
        serde_json::json!({
            "jsonrpc": "2.0", "id": 14, "method": "tools/call",
            "params": {
                "name": "recording_export",
                "arguments": {
                    "kind": "trajectory_json",
                    "output_path": traj_json_path.to_string_lossy()
                }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 15, "method": "tools/call",
            "params": {
                "name": "recording_export",
                "arguments": {
                    "kind": "trajectory_zstd",
                    "output_path": traj_zstd_path.to_string_lossy()
                }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 16, "method": "tools/call",
            "params": {
                "name": "recording_export",
                "arguments": {
                    "kind": "trajectory_replay_frame",
                    "progress": 0.5,
                    "max_dim": 128
                }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 17, "method": "tools/call",
            "params": {
                "name": "recording_export",
                "arguments": {
                    "kind": "trajectory_replay_frame",
                    "progress": 1.0,
                    "max_dim": 128,
                    "output_path": traj_png_path.to_string_lossy()
                }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 18, "method": "tools/call",
            "params": {
                "name": "recording_export",
                "arguments": {
                    "kind": "timelapse_png_sequence",
                    "output_path": tl_png_dir.to_string_lossy()
                }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 19, "method": "tools/call",
            "params": {
                "name": "recording_export",
                "arguments": {
                    "kind": "trajectory_video",
                    "output_path": traj_video_path.to_string_lossy(),
                    "max_dim": 128,
                    "target_seconds": 1,
                    "fps": 10
                }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 20, "method": "tools/call",
            "params": {
                "name": "recording_export",
                "arguments": {
                    "kind": "timelapse_video",
                    "output_path": tl_video_path.to_string_lossy(),
                    "fps": 10
                }
            }
        }),
        // 8. Save .saier project.
        serde_json::json!({
            "jsonrpc": "2.0", "id": 21, "method": "tools/call",
            "params": {
                "name": "project_io",
                "arguments": {
                    "action": "save",
                    "path": project_path.to_string_lossy()
                }
            }
        }),
        // 9. Pause recording, draw stroke (should not record), then clear.
        serde_json::json!({
            "jsonrpc": "2.0", "id": 22, "method": "tools/call",
            "params": {
                "name": "recording_configure",
                "arguments": {
                    "timelapse_enabled": false,
                    "trajectory_enabled": false
                }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 23, "method": "tools/call",
            "params": {
                "name": "raster_draw_strokes",
                "arguments": {
                    "branch": "main",
                    "layer_id": base_id.0,
                    "brush_preset": "pen",
                    "radius": 4.0,
                    "color": [0.0, 0.0, 0.0, 1.0],
                    "keypoints": [[10.0, 10.0], [20.0, 20.0]]
                }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 24, "method": "tools/call",
            "params": {
                "name": "recording_get_status",
                "arguments": { "flush": true }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 25, "method": "tools/call",
            "params": {
                "name": "recording_configure",
                "arguments": {
                    "clear_timelapse": true,
                    "clear_trajectory": true
                }
            }
        }),
    ];

    let input_str: String = requests.iter().map(|v| format!("{v}\n")).collect();
    let mut output_buf = Vec::new();
    serve_stdio(
        &mut router,
        Cursor::new(input_str.into_bytes()),
        &mut output_buf,
    )
    .unwrap();

    let responses: Vec<serde_json::Value> = String::from_utf8(output_buf)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(responses.len(), requests.len());
    for resp in &responses[1..] {
        assert_eq!(resp["result"]["isError"], false, "unexpected error: {resp}");
    }

    let parse_text_json = |resp: &serde_json::Value| -> serde_json::Value {
        let content = resp["result"]["content"].as_array().unwrap();
        let text = content.last().unwrap()["text"].as_str().unwrap();
        serde_json::from_str(text).unwrap()
    };

    // 5 strokes total on main (3 raster main + 1 vector main + 1 accepted proposal; rejected omitted),
    // plus automatically bridged pen-up hover travel segments.
    let status = parse_text_json(&responses[12]);
    assert_eq!(status["trajectory"]["stroke_count"], 5);
    assert!(
        status["trajectory"]["hover_segment_count"]
            .as_u64()
            .unwrap()
            >= 1
    );
    assert_eq!(status["hover_trajectory_enabled"], true);
    assert!(status["timelapse"]["recorded_frames"].as_u64().unwrap() >= 5);
    assert!(status["staged_proposal_strokes"]
        .as_object()
        .unwrap()
        .is_empty());
    let zstd_b64 = status["trajectory_zstd_base64"].as_str().unwrap();
    let decoded_strokes =
        TrajectoryRecorder::decode_zstd(&BASE64.decode(zstd_b64).unwrap()).unwrap();
    assert_eq!(decoded_strokes.iter().filter(|s| !s.hover).count(), 5);
    assert!(decoded_strokes.iter().any(|s| s.hover));

    assert!(traj_json_path.is_file());
    assert!(traj_zstd_path.is_file());
    assert!(traj_png_path.is_file());
    assert!(tl_png_dir.join("frame_000001.png").is_file());

    let traj_video_meta = parse_text_json(&responses[18]);
    let actual_traj_video =
        std::path::PathBuf::from(traj_video_meta["output_path"].as_str().unwrap());
    assert!(actual_traj_video.is_file());

    let tl_video_meta = parse_text_json(&responses[19]);
    let actual_tl_video = std::path::PathBuf::from(tl_video_meta["output_path"].as_str().unwrap());
    assert!(actual_tl_video.is_file());

    let save_meta = parse_text_json(&responses[20]);
    assert_eq!(save_meta["trajectory_strokes"], 5);

    // Verify replay frames at 50% vs 100% embed MCP image/png blocks and progress increases ink.
    let count_non_white = |resp: &serde_json::Value| -> usize {
        let content = resp["result"]["content"].as_array().unwrap();
        assert_eq!(content[0]["type"], "image");
        assert_eq!(content[0]["mimeType"], "image/png");
        let png_bytes = BASE64.decode(content[0]["data"].as_str().unwrap()).unwrap();
        let (rgba, w, h) = decode_png_to_rgba(&png_bytes).unwrap();
        assert_eq!((w, h), (128, 128));
        rgba.as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] != 255 || px[1] != 255 || px[2] != 255)
            .count()
    };
    let ink50 = count_non_white(&responses[15]);
    let ink100 = count_non_white(&responses[16]);
    assert!(
        ink50 > 0 && ink100 > ink50,
        "ink50={ink50}, ink100={ink100}"
    );

    // Verify paused draw did not record, and clear reset counts to 0.
    let paused_draw = parse_text_json(&responses[22]);
    assert_eq!(paused_draw["recorded_in_trajectory"], false);
    let paused_status = parse_text_json(&responses[23]);
    assert_eq!(paused_status["trajectory"]["stroke_count"], 5);
    let cleared_status = parse_text_json(&responses[24]);
    assert_eq!(cleared_status["trajectory"]["stroke_count"], 0);
    assert_eq!(cleared_status["timelapse"]["recorded_frames"], 0);

    // Load saved .saier project into a fresh router and confirm full round-trip.
    let mut loaded_router = McpToolRouter::new(DocumentStore::new(64, 64, ColorProfile::default()));
    let loaded_res = loaded_router
        .dispatch(
            "project_io",
            serde_json::json!({
                "action": "load",
                "path": project_path.to_string_lossy()
            }),
        )
        .unwrap();
    assert_eq!(loaded_res["trajectory_strokes"], 5);
    assert!(loaded_res["timelapse_frames"].as_u64().unwrap() >= 5);
    assert_eq!(
        loaded_router.store().snapshot("main").unwrap().nodes.len(),
        3
    );

    let mut proj_dir_entries: Vec<String> = std::fs::read_dir(&proj_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    proj_dir_entries.sort();
    assert_eq!(
        proj_dir_entries,
        vec!["project.saier"],
        "project_io save/load must leave zero .lock/.tmp/-wal/-shm sidecars in project dir"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn mcp_save_overwrite_failed_load_staged_proposal_1fps_and_schema_parity() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-mcp-regression-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let project_path = tmp_dir.join("shared.saier");
    let video_1fps_path = tmp_dir.join("one-fps.mp4");

    // 1. Router A writes a red stroke at tile (0,0) and saves to project_path.
    let mut store_a = DocumentStore::new(128, 128, ColorProfile::default());
    let tl_a = Arc::new(TimelapseRecorder::start(TimelapseConfig::default()));
    store_a.add_observer(tl_a.clone());
    let mut router_a = McpToolRouter::new(store_a).with_timelapse(tl_a);
    let created_a = router_a
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "name": "BaseA", "kind": "raster" }),
        )
        .unwrap();
    let layer_a_id = created_a["node_id"].as_u64().unwrap();
    router_a
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": layer_a_id,
                "radius": 10.0,
                "color": [1.0, 0.0, 0.0, 1.0],
                "keypoints": [[20.0, 20.0], [60.0, 20.0]]
            }),
        )
        .unwrap();
    router_a
        .dispatch(
            "project_io",
            serde_json::json!({ "action": "save", "path": project_path.to_string_lossy() }),
        )
        .unwrap();

    // 2. Router B (separate store, overlapping TileId(1)) draws blue and overwrites the SAME path.
    let store_b = DocumentStore::new(128, 128, ColorProfile::default());
    let mut router_b = McpToolRouter::new(store_b);
    let created_b = router_b
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "name": "BaseB", "kind": "raster" }),
        )
        .unwrap();
    let layer_b_id = created_b["node_id"].as_u64().unwrap();
    router_b
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": layer_b_id,
                "radius": 10.0,
                "color": [0.0, 0.0, 1.0, 1.0],
                "keypoints": [[20.0, 20.0], [60.0, 20.0]]
            }),
        )
        .unwrap();
    // Stage a proposal stroke before saving to verify staged_trajectories round-trip.
    router_b
        .dispatch(
            "proposal_begin",
            serde_json::json!({ "proposal_id": "staged-p", "title": "Staged" }),
        )
        .unwrap();
    router_b
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "proposal/staged-p",
                "layer_id": layer_b_id,
                "radius": 6.0,
                "color": [0.0, 1.0, 0.0, 1.0],
                "keypoints": [[80.0, 80.0], [100.0, 100.0]]
            }),
        )
        .unwrap();
    router_b
        .dispatch(
            "project_io",
            serde_json::json!({ "action": "save", "path": project_path.to_string_lossy() }),
        )
        .unwrap();

    // Load into Router C: pixel at (40, 20) must be blue (Router B), NOT red (Router A),
    // and committing the saved proposal must promote its staged trajectory stroke.
    let mut router_c = McpToolRouter::new(DocumentStore::new(64, 64, ColorProfile::default()));
    router_c
        .dispatch(
            "project_io",
            serde_json::json!({ "action": "load", "path": project_path.to_string_lossy() }),
        )
        .unwrap();
    let hit = router_c
        .dispatch(
            "scene_query_point",
            serde_json::json!({ "branch": "main", "x": 40, "y": 20 }),
        )
        .unwrap();
    let hits = hit.as_array().unwrap();
    let rgba = hits[0]["rgba_srgb"].as_array().unwrap();
    assert!(
        rgba[2].as_u64().unwrap() > rgba[0].as_u64().unwrap(),
        "expected blue pixel after overwrite, got {rgba:?}"
    );
    router_c
        .dispatch(
            "proposal_commit",
            serde_json::json!({ "proposal_id": "staged-p" }),
        )
        .unwrap();
    let status_after_commit = router_c
        .dispatch("recording_get_status", serde_json::json!({ "flush": true }))
        .unwrap();
    assert_eq!(status_after_commit["trajectory"]["stroke_count"], 2);

    // 3. Failed project_io(load) with corrupt trajectory must NOT destroy existing timelapse frames.
    let corrupt_path = tmp_dir.join("corrupt.saier");
    {
        let mut db = saier_storage::SaierProjectDb::open(&corrupt_path).unwrap();
        let tmp_store = DocumentStore::new(64, 64, ColorProfile::default());
        db.save_store(&tmp_store).unwrap();
        db.save_trajectory_blob(b"not-valid-zstd").unwrap();
        db.checkpoint_and_close().unwrap();
    }
    let before_tl_count = router_a
        .dispatch("recording_get_status", serde_json::json!({ "flush": true }))
        .unwrap()["timelapse"]["recorded_frames"]
        .as_u64()
        .unwrap();
    assert!(before_tl_count >= 1);
    let err = router_a
        .dispatch(
            "project_io",
            serde_json::json!({ "action": "load", "path": corrupt_path.to_string_lossy() }),
        )
        .unwrap_err();
    let _ = err;
    let after_tl_count = router_a
        .dispatch("recording_get_status", serde_json::json!({ "flush": true }))
        .unwrap()["timelapse"]["recorded_frames"]
        .as_u64()
        .unwrap();
    assert_eq!(after_tl_count, before_tl_count);

    // 4. 1-fps timelapse export with target_seconds and few frames must not panic.
    let exp_1fps = router_a
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "timelapse_video",
                "output_path": video_1fps_path.to_string_lossy(),
                "target_seconds": 10,
                "fps": 1
            }),
        )
        .unwrap();
    assert!(std::path::Path::new(exp_1fps["output_path"].as_str().unwrap()).is_file());

    // 5. tools/list schema parity with schemas/mcp-tools.v1.json for raster_draw_strokes.
    let contract: serde_json::Value =
        serde_json::from_str(include_str!("../../../schemas/mcp-tools.v1.json")).unwrap();
    let contract_props = &contract["properties"]["raster_draw_strokes"]["properties"];
    let live_defs = McpToolRouter::tool_definitions();
    let live_draw = live_defs
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "raster_draw_strokes")
        .unwrap();
    let live_schema = &live_draw["inputSchema"];
    assert!(live_schema["anyOf"].is_array());
    assert!(live_schema["properties"]["subdivisions_per_segment"].is_object());
    assert!(live_schema["properties"]["envelope"]["oneOf"].is_array());
    assert_eq!(
        live_schema["properties"]["envelope"],
        contract["$defs"]["PressureEnvelope"]
    );
    assert!(live_schema["properties"]["points"]["items"]["properties"]["x"].is_object());
    assert!(contract["properties"]["raster_draw_strokes"]["anyOf"].is_array());
    assert!(contract_props["subdivisions_per_segment"].is_object());

    // Execute raster_draw_strokes using the exact envelope objects advertised in tools/list.
    router_a
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": layer_a_id,
                "radius": 5.0,
                "color": [0.1, 0.8, 0.2, 1.0],
                "keypoints": [[10.0, 40.0], [50.0, 40.0]],
                "envelope": { "kind": "TaperBoth", "min_end": 0.2 }
            }),
        )
        .unwrap();

    // 6. Loading a saved project with frames when --no-timelapse is active (timelapse == None)
    // must restore saved frames while keeping capture paused.
    let with_tl_path = tmp_dir.join("with-tl.saier");
    router_a
        .dispatch(
            "project_io",
            serde_json::json!({ "action": "save", "path": with_tl_path.to_string_lossy() }),
        )
        .unwrap();
    let mut no_tl_router = McpToolRouter::new(DocumentStore::new(64, 64, ColorProfile::default()));
    let load_no_tl = no_tl_router
        .dispatch(
            "project_io",
            serde_json::json!({ "action": "load", "path": with_tl_path.to_string_lossy() }),
        )
        .unwrap();
    let loaded_frames = load_no_tl["timelapse_frames"].as_u64().unwrap();
    assert!(loaded_frames >= 1);
    assert!(!no_tl_router.timelapse().unwrap().is_enabled());
    no_tl_router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": layer_a_id,
                "radius": 4.0,
                "color": [0.5, 0.5, 0.5, 1.0],
                "keypoints": [[15.0, 15.0], [35.0, 35.0]]
            }),
        )
        .unwrap();
    let after_no_tl = no_tl_router
        .dispatch("recording_get_status", serde_json::json!({ "flush": true }))
        .unwrap();
    assert_eq!(after_no_tl["timelapse"]["recorded_frames"], loaded_frames);
    assert!(!no_tl_router.timelapse().unwrap().is_enabled());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn mcp_pointer_move_hover_toggle_and_cursor_export_flags() {
    let mut store = DocumentStore::new(256, 256, ColorProfile::default());
    let layer_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create Layer",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: layer_id,
                parent: NodeId(0),
                index: None,
                name: "Base".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();

    let mut router = McpToolRouter::new(store);
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": layer_id.0,
                "radius": 6.0,
                "color": [0.1, 0.2, 0.9, 1.0],
                "keypoints": [[20.0, 20.0], [70.0, 20.0]]
            }),
        )
        .unwrap();

    let mv = router
        .dispatch(
            "pointer_move",
            serde_json::json!({
                "branch": "main",
                "keypoints": [[70.0, 20.0], [140.0, 90.0], [190.0, 180.0]]
            }),
        )
        .unwrap();
    assert_eq!(mv["recorded"], true);

    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": layer_id.0,
                "radius": 6.0,
                "color": [0.9, 0.2, 0.1, 1.0],
                "keypoints": [[190.0, 180.0], [230.0, 180.0]]
            }),
        )
        .unwrap();

    let status = router
        .dispatch(
            "recording_get_status",
            serde_json::json!({ "flush": false }),
        )
        .unwrap();
    assert_eq!(status["trajectory"]["stroke_count"], 2);
    assert_eq!(status["trajectory"]["hover_segment_count"], 1);

    let with_cursor = router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 0.45,
                "include_png_base64": true,
                "show_cursor": true,
                "include_hover": true
            }),
        )
        .unwrap();
    let without_cursor = router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 0.45,
                "include_png_base64": true,
                "show_cursor": false,
                "include_hover": true
            }),
        )
        .unwrap();
    assert_ne!(with_cursor["png_base64"], without_cursor["png_base64"]);

    let cfg = router
        .dispatch(
            "recording_configure",
            serde_json::json!({ "hover_trajectory_enabled": false }),
        )
        .unwrap();
    assert_eq!(cfg["hover_trajectory_enabled"], false);
    let mv_off = router
        .dispatch(
            "pointer_move",
            serde_json::json!({
                "branch": "main",
                "keypoints": [[10.0, 10.0], [60.0, 60.0]]
            }),
        )
        .unwrap();
    assert_eq!(mv_off["recorded"], false);
}

#[test]
fn mcp_srgb_consistency_flood_fill_layer_z_batch_undo_redo_clear_and_grid_labels() {
    use base64::engine::general_purpose::STANDARD as BASE64;
    use base64::Engine as _;

    let mut store = DocumentStore::new(256, 256, ColorProfile::default());
    let tl = Arc::new(TimelapseRecorder::start(TimelapseConfig::default()));
    store.add_observer(tl.clone());
    let mut router = McpToolRouter::new(store).with_timelapse(tl);

    // 1. Setup BaseColor (bottom) and LineArt (top) inside one batch_execute.
    let setup = router
        .dispatch(
            "batch_execute",
            serde_json::json!({
                "branch": "main",
                "label": "Setup Layers",
                "operations": [
                    {
                        "tool": "layer_mutate",
                        "arguments": {
                            "action": "create",
                            "name": "BaseColor",
                            "kind": "raster",
                            "semantic_role": "BaseColor"
                        }
                    },
                    {
                        "tool": "layer_mutate",
                        "arguments": {
                            "action": "create",
                            "name": "LineArt",
                            "kind": "vector",
                            "semantic_role": "LineArt"
                        }
                    }
                ]
            }),
        )
        .unwrap();
    assert_eq!(setup["operation_count"], 2);
    let base_id = setup["results"][0]["node_id"].as_u64().unwrap();
    let line_id = setup["results"][1]["node_id"].as_u64().unwrap();

    // 2. sRGB Color-Space Consistency: draw a mid-tone color [0.5, 0.25, 0.75, 1.0] with default color_space="srgb".
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": base_id,
                "radius": 14.0,
                "color": [0.5, 0.25, 0.75, 1.0],
                "hardness": 1.0,
                "keypoints": [[200.0, 40.0], [230.0, 40.0]]
            }),
        )
        .unwrap();

    // Verify scene_query_point (sRGB canvas output) ~ [128, 64, 191, 255].
    let query = router
        .dispatch(
            "scene_query_point",
            serde_json::json!({ "branch": "main", "x": 215, "y": 40 }),
        )
        .unwrap();
    let q_srgb = query[0]["rgba_srgb"].as_array().unwrap();
    assert!(
        (q_srgb[0].as_u64().unwrap() as i32 - 128).abs() <= 3
            && (q_srgb[1].as_u64().unwrap() as i32 - 64).abs() <= 3
            && (q_srgb[2].as_u64().unwrap() as i32 - 191).abs() <= 3,
        "expected [128,64,191] canvas pixel for sRGB input, got {q_srgb:?}"
    );

    // 3. Batch execute: closed Catmull-Rom diamond on LineArt + smart_flood_fill on BaseColor!
    let frames_before_batch = router
        .dispatch("recording_get_status", serde_json::json!({ "flush": true }))
        .unwrap()["timelapse"]["recorded_frames"]
        .as_u64()
        .unwrap();
    let batch = router
        .dispatch(
            "batch_execute",
            serde_json::json!({
                "branch": "main",
                "label": "Diamond + Fill",
                "operations": [
                    {
                        "tool": "vector_draw_strokes",
                        "arguments": {
                            "layer_id": line_id,
                            "brush_preset": "pen",
                            "radius": 3.0,
                            "color": [0.05, 0.05, 0.08, 1.0],
                            "keypoints": [[128.0, 60.0], [190.0, 128.0], [128.0, 196.0], [66.0, 128.0]],
                            "closed": true
                        }
                    },
                    {
                        "tool": "smart_flood_fill",
                        "arguments": {
                            "target_layer": base_id,
                            "reference_layers": [line_id],
                            "seed_points": [[128, 128]],
                            "color": [0.5, 0.25, 0.75, 1.0],
                            "tolerance": 0.12,
                            "close_gap_px": 2,
                            "expand_px": 1
                        }
                    }
                ]
            }),
        )
        .unwrap();
    assert!(batch["commit_id"].is_u64());

    // Batch should produce only 1 timelapse commit frame!
    let status_after_batch = router
        .dispatch("recording_get_status", serde_json::json!({ "flush": true }))
        .unwrap();
    let frames_after_batch = status_after_batch["timelapse"]["recorded_frames"]
        .as_u64()
        .unwrap();
    assert_eq!(frames_after_batch, frames_before_batch + 1);
    assert_eq!(status_after_batch["trajectory"]["stroke_count"], 3);

    // Export trajectory_replay_frame(1.0) and verify BOTH flood-fill color AND LineArt z-order AND sRGB match!
    let replay = router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "include_png_base64": true
            }),
        )
        .unwrap();
    let replay_png = BASE64
        .decode(replay["png_base64"].as_str().unwrap())
        .unwrap();
    let (r_rgba, rw, rh) = saier_mcp::decode_png_to_rgba(&replay_png).unwrap();
    assert_eq!((rw, rh), (256, 256));
    let px_at = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * 256 + x) as usize) * 4;
        [r_rgba[i], r_rgba[i + 1], r_rgba[i + 2], r_rgba[i + 3]]
    };
    let fill_px = px_at(128, 128);
    assert!(
        (i32::from(fill_px[0]) - 128).abs() <= 4
            && (i32::from(fill_px[1]) - 64).abs() <= 4
            && (i32::from(fill_px[2]) - 191).abs() <= 4,
        "expected filled diamond center [128,64,191] in trajectory replay, got {fill_px:?}"
    );
    // Top apex (128, 60) belongs to LineArt (higher z-order), so it stays dark ink!
    let line_px = px_at(128, 60);
    assert!(
        line_px[0] < 35 && line_px[1] < 35 && line_px[2] < 45,
        "line_px={line_px:?}"
    );

    // 4. Grid coordinate labels on canvas_capture_view(grid_step_px: 64) vs plain capture.
    let grid_view = router
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({
                "branch": "main",
                "grid_step_px": 64,
                "include_png_base64": true
            }),
        )
        .unwrap();
    let g_png = BASE64
        .decode(grid_view["png_base64"].as_str().unwrap())
        .unwrap();
    let (g_rgba, _, _) = saier_mcp::decode_png_to_rgba(&g_png).unwrap();
    // Top pill near x=66..78, y=4..10 should contain dark pill/white glyph pixels (not transparent).
    let has_label_ink = (4..10).any(|y| {
        (66..76).any(|x| {
            let i = (y * 256 + x) * 4;
            g_rgba[i + 3] == 255
        })
    });
    assert!(
        has_label_ink,
        "expected grid coordinate label pill near (66, 6)"
    );

    // 5. Single history_undo reverts the entire squashed batch (both diamond & fill + trajectory entries)!
    let undo_res = router
        .dispatch(
            "history_undo",
            serde_json::json!({ "branch": "main", "steps": 1 }),
        )
        .unwrap();
    assert_eq!(undo_res["applied_steps"], 1);
    assert_eq!(undo_res["can_redo"], true);
    let hits_after_undo = router
        .dispatch(
            "scene_query_point",
            serde_json::json!({ "branch": "main", "x": 128, "y": 128 }),
        )
        .unwrap();
    assert!(hits_after_undo.as_array().unwrap().is_empty());
    let status_undone = router
        .dispatch(
            "recording_get_status",
            serde_json::json!({ "flush": false }),
        )
        .unwrap();
    assert_eq!(status_undone["trajectory"]["stroke_count"], 1);

    // 6. history_redo restores both canvas fill/lineart and trajectory!
    let redo_res = router
        .dispatch(
            "history_redo",
            serde_json::json!({ "branch": "main", "steps": 1 }),
        )
        .unwrap();
    assert_eq!(redo_res["applied_steps"], 1);
    let hits_after_redo = router
        .dispatch(
            "scene_query_point",
            serde_json::json!({ "branch": "main", "x": 128, "y": 128 }),
        )
        .unwrap();
    assert_eq!(hits_after_redo.as_array().unwrap().len(), 1);
    let status_redone = router
        .dispatch(
            "recording_get_status",
            serde_json::json!({ "flush": false }),
        )
        .unwrap();
    assert_eq!(status_redone["trajectory"]["stroke_count"], 3);

    // 7. layer_mutate(clear) empties BaseColor without deleting the layer node.
    router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "main",
                "action": "clear",
                "node_id": base_id
            }),
        )
        .unwrap();
    let hits_after_clear = router
        .dispatch(
            "scene_query_point",
            serde_json::json!({ "branch": "main", "x": 128, "y": 128 }),
        )
        .unwrap();
    assert!(hits_after_clear.as_array().unwrap().is_empty());

    // 8. Atomic batch: disallow non-atomic/cross-branch ops AND preserve redo across failure!
    let disallowed_tool_err = router
        .dispatch(
            "batch_execute",
            serde_json::json!({
                "branch": "main",
                "operations": [
                    { "tool": "recording_configure", "arguments": { "trajectory_enabled": false } }
                ]
            }),
        )
        .unwrap_err();
    let _ = disallowed_tool_err;

    let cross_branch_err = router
        .dispatch(
            "batch_execute",
            serde_json::json!({
                "branch": "main",
                "operations": [
                    {
                        "tool": "raster_draw_strokes",
                        "arguments": {
                            "branch": "proposal/other",
                            "layer_id": base_id,
                            "radius": 5.0,
                            "color": [1.0, 0.0, 0.0, 1.0],
                            "keypoints": [[10.0, 10.0], [30.0, 30.0]]
                        }
                    }
                ]
            }),
        )
        .unwrap_err();
    let _ = cross_branch_err;

    // Create an undoable commit so `redo` stack is non-empty, then verify a failing batch preserves `redo`.
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": base_id,
                "radius": 4.0,
                "color": [0.2, 0.7, 0.2, 1.0],
                "keypoints": [[20.0, 120.0], [60.0, 120.0]]
            }),
        )
        .unwrap();
    let undo_res = router
        .dispatch(
            "history_undo",
            serde_json::json!({ "branch": "main", "steps": 1 }),
        )
        .unwrap();
    assert_eq!(undo_res["can_redo"], true);

    let head_before_fail = router.store().head_commit_id("main").unwrap();
    let pool_len_before_fail = router.store().pool().len();
    let commits_before_fail = router.store().all_commits().count();
    let strokes_before_fail = router
        .dispatch(
            "recording_get_status",
            serde_json::json!({ "flush": false }),
        )
        .unwrap()["trajectory"]["stroke_count"]
        .as_u64()
        .unwrap();
    let fail_err = router
        .dispatch(
            "batch_execute",
            serde_json::json!({
                "branch": "main",
                "operations": [
                    {
                        "tool": "raster_draw_strokes",
                        "arguments": {
                            "layer_id": base_id,
                            "radius": 5.0,
                            "color": [1.0, 0.0, 0.0, 1.0],
                            "keypoints": [[10.0, 10.0], [30.0, 30.0]]
                        }
                    },
                    {
                        "tool": "raster_draw_strokes",
                        "arguments": {
                            "layer_id": 99999,
                            "radius": 5.0,
                            "color": [1.0, 0.0, 0.0, 1.0],
                            "keypoints": [[10.0, 10.0], [30.0, 30.0]]
                        }
                    }
                ]
            }),
        )
        .unwrap_err();
    let _ = fail_err;
    assert_eq!(
        router.store().head_commit_id("main").unwrap(),
        head_before_fail
    );
    assert_eq!(router.store().pool().len(), pool_len_before_fail);
    assert_eq!(router.store().all_commits().count(), commits_before_fail);
    assert!(router.store().can_redo("main"));
    let redo_after_fail = router
        .dispatch(
            "history_redo",
            serde_json::json!({ "branch": "main", "steps": 1 }),
        )
        .unwrap();
    assert_eq!(redo_after_fail["applied_steps"], 1);
    let strokes_after_fail = router
        .dispatch(
            "recording_get_status",
            serde_json::json!({ "flush": false }),
        )
        .unwrap()["trajectory"]["stroke_count"]
        .as_u64()
        .unwrap();
    assert_eq!(strokes_after_fail, strokes_before_fail + 1);

    // Successful batch rewrites provisional op commit_ids to the surviving squashed commit_id.
    let ok_batch = router
        .dispatch(
            "batch_execute",
            serde_json::json!({
                "branch": "main",
                "operations": [
                    {
                        "tool": "raster_draw_strokes",
                        "arguments": {
                            "layer_id": base_id,
                            "radius": 4.0,
                            "color": [0.1, 0.5, 0.9, 1.0],
                            "keypoints": [[14.0, 14.0], [28.0, 28.0]]
                        }
                    }
                ]
            }),
        )
        .unwrap();
    assert_eq!(ok_batch["results"][0]["commit_id"], ok_batch["commit_id"]);

    // 9. PreferTarget conflict on layer A omits layer A's conflicting stroke from replay
    //    WITHOUT suppressing an accepted stroke on layer B at the same tile coordinate!
    let layer_b_created = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "name": "LayerB", "kind": "raster" }),
        )
        .unwrap();
    let layer_b_id = layer_b_created["node_id"].as_u64().unwrap();
    router
        .dispatch(
            "proposal_begin",
            serde_json::json!({ "proposal_id": "conflict-skip", "title": "Skip conflict" }),
        )
        .unwrap();
    // Main draws on base_id (layer A) tile (0,0), creating conflict with proposal's stroke on base_id tile (0,0).
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": base_id,
                "radius": 6.0,
                "color": [0.9, 0.1, 0.1, 1.0],
                "keypoints": [[40.0, 40.0], [80.0, 40.0]]
            }),
        )
        .unwrap();
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "proposal/conflict-skip",
                "layer_id": base_id,
                "radius": 6.0,
                "color": [0.1, 0.9, 0.9, 1.0],
                "keypoints": [[120.0, 120.0], [160.0, 120.0]]
            }),
        )
        .unwrap();
    // Proposal also draws on layer_b_id at the SAME tile (0,0), which has NO conflict!
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "proposal/conflict-skip",
                "layer_id": layer_b_id,
                "radius": 6.0,
                "color": [0.3, 0.3, 0.9, 1.0],
                "keypoints": [[140.0, 140.0], [180.0, 140.0]]
            }),
        )
        .unwrap();
    let count_before_prefer_target = router
        .dispatch(
            "recording_get_status",
            serde_json::json!({ "flush": false }),
        )
        .unwrap()["trajectory"]["stroke_count"]
        .as_u64()
        .unwrap();
    let merge_rep = router
        .dispatch(
            "proposal_commit",
            serde_json::json!({ "proposal_id": "conflict-skip", "strategy": "PreferTarget" }),
        )
        .unwrap();
    assert!(!merge_rep["skipped_conflict_tiles"]
        .as_array()
        .unwrap()
        .is_empty());
    let count_after_prefer_target = router
        .dispatch(
            "recording_get_status",
            serde_json::json!({ "flush": false }),
        )
        .unwrap()["trajectory"]["stroke_count"]
        .as_u64()
        .unwrap();
    // Exactly layer_b_id's 1 stroke survives into replay (base_id's conflicted stroke is omitted).
    assert_eq!(count_after_prefer_target, count_before_prefer_target + 1);
}

#[test]
fn prefer_target_partial_clear_and_cross_tile_flood_fill_replay_parity() {
    let make_router_with_layer = |w: u32, h: u32| -> (McpToolRouter, u64) {
        let store = DocumentStore::new(w, h, ColorProfile::default());
        let mut router = McpToolRouter::new(store);
        let created = router
            .dispatch(
                "layer_mutate",
                serde_json::json!({ "branch": "main", "action": "create", "name": "Paint", "kind": "raster" }),
            )
            .unwrap();
        let layer_id = created["node_id"].as_u64().unwrap();
        (router, layer_id)
    };
    let pixel_at = |rgba: &[u8], w: u32, x: u32, y: u32| -> [u8; 4] {
        let i = ((y * w + x) as usize) * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    };

    // 1. Partial clear_layer conflict: tile (0,0) and (1,0) have ink on base layer.
    // Target modifies tile (1,0), proposal clears layer across both tiles -> PreferTarget
    // accepts tile (0,0) clear and skips tile (1,0). Replay must match: (0,0) cleared, (1,0) preserved.
    let (mut router, layer_id) = make_router_with_layer(512, 256);

    // Paint green ink in tile (0,0) around x=80 and tile (1,0) around x=340.
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": layer_id,
                "radius": 18.0,
                "color": [0.1, 0.85, 0.2, 1.0],
                "keypoints": [[80.0, 128.0], [92.0, 128.0]]
            }),
        )
        .unwrap();
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": layer_id,
                "radius": 18.0,
                "color": [0.1, 0.85, 0.2, 1.0],
                "keypoints": [[340.0, 128.0], [352.0, 128.0]]
            }),
        )
        .unwrap();

    router
        .dispatch(
            "proposal_begin",
            serde_json::json!({ "proposal_id": "partial-clear", "title": "Partial clear" }),
        )
        .unwrap();
    // Target touches tile (1,0) only.
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": layer_id,
                "radius": 10.0,
                "color": [0.95, 0.15, 0.15, 1.0],
                "keypoints": [[380.0, 128.0], [392.0, 128.0]]
            }),
        )
        .unwrap();
    // Proposal clears entire layer (touches both (0,0) and (1,0)).
    router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "proposal/partial-clear",
                "action": "clear",
                "node_id": layer_id
            }),
        )
        .unwrap();
    let rep = router
        .dispatch(
            "proposal_commit",
            serde_json::json!({ "proposal_id": "partial-clear", "strategy": "PreferTarget" }),
        )
        .unwrap();
    assert!(!rep["skipped_conflict_tiles"].as_array().unwrap().is_empty());

    let frame = router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "paper_rgba": [255, 255, 255, 255],
                "show_cursor": false,
                "include_png_base64": true
            }),
        )
        .unwrap();
    let png = BASE64
        .decode(frame["png_base64"].as_str().unwrap())
        .unwrap();
    let (rgba, w, _) = decode_png_to_rgba(&png).unwrap();
    // Tile (0,0) pixel at (80, 128) must be paper white (cleared!).
    assert_eq!(pixel_at(&rgba, w, 80, 128), [255, 255, 255, 255]);
    // Tile (1,0) pixels at (340, 128) & (380, 128) remain non-white (preserved by PreferTarget).
    assert_ne!(pixel_at(&rgba, w, 340, 128), [255, 255, 255, 255]);
    assert_ne!(pixel_at(&rgba, w, 380, 128), [255, 255, 255, 255]);

    // 2. Cross-tile flood fill conflict: seed in tile (0,0) fills into tile (1,0) while target modified tile (1,0).
    let (mut fill_router, fill_layer) = make_router_with_layer(512, 256);
    fill_router
        .dispatch(
            "proposal_begin",
            serde_json::json!({ "proposal_id": "fill-conflict", "title": "Cross tile fill" }),
        )
        .unwrap();
    // Target paints a small red dot in tile (1,0) away from flood seed (at x=420).
    fill_router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": fill_layer,
                "radius": 10.0,
                "color": [0.95, 0.15, 0.15, 1.0],
                "keypoints": [[420.0, 128.0], [430.0, 128.0]]
            }),
        )
        .unwrap();
    // Proposal runs an unbounded flood fill with seed (64, 64) in tile (0,0).
    fill_router
        .dispatch(
            "smart_flood_fill",
            serde_json::json!({
                "branch": "proposal/fill-conflict",
                "target_layer": fill_layer,
                "seed_points": [[64, 64]],
                "color": [0.1, 0.3, 0.95, 1.0],
                "tolerance": 0.1
            }),
        )
        .unwrap();
    let fill_rep = fill_router
        .dispatch(
            "proposal_commit",
            serde_json::json!({ "proposal_id": "fill-conflict", "strategy": "PreferTarget" }),
        )
        .unwrap();
    assert!(!fill_rep["skipped_conflict_tiles"]
        .as_array()
        .unwrap()
        .is_empty());

    let fill_frame = fill_router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "paper_rgba": [255, 255, 255, 255],
                "show_cursor": false,
                "include_png_base64": true
            }),
        )
        .unwrap();
    let fill_png = BASE64
        .decode(fill_frame["png_base64"].as_str().unwrap())
        .unwrap();
    let (fill_rgba, fw, _) = decode_png_to_rgba(&fill_png).unwrap();
    // Accepted tile (0,0) gets blue fill at (64, 64).
    let p0 = pixel_at(&fill_rgba, fw, 64, 64);
    assert!(
        p0[2] > 200 && p0[0] < 60,
        "expected blue at (64,64), got {p0:?}"
    );
    // Rejected tile (1,0) outside the red stroke remains paper white in replay (not blue!).
    assert_eq!(pixel_at(&fill_rgba, fw, 300, 64), [255, 255, 255, 255]);
}

#[test]
fn bounded_roi_flood_fill_replay_stays_inside_roi() {
    let store = DocumentStore::new(512, 256, ColorProfile::default());
    let mut router = McpToolRouter::new(store);
    let created = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "name": "Fill", "kind": "raster" }),
        )
        .unwrap();
    let layer_id = created["node_id"].as_u64().unwrap();

    router
        .dispatch(
            "smart_flood_fill",
            serde_json::json!({
                "branch": "main",
                "target_layer": layer_id,
                "seed_points": [[40, 40]],
                "color": [0.1, 0.2, 0.95, 1.0],
                "tolerance": 0.1,
                "roi": { "x": 32, "y": 32, "width": 16, "height": 16 }
            }),
        )
        .unwrap();

    let exported = router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "paper_rgba": [255, 255, 255, 255],
                "show_cursor": false,
                "include_png_base64": true
            }),
        )
        .unwrap();
    let png = BASE64
        .decode(exported["png_base64"].as_str().unwrap())
        .unwrap();
    let (rgba, w, _) = decode_png_to_rgba(&png).unwrap();
    let i_in = ((40 * w + 40) as usize) * 4;
    let inside = &rgba[i_in..i_in + 4];
    assert!(inside[2] > 200 && inside[0] < 60, "inside={inside:?}");
    let i_out = ((40 * w + 350) as usize) * 4;
    assert_eq!(&rgba[i_out..i_out + 4], &[255, 255, 255, 255]);
}

#[test]
fn failed_proposal_batch_leaves_no_empty_staged_trajectory() {
    let store = DocumentStore::new(256, 256, ColorProfile::default());
    let mut router = McpToolRouter::new(store);
    router
        .dispatch(
            "proposal_begin",
            serde_json::json!({ "proposal_id": "bad-batch", "title": "Bad batch" }),
        )
        .unwrap();

    let err = router
        .dispatch(
            "batch_execute",
            serde_json::json!({
                "branch": "proposal/bad-batch",
                "operations": [
                    {
                        "tool": "raster_draw_strokes",
                        "arguments": {
                            "layer_id": 9999999,
                            "radius": 4.0,
                            "color": [0.0, 0.0, 0.0, 1.0],
                            "keypoints": [[10.0, 10.0], [20.0, 20.0]]
                        }
                    }
                ]
            }),
        )
        .unwrap_err();
    let _ = err;

    // Fresh proposal branch with a rolled-back batch must still fail TrajectoryJson export
    // (no phantom empty entry inserted into staged_trajectories).
    let export_err = router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_json",
                "branch": "proposal/bad-batch"
            }),
        )
        .unwrap_err();
    assert!(
        export_err.to_string().contains("no trajectory"),
        "unexpected error: {export_err}"
    );
}

#[test]
fn vector_draw_strokes_keypoint_pressures_varies_stroke_width_and_validates_len() {
    let store = DocumentStore::new(256, 128, ColorProfile::default());
    let mut router = McpToolRouter::new(store);

    let line_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "main",
                "action": "create",
                "kind": "vector",
                "name": "PressureVector"
            }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();

    // Mismatched keypoint_pressures length must return a validation error.
    let err = router
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": line_id,
                "brush_preset": "pen",
                "radius": 10.0,
                "color": [0.0, 0.0, 0.0, 1.0],
                "keypoints": [[20.0, 64.0], [128.0, 64.0], [236.0, 64.0]],
                "keypoint_pressures": [0.1, 1.0]
            }),
        )
        .unwrap_err();
    assert!(
        err.to_string().contains("keypoint_pressures length"),
        "unexpected error: {err}"
    );

    // Light ends (0.1) and heavy center (1.0).
    router
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": line_id,
                "brush_preset": "pen",
                "radius": 12.0,
                "color": [0.0, 0.0, 0.0, 1.0],
                "keypoints": [[24.0, 64.0], [128.0, 64.0], [232.0, 64.0]],
                "keypoint_pressures": [0.1, 1.0, 0.1]
            }),
        )
        .unwrap();

    let count_dark_col = |x: i32| -> usize {
        let snap = router.store().snapshot("main").unwrap();
        let node = snap.node(NodeId(line_id)).unwrap();
        let NodeContent::Vector { cached_tiles, .. } = &node.content else {
            panic!("expected vector layer");
        };
        let mut count = 0usize;
        for y in 40..=88 {
            let coord = saier_scene::TileCoord::from_pixel(x, y);
            if let Some(tid) = cached_tiles.get(&coord) {
                let buf = router.store().pool().get(*tid).unwrap();
                let (ox, oy) = coord.pixel_origin();
                let px = buf.get_pixel((x - ox) as u32, (y - oy) as u32);
                if px[3] > 20_000 {
                    count += 1;
                }
            }
        }
        count
    };

    let left_span = count_dark_col(28);
    let mid_span = count_dark_col(128);
    let right_span = count_dark_col(228);
    assert!(
        mid_span >= left_span * 3 && mid_span >= right_span * 3,
        "expected wide middle vs thin ends: left={left_span}, mid={mid_span}, right={right_span}"
    );
}

#[test]
fn smart_flood_fill_roi_and_stray_lineart_seed_match_replay() {
    let store = DocumentStore::new(128, 128, ColorProfile::default());
    let mut router = McpToolRouter::new(store);

    let base_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "main",
                "action": "create",
                "kind": "raster",
                "name": "BaseColor"
            }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let line_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "main",
                "action": "create",
                "kind": "vector",
                "name": "LineArt"
            }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();

    // Closed square box on LineArt: x,y in 20..=100.
    router
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": line_id,
                "brush_preset": "pen",
                "radius": 2.5,
                "color": [0.0, 0.0, 0.0, 1.0],
                "keypoints": [[20.0, 20.0], [100.0, 20.0], [100.0, 100.0], [20.0, 100.0]],
                "closed": true,
                "envelope": { "kind": "Constant" }
            }),
        )
        .unwrap();

    // Seed (50, 50) is inside the box; (20, 20) lands directly on a stroke control point.
    // ROI limits filling strictly to x in 15..80, y in 15..80.
    let res = router
        .dispatch(
            "smart_flood_fill",
            serde_json::json!({
                "branch": "main",
                "target_layer": base_id,
                "reference_layers": [line_id],
                "seed_points": [[50, 50], [20, 20]],
                "color": [0.1, 0.5, 0.95, 1.0],
                "tolerance": 0.14,
                "close_gap_px": 1,
                "expand_px": 0,
                "roi": { "x": 15, "y": 15, "width": 65, "height": 65 }
            }),
        )
        .unwrap();
    assert_eq!(res["ignored_seed_count"].as_u64(), Some(1));

    let mut query_top_rgba = |x: u32, y: u32| -> serde_json::Value {
        router
            .dispatch(
                "scene_query_point",
                serde_json::json!({ "branch": "main", "x": x, "y": y }),
            )
            .unwrap()
    };
    let in_roi = query_top_rgba(50, 50);
    assert!(in_roi
        .as_array()
        .unwrap()
        .iter()
        .any(|h| h["node_id"].as_u64() == Some(base_id)));

    let outside_roi = query_top_rgba(88, 50);
    assert!(!outside_roi
        .as_array()
        .unwrap()
        .iter()
        .any(|h| h["node_id"].as_u64() == Some(base_id)));

    let outside_box = query_top_rgba(5, 5);
    assert!(!outside_box
        .as_array()
        .unwrap()
        .iter()
        .any(|h| h["node_id"].as_u64() == Some(base_id)));

    // Confirm trajectory replay honors clip_roi and stray-seed isolation identically.
    let traj = router.trajectory();
    let frame = traj.render_replay_rgba_with_options(
        128,
        128,
        1.0,
        saier_timelapse::TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: true,
        },
    );
    let px = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 128 + x) * 4;
        [frame[i], frame[i + 1], frame[i + 2], frame[i + 3]]
    };
    assert!(px(50, 50)[2] > 200 && px(50, 50)[0] < 60);
    assert_eq!(px(88, 50), [255, 255, 255, 255]);
    assert_eq!(px(5, 5), [255, 255, 255, 255]);
}

#[test]
fn prefer_target_preserves_seed_overwritten_fill_and_middle_stroke_tiles() {
    let store = DocumentStore::new(1024, 256, ColorProfile::default());
    let mut router = McpToolRouter::new(store);

    let base_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "main",
                "action": "create",
                "kind": "raster",
                "name": "BaseColor"
            }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let line_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "main",
                "action": "create",
                "kind": "vector",
                "name": "LineArt"
            }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();

    // Closed box spanning tiles (0,0) and (1,0): x in 20..=490, y in 20..=210.
    router
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": line_id,
                "brush_preset": "pen",
                "radius": 2.5,
                "color": [0.0, 0.0, 0.0, 1.0],
                "keypoints": [[20.0, 20.0], [490.0, 20.0], [490.0, 210.0], [20.0, 210.0]],
                "closed": true,
                "envelope": { "kind": "Constant" }
            }),
        )
        .unwrap();

    // Begin proposal branch from main.
    let prop = router
        .dispatch(
            "proposal_begin",
            serde_json::json!({
                "proposal_id": "p1",
                "title": "Fill and cross-tile stroke",
                "from_branch": "main"
            }),
        )
        .unwrap();
    let prop_branch = prop["branch"].as_str().unwrap().to_owned();

    // Proposal flood-fills inside the box from seed (100, 120) [tile (0,0)], reaching tile (1,0) at (350, 120).
    router
        .dispatch(
            "smart_flood_fill",
            serde_json::json!({
                "branch": prop_branch,
                "target_layer": base_id,
                "reference_layers": [line_id],
                "seed_points": [[100, 120]],
                "color": [0.1, 0.45, 0.95, 1.0],
                "tolerance": 0.14,
                "close_gap_px": 1,
                "expand_px": 0
            }),
        )
        .unwrap();

    // Proposal also draws a horizontal green stroke crossing 4 tiles: (0,0), (1,0), (2,0), (3,0).
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": prop_branch,
                "layer_id": base_id,
                "brush_preset": "pen",
                "radius": 6.0,
                "color": [0.1, 0.85, 0.25, 1.0],
                "keypoints": [[30.0, 240.0], [900.0, 240.0]],
                "envelope": { "kind": "Constant" }
            }),
        )
        .unwrap();

    // Concurrent edits on main touch tile (0,0) (right on the fill seed (100, 120)) and tile (3,0) (right endpoint (900, 240)).
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": base_id,
                "brush_preset": "pen",
                "radius": 10.0,
                "color": [0.95, 0.1, 0.1, 1.0],
                "keypoints": [[95.0, 120.0], [105.0, 120.0]],
                "envelope": { "kind": "Constant" }
            }),
        )
        .unwrap();
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": base_id,
                "brush_preset": "pen",
                "radius": 10.0,
                "color": [0.95, 0.1, 0.1, 1.0],
                "keypoints": [[895.0, 240.0], [905.0, 240.0]],
                "envelope": { "kind": "Constant" }
            }),
        )
        .unwrap();

    // Commit with PreferTarget: conflicting tiles (0,0) and (3,0) keep main's red,
    // while non-conflicting tile (1,0) keeps the blue fill and tiles (1,0),(2,0) keep the green stroke.
    router
        .dispatch(
            "proposal_commit",
            serde_json::json!({
                "proposal_id": "p1",
                "strategy": "PreferTarget"
            }),
        )
        .unwrap();

    let traj = router.trajectory();
    let frame = traj.render_replay_rgba_with_options(
        1024,
        256,
        1.0,
        saier_timelapse::TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: true,
        },
    );
    let px = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 1024 + x) * 4;
        [frame[i], frame[i + 1], frame[i + 2], frame[i + 3]]
    };

    // Conflict tile (0,0): seed pixel retains target's red.
    assert!(
        px(100, 120)[0] > 200 && px(100, 120)[2] < 60,
        "expected red at seed conflict (100,120), got {:?}",
        px(100, 120)
    );
    // Non-conflicting tile (1,0): flood fill preserved as blue even though seed was overwritten!
    assert!(
        px(350, 120)[2] > 200 && px(350, 120)[0] < 60,
        "expected blue fill preserved at (350,120), got {:?}",
        px(350, 120)
    );
    // Non-conflicting middle stroke tiles (1,0) and (2,0): green stroke preserved even though endpoints conflicted!
    assert!(
        px(380, 240)[1] > 170 && px(380, 240)[0] < 70,
        "expected green middle stroke preserved at (380,240), got {:?}",
        px(380, 240)
    );
    assert!(
        px(640, 240)[1] > 170 && px(640, 240)[0] < 70,
        "expected green middle stroke preserved at (640,240), got {:?}",
        px(640, 240)
    );
    // Conflict tile (3,0): right endpoint retains target's red.
    assert!(
        px(900, 240)[0] > 200 && px(900, 240)[1] < 60,
        "expected red at endpoint conflict (900,240), got {:?}",
        px(900, 240)
    );
}

#[test]
fn implicit_large_canvas_flood_fill_replay_stays_in_working_roi() {
    let store = DocumentStore::new(3000, 1400, ColorProfile::default());
    let mut router = McpToolRouter::new(store);

    let base_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "main",
                "action": "create",
                "kind": "raster",
                "name": "Base"
            }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();

    router
        .dispatch(
            "smart_flood_fill",
            serde_json::json!({
                "branch": "main",
                "target_layer": base_id,
                "reference_layers": [],
                "seed_points": [[64, 64]],
                "color": [0.1, 0.5, 0.95, 1.0],
                "tolerance": 0.14,
                "close_gap_px": 0,
                "expand_px": 0
            }),
        )
        .unwrap();

    // Live canvas at (2400, 640) lies outside the clamped 2048x2048 working ROI.
    let far_hits = router
        .dispatch(
            "scene_query_point",
            serde_json::json!({ "branch": "main", "x": 2400, "y": 640 }),
        )
        .unwrap();
    assert!(
        !far_hits
            .as_array()
            .unwrap()
            .iter()
            .any(|h| h["node_id"].as_u64() == Some(base_id)),
        "expected (2400,640) to be outside working ROI on live canvas"
    );

    let traj = router.trajectory();
    let frame = traj.render_replay_rgba_with_options(
        3000,
        1400,
        1.0,
        saier_timelapse::TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: true,
        },
    );
    let px = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 3000 + x) * 4;
        [frame[i], frame[i + 1], frame[i + 2], frame[i + 3]]
    };

    assert!(
        px(64, 64)[2] > 200 && px(64, 64)[0] < 60,
        "expected blue inside fill at (64,64), got {:?}",
        px(64, 64)
    );
    assert_eq!(
        px(2400, 640),
        [255, 255, 255, 255],
        "expected replay at (2400,640) to remain paper white outside working ROI"
    );
}

#[test]
fn raster_fill_shape_vector_opacity_clipping_and_add_glow_match_replay() {
    let store = DocumentStore::new(128, 128, ColorProfile::default());
    let mut router = McpToolRouter::new(store);

    let base_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "main",
                "action": "create",
                "kind": "raster",
                "name": "Base"
            }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();

    // Reject < 3 keypoints cleanly.
    let err = router
        .dispatch(
            "raster_fill_shape",
            serde_json::json!({
                "branch": "main",
                "layer_id": base_id,
                "keypoints": [[10.0, 10.0], [40.0, 10.0]],
                "color": [0.2, 0.4, 0.9, 1.0]
            }),
        )
        .unwrap_err();
    assert!(
        err.to_string().contains("at least 3"),
        "unexpected err: {err}"
    );

    let shadow_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "main",
                "action": "create",
                "kind": "raster",
                "name": "ClippedShadow",
                "clipping_mask": true,
                "opacity": 0.5
            }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();

    let glow_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "main",
                "action": "create",
                "kind": "raster",
                "name": "GlowLayer",
                "blend_mode": "AddGlow"
            }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();

    let vec_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "main",
                "action": "create",
                "kind": "vector",
                "name": "SemiVector"
            }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();

    // Paint inside batch_execute: base shape on base layer, wide clipped shadow, AddGlow spot, and translucent vector line.
    let batch = router
        .dispatch(
            "batch_execute",
            serde_json::json!({
                "branch": "main",
                "label": "Shape+Clip+Glow+VectorOpacity",
                "operations": [
                    {
                        "tool": "raster_fill_shape",
                        "arguments": {
                            "layer_id": base_id,
                            "smooth": false,
                            "keypoints": [[20.0, 20.0], [100.0, 20.0], [100.0, 100.0], [20.0, 100.0]],
                            "color": [0.1, 0.2, 0.45, 1.0]
                        }
                    },
                    {
                        "tool": "raster_draw_strokes",
                        "arguments": {
                            "layer_id": shadow_id,
                            "brush_preset": "pen",
                            "radius": 8.0,
                            "color": [0.1, 0.95, 0.2, 1.0],
                            "keypoints": [[6.0, 60.0], [116.0, 60.0]],
                            "envelope": { "kind": "Constant" }
                        }
                    },
                    {
                        "tool": "raster_draw_strokes",
                        "arguments": {
                            "layer_id": glow_id,
                            "brush_preset": "pen",
                            "radius": 10.0,
                            "color": [0.2, 0.75, 0.9, 0.8],
                            "keypoints": [[56.0, 35.0], [64.0, 35.0]],
                            "envelope": { "kind": "Constant" }
                        }
                    },
                    {
                        "tool": "vector_draw_strokes",
                        "arguments": {
                            "layer_id": vec_id,
                            "brush_preset": "pen",
                            "radius": 6.0,
                            "opacity": 0.06,
                            "color": [0.95, 0.1, 0.1, 1.0],
                            "keypoints": [[25.0, 82.0], [95.0, 82.0]],
                            "envelope": { "kind": "Constant" }
                        }
                    }
                ]
            }),
        )
        .unwrap();
    assert_eq!(batch["operation_count"].as_u64(), Some(4));

    let (cap_res, live_rgba) = router
        .canvas_capture_view_with_rgba(CanvasCaptureViewParams {
            branch: "main".to_owned(),
            roi: None,
            max_dim: None,
            grid_step_px: None,
            draw_bounds_overlay: false,
            include_png_base64: false,
        })
        .unwrap();
    assert!(cap_res.content_hash != 0);
    let live_px = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 128 + x) * 4;
        [
            live_rgba[i],
            live_rgba[i + 1],
            live_rgba[i + 2],
            live_rgba[i + 3],
        ]
    };
    let live_over_white = |x: usize, y: usize| -> [u8; 4] {
        let p = live_px(x, y);
        let a = f32::from(p[3]) / 255.0;
        let comp = |c: u8| -> u8 {
            let lin = saier_scene::srgb_u8_to_linear(c) * a + (1.0 - a);
            saier_scene::linear_to_srgb_u8(lin.clamp(0.0, 1.0))
        };
        [comp(p[0]), comp(p[1]), comp(p[2]), 255]
    };

    assert_eq!(live_px(10, 60), [0, 0, 0, 0]);
    let live_clip = live_over_white(60, 60);
    assert!(live_clip[1] > 110 && live_clip[1] < 210, "{live_clip:?}");
    let live_glow = live_over_white(60, 35);
    assert!(live_glow[2] > 210 && live_glow[1] > 175, "{live_glow:?}");
    let live_vec = live_over_white(60, 82);
    assert!(live_vec[0] > 70 && live_vec[0] < 190, "{live_vec:?}");

    // Replay at 100%: clipped shadow outside x=10 stays paper white; inside (60,60) is green-tinted;
    // AddGlow spot (60,35) is bright additive cyan; semi-transparent red vector (60,82) blends softly.
    let traj = router.trajectory();
    let frame = traj.render_replay_rgba_with_options(
        128,
        128,
        1.0,
        saier_timelapse::TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: true,
        },
    );
    let px = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 128 + x) * 4;
        [frame[i], frame[i + 1], frame[i + 2], frame[i + 3]]
    };

    assert_eq!(px(10, 60), [255, 255, 255, 255]);
    assert!(
        px(60, 60)[1] > 110 && px(60, 60)[1] < 210,
        "{:?}",
        px(60, 60)
    );
    assert!(
        px(60, 35)[2] > 210 && px(60, 35)[1] > 175,
        "{:?}",
        px(60, 35)
    );
    assert!(
        px(60, 82)[0] > 70 && px(60, 82)[0] < 190,
        "{:?}",
        px(60, 82)
    );
}

#[test]
fn prefer_target_9000px_two_raw_points_stroke_preserves_accepted_pixels() {
    let store = DocumentStore::new(9000, 256, ColorProfile::default());
    let mut router = McpToolRouter::new(store);

    let base_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "main",
                "action": "create",
                "kind": "raster",
                "name": "Base"
            }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();

    let prop_branch = router
        .dispatch(
            "proposal_begin",
            serde_json::json!({
                "proposal_id": "long-raw",
                "title": "Long raw stroke",
                "from_branch": "main"
            }),
        )
        .unwrap()["branch"]
        .as_str()
        .unwrap()
        .to_owned();

    // Two raw points spanning > i16 quarter-pixels across tiles (0,0)..=(35,0).
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": prop_branch,
                "layer_id": base_id,
                "brush_preset": "pen",
                "radius": 6.0,
                "color": [0.1, 0.85, 0.25, 1.0],
                "points": [
                    { "x": 16.0, "y": 16.0, "pressure": 1.0 },
                    { "x": 8984.0, "y": 16.0, "pressure": 1.0 }
                ]
            }),
        )
        .unwrap();

    // Concurrent red dots on main at both endpoints (tiles (0,0) and (35,0)).
    for x in [16.0, 8984.0] {
        router
            .dispatch(
                "raster_draw_strokes",
                serde_json::json!({
                    "branch": "main",
                    "layer_id": base_id,
                    "brush_preset": "pen",
                    "radius": 10.0,
                    "color": [0.95, 0.1, 0.1, 1.0],
                    "keypoints": [[x - 4.0, 16.0], [x + 4.0, 16.0]],
                    "envelope": { "kind": "Constant" }
                }),
            )
            .unwrap();
    }

    router
        .dispatch(
            "proposal_commit",
            serde_json::json!({
                "proposal_id": "long-raw",
                "strategy": "PreferTarget"
            }),
        )
        .unwrap();

    // Compare merged live canvas pixel at (8500, 16) with replay pixel at (8500, 16).
    let snap = router.store().snapshot("main").unwrap();
    let live_patch = saier_scene::composite_roi(
        &snap,
        router.store().pool(),
        saier_scene::RectU32::new(8500, 16, 1, 1),
    );
    let live_r = live_patch[0];
    let live_g = live_patch[1];
    assert!(
        live_g > 170 && live_r < 70,
        "expected green at (8500,16) in merged canvas, got r={live_r}, g={live_g}"
    );

    let replay = router.trajectory().render_replay_rgba_with_options(
        9000,
        256,
        1.0,
        saier_timelapse::TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: true,
        },
    );
    let px = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 9000 + x) * 4;
        [replay[i], replay[i + 1], replay[i + 2], replay[i + 3]]
    };
    assert!(
        px(8500, 16)[1] > 170 && px(8500, 16)[0] < 70,
        "expected green in replay at (8500,16), got {:?}",
        px(8500, 16)
    );
    assert!(px(16, 16)[0] > 200 && px(16, 16)[1] < 60);
    assert!(px(8984, 16)[0] > 200 && px(8984, 16)[1] < 60);
}

#[test]
fn prefer_target_zero_net_clear_and_modified_reference_flood_fill_match_merged_canvas() {
    // Part 1: proposal paints and clears tile (0,0) -> net 0 change vs base,
    // while main painted red on (0,0). Replay must NOT clear main's red pixels.
    {
        let store = DocumentStore::new(512, 256, ColorProfile::default());
        let mut router = McpToolRouter::new(store);
        let base_id = router
            .dispatch(
                "layer_mutate",
                serde_json::json!({
                    "branch": "main",
                    "action": "create",
                    "kind": "raster",
                    "name": "Base"
                }),
            )
            .unwrap()["node_id"]
            .as_u64()
            .unwrap();

        let prop_branch = router
            .dispatch(
                "proposal_begin",
                serde_json::json!({
                    "proposal_id": "paint-then-clear",
                    "title": "Paint then clear",
                    "from_branch": "main"
                }),
            )
            .unwrap()["branch"]
            .as_str()
            .unwrap()
            .to_owned();

        router
            .dispatch(
                "raster_draw_strokes",
                serde_json::json!({
                    "branch": prop_branch,
                    "layer_id": base_id,
                    "brush_preset": "pen",
                    "radius": 8.0,
                    "color": [0.1, 0.2, 0.95, 1.0],
                    "keypoints": [[60.0, 60.0], [70.0, 60.0]],
                    "envelope": { "kind": "Constant" }
                }),
            )
            .unwrap();
        router
            .dispatch(
                "layer_mutate",
                serde_json::json!({
                    "branch": prop_branch,
                    "action": "clear",
                    "node_id": base_id
                }),
            )
            .unwrap();

        router
            .dispatch(
                "raster_draw_strokes",
                serde_json::json!({
                    "branch": "main",
                    "layer_id": base_id,
                    "brush_preset": "pen",
                    "radius": 10.0,
                    "color": [0.95, 0.1, 0.1, 1.0],
                    "keypoints": [[56.0, 60.0], [74.0, 60.0]],
                    "envelope": { "kind": "Constant" }
                }),
            )
            .unwrap();

        router
            .dispatch(
                "proposal_commit",
                serde_json::json!({
                    "proposal_id": "paint-then-clear",
                    "strategy": "PreferTarget"
                }),
            )
            .unwrap();

        let snap = router.store().snapshot("main").unwrap();
        let live = saier_scene::composite_roi(
            &snap,
            router.store().pool(),
            saier_scene::RectU32::new(64, 60, 1, 1),
        );
        assert!(live[0] > 200);

        let replay = router.trajectory().render_replay_rgba_with_options(
            512,
            256,
            1.0,
            saier_timelapse::TrajectoryReplayOptions {
                paper_rgba: [255, 255, 255, 255],
                show_cursor: false,
                include_hover: false,
                animate_fills: true,
            },
        );
        let idx = (60 * 512 + 64) * 4;
        assert!(
            replay[idx] > 200 && replay[idx + 1] < 60 && replay[idx + 2] < 60,
            "expected main's red preserved in replay at (64,60), got {:?}",
            &replay[idx..idx + 4]
        );
    }

    // Part 2: main modifies a sampled pixel on LineArt at the fill seed AND paints red on Base in tile (0,0),
    // comparing sampled points between merged canvas and trajectory replay.
    {
        let store = DocumentStore::new(512, 256, ColorProfile::default());
        let mut router = McpToolRouter::new(store);
        let base_id = router
            .dispatch(
                "layer_mutate",
                serde_json::json!({
                    "branch": "main",
                    "action": "create",
                    "kind": "raster",
                    "name": "Base"
                }),
            )
            .unwrap()["node_id"]
            .as_u64()
            .unwrap();
        let line_id = router
            .dispatch(
                "layer_mutate",
                serde_json::json!({
                    "branch": "main",
                    "action": "create",
                    "kind": "vector",
                    "name": "LineArt"
                }),
            )
            .unwrap()["node_id"]
            .as_u64()
            .unwrap();

        router
            .dispatch(
                "vector_draw_strokes",
                serde_json::json!({
                    "branch": "main",
                    "layer_id": line_id,
                    "brush_preset": "pen",
                    "radius": 2.5,
                    "color": [0.0, 0.0, 0.0, 1.0],
                    "keypoints": [[20.0, 20.0], [490.0, 20.0], [490.0, 210.0], [20.0, 210.0]],
                    "closed": true,
                    "envelope": { "kind": "Constant" }
                }),
            )
            .unwrap();

        let prop_branch = router
            .dispatch(
                "proposal_begin",
                serde_json::json!({
                    "proposal_id": "fill-ref-mod",
                    "title": "Fill with ref modified",
                    "from_branch": "main"
                }),
            )
            .unwrap()["branch"]
            .as_str()
            .unwrap()
            .to_owned();

        router
            .dispatch(
                "smart_flood_fill",
                serde_json::json!({
                    "branch": prop_branch,
                    "target_layer": base_id,
                    "reference_layers": [line_id],
                    "seed_points": [[64, 120]],
                    "color": [0.1, 0.45, 0.95, 1.0],
                    "tolerance": 0.14,
                    "close_gap_px": 1,
                    "expand_px": 0
                }),
            )
            .unwrap();

        // Main modifies a sampled LineArt pixel right on seed (64, 120) and paints red on Base at (100, 120).
        router
            .dispatch(
                "vector_draw_strokes",
                serde_json::json!({
                    "branch": "main",
                    "layer_id": line_id,
                    "brush_preset": "pen",
                    "radius": 6.0,
                    "color": [0.0, 0.0, 0.0, 1.0],
                    "keypoints": [[60.0, 120.0], [68.0, 120.0]],
                    "envelope": { "kind": "Constant" }
                }),
            )
            .unwrap();
        router
            .dispatch(
                "raster_draw_strokes",
                serde_json::json!({
                    "branch": "main",
                    "layer_id": base_id,
                    "brush_preset": "pen",
                    "radius": 10.0,
                    "color": [0.95, 0.1, 0.1, 1.0],
                    "keypoints": [[96.0, 120.0], [104.0, 120.0]],
                    "envelope": { "kind": "Constant" }
                }),
            )
            .unwrap();

        router
            .dispatch(
                "proposal_commit",
                serde_json::json!({
                    "proposal_id": "fill-ref-mod",
                    "strategy": "PreferTarget"
                }),
            )
            .unwrap();

        let snap = router.store().snapshot("main").unwrap();
        let live_rgba = saier_scene::composite_roi(
            &snap,
            router.store().pool(),
            saier_scene::RectU32::new(0, 0, 512, 256),
        );
        let replay = router.trajectory().render_replay_rgba_with_options(
            512,
            256,
            1.0,
            saier_timelapse::TrajectoryReplayOptions {
                paper_rgba: [255, 255, 255, 255],
                show_cursor: false,
                include_hover: false,
                animate_fills: true,
            },
        );
        for &(x, y) in &[(100usize, 120usize), (350, 120), (400, 240)] {
            let lidx = (y * 512 + x) * 4;
            let a = f32::from(live_rgba[lidx + 3]) / 255.0;
            let composite_over_white = |chan: u8| -> u8 {
                let lin = saier_scene::srgb_u8_to_linear(chan) * a + (1.0 - a);
                saier_scene::linear_to_srgb_u8(lin.clamp(0.0, 1.0))
            };
            let live_srgb = [
                composite_over_white(live_rgba[lidx]),
                composite_over_white(live_rgba[lidx + 1]),
                composite_over_white(live_rgba[lidx + 2]),
                255,
            ];
            let rep_srgb = [
                replay[lidx],
                replay[lidx + 1],
                replay[lidx + 2],
                replay[lidx + 3],
            ];
            assert!(
                live_srgb[0].abs_diff(rep_srgb[0]) <= 8
                    && live_srgb[1].abs_diff(rep_srgb[1]) <= 8
                    && live_srgb[2].abs_diff(rep_srgb[2]) <= 8,
                "replay mismatch vs merged canvas at ({x},{y}): live={live_srgb:?}, replay={rep_srgb:?}"
            );
        }
    }
}

#[test]
fn malformed_stroke_subdivisions_rejected_and_batch_rollback_restores_dirty_flag() {
    let tmp_dir =
        std::env::temp_dir().join(format!("saier-mcp-batch-dirty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let proj_path = tmp_dir.join("clean.saier");

    let store = DocumentStore::new(256, 256, ColorProfile::default());
    let mut router = McpToolRouter::new(store);
    let base_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "main",
                "action": "create",
                "kind": "raster",
                "name": "Base"
            }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let vec_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "main",
                "action": "create",
                "kind": "vector",
                "name": "Vec"
            }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    router
        .dispatch(
            "project_io",
            serde_json::json!({
                "action": "save",
                "path": proj_path.to_string_lossy()
            }),
        )
        .unwrap();
    assert!(!router.has_unsaved_mutations());

    // Overflow / oversized subdivisions_per_segment must return Validation error, never panic.
    let err_r = router.dispatch(
        "raster_draw_strokes",
        serde_json::json!({
            "branch": "main",
            "layer_id": base_id,
            "brush_preset": "pen",
            "radius": 4.0,
            "color": [0.0, 0.0, 0.0, 1.0],
            "keypoints": [[10.0, 10.0], [50.0, 50.0]],
            "subdivisions_per_segment": usize::MAX
        }),
    );
    assert!(matches!(err_r, Err(saier_mcp::McpError::Validation(_))));
    let err_v = router.dispatch(
        "vector_draw_strokes",
        serde_json::json!({
            "branch": "main",
            "layer_id": vec_id,
            "brush_preset": "pen",
            "radius": 4.0,
            "color": [0.0, 0.0, 0.0, 1.0],
            "keypoints": [[10.0, 10.0], [50.0, 50.0]],
            "subdivisions_per_segment": usize::MAX
        }),
    );
    assert!(matches!(err_v, Err(saier_mcp::McpError::Validation(_))));
    let err_shape = router.dispatch(
        "raster_fill_shape",
        serde_json::json!({
            "branch": "main",
            "layer_id": base_id,
            "smooth": true,
            "keypoints": [[10.0, 10.0], [50.0, 10.0], [50.0, 50.0]],
            "color": [0.0, 0.0, 0.0, 1.0],
            "subdivisions_per_segment": usize::MAX
        }),
    );
    assert!(matches!(err_shape, Err(saier_mcp::McpError::Validation(_))));
    assert!(!router.has_unsaved_mutations());

    // Failed batch_execute after a succeeding inner op must roll back has_unsaved_mutations() to false.
    let batch_err = router.dispatch(
        "batch_execute",
        serde_json::json!({
            "branch": "main",
            "operations": [
                {
                    "tool": "layer_mutate",
                    "arguments": {
                        "action": "create",
                        "kind": "raster",
                        "name": "Temp"
                    }
                },
                {
                    "tool": "raster_draw_strokes",
                    "arguments": {
                        "layer_id": base_id,
                        "brush_preset": "pen",
                        "radius": 4.0,
                        "color": [0.0, 0.0, 0.0, 1.0],
                        "keypoints": [[10.0, 10.0], [50.0, 50.0]],
                        "subdivisions_per_segment": 999999
                    }
                }
            ]
        }),
    );
    assert!(batch_err.is_err());
    assert!(
        !router.has_unsaved_mutations(),
        "expected dirty flag to be restored to clean after failed batch_execute"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn autosave_detached_after_unrelated_project_load_leaves_original_untouched() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-mcp-autosave-detach-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let proj_a = tmp_dir.join("a.saier");
    let proj_b = tmp_dir.join("b.saier");

    {
        let mut r_a = McpToolRouter::new(DocumentStore::new(128, 128, ColorProfile::default()));
        r_a.dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "OrigA" }),
        )
        .unwrap();
        r_a.dispatch(
            "project_io",
            serde_json::json!({ "action": "save", "path": proj_a.to_string_lossy() }),
        )
        .unwrap();

        let mut r_b = McpToolRouter::new(DocumentStore::new(128, 128, ColorProfile::default()));
        r_b.dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "OtherB" }),
        )
        .unwrap();
        r_b.dispatch(
            "project_io",
            serde_json::json!({ "action": "save", "path": proj_b.to_string_lossy() }),
        )
        .unwrap();
    }

    let mut router = McpToolRouter::new(DocumentStore::new(128, 128, ColorProfile::default()));
    router
        .dispatch(
            "project_io",
            serde_json::json!({ "action": "load", "path": proj_a.to_string_lossy() }),
        )
        .unwrap();
    router.bind_autosave_target(&proj_a, true).unwrap();

    // Load unrelated project B with zero subsequent edits.
    router
        .dispatch(
            "project_io",
            serde_json::json!({ "action": "load", "path": proj_b.to_string_lossy() }),
        )
        .unwrap();

    let saved = router.autosave_project_if_changed(&proj_a, true).unwrap();
    assert!(
        !saved,
        "autosave on A must detach after switching active document via project_io(load B)"
    );

    let db_a = saier_storage::SaierProjectDb::open_readonly(&proj_a).unwrap();
    let outline_a = db_a
        .load_store()
        .unwrap()
        .snapshot("main")
        .unwrap()
        .to_outline();
    assert_eq!(outline_a.root.children.len(), 1);
    assert_eq!(outline_a.root.children[0].name, "OrigA");

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn drawing_and_shape_work_budget_rejects_overflow_coords_feather_and_excessive_work() {
    let mut router = McpToolRouter::new(DocumentStore::new(1024, 1024, ColorProfile::default()));
    let layer_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "R" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let vec_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "vector", "name": "V" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();

    // Huge finite feather & huge finite coords in raster_fill_shape.
    assert!(router
        .dispatch(
            "raster_fill_shape",
            serde_json::json!({
                "layer_id": layer_id,
                "keypoints": [[10.0, 10.0], [50.0, 10.0], [50.0, 50.0]],
                "color": [1.0, 0.0, 0.0, 1.0],
                "feather_px": 1e9
            }),
        )
        .is_err());
    assert!(router
        .dispatch(
            "raster_fill_shape",
            serde_json::json!({
                "layer_id": layer_id,
                "keypoints": [[1e30, 10.0], [50.0, 10.0], [50.0, 50.0]],
                "color": [1.0, 0.0, 0.0, 1.0]
            }),
        )
        .is_err());

    // Excessive polygon bbox area * vertices budget (> 250M ops) on 1024x1024 canvas.
    let many_kps: Vec<[f32; 2]> = (0..400)
        .map(|i| {
            let ang = (i as f32) * std::f32::consts::TAU / 400.0;
            [512.0 + 480.0 * ang.cos(), 512.0 + 480.0 * ang.sin()]
        })
        .collect();
    assert!(router
        .dispatch(
            "raster_fill_shape",
            serde_json::json!({
                "layer_id": layer_id,
                "smooth": false,
                "keypoints": many_kps,
                "color": [1.0, 0.0, 0.0, 1.0]
            }),
        )
        .is_err());

    // Huge finite radius and huge finite coords on raster/vector/pointer tools.
    assert!(router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "layer_id": layer_id,
                "radius": 1e9,
                "color": [0.0, 0.0, 0.0, 1.0],
                "keypoints": [[10.0, 10.0], [50.0, 50.0]]
            }),
        )
        .is_err());
    assert!(router
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "layer_id": vec_id,
                "radius": 4.0,
                "color": [0.0, 0.0, 0.0, 1.0],
                "keypoints": [[1e30, 10.0], [50.0, 50.0]]
            }),
        )
        .is_err());
    assert!(router
        .dispatch(
            "pointer_move",
            serde_json::json!({
                "keypoints": [[1e30, 10.0], [50.0, 50.0]]
            }),
        )
        .is_err());

    // Valid-coord stroke whose total path length / small step exceeds dab work budget (> 250k dabs).
    let long_bounce: Vec<serde_json::Value> = (0..20)
        .map(|i| {
            let x = if i % 2 == 0 { 0.0 } else { 200_000.0 };
            serde_json::json!({ "x": x, "y": 100.0, "pressure": 1.0 })
        })
        .collect();
    assert!(router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "layer_id": layer_id,
                "radius": 0.5,
                "brush_preset": "pen",
                "color": [0.0, 0.0, 0.0, 1.0],
                "points": long_bounce
            }),
        )
        .is_err());
}

#[test]
fn prefer_target_replay_handles_deleted_layer_updated_target_metadata_and_turned_long_stroke() {
    let mut router = McpToolRouter::new(DocumentStore::new(9000, 512, ColorProfile::default()));
    let shared_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "Shared" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let del_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "ToDelete" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();

    router
        .dispatch(
            "proposal_begin",
            serde_json::json!({ "proposal_id": "p-meta-del", "title": "Meta+Del+LongTurn" }),
        )
        .unwrap();

    // Target deletes `ToDelete` and changes `Shared` opacity to 0.35 + Multiply.
    router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "delete", "node_id": del_id }),
        )
        .unwrap();
    router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "main",
                "action": "set_props",
                "node_id": shared_id,
                "patch": { "blend_mode": "Multiply", "opacity": 0.35 }
            }),
        )
        .unwrap();

    // Proposal draws on deleted layer (must NOT recreate it in replay) and draws a sharp 90deg long stroke on `Shared`.
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "proposal/p-meta-del",
                "layer_id": del_id,
                "brush_preset": "pen",
                "radius": 6.0,
                "color": [1.0, 0.0, 0.0, 1.0],
                "keypoints": [[40.0, 40.0], [100.0, 40.0]]
            }),
        )
        .unwrap();
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "proposal/p-meta-del",
                "layer_id": shared_id,
                "brush_preset": "pen",
                "radius": 8.0,
                "color": [0.0, 0.2, 0.9, 1.0],
                "points": [
                    { "x": 40.0, "y": 40.0, "pressure": 1.0 },
                    { "x": 8600.0, "y": 40.0, "pressure": 1.0 },
                    { "x": 8600.0, "y": 420.0, "pressure": 1.0 }
                ]
            }),
        )
        .unwrap();

    router
        .dispatch(
            "proposal_commit",
            serde_json::json!({ "proposal_id": "p-meta-del", "strategy": "PreferTarget" }),
        )
        .unwrap();

    // Deleted layer must never appear in non-hover trajectory strokes.
    assert!(
        !router
            .trajectory()
            .strokes()
            .iter()
            .any(|s| !s.hover && s.layer_id == del_id),
        "deleted layer stroke leaked into committed trajectory"
    );

    let shared_stroke = router
        .trajectory()
        .strokes()
        .iter()
        .find(|s| !s.hover && s.layer_id == shared_id)
        .expect("missing shared stroke");
    // Merged target's updated metadata must replace stale proposal metadata.
    let meta = shared_stroke.layer_meta.as_ref().unwrap();
    assert_eq!(meta.blend_mode, saier_scene::BlendMode::Multiply);
    assert!((i32::from(meta.opacity_u8) - 89).abs() <= 2, "{meta:?}");
    // Subdivided continuation deltas must decode back to the EXACT 3 original turn points.
    assert!(shared_stroke.deltas.len() > 2);
    let decoded = shared_stroke.to_points();
    assert_eq!(
        decoded.len(),
        3,
        "unexpected extra Catmull-Rom control points"
    );
    assert!((decoded[1].x - 8600.0).abs() < 0.5 && (decoded[1].y - 40.0).abs() < 0.5);
    assert!((decoded[2].x - 8600.0).abs() < 0.5 && (decoded[2].y - 420.0).abs() < 0.5);

    // Replay at t=1.0 must match live canvas around the 90deg corner without recreating deleted red ink at (40,40).
    let snap = router.store().snapshot("main").unwrap();
    let live_turn = saier_scene::composite_roi(
        &snap,
        router.store().pool(),
        saier_scene::RectU32::new(8590, 30, 20, 40),
    );
    let replay = router.trajectory().render_replay_rgba_with_options(
        9000,
        512,
        1.0,
        saier_timelapse::TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: true,
        },
    );
    let r_idx = (40usize * 9000 + 8600usize) * 4;
    let l_idx = (10usize * 20usize + 10usize) * 4;
    let a = f32::from(live_turn[l_idx + 3]) / 255.0;
    let over_white = |c: u8| {
        saier_scene::linear_to_srgb_u8(
            (saier_scene::srgb_u8_to_linear(c) * a + (1.0 - a)).clamp(0.0, 1.0),
        )
    };
    let live_px = [
        over_white(live_turn[l_idx]),
        over_white(live_turn[l_idx + 1]),
        over_white(live_turn[l_idx + 2]),
    ];
    assert!(
        live_px[0].abs_diff(replay[r_idx]) <= 8
            && live_px[1].abs_diff(replay[r_idx + 1]) <= 8
            && live_px[2].abs_diff(replay[r_idx + 2]) <= 8,
        "corner mismatch: live={live_px:?}, replay={:?}",
        &replay[r_idx..r_idx + 3]
    );
}

#[test]
fn raster_fill_shape_feathered_edges_match_replay() {
    let mut router = McpToolRouter::new(DocumentStore::new(256, 256, ColorProfile::default()));
    let layer_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "Fill" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();

    router
        .dispatch(
            "raster_fill_shape",
            serde_json::json!({
                "layer_id": layer_id,
                "smooth": false,
                "keypoints": [[60.0, 60.0], [180.0, 60.0], [180.0, 180.0], [60.0, 180.0]],
                "color": [0.1, 0.35, 0.85, 1.0],
                "feather_px": 6.0
            }),
        )
        .unwrap();

    let snap = router.store().snapshot("main").unwrap();
    let live = saier_scene::composite_roi(
        &snap,
        router.store().pool(),
        saier_scene::RectU32::new(0, 0, 256, 256),
    );
    let replay = router.trajectory().render_replay_rgba_with_options(
        256,
        256,
        1.0,
        saier_timelapse::TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: true,
        },
    );

    // Check interior, soft feathered fringe (y=58, just outside nominal edge y=60), and far outside.
    let mut saw_partial_edge = false;
    for y in [56usize, 58, 60, 120] {
        let idx = (y * 256 + 120) * 4;
        let a = f32::from(live[idx + 3]) / 255.0;
        if live[idx + 3] > 20 && live[idx + 3] < 235 {
            saw_partial_edge = true;
        }
        let live_srgb = [
            ((f32::from(live[idx]) * a + 255.0 * (1.0 - a)).round()) as u8,
            ((f32::from(live[idx + 1]) * a + 255.0 * (1.0 - a)).round()) as u8,
            ((f32::from(live[idx + 2]) * a + 255.0 * (1.0 - a)).round()) as u8,
        ];
        assert!(
            live_srgb[0].abs_diff(replay[idx]) <= 4
                && live_srgb[1].abs_diff(replay[idx + 1]) <= 4
                && live_srgb[2].abs_diff(replay[idx + 2]) <= 4,
            "feathered fill mismatch at y={y}: live={live_srgb:?}, replay={:?}",
            &replay[idx..idx + 3]
        );
    }
    assert!(
        saw_partial_edge,
        "expected partial alpha pixel in feather fringe"
    );
}

#[test]
fn vector_erase_intersection_preserves_untouched_stroke_opacity() {
    let mut router = McpToolRouter::new(DocumentStore::new(256, 256, ColorProfile::default()));
    let vec_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "vector", "name": "Vec" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();

    // Stroke 1: soft translucent blue with explicit low per-dab opacity.
    router
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "layer_id": vec_id,
                "brush_preset": "pen",
                "radius": 6.0,
                "opacity": 0.08,
                "color": [0.0, 0.2, 1.0, 1.0],
                "keypoints": [[20.0, 40.0], [220.0, 40.0]]
            }),
        )
        .unwrap();
    // Stroke 2: separate opaque stroke to erase.
    router
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "layer_id": vec_id,
                "brush_preset": "pen",
                "radius": 6.0,
                "color": [0.0, 0.0, 0.0, 1.0],
                "keypoints": [[20.0, 160.0], [220.0, 160.0]]
            }),
        )
        .unwrap();

    let alpha_before = router
        .dispatch(
            "scene_query_point",
            serde_json::json!({ "x": 120, "y": 40 }),
        )
        .unwrap()[0]["rgba_srgb"][3]
        .as_u64()
        .unwrap();
    assert!(
        alpha_before > 10 && alpha_before < 230,
        "alpha_before={alpha_before}"
    );

    // Erase only Stroke 2; re-rasterization must preserve Stroke 1's opacity.
    router
        .dispatch(
            "vector_erase_intersection",
            serde_json::json!({
                "layer_id": vec_id,
                "center": [120.0, 160.0],
                "radius": 10.0,
                "mode": "whole_stroke"
            }),
        )
        .unwrap();

    let alpha_after = router
        .dispatch(
            "scene_query_point",
            serde_json::json!({ "x": 120, "y": 40 }),
        )
        .unwrap()[0]["rgba_srgb"][3]
        .as_u64()
        .unwrap();
    assert!(
        (alpha_before as i64 - alpha_after as i64).abs() <= 2,
        "untouched stroke opacity changed after vector_erase_intersection: before={alpha_before}, after={alpha_after}"
    );
}

#[test]
fn batch_execute_rollback_and_history_undo_resync_trajectory_layer_meta() {
    let mut router = McpToolRouter::new(DocumentStore::new(128, 128, ColorProfile::default()));
    let layer_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "Paint" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();

    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "layer_id": layer_id,
                "brush_preset": "pen",
                "radius": 4.0,
                "color": [0.0, 0.0, 0.0, 1.0],
                "keypoints": [[20.0, 20.0], [60.0, 20.0]]
            }),
        )
        .unwrap();
    assert_eq!(
        router.trajectory().strokes()[0]
            .layer_meta
            .as_ref()
            .unwrap()
            .opacity_u8,
        255
    );

    // Batch mutates existing stroke's layer_meta via SetProps, then fails on invalid op -> must roll back!
    let batch_err = router.dispatch(
        "batch_execute",
        serde_json::json!({
            "branch": "main",
            "operations": [
                {
                    "tool": "layer_mutate",
                    "arguments": {
                        "action": "set_props",
                        "node_id": layer_id,
                        "patch": { "opacity": 0.2 }
                    }
                },
                {
                    "tool": "raster_draw_strokes",
                    "arguments": {
                        "layer_id": layer_id,
                        "brush_preset": "pen",
                        "radius": 4.0,
                        "color": [0.0, 0.0, 0.0, 1.0],
                        "keypoints": [[10.0, 10.0], [30.0, 30.0]],
                        "subdivisions_per_segment": 999999
                    }
                }
            ]
        }),
    );
    assert!(batch_err.is_err());
    assert_eq!(
        router.trajectory().strokes()[0]
            .layer_meta
            .as_ref()
            .unwrap()
            .opacity_u8,
        255,
        "failed batch left mutated layer_meta on pre-existing trajectory stroke"
    );

    // Valid SetProps followed by history_undo / history_redo must resync layer_meta cleanly.
    router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "main",
                "action": "set_props",
                "node_id": layer_id,
                "patch": { "opacity": 0.25 }
            }),
        )
        .unwrap();
    assert!(
        (i32::from(
            router.trajectory().strokes()[0]
                .layer_meta
                .as_ref()
                .unwrap()
                .opacity_u8
        ) - 64)
            .abs()
            <= 1
    );

    router
        .dispatch("history_undo", serde_json::json!({ "steps": 1 }))
        .unwrap();
    assert_eq!(
        router.trajectory().strokes()[0]
            .layer_meta
            .as_ref()
            .unwrap()
            .opacity_u8,
        255,
        "history_undo did not resync trajectory layer_meta"
    );

    router
        .dispatch("history_redo", serde_json::json!({ "steps": 1 }))
        .unwrap();
    assert!(
        (i32::from(
            router.trajectory().strokes()[0]
                .layer_meta
                .as_ref()
                .unwrap()
                .opacity_u8
        ) - 64)
            .abs()
            <= 1,
        "history_redo did not resync trajectory layer_meta"
    );
}

#[test]
fn wide_off_canvas_and_oversized_tile_budget_strokes_are_bounded() {
    // 1. Wide off-canvas stroke (huge span, radius=1024) on both raster & vector layers
    //    must either reject cleanly or commit with zero off-canvas tile allocation.
    let mut router = McpToolRouter::new(DocumentStore::new(256, 256, ColorProfile::default()));
    let raster_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "R" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let vector_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "vector", "name": "V" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();

    for (tool, lid) in [
        ("raster_draw_strokes", raster_id),
        ("vector_draw_strokes", vector_id),
    ] {
        let res = router.dispatch(
            tool,
            serde_json::json!({
                "branch": "main",
                "layer_id": lid,
                "brush_preset": "pen",
                "radius": 1024.0,
                "color": [1.0, 0.0, 0.0, 1.0],
                "keypoints": [[-500_000.0, -500_000.0], [-400_000.0, -400_000.0]]
            }),
        );
        if let Ok(ok) = res {
            assert_eq!(
                ok["touched_tile_count"], 0,
                "{tool} off-canvas stroke must allocate 0 canvas tiles"
            );
        }
    }

    // 2. Massive on-canvas stroke covering >512 distinct tiles (8192x8192) must be rejected before allocating TileBuffers.
    let mut big_router =
        McpToolRouter::new(DocumentStore::new(8192, 8192, ColorProfile::default()));
    let big_layer = big_router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "Big" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let mut keypoints = Vec::new();
    for row in 0..8 {
        let y = 512.0 + (row as f32) * 1024.0;
        if row % 2 == 0 {
            keypoints.push([512.0, y]);
            keypoints.push([7680.0, y]);
        } else {
            keypoints.push([7680.0, y]);
            keypoints.push([512.0, y]);
        }
    }
    let err = big_router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": big_layer,
                "brush_preset": "airbrush",
                "radius": 600.0,
                "color": [0.0, 0.0, 0.0, 1.0],
                "subdivisions_per_segment": 2,
                "keypoints": keypoints
            }),
        )
        .expect_err("stroke touching >512 distinct tiles must be rejected");
    assert!(
        err.to_string().contains("budget") || err.to_string().contains("exceeds"),
        "unexpected error: {err}"
    );
}

#[test]
fn replay_matches_live_after_layer_hide_group_hide_delete_and_proposal_deletes() {
    use base64::engine::general_purpose::STANDARD as BASE64;
    use base64::Engine as _;

    let decode_px = |res: serde_json::Value, x: u32, y: u32| -> [u8; 4] {
        let b64 = res["png_base64"].as_str().unwrap();
        let bytes = BASE64.decode(b64).unwrap();
        let (rgba, w, _) = saier_mcp::decode_png_to_rgba(&bytes).unwrap();
        let idx = ((y * w + x) as usize) * 4;
        [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]]
    };

    let mut router = McpToolRouter::new(DocumentStore::new(128, 128, ColorProfile::default()));
    let grp_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "group", "name": "Group" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let layer_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "Red", "parent": grp_id }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();

    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "layer_id": layer_id,
                "brush_preset": "pen",
                "radius": 10.0,
                "color": [1.0, 0.0, 0.0, 1.0],
                "hardness": 1.0,
                "keypoints": [[24.0, 64.0], [104.0, 64.0]]
            }),
        )
        .unwrap();

    // 1. Hide layer directly -> live transparent, replay paper [255,255,255,255].
    router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "set_props", "node_id": layer_id, "patch": { "visible": false } }),
        )
        .unwrap();
    let live_hidden = router
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({ "include_png_base64": true }),
        )
        .unwrap();
    let replay_hidden = router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "paper_rgba": [255, 255, 255, 255],
                "show_cursor": false,
                "include_png_base64": true
            }),
        )
        .unwrap();
    assert_eq!(decode_px(live_hidden, 64, 64)[3], 0);
    assert_eq!(decode_px(replay_hidden, 64, 64), [255, 255, 255, 255]);

    // Undo hide -> red ink returns in both live and replay.
    router
        .dispatch("history_undo", serde_json::json!({ "steps": 1 }))
        .unwrap();
    let replay_unhidden = router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "paper_rgba": [255, 255, 255, 255],
                "show_cursor": false,
                "include_png_base64": true
            }),
        )
        .unwrap();
    let px = decode_px(replay_unhidden, 64, 64);
    assert!(px[0] > 230 && px[1] < 25 && px[2] < 25, "px={px:?}");

    // 2. Hide parent group -> child layer becomes hidden in replay too, undo restores.
    router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "set_props", "node_id": grp_id, "patch": { "visible": false } }),
        )
        .unwrap();
    let replay_grp_hidden = router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "paper_rgba": [255, 255, 255, 255],
                "show_cursor": false,
                "include_png_base64": true
            }),
        )
        .unwrap();
    assert_eq!(decode_px(replay_grp_hidden, 64, 64), [255, 255, 255, 255]);
    router
        .dispatch("history_undo", serde_json::json!({ "steps": 1 }))
        .unwrap();

    // 3. Direct delete -> replay clears deleted layer, undo restores it.
    router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "delete", "node_id": layer_id }),
        )
        .unwrap();
    let live_deleted = router
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({ "include_png_base64": true }),
        )
        .unwrap();
    let replay_deleted = router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "paper_rgba": [255, 255, 255, 255],
                "show_cursor": false,
                "include_png_base64": true
            }),
        )
        .unwrap();
    assert_eq!(decode_px(live_deleted, 64, 64)[3], 0);
    assert_eq!(decode_px(replay_deleted, 64, 64), [255, 255, 255, 255]);
    router
        .dispatch("history_undo", serde_json::json!({ "steps": 1 }))
        .unwrap();

    // 4. Proposal deletes main's layer -> PreferProposal commit clears ink from replay too.
    router
        .dispatch(
            "proposal_begin",
            serde_json::json!({ "proposal_id": "del_prop", "title": "Delete layer" }),
        )
        .unwrap();
    router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "proposal/del_prop", "action": "delete", "node_id": layer_id }),
        )
        .unwrap();
    router
        .dispatch(
            "proposal_commit",
            serde_json::json!({ "proposal_id": "del_prop", "strategy": "PreferProposal" }),
        )
        .unwrap();
    let live_prop_del = router
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({ "include_png_base64": true }),
        )
        .unwrap();
    let replay_prop_del = router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "paper_rgba": [255, 255, 255, 255],
                "show_cursor": false,
                "include_png_base64": true
            }),
        )
        .unwrap();
    assert_eq!(decode_px(live_prop_del, 64, 64)[3], 0);
    assert_eq!(decode_px(replay_prop_del, 64, 64), [255, 255, 255, 255]);

    // 5. Target deletes layer while proposal draws on it -> PreferTarget leaves zero ink in live and replay.
    router
        .dispatch("history_undo", serde_json::json!({ "steps": 1 }))
        .unwrap();
    router
        .dispatch(
            "proposal_begin",
            serde_json::json!({ "proposal_id": "pt_del", "title": "Draw on deleted" }),
        )
        .unwrap();
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "proposal/pt_del",
                "layer_id": layer_id,
                "brush_preset": "pen",
                "radius": 8.0,
                "color": [0.0, 0.0, 1.0, 1.0],
                "keypoints": [[20.0, 20.0], [100.0, 20.0]]
            }),
        )
        .unwrap();
    router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "delete", "node_id": layer_id }),
        )
        .unwrap();
    router
        .dispatch(
            "proposal_commit",
            serde_json::json!({ "proposal_id": "pt_del", "strategy": "PreferTarget" }),
        )
        .unwrap();
    let live_pt_del = router
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({ "include_png_base64": true }),
        )
        .unwrap();
    let replay_pt_del = router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "paper_rgba": [255, 255, 255, 255],
                "show_cursor": false,
                "include_png_base64": true
            }),
        )
        .unwrap();
    assert_eq!(decode_px(live_pt_del.clone(), 64, 64)[3], 0);
    assert_eq!(decode_px(live_pt_del, 60, 20)[3], 0);
    assert_eq!(
        decode_px(replay_pt_del.clone(), 64, 64),
        [255, 255, 255, 255]
    );
    assert_eq!(decode_px(replay_pt_del, 60, 20), [255, 255, 255, 255]);
}

#[test]
fn clipping_blank_or_deleted_bases_group_delete_vector_prefer_target_cyclic_reorder_and_erase_budget(
) {
    use base64::engine::general_purpose::STANDARD as BASE64;
    use base64::Engine as _;

    let decode_px = |res: serde_json::Value, x: u32, y: u32| -> [u8; 4] {
        let b64 = res["png_base64"].as_str().unwrap();
        let bytes = BASE64.decode(b64).unwrap();
        let (rgba, w, _) = saier_mcp::decode_png_to_rgba(&bytes).unwrap();
        let idx = ((y * w + x) as usize) * 4;
        [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]]
    };

    // 1. Blank hidden base + clipped blue stroke over red lower layer, then delete hidden base, then delete root base.
    let mut router = McpToolRouter::new(DocumentStore::new(128, 128, ColorProfile::default()));
    let root_base = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "RootBase" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "layer_id": root_base,
                "brush_preset": "pen",
                "radius": 20.0,
                "color": [1.0, 0.0, 0.0, 1.0],
                "hardness": 1.0,
                "keypoints": [[20.0, 64.0], [108.0, 64.0]]
            }),
        )
        .unwrap();
    let hidden_base = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "BlankHidden" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "set_props", "node_id": hidden_base, "patch": { "visible": false } }),
        )
        .unwrap();
    let clip = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "Clip", "clipping_mask": true }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "layer_id": clip,
                "brush_preset": "pen",
                "radius": 20.0,
                "color": [0.0, 0.0, 1.0, 1.0],
                "hardness": 1.0,
                "keypoints": [[20.0, 64.0], [108.0, 64.0]]
            }),
        )
        .unwrap();

    let live_hidden_base = router
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({ "include_png_base64": true }),
        )
        .unwrap();
    let replay_hidden_base = router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "paper_rgba": [255, 255, 255, 255],
                "show_cursor": false,
                "include_png_base64": true
            }),
        )
        .unwrap();
    let lpx = decode_px(live_hidden_base, 64, 64);
    let rpx = decode_px(replay_hidden_base, 64, 64);
    assert!(
        lpx[0] > 230 && lpx[2] < 25,
        "expected live red, got {lpx:?}"
    );
    assert!(
        rpx[0] > 230 && rpx[2] < 25,
        "expected replay red, got {rpx:?}"
    );

    // Delete both bases -> remaining clipped layer renders unclipped blue in both live and replay!
    router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "delete", "node_id": hidden_base }),
        )
        .unwrap();
    router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "delete", "node_id": root_base }),
        )
        .unwrap();
    let live_unclipped = router
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({ "include_png_base64": true }),
        )
        .unwrap();
    let replay_unclipped = router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "paper_rgba": [255, 255, 255, 255],
                "show_cursor": false,
                "include_png_base64": true
            }),
        )
        .unwrap();
    let lpx2 = decode_px(live_unclipped, 64, 64);
    let rpx2 = decode_px(replay_unclipped, 64, 64);
    assert!(
        lpx2[2] > 230 && lpx2[0] < 25,
        "expected live blue, got {lpx2:?}"
    );
    assert!(
        rpx2[2] > 230 && rpx2[0] < 25,
        "expected replay blue, got {rpx2:?}"
    );

    // 2. Populated group delete in PreferProposal + cyclic reorder rejection.
    let grp = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "group", "name": "Grp" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let sub_grp = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "group", "name": "Sub", "parent": grp }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let g_child = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "Child", "parent": sub_grp }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    assert!(
        router
            .dispatch(
                "layer_mutate",
                serde_json::json!({ "branch": "main", "action": "reorder", "node_id": grp, "new_parent": sub_grp, "new_index": 0 }),
            )
            .is_err(),
        "cyclic group reorder under descendant must be rejected"
    );
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "layer_id": g_child,
                "brush_preset": "pen",
                "radius": 10.0,
                "color": [0.0, 1.0, 0.0, 1.0],
                "keypoints": [[10.0, 10.0], [40.0, 10.0]]
            }),
        )
        .unwrap();
    router
        .dispatch(
            "proposal_begin",
            serde_json::json!({ "proposal_id": "del_grp", "title": "Delete group" }),
        )
        .unwrap();
    router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "proposal/del_grp", "action": "delete", "node_id": grp }),
        )
        .unwrap();
    router
        .dispatch(
            "proposal_commit",
            serde_json::json!({ "proposal_id": "del_grp", "strategy": "PreferProposal" }),
        )
        .unwrap();
    let live_after_grp_del = router
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({ "include_png_base64": true }),
        )
        .unwrap();
    let replay_after_grp_del = router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "paper_rgba": [255, 255, 255, 255],
                "show_cursor": false,
                "include_png_base64": true
            }),
        )
        .unwrap();
    assert_eq!(decode_px(live_after_grp_del, 25, 10)[3], 0);
    assert_eq!(
        decode_px(replay_after_grp_del, 25, 10),
        [255, 255, 255, 255]
    );

    // 3. PreferTarget vector merge + later unrelated vector_erase_intersection must never resurrect rejected blue ink.
    let mut vec_router = McpToolRouter::new(DocumentStore::new(256, 256, ColorProfile::default()));
    let vec_id = vec_router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "vector", "name": "Vec" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    vec_router
        .dispatch(
            "proposal_begin",
            serde_json::json!({ "proposal_id": "vec_pt", "title": "Vector conflict" }),
        )
        .unwrap();
    vec_router
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": vec_id,
                "brush_preset": "pen",
                "radius": 12.0,
                "color": [1.0, 0.0, 0.0, 1.0],
                "keypoints": [[40.0, 64.0], [100.0, 64.0]]
            }),
        )
        .unwrap();
    vec_router
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "branch": "proposal/vec_pt",
                "layer_id": vec_id,
                "brush_preset": "pen",
                "radius": 12.0,
                "color": [0.0, 0.0, 1.0, 1.0],
                "keypoints": [[40.0, 64.0], [100.0, 64.0]]
            }),
        )
        .unwrap();
    vec_router
        .dispatch(
            "proposal_commit",
            serde_json::json!({ "proposal_id": "vec_pt", "strategy": "PreferTarget" }),
        )
        .unwrap();
    // Unrelated erase far away at (220, 220): must keep (70, 64) red in both live and replay!
    vec_router
        .dispatch(
            "vector_erase_intersection",
            serde_json::json!({
                "branch": "main",
                "layer_id": vec_id,
                "center": [220.0, 220.0],
                "radius": 8.0,
                "mode": "whole_stroke"
            }),
        )
        .unwrap();
    let vec_live = vec_router
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({ "include_png_base64": true }),
        )
        .unwrap();
    let vec_replay = vec_router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "paper_rgba": [255, 255, 255, 255],
                "show_cursor": false,
                "include_png_base64": true
            }),
        )
        .unwrap();
    let vlpx = decode_px(vec_live, 70, 64);
    let vrpx = decode_px(vec_replay, 70, 64);
    assert!(
        vlpx[0] > 230 && vlpx[2] < 25,
        "resurrected blue in live? {vlpx:?}"
    );
    assert!(
        vrpx[0] > 230 && vrpx[2] < 25,
        "expected red in replay, got {vrpx:?}"
    );

    // 4. vector_erase_intersection aggregate tile budget (>512 surviving tiles) must reject cleanly when an erase hits.
    let mut big_vec = McpToolRouter::new(DocumentStore::new(8192, 8192, ColorProfile::default()));
    let big_vid = big_vec
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "vector", "name": "BigVec" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    // Each stroke covers ~128 tiles; 6 horizontal bands across 8192px covers >512 distinct tiles total.
    for row in 0..6 {
        let y = 512.0 + (row as f32) * 1024.0;
        big_vec
            .dispatch(
                "vector_draw_strokes",
                serde_json::json!({
                    "branch": "main",
                    "layer_id": big_vid,
                    "brush_preset": "pen",
                    "radius": 512.0,
                    "color": [0.0, 0.0, 0.0, 1.0],
                    "subdivisions_per_segment": 2,
                    "keypoints": [[256.0, y], [7900.0, y]]
                }),
            )
            .unwrap();
    }
    big_vec
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": big_vid,
                "brush_preset": "pen",
                "radius": 4.0,
                "color": [0.0, 0.0, 0.0, 1.0],
                "keypoints": [[100.0, 7500.0], [150.0, 7500.0]]
            }),
        )
        .unwrap();
    let erase_err = big_vec
        .dispatch(
            "vector_erase_intersection",
            serde_json::json!({
                "branch": "main",
                "layer_id": big_vid,
                "center": [125.0, 7500.0],
                "radius": 10.0,
                "mode": "whole_stroke"
            }),
        )
        .expect_err(
            "aggregate vector_erase_intersection exceeding MAX_MCP_SCRATCH_TILES must fail",
        );
    assert!(erase_err.to_string().contains("budget"));
}

#[test]
fn crayon_charcoal_sharp_corners_and_brush_overrides_match_replay() {
    let mut router = McpToolRouter::new(DocumentStore::new(256, 256, ColorProfile::default()));

    let paint_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "main",
                "action": "create",
                "kind": "raster",
                "name": "Paint"
            }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let vec_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "main",
                "action": "create",
                "kind": "vector",
                "name": "Ink"
            }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();

    // 1. raster_fill_shape with smooth=true + sharp_corners=[1]:
    //    Vertex 1 at [100, 30] must remain a crisp apex (no Catmull-Rom vertical overshoot at (100, 26)).
    router
        .dispatch(
            "raster_fill_shape",
            serde_json::json!({
                "branch": "main",
                "layer_id": paint_id,
                "smooth": true,
                "sharp_corners": [1],
                "keypoints": [[20.0, 150.0], [100.0, 30.0], [180.0, 150.0], [100.0, 120.0]],
                "color": [0.85, 0.25, 0.25, 1.0]
            }),
        )
        .unwrap();

    // 2. vector_draw_strokes with crayon preset + smooth=false + closed=true (crisp star/diamond corners).
    router
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": vec_id,
                "brush_preset": "crayon",
                "radius": 3.5,
                "smooth": false,
                "closed": true,
                "color": [0.1, 0.1, 0.1, 1.0],
                "keypoints": [[210.0, 40.0], [228.0, 80.0], [210.0, 120.0], [192.0, 80.0]]
            }),
        )
        .unwrap();

    // 3. raster_draw_strokes with flat rotated marker override (roundness=0.25, rotation=0.0).
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": paint_id,
                "brush_preset": "marker",
                "radius": 16.0,
                "roundness": 0.25,
                "rotation": 0.0,
                "color": [0.0, 0.45, 0.9, 1.0],
                "keypoints": [[30.0, 200.0], [110.0, 200.0]]
            }),
        )
        .unwrap();

    // 4. raster_draw_strokes with charcoal + charcoal_grain + size_jitter override.
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": paint_id,
                "brush_preset": "charcoal",
                "radius": 7.0,
                "texture_kind": "charcoal_grain",
                "texture_strength": 0.85,
                "texture_scale": 1.2,
                "size_jitter": 0.25,
                "color": [0.15, 0.12, 0.18, 1.0],
                "keypoints": [[140.0, 200.0], [230.0, 200.0]]
            }),
        )
        .unwrap();

    // Invalid texture_kind must return a validation error cleanly.
    let bad_tex = router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": paint_id,
                "brush_preset": "pen",
                "texture_kind": "not_a_real_grain",
                "keypoints": [[10.0, 10.0], [30.0, 10.0]]
            }),
        )
        .expect_err("unknown texture_kind should fail validation");
    assert!(bad_tex.to_string().contains("texture_kind"));

    let live_val = router
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({ "include_png_base64": true }),
        )
        .unwrap();
    let replay_val = router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "paper_rgba": [255, 255, 255, 255],
                "show_cursor": false,
                "include_png_base64": true
            }),
        )
        .unwrap();

    let (live_rgba, lw, lh) = decode_png_to_rgba(
        &BASE64
            .decode(live_val["png_base64"].as_str().unwrap())
            .unwrap(),
    )
    .unwrap();
    let (replay_rgba, rw, rh) = decode_png_to_rgba(
        &BASE64
            .decode(replay_val["png_base64"].as_str().unwrap())
            .unwrap(),
    )
    .unwrap();
    assert_eq!((lw, lh), (256, 256));
    assert_eq!((rw, rh), (256, 256));

    let px_live_over_white = |x: usize, y: usize| -> [u8; 3] {
        let i = (y * 256 + x) * 4;
        let a = f32::from(live_rgba[i + 3]) / 255.0;
        [0, 1, 2].map(|c| {
            let fg = f32::from(live_rgba[i + c]);
            (fg * a + 255.0 * (1.0 - a)).round().clamp(0.0, 255.0) as u8
        })
    };
    let px_replay = |x: usize, y: usize| -> [u8; 3] {
        let i = (y * 256 + x) * 4;
        [replay_rgba[i], replay_rgba[i + 1], replay_rgba[i + 2]]
    };

    // Sharp apex check: above [100, 30] is clean white; inside [100, 38] is red.
    assert_eq!(px_live_over_white(100, 26), [255, 255, 255]);
    assert_eq!(px_replay(100, 26), [255, 255, 255]);
    assert!(px_live_over_white(100, 38)[0] > 180 && px_live_over_white(100, 38)[1] < 90);
    assert!(px_replay(100, 38)[0] > 180 && px_replay(100, 38)[1] < 90);

    // Crisp crayon diamond: top corner region has dark crayon tooth in both live & replay, interior empty.
    let live_corner_min = (36..=44)
        .flat_map(|y| (206..=214).map(move |x| (x, y)))
        .map(|(x, y)| px_live_over_white(x, y)[0])
        .min()
        .unwrap();
    let replay_corner_min = (36..=44)
        .flat_map(|y| (206..=214).map(move |x| (x, y)))
        .map(|(x, y)| px_replay(x, y)[0])
        .min()
        .unwrap();
    assert!(
        live_corner_min < 140 && replay_corner_min < 140,
        "expected crayon corner ink near (210, 40): live_min={live_corner_min}, replay_min={replay_corner_min}"
    );
    assert_eq!(px_live_over_white(210, 80), [255, 255, 255]);
    assert_eq!(px_replay(210, 80), [255, 255, 255]);

    // Flat rotated marker (radius=16, roundness=0.25 => y-extent ~4px): (70, 200) blue, (70, 210) empty.
    assert!(px_live_over_white(70, 200)[2] > 170 && px_live_over_white(70, 200)[0] < 80);
    assert!(px_replay(70, 200)[2] > 170 && px_replay(70, 200)[0] < 80);
    assert_eq!(px_live_over_white(70, 210), [255, 255, 255]);
    assert_eq!(px_replay(70, 210), [255, 255, 255]);

    // Charcoal rough texture parity along [140..230, 200].
    let mut diff_sum: u64 = 0;
    for y in 188..=212 {
        for x in 135..=235 {
            let l = px_live_over_white(x, y);
            let r = px_replay(x, y);
            for c in 0..3 {
                diff_sum += u64::from(l[c].abs_diff(r[c]));
            }
        }
    }
    let avg_channel_diff = (diff_sum as f64) / f64::from(25 * 101 * 3);
    assert!(
        avg_channel_diff < 8.0,
        "charcoal live vs replay parity drifted: avg_channel_diff={avg_channel_diff:.2}"
    );
}

#[test]
fn reparented_child_group_clip_base_mixed_vector_prefer_target_and_alpha_lock_erase() {
    use base64::engine::general_purpose::STANDARD as BASE64;
    use base64::Engine as _;

    let decode_px = |res: &serde_json::Value, x: u32, y: u32| -> [u8; 4] {
        let b64 = res["png_base64"].as_str().unwrap();
        let bytes = BASE64.decode(b64).unwrap();
        let (rgba, w, _) = saier_mcp::decode_png_to_rgba(&bytes).unwrap();
        let idx = ((y * w + x) as usize) * 4;
        [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]]
    };

    // 1. Move child out of group + delete group in proposal -> PreferProposal keeps child ink in live & replay.
    let mut rescue_router =
        McpToolRouter::new(DocumentStore::new(128, 128, ColorProfile::default()));
    let grp = rescue_router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "group", "name": "OldGrp" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let kept_child = rescue_router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "Kept", "parent": grp }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    rescue_router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "layer_id": kept_child,
                "brush_preset": "pen",
                "radius": 10.0,
                "color": [1.0, 0.0, 0.0, 1.0],
                "hardness": 1.0,
                "keypoints": [[20.0, 64.0], [100.0, 64.0]]
            }),
        )
        .unwrap();
    rescue_router
        .dispatch(
            "proposal_begin",
            serde_json::json!({ "proposal_id": "rescue", "title": "Rescue child" }),
        )
        .unwrap();
    rescue_router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "proposal/rescue", "action": "reorder", "node_id": kept_child, "new_parent": 0, "new_index": 0 }),
        )
        .unwrap();
    rescue_router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "proposal/rescue", "action": "delete", "node_id": grp }),
        )
        .unwrap();
    rescue_router
        .dispatch(
            "proposal_commit",
            serde_json::json!({ "proposal_id": "rescue", "strategy": "PreferProposal" }),
        )
        .unwrap();
    let rescue_live = rescue_router
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({ "include_png_base64": true }),
        )
        .unwrap();
    let rescue_replay = rescue_router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "paper_rgba": [255, 255, 255, 255],
                "show_cursor": false,
                "include_png_base64": true
            }),
        )
        .unwrap();
    let rlpx = decode_px(&rescue_live, 60, 64);
    let rrpx = decode_px(&rescue_replay, 60, 64);
    assert!(
        rlpx[0] > 230 && rlpx[2] < 25,
        "lost child in live: {rlpx:?}"
    );
    assert!(
        rrpx[0] > 230 && rrpx[2] < 25,
        "lost child in replay: {rrpx:?}"
    );

    // 2. Populated Group base with clipped blue layer above -> live & replay both show blue over group child.
    let mut grp_clip = McpToolRouter::new(DocumentStore::new(128, 128, ColorProfile::default()));
    let base_grp = grp_clip
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "group", "name": "BaseGrp" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let child_painted = grp_clip
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "InGrp", "parent": base_grp }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    grp_clip
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "layer_id": child_painted,
                "brush_preset": "pen",
                "radius": 18.0,
                "color": [1.0, 0.0, 0.0, 1.0],
                "hardness": 1.0,
                "keypoints": [[30.0, 64.0], [98.0, 64.0]]
            }),
        )
        .unwrap();
    let clip_above_grp = grp_clip
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "ClipAbove", "clipping_mask": true }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    grp_clip
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "layer_id": clip_above_grp,
                "brush_preset": "pen",
                "radius": 24.0,
                "color": [0.0, 0.0, 1.0, 1.0],
                "hardness": 1.0,
                "keypoints": [[20.0, 64.0], [108.0, 64.0]]
            }),
        )
        .unwrap();
    let g_live = grp_clip
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({ "include_png_base64": true }),
        )
        .unwrap();
    let g_replay = grp_clip
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "paper_rgba": [255, 255, 255, 255],
                "show_cursor": false,
                "include_png_base64": true
            }),
        )
        .unwrap();
    // Inside group child (64,64) => blue; outside group silhouette (64,12) => untouched paper/transparent.
    assert!(decode_px(&g_live, 64, 64)[2] > 230);
    assert!(decode_px(&g_replay, 64, 64)[2] > 230);
    assert_eq!(decode_px(&g_live, 64, 12)[3], 0);
    assert_eq!(decode_px(&g_replay, 64, 12), [255, 255, 255, 255]);

    // 3. PreferTarget mixed-tile vector merge: rejected blue (tile 0+1) + accepted green (tile 1) -> green shows in BOTH live & replay.
    let mut mixed_vec = McpToolRouter::new(DocumentStore::new(512, 256, ColorProfile::default()));
    let vid = mixed_vec
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "vector", "name": "Vec" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    mixed_vec
        .dispatch(
            "proposal_begin",
            serde_json::json!({ "proposal_id": "mix", "title": "Mixed vector" }),
        )
        .unwrap();
    mixed_vec
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": vid,
                "brush_preset": "pen",
                "radius": 10.0,
                "color": [1.0, 0.0, 0.0, 1.0],
                "keypoints": [[80.0, 64.0], [160.0, 64.0]]
            }),
        )
        .unwrap();
    mixed_vec
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "branch": "proposal/mix",
                "layer_id": vid,
                "brush_preset": "pen",
                "radius": 10.0,
                "color": [0.0, 0.0, 1.0, 1.0],
                "keypoints": [[80.0, 64.0], [320.0, 64.0]]
            }),
        )
        .unwrap();
    mixed_vec
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "branch": "proposal/mix",
                "layer_id": vid,
                "brush_preset": "pen",
                "radius": 10.0,
                "color": [0.0, 1.0, 0.0, 1.0],
                "keypoints": [[340.0, 140.0], [420.0, 140.0]]
            }),
        )
        .unwrap();
    mixed_vec
        .dispatch(
            "proposal_commit",
            serde_json::json!({ "proposal_id": "mix", "strategy": "PreferTarget" }),
        )
        .unwrap();
    let ml = mixed_vec
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({ "include_png_base64": true }),
        )
        .unwrap();
    let mr = mixed_vec
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "paper_rgba": [255, 255, 255, 255],
                "show_cursor": false,
                "include_png_base64": true
            }),
        )
        .unwrap();
    assert!(decode_px(&ml, 120, 64)[0] > 230 && decode_px(&ml, 120, 64)[2] < 25);
    assert!(decode_px(&mr, 120, 64)[0] > 230 && decode_px(&mr, 120, 64)[2] < 25);
    assert!(decode_px(&ml, 380, 140)[1] > 230 && decode_px(&ml, 380, 140)[2] < 25);
    assert!(decode_px(&mr, 380, 140)[1] > 230 && decode_px(&mr, 380, 140)[2] < 25);

    // 4. Off-stroke vector_erase_intersection on alpha-locked vector layer preserves surviving strokes.
    mixed_vec
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "set_props", "node_id": vid, "patch": { "lock_alpha": true } }),
        )
        .unwrap();
    mixed_vec
        .dispatch(
            "vector_erase_intersection",
            serde_json::json!({
                "branch": "main",
                "layer_id": vid,
                "center": [10.0, 240.0],
                "radius": 5.0,
                "mode": "whole_stroke"
            }),
        )
        .unwrap();
    let after_alpha_lock_erase = mixed_vec
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({ "include_png_base64": true }),
        )
        .unwrap();
    assert!(decode_px(&after_alpha_lock_erase, 120, 64)[0] > 230);
    assert!(decode_px(&after_alpha_lock_erase, 380, 140)[1] > 230);
}

#[test]
fn review12_save_fingerprint_nested_group_clip_and_alpha_locked_vector_erase_regressions() {
    let tmp = std::env::temp_dir().join(format!(
        "saier-mcp-rev12-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp).unwrap();
    let proj_path = tmp.join("doc.saier");

    // 1. Explicit project_io(Save) back to loaded path fails closed after an external save.
    let mut r_a = McpToolRouter::new(DocumentStore::new(256, 256, ColorProfile::default()));
    r_a.dispatch(
        "project_io",
        serde_json::json!({ "action": "save", "path": proj_path.to_str().unwrap() }),
    )
    .unwrap();

    let mut r_b = McpToolRouter::new(DocumentStore::new(256, 256, ColorProfile::default()));
    r_b.dispatch(
        "project_io",
        serde_json::json!({ "action": "load", "path": proj_path.to_str().unwrap() }),
    )
    .unwrap();

    // External writer updates proj_path cleanly.
    r_b.dispatch(
        "layer_mutate",
        serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "ExternalNew" }),
    )
    .unwrap();
    r_b.dispatch(
        "project_io",
        serde_json::json!({ "action": "save", "path": proj_path.to_str().unwrap() }),
    )
    .unwrap();

    // Stale r_a explicit Save back to proj_path must reject rather than overwriting r_b's save.
    let stale_err = r_a
        .dispatch(
            "project_io",
            serde_json::json!({ "action": "save", "path": proj_path.to_str().unwrap() }),
        )
        .expect_err("explicit Save onto externally modified loaded project must fail closed");
    assert!(
        stale_err.to_string().contains("modified on disk")
            || stale_err.to_string().contains("mismatch")
            || stale_err.to_string().contains("fingerprint")
            || stale_err.to_string().contains("changed"),
        "unexpected error: {stale_err}"
    );

    // Explicit Save back to A even AFTER loading B (which detaches autosave binding to A) must STILL fail closed!
    let proj_b = tmp.join("doc_b.saier");
    let mut r_b_new = McpToolRouter::new(DocumentStore::new(256, 256, ColorProfile::default()));
    r_b_new
        .dispatch(
            "project_io",
            serde_json::json!({ "action": "save", "path": proj_b.to_str().unwrap() }),
        )
        .unwrap();
    r_a.bind_autosave_target(&proj_path, true).unwrap();
    r_a.dispatch(
        "project_io",
        serde_json::json!({ "action": "load", "path": proj_b.to_str().unwrap() }),
    )
    .unwrap();
    let detached_stale_err = r_a
        .dispatch(
            "project_io",
            serde_json::json!({ "action": "save", "path": proj_path.to_str().unwrap() }),
        )
        .expect_err(
            "explicit Save back to detached project A after loading B must still fail closed",
        );
    assert!(
        detached_stale_err.to_string().contains("modified on disk")
            || detached_stale_err.to_string().contains("mismatch")
            || detached_stale_err.to_string().contains("fingerprint")
            || detached_stale_err.to_string().contains("changed"),
        "unexpected error: {detached_stale_err}"
    );
    let _ = std::fs::remove_dir_all(&tmp);

    // 2. Group clip base (including clipped subgroup & dynamically added child) matches live canvas in replay.
    let mut grp_router = McpToolRouter::new(DocumentStore::new(256, 256, ColorProfile::default()));
    let grp_id = grp_router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "group", "name": "BaseGroup" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let in_base = grp_router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "GroupBase", "parent": grp_id }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let in_clipped = grp_router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "GroupClipped", "parent": grp_id }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let sub_grp = grp_router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "group", "name": "ClippedSubGroup", "parent": grp_id }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let sub_leaf = grp_router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "SubLeaf", "parent": sub_grp }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    assert_eq!(
        grp_router
            .store()
            .snapshot("main")
            .unwrap()
            .node(saier_scene::NodeId(in_base))
            .unwrap()
            .parent,
        Some(saier_scene::NodeId(grp_id))
    );
    grp_router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "set_props", "node_id": in_clipped, "patch": { "clipping_mask": true } }),
        )
        .unwrap();
    grp_router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "set_props", "node_id": sub_grp, "patch": { "clipping_mask": true } }),
        )
        .unwrap();
    let outer_clipped = grp_router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "OuterClip" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    grp_router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "set_props", "node_id": outer_clipped, "patch": { "clipping_mask": true } }),
        )
        .unwrap();

    // GroupBase painted only on left side (x=64, y=128); GroupClipped spans x=64..192 (clipped to base!);
    // OuterClip paints red across x=64..192 (clipped to group!). Right side x=180 must stay white in both live & replay!
    grp_router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "layer_id": in_base,
                "brush_preset": "pen",
                "radius": 16.0,
                "color": [0.1, 0.1, 0.1, 1.0],
                "keypoints": [[64.0, 128.0], [66.0, 128.0]]
            }),
        )
        .unwrap();
    grp_router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "layer_id": in_clipped,
                "brush_preset": "pen",
                "radius": 16.0,
                "color": [0.0, 0.0, 1.0, 1.0],
                "keypoints": [[64.0, 128.0], [180.0, 128.0]]
            }),
        )
        .unwrap();
    grp_router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "layer_id": sub_leaf,
                "brush_preset": "pen",
                "radius": 16.0,
                "color": [0.0, 0.0, 1.0, 1.0],
                "keypoints": [[64.0, 128.0], [180.0, 128.0]]
            }),
        )
        .unwrap();
    grp_router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "layer_id": outer_clipped,
                "brush_preset": "pen",
                "radius": 16.0,
                "color": [1.0, 0.0, 0.0, 1.0],
                "keypoints": [[64.0, 128.0], [180.0, 128.0]]
            }),
        )
        .unwrap();

    let live_grp = grp_router
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({ "include_png_base64": true }),
        )
        .unwrap();
    let replay_grp = grp_router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "paper_rgba": [255, 255, 255, 255],
                "show_cursor": false,
                "include_png_base64": true
            }),
        )
        .unwrap();
    let decode_px_256 = |val: &serde_json::Value, x: usize, y: usize| -> [u8; 4] {
        let b64 = val["png_base64"].as_str().unwrap();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .unwrap();
        let dec = png::Decoder::new(std::io::Cursor::new(bytes));
        let mut reader = dec.read_info().unwrap();
        let mut buf = vec![0u8; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        let off = (y * (info.width as usize) + x) * 4;
        [buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]
    };
    let live_right = decode_px_256(&live_grp, 180, 128);
    let replay_right = decode_px_256(&replay_grp, 180, 128);
    assert_eq!(live_right[3], 0, "live right side must stay transparent");
    assert!(
        replay_right[0] > 240 && replay_right[1] > 240 && replay_right[2] > 240,
        "replay right side must match white paper without blue/red leak, got {replay_right:?}"
    );
    let replay_left = decode_px_256(&replay_grp, 64, 128);
    assert!(
        replay_left[0] > 220 && replay_left[2] < 30,
        "replay left side should show outer red clip: {replay_left:?}"
    );

    // Adding a brand-new painted child to BaseGroup must immediately update OuterClip's group mask in replay without a set_props refresh!
    let extra_base_child = grp_router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "ExtraGroupLeaf", "parent": grp_id }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    grp_router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "layer_id": extra_base_child,
                "brush_preset": "pen",
                "radius": 16.0,
                "color": [0.0, 1.0, 0.0, 1.0],
                "keypoints": [[170.0, 128.0], [190.0, 128.0]]
            }),
        )
        .unwrap();
    let replay_after_add = grp_router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "paper_rgba": [255, 255, 255, 255],
                "show_cursor": false,
                "include_png_base64": true
            }),
        )
        .unwrap();
    let replay_right_after_add = decode_px_256(&replay_after_add, 180, 128);
    assert!(
        replay_right_after_add[0] > 220 && replay_right_after_add[1] < 30,
        "outer red clip must immediately extend over newly created group child in replay: {replay_right_after_add:?}"
    );

    // 3. Vector erase on alpha-locked layer: miss keeps suppressed pixels transparent AND erasing another stroke keeps suppression!
    let mut lock_vec = McpToolRouter::new(DocumentStore::new(256, 256, ColorProfile::default()));
    let vid = lock_vec
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "vector", "name": "LockedVec" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    // Base stroke at (64, 64)
    lock_vec
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "layer_id": vid,
                "brush_preset": "pen",
                "radius": 10.0,
                "color": [1.0, 0.0, 0.0, 1.0],
                "keypoints": [[54.0, 64.0], [74.0, 64.0]]
            }),
        )
        .unwrap();
    // Unrelated stroke at (200, 200) to erase later
    lock_vec
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "layer_id": vid,
                "brush_preset": "pen",
                "radius": 8.0,
                "color": [0.0, 0.0, 1.0, 1.0],
                "keypoints": [[190.0, 200.0], [210.0, 200.0]]
            }),
        )
        .unwrap();
    // Enable lock_alpha and draw green across x=64..150 (suppressed outside x=54..74!).
    lock_vec
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "set_props", "node_id": vid, "patch": { "lock_alpha": true } }),
        )
        .unwrap();
    lock_vec
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "layer_id": vid,
                "brush_preset": "pen",
                "radius": 10.0,
                "color": [0.0, 1.0, 0.0, 1.0],
                "keypoints": [[64.0, 64.0], [150.0, 64.0]]
            }),
        )
        .unwrap();

    // Off-stroke miss must leave (140, 64) transparent AND leave clean project state un-dirtied!
    let miss_tmp = std::env::temp_dir().join(format!(
        "saier-mcp-erase-miss-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&miss_tmp).unwrap();
    let miss_proj = miss_tmp.join("clean_vec.saier");
    lock_vec
        .dispatch(
            "project_io",
            serde_json::json!({ "action": "save", "path": miss_proj.to_str().unwrap() }),
        )
        .unwrap();
    lock_vec.bind_autosave_target(&miss_proj, true).unwrap();
    let miss_res = lock_vec
        .dispatch(
            "vector_erase_intersection",
            serde_json::json!({
                "branch": "main",
                "layer_id": vid,
                "center": [20.0, 20.0],
                "radius": 4.0,
                "mode": "whole_stroke"
            }),
        )
        .unwrap();
    assert_eq!(miss_res["touched_tile_count"].as_u64().unwrap(), 0);
    assert!(
        !lock_vec
            .autosave_project_if_changed(&miss_proj, true)
            .unwrap(),
        "no-op vector_erase_intersection miss must not dirty autosave binding"
    );
    let _ = std::fs::remove_dir_all(&miss_tmp);
    let after_miss = lock_vec
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({ "include_png_base64": true }),
        )
        .unwrap();
    assert_eq!(decode_px_256(&after_miss, 140, 64)[3], 0);

    // Hit unrelated blue stroke at (200, 200): triggers rebuild, and suppressed green at (140, 64) must remain transparent!
    lock_vec
        .dispatch(
            "vector_erase_intersection",
            serde_json::json!({
                "branch": "main",
                "layer_id": vid,
                "center": [200.0, 200.0],
                "radius": 10.0,
                "mode": "whole_stroke"
            }),
        )
        .unwrap();
    let after_hit = lock_vec
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({ "include_png_base64": true }),
        )
        .unwrap();
    assert_eq!(
        decode_px_256(&after_hit, 140, 64)[3],
        0,
        "alpha-locked green tail must stay transparent on rebuild"
    );
    assert!(
        decode_px_256(&after_hit, 64, 64)[1] > 220,
        "overlapping green over base stroke must survive"
    );

    // 4. Semi-transparent (50% alpha) group clip over overlapping opaque red + blue subgroup leaves must show ZERO red in both live & replay!
    let mut semi = McpToolRouter::new(DocumentStore::new(256, 256, ColorProfile::default()));
    let s_base = semi
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "HalfAlphaBase" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let s_sub = semi
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "group", "name": "ClippedOverlapSub", "clipping_mask": true }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let s_red = semi
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "OpaqueRedBottom", "parent": s_sub }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let s_blue = semi
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "OpaqueBlueTop", "parent": s_sub }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    semi.dispatch(
        "raster_fill_shape",
        serde_json::json!({
            "layer_id": s_base,
            "smooth": false,
            "color": [0.0, 0.0, 0.0, 0.5],
            "keypoints": [[40.0, 40.0], [200.0, 40.0], [200.0, 200.0], [40.0, 200.0]]
        }),
    )
    .unwrap();
    semi.dispatch(
        "raster_fill_shape",
        serde_json::json!({
            "layer_id": s_red,
            "smooth": false,
            "color": [1.0, 0.0, 0.0, 1.0],
            "keypoints": [[40.0, 40.0], [200.0, 40.0], [200.0, 200.0], [40.0, 200.0]]
        }),
    )
    .unwrap();
    semi.dispatch(
        "raster_fill_shape",
        serde_json::json!({
            "layer_id": s_blue,
            "smooth": false,
            "color": [0.0, 0.0, 1.0, 1.0],
            "keypoints": [[40.0, 40.0], [200.0, 40.0], [200.0, 200.0], [40.0, 200.0]]
        }),
    )
    .unwrap();
    let live_semi = semi
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({ "include_png_base64": true }),
        )
        .unwrap();
    let replay_semi = semi
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "paper_rgba": [255, 255, 255, 255],
                "show_cursor": false,
                "include_png_base64": true
            }),
        )
        .unwrap();
    let live_center = decode_px_256(&live_semi, 120, 120);
    let replay_center = decode_px_256(&replay_semi, 120, 120);
    assert_eq!(
        live_center[0], 0,
        "live canvas must show zero red: {live_center:?}"
    );
    // Pure blue subgroup over 50%-black base on white paper must keep zero red-vs-green leak (`R == G`, `B >> R`).
    assert!(
        replay_center[0].abs_diff(replay_center[1]) <= 2
            && replay_center[2] > replay_center[0] + 60,
        "replay must match live zero-red compositing through clipped subgroup: {replay_center:?}"
    );

    // 4b. Legacy loaded trajectory missing `ancestor_clip_groups` or `layer_meta` must rebuild isolation on load
    // (even with trajectory recording disabled & custom `record_branch` colliding with staged branch),
    // without inheriting current `lock_alpha=true` onto historical strokes lacking `layer_meta`!
    let s_green = semi
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "LockedAfterPaint" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    semi.dispatch(
        "raster_fill_shape",
        serde_json::json!({
            "layer_id": s_green,
            "smooth": false,
            "color": [0.0, 1.0, 0.0, 1.0],
            "keypoints": [[10.0, 10.0], [34.0, 10.0], [34.0, 34.0], [10.0, 34.0]]
        }),
    )
    .unwrap();
    semi.dispatch(
        "layer_mutate",
        serde_json::json!({ "branch": "main", "action": "set_props", "node_id": s_green, "patch": { "lock_alpha": true } }),
    )
    .unwrap();

    // Add a staged proposal trajectory whose branch collides with a custom `record_branch`.
    semi.dispatch(
        "proposal_begin",
        serde_json::json!({ "proposal_id": "custom-rec", "title": "StagedGroupClip" }),
    )
    .unwrap();
    let p_base = semi
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "proposal/custom-rec", "action": "create", "kind": "raster", "name": "StagedHalfBase" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let p_sub = semi
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "proposal/custom-rec", "action": "create", "kind": "group", "name": "StagedClipSub", "clipping_mask": true }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let p_red = semi
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "proposal/custom-rec", "action": "create", "kind": "raster", "name": "StagedRed", "parent": p_sub }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let p_blue = semi
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "proposal/custom-rec", "action": "create", "kind": "raster", "name": "StagedBlue", "parent": p_sub }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    semi.dispatch(
        "raster_fill_shape",
        serde_json::json!({
            "branch": "proposal/custom-rec",
            "layer_id": p_base,
            "smooth": false,
            "color": [0.0, 0.0, 0.0, 0.5],
            "keypoints": [[60.0, 60.0], [180.0, 60.0], [180.0, 180.0], [60.0, 180.0]]
        }),
    )
    .unwrap();
    semi.dispatch(
        "raster_fill_shape",
        serde_json::json!({
            "branch": "proposal/custom-rec",
            "layer_id": p_red,
            "smooth": false,
            "color": [1.0, 0.0, 0.0, 1.0],
            "keypoints": [[60.0, 60.0], [180.0, 60.0], [180.0, 180.0], [60.0, 180.0]]
        }),
    )
    .unwrap();
    semi.dispatch(
        "raster_fill_shape",
        serde_json::json!({
            "branch": "proposal/custom-rec",
            "layer_id": p_blue,
            "smooth": false,
            "color": [0.0, 0.0, 1.0, 1.0],
            "keypoints": [[60.0, 60.0], [180.0, 60.0], [180.0, 180.0], [60.0, 180.0]]
        }),
    )
    .unwrap();
    // Diverge inherited main layer `s_blue` on the proposal branch (`visible=false` only on proposal/custom-rec)
    // so main vs proposal snapshot mix-ups would be detected immediately.
    semi.dispatch(
        "layer_mutate",
        serde_json::json!({
            "branch": "proposal/custom-rec",
            "action": "set_props",
            "node_id": s_blue,
            "patch": { "visible": false }
        }),
    )
    .unwrap();

    let legacy_tmp = std::env::temp_dir().join(format!(
        "saier-mcp-legacy-traj-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&legacy_tmp).unwrap();
    let legacy_proj = legacy_tmp.join("legacy_sub.saier");
    let legacy_resaved = legacy_tmp.join("legacy_resaved.saier");
    semi.dispatch(
        "project_io",
        serde_json::json!({ "action": "save", "path": legacy_proj.to_str().unwrap() }),
    )
    .unwrap();
    {
        let mut db = saier_storage::SaierProjectDb::open(&legacy_proj).unwrap();
        let blob = db.load_trajectory_blob().unwrap().unwrap();
        let mut strokes = TrajectoryRecorder::decode_zstd(&blob).unwrap();
        for s in &mut strokes {
            if s.layer_id == s_green {
                s.layer_meta = None;
            } else if let Some(meta) = &mut s.layer_meta {
                meta.ancestor_clip_groups.clear();
            }
        }
        let mut rec = TrajectoryRecorder::new();
        rec.replace_strokes(strokes);
        db.save_trajectory_blob(&rec.encode_zstd().unwrap())
            .unwrap();

        let staged = db.load_staged_trajectories().unwrap();
        let mut updated_staged = Vec::with_capacity(staged.len());
        for (branch, sblob) in staged {
            let mut sstrokes = TrajectoryRecorder::decode_zstd(&sblob).unwrap();
            for s in &mut sstrokes {
                if let Some(meta) = &mut s.layer_meta {
                    meta.ancestor_clip_groups.clear();
                }
            }
            let mut srec = TrajectoryRecorder::new();
            srec.replace_strokes(sstrokes);
            updated_staged.push((branch, srec.encode_zstd().unwrap()));
        }
        db.replace_staged_trajectories(&updated_staged).unwrap();
    }

    let custom_cfg = TimelapseConfig {
        record_branch: "proposal/custom-rec".to_owned(),
        ..Default::default()
    };
    let mut reloaded_semi =
        McpToolRouter::new(DocumentStore::new(256, 256, ColorProfile::default()))
            .with_timelapse(Arc::new(TimelapseRecorder::start(custom_cfg)));
    reloaded_semi.set_trajectory_enabled(false);
    reloaded_semi
        .dispatch(
            "project_io",
            serde_json::json!({ "action": "load", "path": legacy_proj.to_str().unwrap() }),
        )
        .unwrap();
    // Re-enable recording and mutate both an inherited layer (`s_blue` hidden on proposal) and `p_red` (`opacity=0.5`, still covered by opaque `p_blue`):
    // syncing `proposal/custom-rec` must update only the staged recorder and NEVER corrupt `main`'s `self.trajectory`!
    reloaded_semi.set_trajectory_enabled(true);
    reloaded_semi
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "proposal/custom-rec",
                "action": "set_props",
                "node_id": p_red,
                "patch": { "opacity": 0.5 }
            }),
        )
        .unwrap();
    reloaded_semi
        .dispatch(
            "project_io",
            serde_json::json!({ "action": "save", "path": legacy_resaved.to_str().unwrap() }),
        )
        .unwrap();

    let (rebuilt_main, rebuilt_staged) = {
        let db = saier_storage::SaierProjectDb::open_readonly(&legacy_resaved).unwrap();
        let main_strokes =
            TrajectoryRecorder::decode_zstd(&db.load_trajectory_blob().unwrap().unwrap()).unwrap();
        let staged = db.load_staged_trajectories().unwrap();
        let staged_strokes = staged
            .into_iter()
            .find(|(b, _)| b == "proposal/custom-rec")
            .map(|(_, b)| TrajectoryRecorder::decode_zstd(&b).unwrap())
            .expect("staged trajectory for proposal/custom-rec must survive load+save");
        (main_strokes, staged_strokes)
    };
    let main_s_blue: Vec<_> = rebuilt_main
        .iter()
        .filter(|s| !s.hover && s.layer_id == s_blue)
        .collect();
    assert!(
        !main_s_blue.is_empty(),
        "rebuilt main trajectory must contain strokes for s_blue"
    );
    assert!(
        main_s_blue.iter().all(|s| {
            let m = s.layer_meta.as_ref().unwrap();
            m.visible && !m.ancestor_clip_groups.is_empty()
        }),
        "main trajectory must rebuild from main snapshot (`s_blue` stays visible) even when custom record_branch hides it on proposal"
    );
    let staged_p_red: Vec<_> = rebuilt_staged
        .iter()
        .filter(|s| !s.hover && s.layer_id == p_red)
        .collect();
    assert!(
        !staged_p_red.is_empty(),
        "rebuilt staged trajectory must contain strokes for p_red"
    );
    assert!(
        staged_p_red.iter().all(|s| {
            let m = s.layer_meta.as_ref().unwrap();
            m.opacity_u8 == 128 && !m.ancestor_clip_groups.is_empty()
        }),
        "staged trajectory matching custom record_branch must receive synced proposal updates (`p_red` opacity=0.5) rather than updating main"
    );
    let staged_p_blue: Vec<_> = rebuilt_staged
        .iter()
        .filter(|s| !s.hover && s.layer_id == p_blue)
        .collect();
    assert!(
        !staged_p_blue.is_empty(),
        "rebuilt staged trajectory must contain strokes for p_blue"
    );
    assert!(
        staged_p_blue.iter().all(|s| {
            !s.layer_meta
                .as_ref()
                .unwrap()
                .ancestor_clip_groups
                .is_empty()
        }),
        "staged trajectory `p_blue` must rebuild ancestor_clip_groups cleanly"
    );

    let mut main_replay_rec = TrajectoryRecorder::new();
    main_replay_rec.replace_strokes(rebuilt_main);
    let main_replay_px = main_replay_rec.render_replay_rgba(256, 256, 1.0, [255, 255, 255, 255]);
    let main_center = [
        main_replay_px[(120 * 256 + 120) * 4],
        main_replay_px[(120 * 256 + 120) * 4 + 1],
        main_replay_px[(120 * 256 + 120) * 4 + 2],
        main_replay_px[(120 * 256 + 120) * 4 + 3],
    ];
    assert!(
        main_center[0].abs_diff(main_center[1]) <= 2 && main_center[2] > main_center[0] + 60,
        "reloaded main trajectory must isolate clipped subgroup even with recording disabled: {main_center:?}"
    );
    let green_px = [
        main_replay_px[(22 * 256 + 22) * 4],
        main_replay_px[(22 * 256 + 22) * 4 + 1],
        main_replay_px[(22 * 256 + 22) * 4 + 2],
        main_replay_px[(22 * 256 + 22) * 4 + 3],
    ];
    assert!(
        green_px[1] > 200 && green_px[0] < 20,
        "historical stroke lacking layer_meta must stay unlocked when lock_alpha=true was set later: {green_px:?}"
    );

    let mut staged_replay_rec = TrajectoryRecorder::new();
    staged_replay_rec.replace_strokes(rebuilt_staged);
    let staged_replay_px =
        staged_replay_rec.render_replay_rgba(256, 256, 1.0, [255, 255, 255, 255]);
    let staged_center = [
        staged_replay_px[(120 * 256 + 120) * 4],
        staged_replay_px[(120 * 256 + 120) * 4 + 1],
        staged_replay_px[(120 * 256 + 120) * 4 + 2],
        staged_replay_px[(120 * 256 + 120) * 4 + 3],
    ];
    assert!(
        staged_center[0].abs_diff(staged_center[1]) <= 2
            && staged_center[2] > staged_center[0] + 60,
        "reloaded staged trajectory must rebuild group clip isolation cleanly: {staged_center:?}"
    );
    let _ = std::fs::remove_dir_all(&legacy_tmp);

    let mut zero_sub = McpToolRouter::new(DocumentStore::new(256, 256, ColorProfile::default()));
    let z_parent = zero_sub
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "group", "name": "MaskParent" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let z_sub = zero_sub
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "main",
                "action": "create",
                "kind": "group",
                "name": "FirstChildClipZero",
                "parent": z_parent,
                "clipping_mask": true,
                "opacity": 0.0
            }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let z_red = zero_sub
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "RedChild", "parent": z_sub }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    zero_sub
        .dispatch(
            "raster_fill_shape",
            serde_json::json!({
                "layer_id": z_red,
                "smooth": false,
                "color": [1.0, 0.0, 0.0, 1.0],
                "keypoints": [[40.0, 40.0], [200.0, 40.0], [200.0, 200.0], [40.0, 200.0]]
            }),
        )
        .unwrap();
    let zero_live = zero_sub
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({ "include_png_base64": true }),
        )
        .unwrap();
    let zero_replay = zero_sub
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "paper_rgba": [255, 255, 255, 255],
                "show_cursor": false,
                "include_png_base64": true
            }),
        )
        .unwrap();
    assert_eq!(decode_px_256(&zero_live, 120, 120)[3], 0);
    let zr = decode_px_256(&zero_replay, 120, 120);
    assert_eq!(
        zr,
        [255, 255, 255, 255],
        "first-child clipped group with opacity=0 must remain hidden on white paper: {zr:?}"
    );

    // 5. Commit-based dirty tracking: batched miss stays clean, while segment erase with 0 touched tiles marks dirty.
    let seg_tmp = std::env::temp_dir().join(format!(
        "saier-mcp-seg-dirty-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&seg_tmp).unwrap();
    let seg_proj = seg_tmp.join("seg.saier");
    let mut seg_vec = McpToolRouter::new(DocumentStore::new(256, 256, ColorProfile::default()));
    let svid = seg_vec
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "vector", "name": "SegVec" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    // Cross two strokes in an empty region while lock_alpha=true so both exist in vector geometry with zero opaque pixels.
    seg_vec
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "set_props", "node_id": svid, "patch": { "lock_alpha": true } }),
        )
        .unwrap();
    seg_vec
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "layer_id": svid,
                "brush_preset": "pen",
                "radius": 4.0,
                "color": [0.0, 0.0, 1.0, 1.0],
                "keypoints": [[140.0, 10.0], [140.0, 70.0]]
            }),
        )
        .unwrap();
    seg_vec
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "layer_id": svid,
                "brush_preset": "pen",
                "radius": 4.0,
                "color": [1.0, 0.0, 0.0, 1.0],
                "keypoints": [[60.0, 40.0], [200.0, 40.0]]
            }),
        )
        .unwrap();
    seg_vec
        .dispatch(
            "project_io",
            serde_json::json!({ "action": "save", "path": seg_proj.to_str().unwrap() }),
        )
        .unwrap();
    seg_vec.bind_autosave_target(&seg_proj, true).unwrap();

    // Batched off-stroke miss must leave clean binding un-dirtied.
    seg_vec
        .dispatch(
            "batch_execute",
            serde_json::json!({
                "operations": [{
                    "tool": "vector_erase_intersection",
                    "arguments": {
                        "branch": "main",
                        "layer_id": svid,
                        "center": [20.0, 20.0],
                        "radius": 4.0,
                        "mode": "whole_stroke"
                    }
                }]
            }),
        )
        .unwrap();
    assert!(
        !seg_vec
            .autosave_project_if_changed(&seg_proj, true)
            .unwrap(),
        "batch_execute containing only an erase miss must keep clean project clean"
    );

    // Segment erase cutting the transparent right arm [140..200] at [180, 40] (r=10, w=8 -> threshold=12,
    // cutting [168..192] into [60..168] and [192..200]) produces 0 pixel tile changes yet commits a geometry split!
    let seg_res = seg_vec
        .dispatch(
            "vector_erase_intersection",
            serde_json::json!({
                "branch": "main",
                "layer_id": svid,
                "center": [180.0, 40.0],
                "radius": 10.0,
                "mode": "segment"
            }),
        )
        .unwrap();
    assert_eq!(seg_res["touched_tile_count"].as_u64().unwrap(), 0);
    assert_eq!(seg_res["before_stroke_count"].as_u64().unwrap(), 2);
    assert_eq!(seg_res["after_stroke_count"].as_u64().unwrap(), 3);
    assert!(
        seg_vec
            .autosave_project_if_changed(&seg_proj, true)
            .unwrap(),
        "committed segment erase must mark project dirty even when touched_tile_count == 0"
    );
    let _ = std::fs::remove_dir_all(&seg_tmp);
}

#[test]
fn watercolor_edge_only_vector_erase_and_end_hold_secs_parity() {
    let mut router = McpToolRouter::new(DocumentStore::new(256, 256, ColorProfile::default()));
    let vec_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "vector", "name": "Vec" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let wc_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "raster", "name": "Wash" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();

    // Vector stroke with texture_edge_only=1.0 and charcoal grain + dangling tail for vector_erase_intersection.
    router
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": vec_id,
                "brush_preset": "crayon",
                "radius": 12.0,
                "opacity": 1.0,
                "hardness": 0.9,
                "texture_kind": "charcoal_grain",
                "texture_strength": 0.9,
                "texture_edge_only": 1.0,
                "color": [0.1, 0.1, 0.1, 1.0],
                "keypoints": [[30.0, 64.0], [110.0, 64.0], [190.0, 64.0]]
            }),
        )
        .unwrap();

    // Erase the far-right segment so vector rerasterization runs through preset_for_vector_stroke().
    router
        .dispatch(
            "vector_erase_intersection",
            serde_json::json!({
                "branch": "main",
                "layer_id": vec_id,
                "center": [175.0, 64.0],
                "radius": 20.0,
                "mode": "segment"
            }),
        )
        .unwrap();

    // Watercolor raster wash stroke with wet_edge + dilution overrides.
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "branch": "main",
                "layer_id": wc_id,
                "brush_preset": "watercolor",
                "radius": 18.0,
                "wet_edge": 0.65,
                "dilution": 0.25,
                "color": [0.15, 0.55, 0.95, 1.0],
                "keypoints": [[40.0, 170.0], [190.0, 170.0]]
            }),
        )
        .unwrap();

    // Live vector spine at (70, 64) remains solid dark ink even after vector_erase_intersection rerasterization.
    let live_val = router
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({ "include_png_base64": true }),
        )
        .unwrap();
    let replay_val = router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_replay_frame",
                "progress": 1.0,
                "paper_rgba": [255, 255, 255, 255],
                "show_cursor": false,
                "include_png_base64": true
            }),
        )
        .unwrap();
    let (live_rgba, _, _) = decode_png_to_rgba(
        &BASE64
            .decode(live_val["png_base64"].as_str().unwrap())
            .unwrap(),
    )
    .unwrap();
    let (replay_rgba, _, _) = decode_png_to_rgba(
        &BASE64
            .decode(replay_val["png_base64"].as_str().unwrap())
            .unwrap(),
    )
    .unwrap();
    let core_i = (64 * 256 + 70) * 4;
    assert!(
        live_rgba[core_i + 3] == 255 && live_rgba[core_i] < 45,
        "expected solid core ink after vector_erase_intersection: {:?}",
        &live_rgba[core_i..core_i + 4]
    );
    assert!(
        replay_rgba[core_i] < 55,
        "expected solid replay ink at center: {:?}",
        &replay_rgba[core_i..core_i + 4]
    );

    let wash_i = (170 * 256 + 115) * 4;
    assert!(
        replay_rgba[wash_i + 2] > replay_rgba[wash_i] + 20,
        "expected watercolor blue tint in replay: {:?}",
        &replay_rgba[wash_i..wash_i + 4]
    );

    // Export trajectory_video with configurable end_hold_secs=1.5.
    let tmp = std::env::temp_dir().join(format!("saier-mcp-hold-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let short_rep = router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_video",
                "output_path": tmp.join("short.mp4"),
                "max_dim": 128,
                "target_seconds": 1,
                "end_hold_secs": 0.0,
                "fps": 15,
                "show_cursor": false
            }),
        )
        .unwrap();
    let long_rep = router
        .dispatch(
            "recording_export",
            serde_json::json!({
                "kind": "trajectory_video",
                "output_path": tmp.join("long.mp4"),
                "max_dim": 128,
                "target_seconds": 1,
                "end_hold_secs": 1.5,
                "fps": 15,
                "show_cursor": false
            }),
        )
        .unwrap();
    let sf = short_rep["frame_count"].as_u64().unwrap();
    let lf = long_rep["frame_count"].as_u64().unwrap();
    assert!(
        lf >= sf + 18,
        "expected end_hold_secs=1.5 to add ~22 frames at 15fps: short={sf}, long={lf}"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn vector_erase_after_undo_marks_router_dirty() {
    let tmp = std::env::temp_dir().join(format!(
        "saier-mcp-erase-undo-dirty-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp).unwrap();
    let proj_path = tmp.join("dirty.saier");

    let mut router = McpToolRouter::new(DocumentStore::new(256, 256, ColorProfile::default()));
    let vec_layer = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "branch": "main", "action": "create", "kind": "vector", "name": "Ink" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();

    // Draw two intersecting strokes and an extra throwaway stroke we will undo.
    router
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "layer_id": vec_layer,
                "brush_preset": "pen",
                "radius": 3.0,
                "color": [0.0, 0.0, 0.0, 1.0],
                "keypoints": [[20.0, 60.0], [120.0, 60.0]]
            }),
        )
        .unwrap();
    router
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "layer_id": vec_layer,
                "brush_preset": "pen",
                "radius": 3.0,
                "color": [0.0, 0.0, 0.0, 1.0],
                "keypoints": [[70.0, 20.0], [70.0, 120.0]]
            }),
        )
        .unwrap();
    router
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "layer_id": vec_layer,
                "brush_preset": "pen",
                "radius": 3.0,
                "color": [0.0, 0.0, 0.0, 1.0],
                "keypoints": [[150.0, 150.0], [180.0, 180.0]]
            }),
        )
        .unwrap();

    router
        .dispatch("history_undo", serde_json::json!({ "branch": "main" }))
        .unwrap();
    router
        .dispatch(
            "project_io",
            serde_json::json!({ "action": "save", "path": proj_path.to_str().unwrap() }),
        )
        .unwrap();
    assert!(!router.has_unsaved_mutations());

    // Even if `gc_unreachable_tiles` runs later or commit count stays steady, a real erase MUST mark dirty.
    router.store_mut().gc_unreachable_tiles();
    router
        .dispatch(
            "vector_erase_intersection",
            serde_json::json!({
                "layer_id": vec_layer,
                "center": [105.0, 60.0],
                "radius": 8.0,
                "mode": "up_to_intersection"
            }),
        )
        .unwrap();
    assert!(
        router.has_unsaved_mutations(),
        "real vector_erase_intersection after undo must mark router dirty"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn mcp_external_wal_only_commit_rejects_stale_save_and_preserves_external_edit() {
    let tmp = std::env::temp_dir().join(format!(
        "saier-mcp-wal-conflict-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let proj_path = tmp.join("shared_wal.saier");

    // 1. Router A creates and saves initial clean project.
    let store_a = DocumentStore::new(128, 128, ColorProfile::default());
    let mut router_a = McpToolRouter::new(store_a);
    router_a
        .dispatch(
            "project_io",
            serde_json::json!({ "action": "save", "path": proj_path.to_str().unwrap() }),
        )
        .unwrap();

    // 2. Router B loads the project.
    let mut router_b = McpToolRouter::new(DocumentStore::new(64, 64, ColorProfile::default()));
    router_b
        .dispatch(
            "project_io",
            serde_json::json!({ "action": "load", "path": proj_path.to_str().unwrap() }),
        )
        .unwrap();

    // 3. External WAL writer commits an update exclusively to `-wal` while keeping DB handle open.
    let mut ext_db = saier_storage::SaierProjectDb::open(&proj_path).unwrap();
    let ext_store = ext_db.load_store().unwrap();
    let mut ext_router = McpToolRouter::new(ext_store);
    ext_router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "main",
                "action": "create",
                "name": "FromExternalWAL",
                "kind": "raster"
            }),
        )
        .unwrap();
    ext_db.save_store(ext_router.store()).unwrap();
    let wal_path = std::path::PathBuf::from(format!("{}-wal", proj_path.display()));
    assert!(wal_path.exists());

    // 4. Router B mutates its own canvas and attempts to save -> must reject conflict and preserve external edit.
    router_b
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "main",
                "action": "create",
                "name": "LocalOverwriteAttempt",
                "kind": "raster"
            }),
        )
        .unwrap();
    let save_err = router_b
        .dispatch(
            "project_io",
            serde_json::json!({ "action": "save", "path": proj_path.to_str().unwrap() }),
        )
        .unwrap_err();
    let save_msg = save_err.to_string().to_lowercase();
    assert!(
        save_msg.contains("modified")
            || save_msg.contains("conflict")
            || save_msg.contains("external")
            || save_msg.contains("changed"),
        "unexpected save error: {save_err:?}"
    );

    // 5. Verify external WAL commit is completely preserved when reading back.
    let verify_db = saier_storage::SaierProjectDb::open_readonly(&proj_path).unwrap();
    let verify_store = verify_db.load_store().unwrap();
    let verify_snap = verify_store.snapshot("main").unwrap();
    assert!(verify_snap
        .nodes
        .values()
        .any(|n| n.name == "FromExternalWAL"));
    assert!(!verify_snap
        .nodes
        .values()
        .any(|n| n.name == "LocalOverwriteAttempt"));

    drop(verify_db);
    drop(ext_db);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn pressure_watercolor_picks_up_color_across_tiles_and_replays() {
    let seam = saier_scene::TILE_SIZE;
    let width = seam * 2;
    let mut router = McpToolRouter::new(DocumentStore::new(width, 96, ColorProfile::default()));
    let layer = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "action": "create", "kind": "raster", "name": "Wash"
            }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    router
        .dispatch(
            "raster_fill_shape",
            serde_json::json!({
                "layer_id": layer, "smooth": false,
                "keypoints": [[0,0],[width,0],[width,96],[0,96]],
                "color": [1.0,0.0,0.0,1.0]
            }),
        )
        .unwrap();
    for (y, pressure) in [(24, 0.05), (72, 1.0)] {
        router.dispatch("raster_draw_strokes", serde_json::json!({
            "layer_id": layer, "brush_preset":"sai2_watercolor", "radius":16.0,
            "color":[0.0,0.0,1.0,1.0],
            "points":[{"x":seam-40,"y":y,"pressure":pressure},{"x":seam+40,"y":y,"pressure":pressure}]
        })).unwrap();
    }
    let snap = router.store().snapshot("main").unwrap();
    let live = saier_scene::composite_roi(
        &snap,
        router.store().pool(),
        saier_scene::RectU32::new(0, 0, width, 96),
    );
    let replay = router.trajectory().render_replay_rgba_with_options(
        width,
        96,
        1.0,
        saier_timelapse::TrajectoryReplayOptions {
            show_cursor: false,
            include_hover: false,
            ..Default::default()
        },
    );
    let mix = router
        .trajectory()
        .strokes()
        .last()
        .unwrap()
        .mix_op
        .unwrap();
    assert_eq!(mix.pressure_color_load_u8, 255);
    for x in seam - 8..=seam + 8 {
        let light = ((24 * width + x) * 4) as usize;
        let heavy = ((72 * width + x) * 4) as usize;
        assert!(
            live[light] > 235 && live[heavy + 2] > live[light + 2] + 80,
            "light {:?}, heavy {:?}",
            &live[light..light + 4],
            &live[heavy..heavy + 4]
        );
        for i in [light, heavy] {
            for c in i..i + 4 {
                assert!(
                    live[c].abs_diff(replay[c]) <= 6,
                    "x={x} live={} replay={}",
                    live[c],
                    replay[c]
                );
            }
        }
    }
}

#[test]
fn transparent_pressure_watercolor_leaves_no_mark_live_or_in_replay() {
    let mut router = McpToolRouter::new(DocumentStore::new(64, 64, ColorProfile::default()));
    let layer = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "action": "create", "kind": "raster", "name": "Wash"
            }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    for (opacity, alpha) in [(0.0, 1.0), (1.0, 0.0)] {
        let result = router
            .dispatch(
                "raster_draw_strokes",
                serde_json::json!({
                    "layer_id": layer, "brush_preset":"sai2_watercolor", "radius":12.0,
                    "opacity":opacity, "color":[0.0,0.0,1.0,alpha],
                    "points":[{"x":8,"y":32,"pressure":1.0},{"x":56,"y":32,"pressure":1.0}]
                }),
            )
            .unwrap();
        assert_eq!(result["touched_tile_count"], 0);
    }
    let replay = router.trajectory().render_replay_rgba_with_options(
        64,
        64,
        1.0,
        saier_timelapse::TrajectoryReplayOptions {
            show_cursor: false,
            include_hover: false,
            paper_rgba: [255; 4],
            ..Default::default()
        },
    );
    assert!(replay.iter().all(|&v| v == 255));
}

#[test]
fn m12_02_mcp_smart_flood_fill_preserves_large_and_negative_expand_px() {
    let mut router = McpToolRouter::new(DocumentStore::new(128, 128, ColorProfile::default()));
    let line_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "action": "create", "kind": "raster", "name": "Line" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let base_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "action": "create", "kind": "raster", "name": "Base" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();

    // Draw a thick black border leaving a center fillable hole [48..80, 48..80].
    for rect_kps in [
        vec![[0.0, 0.0], [128.0, 0.0], [128.0, 48.0], [0.0, 48.0]],
        vec![[0.0, 80.0], [128.0, 80.0], [128.0, 128.0], [0.0, 128.0]],
        vec![[0.0, 48.0], [48.0, 48.0], [48.0, 80.0], [0.0, 80.0]],
        vec![[80.0, 48.0], [128.0, 48.0], [128.0, 80.0], [80.0, 80.0]],
    ] {
        router
            .dispatch(
                "raster_fill_shape",
                serde_json::json!({
                    "layer_id": line_id,
                    "smooth": false,
                    "keypoints": rect_kps,
                    "color": [0.0, 0.0, 0.0, 1.0]
                }),
            )
            .unwrap();
    }

    // 1. Positive expand_px = 32 must NOT be silently clamped to 16.
    router
        .dispatch(
            "smart_flood_fill",
            serde_json::json!({
                "target_layer": base_id,
                "reference_layers": [line_id],
                "seed_points": [[64, 64]],
                "color": [0.9, 0.2, 0.2, 1.0],
                "tolerance": 0.1,
                "expand_px": 32
            }),
        )
        .unwrap();
    let fill_pos = router
        .trajectory()
        .strokes()
        .last()
        .and_then(|s| s.fill.as_ref())
        .expect("recorded positive expand fill");
    assert_eq!(fill_pos.effective_expand_px(), 32);

    let snap_pos = router.store().snapshot("main").unwrap();
    let rgba_pos = saier_scene::composite_roi(
        &snap_pos,
        router.store().pool(),
        saier_scene::RectU32::new(0, 0, 128, 128),
    );
    // Pixel at (24, 64) is 24px outside the hole edge (x=48): requires expand_px > 16!
    let reach_idx = (64 * 128 + 24) * 4;
    assert!(
        rgba_pos[reach_idx] > 200 && rgba_pos[reach_idx + 3] > 200,
        "expand_px=32 should reach 24px outside hole, got {:?}",
        &rgba_pos[reach_idx..reach_idx + 4]
    );

    // 2. Negative expand_px = -2 erodes filled edges inward cleanly.
    let base2_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "action": "create", "kind": "raster", "name": "BaseNeg" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    router
        .dispatch(
            "smart_flood_fill",
            serde_json::json!({
                "target_layer": base2_id,
                "reference_layers": [line_id],
                "seed_points": [[64, 64]],
                "color": [0.1, 0.7, 0.2, 1.0],
                "tolerance": 0.1,
                "expand_px": -2
            }),
        )
        .unwrap();
    let fill_neg = router
        .trajectory()
        .strokes()
        .last()
        .and_then(|s| s.fill.as_ref())
        .expect("recorded negative expand fill");
    assert_eq!(fill_neg.effective_expand_px(), -2);
    let snap_neg = router.store().snapshot("main").unwrap();
    let base2_px = saier_scene::sample_reference_rgba(
        &snap_neg,
        router.store().pool(),
        &[saier_scene::NodeId(base2_id)],
        saier_scene::RectU32::new(0, 0, 128, 128),
    );
    // Border-adjacent hole pixel (48, 64) should be eroded away while center (64, 64) stays filled.
    assert_eq!(base2_px[64 * 128 + 48][3], 0);
    assert!(base2_px[64 * 128 + 64][3] > 200);
}

#[test]
fn m12_05_codex_round15_mcp_contraction_100px_exterior_and_budget_reject() {
    let mut router = McpToolRouter::new(DocumentStore::new(512, 512, ColorProfile::default()));
    let line_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "action": "create", "kind": "raster", "name": "Wall" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let base_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "action": "create", "kind": "raster", "name": "Base" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();

    // Enclose a fillable room [49..450, 12..450]; left wall ends at x=48 (80px outside ROI x=128).
    for rect_kps in [
        vec![[0.0, 0.0], [49.0, 0.0], [49.0, 512.0], [0.0, 512.0]],
        vec![[450.0, 0.0], [512.0, 0.0], [512.0, 512.0], [450.0, 512.0]],
        vec![[0.0, 0.0], [512.0, 0.0], [512.0, 12.0], [0.0, 12.0]],
        vec![[0.0, 450.0], [512.0, 450.0], [512.0, 512.0], [0.0, 512.0]],
    ] {
        router
            .dispatch(
                "raster_fill_shape",
                serde_json::json!({
                    "layer_id": line_id,
                    "smooth": false,
                    "keypoints": rect_kps,
                    "color": [0.0, 0.0, 0.0, 1.0]
                }),
            )
            .unwrap();
    }

    router
        .dispatch(
            "smart_flood_fill",
            serde_json::json!({
                "target_layer": base_id,
                "reference_layers": [line_id],
                "seed_points": [[152, 144]],
                "color": [0.2, 0.6, 0.9, 1.0],
                "tolerance": 0.1,
                "close_gap_px": 0,
                "expand_px": -100,
                "roi": { "x": 128, "y": 128, "width": 32, "height": 32 }
            }),
        )
        .unwrap();
    let snap = router.store().snapshot("main").unwrap();
    let px = saier_scene::sample_reference_rgba(
        &snap,
        router.store().pool(),
        &[saier_scene::NodeId(base_id)],
        saier_scene::RectU32::new(128, 128, 32, 32),
    );
    // Wall right edge is x=48 -> distance <= 100 through x=148 must be eroded; x=149 survives.
    assert_eq!(px[16 * 32 + (148 - 128)][3], 0);
    assert!(px[16 * 32 + (149 - 128)][3] > 200);

    // Out-of-budget contraction halo on large canvas must return Validation error rather than truncating.
    let mut big_router =
        McpToolRouter::new(DocumentStore::new(8192, 8192, ColorProfile::default()));
    let big_layer = big_router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "action": "create", "kind": "raster", "name": "Big" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    let err = big_router
        .dispatch(
            "smart_flood_fill",
            serde_json::json!({
                "target_layer": big_layer,
                "seed_points": [[4096, 4096]],
                "color": [0.2, 0.6, 0.9, 1.0],
                "tolerance": 0.1,
                "close_gap_px": 100_000,
                "expand_px": -16
            }),
        )
        .expect_err("over-budget contraction must reject with Validation error");
    assert!(
        err.to_string().contains("budget"),
        "unexpected error message: {err}"
    );
}

#[test]
fn recording_export_and_import_unified_trajectory_json_both_modes() {
    let store = DocumentStore::new(128, 128, ColorProfile::default());
    let mut router = McpToolRouter::new(store);
    let layer_id = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({ "action": "create", "kind": "raster", "name": "Ink" }),
        )
        .unwrap()["node_id"]
        .as_u64()
        .unwrap();
    router
        .dispatch(
            "raster_draw_strokes",
            serde_json::json!({
                "layer_id": layer_id,
                "preset_id": "pen",
                "color": [0.1, 0.2, 0.85, 1.0],
                "radius": 5.0,
                "keypoints": [[16.0, 20.0], [96.0, 84.0]]
            }),
        )
        .unwrap();

    // 1. Inline trajectory_json returns saier.trajectory.v1 document.
    let exported = router
        .dispatch(
            "recording_export",
            serde_json::json!({ "kind": "trajectory_json" }),
        )
        .unwrap();
    assert_eq!(exported["trajectory"]["schema"], "saier.trajectory.v1");
    assert_eq!(exported["trajectory"]["canvas"]["width"], 128);
    assert_eq!(exported["trajectory"]["canvas"]["height"], 128);
    assert!(exported["strokes"].is_null());
    let traj_doc = exported["trajectory"].clone();

    // 2. replay_only imports trajectory without creating layers or commits.
    let mut replay_router = McpToolRouter::new(DocumentStore::new(64, 64, ColorProfile::default()));
    let nodes_before = replay_router.store().snapshot("main").unwrap().nodes.len();
    let replay_res = replay_router
        .dispatch(
            "recording_import",
            serde_json::json!({
                "trajectory": traj_doc,
                "mode": "replay_only"
            }),
        )
        .unwrap();
    assert_eq!(replay_res["mode"], "replay_only");
    assert_eq!(replay_res["imported_strokes"], 1);
    assert_eq!(replay_res["created_layer_ids"].as_array().unwrap().len(), 0);
    assert_eq!(
        replay_router.store().snapshot("main").unwrap().nodes.len(),
        nodes_before
    );
    assert_eq!(replay_router.trajectory().stats().stroke_count, 1);

    // 3. redraw_to_canvas creates raster layers with sparse tiles & supports undo.
    let tmp_path = std::env::temp_dir().join(format!(
        "saier-mcp-traj-import-{}.saier.trajectory.json",
        std::process::id()
    ));
    std::fs::write(&tmp_path, serde_json::to_string_pretty(&traj_doc).unwrap()).unwrap();
    let mut draw_router = McpToolRouter::new(DocumentStore::new(64, 64, ColorProfile::default()));
    let draw_res = draw_router
        .dispatch(
            "recording_import",
            serde_json::json!({
                "path": tmp_path.to_string_lossy(),
                "mode": "redraw_to_canvas",
                "resize_canvas": true
            }),
        )
        .unwrap();
    let _ = std::fs::remove_file(&tmp_path);
    assert_eq!(draw_res["mode"], "redraw_to_canvas");
    assert_eq!(draw_res["canvas_width"], 128);
    assert_eq!(draw_res["canvas_height"], 128);
    let created = draw_res["created_layer_ids"].as_array().unwrap();
    assert_eq!(created.len(), 1);
    let new_layer_id = created[0].as_u64().unwrap();
    let snap = draw_router.store().snapshot("main").unwrap();
    assert_eq!(snap.canvas_size, (128, 128));
    let node = snap.node(saier_scene::NodeId(new_layer_id)).unwrap();
    match &node.content {
        saier_scene::NodeContent::Raster { tiles, .. } => assert!(!tiles.is_empty()),
        _ => panic!("expected raster layer"),
    }

    // Atomic undo removes the imported layer cleanly.
    draw_router
        .dispatch("history_undo", serde_json::json!({ "steps": 1 }))
        .unwrap();
    let snap_after = draw_router.store().snapshot("main").unwrap();
    assert!(snap_after.node(saier_scene::NodeId(new_layer_id)).is_none());

    // Schema parity checks against schemas/mcp-tools.v1.json and schemas/trajectory.v1.json.
    let mcp_contract: serde_json::Value =
        serde_json::from_str(include_str!("../../../schemas/mcp-tools.v1.json")).unwrap();
    let live_defs = McpToolRouter::tool_definitions();
    let live_import = live_defs
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "recording_import")
        .expect("recording_import must be advertised in tools/list");
    let contract_import = &mcp_contract["properties"]["recording_import"]["properties"];
    assert_eq!(
        live_import["inputSchema"]["properties"]["mode"]["enum"],
        mcp_contract["$defs"]["RecordingImportMode"]["enum"]
    );
    assert!(contract_import["path"].is_object());
    assert!(contract_import["trajectory"].is_object());
    assert!(contract_import["append"].is_object());
    assert!(contract_import["resize_canvas"].is_object());

    let traj_schema: serde_json::Value =
        serde_json::from_str(include_str!("../../../schemas/trajectory.v1.json")).unwrap();
    assert_eq!(
        traj_schema["properties"]["schema"]["const"],
        "saier.trajectory.v1"
    );
}
