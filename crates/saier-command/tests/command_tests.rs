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

#[test]
fn squash_branch_commits_since_creates_single_undoable_transaction_and_notifies_once() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    struct CountingObserver(Arc<AtomicUsize>);
    impl saier_command::CommitObserver for CountingObserver {
        fn on_commit(
            &self,
            _branch: &str,
            _commit_id: saier_command::CommitId,
            _author: &AuthorKind,
            _snapshot: &saier_scene::DocumentSnapshot,
            _pool: &saier_scene::TilePool,
        ) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let (mut store, layer_id) = setup_store_with_layer();
    let count = Arc::new(AtomicUsize::new(0));
    store.add_observer(Arc::new(CountingObserver(Arc::clone(&count))));

    let base = store.head_commit_id("main").unwrap();
    store.set_observers_paused(true);
    paint_dot(
        &mut store,
        "main",
        layer_id,
        dot(30.0, 30.0, 5.0, [1.0, 0.0, 0.0, 1.0]),
        false,
    );
    paint_dot(
        &mut store,
        "main",
        layer_id,
        dot(60.0, 60.0, 5.0, [0.0, 1.0, 0.0, 1.0]),
        false,
    );
    paint_dot(
        &mut store,
        "main",
        layer_id,
        dot(90.0, 90.0, 5.0, [0.0, 0.0, 1.0, 1.0]),
        false,
    );
    assert_eq!(count.load(Ordering::SeqCst), 0);

    store.set_observers_paused(false);
    let (squashed_id, replaced) = store
        .squash_branch_commits_since("main", base, "Batch paint", AuthorKind::Human)
        .unwrap()
        .unwrap();
    assert_eq!(replaced.len(), 3);
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert!(matches!(
        store.commit_node(squashed_id).unwrap().command,
        KernelCommand::Transaction { ref commands, .. } if commands.len() == 3
    ));

    // One undo reverts back directly to `base`.
    let after_undo = store.undo("main").unwrap();
    assert_eq!(after_undo, base);

    // Test rollback_branch_to drops uncommitted batch work.
    paint_dot(
        &mut store,
        "main",
        layer_id,
        dot(40.0, 40.0, 5.0, [1.0; 4]),
        false,
    );
    assert_ne!(store.head_commit_id("main").unwrap(), base);
    store.rollback_branch_to("main", base).unwrap();
    assert_eq!(store.head_commit_id("main").unwrap(), base);
}

#[test]
fn squash_and_rollback_preserve_transitive_ancestors_on_shared_branch() {
    let (mut store, layer_id) = setup_store_with_layer();
    let commit_a = store.head_commit_id("main").unwrap();

    paint_dot(
        &mut store,
        "main",
        layer_id,
        dot(30.0, 30.0, 5.0, [1.0, 0.0, 0.0, 1.0]),
        false,
    );
    let commit_b = store.head_commit_id("main").unwrap();

    paint_dot(
        &mut store,
        "main",
        layer_id,
        dot(60.0, 60.0, 5.0, [0.0, 1.0, 0.0, 1.0]),
        false,
    );
    let commit_c = store.head_commit_id("main").unwrap();

    // Branch `feature` starts at C, sharing transitive ancestor B -> A.
    store.create_branch("feature", "main").unwrap();
    assert_eq!(store.head_commit_id("feature").unwrap(), commit_c);

    // Paint D on `main` and squash `main` since A (or rollback `main` to A);
    // first test squashing `main` since A while `feature` still points at C.
    paint_dot(
        &mut store,
        "main",
        layer_id,
        dot(90.0, 90.0, 5.0, [0.0, 0.0, 1.0, 1.0]),
        false,
    );
    let (_squashed, _replaced) = store
        .squash_branch_commits_since("main", commit_a, "Squash main", AuthorKind::Human)
        .unwrap()
        .unwrap();

    // `feature` must still be able to walk back C -> B -> A intact!
    assert_eq!(store.undo("feature").unwrap(), commit_b);
    assert_eq!(store.undo("feature").unwrap(), commit_a);

    // Re-advance `feature` back to C via redo, then roll `main` all the way back to A.
    assert_eq!(store.redo("feature").unwrap(), commit_b);
    assert_eq!(store.redo("feature").unwrap(), commit_c);

    store.rollback_branch_to("main", commit_a).unwrap();
    assert_eq!(store.head_commit_id("main").unwrap(), commit_a);

    // `feature` still retains C -> B -> A after `main`'s rollback.
    assert_eq!(store.undo("feature").unwrap(), commit_b);
    assert_eq!(store.undo("feature").unwrap(), commit_a);
}

#[test]
fn rollback_preserves_shared_chain_via_second_parent() {
    let (mut store, layer_id) = setup_store_with_layer();
    let commit_a = store.head_commit_id("main").unwrap();

    // Create `other` at A before advancing `main` so `other` diverges without sharing heads later.
    store.create_branch("other", "main").unwrap();
    paint_dot(
        &mut store,
        "other",
        layer_id,
        dot(140.0, 140.0, 5.0, [0.5, 0.5, 0.0, 1.0]),
        false,
    );

    paint_dot(
        &mut store,
        "main",
        layer_id,
        dot(20.0, 20.0, 5.0, [1.0, 0.0, 0.0, 1.0]),
        false,
    );
    let commit_b = store.head_commit_id("main").unwrap();

    paint_dot(
        &mut store,
        "main",
        layer_id,
        dot(50.0, 50.0, 5.0, [0.0, 1.0, 0.0, 1.0]),
        false,
    );
    let commit_c = store.head_commit_id("main").unwrap();

    // Branch `topic` starts at C and merges into `other` (`second_parent = Some(commit_c)`), then
    // `topic` is discarded so `commit_c` is referenced ONLY via `other`'s `second_parent` (no redo stack!).
    store.create_branch("topic", "main").unwrap();
    store
        .merge_proposal("topic", "other", MergeStrategy::PreferTarget)
        .unwrap();
    store.discard_branch("topic").unwrap();

    // Advance `main` to D (`A -> B -> C -> D`) and roll `main` back to A.
    paint_dot(
        &mut store,
        "main",
        layer_id,
        dot(90.0, 90.0, 5.0, [0.0, 0.0, 1.0, 1.0]),
        false,
    );
    let commit_d = store.head_commit_id("main").unwrap();
    store.rollback_branch_to("main", commit_a).unwrap();
    assert_eq!(store.head_commit_id("main").unwrap(), commit_a);

    // D is pruned, whereas multi-commit shared chain C -> B -> A stays intact solely via `second_parent`.
    assert!(store.commit_node(commit_d).is_none());
    assert!(store.commit_node(commit_c).is_some());
    assert!(store.commit_node(commit_b).is_some());
    assert!(store.commit_node(commit_a).is_some());
}

#[test]
fn rollback_preserves_shared_chain_via_redo_root() {
    let (mut store, layer_id) = setup_store_with_layer();
    let commit_a = store.head_commit_id("main").unwrap();

    paint_dot(
        &mut store,
        "main",
        layer_id,
        dot(20.0, 20.0, 5.0, [1.0, 0.0, 0.0, 1.0]),
        false,
    );
    let commit_b = store.head_commit_id("main").unwrap();

    paint_dot(
        &mut store,
        "main",
        layer_id,
        dot(50.0, 50.0, 5.0, [0.0, 1.0, 0.0, 1.0]),
        false,
    );
    let commit_c = store.head_commit_id("main").unwrap();

    // Branch `redo_branch` starts at C and undoes back to A so ONLY its redo stack anchors B and C (no merge second parent!).
    store.create_branch("redo_branch", "main").unwrap();
    assert_eq!(store.undo("redo_branch").unwrap(), commit_b);
    assert_eq!(store.undo("redo_branch").unwrap(), commit_a);

    // Advance `main` to D (`A -> B -> C -> D`) and roll `main` back to A.
    paint_dot(
        &mut store,
        "main",
        layer_id,
        dot(90.0, 90.0, 5.0, [0.0, 0.0, 1.0, 1.0]),
        false,
    );
    let commit_d = store.head_commit_id("main").unwrap();
    store.rollback_branch_to("main", commit_a).unwrap();
    assert_eq!(store.head_commit_id("main").unwrap(), commit_a);

    // D is pruned, whereas C -> B -> A stays intact solely via redo root and replays back to C.
    assert!(store.commit_node(commit_d).is_none());
    assert!(store.commit_node(commit_c).is_some());
    assert!(store.commit_node(commit_b).is_some());
    assert!(store.commit_node(commit_a).is_some());
    assert_eq!(store.redo("redo_branch").unwrap(), commit_b);
    assert_eq!(store.redo("redo_branch").unwrap(), commit_c);
}

