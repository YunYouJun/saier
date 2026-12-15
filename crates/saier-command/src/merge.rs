use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use serde::{Deserialize, Serialize};

use saier_brush::{rasterize_dab_into_tile, touched_tile_range_for_dab, DabGenerator, StrokePoint};
use saier_scene::{
    DocumentSnapshot, NodeContent, NodeId, SceneNode, SemanticRole, TileBuffer, TileCoord, TileId,
    VectorStroke, TILE_SIZE,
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
    #[serde(default)]
    pub skipped_conflict_tiles: Vec<(NodeId, TileCoord)>,
    #[serde(default)]
    pub preserved_target_tiles: Vec<(NodeId, TileCoord)>,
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
    let mut skipped_conflict_tiles = Vec::new();
    let mut preserved_target_tiles = Vec::new();
    let mut reparented_parents: HashMap<NodeId, NodeId> = HashMap::new();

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
                    NodeContent::Text { spec, cached_tiles } if !cached_tiles.is_empty() => {
                        let tile_deltas: Vec<TileDelta> = cached_tiles
                            .iter()
                            .map(|(&coord, &tid)| TileDelta {
                                coord,
                                before: None,
                                after: Some(tid),
                            })
                            .collect();
                        merged_tile_count += tile_deltas.len();
                        commands.push(KernelCommand::MutateSceneTree(TreeOp::SetTextSpec {
                            node_id,
                            spec: spec.clone(),
                            tile_deltas,
                        }));
                    }
                    _ => {}
                }
                if let Some(media_tiles) = &prop_node.media_tiles {
                    if !media_tiles.is_empty() {
                        let deltas: Vec<TileDelta> = media_tiles
                            .iter()
                            .map(|(&coord, &tid)| TileDelta {
                                coord,
                                before: None,
                                after: Some(tid),
                            })
                            .collect();
                        merged_tile_count += deltas.len();
                        commands.push(KernelCommand::PatchLayerMediaTiles {
                            layer_id: node_id,
                            deltas,
                        });
                    }
                }
                if let Some(mask) = &prop_node.mask_tiles {
                    commands.push(KernelCommand::MutateSceneTree(TreeOp::SetLayerMask {
                        node_id,
                        enabled: prop_node.mask_enabled,
                        clear_mask: false,
                        init_fill_tiles: Some(
                            mask.iter().map(|(&coord, &id)| (coord, id)).collect(),
                        ),
                    }));
                }
                created_layers.push(node_id);
            }
            // Existing node present in base, target, and proposal: 3-way merge.
            (Some(base_node), Some(target_node)) => {
                let mut layer_touched = false;
                let mut media_handled = false;

                if prop_node.parent != base_node.parent
                    && (target_node.parent == base_node.parent
                        || strategy == MergeStrategy::PreferProposal)
                {
                    if let Some(new_parent) = prop_node.parent {
                        let new_index = proposal
                            .node(new_parent)
                            .and_then(|p| p.children.iter().position(|&c| c == node_id))
                            .unwrap_or(usize::MAX);
                        reparented_parents.insert(node_id, new_parent);
                        commands.push(KernelCommand::MutateSceneTree(TreeOp::ReorderNode {
                            node_id,
                            new_parent,
                            new_index,
                        }));
                        layer_touched = true;
                    }
                }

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
                        media_handled = true;
                        let empty_media = BTreeMap::new();
                        let b_media = base_node.media_tiles.as_deref().unwrap_or(&empty_media);
                        let t_media = target_node.media_tiles.as_deref().unwrap_or(&empty_media);
                        let p_media = prop_node.media_tiles.as_deref().unwrap_or(&empty_media);

                        let (mut deltas, conflicts) =
                            diff_tiles_three_way(b_tiles, t_tiles, p_tiles, strategy);
                        let (mut media_deltas, media_conflicts) =
                            diff_tiles_three_way(b_media, t_media, p_media, strategy);

                        match strategy {
                            MergeStrategy::FailOnConflict => {
                                if !conflicts.is_empty() {
                                    return Err(CommandError::MergeConflict {
                                        layer_id: node_id,
                                        conflicting_tiles: conflicts
                                            .iter()
                                            .map(|(coord, _)| *coord)
                                            .collect(),
                                    });
                                }
                                if !media_conflicts.is_empty() {
                                    return Err(CommandError::MergeConflict {
                                        layer_id: node_id,
                                        conflicting_tiles: media_conflicts
                                            .iter()
                                            .map(|(coord, _)| *coord)
                                            .collect(),
                                    });
                                }
                            }
                            MergeStrategy::PreferTarget => {
                                let raster_conflict_coords: HashSet<TileCoord> =
                                    conflicts.iter().map(|(coord, _)| *coord).collect();
                                // Keep target's color & media paired on any raster-conflicted tile.
                                media_deltas.retain(|d| !raster_conflict_coords.contains(&d.coord));
                                skipped_conflict_tiles.extend(
                                    conflicts.into_iter().map(|(coord, _)| (node_id, coord)),
                                );
                                skipped_conflict_tiles.extend(
                                    media_conflicts
                                        .into_iter()
                                        .map(|(coord, _)| (node_id, coord)),
                                );
                            }
                            MergeStrategy::PreferProposal => {
                                // When a raster conflict is resolved in favor of proposal, apply
                                // proposal's media state on that tile (including clearing if cleared).
                                let mut media_delta_coords: HashSet<TileCoord> =
                                    media_deltas.iter().map(|d| d.coord).collect();
                                for d in &deltas {
                                    let coord = d.coord;
                                    let b_r = b_tiles.get(&coord).copied();
                                    let t_r = t_tiles.get(&coord).copied();
                                    let p_r = p_tiles.get(&coord).copied();
                                    let raster_conflicted = b_r != t_r && p_r != b_r && p_r != t_r;
                                    if raster_conflicted && !media_delta_coords.contains(&coord) {
                                        let t_m = t_media.get(&coord).copied();
                                        let p_m = p_media.get(&coord).copied();
                                        if t_m != p_m {
                                            media_deltas.push(TileDelta {
                                                coord,
                                                before: t_m,
                                                after: p_m,
                                            });
                                            media_delta_coords.insert(coord);
                                        }
                                    }
                                }
                                media_deltas.sort_by_key(|d| d.coord);
                            }
                            MergeStrategy::ForkConflictingLayerToAiDraft => {
                                let mut joint_conflicts: BTreeSet<TileCoord> =
                                    conflicts.iter().map(|(coord, _)| *coord).collect();
                                joint_conflicts
                                    .extend(media_conflicts.iter().map(|(coord, _)| *coord));
                                if !joint_conflicts.is_empty() {
                                    // Do not apply conflicting/paired proposal raster or media onto the target layer.
                                    deltas.retain(|d| !joint_conflicts.contains(&d.coord));
                                    media_deltas.retain(|d| !joint_conflicts.contains(&d.coord));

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

                                    let fork_deltas: Vec<TileDelta> = joint_conflicts
                                        .iter()
                                        .filter_map(|coord| {
                                            p_tiles.get(coord).map(|&tid| TileDelta {
                                                coord: *coord,
                                                before: None,
                                                after: Some(tid),
                                            })
                                        })
                                        .collect();
                                    if !fork_deltas.is_empty() {
                                        merged_tile_count += fork_deltas.len();
                                        commands.push(KernelCommand::PatchRasterTiles {
                                            layer_id: fork_id,
                                            deltas: fork_deltas,
                                            source_meta: None,
                                        });
                                    }

                                    let fork_media_deltas: Vec<TileDelta> = joint_conflicts
                                        .iter()
                                        .filter_map(|coord| {
                                            p_media.get(coord).map(|&tid| TileDelta {
                                                coord: *coord,
                                                before: None,
                                                after: Some(tid),
                                            })
                                        })
                                        .collect();
                                    if !fork_media_deltas.is_empty() {
                                        merged_tile_count += fork_media_deltas.len();
                                        commands.push(KernelCommand::PatchLayerMediaTiles {
                                            layer_id: fork_id,
                                            deltas: fork_media_deltas,
                                        });
                                    }

                                    forked_conflict_layers.push(fork_id);
                                }
                            }
                        }

                        let applied_coords: HashSet<TileCoord> =
                            deltas.iter().map(|d| d.coord).collect();
                        if !deltas.is_empty() {
                            merged_tile_count += deltas.len();
                            commands.push(KernelCommand::PatchRasterTiles {
                                layer_id: node_id,
                                deltas,
                                source_meta: None,
                            });
                            layer_touched = true;
                        }
                        if !media_deltas.is_empty() {
                            merged_tile_count += media_deltas.len();
                            commands.push(KernelCommand::PatchLayerMediaTiles {
                                layer_id: node_id,
                                deltas: media_deltas,
                            });
                            layer_touched = true;
                        }
                        if strategy != MergeStrategy::PreferProposal {
                            for (&coord, &t_tid) in t_tiles.iter() {
                                if b_tiles.get(&coord).copied() != Some(t_tid)
                                    && !applied_coords.contains(&coord)
                                {
                                    preserved_target_tiles.push((node_id, coord));
                                }
                            }
                            for (&coord, &b_tid) in b_tiles.iter() {
                                if !t_tiles.contains_key(&coord) && !applied_coords.contains(&coord)
                                {
                                    // Target cleared/erased this base tile and merge did not overwrite it.
                                    let _ = b_tid;
                                    preserved_target_tiles.push((node_id, coord));
                                }
                            }
                        } else {
                            // Even under PreferProposal, if proposal equals base (p == b) on a tile
                            // that target modified (t != b), three-way diff skips it and preserves target.
                            for (&coord, &t_tid) in t_tiles.iter() {
                                let b_tid = b_tiles.get(&coord).copied();
                                let p_tid = p_tiles.get(&coord).copied();
                                if b_tid != Some(t_tid) && p_tid == b_tid {
                                    preserved_target_tiles.push((node_id, coord));
                                }
                            }
                            for &coord in b_tiles.keys() {
                                if !t_tiles.contains_key(&coord)
                                    && p_tiles.get(&coord) == b_tiles.get(&coord)
                                {
                                    preserved_target_tiles.push((node_id, coord));
                                }
                            }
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
                        let added_on_proposal: Vec<&VectorStroke> = p_strokes
                            .iter()
                            .filter(|s| !base_ids.contains(&s.id))
                            .collect();

                        if !added_on_proposal.is_empty() {
                            if target_changed && strategy == MergeStrategy::FailOnConflict {
                                let conflicts: Vec<TileCoord> = p_tiles.keys().copied().collect();
                                return Err(CommandError::MergeConflict {
                                    layer_id: node_id,
                                    conflicting_tiles: conflicts,
                                });
                            }
                            let (mut tile_deltas, conflicts) =
                                diff_tiles_three_way(b_tiles, t_tiles, p_tiles, strategy);
                            if strategy == MergeStrategy::PreferTarget {
                                let mut target_modified_tiles: HashSet<TileCoord> =
                                    conflicts.iter().map(|(coord, _)| *coord).collect();
                                for &coord in b_tiles.keys().chain(t_tiles.keys()) {
                                    if b_tiles.get(&coord).copied() != t_tiles.get(&coord).copied()
                                    {
                                        target_modified_tiles.insert(coord);
                                    }
                                }
                                let mut accepted_strokes: Vec<VectorStroke> = Vec::new();
                                let mut accepted_tiles: HashSet<TileCoord> = HashSet::new();
                                let mut rejected_tiles: HashSet<TileCoord> = HashSet::new();
                                for &stroke in &added_on_proposal {
                                    let touched =
                                        vector_stroke_touched_tiles(stroke, target.canvas_size);
                                    if touched.is_disjoint(&target_modified_tiles) {
                                        accepted_tiles.extend(touched);
                                        accepted_strokes.push(stroke.clone());
                                    } else {
                                        rejected_tiles.extend(touched);
                                    }
                                }
                                for coord in rejected_tiles.difference(&accepted_tiles) {
                                    skipped_conflict_tiles.push((node_id, *coord));
                                }
                                for (coord, _) in conflicts {
                                    skipped_conflict_tiles.push((node_id, coord));
                                }

                                let safe_tiles: HashSet<TileCoord> = accepted_tiles
                                    .difference(&rejected_tiles)
                                    .copied()
                                    .collect();
                                let mixed_tiles: HashSet<TileCoord> = accepted_tiles
                                    .intersection(&rejected_tiles)
                                    .copied()
                                    .collect();

                                let mut final_deltas = Vec::new();
                                let mut safe_sorted: Vec<TileCoord> =
                                    safe_tiles.into_iter().collect();
                                safe_sorted.sort();
                                for coord in safe_sorted {
                                    let before = t_tiles.get(&coord).copied();
                                    let after = p_tiles.get(&coord).copied();
                                    if before != after {
                                        final_deltas.push(TileDelta {
                                            coord,
                                            before,
                                            after,
                                        });
                                    }
                                }

                                if !mixed_tiles.is_empty() {
                                    let mut combined: Vec<VectorStroke> = t_strokes.to_vec();
                                    combined.extend(accepted_strokes.iter().cloned());
                                    let mut scratch: HashMap<TileCoord, TileBuffer> =
                                        HashMap::new();
                                    for coord in &mixed_tiles {
                                        scratch.insert(*coord, TileBuffer::default());
                                    }
                                    for stroke in &combined {
                                        let preset = saier_brush::preset_for_vector_stroke(stroke);
                                        let stroke_lock_alpha = stroke.lock_alpha();
                                        let mut dg = DabGenerator::new();
                                        dg.begin_stroke();
                                        for (idx, pt) in stroke.points.iter().enumerate() {
                                            let sp = StrokePoint {
                                                x: pt.x,
                                                y: pt.y,
                                                pressure: pt.pressure,
                                                tilt_x: pt.tilt_x,
                                                tilt_y: pt.tilt_y,
                                                time_ms: (idx as f64) * 4.0,
                                            };
                                            for dab in dg.add_point(&preset, stroke.color, sp) {
                                                let (min_tx, max_tx, min_ty, max_ty) =
                                                    touched_tile_range_for_dab(&dab);
                                                for ty in min_ty..=max_ty {
                                                    for tx in min_tx..=max_tx {
                                                        let coord = TileCoord { x: tx, y: ty };
                                                        if let Some(buf) = scratch.get_mut(&coord) {
                                                            rasterize_dab_into_tile(
                                                                buf,
                                                                coord,
                                                                &dab,
                                                                false,
                                                                stroke_lock_alpha,
                                                            );
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                        for dab in dg.finish_stroke(&preset, stroke.color) {
                                            let (min_tx, max_tx, min_ty, max_ty) =
                                                touched_tile_range_for_dab(&dab);
                                            for ty in min_ty..=max_ty {
                                                for tx in min_tx..=max_tx {
                                                    let coord = TileCoord { x: tx, y: ty };
                                                    if let Some(buf) = scratch.get_mut(&coord) {
                                                        rasterize_dab_into_tile(
                                                            buf,
                                                            coord,
                                                            &dab,
                                                            false,
                                                            stroke_lock_alpha,
                                                        );
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    let mut mixed_sorted: Vec<TileCoord> =
                                        mixed_tiles.into_iter().collect();
                                    mixed_sorted.sort();
                                    for coord in mixed_sorted {
                                        let before = t_tiles.get(&coord).copied();
                                        let after = scratch
                                            .remove(&coord)
                                            .and_then(|buf| store.pool_mut().insert(buf));
                                        if before != after {
                                            final_deltas.push(TileDelta {
                                                coord,
                                                before,
                                                after,
                                            });
                                        }
                                    }
                                }

                                final_deltas.sort_by_key(|d| d.coord);
                                tile_deltas = final_deltas;

                                let applied_coords: HashSet<TileCoord> =
                                    tile_deltas.iter().map(|d| d.coord).collect();
                                for &coord in &target_modified_tiles {
                                    if !applied_coords.contains(&coord) {
                                        preserved_target_tiles.push((node_id, coord));
                                    }
                                }
                                if !accepted_strokes.is_empty() {
                                    merged_tile_count += tile_deltas.len();
                                    commands.push(KernelCommand::MutateVectorStrokes {
                                        layer_id: node_id,
                                        ops: accepted_strokes
                                            .into_iter()
                                            .map(VectorOp::AddStroke)
                                            .collect(),
                                        tile_deltas,
                                    });
                                    layer_touched = true;
                                }
                            } else {
                                let applied_coords: HashSet<TileCoord> =
                                    tile_deltas.iter().map(|d| d.coord).collect();
                                for (&coord, &t_tid) in t_tiles.iter() {
                                    if b_tiles.get(&coord).copied() != Some(t_tid)
                                        && !applied_coords.contains(&coord)
                                    {
                                        preserved_target_tiles.push((node_id, coord));
                                    }
                                }
                                merged_tile_count += tile_deltas.len();
                                commands.push(KernelCommand::MutateVectorStrokes {
                                    layer_id: node_id,
                                    ops: added_on_proposal
                                        .into_iter()
                                        .cloned()
                                        .map(VectorOp::AddStroke)
                                        .collect(),
                                    tile_deltas,
                                });
                                layer_touched = true;
                            }
                        }
                    }
                    (
                        NodeContent::Text {
                            spec: b_spec,
                            cached_tiles: b_tiles,
                        },
                        NodeContent::Text {
                            spec: t_spec,
                            cached_tiles: t_tiles,
                        },
                        NodeContent::Text {
                            spec: p_spec,
                            cached_tiles: p_tiles,
                        },
                    ) => {
                        let prop_changed = p_spec != b_spec || p_tiles != b_tiles;
                        if prop_changed {
                            let target_changed = t_spec != b_spec || t_tiles != b_tiles;
                            let apply = if target_changed {
                                match strategy {
                                    MergeStrategy::FailOnConflict => {
                                        let conflicts: Vec<TileCoord> =
                                            p_tiles.keys().copied().collect();
                                        return Err(CommandError::MergeConflict {
                                            layer_id: node_id,
                                            conflicting_tiles: conflicts,
                                        });
                                    }
                                    MergeStrategy::PreferTarget => {
                                        for &coord in p_tiles.keys() {
                                            skipped_conflict_tiles.push((node_id, coord));
                                        }
                                        false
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
                                                kind: NodeKind::Text(p_spec.clone()),
                                                semantic: sem,
                                            },
                                        ));
                                        let fork_deltas: Vec<TileDelta> = p_tiles
                                            .iter()
                                            .map(|(&coord, &tid)| TileDelta {
                                                coord,
                                                before: None,
                                                after: Some(tid),
                                            })
                                            .collect();
                                        merged_tile_count += fork_deltas.len();
                                        if !fork_deltas.is_empty() {
                                            commands.push(KernelCommand::MutateSceneTree(
                                                TreeOp::SetTextSpec {
                                                    node_id: fork_id,
                                                    spec: p_spec.clone(),
                                                    tile_deltas: fork_deltas,
                                                },
                                            ));
                                        }
                                        forked_conflict_layers.push(fork_id);
                                        false
                                    }
                                    MergeStrategy::PreferProposal => true,
                                }
                            } else {
                                true
                            };
                            if apply {
                                let mut coords: HashSet<TileCoord> =
                                    t_tiles.keys().copied().collect();
                                coords.extend(p_tiles.keys().copied());
                                let mut sorted_coords: Vec<TileCoord> =
                                    coords.into_iter().collect();
                                sorted_coords.sort();
                                let mut deltas = Vec::new();
                                for coord in sorted_coords {
                                    let before = t_tiles.get(&coord).copied();
                                    let after = p_tiles.get(&coord).copied();
                                    if before != after {
                                        deltas.push(TileDelta {
                                            coord,
                                            before,
                                            after,
                                        });
                                    }
                                }
                                merged_tile_count += deltas.len();
                                commands.push(KernelCommand::MutateSceneTree(
                                    TreeOp::SetTextSpec {
                                        node_id,
                                        spec: p_spec.clone(),
                                        tile_deltas: deltas,
                                    },
                                ));
                                layer_touched = true;
                            }
                        }
                    }
                    (
                        NodeContent::Ruler(b_spec),
                        NodeContent::Ruler(t_spec),
                        NodeContent::Ruler(p_spec),
                    ) if p_spec != b_spec => {
                        let apply = if t_spec != b_spec {
                            match strategy {
                                MergeStrategy::FailOnConflict => {
                                    return Err(CommandError::MergeConflict {
                                        layer_id: node_id,
                                        conflicting_tiles: Vec::new(),
                                    });
                                }
                                MergeStrategy::PreferTarget => false,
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
                                            kind: NodeKind::Ruler(p_spec.clone()),
                                            semantic: sem,
                                        },
                                    ));
                                    forked_conflict_layers.push(fork_id);
                                    false
                                }
                                MergeStrategy::PreferProposal => true,
                            }
                        } else {
                            true
                        };
                        if apply {
                            commands.push(KernelCommand::MutateSceneTree(TreeOp::SetRulerSpec {
                                node_id,
                                spec: p_spec.clone(),
                            }));
                            layer_touched = true;
                        }
                    }
                    _ => {}
                }

                if !media_handled {
                    let empty_media = BTreeMap::new();
                    let b_media = base_node.media_tiles.as_deref().unwrap_or(&empty_media);
                    let t_media = target_node.media_tiles.as_deref().unwrap_or(&empty_media);
                    let p_media = prop_node.media_tiles.as_deref().unwrap_or(&empty_media);
                    if !b_media.is_empty() || !t_media.is_empty() || !p_media.is_empty() {
                        let (media_deltas, media_conflicts) =
                            diff_tiles_three_way(b_media, t_media, p_media, strategy);
                        if !media_conflicts.is_empty() {
                            match strategy {
                                MergeStrategy::FailOnConflict => {
                                    return Err(CommandError::MergeConflict {
                                        layer_id: node_id,
                                        conflicting_tiles: media_conflicts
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
                                    let fork_media_deltas: Vec<TileDelta> = media_conflicts
                                        .into_iter()
                                        .filter_map(|(coord, prop_tid)| {
                                            prop_tid.map(|tid| TileDelta {
                                                coord,
                                                before: None,
                                                after: Some(tid),
                                            })
                                        })
                                        .collect();
                                    if !fork_media_deltas.is_empty() {
                                        merged_tile_count += fork_media_deltas.len();
                                        commands.push(KernelCommand::PatchLayerMediaTiles {
                                            layer_id: fork_id,
                                            deltas: fork_media_deltas,
                                        });
                                    }
                                    forked_conflict_layers.push(fork_id);
                                }
                                MergeStrategy::PreferTarget => {
                                    skipped_conflict_tiles.extend(
                                        media_conflicts
                                            .into_iter()
                                            .map(|(coord, _)| (node_id, coord)),
                                    );
                                }
                                MergeStrategy::PreferProposal => {}
                            }
                        }

                        if !media_deltas.is_empty() {
                            merged_tile_count += media_deltas.len();
                            commands.push(KernelCommand::PatchLayerMediaTiles {
                                layer_id: node_id,
                                deltas: media_deltas,
                            });
                            layer_touched = true;
                        }
                    }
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
    // Prune descendants of already-deleted groups so DeleteNode is emitted once per deleted subtree root.
    let mut eligible_deletes: HashSet<NodeId> = HashSet::new();
    for (node_id, base_node) in base.nodes.iter() {
        if *node_id == base.root_id {
            continue;
        }
        if proposal.node(*node_id).is_none() {
            if let Some(target_node) = target.node(*node_id) {
                if strategy == MergeStrategy::PreferProposal
                    || (target_node == base_node
                        && target_subtree_unchanged_and_deleted_in_proposal(
                            &base, &target, &proposal, *node_id,
                        ))
                {
                    eligible_deletes.insert(*node_id);
                }
            }
        }
    }
    let effective_parent = |nid: NodeId| -> Option<NodeId> {
        reparented_parents
            .get(&nid)
            .copied()
            .or_else(|| target.node(nid).and_then(|n| n.parent))
    };
    let mut delete_roots: Vec<NodeId> = eligible_deletes
        .iter()
        .copied()
        .filter(|&nid| {
            let mut visited = HashSet::new();
            let mut cur = effective_parent(nid);
            while let Some(pid) = cur {
                if !visited.insert(pid) {
                    break;
                }
                if eligible_deletes.contains(&pid) {
                    return false;
                }
                cur = effective_parent(pid);
            }
            true
        })
        .collect();
    delete_roots.sort();
    for node_id in delete_roots {
        commands.push(KernelCommand::MutateSceneTree(TreeOp::DeleteNode {
            node_id,
        }));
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

    skipped_conflict_tiles.sort();
    skipped_conflict_tiles.dedup();
    preserved_target_tiles.sort();
    preserved_target_tiles.dedup();

    Ok(MergeReport {
        merge_commit,
        merged_layers,
        created_layers,
        forked_conflict_layers,
        merged_tile_count,
        skipped_conflict_tiles,
        preserved_target_tiles,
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
            MergeStrategy::PreferTarget => conflicts.push((coord, p)),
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
        NodeContent::Text { spec, .. } => NodeKind::Text(spec.clone()),
        NodeContent::Ruler(spec) => NodeKind::Ruler(spec.clone()),
    }
}

fn vector_stroke_touched_tiles(
    stroke: &VectorStroke,
    canvas_size: (u32, u32),
) -> HashSet<TileCoord> {
    let mut out = HashSet::new();
    if canvas_size.0 == 0 || canvas_size.1 == 0 {
        return out;
    }
    let max_canvas_tx = (canvas_size.0.div_ceil(TILE_SIZE) as i32) - 1;
    let max_canvas_ty = (canvas_size.1.div_ceil(TILE_SIZE) as i32) - 1;
    let preset = saier_brush::preset_for_vector_stroke(stroke);
    let mut dg = DabGenerator::new();
    dg.begin_stroke();
    let mut record = |dab: &saier_brush::BrushDab| {
        let (min_tx, max_tx, min_ty, max_ty) = touched_tile_range_for_dab(dab);
        for ty in min_ty.max(0)..=max_ty.min(max_canvas_ty) {
            for tx in min_tx.max(0)..=max_tx.min(max_canvas_tx) {
                out.insert(TileCoord { x: tx, y: ty });
            }
        }
    };
    for (idx, pt) in stroke.points.iter().enumerate() {
        let sp = StrokePoint {
            x: pt.x,
            y: pt.y,
            pressure: pt.pressure,
            tilt_x: pt.tilt_x,
            tilt_y: pt.tilt_y,
            time_ms: (idx as f64) * 4.0,
        };
        for dab in dg.add_point(&preset, stroke.color, sp) {
            record(&dab);
        }
    }
    for dab in dg.finish_stroke(&preset, stroke.color) {
        record(&dab);
    }
    out
}

fn target_subtree_unchanged_and_deleted_in_proposal(
    base: &DocumentSnapshot,
    target: &DocumentSnapshot,
    proposal: &DocumentSnapshot,
    root: NodeId,
) -> bool {
    let mut visited = HashSet::new();
    let mut stack = vec![root];
    while let Some(nid) = stack.pop() {
        if !visited.insert(nid) {
            continue;
        }
        let Some(t_node) = target.node(nid) else {
            continue;
        };
        let Some(b_node) = base.node(nid) else {
            return false;
        };
        if let Some(p_node) = proposal.node(nid) {
            if nid != root && p_node.parent != b_node.parent && t_node.parent == b_node.parent {
                continue;
            }
            return false;
        }
        if t_node != b_node {
            return false;
        }
        for &child in &t_node.children {
            stack.push(child);
        }
    }
    true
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
        watercolor_fringe_radius: ((node.watercolor_fringe_radius
            - saier_scene::DEFAULT_WATERCOLOR_FRINGE_RADIUS)
            .abs()
            > f32::EPSILON)
            .then_some(node.watercolor_fringe_radius),
        locked: node.locked.then_some(true),
        selection_source: node.selection_source.then_some(true),
        paper_texture: node.paper_texture.as_ref().map(|t| Some(t.clone())),
    }
}
