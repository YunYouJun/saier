use std::sync::Arc;

use saier_brush::{BrushDab, BrushPreset, DabGenerator, StrokePoint};
use saier_command::{
    AuthorKind, CommandError, DocumentStore, KernelCommand, LiveStrokeSession, MergeStrategy,
    NodeKind, TreeOp,
};
use saier_scene::{
    AdjustmentSpec, ColorGamut, ColorProfile, NodeContent, NodeId, SemanticMeta, SemanticRole,
    TileCoord,
};

fn setup_store_with_layer() -> (DocumentStore, NodeId) {
    let mut store = DocumentStore::new(
        8192,
        8192,
        ColorProfile::LinearRgba16 {
            gamut: ColorGamut::DisplayP3,
        },
    );
    let layer_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create LineArt layer",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: layer_id,
                parent: NodeId(0),
                index: None,
                name: "LineArt".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta {
                    role: SemanticRole::LineArt,
                    ..Default::default()
                },
            }),
        )
        .unwrap();
    (store, layer_id)
}

fn paint_dot(
    store: &mut DocumentStore,
    branch: &str,
    layer_id: NodeId,
    dab: BrushDab,
    erase: bool,
) {
    let snap = store.snapshot(branch).unwrap();
    let mut session = LiveStrokeSession::begin(&snap, layer_id, erase).unwrap();
    session.paint_dab(&snap, store.pool(), &dab);
    session
        .commit(store, branch, AuthorKind::Human, "pen", 1)
        .unwrap();
}

fn dot(x: f32, y: f32, radius: f32, color: [f32; 4]) -> BrushDab {
    BrushDab {
        x,
        y,
        radius,
        opacity: color[3],
        hardness: 0.9,
        color,
        ..BrushDab::default()
    }
}

#[test]
fn eight_k_cow_snapshot_isolation_and_sparse_erase() {
    let (mut store, layer_id) = setup_store_with_layer();
    let bg_layer = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create Background",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: bg_layer,
                parent: NodeId(0),
                index: Some(0),
                name: "Background".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta {
                    role: SemanticRole::Background,
                    ..Default::default()
                },
            }),
        )
        .unwrap();

    paint_dot(
        &mut store,
        "main",
        layer_id,
        dot(30.0, 30.0, 6.0, [1.0, 0.2, 0.2, 1.0]),
        false,
    );

    let frozen = store.snapshot("main").unwrap();
    let frozen_tiles_before = frozen.node(layer_id).unwrap().tiles().unwrap().len();
    assert_eq!(frozen_tiles_before, 1);

    // Paint a second stroke far away at (4000, 4000).
    paint_dot(
        &mut store,
        "main",
        layer_id,
        dot(4000.0, 4000.0, 10.0, [0.0, 0.5, 1.0, 1.0]),
        false,
    );

    let latest = store.snapshot("main").unwrap();
    // Frozen snapshot remains untouched (only 1 tile) while latest has 2 tiles.
    assert_eq!(frozen.node(layer_id).unwrap().tiles().unwrap().len(), 1);
    assert_eq!(latest.node(layer_id).unwrap().tiles().unwrap().len(), 2);
    // Unmodified background node Arc is structurally shared!
    assert!(Arc::ptr_eq(
        frozen.node(bg_layer).unwrap(),
        latest.node(bg_layer).unwrap()
    ));

    // Erase the (4000, 4000) dot completely -> sparse invariant drops the tile!
    paint_dot(
        &mut store,
        "main",
        layer_id,
        dot(4000.0, 4000.0, 24.0, [0.0, 0.0, 0.0, 1.0]),
        true,
    );
    let after_erase = store.snapshot("main").unwrap();
    assert_eq!(
        after_erase.node(layer_id).unwrap().tiles().unwrap().len(),
        1
    );
}

