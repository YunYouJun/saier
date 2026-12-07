use saier_command::{
    AuthorKind, DocumentStore, KernelCommand, LiveStrokeSession, NodeKind, TreeOp,
};
use saier_mcp::McpToolRouter;
use saier_scene::{ColorGamut, ColorProfile, NodeId, SemanticMeta, SemanticRole};

#[test]
fn headless_mcp_agent_workflow_end_to_end() {
    let mut store = DocumentStore::new(
        1024,
        1024,
        ColorProfile::LinearRgba16 {
            gamut: ColorGamut::DisplayP3,
        },
    );

    // Human creates BaseColor and paints a solid circle at (200, 200).
    let base_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create BaseColor",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: base_id,
                parent: NodeId(0),
                index: None,
                name: "BaseColor".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta {
                    role: SemanticRole::BaseColor,
                    ..Default::default()
                },
            }),
        )
        .unwrap();

    let snap = store.snapshot("main").unwrap();
    let mut sess = LiveStrokeSession::begin(&snap, base_id, false).unwrap();
    sess.paint_dab(
        &snap,
        store.pool(),
        &saier_brush::BrushDab {
            x: 200.0,
            y: 200.0,
            radius: 30.0,
            opacity: 1.0,
            hardness: 1.0,
            color: [0.95, 0.85, 0.75, 1.0],
            ..saier_brush::BrushDab::default()
        },
    );
    sess.commit(&mut store, "main", AuthorKind::Human, "pen", 1)
        .unwrap();

    let mut router = McpToolRouter::new(store);

    // 1. AI begins isolated proposal branch.
    let begin_res = router
        .dispatch(
            "proposal_begin",
            serde_json::json!({
                "proposal_id": "shadow-pass",
                "title": "Add cel shadow"
            }),
        )
        .unwrap();
    assert_eq!(begin_res["branch"], "proposal/shadow-pass");

    // 2. AI inspects outline without downloading pixels.
    let outline = router
        .dispatch(
            "scene_get_outline",
            serde_json::json!({ "branch": "proposal/shadow-pass" }),
        )
        .unwrap();
    assert_eq!(outline["root"]["children"][0]["name"], "BaseColor");

    // 3. AI creates a clipped Multiply Shadow vector layer.
    let created = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "proposal/shadow-pass",
                "action": "create",
                "name": "Cel Shadow",
                "kind": "vector",
                "semantic_role": "Shadow",
                "blend_mode": "Multiply",
                "clipping_mask": true
            }),
        )
        .unwrap();
    let shadow_id = created["node_id"].as_u64().unwrap();

    // 4. AI draws curved shadow stroke via Catmull-Rom + pressure envelope.
    let draw_res = router
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "branch": "proposal/shadow-pass",
                "layer_id": shadow_id,
                "brush_preset": "pen",
                "radius": 10.0,
                "color": [0.3, 0.2, 0.5, 0.9],
                "keypoints": [[185.0, 190.0], [200.0, 200.0], [220.0, 210.0]],
                "envelope": { "kind": "TaperBoth", "min_end": 0.2 }
            }),
        )
        .unwrap();
    assert!(draw_res["dab_count"].as_u64().unwrap() > 0);

    // 5. AI queries coordinate (200, 200) -> hits Cel Shadow then BaseColor.
    let hits = router
        .dispatch(
            "scene_query_point",
            serde_json::json!({
                "branch": "proposal/shadow-pass",
                "x": 200,
                "y": 200
            }),
        )
        .unwrap();
    let hit_arr = hits.as_array().unwrap();
    assert_eq!(hit_arr.len(), 2);
    assert_eq!(hit_arr[0]["name"], "Cel Shadow");
    assert_eq!(hit_arr[1]["name"], "BaseColor");

    // 6. AI captures ROI view with debug coordinate grid.
    let cap_plain = router
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({
                "branch": "proposal/shadow-pass",
                "roi": { "x": 160, "y": 160, "width": 80, "height": 80 }
            }),
        )
        .unwrap();
    let cap_grid = router
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({
                "branch": "proposal/shadow-pass",
                "roi": { "x": 160, "y": 160, "width": 80, "height": 80 },
                "grid_step_px": 16
            }),
        )
        .unwrap();
    assert_eq!(cap_grid["rgba_byte_len"], 80 * 80 * 4);
    assert_ne!(cap_plain["content_hash"], cap_grid["content_hash"]);

    // Main is still untouched before commit!
    assert_eq!(router.store().snapshot("main").unwrap().nodes.len(), 2);

    // 7. Human accepts proposal -> merged atomically into main.
    router
        .dispatch(
            "proposal_commit",
            serde_json::json!({
                "proposal_id": "shadow-pass",
                "strategy": "FailOnConflict"
            }),
        )
        .unwrap();
    assert_eq!(router.store().snapshot("main").unwrap().nodes.len(), 3);

    // 8. Single Ctrl+Z undo reverts the entire accepted proposal cleanly.
    router.store_mut().undo("main").unwrap();
    assert_eq!(router.store().snapshot("main").unwrap().nodes.len(), 2);
}

#[test]
fn proposal_discard_reclaims_orphaned_tiles() {
    let store = DocumentStore::new(512, 512, ColorProfile::default());
    let mut router = McpToolRouter::new(store);

    router
        .dispatch(
            "proposal_begin",
            serde_json::json!({
                "proposal_id": "temp-sketch",
                "title": "Throwaway"
            }),
        )
        .unwrap();
    let created = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "proposal/temp-sketch",
                "action": "create",
                "name": "Temp",
                "kind": "vector"
            }),
        )
        .unwrap();
    let layer_id = created["node_id"].as_u64().unwrap();
    router
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "branch": "proposal/temp-sketch",
                "layer_id": layer_id,
                "brush_preset": "pen",
                "radius": 6.0,
                "color": [0.1, 0.1, 0.1, 1.0],
                "keypoints": [[20.0, 20.0], [100.0, 100.0]]
            }),
        )
        .unwrap();
    assert!(!router.store().pool().is_empty());

    let discarded = router
        .dispatch(
            "proposal_discard",
            serde_json::json!({ "proposal_id": "temp-sketch" }),
        )
        .unwrap();
    assert!(discarded["reclaimed_tiles"].as_u64().unwrap() >= 1);
    assert!(router.store().pool().is_empty());
}
