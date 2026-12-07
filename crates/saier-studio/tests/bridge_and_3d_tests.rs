use std::io::{Read, Write};
use std::net::TcpStream;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use saier_3d::{BuiltinModelKind, PosePreset, ShadingMode};
use saier_mcp::{decode_png_to_rgba, encode_rgba_to_png};
use saier_scene::SemanticRole;
use saier_studio::controller::{StudioAction, StudioController};

fn send_http(port: u16, method: &str, path: &str, body: Option<&[u8]>) -> (u16, Vec<u8>) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect bridge");
    let body_bytes = body.unwrap_or(&[]);
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body_bytes.len()
    );
    stream.write_all(req.as_bytes()).unwrap();
    if !body_bytes.is_empty() {
        stream.write_all(body_bytes).unwrap();
    }
    stream.flush().unwrap();

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let header_end = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let header = std::str::from_utf8(&raw[..header_end]).unwrap();
    let status = header
        .lines()
        .next()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse::<u16>()
        .unwrap();
    (status, raw[header_end + 4..].to_vec())
}

#[test]
fn blender_bridge_roundtrip_sync_freeze_and_canvas_pull() {
    let mut ctrl = StudioController::new();
    let port = ctrl.start_bridge(0).expect("ephemeral bridge start");
    ctrl.refresh_bridge_export_cache();

    // 1. Health check
    let (status, health_body) = send_http(port, "GET", "/v1/health", None);
    assert_eq!(status, 200);
    let health: serde_json::Value = serde_json::from_slice(&health_body).unwrap();
    assert_eq!(health["ok"], true);
    assert_eq!(health["protocol"], "saier.blender-bridge.v1");
    assert_eq!(health["port"], port);

    // 2. Push shaded + white-background lineart pass with Blender Z-up camera
    let w = 64u32;
    let h = 64u32;
    let mut shaded_rgba = vec![200u8; (w * h * 4) as usize];
    for px in shaded_rgba.as_chunks_mut::<4>().0 {
        px[3] = 255;
    }
    let mut lineart_rgba = vec![255u8; (w * h * 4) as usize];
    for x in 10..54 {
        let idx = ((32 * w + x) as usize) * 4;
        lineart_rgba[idx] = 10;
        lineart_rgba[idx + 1] = 10;
        lineart_rgba[idx + 2] = 12;
        lineart_rgba[idx + 3] = 255;
    }
    let shaded_png = encode_rgba_to_png(&shaded_rgba, w, h).unwrap();
    let lineart_png = encode_rgba_to_png(&lineart_rgba, w, h).unwrap();

    let sync_payload = serde_json::json!({
        "scene_name": "CyberAlley",
        "blender_version": "5.2.0 LTS",
        "frame": 1,
        "auto_perspective_guide": true,
        "camera": {
            "focal_length_mm": 35.0,
            "sensor_width_mm": 36.0,
            "sensor_height_mm": 24.0,
            "location": [2.0, -5.0, 1.6],
            "rotation_matrix_3x3": [
                [0.866, 0.0, 0.5],
                [0.5, 0.0, -0.866],
                [0.0, 1.0, 0.0]
            ],
            "resolution": [64, 64],
            "projection_type": "PERSP"
        },
        "passes": [
            {
                "kind": "shaded",
                "png_base64": BASE64.encode(&shaded_png),
                "auto_white_to_alpha": false,
                "opacity": 0.75,
                "blend_mode": "Normal"
            },
            {
                "kind": "lineart",
                "png_base64": BASE64.encode(&lineart_png),
                "auto_white_to_alpha": true,
                "opacity": 1.0,
                "blend_mode": "Multiply"
            }
        ]
    });
    let body_bytes = serde_json::to_vec(&sync_payload).unwrap();
    let (status, sync_resp_bytes) = send_http(port, "POST", "/v1/sync", Some(&body_bytes));
    assert_eq!(status, 200);
    let sync_resp: serde_json::Value = serde_json::from_slice(&sync_resp_bytes).unwrap();
    assert_eq!(sync_resp["received_passes"], 2);
    assert_eq!(sync_resp["has_camera"], true);

    let initial_layers = ctrl.view_model().layers.len();
    assert!(ctrl.poll_bridge());
    let vm_after_sync = ctrl.view_model();
    assert_eq!(vm_after_sync.layers.len(), initial_layers + 2);
    assert_eq!(vm_after_sync.blender_bridge.active_pass_layers, 2);
    assert!(vm_after_sync.perspective_overlay.available);
    assert_eq!(vm_after_sync.perspective_overlay.point_count, 2);
    assert!(vm_after_sync.perspective_overlay.horizon_screen.is_some());
    assert!(vm_after_sync
        .layers
        .iter()
        .any(|l| l.role == SemanticRole::Reference && l.tile_count > 0));

    // 3. Second sync updates in place without duplicating layers
    let (status2, _) = send_http(port, "POST", "/v1/sync", Some(&body_bytes));
    assert_eq!(status2, 200);
    assert!(ctrl.poll_bridge());
    assert_eq!(ctrl.view_model().layers.len(), initial_layers + 2);

    // 4. Freeze Blender layers detaches slot so subsequent sync creates new layers
    ctrl.apply_action(StudioAction::FreezeBlenderLayers, 1280.0, 800.0);
    assert_eq!(ctrl.view_model().blender_bridge.active_pass_layers, 0);
    let (status3, _) = send_http(port, "POST", "/v1/sync", Some(&body_bytes));
    assert_eq!(status3, 200);
    assert!(ctrl.poll_bridge());
    assert_eq!(ctrl.view_model().layers.len(), initial_layers + 4);

    // 5. Bidirectional pull from Saier (/v1/canvas)
    let (c_status, composite_png) = send_http(port, "GET", "/v1/canvas?mode=composite", None);
    assert_eq!(c_status, 200);
    let (decoded_comp, cw, ch) = decode_png_to_rgba(&composite_png).unwrap();
    assert_eq!((cw, ch), (1024, 1024));
    assert_eq!(decoded_comp.len(), 1024 * 1024 * 4);

    let (a_status, active_png) = send_http(port, "GET", "/v1/canvas?mode=active_layer", None);
    assert_eq!(a_status, 200);
    let (_, aw, ah) = decode_png_to_rgba(&active_png).unwrap();
    assert_eq!((aw, ah), (1024, 1024));

    ctrl.stop_bridge();
}