#[test]
fn instant_undo_redo_and_transaction_atomicity() {
    let (mut store, layer_id) = setup_store_with_layer();
    paint_dot(
        &mut store,
        "main",
        layer_id,
        dot(50.0, 50.0, 8.0, [0.2, 0.8, 0.3, 1.0]),
        false,
    );
    let after_dot = store.snapshot("main").unwrap();
    let tile_id_after_dot = after_dot
        .node(layer_id)
        .unwrap()
        .tiles()
        .unwrap()
        .get(&TileCoord { x: 0, y: 0 })
        .copied()
        .unwrap();

    // Multi-op transaction: create two layers in one step.
    let g_id = store.alloc_node_id();
    let c_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "AI Macro",
            AuthorKind::Agent {
                agent_id: "test".to_owned(),
            },
            KernelCommand::Transaction {
                label: "AI Macro".to_owned(),
                author: AuthorKind::Agent {
                    agent_id: "test".to_owned(),
                },
                commands: vec![
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: g_id,
                        parent: NodeId(0),
                        index: None,
                        name: "AI Group".to_owned(),
                        kind: NodeKind::Group,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: c_id,
                        parent: g_id,
                        index: None,
                        name: "AI Shadow".to_owned(),
                        kind: NodeKind::Vector,
                        semantic: SemanticMeta::default(),
                    }),
                ],
            },
        )
        .unwrap();
    assert_eq!(store.snapshot("main").unwrap().nodes.len(), 4);

    // Single undo removes the entire AI Macro transaction.
    store.undo("main").unwrap();
    let reverted = store.snapshot("main").unwrap();
    assert_eq!(reverted.nodes.len(), 2);
    assert_eq!(
        reverted
            .node(layer_id)
            .unwrap()
            .tiles()
            .unwrap()
            .get(&TileCoord { x: 0, y: 0 })
            .copied(),
        Some(tile_id_after_dot)
    );

    // Undo the dot, then Redo it back -> exact same TileId pointer!
    store.undo("main").unwrap();
    assert!(store
        .snapshot("main")
        .unwrap()
        .node(layer_id)
        .unwrap()
        .tiles()
        .unwrap()
        .is_empty());

    store.redo("main").unwrap();
    assert_eq!(
        store
            .snapshot("main")
            .unwrap()
            .node(layer_id)
            .unwrap()
            .tiles()
            .unwrap()
            .get(&TileCoord { x: 0, y: 0 })
            .copied(),
        Some(tile_id_after_dot)
    );
}

