use std::collections::{BTreeMap, HashSet, VecDeque};

use serde::{Deserialize, Serialize};

use saier_scene::{
    DocumentSnapshot, NodeContent, NodeId, SceneNode, SemanticRole, TileCoord, TileId,
};

use crate::command::{
    AuthorKind, CommitId, KernelCommand, NodeKind, NodePropsPatch, TileDelta, TreeOp, VectorOp,
};
use crate::error::CommandError;
use crate::store::{diff_node_props, diff_semantic, DocumentStore};

/// Policy applied when both `target_branch` and `proposal_branch` mutated the same tile.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum MergeStrategy {
    #[default]
    FailOnConflict,
    PreferProposal,
    PreferTarget,
    ForkConflictingLayerToAiDraft,
}

/// Summary returned after merging a proposal branch into a target branch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeReport {
    pub merge_commit: CommitId,
    pub merged_layers: Vec<NodeId>,
    pub created_layers: Vec<NodeId>,
    pub forked_conflict_layers: Vec<NodeId>,
    pub merged_tile_count: usize,
}

/// Performs a tile-granularity 3-way merge of `proposal_branch` into `target_branch`.
pub fn merge_proposal(
    store: &mut DocumentStore,
    proposal_branch: &str,
    target_branch: &str,
    strategy: MergeStrategy,
) -> Result<MergeReport, CommandError> {
    let target_head = store.head_commit_id(target_branch)?;
    let proposal_head = store.head_commit_id(proposal_branch)?;
    let lca_id = find_lca(store, target_head, proposal_head).unwrap_or(CommitId(0));

    let base = store
        .commit_node(lca_id)
        .expect("LCA commit exists")
        .snapshot
        .clone();
    let target = store
        .commit_node(target_head)
        .expect("target head exists")
        .snapshot
        .clone();
    let proposal = store
        .commit_node(proposal_head)
        .expect("proposal head exists")
        .snapshot
        .clone();

    let mut commands = Vec::new();
    let mut merged_layers = Vec::new();
    let mut created_layers = Vec::new();
    let mut forked_conflict_layers = Vec::new();
    let mut merged_tile_count = 0usize;

    // 1. Traverse proposal tree top-down so parents are created before children.
    let ordered_proposal_ids = collect_preorder(&proposal, proposal.root_id);
    for node_id in ordered_proposal_ids {
        if node_id == proposal.root_id {
            continue;
        }
        let prop_node = proposal.node(node_id).expect("ordered node exists");
        let in_base = base.node(node_id);
        let in_target = target.node(node_id);

        match (in_base, in_target) {
            // New node created on proposal branch (and not yet in target).
            (None, None) => {
                let parent = prop_node.parent.unwrap_or(proposal.root_id);
                let index = proposal
                    .node(parent)
                    .and_then(|p| p.children.iter().position(|&c| c == node_id));
                let kind = node_kind_of(prop_node);
                commands.push(KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                    id: node_id,
                    parent,
                    index,
                    name: prop_node.name.clone(),
                    kind,
                    semantic: prop_node.semantic.clone(),
                }));
                let props_patch = non_default_props_patch(prop_node);
                if props_patch != NodePropsPatch::default() {
                    commands.push(KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                        node_id,
                        patch: props_patch,
                    }));
                }

                match &prop_node.content {
                    NodeContent::Raster { tiles } if !tiles.is_empty() => {
                        let deltas: Vec<TileDelta> = tiles
                            .iter()
                            .map(|(&coord, &tid)| TileDelta {
                                coord,
                                before: None,
                                after: Some(tid),
                            })
                            .collect();
                        merged_tile_count += deltas.len();
                        commands.push(KernelCommand::PatchRasterTiles {
                            layer_id: node_id,
                            deltas,
                            source_meta: None,
                        });
                    }
                    NodeContent::Vector {
                        strokes,
                        cached_tiles,
                    } if !strokes.is_empty() || !cached_tiles.is_empty() => {
                        let ops = strokes.iter().cloned().map(VectorOp::AddStroke).collect();
                        let tile_deltas: Vec<TileDelta> = cached_tiles
                            .iter()
                            .map(|(&coord, &tid)| TileDelta {
                                coord,
                                before: None,
                                after: Some(tid),
                            })
                            .collect();
                        merged_tile_count += tile_deltas.len();
                        commands.push(KernelCommand::MutateVectorStrokes {
                            layer_id: node_id,
                            ops,
                            tile_deltas,
                        });
                    }
                    _ => {}
                }
                created_layers.push(node_id);
            }
            // Existing node present in base, target, and proposal: 3-way merge.
            (Some(base_node), Some(target_node)) => {
                let mut layer_touched = false;

                if let Some(patch) = diff_node_props(base_node, prop_node) {
                    if diff_node_props(base_node, target_node).is_none()
                        || strategy == MergeStrategy::PreferProposal
                    {
                        commands.push(KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                            node_id,
                            patch,
                        }));
                        layer_touched = true;
                    }
                }

                if let Some(sem) = diff_semantic(base_node, prop_node) {
                    if diff_semantic(base_node, target_node).is_none()
                        || strategy == MergeStrategy::PreferProposal
                    {
                        commands.push(KernelCommand::MutateSceneTree(TreeOp::SetSemantic {
                            node_id,
                            semantic: sem,
                        }));
                        layer_touched = true;
                    }
                }

                match (&base_node.content, &target_node.content, &prop_node.content) {
                    (
                        NodeContent::Raster { tiles: b_tiles },
                        NodeContent::Raster { tiles: t_tiles },
                        NodeContent::Raster { tiles: p_tiles },
                    ) => {
                        let (deltas, conflicts) =
                            diff_tiles_three_way(b_tiles, t_tiles, p_tiles, strategy);
                        if !conflicts.is_empty() {
                            match strategy {
                                MergeStrategy::FailOnConflict => {
                                    return Err(CommandError::MergeConflict {
                                        layer_id: node_id,
                                        conflicting_tiles: conflicts
                                            .iter()
                                            .map(|(coord, _)| *coord)
                                            .collect(),
                                    });
                                }
                                MergeStrategy::ForkConflictingLayerToAiDraft => {
                                    let fork_id = store.alloc_node_id();
                                    let parent = target_node.parent.unwrap_or(target.root_id);
                                    let insert_idx = target.node(parent).and_then(|p| {
                                        p.children
                                            .iter()
                                            .position(|&c| c == node_id)
                                            .map(|idx| idx + 1)
                                    });
                                    let mut sem = prop_node.semantic.clone();
                                    sem.role = SemanticRole::AiDraft;
                                    commands.push(KernelCommand::MutateSceneTree(
                                        TreeOp::CreateNode {
                                            id: fork_id,
                                            parent,
                                            index: insert_idx,
                                            name: format!("{} (AI Draft)", prop_node.name),
                                            kind: NodeKind::Raster,
                                            semantic: sem,
                                        },
                                    ));
                                    let fork_deltas: Vec<TileDelta> = conflicts
                                        .into_iter()
                                        .filter_map(|(coord, prop_tid)| {
                                            prop_tid.map(|tid| TileDelta {
                                                coord,
                                                before: None,
                                                after: Some(tid),
                                            })
                                        })
                                        .collect();
                                    merged_tile_count += fork_deltas.len();
                                    if !fork_deltas.is_empty() {
                                        commands.push(KernelCommand::PatchRasterTiles {
                                            layer_id: fork_id,
                                            deltas: fork_deltas,
                                            source_meta: None,
                                        });
                                    }
                                    forked_conflict_layers.push(fork_id);
                                }
                                MergeStrategy::PreferProposal | MergeStrategy::PreferTarget => {}
                            }
                        }

                        if !deltas.is_empty() {
                            merged_tile_count += deltas.len();
                            commands.push(KernelCommand::PatchRasterTiles {
                                layer_id: node_id,
                                deltas,
                                source_meta: None,
                            });
                            layer_touched = true;
                        }
                    }
                    (
                        NodeContent::Vector {
                            strokes: b_strokes,
                            cached_tiles: b_tiles,
                        },
                        NodeContent::Vector {
                            strokes: t_strokes,
                            cached_tiles: t_tiles,
                        },
                        NodeContent::Vector {
                            strokes: p_strokes,
                            cached_tiles: p_tiles,
                        },
                    ) => {
                        let base_ids: HashSet<u64> = b_strokes.iter().map(|s| s.id).collect();
                        let target_changed = t_strokes.len() != b_strokes.len()
                            || t_strokes.iter().any(|s| !base_ids.contains(&s.id));
                        let added_on_proposal: Vec<VectorOp> = p_strokes
                            .iter()
                            .filter(|s| !base_ids.contains(&s.id))
                            .cloned()
                            .map(VectorOp::AddStroke)
                            .collect();

                        if !added_on_proposal.is_empty() {
                            if target_changed && strategy == MergeStrategy::FailOnConflict {
                                let conflicts: Vec<TileCoord> = p_tiles.keys().copied().collect();
                                return Err(CommandError::MergeConflict {
                                    layer_id: node_id,
                                    conflicting_tiles: conflicts,
                                });
                            }
                            let (tile_deltas, _) = diff_tiles_three_way(
                                b_tiles,
                                t_tiles,
                                p_tiles,
                                MergeStrategy::PreferProposal,
                            );
                            merged_tile_count += tile_deltas.len();
                            commands.push(KernelCommand::MutateVectorStrokes {
                                layer_id: node_id,
                                ops: added_on_proposal,
                                tile_deltas,
                            });
                            layer_touched = true;
                        }
                    }
                    _ => {}
                }

                if layer_touched {
                    merged_layers.push(node_id);
                }
            }
            // Node was added on proposal without base, and also somehow exists in target: skip.
            (None, Some(_)) => {}
            // Node existed in base, but was deleted on target before merge: skip.
            (Some(_), None) => {}
        }
    }

    // 2. Nodes deleted on proposal (present in base & target, absent in proposal).
    for (node_id, base_node) in base.nodes.iter() {
        if *node_id == base.root_id {
            continue;
        }
        if proposal.node(*node_id).is_none() {
            if let Some(target_node) = target.node(*node_id) {
                if target_node == base_node || strategy == MergeStrategy::PreferProposal {
                    commands.push(KernelCommand::MutateSceneTree(TreeOp::DeleteNode {
                        node_id: *node_id,
                    }));
                }
            }
        }
    }

    let label = format!("Merge {proposal_branch}");
    let tx = KernelCommand::Transaction {
        label: label.clone(),
        author: AuthorKind::Agent {
            agent_id: proposal_branch.to_owned(),
        },
        commands,
    };
    let merge_commit = store.commit_with_second_parent(
        target_branch,
        label,
        AuthorKind::Agent {
            agent_id: proposal_branch.to_owned(),
        },
        tx,
        Some(proposal_head),
    )?;

    Ok(MergeReport {
        merge_commit,
        merged_layers,
        created_layers,
        forked_conflict_layers,
        merged_tile_count,
    })
}