#[test]
fn cyclic_reorder_rejected_and_group_delete_prefer_proposal_and_vector_prefer_target() {
    use saier_scene::{NodeContent, VectorStroke};
    use std::sync::Arc;

    // 1. Cyclic ReorderNode must return InvalidParent and never create a parent cycle.
    let mut store = DocumentStore::new(512, 512, ColorProfile::default());
    let grp_id = store.alloc_node_id();
    let sub_grp_id = store.alloc_node_id();
    let child_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create tree",
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: "Create tree".to_owned(),
                author: AuthorKind::Human,
                commands: vec![
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: grp_id,
                        parent: NodeId(0),
                        index: None,
                        name: "Grp".to_owned(),
                        kind: NodeKind::Group,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: sub_grp_id,
                        parent: grp_id,
                        index: None,
                        name: "SubGrp".to_owned(),
                        kind: NodeKind::Group,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: child_id,
                        parent: sub_grp_id,
                        index: None,
                        name: "Child".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                ],
            },
        )
        .unwrap();

    assert!(matches!(
        store.commit(
            "main",
            "Self cycle",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::ReorderNode {
                node_id: grp_id,
                new_parent: grp_id,
                new_index: 0,
            }),
        ),
        Err(saier_command::CommandError::InvalidParent(_))
    ));
    assert!(matches!(
        store.commit(
            "main",
            "Descendant cycle",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::ReorderNode {
                node_id: grp_id,
                new_parent: sub_grp_id,
                new_index: 0,
            }),
        ),
        Err(saier_command::CommandError::InvalidParent(_))
    ));

    // 2. PreferProposal deleting a populated group (grp + sub_grp + child) succeeds cleanly.
    store.create_branch("proposal/del_grp", "main").unwrap();
    store
        .commit(
            "proposal/del_grp",
            "Delete populated group",
            AuthorKind::Agent {
                agent_id: "ai".to_owned(),
            },
            KernelCommand::MutateSceneTree(TreeOp::DeleteNode { node_id: grp_id }),
        )
        .unwrap();
    // Mutate child on main to confirm PreferProposal deletes populated subtree anyway without NodeNotFound.
    paint_dot(
        &mut store,
        "main",
        child_id,
        dot(30.0, 30.0, 5.0, [1.0, 0.0, 0.0, 1.0]),
        false,
    );
    store
        .merge_proposal("proposal/del_grp", "main", MergeStrategy::PreferProposal)
        .unwrap();
    let post_del_snap = store.snapshot("main").unwrap();
    assert!(post_del_snap.node(grp_id).is_none());
    assert!(post_del_snap.node(sub_grp_id).is_none());
    assert!(post_del_snap.node(child_id).is_none());

    // 3. PreferTarget vector conflict does NOT append the rejected proposal stroke to node.strokes.
    use saier_command::{TileDelta, VectorOp};
    use saier_scene::{TileBuffer, VectorPoint};

    let vec_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create vec",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: vec_id,
                parent: NodeId(0),
                index: None,
                name: "Vec".to_owned(),
                kind: NodeKind::Vector,
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();
    store.create_branch("proposal/vec_pt", "main").unwrap();

    // Commit conflicting tile (0,0) on both main (red) and proposal (blue).
    let mut red_buf = TileBuffer::default();
    saier_brush::rasterize_dab_into_tile(
        &mut red_buf,
        TileCoord { x: 0, y: 0 },
        &dot(32.0, 32.0, 8.0, [1.0, 0.0, 0.0, 1.0]),
        false,
        false,
    );
    let red_tid = store.pool_mut().insert(red_buf).unwrap();
    let target_sid = store.alloc_stroke_id();
    store
        .commit(
            "main",
            "Target vector stroke",
            AuthorKind::Human,
            KernelCommand::MutateVectorStrokes {
                layer_id: vec_id,
                ops: vec![VectorOp::AddStroke(VectorStroke {
                    id: target_sid,
                    brush_preset_id: "pen".to_owned(),
                    color: [1.0, 0.0, 0.0, 1.0],
                    width: 16.0,
                    opacity: Some(1.0),
                    style: None,
                    points: Arc::new(vec![VectorPoint {
                        x: 32.0,
                        y: 32.0,
                        pressure: 1.0,
                        tilt_x: 0.0,
                        tilt_y: 0.0,
                        corner: false,
                        ..Default::default()
                    }]),
                })],
                tile_deltas: vec![TileDelta {
                    coord: TileCoord { x: 0, y: 0 },
                    before: None,
                    after: Some(red_tid),
                }],
            },
        )
        .unwrap();

    let mut blue_buf = TileBuffer::default();
    saier_brush::rasterize_dab_into_tile(
        &mut blue_buf,
        TileCoord { x: 0, y: 0 },
        &dot(40.0, 40.0, 8.0, [0.0, 0.0, 1.0, 1.0]),
        false,
        false,
    );
    let blue_tid = store.pool_mut().insert(blue_buf).unwrap();
    let prop_sid = store.alloc_stroke_id();
    store
        .commit(
            "proposal/vec_pt",
            "Proposal vector stroke",
            AuthorKind::Agent {
                agent_id: "ai".to_owned(),
            },
            KernelCommand::MutateVectorStrokes {
                layer_id: vec_id,
                ops: vec![VectorOp::AddStroke(VectorStroke {
                    id: prop_sid,
                    brush_preset_id: "pen".to_owned(),
                    color: [0.0, 0.0, 1.0, 1.0],
                    width: 16.0,
                    opacity: Some(1.0),
                    style: None,
                    points: Arc::new(vec![VectorPoint {
                        x: 40.0,
                        y: 40.0,
                        pressure: 1.0,
                        tilt_x: 0.0,
                        tilt_y: 0.0,
                        corner: false,
                        ..Default::default()
                    }]),
                })],
                tile_deltas: vec![TileDelta {
                    coord: TileCoord { x: 0, y: 0 },
                    before: None,
                    after: Some(blue_tid),
                }],
            },
        )
        .unwrap();

    store
        .merge_proposal("proposal/vec_pt", "main", MergeStrategy::PreferTarget)
        .unwrap();
    let final_snap = store.snapshot("main").unwrap();
    match &final_snap.node(vec_id).unwrap().content {
        NodeContent::Vector { strokes, .. } => {
            assert_eq!(
                strokes.len(),
                1,
                "rejected proposal stroke must not be appended"
            );
            assert_eq!(strokes[0].id, target_sid);
        }
        other => panic!("expected vector content, got {other:?}"),
    }
}