#[test]
fn builtin_3d_mannequin_obj_import_and_lineart_bake_work_end_to_end() {
    let mut ctrl = StudioController::new();
    let rev0 = ctrl.ref3d_preview_revision();

    ctrl.apply_action(
        StudioAction::ApplyMannequinPosePreset(PosePreset::ActionPunch),
        1280.0,
        800.0,
    );
    let rev1 = ctrl.ref3d_preview_revision();
    assert!(rev1 > rev0);

    ctrl.apply_action(
        StudioAction::OrbitRef3D {
            dyaw_rad: 0.4,
            dpitch_rad: 0.15,
        },
        1280.0,
        800.0,
    );
    assert!(ctrl.ref3d_preview_revision() > rev1);

    let base_layers = ctrl.view_model().layers.len();
    ctrl.apply_action(
        StudioAction::SetRef3DShading(ShadingMode::CelToon),
        1280.0,
        800.0,
    );
    ctrl.apply_action(StudioAction::SyncRef3DToCanvas, 1280.0, 800.0);
    assert_eq!(ctrl.view_model().layers.len(), base_layers + 1);
    assert!(ctrl.view_model().perspective_overlay.available);

    ctrl.apply_action(StudioAction::BakeRef3DLineArtLayer, 1280.0, 800.0);
    let vm = ctrl.view_model();
    assert_eq!(vm.layers.len(), base_layers + 2);
    assert!(vm
        .layers
        .iter()
        .any(|l| l.role == SemanticRole::LineArt && l.tile_count > 0));

    // Load temporary .obj file
    let tmp_dir = std::env::temp_dir();
    let obj_path = tmp_dir.join("saier_test_pyramid.obj");
    std::fs::write(
        &obj_path,
        "v 0 1 0\nv -1 0 1\nv 1 0 1\nv 0 0 -1\nf 1 2 3\nf 1 3 4\nf 1 4 2\nf 2 4 3\n",
    )
    .unwrap();
    ctrl.apply_action(
        StudioAction::LoadExternal3DModel(obj_path.to_string_lossy().into_owned()),
        1280.0,
        800.0,
    );
    let _ = std::fs::remove_file(&obj_path);
    let vm2 = ctrl.view_model();
    assert_eq!(
        vm2.ref3d.external_model_name.as_deref(),
        Some("saier_test_pyramid")
    );
    assert_eq!(vm2.ref3d.triangle_count, 4);

    // Switch back to built-in scene
    ctrl.apply_action(
        StudioAction::SelectBuiltin3DModel(BuiltinModelKind::InteriorRoom),
        1280.0,
        800.0,
    );
    assert!(ctrl.view_model().ref3d.external_model_name.is_none());
    assert!(ctrl.view_model().ref3d.triangle_count > 20);
}