fn diff_tiles_three_way(
    base: &BTreeMap<TileCoord, TileId>,
    target: &BTreeMap<TileCoord, TileId>,
    proposal: &BTreeMap<TileCoord, TileId>,
    strategy: MergeStrategy,
) -> (Vec<TileDelta>, Vec<(TileCoord, Option<TileId>)>) {
    let mut coords: Vec<TileCoord> = base
        .keys()
        .chain(target.keys())
        .chain(proposal.keys())
        .copied()
        .collect();
    coords.sort();
    coords.dedup();

    let mut deltas = Vec::new();
    let mut conflicts = Vec::new();

    for coord in coords {
        let b = base.get(&coord).copied();
        let t = target.get(&coord).copied();
        let p = proposal.get(&coord).copied();

        if p == b || p == t {
            continue;
        }
        if t == b {
            deltas.push(TileDelta {
                coord,
                before: t,
                after: p,
            });
            continue;
        }

        // Both target and proposal modified this tile differently since LCA.
        match strategy {
            MergeStrategy::PreferProposal => deltas.push(TileDelta {
                coord,
                before: t,
                after: p,
            }),
            MergeStrategy::PreferTarget => {}
            MergeStrategy::FailOnConflict | MergeStrategy::ForkConflictingLayerToAiDraft => {
                conflicts.push((coord, p));
            }
        }
    }

    (deltas, conflicts)
}