#[test]
fn prefer_proposal_group_delete_preserves_reparented_child_and_mixed_tile_report() {
    use saier_command::{TileDelta, VectorOp};
    use saier_scene::{TileBuffer, VectorPoint, VectorStroke};

    // 1. Reparenting a child out of a group and deleting the group on proposal preserves the child on merge.
    let mut store = DocumentStore::new(512, 512, ColorProfile::default());
    let grp_id = store.alloc_node_id();
    let child_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create group+child",
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: "Create group+child".to_owned(),
                author: AuthorKind::Human,
                commands: vec![
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: grp_id,
                        parent: NodeId(0),
                        index: None,
                        name: "Grp".to_owned(),
                        kind: NodeKind::Group,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: child_id,
                        parent: grp_id,
                        index: None,
                        name: "KeptChild".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                ],
            },
        )
        .unwrap();
    paint_dot(
        &mut store,
        "main",
        child_id,
        dot(32.0, 32.0, 8.0, [1.0, 0.0, 0.0, 1.0]),
        false,
    );

    store.create_branch("proposal/rescue", "main").unwrap();
    store
        .commit(
            "proposal/rescue",
            "Move child out and delete group",
            AuthorKind::Agent {
                agent_id: "ai".to_owned(),
            },
            KernelCommand::Transaction {
                label: "Rescue child".to_owned(),
                author: AuthorKind::Agent {
                    agent_id: "ai".to_owned(),
                },
                commands: vec![
                    KernelCommand::MutateSceneTree(TreeOp::ReorderNode {
                        node_id: child_id,
                        new_parent: NodeId(0),
                        new_index: 0,
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::DeleteNode { node_id: grp_id }),
                ],
            },
        )
        .unwrap();

    store
        .merge_proposal("proposal/rescue", "main", MergeStrategy::PreferProposal)
        .unwrap();
    let merged = store.snapshot("main").unwrap();
    assert!(merged.node(grp_id).is_none());
    let kept = merged
        .node(child_id)
        .expect("reparented child must survive group deletion");
    assert_eq!(kept.parent, Some(NodeId(0)));

    // 2. PreferTarget mixed-tile vector merge does NOT mark accepted tile (1,0) in skipped_conflict_tiles.
    let vec_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create vec",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: vec_id,
                parent: NodeId(0),
                index: None,
                name: "Vec".to_owned(),
                kind: NodeKind::Vector,
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();
    store.create_branch("proposal/mixed_vec", "main").unwrap();

    // Target paints tile (0,0).
    let mut t_buf = TileBuffer::default();
    saier_brush::rasterize_dab_into_tile(
        &mut t_buf,
        TileCoord { x: 0, y: 0 },
        &dot(100.0, 64.0, 8.0, [1.0, 0.0, 0.0, 1.0]),
        false,
        false,
    );
    let t_tid = store.pool_mut().insert(t_buf).unwrap();
    let t_sid = store.alloc_stroke_id();
    store
        .commit(
            "main",
            "Target stroke",
            AuthorKind::Human,
            KernelCommand::MutateVectorStrokes {
                layer_id: vec_id,
                ops: vec![VectorOp::AddStroke(VectorStroke {
                    id: t_sid,
                    brush_preset_id: "pen".to_owned(),
                    color: [1.0, 0.0, 0.0, 1.0],
                    width: 16.0,
                    opacity: Some(1.0),
                    style: None,
                    points: Arc::new(vec![VectorPoint {
                        x: 100.0,
                        y: 64.0,
                        pressure: 1.0,
                        tilt_x: 0.0,
                        tilt_y: 0.0,
                        corner: false,
                        ..Default::default()
                    }]),
                })],
                tile_deltas: vec![TileDelta {
                    coord: TileCoord { x: 0, y: 0 },
                    before: None,
                    after: Some(t_tid),
                }],
            },
        )
        .unwrap();

    // Proposal adds rejected stroke spanning (0,0)+(1,0) AND accepted stroke in (1,0).
    let mut p0 = TileBuffer::default();
    let mut p1 = TileBuffer::default();
    saier_brush::rasterize_dab_into_tile(
        &mut p0,
        TileCoord { x: 0, y: 0 },
        &dot(200.0, 64.0, 8.0, [0.0, 0.0, 1.0, 1.0]),
        false,
        false,
    );
    saier_brush::rasterize_dab_into_tile(
        &mut p1,
        TileCoord { x: 1, y: 0 },
        &dot(300.0, 64.0, 8.0, [0.0, 0.0, 1.0, 1.0]),
        false,
        false,
    );
    saier_brush::rasterize_dab_into_tile(
        &mut p1,
        TileCoord { x: 1, y: 0 },
        &dot(360.0, 128.0, 8.0, [0.0, 1.0, 0.0, 1.0]),
        false,
        false,
    );
    let p0_tid = store.pool_mut().insert(p0).unwrap();
    let p1_tid = store.pool_mut().insert(p1).unwrap();
    let rej_sid = store.alloc_stroke_id();
    let acc_sid = store.alloc_stroke_id();
    store
        .commit(
            "proposal/mixed_vec",
            "Proposal mixed strokes",
            AuthorKind::Agent {
                agent_id: "ai".to_owned(),
            },
            KernelCommand::MutateVectorStrokes {
                layer_id: vec_id,
                ops: vec![
                    VectorOp::AddStroke(VectorStroke {
                        id: rej_sid,
                        brush_preset_id: "pen".to_owned(),
                        color: [0.0, 0.0, 1.0, 1.0],
                        width: 16.0,
                        opacity: Some(1.0),
                        style: None,
                        points: Arc::new(vec![
                            VectorPoint {
                                x: 200.0,
                                y: 64.0,
                                pressure: 1.0,
                                tilt_x: 0.0,
                                tilt_y: 0.0,
                                corner: false,
                                ..Default::default()
                            },
                            VectorPoint {
                                x: 300.0,
                                y: 64.0,
                                pressure: 1.0,
                                tilt_x: 0.0,
                                tilt_y: 0.0,
                                corner: false,
                                ..Default::default()
                            },
                        ]),
                    }),
                    VectorOp::AddStroke(VectorStroke {
                        id: acc_sid,
                        brush_preset_id: "pen".to_owned(),
                        color: [0.0, 1.0, 0.0, 1.0],
                        width: 16.0,
                        opacity: Some(1.0),
                        style: None,
                        points: Arc::new(vec![VectorPoint {
                            x: 360.0,
                            y: 128.0,
                            pressure: 1.0,
                            tilt_x: 0.0,
                            tilt_y: 0.0,
                            corner: false,
                            ..Default::default()
                        }]),
                    }),
                ],
                tile_deltas: vec![
                    TileDelta {
                        coord: TileCoord { x: 0, y: 0 },
                        before: None,
                        after: Some(p0_tid),
                    },
                    TileDelta {
                        coord: TileCoord { x: 1, y: 0 },
                        before: None,
                        after: Some(p1_tid),
                    },
                ],
            },
        )
        .unwrap();

    let report = store
        .merge_proposal("proposal/mixed_vec", "main", MergeStrategy::PreferTarget)
        .unwrap();
    assert!(
        !report
            .skipped_conflict_tiles
            .contains(&(vec_id, TileCoord { x: 1, y: 0 })),
        "mixed tile (1,0) with accepted stroke must not be marked skipped: {:?}",
        report.skipped_conflict_tiles
    );
    assert!(report
        .skipped_conflict_tiles
        .contains(&(vec_id, TileCoord { x: 0, y: 0 })));
}

