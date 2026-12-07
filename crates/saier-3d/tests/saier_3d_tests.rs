use saier_3d::{
    build_builtin_scene, compute_perspective_guide, load_glb_bytes, load_obj_str,
    orbit_camera_spec, render_reference_view, BuiltinModelKind, CameraSpec, MannequinPose,
    PosePreset, Render3DConfig, ShadingMode,
};

#[test]
fn perspective_solver_handles_1pt_2pt_and_3pt_blender_cameras() {
    // 1-point: Blender camera looking straight down +Y with Z-up
    let cam_1pt = CameraSpec {
        focal_length_mm: 50.0,
        sensor_width_mm: 36.0,
        sensor_height_mm: 24.0,
        location: [0.0, -5.0, 1.5],
        rotation_3x3: [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]],
        z_up: true,
        ortho: false,
    };
    let g1 = compute_perspective_guide(&cam_1pt, 1024, 1024);
    assert_eq!(g1.point_count, 1);
    assert_eq!(g1.vanishing_points.len(), 1);
    assert_eq!(g1.vanishing_points[0].axis, 'Y');
    assert!((g1.vanishing_points[0].pos_doc[0] - 512.0).abs() < 1e-2);
    assert!((g1.vanishing_points[0].pos_doc[1] - 512.0).abs() < 1e-2);
    let horizon = g1.horizon_segment.expect("1pt horizon must exist");
    assert!((horizon.0[1] - 512.0).abs() < 1e-2);
    assert!((horizon.1[1] - 512.0).abs() < 1e-2);

    // 2-point: level yawed camera (yaw 35 deg around Z)
    let ang = 35.0_f32.to_radians();
    let (sa, ca) = ang.sin_cos();
    let cam_2pt = CameraSpec {
        focal_length_mm: 35.0,
        sensor_width_mm: 36.0,
        sensor_height_mm: 24.0,
        location: [3.0, -4.0, 1.5],
        rotation_3x3: [[ca, 0.0, sa], [sa, 0.0, -ca], [0.0, 1.0, 0.0]],
        z_up: true,
        ortho: false,
    };
    let g2 = compute_perspective_guide(&cam_2pt, 1024, 1024);
    assert_eq!(g2.point_count, 2);
    for vp in &g2.vanishing_points {
        assert!(
            (vp.pos_doc[1] - 512.0).abs() < 1e-1,
            "2-point VP should lie on the horizon"
        );
    }

    // 3-point: pitched Y-up orbit camera
    let cam_3pt = orbit_camera_spec(0.6, 0.35, 4.0, [0.0, 0.9, 0.0], 35.0);
    let g3 = compute_perspective_guide(&cam_3pt, 1024, 1024);
    assert_eq!(g3.point_count, 3);
    assert!(g3.horizon_segment.is_some());
    assert!(!g3.rays.is_empty());
}

#[test]
fn obj_loader_parses_quads_negative_indices_and_computes_normals() {
    let obj = r#"
# Simple cube
v -1 -1  1
v  1 -1  1
v  1  1  1
v -1  1  1
v -1 -1 -1
v  1 -1 -1
v  1  1 -1
v -1  1 -1
f 1 2 3 4
f 6 5 8 7
f -7 -3 -2 -6
"#;
    let scene = load_obj_str(obj, "cube").expect("OBJ should parse cleanly");
    assert_eq!(scene.triangle_count(), 6);
    for v in &scene.meshes[0].vertices {
        assert!(v.pos[1] >= -1e-4, "normalized model should rest on y=0");
        let n_len = (v.normal[0].powi(2) + v.normal[1].powi(2) + v.normal[2].powi(2)).sqrt();
        assert!((n_len - 1.0).abs() < 1e-3);
    }
}

#[test]
fn glb_and_vrm_loader_parses_binary_meshes_and_humanoid_bones() {
    // Synthesize a valid minimal glTF 2.0 binary GLB containing a VRM humanoid extension and 1 triangle.
    let mut bin = Vec::new();
    for &f in &[0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.5, 1.0, 0.0] {
        bin.extend_from_slice(&f.to_le_bytes());
    }
    for &i in &[0u16, 1, 2] {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }

    let json = serde_json::json!({
        "asset": { "version": "2.0" },
        "extensions": {
            "VRM": {
                "humanoid": {
                    "humanBones": [
                        { "bone": "hips", "node": 0 },
                        { "bone": "head", "node": 0 }
                    ]
                }
            }
        },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "mesh": 0, "translation": [0.0, 0.5, 0.0] }],
        "meshes": [{
            "name": "AvatarBody",
            "primitives": [{
                "attributes": { "POSITION": 0 },
                "indices": 1
            }]
        }],
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 36, "byteLength": 6 }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR" }
        ]
    });
    let mut json_bytes = serde_json::to_vec(&json).unwrap();
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(&0x4654_6C67_u32.to_le_bytes()); // glTF
    glb.extend_from_slice(&2_u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F_534A_u32.to_le_bytes()); // JSON
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E_4942_u32.to_le_bytes()); // BIN
    glb.extend_from_slice(&bin);

    let scene = load_glb_bytes(&glb, "avatar.vrm").expect("GLB/VRM should parse");
    assert_eq!(scene.triangle_count(), 1);
    assert_eq!(scene.humanoid_bones, vec!["hips", "head"]);
}

#[test]
fn mannequin_presets_and_all_shading_modes_render_deterministically() {
    let neutral = build_builtin_scene(
        BuiltinModelKind::Mannequin,
        &MannequinPose::from_preset(PosePreset::Neutral),
    );
    let punch = build_builtin_scene(
        BuiltinModelKind::Mannequin,
        &MannequinPose::from_preset(PosePreset::ActionPunch),
    );
    assert!(neutral.triangle_count() > 100);
    assert_ne!(neutral.meshes[0].vertices, punch.meshes[0].vertices);

    for kind in BuiltinModelKind::ALL {
        let scene = build_builtin_scene(kind, &MannequinPose::default());
        assert!(scene.triangle_count() > 20);
    }

    for shading in ShadingMode::ALL {
        let cfg = Render3DConfig {
            width: 128,
            height: 128,
            shading,
            ..Default::default()
        };
        let out_a = render_reference_view(&punch, &cfg);
        let out_b = render_reference_view(&punch, &cfg);
        assert_eq!(out_a.rgba, out_b.rgba, "renderer must be deterministic");
        let non_transparent = out_a
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] > 0)
            .count();
        assert!(
            non_transparent > 80,
            "mode {shading:?} should produce visible geometry"
        );
        // Corner pixel (0,0) should remain transparent background
        assert_eq!(out_a.rgba[3], 0);
    }
}