fn find_lca(store: &DocumentStore, a: CommitId, b: CommitId) -> Option<CommitId> {
    let mut ancestors_a = HashSet::new();
    let mut queue = VecDeque::new();
    queue.push_back(a);
    while let Some(cid) = queue.pop_front() {
        if ancestors_a.insert(cid) {
            if let Some(node) = store.commit_node(cid) {
                if let Some(p) = node.parent {
                    queue.push_back(p);
                }
                if let Some(p2) = node.second_parent {
                    queue.push_back(p2);
                }
            }
        }
    }

    let mut visited_b = HashSet::new();
    let mut queue_b = VecDeque::new();
    queue_b.push_back(b);
    while let Some(cid) = queue_b.pop_front() {
        if ancestors_a.contains(&cid) {
            return Some(cid);
        }
        if visited_b.insert(cid) {
            if let Some(node) = store.commit_node(cid) {
                if let Some(p) = node.parent {
                    queue_b.push_back(p);
                }
                if let Some(p2) = node.second_parent {
                    queue_b.push_back(p2);
                }
            }
        }
    }
    None
}

fn collect_preorder(snapshot: &DocumentSnapshot, root: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        out.push(id);
        if let Some(node) = snapshot.node(id) {
            for &child in node.children.iter().rev() {
                stack.push(child);
            }
        }
    }
    out
}

fn node_kind_of(node: &SceneNode) -> NodeKind {
    match &node.content {
        NodeContent::Group => NodeKind::Group,
        NodeContent::Raster { .. } => NodeKind::Raster,
        NodeContent::Vector { .. } => NodeKind::Vector,
        NodeContent::Adjustment(spec) => NodeKind::Adjustment(spec.clone()),
    }
}

fn non_default_props_patch(node: &SceneNode) -> NodePropsPatch {
    NodePropsPatch {
        name: None,
        visible: (!node.visible).then_some(node.visible),
        opacity: ((node.opacity - 1.0).abs() > f32::EPSILON).then_some(node.opacity),
        blend_mode: (node.blend_mode != saier_scene::BlendMode::Normal).then_some(node.blend_mode),
        clipping_mask: node.clipping_mask.then_some(true),
        lock_alpha: node.lock_alpha.then_some(true),
        transform: (node.transform != saier_scene::Affine2D::IDENTITY).then_some(node.transform),
        watercolor_fringe: (node.watercolor_fringe > 0.001).then_some(node.watercolor_fringe),
    }
}