#[test]
fn mvcc_three_way_merge_disjoint_succeeds_and_conflict_forks_cleanly() {
    let (mut store, layer_id) = setup_store_with_layer();
    store.create_branch("proposal/ai-1", "main").unwrap();

    // Disjoint concurrent edit: human draws at (20, 20) [tile (0,0)], AI draws at (600, 600) [tile (2,2)].
    paint_dot(
        &mut store,
        "main",
        layer_id,
        dot(20.0, 20.0, 6.0, [1.0, 0.0, 0.0, 1.0]),
        false,
    );
    paint_dot(
        &mut store,
        "proposal/ai-1",
        layer_id,
        dot(600.0, 600.0, 6.0, [0.0, 0.0, 1.0, 1.0]),
        false,
    );

    let report = store
        .merge_proposal("proposal/ai-1", "main", MergeStrategy::FailOnConflict)
        .expect("disjoint tiles merge without conflict");
    assert_eq!(report.merged_tile_count, 1);
    store.discard_branch("proposal/ai-1").unwrap();

    let merged_snap = store.snapshot("main").unwrap();
    let tiles = merged_snap.node(layer_id).unwrap().tiles().unwrap();
    assert!(tiles.contains_key(&TileCoord { x: 0, y: 0 }));
    assert!(tiles.contains_key(&TileCoord { x: 2, y: 2 }));

    // Now test overlapping conflict on tile (0, 0).
    store.create_branch("proposal/ai-2", "main").unwrap();
    let human_snap = store.snapshot("main").unwrap();
    let mut human_sess = LiveStrokeSession::begin(&human_snap, layer_id, false).unwrap();
    let preset = BrushPreset::default_pen(5.0);
    let mut gen = DabGenerator::new();
    gen.begin_stroke();
    for dab in gen.add_point(
        &preset,
        [0.0, 1.0, 0.0, 1.0],
        StrokePoint {
            x: 80.0,
            y: 80.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
    ) {
        human_sess.paint_dab(&human_snap, store.pool(), &dab);
    }
    human_sess
        .commit(&mut store, "main", AuthorKind::Human, "pen", 1)
        .unwrap();

    paint_dot(
        &mut store,
        "proposal/ai-2",
        layer_id,
        dot(90.0, 90.0, 6.0, [1.0, 1.0, 0.0, 1.0]),
        false,
    );

    let err = store
        .merge_proposal("proposal/ai-2", "main", MergeStrategy::FailOnConflict)
        .unwrap_err();
    assert_eq!(
        err,
        CommandError::MergeConflict {
            layer_id,
            conflicting_tiles: vec![TileCoord { x: 0, y: 0 }],
        }
    );

    // ForkConflictingLayerToAiDraft preserves human strokes and creates an AiDraft sibling.
    let fork_report = store
        .merge_proposal(
            "proposal/ai-2",
            "main",
            MergeStrategy::ForkConflictingLayerToAiDraft,
        )
        .unwrap();
    assert_eq!(fork_report.forked_conflict_layers.len(), 1);
    let forked_id = fork_report.forked_conflict_layers[0];
    let final_snap = store.snapshot("main").unwrap();
    assert_eq!(
        final_snap.node(forked_id).unwrap().semantic.role,
        SemanticRole::AiDraft
    );

    // Test discard + GC reclaims orphaned proposal tiles while keeping main undo intact.
    store.create_branch("proposal/discard-me", "main").unwrap();
    paint_dot(
        &mut store,
        "proposal/discard-me",
        layer_id,
        dot(1500.0, 1500.0, 8.0, [1.0, 0.5, 0.0, 1.0]),
        false,
    );
    let pool_before_discard = store.pool().len();
    store.discard_branch("proposal/discard-me").unwrap();
    let reclaimed = store.gc_unreachable_tiles();
    assert_eq!(reclaimed, 1);
    assert_eq!(store.pool().len(), pool_before_discard - 1);

    // Main undo still works after GC!
    store.undo("main").unwrap();
}

#[test]
fn layer_mask_and_adjustment_commands_undo_redo_cleanly() {
    let (mut store, layer_id) = setup_store_with_layer();
    // Create an adjustment node under root
    let adj_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create Adjustment",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: adj_id,
                parent: NodeId(0),
                index: None,
                name: "HSL".to_owned(),
                kind: NodeKind::Adjustment(AdjustmentSpec::HueSaturation {
                    hue: 0.0,
                    saturation: 0.0,
                    lightness: 0.0,
                }),
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();

    store
        .commit(
            "main",
            "Update Adjustment",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::SetAdjustmentSpec {
                node_id: adj_id,
                spec: AdjustmentSpec::HueSaturation {
                    hue: 45.0,
                    saturation: 0.2,
                    lightness: 0.0,
                },
            }),
        )
        .unwrap();

    let snap_adj = store.snapshot("main").unwrap();
    assert!(matches!(
        snap_adj.node(adj_id).unwrap().content,
        NodeContent::Adjustment(AdjustmentSpec::HueSaturation { hue, .. }) if (hue - 45.0).abs() < 1e-4
    ));
    store.undo("main").unwrap();
    let snap_undo_adj = store.snapshot("main").unwrap();
    assert!(matches!(
        snap_undo_adj.node(adj_id).unwrap().content,
        NodeContent::Adjustment(AdjustmentSpec::HueSaturation { hue, .. }) if hue.abs() < 1e-4
    ));

    // Attach mask and paint onto mask via LiveStrokeSession::begin_mask
    store
        .commit(
            "main",
            "Enable mask",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::SetLayerMask {
                node_id: layer_id,
                enabled: true,
                clear_mask: false,
                init_fill_tiles: Some(Vec::new()),
            }),
        )
        .unwrap();

    let snap_m = store.snapshot("main").unwrap();
    let mut sess = LiveStrokeSession::begin_mask(&snap_m, layer_id, false).unwrap();
    assert!(sess.is_mask_mode());
    sess.paint_dab(&snap_m, store.pool(), &dot(40.0, 40.0, 8.0, [1.0; 4]));
    sess.commit(&mut store, "main", AuthorKind::Human, "mask", 1)
        .unwrap();

    let after_mask = store.snapshot("main").unwrap();
    assert!(!after_mask
        .node(layer_id)
        .unwrap()
        .mask_tiles
        .as_ref()
        .unwrap()
        .is_empty());

    store.undo("main").unwrap();
    assert!(store
        .snapshot("main")
        .unwrap()
        .node(layer_id)
        .unwrap()
        .mask_tiles
        .as_ref()
        .unwrap()
        .is_empty());
    store.redo("main").unwrap();
    assert!(!store
        .snapshot("main")
        .unwrap()
        .node(layer_id)
        .unwrap()
        .mask_tiles
        .as_ref()
        .unwrap()
        .is_empty());
}