#[test]
fn prefer_proposal_reparented_subgroup_still_deletes_deleted_grandchild_and_preserves_vector_hardness(
) {
    use saier_brush::{
        preset_for_vector_stroke, rasterize_dab_into_tile, DabGenerator, StrokePoint,
    };
    use saier_command::{TileDelta, VectorOp};
    use saier_scene::{TileBuffer, VectorPoint, VectorStroke, VectorStrokeStyle};

    // 1. Move Subgroup out of ParentGroup, delete PaintedChild inside Subgroup, and delete ParentGroup.
    let mut store = DocumentStore::new(512, 512, ColorProfile::default());
    let parent_grp = store.alloc_node_id();
    let sub_grp = store.alloc_node_id();
    let child_layer = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create nested hierarchy",
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: "Create nested hierarchy".to_owned(),
                author: AuthorKind::Human,
                commands: vec![
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: parent_grp,
                        parent: NodeId(0),
                        index: None,
                        name: "ParentGroup".to_owned(),
                        kind: NodeKind::Group,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: sub_grp,
                        parent: parent_grp,
                        index: None,
                        name: "SubGroup".to_owned(),
                        kind: NodeKind::Group,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: child_layer,
                        parent: sub_grp,
                        index: None,
                        name: "PaintedChild".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                ],
            },
        )
        .unwrap();
    paint_dot(
        &mut store,
        "main",
        child_layer,
        dot(32.0, 32.0, 8.0, [1.0, 0.0, 0.0, 1.0]),
        false,
    );

    store
        .create_branch("proposal/reparent_del", "main")
        .unwrap();
    store
        .commit(
            "proposal/reparent_del",
            "Move subgroup out, delete child and parent group",
            AuthorKind::Agent {
                agent_id: "ai".to_owned(),
            },
            KernelCommand::Transaction {
                label: "Rescue subgroup, prune child & parent".to_owned(),
                author: AuthorKind::Agent {
                    agent_id: "ai".to_owned(),
                },
                commands: vec![
                    KernelCommand::MutateSceneTree(TreeOp::ReorderNode {
                        node_id: sub_grp,
                        new_parent: NodeId(0),
                        new_index: 0,
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::DeleteNode {
                        node_id: child_layer,
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::DeleteNode {
                        node_id: parent_grp,
                    }),
                ],
            },
        )
        .unwrap();

    store
        .merge_proposal(
            "proposal/reparent_del",
            "main",
            MergeStrategy::PreferProposal,
        )
        .unwrap();
    let merged = store.snapshot("main").unwrap();
    assert!(merged.node(parent_grp).is_none());
    let kept_sub = merged
        .node(sub_grp)
        .expect("reparented subgroup must survive parent deletion");
    assert_eq!(kept_sub.parent, Some(NodeId(0)));
    assert!(
        merged.node(child_layer).is_none(),
        "deleted grandchild inside reparented subgroup must stay deleted after merge"
    );

    // 2. PreferTarget mixed-tile vector rebuild preserves per-stroke hardness override.
    let vec_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create vec",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: vec_id,
                parent: NodeId(0),
                index: None,
                name: "VecHardness".to_owned(),
                kind: NodeKind::Vector,
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();
    store.create_branch("proposal/hard_vec", "main").unwrap();

    let t_sid = store.alloc_stroke_id();
    let mut t_buf = TileBuffer::default();
    rasterize_dab_into_tile(
        &mut t_buf,
        TileCoord { x: 0, y: 0 },
        &dot(100.0, 64.0, 8.0, [1.0, 0.0, 0.0, 1.0]),
        false,
        false,
    );
    let t_tid = store.pool_mut().insert(t_buf).unwrap();
    store
        .commit(
            "main",
            "Target stroke",
            AuthorKind::Human,
            KernelCommand::MutateVectorStrokes {
                layer_id: vec_id,
                ops: vec![VectorOp::AddStroke(VectorStroke {
                    id: t_sid,
                    brush_preset_id: "pen".to_owned(),
                    color: [1.0, 0.0, 0.0, 1.0],
                    width: 16.0,
                    opacity: Some(1.0),
                    style: None,
                    points: Arc::new(vec![VectorPoint {
                        x: 100.0,
                        y: 64.0,
                        pressure: 1.0,
                        tilt_x: 0.0,
                        tilt_y: 0.0,
                        corner: false,
                        ..Default::default()
                    }]),
                })],
                tile_deltas: vec![TileDelta {
                    coord: TileCoord { x: 0, y: 0 },
                    before: None,
                    after: Some(t_tid),
                }],
            },
        )
        .unwrap();

    let soft_stroke = VectorStroke {
        id: store.alloc_stroke_id(),
        brush_preset_id: "pen".to_owned(),
        color: [0.0, 1.0, 0.0, 1.0],
        width: 32.0,
        opacity: Some(1.0),
        style: Some(VectorStrokeStyle {
            hardness: Some(0.0),
            ..Default::default()
        }),
        points: Arc::new(vec![VectorPoint {
            x: 340.0,
            y: 120.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            corner: false,
            ..Default::default()
        }]),
    };
    let mut expected_soft_tile = TileBuffer::default();
    let soft_preset = preset_for_vector_stroke(&soft_stroke);
    let mut dg = DabGenerator::new();
    dg.begin_stroke();
    let sp = StrokePoint {
        x: 340.0,
        y: 120.0,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms: 0.0,
    };
    for dab in dg
        .add_point(&soft_preset, soft_stroke.color, sp)
        .into_iter()
        .chain(dg.finish_stroke(&soft_preset, soft_stroke.color))
    {
        rasterize_dab_into_tile(
            &mut expected_soft_tile,
            TileCoord { x: 1, y: 0 },
            &dab,
            false,
            false,
        );
    }

    let mut p0 = TileBuffer::default();
    rasterize_dab_into_tile(
        &mut p0,
        TileCoord { x: 0, y: 0 },
        &dot(200.0, 64.0, 8.0, [0.0, 0.0, 1.0, 1.0]),
        false,
        false,
    );
    let mut p1 = expected_soft_tile.clone();
    rasterize_dab_into_tile(
        &mut p1,
        TileCoord { x: 1, y: 0 },
        &dot(300.0, 64.0, 8.0, [0.0, 0.0, 1.0, 1.0]),
        false,
        false,
    );
    let p0_tid = store.pool_mut().insert(p0).unwrap();
    let p1_tid = store.pool_mut().insert(p1).unwrap();
    let rej_sid = store.alloc_stroke_id();
    store
        .commit(
            "proposal/hard_vec",
            "Proposal soft + rejected strokes",
            AuthorKind::Agent {
                agent_id: "ai".to_owned(),
            },
            KernelCommand::MutateVectorStrokes {
                layer_id: vec_id,
                ops: vec![
                    VectorOp::AddStroke(VectorStroke {
                        id: rej_sid,
                        brush_preset_id: "pen".to_owned(),
                        color: [0.0, 0.0, 1.0, 1.0],
                        width: 16.0,
                        opacity: Some(1.0),
                        style: None,
                        points: Arc::new(vec![
                            VectorPoint {
                                x: 200.0,
                                y: 64.0,
                                pressure: 1.0,
                                tilt_x: 0.0,
                                tilt_y: 0.0,
                                corner: false,
                                ..Default::default()
                            },
                            VectorPoint {
                                x: 300.0,
                                y: 64.0,
                                pressure: 1.0,
                                tilt_x: 0.0,
                                tilt_y: 0.0,
                                corner: false,
                                ..Default::default()
                            },
                        ]),
                    }),
                    VectorOp::AddStroke(soft_stroke),
                ],
                tile_deltas: vec![
                    TileDelta {
                        coord: TileCoord { x: 0, y: 0 },
                        before: None,
                        after: Some(p0_tid),
                    },
                    TileDelta {
                        coord: TileCoord { x: 1, y: 0 },
                        before: None,
                        after: Some(p1_tid),
                    },
                ],
            },
        )
        .unwrap();

    store
        .merge_proposal("proposal/hard_vec", "main", MergeStrategy::PreferTarget)
        .unwrap();
    let final_snap = store.snapshot("main").unwrap();
    let final_tile = final_snap
        .node(vec_id)
        .unwrap()
        .tiles()
        .unwrap()
        .get(&TileCoord { x: 1, y: 0 })
        .and_then(|tid| store.pool().get(*tid))
        .unwrap();
    let px_idx = 120usize * (saier_scene::TILE_SIZE as usize) + (340usize - 256usize + 10usize);
    assert_eq!(
        final_tile.as_pixels()[px_idx],
        expected_soft_tile.as_pixels()[px_idx],
        "mixed-tile vector rebuild must preserve hardness override"
    );
}

#[test]
fn squash_and_rollback_reclaim_tiles_while_snapshot_redo_survives_rollback() {
    let (mut store, layer_id) = setup_store_with_layer();
    let base_id = store.head_commit_id("main").unwrap();

    // Paint several overlapping dabs at the same coordinate so each commit allocates a new COW tile.
    for i in 0..5 {
        let c = 0.2 * ((i + 1) as f32);
        paint_dot(
            &mut store,
            "main",
            layer_id,
            dot(32.0, 32.0, 8.0, [c, 0.3, 0.5, 1.0]),
            false,
        );
    }
    assert_eq!(store.pool().len(), 5);

    // Squashing intermediate commits immediately frees the 4 intermediate tiles.
    store
        .squash_branch_commits_since("main", base_id, "Batch", AuthorKind::Human)
        .unwrap();
    assert_eq!(store.pool().len(), 1);

    // Undo one commit, snapshot the redo stack, perform a trial commit + rollback, then restore
    // the redo stack: redo() and snapshot() must still succeed without missing commits/tiles.
    paint_dot(
        &mut store,
        "main",
        layer_id,
        dot(32.0, 32.0, 8.0, [0.9, 0.1, 0.1, 1.0]),
        false,
    );
    let before_undo_head = store.head_commit_id("main").unwrap();
    store.undo("main").unwrap();
    let redo_anchor = store.head_commit_id("main").unwrap();
    let saved_redo = store.snapshot_redo_stack("main");
    assert_eq!(saved_redo, vec![before_undo_head]);

    paint_dot(
        &mut store,
        "main",
        layer_id,
        dot(32.0, 32.0, 8.0, [0.1, 0.9, 0.1, 1.0]),
        false,
    );
    store.rollback_branch_to("main", redo_anchor).unwrap();
    store.restore_redo_stack("main", saved_redo);
    assert_eq!(store.redo("main").unwrap(), before_undo_head);
    assert!(store.snapshot("main").is_ok());

    // Rolling back without a saved redo stack removes unreachable commits and reclaims their tiles.
    store.rollback_branch_to("main", base_id).unwrap();
    assert_eq!(store.pool().len(), 0);
}

#[test]
fn codex_three_way_merge_edits_existing_text_and_ruler_layers() {
    use saier_command::TileDelta;
    use saier_scene::{NodeContent, RulerLayerKind, RulerLayerSpec, TextLayerSpec, TileBuffer};

    let mut store = DocumentStore::new(128, 128, ColorProfile::default());
    let text_id = store.alloc_node_id();
    let ruler_id = store.alloc_node_id();
    let mut t1 = TileBuffer::new_empty();
    t1.set_pixel(4, 4, [65535, 0, 0, 65535]);
    let tid1 = store.pool_mut().insert(t1).unwrap();
    let base_text = TextLayerSpec::default();
    let base_ruler = RulerLayerSpec::default();

    store
        .commit(
            "main",
            "Create text + ruler",
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: "init".to_owned(),
                author: AuthorKind::Human,
                commands: vec![
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: text_id,
                        parent: NodeId(0),
                        index: None,
                        name: "Text".to_owned(),
                        kind: NodeKind::Text(base_text.clone()),
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::SetTextSpec {
                        node_id: text_id,
                        spec: base_text.clone(),
                        tile_deltas: vec![TileDelta {
                            coord: TileCoord { x: 0, y: 0 },
                            before: None,
                            after: Some(tid1),
                        }],
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: ruler_id,
                        parent: NodeId(0),
                        index: None,
                        name: "Ruler".to_owned(),
                        kind: NodeKind::Ruler(base_ruler.clone()),
                        semantic: SemanticMeta::default(),
                    }),
                ],
            },
        )
        .unwrap();

    store.create_branch("proposal/text_ruler", "main").unwrap();
    let mut edited_text = base_text;
    edited_text.text = "Merged".to_owned();
    let mut t2 = TileBuffer::new_empty();
    t2.set_pixel(12, 12, [0, 65535, 0, 65535]);
    let tid2 = store.pool_mut().insert(t2).unwrap();
    let mut edited_ruler = base_ruler;
    edited_ruler.kind = RulerLayerKind::Perspective3P;

    store
        .commit(
            "proposal/text_ruler",
            "Edit text & ruler",
            AuthorKind::Agent {
                agent_id: "ai".to_owned(),
            },
            KernelCommand::Transaction {
                label: "edit".to_owned(),
                author: AuthorKind::Agent {
                    agent_id: "ai".to_owned(),
                },
                commands: vec![
                    KernelCommand::MutateSceneTree(TreeOp::SetTextSpec {
                        node_id: text_id,
                        spec: edited_text,
                        tile_deltas: vec![TileDelta {
                            coord: TileCoord { x: 0, y: 0 },
                            before: Some(tid1),
                            after: Some(tid2),
                        }],
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::SetRulerSpec {
                        node_id: ruler_id,
                        spec: edited_ruler,
                    }),
                ],
            },
        )
        .unwrap();

    store
        .merge_proposal("proposal/text_ruler", "main", MergeStrategy::PreferTarget)
        .unwrap();
    let snap = store.snapshot("main").unwrap();
    assert!(matches!(
        &snap.node(text_id).unwrap().content,
        NodeContent::Text { spec, cached_tiles }
            if spec.text == "Merged" && cached_tiles.get(&TileCoord { x: 0, y: 0 }) == Some(&tid2)
    ));
    assert!(matches!(
        &snap.node(ruler_id).unwrap().content,
        NodeContent::Ruler(spec) if spec.kind == RulerLayerKind::Perspective3P
    ));
}

