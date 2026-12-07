use std::collections::{HashMap, HashSet};

use saier_brush::{
    rasterize_dab_into_tile_with_tip, touched_tiles_for_dab, BrushDab, CustomBrushTexture,
    CustomBrushTip,
};
use saier_scene::{
    DocumentSnapshot, NodeId, Rect, RevisionId, SelectionMask, TileBuffer, TileCoord, TilePool,
};

use crate::command::{AuthorKind, CommitId, KernelCommand, StrokeMeta, TileDelta};
use crate::error::CommandError;
use crate::store::DocumentStore;

/// Layer-1 transient hot-path stroke session.
///
/// Mutates only local scratch tiles while keeping the base [`DocumentSnapshot`]
/// completely lock-free and untouched until pen-up commit.
#[derive(Clone, Debug)]
pub struct LiveStrokeSession {
    pub layer_id: NodeId,
    pub base_revision: RevisionId,
    scratch_tiles: HashMap<TileCoord, TileBuffer>,
    dirty_coords: HashSet<TileCoord>,
    lock_alpha: bool,
    erase: bool,
    dab_count: usize,
    bounds: Rect,
}

impl LiveStrokeSession {
    /// Starts a live stroke session against `snapshot` on a `Raster` layer.
    pub fn begin(
        snapshot: &DocumentSnapshot,
        layer_id: NodeId,
        erase: bool,
    ) -> Result<Self, CommandError> {
        let node = snapshot
            .node(layer_id)
            .ok_or(CommandError::NodeNotFound(layer_id))?;
        if !matches!(node.content, saier_scene::NodeContent::Raster { .. }) {
            return Err(CommandError::InvalidNodeKind {
                id: layer_id,
                expected: "Raster",
            });
        }
        Ok(Self {
            layer_id,
            base_revision: snapshot.revision_id,
            scratch_tiles: HashMap::new(),
            dirty_coords: HashSet::new(),
            lock_alpha: node.lock_alpha,
            erase,
            dab_count: 0,
            bounds: Rect::EMPTY,
        })
    }

    /// Applies a single brush dab onto scratch tiles, lazily cloning any touched
    /// tile from `base_snapshot` / `pool` on first touch.
    pub fn paint_dab(&mut self, base_snapshot: &DocumentSnapshot, pool: &TilePool, dab: &BrushDab) {
        self.paint_dab_masked(base_snapshot, pool, dab, None);
    }

    /// Applies a single brush dab onto scratch tiles, optionally clipped by `selection`.
    pub fn paint_dab_masked(
        &mut self,
        base_snapshot: &DocumentSnapshot,
        pool: &TilePool,
        dab: &BrushDab,
        selection: Option<&SelectionMask>,
    ) {
        self.paint_dab_masked_with_assets(base_snapshot, pool, dab, selection, None, None);
    }

    /// Applies a single brush dab with optional selection mask, custom paper grain, and custom bitmap tip.
    pub fn paint_dab_masked_with_assets(
        &mut self,
        base_snapshot: &DocumentSnapshot,
        pool: &TilePool,
        dab: &BrushDab,
        selection: Option<&SelectionMask>,
        custom_texture: Option<&CustomBrushTexture>,
        custom_tip: Option<&CustomBrushTip>,
    ) {
        let base_tiles = base_snapshot
            .node(self.layer_id)
            .and_then(|n| n.tiles())
            .map(std::sync::Arc::as_ref);

        for coord in touched_tiles_for_dab(dab) {
            let buf = self.scratch_tiles.entry(coord).or_insert_with(|| {
                base_tiles
                    .and_then(|tiles| tiles.get(&coord))
                    .and_then(|tile_id| pool.get(*tile_id))
                    .map(|arc_buf| (**arc_buf).clone())
                    .unwrap_or_default()
            });

            rasterize_dab_into_tile_with_tip(
                buf,
                coord,
                dab,
                self.erase,
                self.lock_alpha,
                selection,
                custom_texture,
                custom_tip,
            );
            self.dirty_coords.insert(coord);
        }

        self.dab_count += 1;
        let pad = dab.radius + 1.0;
        self.bounds = self.bounds.union(Rect {
            x: dab.x - pad,
            y: dab.y - pad,
            width: pad * 2.0,
            height: pad * 2.0,
        });
    }

    /// Number of dabs stamped during this live session.
    #[must_use]
    pub const fn dab_count(&self) -> usize {
        self.dab_count
    }

    /// Bounding box accumulated by dabs in this live session.
    #[must_use]
    pub const fn bounds(&self) -> Rect {
        self.bounds
    }

    /// Freezes modified scratch tiles into `store`'s [`TilePool`] and commits a single
    /// [`KernelCommand::PatchRasterTiles`] on `branch`.
    pub fn commit(
        mut self,
        store: &mut DocumentStore,
        branch: &str,
        author: AuthorKind,
        brush_preset_id: impl Into<String>,
        point_count: usize,
    ) -> Result<CommitId, CommandError> {
        let base_snap = store.snapshot(branch)?;
        let node = base_snap
            .node(self.layer_id)
            .ok_or(CommandError::NodeNotFound(self.layer_id))?;
        let existing_tiles = match &node.content {
            saier_scene::NodeContent::Raster { tiles } => tiles.as_ref(),
            _ => {
                return Err(CommandError::InvalidNodeKind {
                    id: self.layer_id,
                    expected: "Raster",
                });
            }
        };

        let mut coords: Vec<TileCoord> = self.dirty_coords.drain().collect();
        coords.sort();

        let mut deltas = Vec::new();
        for coord in coords {
            let before = existing_tiles.get(&coord).copied();
            let after = self
                .scratch_tiles
                .remove(&coord)
                .and_then(|buf| store.pool_mut().insert(buf));
            if before != after {
                deltas.push(TileDelta {
                    coord,
                    before,
                    after,
                });
            }
        }

        let preset_id = brush_preset_id.into();
        let label = if self.erase {
            format!("Erase stroke ({preset_id})")
        } else {
            format!("Brush stroke ({preset_id})")
        };

        store.commit(
            branch,
            label,
            author,
            KernelCommand::PatchRasterTiles {
                layer_id: self.layer_id,
                deltas,
                source_meta: Some(StrokeMeta {
                    brush_preset_id: preset_id,
                    point_count,
                    bounds: self.bounds,
                }),
            },
        )
    }
}
