use std::io::{Read, Write};
use std::net::TcpStream;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use saier_mcp::{decode_png_to_rgba, encode_rgba_to_png};
use saier_scene::SemanticRole;
use saier_studio::blender_runtime::{parse_blender_version, write_embedded_bridge_extension_zip};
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
        "blender_version": "5.3.0",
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

    // 5. Bidirectional pull from Saier (/v1/canvas: composite, active_layer, and all_2d)
    let (c_status, composite_png) = send_http(port, "GET", "/v1/canvas?mode=composite", None);
    assert_eq!(c_status, 200);
    let (decoded_comp, cw, ch) = decode_png_to_rgba(&composite_png).unwrap();
    assert_eq!((cw, ch), (1024, 1024));
    assert_eq!(decoded_comp.len(), 1024 * 1024 * 4);

    let (a_status, active_png) = send_http(port, "GET", "/v1/canvas?mode=active_layer", None);
    assert_eq!(a_status, 200);
    let (_, aw, ah) = decode_png_to_rgba(&active_png).unwrap();
    assert_eq!((aw, ah), (1024, 1024));

    // all_2d excludes Blender reference layers so Blender's Saier_RefPlane receives clean 2D artwork
    let (d2_status, art2d_png) = send_http(port, "GET", "/v1/canvas?mode=all_2d", None);
    assert_eq!(d2_status, 200);
    let (decoded_art2d, dw, dh) = decode_png_to_rgba(&art2d_png).unwrap();
    assert_eq!((dw, dh), (1024, 1024));
    assert_ne!(decoded_art2d, decoded_comp);

    ctrl.stop_bridge();
}