#[test]
fn codex2_paper_texture_patch_json_roundtrip_distinguishes_omit_and_clear() {
    use saier_command::NodePropsPatch;
    use saier_scene::LayerPaperTexture;

    let mut store = DocumentStore::new(64, 64, ColorProfile::default());
    let layer_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create raster layer",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: layer_id,
                parent: NodeId(0),
                index: None,
                name: "Tex".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();

    let tex = LayerPaperTexture {
        kind: "watercolor".to_owned(),
        scale: 1.5,
        strength: 0.7,
    };
    let set_cmd = KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
        node_id: layer_id,
        patch: NodePropsPatch {
            paper_texture: Some(Some(tex.clone())),
            ..Default::default()
        },
    });
    let set_json = serde_json::to_string(&set_cmd).unwrap();
    let set_rt: KernelCommand = serde_json::from_str(&set_json).unwrap();
    store
        .commit("main", "Set tex", AuthorKind::Human, set_rt)
        .unwrap();
    assert_eq!(
        store
            .snapshot("main")
            .unwrap()
            .node(layer_id)
            .unwrap()
            .paper_texture,
        Some(tex)
    );

    // Omitted field (`None`) must round-trip as `None` and keep texture intact.
    let omit_cmd = KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
        node_id: layer_id,
        patch: NodePropsPatch {
            opacity: Some(0.8),
            paper_texture: None,
            ..Default::default()
        },
    });
    let omit_json = serde_json::to_string(&omit_cmd).unwrap();
    let omit_rt: KernelCommand = serde_json::from_str(&omit_json).unwrap();
    store
        .commit("main", "Omit tex", AuthorKind::Human, omit_rt)
        .unwrap();
    assert!(store
        .snapshot("main")
        .unwrap()
        .node(layer_id)
        .unwrap()
        .paper_texture
        .is_some());

    // Explicit clear (`Some(None)`) must serialize with null and deserialize as `Some(None)` to clear.
    let clear_cmd = KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
        node_id: layer_id,
        patch: NodePropsPatch {
            paper_texture: Some(None),
            ..Default::default()
        },
    });
    let clear_json = serde_json::to_string(&clear_cmd).unwrap();
    let clear_rt: KernelCommand = serde_json::from_str(&clear_json).unwrap();
    assert_eq!(clear_rt, clear_cmd);
    store
        .commit("main", "Clear tex", AuthorKind::Human, clear_rt)
        .unwrap();
    assert_eq!(
        store
            .snapshot("main")
            .unwrap()
            .node(layer_id)
            .unwrap()
            .paper_texture,
        None
    );
}

