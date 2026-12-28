use std::fs;
use std::path::PathBuf;

use saier_merch_mcp::MerchMcpServer;
use serde_json::{json, Value};

fn call(server: &mut MerchMcpServer, id: u64, method: &str, params: Value) -> Value {
    let line = json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": method,
        "params": params
    })
    .to_string();
    let reply = server.handle_line(&line).expect("expected JSON-RPC reply");
    serde_json::from_str(&reply).expect("valid JSON-RPC response")
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("saier-merch-mcp-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn mcp_full_workflow_templates_dispatch_export_and_project_round_trip() {
    let mut server = MerchMcpServer::new();
    let dir = temp_dir("workflow");

    let init = call(&mut server, 1, "initialize", json!({}));
    assert_eq!(init["result"]["serverInfo"]["name"], "saier-merch-mcp");

    let tools = call(&mut server, 2, "tools/list", json!({}));
    let tool_arr = tools["result"]["tools"].as_array().unwrap();
    assert_eq!(tool_arr.len(), 8);

    let list_res = call(
        &mut server,
        3,
        "tools/call",
        json!({ "name": "merch_list_templates", "arguments": {} }),
    );
    assert_eq!(list_res["result"]["isError"], false);
    let templates: Value =
        serde_json::from_str(list_res["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(templates.as_array().unwrap().len(), 21);

    let dispatch_res = call(
        &mut server,
        4,
        "tools/call",
        json!({
            "name": "merch_dispatch",
            "arguments": {
                "commands": [
                    { "cmd": "select_template", "id": "acrylic_standee_15cm" },
                    { "cmd": "update_spec", "patch": { "dpi": 72 } },
                    {
                        "cmd": "set_styling",
                        "styling": { "finish": "holo", "foil": "gold", "yaw": 12, "gloss": 65, "shadow": true, "ring": false }
                    },
                    { "cmd": "set_view_mode", "mode": "mockup3d" }
                ]
            }
        }),
    );
    assert_eq!(dispatch_res["result"]["isError"], false);
    let state: Value = serde_json::from_str(
        dispatch_res["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(state["spec"]["id"], "acrylic_standee_15cm");
    assert_eq!(state["styling"]["finish"], "holo");
    assert_eq!(state["styling"]["foil"], "gold");
    assert_eq!(state["viewMode"], "mockup3d");

    // Export print PNG, 3D mockup PNG, and guide SVG.
    let print_path = dir.join("print.png");
    let mockup_path = dir.join("mockup.png");
    let svg_path = dir.join("guides.svg");
    let proj_path = dir.join("demo.saiermerch");

    let exp_print = call(
        &mut server,
        5,
        "tools/call",
        json!({
            "name": "merch_export_png",
            "arguments": { "kind": "print", "output_path": print_path.to_str().unwrap() }
        }),
    );
    assert_eq!(exp_print["result"]["isError"], false);
    assert!(fs::read(&print_path).unwrap().starts_with(b"\x89PNG"));

    let exp_mockup = call(
        &mut server,
        6,
        "tools/call",
        json!({
            "name": "merch_export_png",
            "arguments": { "kind": "mockup3d", "output_path": mockup_path.to_str().unwrap(), "width": 160, "height": 160 }
        }),
    );
    let mockup_is_no_adapter = exp_mockup["result"]["isError"] == true
        && exp_mockup["result"]["content"][0]["text"]
            .as_str()
            .is_some_and(|t| t.contains("No compatible GPU adapter found"));
    if !mockup_is_no_adapter {
        assert_eq!(exp_mockup["result"]["isError"], false);
        assert!(fs::read(&mockup_path).unwrap().starts_with(b"\x89PNG"));
    }

    let exp_svg = call(
        &mut server,
        7,
        "tools/call",
        json!({
            "name": "merch_export_svg",
            "arguments": { "output_path": svg_path.to_str().unwrap() }
        }),
    );
    assert_eq!(exp_svg["result"]["isError"], false);
    assert!(fs::read_to_string(&svg_path).unwrap().contains("<svg"));

    // Save & reload .saiermerch into a fresh server.
    let save_res = call(
        &mut server,
        8,
        "tools/call",
        json!({
            "name": "merch_project_save",
            "arguments": { "output_path": proj_path.to_str().unwrap() }
        }),
    );
    assert_eq!(save_res["result"]["isError"], false);

    let mut server2 = MerchMcpServer::new();
    let load_res = call(
        &mut server2,
        9,
        "tools/call",
        json!({
            "name": "merch_project_load",
            "arguments": { "path": proj_path.to_str().unwrap() }
        }),
    );
    assert_eq!(load_res["result"]["isError"], false);
    let loaded_state: Value =
        serde_json::from_str(load_res["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(loaded_state["spec"]["id"], "acrylic_standee_15cm");
    assert_eq!(loaded_state["styling"]["foil"], "gold");

    let _ = fs::remove_dir_all(&dir);
}