#[test]
fn blender_multilayer_fusion_depth_alignment_and_poster_filters_work() {
    let mut ctrl = StudioController::new();
    let port = ctrl.start_bridge(0).expect("bridge start");

    // 1. Poster GradientMap preset + poster filters on a painted raster layer
    ctrl.apply_action(StudioAction::AddRasterLayer, 1280.0, 800.0);
    let paint_layer = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(
        StudioAction::ApplyPosterGradientMapPreset("gradient_map_cyber_blue".to_owned()),
        1280.0,
        800.0,
    );
    assert!(ctrl
        .view_model()
        .layers
        .iter()
        .any(|l| l.is_adjustment && l.name.contains("cyber_blue")));
    ctrl.apply_action(StudioAction::Undo, 1280.0, 800.0);
    assert!(!ctrl
        .view_model()
        .layers
        .iter()
        .any(|l| l.is_adjustment && l.name.contains("cyber_blue")));

    ctrl.apply_action(StudioAction::SelectLayer(paint_layer), 1280.0, 800.0);
    ctrl.apply_action(StudioAction::ResetView, 1280.0, 800.0);
    ctrl.begin_pointer(640.0, 400.0, 0.8, 10.0);
    ctrl.move_pointer(660.0, 420.0, 0.8, 20.0);
    ctrl.end_pointer();
    assert!(ctrl.view_model().active_layer.unwrap().tile_count > 0);

    ctrl.apply_action(
        StudioAction::ApplyDropShadow {
            offset_x: 6.0,
            offset_y: 6.0,
            blur_radius: 2.0,
            color: [0.0, 0.0, 0.0, 0.8],
        },
        1280.0,
        800.0,
    );
    ctrl.apply_action(
        StudioAction::ApplyFilmGrain {
            amount: 0.12,
            monochrome: true,
            seed: 7,
        },
        1280.0,
        800.0,
    );
    ctrl.apply_action(
        StudioAction::ApplyChromaticAberration {
            shift_px: 2.5,
            radial: false,
        },
        1280.0,
        800.0,
    );
    ctrl.apply_action(
        StudioAction::ApplyHalftoneDots {
            cell_size: 6.0,
            contrast: 0.75,
            angle_deg: 25.0,
        },
        1280.0,
        800.0,
    );
    assert!(ctrl.view_model().active_layer.unwrap().tile_count > 0);
    ctrl.apply_action(StudioAction::Undo, 1280.0, 800.0);

    // 2. Blender multi-pass fusion: Shaded + Depth + ref_plane_depth_norm + FG collection + ShadowAo + Emission
    let w = 64u32;
    let h = 64u32;
    let mut shaded_rgba = vec![180u8; (w * h * 4) as usize];
    for px in shaded_rgba.as_chunks_mut::<4>().0 {
        px[3] = 255;
    }
    let mut depth_rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) as usize) * 4;
            let val = if y < h / 2 { 235 } else { 30 };
            depth_rgba[idx] = val;
            depth_rgba[idx + 1] = val;
            depth_rgba[idx + 2] = val;
            depth_rgba[idx + 3] = 255;
        }
    }
    let shaded_png = encode_rgba_to_png(&shaded_rgba, w, h).unwrap();
    let depth_png = encode_rgba_to_png(&depth_rgba, w, h).unwrap();
    let sync_payload = serde_json::json!({
        "scene_name": "PosterStageBlender",
        "ref_plane_depth_norm": 0.42,
        "passes": [
            { "kind": "shaded", "png_base64": BASE64.encode(&shaded_png), "opacity": 0.85 },
            { "kind": "depth", "png_base64": BASE64.encode(&depth_png), "opacity": 0.0 },
            {
                "kind": "shaded",
                "png_base64": BASE64.encode(&shaded_png),
                "slot_name": "col:FG_Text",
                "layer_name": "Blender · FG_Text",
                "insert_above_active": true
            },
            {
                "kind": "shadow_ao",
                "png_base64": BASE64.encode(&shaded_png),
                "opacity": 0.45,
                "blend_mode": "Multiply"
            },
            {
                "kind": "emission",
                "png_base64": BASE64.encode(&shaded_png),
                "opacity": 0.85,
                "blend_mode": "Screen"
            }
        ]
    });
    let (status, _) = send_http(
        port,
        "POST",
        "/v1/sync",
        Some(&serde_json::to_vec(&sync_payload).unwrap()),
    );
    assert_eq!(status, 200);
    assert!(ctrl.poll_bridge());

    let vm_b = ctrl.view_model();
    assert!(vm_b.blender_bridge.has_depth_pass);
    assert!((vm_b.blender_bridge.depth_split_t - 0.42).abs() < 1e-4);
    assert!(vm_b.layers.iter().any(|l| l.name == "Blender · FG_Text"));
    assert!(vm_b
        .layers
        .iter()
        .any(|l| l.name.contains("Shadow") || l.name.contains("阴影")));
    assert!(vm_b
        .layers
        .iter()
        .any(|l| l.name.contains("Emission") || l.name.contains("自发光")));
    assert!(vm_b.layers.iter().any(|l| l.name.contains("(FG)")));
    assert!(vm_b.layers.iter().any(|l| l.name.contains("(BG)")));

    ctrl.apply_action(StudioAction::SplitBlenderByDepth(0.35), 1280.0, 800.0);
    assert!((ctrl.view_model().blender_bridge.depth_split_t - 0.35).abs() < 1e-4);
    ctrl.stop_bridge();
}

#[test]
fn blender_runtime_version_parser_and_embedded_extension_zip_work() {
    assert_eq!(
        parse_blender_version("Blender 5.3.0\n"),
        Some("5.3.0".to_owned())
    );
    let zip_path = std::env::temp_dir().join("saier_integration_test_bridge.zip");
    let _ = std::fs::remove_file(&zip_path);
    write_embedded_bridge_extension_zip(&zip_path).expect("zip generation");
    let bytes = std::fs::read(&zip_path).unwrap();
    let _ = std::fs::remove_file(&zip_path);
    assert!(bytes.len() > 4096);
    assert!(bytes.starts_with(b"PK\x03\x04"));
}