#[test]
fn giant_10000x10000_52_layers_105_step_undo_stays_within_tile_budget() {
    use saier_scene::{TilePoolBudget, TILE_CPU_BYTES};

    let mut store = DocumentStore::new(10_000, 10_000, ColorProfile::default());
    store.set_tile_pool_budget(TilePoolBudget {
        max_cpu_resident_bytes: TILE_CPU_BYTES * 24, // 12 MiB hot cap
        max_compressed_bytes: 512 * 1024,            // 512 KiB LZ4 RAM cap -> disk spill
        enable_disk_spill: true,
    });

    let mut layer_ids = Vec::with_capacity(52);
    for idx in 0..52usize {
        let lid = store.alloc_node_id();
        store
            .commit(
                "main",
                format!("Layer {idx}"),
                AuthorKind::Human,
                KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                    id: lid,
                    parent: NodeId(0),
                    index: None,
                    name: format!("Layer {idx}"),
                    kind: NodeKind::Raster,
                    semantic: SemanticMeta::default(),
                }),
            )
            .unwrap();
        layer_ids.push(lid);
    }

    // Paint 105 steps across 12 tile slots while creating all 52 layers: head stays within the 12 MiB
    // pinned budget while ~93 superseded historical undo tiles compress (LZ4) and spill to disk.
    let mut checkpoints = Vec::with_capacity(105);
    for step in 0..105usize {
        let slot = step % 12;
        let layer_id = layer_ids[slot];
        let tx = ((slot * 3) % 39) as f32;
        let ty = ((slot * 5) % 39) as f32;
        let px = tx * 256.0 + 32.0 + ((step % 4) as f32) * 2.0;
        let py = ty * 256.0 + 32.0;
        let c = 0.2 + ((step % 5) as f32) * 0.15;
        paint_dot(
            &mut store,
            "main",
            layer_id,
            dot(px, py, 12.0, [c, 0.35, 0.75, 1.0]),
            false,
        );
        checkpoints.push((step, layer_id, px as u32, py as u32));
    }

    let stats_mid = store.tile_pool_stats();
    assert!(
        stats_mid.cpu_resident_bytes <= TILE_CPU_BYTES * 24,
        "cpu_resident_bytes={} exceeded 12 MiB cap",
        stats_mid.cpu_resident_bytes
    );
    assert!(
        stats_mid.compressed_bytes <= 512 * 1024,
        "compressed_bytes={} exceeded 512 KiB cap",
        stats_mid.compressed_bytes
    );
    assert!(stats_mid.compress_count > 0);

    // Undo 50 steps and read pixels from earlier historical tiles -> forces transparent page-in.
    for _ in 0..50 {
        store.undo("main").unwrap();
    }
    let snap_after_undo = store.snapshot("main").unwrap();
    let (sample_step, sample_layer, sample_px, sample_py) = checkpoints[40];
    let _ = sample_step;
    let rgba_undo = saier_scene::composite_roi(
        &snap_after_undo,
        store.pool(),
        saier_scene::RectU32::new(sample_px, sample_py, 1, 1),
    );
    assert!(
        rgba_undo[3] > 200,
        "step 40 pixel on layer {} at ({sample_px},{sample_py}) must restore intact after undo",
        sample_layer.0
    );

    // Redo 25 steps and ensure all tiles stay intact and bounded.
    for _ in 0..25 {
        store.redo("main").unwrap();
    }
    let snap_after_redo = store.snapshot("main").unwrap();
    let (_, redo_layer, redo_px, redo_py) = checkpoints[70];
    let rgba_redo = saier_scene::composite_roi(
        &snap_after_redo,
        store.pool(),
        saier_scene::RectU32::new(redo_px, redo_py, 1, 1),
    );
    assert!(
        rgba_redo[3] > 200,
        "step 70 pixel on layer {} must restore intact after redo",
        redo_layer.0
    );

    let final_stats = store.tile_pool_stats();
    assert!(
        final_stats.page_in_from_lz4_count + final_stats.page_in_from_disk_count > 0,
        "expected transparent demand page-in during undo/redo"
    );
}

#[test]
fn patch_layer_media_tiles_and_impasto_lighting_undo_redo_prune_and_gc() {
    use saier_command::TileDelta;
    use saier_scene::{
        f32_to_u16, ImpastoLighting, TileBuffer, MEDIA_CH_HEIGHT, MEDIA_CH_PRESENCE,
    };

    let (mut store, layer_id) = setup_store_with_layer();
    assert_eq!(
        store.snapshot("main").unwrap().impasto_lighting,
        ImpastoLighting::default()
    );
    assert!(store
        .snapshot("main")
        .unwrap()
        .node(layer_id)
        .unwrap()
        .media_tiles
        .is_none());

    // 1. SetImpastoLighting commit, undo, redo.
    let custom_lighting = ImpastoLighting {
        enabled: true,
        azimuth_deg: 135.0,
        elevation_deg: 55.0,
        strength: 2.2,
        specular: 1.1,
    };
    store
        .commit(
            "main",
            "Set impasto lighting",
            AuthorKind::Human,
            KernelCommand::SetImpastoLighting {
                lighting: custom_lighting,
            },
        )
        .unwrap();
    assert_eq!(
        store.snapshot("main").unwrap().impasto_lighting,
        custom_lighting
    );
    store.undo("main").unwrap();
    assert_eq!(
        store.snapshot("main").unwrap().impasto_lighting,
        ImpastoLighting::default()
    );
    store.redo("main").unwrap();
    assert_eq!(
        store.snapshot("main").unwrap().impasto_lighting,
        custom_lighting
    );

    // 2. PatchLayerMediaTiles commit, undo, redo, empty-tile pruning to None, and GC.
    let mut media_a = TileBuffer::new_empty();
    media_a.set_pixel(
        10,
        10,
        [f32_to_u16(0.8), 0, f32_to_u16(0.5), f32_to_u16(0.8)],
    );
    let tid_a = store.pool_mut().insert(media_a).unwrap();

    let mut media_b = TileBuffer::new_empty();
    media_b.set_pixel(
        10,
        10,
        [f32_to_u16(0.4), 0, f32_to_u16(0.2), f32_to_u16(0.4)],
    );
    let tid_b = store.pool_mut().insert(media_b).unwrap();

    let coord = TileCoord { x: 0, y: 0 };
    store
        .commit(
            "main",
            "Paint media tile A",
            AuthorKind::Human,
            KernelCommand::PatchLayerMediaTiles {
                layer_id,
                deltas: vec![TileDelta {
                    coord,
                    before: None,
                    after: Some(tid_a),
                }],
            },
        )
        .unwrap();
    assert_eq!(
        store
            .snapshot("main")
            .unwrap()
            .node(layer_id)
            .unwrap()
            .media_tiles
            .as_ref()
            .unwrap()
            .get(&coord)
            .copied(),
        Some(tid_a)
    );
    assert_eq!(MEDIA_CH_HEIGHT, 0);
    assert_eq!(MEDIA_CH_PRESENCE, 3);

    store.undo("main").unwrap();
    assert!(store
        .snapshot("main")
        .unwrap()
        .node(layer_id)
        .unwrap()
        .media_tiles
        .is_none());
    store.redo("main").unwrap();
    assert_eq!(
        store
            .snapshot("main")
            .unwrap()
            .node(layer_id)
            .unwrap()
            .media_tiles
            .as_ref()
            .unwrap()
            .get(&coord)
            .copied(),
        Some(tid_a)
    );

    // Replace with tid_b, then clear to None (empty media map prunes to None).
    store
        .commit(
            "main",
            "Replace media tile",
            AuthorKind::Human,
            KernelCommand::PatchLayerMediaTiles {
                layer_id,
                deltas: vec![TileDelta {
                    coord,
                    before: Some(tid_a),
                    after: Some(tid_b),
                }],
            },
        )
        .unwrap();
    let clear_base = store.head_commit_id("main").unwrap();
    store
        .commit(
            "main",
            "Clear media tile",
            AuthorKind::Human,
            KernelCommand::PatchLayerMediaTiles {
                layer_id,
                deltas: vec![TileDelta {
                    coord,
                    before: Some(tid_b),
                    after: None,
                }],
            },
        )
        .unwrap();
    assert!(store
        .snapshot("main")
        .unwrap()
        .node(layer_id)
        .unwrap()
        .media_tiles
        .is_none());

    // Roll back & drop unreachable history -> gc_unreachable_tiles reclaims tid_b.
    let before_base = store.commit_node(clear_base).unwrap().parent.unwrap();
    store.rollback_branch_to("main", before_base).unwrap();
    let _ = store.gc_unreachable_tiles();
    assert!(store.pool().contains(tid_a));
    assert!(!store.pool().contains(tid_b));
}

