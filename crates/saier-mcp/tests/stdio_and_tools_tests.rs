use std::io::Cursor;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;

use saier_command::DocumentStore;
use saier_mcp::{decode_png_to_rgba, encode_rgba_to_png, serve_stdio, McpToolRouter};
use saier_scene::ColorProfile;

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
    serve_stdio(
        &mut router,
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
        responses[1]["result"]["tools"].as_array().unwrap().len(),
        11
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
