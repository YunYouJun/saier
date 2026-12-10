use std::collections::{HashMap, HashSet};

use saier_brush::{
    rasterize_dab_into_tile_with_tips, touched_tile_range_for_dab, BrushDab, CustomBrushTexture,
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
    mask_mode: bool,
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
            mask_mode: false,
            dab_count: 0,
            bounds: Rect::EMPTY,
        })
    }

    /// Starts a live stroke session targeting the layer's alpha mask (`mask_tiles`).
    pub fn begin_mask(
        snapshot: &DocumentSnapshot,
        layer_id: NodeId,
        erase: bool,
    ) -> Result<Self, CommandError> {
        if layer_id == snapshot.root_id {
            return Err(CommandError::CannotDeleteRoot);
        }
        snapshot
            .node(layer_id)
            .ok_or(CommandError::NodeNotFound(layer_id))?;
        Ok(Self {
            layer_id,
            base_revision: snapshot.revision_id,
            scratch_tiles: HashMap::new(),
            dirty_coords: HashSet::new(),
            lock_alpha: false,
            erase,
            mask_mode: true,
            dab_count: 0,
            bounds: Rect::EMPTY,
        })
    }

    /// Returns `true` when this session paints into `mask_tiles` instead of layer pixels.
    #[must_use]
    pub const fn is_mask_mode(&self) -> bool {
        self.mask_mode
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
        self.paint_dab_masked_with_tips(
            base_snapshot,
            pool,
            dab,
            selection,
            custom_texture,
            custom_tip,
            None,
        );
    }

    /// Applies a single brush dab with optional selection mask, custom paper grain, primary tip,
    /// and secondary (dual-brush) tip.
    #[allow(clippy::too_many_arguments)]
    pub fn paint_dab_masked_with_tips(
        &mut self,
        base_snapshot: &DocumentSnapshot,
        pool: &TilePool,
        dab: &BrushDab,
        selection: Option<&SelectionMask>,
        custom_texture: Option<&CustomBrushTexture>,
        custom_tip: Option<&CustomBrushTip>,
        dual_tip: Option<&CustomBrushTip>,
    ) {
        let base_tiles = base_snapshot.node(self.layer_id).and_then(|n| {
            if self.mask_mode {
                n.mask_tiles.as_ref().map(std::sync::Arc::as_ref)
            } else {
                n.tiles().map(std::sync::Arc::as_ref)
            }
        });

        let (min_tx, max_tx, min_ty, max_ty) = touched_tile_range_for_dab(dab);
        for ty in min_ty..=max_ty {
            for tx in min_tx..=max_tx {
                let coord = TileCoord { x: tx, y: ty };
                let buf = self.scratch_tiles.entry(coord).or_insert_with(|| {
                    base_tiles
                        .and_then(|tiles| tiles.get(&coord))
                        .and_then(|tile_id| pool.get(*tile_id))
                        .map(|arc_buf| (*arc_buf).clone())
                        .unwrap_or_default()
                });

                rasterize_dab_into_tile_with_tips(
                    buf,
                    coord,
                    dab,
                    self.erase,
                    self.lock_alpha,
                    selection,
                    custom_texture,
                    custom_tip,
                    dual_tip,
                );
                self.dirty_coords.insert(coord);
            }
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

    /// Applies a batch of brush dabs onto scratch tiles, parallelizing across touched tiles
    /// when multiple tiles are hit by large brushes (`radius >= 24.0`).
    pub fn paint_dabs_masked_with_assets(
        &mut self,
        base_snapshot: &DocumentSnapshot,
        pool: &TilePool,
        dabs: &[BrushDab],
        selection: Option<&SelectionMask>,
        custom_texture: Option<&CustomBrushTexture>,
        custom_tip: Option<&CustomBrushTip>,
    ) {
        self.paint_dabs_masked_with_tips(
            base_snapshot,
            pool,
            dabs,
            selection,
            custom_texture,
            custom_tip,
            None,
        );
    }

    /// Applies a batch of brush dabs onto scratch tiles with optional primary and dual-brush tips,
    /// parallelizing across touched tiles when multiple tiles are hit by large brushes (`radius >= 24.0`).
    #[allow(clippy::too_many_arguments)]
    pub fn paint_dabs_masked_with_tips(
        &mut self,
        base_snapshot: &DocumentSnapshot,
        pool: &TilePool,
        dabs: &[BrushDab],
        selection: Option<&SelectionMask>,
        custom_texture: Option<&CustomBrushTexture>,
        custom_tip: Option<&CustomBrushTip>,
        dual_tip: Option<&CustomBrushTip>,
    ) {
        if dabs.is_empty() {
            return;
        }
        if dabs.len() == 1 {
            let dab = &dabs[0];
            let (min_tx, max_tx, min_ty, max_ty) = touched_tile_range_for_dab(dab);
            let tile_count =
                ((max_tx - min_tx + 1).max(0) as usize) * ((max_ty - min_ty + 1).max(0) as usize);
            if tile_count < 2 || dab.radius < 24.0 {
                self.paint_dab_masked_with_tips(
                    base_snapshot,
                    pool,
                    dab,
                    selection,
                    custom_texture,
                    custom_tip,
                    dual_tip,
                );
                return;
            }
        }

        let base_tiles = base_snapshot.node(self.layer_id).and_then(|n| {
            if self.mask_mode {
                n.mask_tiles.as_ref().map(std::sync::Arc::as_ref)
            } else {
                n.tiles().map(std::sync::Arc::as_ref)
            }
        });

        let mut max_radius = 0.0_f32;
        let mut batch_coords = Vec::new();
        for dab in dabs {
            max_radius = max_radius.max(dab.radius);
            let (min_tx, max_tx, min_ty, max_ty) = touched_tile_range_for_dab(dab);
            for ty in min_ty..=max_ty {
                for tx in min_tx..=max_tx {
                    let coord = TileCoord { x: tx, y: ty };
                    if self.dirty_coords.insert(coord) || !batch_coords.contains(&coord) {
                        batch_coords.push(coord);
                    }
                    self.scratch_tiles.entry(coord).or_insert_with(|| {
                        base_tiles
                            .and_then(|tiles| tiles.get(&coord))
                            .and_then(|tile_id| pool.get(*tile_id))
                            .map(|arc_buf| (*arc_buf).clone())
                            .unwrap_or_default()
                    });
                }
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

        if batch_coords.len() >= 2 && max_radius >= 24.0 {
            let mut extracted: Vec<(TileCoord, TileBuffer)> = batch_coords
                .iter()
                .filter_map(|&c| self.scratch_tiles.remove(&c).map(|b| (c, b)))
                .collect();
            let erase = self.erase;
            let lock_alpha = self.lock_alpha;
            std::thread::scope(|s| {
                for (coord, buf) in &mut extracted {
                    let coord = *coord;
                    s.spawn(move || {
                        for dab in dabs {
                            let (min_tx, max_tx, min_ty, max_ty) = touched_tile_range_for_dab(dab);
                            if coord.x >= min_tx
                                && coord.x <= max_tx
                                && coord.y >= min_ty
                                && coord.y <= max_ty
                            {
                                rasterize_dab_into_tile_with_tips(
                                    buf,
                                    coord,
                                    dab,
                                    erase,
                                    lock_alpha,
                                    selection,
                                    custom_texture,
                                    custom_tip,
                                    dual_tip,
                                );
                            }
                        }
                    });
                }
            });
            for (coord, buf) in extracted {
                self.scratch_tiles.insert(coord, buf);
            }
        } else {
            for dab in dabs {
                let (min_tx, max_tx, min_ty, max_ty) = touched_tile_range_for_dab(dab);
                for ty in min_ty..=max_ty {
                    for tx in min_tx..=max_tx {
                        let coord = TileCoord { x: tx, y: ty };
                        if let Some(buf) = self.scratch_tiles.get_mut(&coord) {
                            rasterize_dab_into_tile_with_tips(
                                buf,
                                coord,
                                dab,
                                self.erase,
                                self.lock_alpha,
                                selection,
                                custom_texture,
                                custom_tip,
                                dual_tip,
                            );
                        }
                    }
                }
            }
        }
    }

    /// Applies a batch of brush dabs onto scratch tiles using an optional tile accelerator
    /// (such as a GPU compute dispatch) per touched tile, falling back to CPU rasterization if
    /// the accelerator returns `None`.
    pub fn paint_dabs_with_tile_accelerator(
        &mut self,
        base_snapshot: &DocumentSnapshot,
        pool: &TilePool,
        dabs: &[BrushDab],
        mut accelerate: impl FnMut(
            TileCoord,
            &TileBuffer,
            &[BrushDab],
            bool,
            bool,
        ) -> Option<TileBuffer>,
    ) {
        if dabs.is_empty() {
            return;
        }
        let base_tiles = base_snapshot.node(self.layer_id).and_then(|n| {
            if self.mask_mode {
                n.mask_tiles.as_ref().map(std::sync::Arc::as_ref)
            } else {
                n.tiles().map(std::sync::Arc::as_ref)
            }
        });

        let mut touched: HashMap<TileCoord, Vec<BrushDab>> = HashMap::new();
        for dab in dabs {
            let (min_tx, max_tx, min_ty, max_ty) = touched_tile_range_for_dab(dab);
            for ty in min_ty..=max_ty {
                for tx in min_tx..=max_tx {
                    let coord = TileCoord { x: tx, y: ty };
                    self.dirty_coords.insert(coord);
                    self.scratch_tiles.entry(coord).or_insert_with(|| {
                        base_tiles
                            .and_then(|tiles| tiles.get(&coord))
                            .and_then(|tile_id| pool.get(*tile_id))
                            .map(|arc_buf| (*arc_buf).clone())
                            .unwrap_or_default()
                    });
                    touched.entry(coord).or_default().push(*dab);
                }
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

        for (coord, tile_dabs) in touched {
            if let Some(buf) = self.scratch_tiles.get_mut(&coord) {
                if let Some(accelerated) =
                    accelerate(coord, buf, &tile_dabs, self.erase, self.lock_alpha)
                {
                    *buf = accelerated;
                } else {
                    for dab in &tile_dabs {
                        rasterize_dab_into_tile_with_tips(
                            buf,
                            coord,
                            dab,
                            self.erase,
                            self.lock_alpha,
                            None,
                            None,
                            None,
                            None,
                        );
                    }
                }
            }
        }
    }

    /// Applies `dabs` using a single batched tile accelerator across all touched tiles.
    ///
    /// Returns `true` if the batch accelerator handled all touched tiles; returns `false`
    /// without mutating session state if the caller should fall back to CPU rasterization.
    pub fn paint_dabs_with_batch_accelerator(
        &mut self,
        base_snapshot: &DocumentSnapshot,
        pool: &TilePool,
        dabs: &[BrushDab],
        accelerate_batch: impl FnOnce(
            &[(TileCoord, TileBuffer)],
            &[BrushDab],
            bool,
            bool,
        ) -> Option<Vec<(TileCoord, TileBuffer)>>,
    ) -> bool {
        if dabs.is_empty() {
            return true;
        }
        let base_tiles = base_snapshot.node(self.layer_id).and_then(|n| {
            if self.mask_mode {
                n.mask_tiles.as_ref().map(std::sync::Arc::as_ref)
            } else {
                n.tiles().map(std::sync::Arc::as_ref)
            }
        });

        let mut coords: Vec<TileCoord> = Vec::new();
        let mut seen: HashSet<TileCoord> = HashSet::new();
        for dab in dabs {
            let (min_tx, max_tx, min_ty, max_ty) = touched_tile_range_for_dab(dab);
            for ty in min_ty..=max_ty {
                for tx in min_tx..=max_tx {
                    let coord = TileCoord { x: tx, y: ty };
                    if seen.insert(coord) {
                        coords.push(coord);
                    }
                }
            }
        }

        let input_tiles: Vec<(TileCoord, TileBuffer)> = coords
            .iter()
            .map(|&coord| {
                let buf = self
                    .scratch_tiles
                    .get(&coord)
                    .cloned()
                    .or_else(|| {
                        base_tiles
                            .and_then(|tiles| tiles.get(&coord))
                            .and_then(|tile_id| pool.get(*tile_id))
                            .map(|arc_buf| (*arc_buf).clone())
                    })
                    .unwrap_or_default();
                (coord, buf)
            })
            .collect();

        let Some(updated) = accelerate_batch(&input_tiles, dabs, self.erase, self.lock_alpha)
        else {
            return false;
        };

        for (coord, buf) in updated {
            self.dirty_coords.insert(coord);
            self.scratch_tiles.insert(coord, buf);
        }
        for dab in dabs {
            self.dab_count += 1;
            let pad = dab.radius + 1.0;
            self.bounds = self.bounds.union(Rect {
                x: dab.x - pad,
                y: dab.y - pad,
                width: pad * 2.0,
                height: pad * 2.0,
            });
        }
        true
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

    /// Read-only access to the live scratch tiles for zero-clone preview compositing.
    #[must_use]
    pub fn scratch_tiles(&self) -> &HashMap<TileCoord, TileBuffer> {
        &self.scratch_tiles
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

        let mut coords: Vec<TileCoord> = self.dirty_coords.drain().collect();
        coords.sort();

        if self.mask_mode {
            let empty_map = std::collections::BTreeMap::new();
            let existing_mask = node
                .mask_tiles
                .as_ref()
                .map_or(&empty_map, std::sync::Arc::as_ref);
            let mut deltas = Vec::new();
            for coord in coords {
                let before = existing_mask.get(&coord).copied();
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
            let label = format!("Mask stroke ({preset_id})");
            return store.commit(
                branch,
                label,
                author,
                KernelCommand::PatchLayerMaskTiles {
                    layer_id: self.layer_id,
                    deltas,
                },
            );
        }

        let existing_tiles = match &node.content {
            saier_scene::NodeContent::Raster { tiles } => tiles.as_ref(),
            _ => {
                return Err(CommandError::InvalidNodeKind {
                    id: self.layer_id,
                    expected: "Raster",
                });
            }
        };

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