#[test]
fn three_way_merge_preserves_and_forks_media_tiles() {
    use saier_command::{MergeStrategy, TileDelta};
    use saier_scene::{f32_to_u16, SemanticRole, TileBuffer};

    let (mut store, layer_id) = setup_store_with_layer();
    let c0 = TileCoord { x: 0, y: 0 };
    let c1 = TileCoord { x: 1, y: 0 };

    let mut base_media = TileBuffer::new_empty();
    base_media.set_pixel(4, 4, [f32_to_u16(0.2), 0, 0, f32_to_u16(0.2)]);
    let base_tid = store.pool_mut().insert(base_media).unwrap();
    store
        .commit(
            "main",
            "Base media",
            AuthorKind::Human,
            KernelCommand::PatchLayerMediaTiles {
                layer_id,
                deltas: vec![TileDelta {
                    coord: c0,
                    before: None,
                    after: Some(base_tid),
                }],
            },
        )
        .unwrap();

    // Non-conflicting branch: target modifies c0, proposal modifies c1 and creates a new layer with media_tiles.
    store.create_branch("proposal_clean", "main").unwrap();

    let mut target_media = TileBuffer::new_empty();
    target_media.set_pixel(4, 4, [f32_to_u16(0.9), 0, 0, f32_to_u16(0.9)]);
    let target_tid = store.pool_mut().insert(target_media).unwrap();
    store
        .commit(
            "main",
            "Target media c0",
            AuthorKind::Human,
            KernelCommand::PatchLayerMediaTiles {
                layer_id,
                deltas: vec![TileDelta {
                    coord: c0,
                    before: Some(base_tid),
                    after: Some(target_tid),
                }],
            },
        )
        .unwrap();

    let mut prop_media = TileBuffer::new_empty();
    prop_media.set_pixel(8, 8, [f32_to_u16(0.7), 0, f32_to_u16(0.5), f32_to_u16(0.7)]);
    let prop_tid = store.pool_mut().insert(prop_media).unwrap();

    let new_layer_id = store.alloc_node_id();
    let mut new_layer_media = TileBuffer::new_empty();
    new_layer_media.set_pixel(12, 12, [f32_to_u16(0.6), 0, 0, f32_to_u16(0.6)]);
    let new_layer_mtid = store.pool_mut().insert(new_layer_media).unwrap();

    store
        .commit(
            "proposal_clean",
            "Proposal media c1 + new layer",
            AuthorKind::Agent {
                agent_id: "ai".to_owned(),
            },
            KernelCommand::Transaction {
                label: "prop".to_owned(),
                author: AuthorKind::Agent {
                    agent_id: "ai".to_owned(),
                },
                commands: vec![
                    KernelCommand::PatchLayerMediaTiles {
                        layer_id,
                        deltas: vec![TileDelta {
                            coord: c1,
                            before: None,
                            after: Some(prop_tid),
                        }],
                    },
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: new_layer_id,
                        parent: NodeId(0),
                        index: None,
                        name: "Impasto New".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::PatchLayerMediaTiles {
                        layer_id: new_layer_id,
                        deltas: vec![TileDelta {
                            coord: c0,
                            before: None,
                            after: Some(new_layer_mtid),
                        }],
                    },
                ],
            },
        )
        .unwrap();

    let report = store
        .merge_proposal("proposal_clean", "main", MergeStrategy::FailOnConflict)
        .unwrap();
    assert!(report.merged_layers.contains(&layer_id));
    assert!(report.created_layers.contains(&new_layer_id));

    let merged_snap = store.snapshot("main").unwrap();
    let merged_media = merged_snap
        .node(layer_id)
        .unwrap()
        .media_tiles
        .as_ref()
        .unwrap();
    assert_eq!(merged_media.get(&c0).copied(), Some(target_tid));
    assert_eq!(merged_media.get(&c1).copied(), Some(prop_tid));
    assert_eq!(
        merged_snap
            .node(new_layer_id)
            .unwrap()
            .media_tiles
            .as_ref()
            .unwrap()
            .get(&c0)
            .copied(),
        Some(new_layer_mtid)
    );

    // Conflicting media_tiles on c0 with ForkConflictingLayerToAiDraft preserves media_tiles on fork.
    store.create_branch("proposal_conflict", "main").unwrap();
    let mut t2 = TileBuffer::new_empty();
    t2.set_pixel(4, 4, [f32_to_u16(0.33), 0, 0, f32_to_u16(0.33)]);
    let t2_tid = store.pool_mut().insert(t2).unwrap();
    store
        .commit(
            "main",
            "Target conflict c0",
            AuthorKind::Human,
            KernelCommand::PatchLayerMediaTiles {
                layer_id,
                deltas: vec![TileDelta {
                    coord: c0,
                    before: Some(target_tid),
                    after: Some(t2_tid),
                }],
            },
        )
        .unwrap();

    let mut p2 = TileBuffer::new_empty();
    p2.set_pixel(
        4,
        4,
        [f32_to_u16(0.95), 0, f32_to_u16(0.8), f32_to_u16(0.95)],
    );
    let p2_tid = store.pool_mut().insert(p2).unwrap();
    store
        .commit(
            "proposal_conflict",
            "Proposal conflict c0",
            AuthorKind::Agent {
                agent_id: "ai".to_owned(),
            },
            KernelCommand::PatchLayerMediaTiles {
                layer_id,
                deltas: vec![TileDelta {
                    coord: c0,
                    before: Some(target_tid),
                    after: Some(p2_tid),
                }],
            },
        )
        .unwrap();

    let fork_report = store
        .merge_proposal(
            "proposal_conflict",
            "main",
            MergeStrategy::ForkConflictingLayerToAiDraft,
        )
        .unwrap();
    assert_eq!(fork_report.forked_conflict_layers.len(), 1);
    let fork_id = fork_report.forked_conflict_layers[0];
    let after_fork = store.snapshot("main").unwrap();
    let fork_node = after_fork.node(fork_id).unwrap();
    assert_eq!(fork_node.semantic.role, SemanticRole::AiDraft);
    assert_eq!(
        fork_node.media_tiles.as_ref().unwrap().get(&c0).copied(),
        Some(p2_tid)
    );
}

#[test]
fn three_way_merge_keeps_raster_and_media_tile_pairs_consistent() {
    use saier_command::{MergeStrategy, TileDelta};
    use saier_scene::{f32_to_u16, NodeContent, SemanticRole, TileBuffer};

    let c0 = TileCoord { x: 0, y: 0 };
    let c1 = TileCoord { x: 1, y: 0 };

    // Scenario A: Target paints dry raster on c0 (no media on c0); proposal paints impasto
    // raster + media on c0 (conflict on raster only, since t_media == b_media == None) and
    // non-conflicting impasto raster + media on c1.
    let (mut store, layer_id) = setup_store_with_layer();
    let mut base_color = TileBuffer::new_empty();
    base_color.set_pixel(1, 1, [u16::MAX, 0, 0, u16::MAX]);
    let base_ctid = store.pool_mut().insert(base_color).unwrap();
    store
        .commit(
            "main",
            "Base c0",
            AuthorKind::Human,
            KernelCommand::PatchRasterTiles {
                layer_id,
                deltas: vec![TileDelta {
                    coord: c0,
                    before: None,
                    after: Some(base_ctid),
                }],
                source_meta: None,
            },
        )
        .unwrap();

    store.create_branch("prop_prefer_target", "main").unwrap();
    store.create_branch("prop_fork", "main").unwrap();
    store.create_branch("prop_prefer_prop", "main").unwrap();

    let mut target_color = TileBuffer::new_empty();
    target_color.set_pixel(2, 2, [0, u16::MAX, 0, u16::MAX]);
    let target_ctid = store.pool_mut().insert(target_color).unwrap();
    store
        .commit(
            "main",
            "Target dry stroke c0",
            AuthorKind::Human,
            KernelCommand::PatchRasterTiles {
                layer_id,
                deltas: vec![TileDelta {
                    coord: c0,
                    before: Some(base_ctid),
                    after: Some(target_ctid),
                }],
                source_meta: None,
            },
        )
        .unwrap();

    let mut prop_color_c0 = TileBuffer::new_empty();
    prop_color_c0.set_pixel(3, 3, [0, 0, u16::MAX, u16::MAX]);
    let prop_ctid0 = store.pool_mut().insert(prop_color_c0).unwrap();
    let mut prop_media_c0 = TileBuffer::new_empty();
    prop_media_c0.set_pixel(3, 3, [f32_to_u16(0.8), 0, f32_to_u16(0.6), f32_to_u16(0.8)]);
    let prop_mtid0 = store.pool_mut().insert(prop_media_c0).unwrap();

    let mut prop_color_c1 = TileBuffer::new_empty();
    prop_color_c1.set_pixel(4, 4, [u16::MAX, u16::MAX, 0, u16::MAX]);
    let prop_ctid1 = store.pool_mut().insert(prop_color_c1).unwrap();
    let mut prop_media_c1 = TileBuffer::new_empty();
    prop_media_c1.set_pixel(4, 4, [f32_to_u16(0.5), 0, f32_to_u16(0.5), f32_to_u16(0.5)]);
    let prop_mtid1 = store.pool_mut().insert(prop_media_c1).unwrap();

    for branch in ["prop_prefer_target", "prop_fork"] {
        store
            .commit(
                branch,
                "Proposal impasto c0 + c1",
                AuthorKind::Agent {
                    agent_id: "ai".to_owned(),
                },
                KernelCommand::Transaction {
                    label: "impasto".to_owned(),
                    author: AuthorKind::Agent {
                        agent_id: "ai".to_owned(),
                    },
                    commands: vec![
                        KernelCommand::PatchRasterTiles {
                            layer_id,
                            deltas: vec![
                                TileDelta {
                                    coord: c0,
                                    before: Some(base_ctid),
                                    after: Some(prop_ctid0),
                                },
                                TileDelta {
                                    coord: c1,
                                    before: None,
                                    after: Some(prop_ctid1),
                                },
                            ],
                            source_meta: None,
                        },
                        KernelCommand::PatchLayerMediaTiles {
                            layer_id,
                            deltas: vec![
                                TileDelta {
                                    coord: c0,
                                    before: None,
                                    after: Some(prop_mtid0),
                                },
                                TileDelta {
                                    coord: c1,
                                    before: None,
                                    after: Some(prop_mtid1),
                                },
                            ],
                        },
                    ],
                },
            )
            .unwrap();
    }

    // 1. PreferTarget: c0 keeps target color AND no proposal media on c0; c1 gets both color & media.
    let pt_report = store
        .merge_proposal("prop_prefer_target", "main", MergeStrategy::PreferTarget)
        .unwrap();
    assert!(pt_report.skipped_conflict_tiles.contains(&(layer_id, c0)));
    let snap_pt = store.snapshot("main").unwrap();
    let node_pt = snap_pt.node(layer_id).unwrap();
    if let NodeContent::Raster { tiles } = &node_pt.content {
        assert_eq!(tiles.get(&c0).copied(), Some(target_ctid));
        assert_eq!(tiles.get(&c1).copied(), Some(prop_ctid1));
    } else {
        panic!("expected raster layer");
    }
    let media_pt = node_pt.media_tiles.as_ref().unwrap();
    assert_eq!(
        media_pt.get(&c0).copied(),
        None,
        "PreferTarget must not apply proposal media onto raster-conflicted tile c0"
    );
    assert_eq!(media_pt.get(&c1).copied(), Some(prop_mtid1));

    // Rollback main to before PreferTarget merge for ForkConflictingLayerToAiDraft test.
    let target_head_before = store
        .commit_node(pt_report.merge_commit)
        .unwrap()
        .parent
        .unwrap();
    store
        .rollback_branch_to("main", target_head_before)
        .unwrap();

    // 2. ForkConflictingLayerToAiDraft: proposal c0 color + media land ONLY on forked AI Draft layer;
    //    original layer keeps target c0 color + no c0 media, and gets non-conflicting c1 color + media.
    let fork_report = store
        .merge_proposal(
            "prop_fork",
            "main",
            MergeStrategy::ForkConflictingLayerToAiDraft,
        )
        .unwrap();
    assert_eq!(fork_report.forked_conflict_layers.len(), 1);
    let fork_id = fork_report.forked_conflict_layers[0];
    let snap_fork = store.snapshot("main").unwrap();
    let orig_node = snap_fork.node(layer_id).unwrap();
    let fork_node = snap_fork.node(fork_id).unwrap();
    assert_eq!(fork_node.semantic.role, SemanticRole::AiDraft);

    if let NodeContent::Raster { tiles } = &orig_node.content {
        assert_eq!(tiles.get(&c0).copied(), Some(target_ctid));
        assert_eq!(tiles.get(&c1).copied(), Some(prop_ctid1));
    } else {
        panic!("expected raster layer");
    }
    let orig_media = orig_node.media_tiles.as_ref().unwrap();
    assert_eq!(
        orig_media.get(&c0).copied(),
        None,
        "original layer must not receive proposal media for forked conflicting tile c0"
    );
    assert_eq!(orig_media.get(&c1).copied(), Some(prop_mtid1));

    if let NodeContent::Raster { tiles } = &fork_node.content {
        assert_eq!(tiles.get(&c0).copied(), Some(prop_ctid0));
        assert_eq!(tiles.get(&c1).copied(), None);
    } else {
        panic!("expected raster fork layer");
    }
    let fork_media = fork_node.media_tiles.as_ref().unwrap();
    assert_eq!(fork_media.get(&c0).copied(), Some(prop_mtid0));
    assert_eq!(fork_media.get(&c1).copied(), None);

    // 3. PreferProposal: when target had media on c0 and proposal painted dry on c0 (p_media == None),
    //    PreferProposal clears target's media on c0 so color & media remain paired.
    store
        .rollback_branch_to("main", target_head_before)
        .unwrap();
    let mut target_media_c0 = TileBuffer::new_empty();
    target_media_c0.set_pixel(2, 2, [f32_to_u16(0.9), 0, 0, f32_to_u16(0.9)]);
    let target_mtid0 = store.pool_mut().insert(target_media_c0).unwrap();
    store
        .commit(
            "main",
            "Target adds media on c0",
            AuthorKind::Human,
            KernelCommand::PatchLayerMediaTiles {
                layer_id,
                deltas: vec![TileDelta {
                    coord: c0,
                    before: None,
                    after: Some(target_mtid0),
                }],
            },
        )
        .unwrap();
    store
        .commit(
            "prop_prefer_prop",
            "Proposal dry stroke c0",
            AuthorKind::Agent {
                agent_id: "ai".to_owned(),
            },
            KernelCommand::PatchRasterTiles {
                layer_id,
                deltas: vec![TileDelta {
                    coord: c0,
                    before: Some(base_ctid),
                    after: Some(prop_ctid0),
                }],
                source_meta: None,
            },
        )
        .unwrap();
    store
        .merge_proposal("prop_prefer_prop", "main", MergeStrategy::PreferProposal)
        .unwrap();
    let snap_pp = store.snapshot("main").unwrap();
    let node_pp = snap_pp.node(layer_id).unwrap();
    if let NodeContent::Raster { tiles } = &node_pp.content {
        assert_eq!(tiles.get(&c0).copied(), Some(prop_ctid0));
    } else {
        panic!("expected raster layer");
    }
    assert_eq!(
        node_pp.media_tiles.as_ref().and_then(|m| m.get(&c0)).copied(),
        None,
        "PreferProposal must clear target media on c0 when proposal raster replaced c0 with dry paint"
    );
}
