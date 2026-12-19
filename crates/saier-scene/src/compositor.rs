use std::collections::HashMap;

use crate::color::{encoded_to_linear_gamut, linear_to_encoded_gamut};
use crate::node::{clamp_watercolor_fringe_radius, AdjustmentSpec, NodeContent, SceneNode};
use crate::snapshot::DocumentSnapshot;
use crate::tile::{
    linear_to_srgb_encoder, linear_to_srgb_f32, srgb_to_linear_f32, srgb_u8_to_linear, u16_to_f32,
    TileBuffer, TilePool, TileSource, MEDIA_CH_GLOSS, MEDIA_CH_HEIGHT,
};
use crate::types::{
    Affine2D, BlendMode, ColorGamut, ImpastoLighting, NodeId, RectU32, RevisionId, TileCoord,
    TILE_SIZE,
};

type LayerTileOverride<'a> = (NodeId, &'a HashMap<TileCoord, TileBuffer>);

/// Composites a region of interest from `snapshot` into straight sRGB RGBA8 bytes.
#[must_use]
pub fn composite_roi<T: TileSource + Sync>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    roi: RectU32,
) -> Vec<u8> {
    composite_roi_inner(snapshot, pool, roi, None, None, None, None)
}

/// Composites a region of interest from `snapshot` with an in-memory tile override for one layer
/// (used for zero-clone live stroke & eraser compositing).
#[must_use]
pub fn composite_roi_with_layer_override<T: TileSource + Sync>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    roi: RectU32,
    layer_override: Option<(NodeId, &HashMap<TileCoord, TileBuffer>)>,
) -> Vec<u8> {
    composite_roi_inner(snapshot, pool, roi, None, layer_override, None, None)
}

/// Composites a region of interest with optional overrides for both layer pixels and mask tiles.
#[must_use]
pub fn composite_roi_with_overrides<T: TileSource + Sync>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    roi: RectU32,
    layer_override: Option<(NodeId, &HashMap<TileCoord, TileBuffer>)>,
    mask_override: Option<(NodeId, &HashMap<TileCoord, TileBuffer>)>,
) -> Vec<u8> {
    composite_roi_inner(
        snapshot,
        pool,
        roi,
        None,
        layer_override,
        mask_override,
        None,
    )
}

/// Composites a region of interest with optional overrides for layer pixels, mask tiles, and media tiles.
#[must_use]
pub fn composite_roi_with_media_override<T: TileSource + Sync>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    roi: RectU32,
    layer_override: Option<(NodeId, &HashMap<TileCoord, TileBuffer>)>,
    mask_override: Option<(NodeId, &HashMap<TileCoord, TileBuffer>)>,
    media_override: Option<(NodeId, &HashMap<TileCoord, TileBuffer>)>,
) -> Vec<u8> {
    composite_roi_inner(
        snapshot,
        pool,
        roi,
        None,
        layer_override,
        mask_override,
        media_override,
    )
}

/// Composites a region of interest into straight sRGB RGBA8 bytes, optionally
/// drawing a 1px coordinate grid every `grid_step_px` document pixels for AI spatial alignment.
#[must_use]
pub fn composite_roi_with_grid<T: TileSource + Sync>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    roi: RectU32,
    grid_step_px: Option<u32>,
) -> Vec<u8> {
    composite_roi_inner(snapshot, pool, roi, grid_step_px, None, None, None)
}

/// Center-sample a flat normal-blend stack without compositing a full-size frame.
/// Returns None when effects or layer dependencies require the general compositor.
#[must_use]
pub fn sample_flat_preview<T: TileSource>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    width: u32,
    height: u32,
) -> Option<Vec<u8>> {
    let (cw, ch) = snapshot.canvas_size;
    // Bound the additional linear scratch buffer to 16 MiB.
    if width == 0
        || height == 0
        || width > cw
        || height > ch
        || width.saturating_mul(height) > 1024 * 1024
    {
        return None;
    }
    let root = snapshot.node(snapshot.root_id)?;
    let mut layers = Vec::new();
    for &id in &root.children {
        let node = snapshot.node(id)?;
        if !node.visible || node.opacity <= 0.0 {
            continue;
        }
        if node.clipping_mask
            || node.blend_mode != BlendMode::Normal
            || !node.transform.is_identity()
            || node.mask_tiles.is_some()
            || node.media_tiles.is_some()
            || node.watercolor_fringe > 0.001
            || node.paper_texture.is_some()
        {
            return None;
        }
        layers.push((node.tiles()?, node.opacity.clamp(0.0, 1.0)));
    }
    // Preserve the recorder's exact floating-point rounding at tile boundaries.
    let axis = |src: u32, dst: u32| -> Vec<u32> {
        (0..dst)
            .map(|p| ((((p as f64 + 0.5) / dst as f64) * src as f64).floor() as u32).min(src - 1))
            .collect()
    };
    let xs = axis(cw, width);
    let ys = axis(ch, height);
    let span = |axis: &[u32], tile: i32| {
        let start = axis.partition_point(|&p| ((p / TILE_SIZE) as i32) < tile);
        let end = axis.partition_point(|&p| ((p / TILE_SIZE) as i32) <= tile);
        start..end
    };
    let gamut = snapshot.encoded_layer_blend_gamut();
    let mut acc = vec![[0.0; 4]; width as usize * height as usize];
    for (tiles, opacity) in layers {
        for (coord, &id) in tiles.iter() {
            let cols = span(&xs, coord.x);
            let rows = span(&ys, coord.y);
            if cols.is_empty() || rows.is_empty() {
                continue;
            }
            let tile = pool.get_tile(id)?;
            for y in rows {
                let row = (ys[y] % TILE_SIZE) * TILE_SIZE;
                for x in cols.clone() {
                    let px = tile.as_pixels()[(row + xs[x] % TILE_SIZE) as usize];
                    if px[3] == 0 {
                        continue;
                    }
                    let dst = &mut acc[y * width as usize + x];
                    let src = px.map(|v| u16_to_f32(v) * opacity);
                    *dst = blend_layer_pixel(*dst, src, BlendMode::Normal, gamut);
                }
            }
        }
    }
    let mut out = vec![0; acc.len() * 4];
    linear_acc_to_srgb_into(&acc, RectU32::new(0, 0, width, height), None, &mut out);
    Some(out)
}

fn composite_roi_inner<T: TileSource + Sync>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    roi: RectU32,
    grid_step_px: Option<u32>,
    layer_override: Option<LayerTileOverride<'_>>,
    mask_override: Option<LayerTileOverride<'_>>,
    media_override: Option<LayerTileOverride<'_>>,
) -> Vec<u8> {
    let Some(root) = snapshot.node(snapshot.root_id) else {
        let pixel_count = (roi.width as usize) * (roi.height as usize);
        return vec![0u8; pixel_count * 4];
    };
    composite_child_slice_rgba8(
        snapshot,
        pool,
        &root.children,
        roi,
        grid_step_px,
        layer_override,
        mask_override,
        media_override,
    )
}

/// Composites the document layers below `target_layer` and (when visible Normal-blended layers
/// exist above it) the layers above `target_layer` as straight sRGB RGBA8 buffers for `roi`.
#[must_use]
pub fn composite_roi_split_around_layer<T: TileSource + Sync>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    roi: RectU32,
    target_layer: NodeId,
) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
    let root = snapshot.node(snapshot.root_id)?;
    let idx = root.children.iter().position(|&id| id == target_layer)?;
    let below_ids = &root.children[..idx];
    let above_ids = &root.children[(idx + 1)..];
    let has_visible_above = above_ids
        .iter()
        .filter_map(|id| snapshot.node(*id))
        .any(|n| n.visible && n.opacity > 0.0 && !matches!(n.content, NodeContent::Ruler(_)));

    let below_rgba8 =
        composite_child_slice_rgba8(snapshot, pool, below_ids, roi, None, None, None, None);
    let above_rgba8 = if has_visible_above {
        Some(composite_child_slice_rgba8(
            snapshot, pool, above_ids, roi, None, None, None, None,
        ))
    } else {
        None
    };
    Some((below_rgba8, above_rgba8))
}

#[allow(clippy::too_many_arguments)]
fn composite_child_slice_rgba8<T: TileSource + Sync>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    child_ids: &[NodeId],
    roi: RectU32,
    grid_step_px: Option<u32>,
    layer_override: Option<LayerTileOverride<'_>>,
    mask_override: Option<LayerTileOverride<'_>>,
    media_override: Option<LayerTileOverride<'_>>,
) -> Vec<u8> {
    let pixel_count = (roi.width as usize) * (roi.height as usize);
    if pixel_count == 0 {
        return Vec::new();
    }

    let mut out = vec![0u8; pixel_count * 4];
    if pixel_count >= 65_536 && roi.height >= 64 {
        let threads = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(8)
            .min((roi.height / 32) as usize);
        if threads > 1 {
            let band_rows = (roi.height as usize).div_ceil(threads);
            let row_bytes = (roi.width as usize) * 4;
            let chunk_bytes = band_rows * row_bytes;
            std::thread::scope(|s| {
                for (band_idx, dst_band) in out.chunks_mut(chunk_bytes).enumerate() {
                    let y_off = (band_idx * band_rows) as u32;
                    let band_h = (dst_band.len() / row_bytes) as u32;
                    if band_h == 0 {
                        continue;
                    }
                    let sub_roi = RectU32::new(roi.x, roi.y + y_off, roi.width, band_h);
                    s.spawn(move || {
                        let mut acc =
                            vec![[0.0_f32; 4]; (sub_roi.width as usize) * (band_h as usize)];
                        composite_child_slice(
                            snapshot,
                            pool,
                            child_ids,
                            sub_roi,
                            &mut acc,
                            layer_override,
                            mask_override,
                            media_override,
                        );
                        linear_acc_to_srgb_into(&acc, sub_roi, grid_step_px, dst_band);
                    });
                }
            });
            return out;
        }
    }

    // The tiled overview requests thousands of independent 1x1 samples.
    let mut single = [[0.0_f32; 4]];
    let mut heap;
    let linear_acc = if pixel_count == 1 {
        &mut single[..]
    } else {
        heap = vec![[0.0_f32; 4]; pixel_count];
        &mut heap[..]
    };
    composite_child_slice(
        snapshot,
        pool,
        child_ids,
        roi,
        linear_acc,
        layer_override,
        mask_override,
        media_override,
    );
    linear_acc_to_srgb_into(linear_acc, roi, grid_step_px, &mut out);
    out
}

#[inline]
fn linear_acc_to_srgb_into(
    linear_acc: &[[f32; 4]],
    roi: RectU32,
    grid_step_px: Option<u32>,
    out: &mut [u8],
) {
    let encode = linear_to_srgb_encoder();
    let rgba = |[r, g, b, a]: [f32; 4]| {
        let alpha = a.clamp(0.0, 1.0);
        if alpha > 1e-6 {
            let inv_a = 1.0 / alpha;
            [
                encode(r * inv_a),
                encode(g * inv_a),
                encode(b * inv_a),
                (alpha * 255.0 + 0.5) as u8,
            ]
        } else {
            [0; 4]
        }
    };
    let (out_chunks, _) = out.as_chunks_mut::<4>();
    let pixels = linear_acc.iter().copied().zip(out_chunks);
    if let Some(step) = grid_step_px.filter(|&s| s > 0) {
        let width = roi.width;
        for (idx, (px, dst)) in pixels.enumerate() {
            let [mut r, mut g, mut b, mut a] = rgba(px);
            let local_x = (idx as u32) % width;
            let local_y = (idx as u32) / width;
            let doc_x = roi.x + local_x;
            let doc_y = roi.y + local_y;
            if doc_x.is_multiple_of(step) || doc_y.is_multiple_of(step) {
                r = ((u16::from(r) * 3 + 96) / 4) as u8;
                g = ((u16::from(g) * 3 + 192) / 4) as u8;
                b = ((u16::from(b) * 3 + 224) / 4) as u8;
                a = a.max(128);
            }

            *dst = [r, g, b, a];
        }
    } else {
        for (px, dst) in pixels {
            *dst = rgba(px);
        }
    }
}

/// Partition cache splitting the document stack around `active_layer` (`below_linear + active + above`).
///
/// Rebuilt once per committed revision or active-layer change so live strokes composite in O(1)
/// relative to lower layers.
#[derive(Clone, Debug)]
pub struct ActiveLayerCompositeCache {
    revision_id: RevisionId,
    active_layer: NodeId,
    width: u32,
    height: u32,
    below_linear: Vec<[f32; 4]>,
    below_has_content: bool,
    above_ids: Vec<NodeId>,
    active_opacity: f32,
    active_blend_mode: BlendMode,
    encoded_gamut: Option<ColorGamut>,
    valid: bool,
}

impl Default for ActiveLayerCompositeCache {
    fn default() -> Self {
        Self {
            revision_id: RevisionId(0),
            active_layer: NodeId(0),
            width: 0,
            height: 0,
            below_linear: Vec::new(),
            below_has_content: false,
            above_ids: Vec::new(),
            active_opacity: 1.0,
            active_blend_mode: BlendMode::Normal,
            encoded_gamut: None,
            valid: false,
        }
    }
}

impl ActiveLayerCompositeCache {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn invalidate(&mut self) {
        self.valid = false;
    }

    #[must_use]
    pub const fn is_valid_for(
        &self,
        revision_id: RevisionId,
        active_layer: NodeId,
        canvas_size: (u32, u32),
    ) -> bool {
        self.valid
            && self.revision_id.0 == revision_id.0
            && self.active_layer.0 == active_layer.0
            && self.width == canvas_size.0
            && self.height == canvas_size.1
    }

    /// Rebuilds the below-layer linear accumulation buffer when `(revision_id, active_layer)` changes.
    pub fn ensure_valid(
        &mut self,
        snapshot: &DocumentSnapshot,
        pool: &TilePool,
        active_layer: NodeId,
    ) {
        let encoded_gamut = snapshot.encoded_layer_blend_gamut();
        if self.is_valid_for(snapshot.revision_id, active_layer, snapshot.canvas_size)
            && self.encoded_gamut == encoded_gamut
        {
            return;
        }
        self.valid = false;
        let (w, h) = snapshot.canvas_size;
        let pixel_count = (w as usize) * (h as usize);
        if pixel_count == 0 {
            return;
        }

        let Some(root) = snapshot.node(snapshot.root_id) else {
            return;
        };
        let Some(active_idx) = root.children.iter().position(|&id| id == active_layer) else {
            return;
        };
        let Some(active_node) = snapshot.node(active_layer) else {
            return;
        };
        if !active_node.visible
            || active_node.opacity <= 0.0
            || active_node.clipping_mask
            || active_node.tiles().is_none()
            || active_node.mask_tiles.is_some()
            || (snapshot.impasto_lighting.is_active() && active_node.media_tiles.is_some())
            || active_node.watercolor_fringe > 0.001
            || active_node
                .paper_texture
                .as_ref()
                .is_some_and(|t| t.is_active())
            || !active_node.transform.is_identity()
        {
            return;
        }
        let next_is_clipping = root.children[(active_idx + 1)..]
            .iter()
            .filter_map(|id| snapshot.node(*id))
            .next()
            .is_some_and(|n| n.clipping_mask);
        if next_is_clipping {
            return;
        }

        let below_ids = &root.children[..active_idx];
        let has_visible_below = below_ids
            .iter()
            .filter_map(|id| snapshot.node(*id))
            .any(|n| n.visible && n.opacity > 0.0);

        if self.below_linear.len() != pixel_count {
            self.below_linear.resize(pixel_count, [0.0; 4]);
        } else {
            self.below_linear.fill([0.0; 4]);
        }

        if has_visible_below {
            let row_len = w as usize;
            let threads = std::thread::available_parallelism()
                .map_or(1, |n| n.get())
                .min(8)
                .min((h / 32).max(1) as usize);
            if threads > 1 && h >= 64 {
                let band_rows = (h as usize).div_ceil(threads);
                let chunk_len = band_rows * row_len;
                std::thread::scope(|s| {
                    for (band_idx, band) in self.below_linear.chunks_mut(chunk_len).enumerate() {
                        let y_off = (band_idx * band_rows) as u32;
                        let band_h = (band.len() / row_len) as u32;
                        if band_h == 0 {
                            continue;
                        }
                        let sub_roi = RectU32::new(0, y_off, w, band_h);
                        s.spawn(move || {
                            composite_child_slice(
                                snapshot, pool, below_ids, sub_roi, band, None, None, None,
                            );
                        });
                    }
                });
            } else {
                composite_child_slice(
                    snapshot,
                    pool,
                    below_ids,
                    RectU32::new(0, 0, w, h),
                    &mut self.below_linear,
                    None,
                    None,
                    None,
                );
            }
        }

        self.above_ids.clear();
        for &cid in &root.children[(active_idx + 1)..] {
            if let Some(n) = snapshot.node(cid) {
                if n.visible && n.opacity > 0.0 {
                    self.above_ids.push(cid);
                }
            }
        }

        self.revision_id = snapshot.revision_id;
        self.active_layer = active_layer;
        self.width = w;
        self.height = h;
        self.below_has_content = has_visible_below;
        self.active_opacity = active_node.opacity.clamp(0.0, 1.0);
        self.active_blend_mode = active_node.blend_mode;
        self.encoded_gamut = encoded_gamut;
        self.valid = true;
    }

    /// Composites `roi` using the cached `below_linear`, `active_layer` (with `override_tiles`),
    /// and any visible layers above `active_layer`. Returns `None` if the cache is invalid.
    #[must_use]
    pub fn composite_live_roi(
        &self,
        snapshot: &DocumentSnapshot,
        pool: &TilePool,
        roi: RectU32,
        override_tiles: Option<&HashMap<TileCoord, TileBuffer>>,
    ) -> Option<Vec<u8>> {
        if !self.valid
            || self.revision_id.0 != snapshot.revision_id.0
            || self.width != snapshot.canvas_size.0
            || self.height != snapshot.canvas_size.1
            || self.encoded_gamut != snapshot.encoded_layer_blend_gamut()
        {
            return None;
        }
        let pixel_count = (roi.width as usize) * (roi.height as usize);
        if pixel_count == 0 {
            return Some(Vec::new());
        }
        if roi.x + roi.width > self.width || roi.y + roi.height > self.height {
            return None;
        }

        let mut acc = vec![[0.0_f32; 4]; pixel_count];
        if self.below_has_content {
            let roi_w = roi.width as usize;
            let full_w = self.width as usize;
            for row in 0..roi.height as usize {
                let src_start = ((roi.y as usize) + row) * full_w + (roi.x as usize);
                let dst_start = row * roi_w;
                acc[dst_start..dst_start + roi_w]
                    .copy_from_slice(&self.below_linear[src_start..src_start + roi_w]);
            }
        }

        let active_node = snapshot.node(self.active_layer)?;
        let active_tiles = active_node.tiles()?;
        if self.active_blend_mode == BlendMode::Normal {
            blend_tiles_normal_onto_roi(
                active_tiles,
                override_tiles,
                pool,
                roi,
                self.active_opacity,
                &mut acc,
                self.encoded_gamut,
            );
        } else {
            let mut layer_buf = vec![[0.0_f32; 4]; pixel_count];
            sample_tiles_into_roi(
                active_tiles,
                override_tiles,
                pool,
                roi,
                self.active_opacity,
                &mut layer_buf,
            );
            blend_buffer_onto(
                &mut acc,
                &layer_buf,
                self.active_blend_mode,
                None,
                self.encoded_gamut,
            );
        }

        if !self.above_ids.is_empty() {
            composite_child_slice(
                snapshot,
                pool,
                &self.above_ids,
                roi,
                &mut acc,
                None,
                None,
                None,
            );
        }

        let mut out = vec![0u8; pixel_count * 4];
        linear_acc_to_srgb_into(&acc, roi, None, &mut out);
        Some(out)
    }
}

#[allow(clippy::too_many_arguments)]
fn composite_children<T: TileSource>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    parent_id: NodeId,
    roi: RectU32,
    acc: &mut [[f32; 4]],
    layer_override: Option<LayerTileOverride<'_>>,
    mask_override: Option<LayerTileOverride<'_>>,
    media_override: Option<LayerTileOverride<'_>>,
) {
    let Some(parent) = snapshot.node(parent_id) else {
        return;
    };
    composite_child_slice(
        snapshot,
        pool,
        &parent.children,
        roi,
        acc,
        layer_override,
        mask_override,
        media_override,
    );
}

#[allow(clippy::too_many_arguments)]
fn composite_child_slice<T: TileSource>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    child_ids: &[NodeId],
    roi: RectU32,
    acc: &mut [[f32; 4]],
    layer_override: Option<LayerTileOverride<'_>>,
    mask_override: Option<LayerTileOverride<'_>>,
    media_override: Option<LayerTileOverride<'_>>,
) {
    let mut clip_base_alpha: Option<Vec<f32>> = None;
    let encoded_gamut = snapshot.encoded_layer_blend_gamut();

    for (idx, &child_id) in child_ids.iter().enumerate() {
        let Some(child) = snapshot.node(child_id) else {
            continue;
        };
        if matches!(child.content, NodeContent::Ruler(_)) {
            continue;
        }
        let next_is_clipping = child_ids[(idx + 1)..]
            .iter()
            .filter_map(|id| snapshot.node(*id))
            .find(|n| !matches!(n.content, NodeContent::Ruler(_)))
            .is_some_and(|n| n.clipping_mask);

        if let NodeContent::Adjustment(spec) = &child.content {
            if child.visible && child.opacity > 0.0 {
                let mask_buf = sample_node_mask(child, pool, roi, mask_override);
                let clip_alpha = if child.clipping_mask {
                    clip_base_alpha.as_deref()
                } else {
                    None
                };
                apply_adjustment_to_buffer(
                    acc,
                    spec,
                    child.opacity.clamp(0.0, 1.0),
                    mask_buf.as_deref(),
                    clip_alpha,
                );
            }
            if !child.clipping_mask {
                clip_base_alpha = if next_is_clipping {
                    Some(vec![0.0; acc.len()])
                } else {
                    None
                };
            }
            continue;
        }

        let has_active_mask = child.mask_enabled
            && (child.mask_tiles.is_some()
                || mask_override.is_some_and(|(mid, _)| mid == child.id));
        let has_active_media = snapshot.impasto_lighting.is_active()
            && (child.media_tiles.is_some()
                || media_override.is_some_and(|(mid, _)| mid == child.id));

        if !child.clipping_mask
            && !next_is_clipping
            && matches!(child.content, crate::node::NodeContent::Group)
            && child.blend_mode == BlendMode::PassThrough
            && (child.opacity - 1.0).abs() <= 1e-4
            && child.transform.is_identity()
            && !has_active_mask
            && !has_active_media
            && child.watercolor_fringe <= 0.001
            && !child.paper_texture.as_ref().is_some_and(|t| t.is_active())
        {
            if child.visible && child.opacity > 0.0 {
                composite_children(
                    snapshot,
                    pool,
                    child.id,
                    roi,
                    acc,
                    layer_override,
                    mask_override,
                    media_override,
                );
            }
            clip_base_alpha = None;
            continue;
        }

        if !child.clipping_mask {
            if !child.visible || child.opacity <= 0.0 {
                clip_base_alpha = if next_is_clipping {
                    Some(vec![0.0; acc.len()])
                } else {
                    None
                };
                continue;
            }
            if !next_is_clipping
                && matches!(child.blend_mode, BlendMode::Normal | BlendMode::PassThrough)
                && child.transform.is_identity()
                && !has_active_mask
                && !has_active_media
                && child.watercolor_fringe <= 0.001
                && !child.paper_texture.as_ref().is_some_and(|t| t.is_active())
            {
                if let Some(tiles) = child.tiles() {
                    let override_tiles =
                        layer_override.and_then(|(oid, map)| (oid == child.id).then_some(map));
                    blend_tiles_normal_onto_roi(
                        tiles,
                        override_tiles,
                        pool,
                        roi,
                        child.opacity.clamp(0.0, 1.0),
                        acc,
                        encoded_gamut,
                    );
                    clip_base_alpha = None;
                    continue;
                }
            }
            let layer_buf = render_node_linear(
                snapshot,
                pool,
                child,
                roi,
                layer_override,
                mask_override,
                media_override,
            );
            clip_base_alpha = if next_is_clipping {
                Some(layer_buf.iter().map(|p| p[3]).collect())
            } else {
                None
            };
            blend_buffer_onto(acc, &layer_buf, child.blend_mode, None, encoded_gamut);
        } else {
            if !child.visible || child.opacity <= 0.0 {
                continue;
            }
            let mask_alpha = match &clip_base_alpha {
                Some(alpha) => alpha.as_slice(),
                None => {
                    let layer_buf = render_node_linear(
                        snapshot,
                        pool,
                        child,
                        roi,
                        layer_override,
                        mask_override,
                        media_override,
                    );
                    blend_buffer_onto(acc, &layer_buf, child.blend_mode, None, encoded_gamut);
                    continue;
                }
            };
            let layer_buf = render_node_linear(
                snapshot,
                pool,
                child,
                roi,
                layer_override,
                mask_override,
                media_override,
            );
            blend_buffer_onto(
                acc,
                &layer_buf,
                child.blend_mode,
                Some(mask_alpha),
                encoded_gamut,
            );
        }
    }
}

fn blend_tiles_normal_onto_roi<T: TileSource>(
    tiles: &std::collections::BTreeMap<TileCoord, crate::types::TileId>,
    override_tiles: Option<&HashMap<TileCoord, TileBuffer>>,
    pool: &T,
    roi: RectU32,
    opacity: f32,
    acc: &mut [[f32; 4]],
    encoded_gamut: Option<ColorGamut>,
) {
    if (tiles.is_empty() && override_tiles.is_none_or(HashMap::is_empty))
        || roi.width == 0
        || roi.height == 0
    {
        return;
    }

    let min_tx = (roi.x as i32).div_euclid(TILE_SIZE as i32);
    let max_tx = ((roi.x + roi.width - 1) as i32).div_euclid(TILE_SIZE as i32);
    let min_ty = (roi.y as i32).div_euclid(TILE_SIZE as i32);
    let max_ty = ((roi.y + roi.height - 1) as i32).div_euclid(TILE_SIZE as i32);

    for ty in min_ty..=max_ty {
        for tx in min_tx..=max_tx {
            let coord = TileCoord { x: tx, y: ty };
            let held;
            let tile = if let Some(ov) = override_tiles.and_then(|m| m.get(&coord)) {
                ov
            } else {
                let Some(tile_id) = tiles.get(&coord) else {
                    continue;
                };
                let Some(t) = pool.get_tile(*tile_id) else {
                    continue;
                };
                held = t;
                held.as_ref()
            };

            let (ox, oy) = coord.pixel_origin();
            let tile_x0 = ox.max(roi.x as i32);
            let tile_y0 = oy.max(roi.y as i32);
            let tile_x1 = (ox + TILE_SIZE as i32).min((roi.x + roi.width) as i32);
            let tile_y1 = (oy + TILE_SIZE as i32).min((roi.y + roi.height) as i32);
            let span_w = (tile_x1 - tile_x0) as usize;
            let lx0 = (tile_x0 - ox) as usize;
            let roi_x0 = (tile_x0 - roi.x as i32) as usize;
            let roi_w = roi.width as usize;
            let src_pixels = tile.as_pixels();

            for doc_y in tile_y0..tile_y1 {
                let ly = (doc_y - oy) as usize;
                let roi_y = (doc_y - roi.y as i32) as usize;
                let src_row_start = ly * (TILE_SIZE as usize) + lx0;
                let dst_row_start = roi_y * roi_w + roi_x0;
                let src_row = &src_pixels[src_row_start..src_row_start + span_w];
                let dst_row = &mut acc[dst_row_start..dst_row_start + span_w];

                for (d, &px) in dst_row.iter_mut().zip(src_row.iter()) {
                    if px[3] == 0 {
                        continue;
                    }
                    let src = px.map(|channel| u16_to_f32(channel) * opacity);
                    *d = blend_layer_pixel(*d, src, BlendMode::Normal, encoded_gamut);
                }
            }
        }
    }
}

/// Renders `node` (raster, vector, text, or nested group) into premultiplied linear RGBA
/// for `roi`, forcing `visible = true` and disabling `node`'s own layer mask so exporters
/// such as PSD can write the mask plane separately without baking it twice.
#[must_use]
pub fn composite_node_linear_unmasked_roi<T: TileSource>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    node: &SceneNode,
    roi: RectU32,
) -> Vec<[f32; 4]> {
    let mut unmasked = node.clone();
    unmasked.visible = true;
    unmasked.mask_enabled = false;
    render_node_linear(snapshot, pool, &unmasked, roi, None, None, None)
}

fn render_node_linear<T: TileSource>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    node: &SceneNode,
    roi: RectU32,
    layer_override: Option<LayerTileOverride<'_>>,
    mask_override: Option<LayerTileOverride<'_>>,
    media_override: Option<LayerTileOverride<'_>>,
) -> Vec<[f32; 4]> {
    let opacity = node.opacity.clamp(0.0, 1.0);
    if !node.visible || opacity <= 0.0 {
        return vec![[0.0; 4]; roi.width as usize * roi.height as usize];
    }

    // Read through the same transforms, child stack and live overrides on both
    // sides of a tile or parallel band. Only the canvas edge clamps neighbours.
    let fringe = node.watercolor_fringe > 0.001;
    let fringe_radius = clamp_watercolor_fringe_radius(node.watercolor_fringe_radius);
    let sample_roi = if fringe {
        roi.with_pixel_margin(fringe_radius.ceil() as u32, snapshot.canvas_size)
    } else {
        roi
    };
    let mut buf = vec![[0.0; 4]; sample_roi.width as usize * sample_roi.height as usize];
    if let Some(tiles) = node.tiles() {
        let override_tiles = layer_override.and_then(|(oid, map)| (oid == node.id).then_some(map));
        if node.transform.is_identity() {
            sample_tiles_into_roi(tiles, override_tiles, pool, sample_roi, opacity, &mut buf);
        } else {
            sample_tiles_transformed_into_roi(
                tiles,
                override_tiles,
                pool,
                sample_roi,
                opacity,
                node.transform,
                &mut buf,
            );
        }
    } else if !node.children.is_empty() {
        composite_children(
            snapshot,
            pool,
            node.id,
            sample_roi,
            &mut buf,
            layer_override,
            mask_override,
            media_override,
        );
        if (opacity - 1.0).abs() > f32::EPSILON {
            for px in &mut buf {
                px[0] *= opacity;
                px[1] *= opacity;
                px[2] *= opacity;
                px[3] *= opacity;
            }
        }
    }

    if fringe {
        apply_watercolor_fringe_to_linear_buffer(
            &mut buf,
            sample_roi,
            roi,
            node.watercolor_fringe.clamp(0.0, 1.0),
            fringe_radius,
        );
    }

    if let Some(tex) = &node.paper_texture {
        if tex.is_active() {
            apply_layer_paper_texture(&mut buf, roi, tex);
        }
    }

    if snapshot.impasto_lighting.is_active() {
        if let Some((height_map, gloss_map)) =
            sample_node_media_for_relief(snapshot, node, pool, roi, media_override)
        {
            apply_impasto_relief_to_buffer(
                &mut buf,
                roi.width as usize,
                roi.height as usize,
                &height_map,
                &gloss_map,
                snapshot.impasto_lighting,
            );
        }
    }

    if node.mask_enabled {
        if let Some(mask_alpha) = sample_node_mask(node, pool, roi, mask_override) {
            for (px, &ma) in buf.iter_mut().zip(mask_alpha.iter()) {
                let m = ma.clamp(0.0, 1.0);
                px[0] *= m;
                px[1] *= m;
                px[2] *= m;
                px[3] *= m;
            }
        }
    }

    buf
}

#[inline]
fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len <= 1e-6 {
        [0.0, 0.0, 1.0]
    } else {
        let inv = 1.0 / len;
        [v[0] * inv, v[1] * inv, v[2] * inv]
    }
}

/// Applies directional Sobel-normal + Blinn-Phong impasto relief shading onto a premultiplied
/// linear RGBA buffer.
///
/// `height_map` may be either a padded `(width + 2) * (height + 2)` grid (for seam-free
/// cross-tile gradients) or an unpadded `width * height` grid (clamped at buffer edges).
/// `gloss_map` may be `width * height` or `(width + 2) * (height + 2)`.
pub fn apply_impasto_relief_to_buffer(
    buf: &mut [[f32; 4]],
    width: usize,
    height: usize,
    height_map: &[f32],
    gloss_map: &[f32],
    lighting: ImpastoLighting,
) {
    if width == 0 || height == 0 || !lighting.is_active() {
        return;
    }
    let pixel_count = width * height;
    if buf.len() < pixel_count {
        return;
    }
    let padded_w = width + 2;
    let padded_h = height + 2;
    let padded_count = padded_w * padded_h;
    let height_is_padded = if height_map.len() >= padded_count {
        true
    } else if height_map.len() >= pixel_count {
        false
    } else {
        return;
    };
    let gloss_is_padded = if gloss_map.len() >= padded_count {
        true
    } else if gloss_map.len() >= pixel_count {
        false
    } else {
        return;
    };

    let lighting = lighting.sanitized();
    if !lighting.is_active() {
        return;
    }
    let slope_scale = 2.4 * lighting.strength;
    let [lx, ly, lz] = lighting.light_direction();
    let ndotl_flat = lz.max(0.15);
    let [hx, hy, hz] = normalize3([lx, ly, lz + 1.0]);

    for y in 0..height {
        for x in 0..width {
            let idx = y * width + x;
            let a = buf[idx][3].clamp(0.0, 1.0);
            if a <= 1e-4 {
                continue;
            }

            let (h_tl, h_t, h_tr, h_l, h_c, h_r, h_bl, h_b, h_br) = if height_is_padded {
                let py = y + 1;
                let px = x + 1;
                let row0 = (py - 1) * padded_w;
                let row1 = py * padded_w;
                let row2 = (py + 1) * padded_w;
                (
                    height_map[row0 + px - 1],
                    height_map[row0 + px],
                    height_map[row0 + px + 1],
                    height_map[row1 + px - 1],
                    height_map[row1 + px],
                    height_map[row1 + px + 1],
                    height_map[row2 + px - 1],
                    height_map[row2 + px],
                    height_map[row2 + px + 1],
                )
            } else {
                let x0 = x.saturating_sub(1);
                let x1 = (x + 1).min(width - 1);
                let y0 = y.saturating_sub(1);
                let y1 = (y + 1).min(height - 1);
                let row0 = y0 * width;
                let row1 = y * width;
                let row2 = y1 * width;
                (
                    height_map[row0 + x0],
                    height_map[row0 + x],
                    height_map[row0 + x1],
                    height_map[row1 + x0],
                    height_map[row1 + x],
                    height_map[row1 + x1],
                    height_map[row2 + x0],
                    height_map[row2 + x],
                    height_map[row2 + x1],
                )
            };

            if h_tl <= 1e-4
                && h_t <= 1e-4
                && h_tr <= 1e-4
                && h_l <= 1e-4
                && h_c <= 1e-4
                && h_r <= 1e-4
                && h_bl <= 1e-4
                && h_b <= 1e-4
                && h_br <= 1e-4
            {
                continue;
            }

            let gx = (h_tr + 2.0 * h_r + h_br) - (h_tl + 2.0 * h_l + h_bl);
            let gy = (h_bl + 2.0 * h_b + h_br) - (h_tl + 2.0 * h_t + h_tr);

            if gx.abs() <= 1e-7 && gy.abs() <= 1e-7 {
                continue;
            }

            let [nx, ny, nz] = normalize3([-gx * slope_scale, -gy * slope_scale, 1.0]);
            let ndotl = (nx * lx + ny * ly + nz * lz).max(0.0);
            let diffuse_delta = (ndotl - ndotl_flat) / ndotl_flat;
            let diffuse_mod = (1.0 + diffuse_delta * 0.48).clamp(0.45, 1.55);

            let ndoth = (nx * hx + ny * hy + nz * hz).max(0.0);
            let slope_mag = (gx * gx + gy * gy).sqrt().min(1.0);
            let gloss = if gloss_is_padded {
                gloss_map[(y + 1) * padded_w + (x + 1)]
            } else {
                gloss_map[idx]
            }
            .clamp(0.0, 1.0);
            let shininess = 12.0 + gloss * 52.0;
            let spec_raw = ndoth.powf(shininess)
                * lighting.specular
                * (0.20 + 0.80 * gloss)
                * (slope_mag * 2.5).min(1.0);

            let px = &mut buf[idx];
            px[0] = (px[0] * diffuse_mod + spec_raw * 0.42 * a).clamp(0.0, a);
            px[1] = (px[1] * diffuse_mod + spec_raw * 0.42 * a).clamp(0.0, a);
            px[2] = (px[2] * diffuse_mod + spec_raw * 0.42 * a).clamp(0.0, a);
        }
    }
}

fn sample_node_media_for_relief<T: TileSource>(
    snapshot: &DocumentSnapshot,
    node: &SceneNode,
    pool: &T,
    roi: RectU32,
    media_override: Option<LayerTileOverride<'_>>,
) -> Option<(Vec<f32>, Vec<f32>)> {
    let override_tiles = media_override.and_then(|(mid, map)| (mid == node.id).then_some(map));
    let base_tiles = node.media_tiles.as_deref();
    if base_tiles.is_none() && override_tiles.is_none() {
        return None;
    }
    let w = roi.width as usize;
    let h = roi.height as usize;
    let (doc_w, doc_h) = snapshot.canvas_size;
    if w == 0 || h == 0 || doc_w == 0 || doc_h == 0 {
        return None;
    }

    let pad_w = w + 2;
    let pad_h = h + 2;
    let mut height_map = vec![0.0_f32; pad_w * pad_h];
    let mut gloss_map = vec![0.0_f32; w * h];
    let mut any_height = false;

    if !node.transform.is_identity() {
        let inv = node.transform.inverse()?;
        let sample_at = |sx: i32, sy: i32| -> (f32, f32) {
            let coord = TileCoord {
                x: sx.div_euclid(TILE_SIZE as i32),
                y: sy.div_euclid(TILE_SIZE as i32),
            };
            let held;
            let tile = if let Some(ov) = override_tiles.and_then(|m| m.get(&coord)) {
                ov
            } else if let Some(tid) = base_tiles.and_then(|m| m.get(&coord)) {
                let Some(t) = pool.get_tile(*tid) else {
                    return (0.0, 0.0);
                };
                held = t;
                held.as_ref()
            } else {
                return (0.0, 0.0);
            };
            let lx = sx.rem_euclid(TILE_SIZE as i32) as usize;
            let ly = sy.rem_euclid(TILE_SIZE as i32) as usize;
            let px = tile.as_pixels()[ly * (TILE_SIZE as usize) + lx];
            (
                u16_to_f32(px[MEDIA_CH_HEIGHT]),
                u16_to_f32(px[MEDIA_CH_GLOSS]),
            )
        };

        for py in 0..pad_h {
            let doc_y = (roi.y as i32 + py as i32 - 1).clamp(0, doc_h as i32 - 1);
            let dy = doc_y as f32 + 0.5;
            for px in 0..pad_w {
                let doc_x = (roi.x as i32 + px as i32 - 1).clamp(0, doc_w as i32 - 1);
                let dx = doc_x as f32 + 0.5;
                let (sx, sy) = inv.transform_point(dx, dy);
                let fx = sx - 0.5;
                let fy = sy - 0.5;
                let x0 = fx.floor() as i32;
                let y0 = fy.floor() as i32;
                let tx = (fx - x0 as f32).clamp(0.0, 1.0);
                let ty = (fy - y0 as f32).clamp(0.0, 1.0);
                let (h00, g00) = sample_at(x0, y0);
                let (h10, g10) = sample_at(x0 + 1, y0);
                let (h01, g01) = sample_at(x0, y0 + 1);
                let (h11, g11) = sample_at(x0 + 1, y0 + 1);
                let h_top = h00 + (h10 - h00) * tx;
                let h_bot = h01 + (h11 - h01) * tx;
                let hv = h_top + (h_bot - h_top) * ty;
                let g_top = g00 + (g10 - g00) * tx;
                let g_bot = g01 + (g11 - g01) * tx;
                let gv = g_top + (g_bot - g_top) * ty;
                if hv > 1e-4 {
                    any_height = true;
                }
                height_map[py * pad_w + px] = hv;
                if px >= 1 && px <= w && py >= 1 && py <= h {
                    gloss_map[(py - 1) * w + (px - 1)] = gv;
                }
            }
        }
        if !any_height {
            return None;
        }
        return Some((height_map, gloss_map));
    }

    let pad_x0 = roi.x as i32 - 1;
    let pad_y0 = roi.y as i32 - 1;
    let pad_x1 = pad_x0 + pad_w as i32;
    let pad_y1 = pad_y0 + pad_h as i32;
    let cx0 = pad_x0.max(0);
    let cy0 = pad_y0.max(0);
    let cx1 = pad_x1.min(doc_w as i32);
    let cy1 = pad_y1.min(doc_h as i32);
    if cx0 >= cx1 || cy0 >= cy1 {
        return None;
    }

    let min_tx = cx0.div_euclid(TILE_SIZE as i32);
    let max_tx = (cx1 - 1).div_euclid(TILE_SIZE as i32);
    let min_ty = cy0.div_euclid(TILE_SIZE as i32);
    let max_ty = (cy1 - 1).div_euclid(TILE_SIZE as i32);

    let roi_x0_i = roi.x as i32;
    let roi_y0_i = roi.y as i32;
    let roi_x1_i = roi_x0_i + w as i32;
    let roi_y1_i = roi_y0_i + h as i32;

    for ty in min_ty..=max_ty {
        for tx in min_tx..=max_tx {
            let coord = TileCoord { x: tx, y: ty };
            let held;
            let tile = if let Some(ov) = override_tiles.and_then(|m| m.get(&coord)) {
                ov
            } else if let Some(tid) = base_tiles.and_then(|m| m.get(&coord)) {
                let Some(t) = pool.get_tile(*tid) else {
                    continue;
                };
                held = t;
                held.as_ref()
            } else {
                continue;
            };

            let (ox, oy) = coord.pixel_origin();
            let tile_x0 = ox.max(cx0);
            let tile_y0 = oy.max(cy0);
            let tile_x1 = (ox + TILE_SIZE as i32).min(cx1);
            let tile_y1 = (oy + TILE_SIZE as i32).min(cy1);
            if tile_x0 >= tile_x1 || tile_y0 >= tile_y1 {
                continue;
            }
            let span_w = (tile_x1 - tile_x0) as usize;
            let lx0 = (tile_x0 - ox) as usize;
            let pad_rx0 = (tile_x0 - pad_x0) as usize;
            let src_pixels = tile.as_pixels();

            for doc_y in tile_y0..tile_y1 {
                let ly = (doc_y - oy) as usize;
                let pad_ry = (doc_y - pad_y0) as usize;
                let src_row_start = ly * (TILE_SIZE as usize) + lx0;
                let dst_row_start = pad_ry * pad_w + pad_rx0;
                for i in 0..span_w {
                    let px = src_pixels[src_row_start + i];
                    let hv = u16_to_f32(px[MEDIA_CH_HEIGHT]);
                    if hv > 1e-4 {
                        any_height = true;
                    }
                    height_map[dst_row_start + i] = hv;
                }

                if doc_y >= roi_y0_i && doc_y < roi_y1_i {
                    let gx0 = tile_x0.max(roi_x0_i);
                    let gx1 = tile_x1.min(roi_x1_i);
                    if gx0 < gx1 {
                        let g_span = (gx1 - gx0) as usize;
                        let g_lx0 = (gx0 - ox) as usize;
                        let g_src_start = ly * (TILE_SIZE as usize) + g_lx0;
                        let g_dst_start =
                            ((doc_y - roi_y0_i) as usize) * w + ((gx0 - roi_x0_i) as usize);
                        for i in 0..g_span {
                            gloss_map[g_dst_start + i] =
                                u16_to_f32(src_pixels[g_src_start + i][MEDIA_CH_GLOSS]);
                        }
                    }
                }
            }
        }
    }

    if !any_height {
        return None;
    }

    // Clamp out-of-bounds border pixels in the padded grid to the nearest in-bounds document edge.
    let first_in_x = (cx0 - pad_x0) as usize;
    let last_in_x = (cx1 - 1 - pad_x0) as usize;
    let first_in_y = (cy0 - pad_y0) as usize;
    let last_in_y = (cy1 - 1 - pad_y0) as usize;
    for py in first_in_y..=last_in_y {
        let row = &mut height_map[py * pad_w..(py + 1) * pad_w];
        let left_val = row[first_in_x];
        row[..first_in_x].fill(left_val);
        let right_val = row[last_in_x];
        row[(last_in_x + 1)..].fill(right_val);
    }
    for py in 0..first_in_y {
        let src_start = first_in_y * pad_w;
        let dst_start = py * pad_w;
        height_map.copy_within(src_start..src_start + pad_w, dst_start);
    }
    for py in (last_in_y + 1)..pad_h {
        let src_start = last_in_y * pad_w;
        let dst_start = py * pad_w;
        height_map.copy_within(src_start..src_start + pad_w, dst_start);
    }

    Some((height_map, gloss_map))
}

fn sample_node_mask<T: TileSource>(
    node: &SceneNode,
    pool: &T,
    roi: RectU32,
    mask_override: Option<LayerTileOverride<'_>>,
) -> Option<Vec<f32>> {
    let override_tiles = mask_override.and_then(|(mid, map)| (mid == node.id).then_some(map));
    if !node.mask_enabled {
        return None;
    }
    let base_tiles = node.mask_tiles.as_deref();
    if base_tiles.is_none() && override_tiles.is_none() {
        return None;
    }

    let pixel_count = (roi.width as usize) * (roi.height as usize);
    let mut mask = vec![0.0_f32; pixel_count];
    if pixel_count == 0 {
        return Some(mask);
    }

    let min_tx = (roi.x as i32).div_euclid(TILE_SIZE as i32);
    let max_tx = ((roi.x + roi.width - 1) as i32).div_euclid(TILE_SIZE as i32);
    let min_ty = (roi.y as i32).div_euclid(TILE_SIZE as i32);
    let max_ty = ((roi.y + roi.height - 1) as i32).div_euclid(TILE_SIZE as i32);

    for ty in min_ty..=max_ty {
        for tx in min_tx..=max_tx {
            let coord = TileCoord { x: tx, y: ty };
            let held;
            let tile = if let Some(ov) = override_tiles.and_then(|m| m.get(&coord)) {
                ov
            } else if let Some(tid) = base_tiles.and_then(|m| m.get(&coord)) {
                let Some(t) = pool.get_tile(*tid) else {
                    continue;
                };
                held = t;
                held.as_ref()
            } else {
                continue;
            };

            let (ox, oy) = coord.pixel_origin();
            let tile_x0 = ox.max(roi.x as i32);
            let tile_y0 = oy.max(roi.y as i32);
            let tile_x1 = (ox + TILE_SIZE as i32).min((roi.x + roi.width) as i32);
            let tile_y1 = (oy + TILE_SIZE as i32).min((roi.y + roi.height) as i32);
            let span_w = (tile_x1 - tile_x0) as usize;
            let lx0 = (tile_x0 - ox) as usize;
            let roi_x0 = (tile_x0 - roi.x as i32) as usize;
            let roi_w = roi.width as usize;
            let src_pixels = tile.as_pixels();

            for doc_y in tile_y0..tile_y1 {
                let ly = (doc_y - oy) as usize;
                let roi_y = (doc_y - roi.y as i32) as usize;
                let src_row_start = ly * (TILE_SIZE as usize) + lx0;
                let dst_row_start = roi_y * roi_w + roi_x0;
                for i in 0..span_w {
                    let px = src_pixels[src_row_start + i];
                    mask[dst_row_start + i] = u16_to_f32(px[3]);
                }
            }
        }
    }

    Some(mask)
}

fn sample_tiles_transformed_into_roi<T: TileSource>(
    tiles: &std::collections::BTreeMap<TileCoord, crate::types::TileId>,
    override_tiles: Option<&HashMap<TileCoord, TileBuffer>>,
    pool: &T,
    roi: RectU32,
    opacity: f32,
    transform: Affine2D,
    out: &mut [[f32; 4]],
) {
    let Some(inv) = transform.inverse() else {
        return;
    };
    let sample_at = |sx: i32, sy: i32| -> [f32; 4] {
        let coord = TileCoord {
            x: sx.div_euclid(TILE_SIZE as i32),
            y: sy.div_euclid(TILE_SIZE as i32),
        };
        let held;
        let tile = if let Some(ov) = override_tiles.and_then(|m| m.get(&coord)) {
            ov
        } else if let Some(tid) = tiles.get(&coord) {
            let Some(t) = pool.get_tile(*tid) else {
                return [0.0; 4];
            };
            held = t;
            held.as_ref()
        } else {
            return [0.0; 4];
        };
        let lx = sx.rem_euclid(TILE_SIZE as i32) as usize;
        let ly = sy.rem_euclid(TILE_SIZE as i32) as usize;
        let px = tile.as_pixels()[ly * (TILE_SIZE as usize) + lx];
        [
            u16_to_f32(px[0]),
            u16_to_f32(px[1]),
            u16_to_f32(px[2]),
            u16_to_f32(px[3]),
        ]
    };

    let w = roi.width as usize;
    for ry in 0..roi.height {
        let dy = (roi.y + ry) as f32 + 0.5;
        for rx in 0..roi.width {
            let dx = (roi.x + rx) as f32 + 0.5;
            let (sx, sy) = inv.transform_point(dx, dy);
            let fx = sx - 0.5;
            let fy = sy - 0.5;
            let x0 = fx.floor() as i32;
            let y0 = fy.floor() as i32;
            let tx = (fx - x0 as f32).clamp(0.0, 1.0);
            let ty = (fy - y0 as f32).clamp(0.0, 1.0);
            let p00 = sample_at(x0, y0);
            let p10 = sample_at(x0 + 1, y0);
            let p01 = sample_at(x0, y0 + 1);
            let p11 = sample_at(x0 + 1, y0 + 1);
            let idx = (ry as usize) * w + (rx as usize);
            for ch in 0..4 {
                let top = p00[ch] + (p10[ch] - p00[ch]) * tx;
                let bot = p01[ch] + (p11[ch] - p01[ch]) * tx;
                out[idx][ch] = (top + (bot - top) * ty) * opacity;
            }
        }
    }
}

/// Evaluates the deterministic grain multiplier `[0.15, 1.0]` for [`LayerPaperTexture`]
/// at document pixel `(doc_x, doc_y)`.
#[must_use]
pub fn sample_layer_paper_texture_factor(
    doc_x: i32,
    doc_y: i32,
    tex: &crate::node::LayerPaperTexture,
) -> f32 {
    if !tex.is_active() {
        return 1.0;
    }
    let scale = tex.scale.clamp(0.1, 16.0);
    let strength = tex.strength.clamp(0.0, 1.0);
    let hash2 = |x: i32, y: i32, seed: u32| -> f32 {
        let mut v = (x as u32).wrapping_mul(374_761_393)
            ^ (y as u32).wrapping_mul(668_265_263)
            ^ seed.wrapping_mul(2_246_822_519);
        v = (v ^ (v >> 13)).wrapping_mul(1_274_126_177);
        v ^= v >> 16;
        (v & 0xffff) as f32 / 65535.0
    };
    let smooth_noise = |gx: f32, gy: f32, seed: u32| -> f32 {
        let ix = gx.floor() as i32;
        let iy = gy.floor() as i32;
        let fx = gx - ix as f32;
        let fy = gy - iy as f32;
        let ux = fx * fx * (3.0 - 2.0 * fx);
        let uy = fy * fy * (3.0 - 2.0 * fy);
        let n00 = hash2(ix, iy, seed);
        let n10 = hash2(ix + 1, iy, seed);
        let n01 = hash2(ix, iy + 1, seed);
        let n11 = hash2(ix + 1, iy + 1, seed);
        let a = n00 + (n10 - n00) * ux;
        let b = n01 + (n11 - n01) * ux;
        a + (b - a) * uy
    };

    let seed = match tex.kind.as_str() {
        "canvas" => 17,
        "watercolor" | "cold_press" => 53,
        "paper" | "rough" => 97,
        _ => 131,
    };
    let gx = (doc_x as f32) / (6.0 * scale);
    let gy = (doc_y as f32) / (6.0 * scale);
    let grain = match tex.kind.as_str() {
        "canvas" => {
            let weave_x =
                ((doc_x as f32) / (3.0 * scale) * std::f32::consts::TAU).sin() * 0.5 + 0.5;
            let weave_y =
                ((doc_y as f32) / (3.0 * scale) * std::f32::consts::TAU).sin() * 0.5 + 0.5;
            let weave = 0.5 * weave_x + 0.5 * weave_y;
            0.6 * weave + 0.4 * smooth_noise(gx, gy, seed)
        }
        "noise" => {
            if (scale - 1.0).abs() <= 1e-4 {
                hash2(doc_x, doc_y, seed)
            } else {
                let sx = ((doc_x as f32) / scale).floor() as i32;
                let sy = ((doc_y as f32) / scale).floor() as i32;
                hash2(sx, sy, seed)
            }
        }
        _ => 0.65 * smooth_noise(gx, gy, seed) + 0.35 * smooth_noise(gx * 2.2, gy * 2.2, seed + 19),
    };
    (1.0 - strength * 0.55 * (1.0 - grain)).clamp(0.15, 1.0)
}

fn apply_layer_paper_texture(
    buf: &mut [[f32; 4]],
    roi: RectU32,
    tex: &crate::node::LayerPaperTexture,
) {
    let w = roi.width as usize;
    let h = roi.height as usize;
    if w == 0 || h == 0 || !tex.is_active() {
        return;
    }

    for ly in 0..h {
        let dy = roi.y as i32 + ly as i32;
        for lx in 0..w {
            let idx = ly * w + lx;
            if buf[idx][3] <= 1e-4 {
                continue;
            }
            let dx = roi.x as i32 + lx as i32;
            let mod_factor = sample_layer_paper_texture_factor(dx, dy, tex);
            buf[idx][0] *= mod_factor;
            buf[idx][1] *= mod_factor;
            buf[idx][2] *= mod_factor;
            buf[idx][3] *= mod_factor;
        }
    }
}

const MAX_WATERCOLOR_FRINGE_KERNEL_RADIUS: usize = 15;

#[inline]
fn build_watercolor_fringe_kernel(
    radius: f32,
) -> (usize, [f32; MAX_WATERCOLOR_FRINGE_KERNEL_RADIUS + 1], f32) {
    let radius = clamp_watercolor_fringe_radius(radius);
    let r = (radius.ceil() as usize).clamp(1, MAX_WATERCOLOR_FRINGE_KERNEL_RADIUS);
    let sigma = (radius * 0.45).max(0.45);
    let inv_2s2 = -0.5 / (sigma * sigma);
    let mut w = [0.0_f32; MAX_WATERCOLOR_FRINGE_KERNEL_RADIUS + 1];
    w[0] = 1.0;
    let mut sum = 1.0_f32;
    for (k, slot) in w.iter_mut().enumerate().take(r + 1).skip(1) {
        let d = k as f32;
        let v = (d * d * inv_2s2).exp();
        *slot = v;
        sum += 2.0 * v;
    }
    let inv_sum = 1.0 / sum;
    for slot in w.iter_mut().take(r + 1) {
        *slot *= inv_sum;
    }
    let half_mass = (0.5 * (1.0 - w[0])).max(1e-4);
    (r, w, half_mass)
}

#[inline]
fn concentrate_fringe_channel(c_lin: f32, t: f32) -> f32 {
    let c_clamped = c_lin.clamp(0.0, 1.0);
    let enc = linear_to_srgb_f32(c_clamped);
    // Beer-Lambert pigment concentration: blend gentle neutral absorption (enc * 0.62) with
    // self-multiply chroma concentration (enc * enc * 0.88) so bright/skin tones deepen richly
    // without turning muddy gray.
    let conc_enc = enc * 0.62 * 0.32 + (enc * enc) * 0.88 * 0.68;
    let out_enc = enc + (conc_enc - enc) * t;
    let out_lin = srgb_to_linear_f32(out_enc.clamp(0.0, 1.0));
    if c_lin > 1.0 {
        out_lin * c_lin
    } else {
        out_lin
    }
}

/// Applies radial pigment-concentrating watercolor fringe to a premultiplied linear RGBA buffer
/// sampled over `sampled` and crops it in-place to `roi`.
pub fn apply_watercolor_fringe_to_linear_buffer(
    buf: &mut Vec<[f32; 4]>,
    sampled: RectU32,
    roi: RectU32,
    fringe: f32,
    radius: f32,
) {
    let width = roi.width as usize;
    let height = roi.height as usize;
    if width == 0 || height == 0 || sampled.width == 0 || sampled.height == 0 {
        buf.clear();
        return;
    }
    let stride = sampled.width as usize;
    let sampled_h = sampled.height as usize;
    let x0 = roi.x.saturating_sub(sampled.x) as usize;
    let y0 = roi.y.saturating_sub(sampled.y) as usize;
    if x0 + width > stride || y0 + height > sampled_h || buf.len() < stride * sampled_h {
        return;
    }

    let fringe = fringe.clamp(0.0, 1.0);
    if fringe > 1e-4 && buf.iter().any(|px| px[3] > 1e-4) {
        let (r, w, half_mass) = build_watercolor_fringe_kernel(radius);
        // Pass 1: horizontal 1D Gaussian blur over alpha (only `roi.width` columns needed).
        let mut h_blur = vec![0.0_f32; sampled_h * width];
        for sy in 0..sampled_h {
            let src_row = sy * stride;
            let dst_row = sy * width;
            for dx in 0..width {
                let sx = x0 + dx;
                let mut sum = w[0] * buf[src_row + sx][3];
                for (k, &wk) in w.iter().enumerate().take(r + 1).skip(1) {
                    let left = buf[src_row + sx.saturating_sub(k)][3];
                    let right = buf[src_row + (sx + k).min(stride - 1)][3];
                    sum += wk * (left + right);
                }
                h_blur[dst_row + dx] = sum;
            }
        }

        // Pass 2: vertical 1D Gaussian blur + Beer-Lambert pigment-concentrating edge shade.
        for dy in 0..height {
            let sy = y0 + dy;
            let row = sy * stride;
            for dx in 0..width {
                let sx = x0 + dx;
                let idx = row + sx;
                let a = buf[idx][3];
                if a <= 1e-4 {
                    continue;
                }
                let mut blur_a = w[0] * h_blur[sy * width + dx];
                for (k, &wk) in w.iter().enumerate().take(r + 1).skip(1) {
                    let up = h_blur[sy.saturating_sub(k) * width + dx];
                    let down = h_blur[(sy + k).min(sampled_h - 1) * width + dx];
                    blur_a += wk * (up + down);
                }
                let edge = ((a - blur_a) / half_mass).clamp(0.0, 1.0);
                let t = (edge * fringe).clamp(0.0, 1.0);
                if t > 1e-4 {
                    let inv_a = 1.0 / a;
                    let lr = (buf[idx][0] * inv_a).max(0.0);
                    let lg = (buf[idx][1] * inv_a).max(0.0);
                    let lb = (buf[idx][2] * inv_a).max(0.0);
                    buf[idx][0] = concentrate_fringe_channel(lr, t) * a;
                    buf[idx][1] = concentrate_fringe_channel(lg, t) * a;
                    buf[idx][2] = concentrate_fringe_channel(lb, t) * a;
                }
            }
        }
    }

    if sampled != roi {
        for y in 0..height {
            let start = (y0 + y) * stride + x0;
            buf.copy_within(start..start + width, y * width);
        }
        buf.truncate(width * height);
    }
}

fn rgb_to_hsl_f32(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d <= 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min).max(1e-6)
    } else {
        d / (max + min).max(1e-6)
    };
    let h = if (max - r).abs() <= 1e-6 {
        let mut t = (g - b) / d;
        if g < b {
            t += 6.0;
        }
        t / 6.0
    } else if (max - g).abs() <= 1e-6 {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    (h.rem_euclid(1.0), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

fn hsl_to_rgb_f32(h: f32, s: f32, l: f32) -> [f32; 3] {
    if s <= 1e-6 {
        return [l, l, l];
    }
    let hue_to_rgb = |p: f32, q: f32, t: f32| -> f32 {
        let t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    [
        hue_to_rgb(p, q, h + 1.0 / 3.0).clamp(0.0, 1.0),
        hue_to_rgb(p, q, h).clamp(0.0, 1.0),
        hue_to_rgb(p, q, h - 1.0 / 3.0).clamp(0.0, 1.0),
    ]
}

const LEVELS_LUT_LEN: usize = 2048;

/// Non-uniform sqrt-indexed lookup table for Levels (`black`, `gamma`, `white`) adjustments.
/// Exact `powf` is used in the near-black region (`norm < 1/256`) to preserve shadow precision.
pub struct LevelsLut {
    black: f32,
    span: f32,
    inv_gamma: f32,
    lut: Box<[f32; LEVELS_LUT_LEN]>,
}

impl LevelsLut {
    /// Builds a [`LevelsLut`] matching `((c - black) / (white - black)).clamp(0, 1).powf(1 / gamma)`.
    #[must_use]
    pub fn new(black: f32, gamma: f32, white: f32) -> Self {
        let span = (white - black).max(1e-4);
        let inv_gamma = 1.0 / gamma.max(0.05);
        let mut lut = Vec::with_capacity(LEVELS_LUT_LEN);
        let denom = (LEVELS_LUT_LEN - 1) as f32;
        for i in 0..LEVELS_LUT_LEN {
            let u = (i as f32) / denom;
            let norm = u * u;
            lut.push(norm.powf(inv_gamma));
        }
        Self {
            black,
            span,
            inv_gamma,
            lut: lut.into_boxed_slice().try_into().expect("LEVELS_LUT_LEN"),
        }
    }

    /// Evaluates the Levels curve for a single sRGB channel value.
    #[inline]
    #[must_use]
    pub fn sample(&self, c: f32) -> f32 {
        let norm = ((c - self.black) / self.span).clamp(0.0, 1.0);
        if norm <= 0.0 {
            return 0.0;
        }
        if norm >= 1.0 {
            return 1.0;
        }
        if norm < (1.0 / 256.0) {
            return norm.powf(self.inv_gamma);
        }
        let pos = norm.sqrt() * ((LEVELS_LUT_LEN - 1) as f32);
        let i = (pos as usize).min(LEVELS_LUT_LEN - 2);
        let t = pos - (i as f32);
        self.lut[i] + (self.lut[i + 1] - self.lut[i]) * t
    }
}

fn apply_adjustment_to_buffer(
    acc: &mut [[f32; 4]],
    spec: &AdjustmentSpec,
    opacity: f32,
    mask_buf: Option<&[f32]>,
    clip_alpha: Option<&[f32]>,
) {
    if opacity <= 0.0 {
        return;
    }
    let levels_lut = match spec {
        AdjustmentSpec::Levels {
            black,
            gamma,
            white,
        } if acc.len() >= 256 => Some(LevelsLut::new(*black, *gamma, *white)),
        _ => None,
    };
    let curves_luts = match spec {
        AdjustmentSpec::Curves { rgb, r, g, b } => Some((
            build_curve_lut(rgb),
            build_curve_lut(r),
            build_curve_lut(g),
            build_curve_lut(b),
        )),
        _ => None,
    };
    for (idx, px) in acc.iter_mut().enumerate() {
        let da = px[3].clamp(0.0, 1.0);
        if da <= 1e-6 {
            continue;
        }
        let mask_m = mask_buf.map_or(1.0, |m| m[idx].clamp(0.0, 1.0));
        let clip_m = clip_alpha.map_or(1.0, |c| c[idx].clamp(0.0, 1.0));
        let w = (opacity * mask_m * clip_m).clamp(0.0, 1.0);
        if w <= 1e-6 {
            continue;
        }

        let inv_da = 1.0 / da;
        let sr = linear_to_srgb_f32(px[0] * inv_da);
        let sg = linear_to_srgb_f32(px[1] * inv_da);
        let sb = linear_to_srgb_f32(px[2] * inv_da);

        let [ar, ag, ab] = match spec {
            AdjustmentSpec::HueSaturation {
                hue,
                saturation,
                lightness,
            } => {
                let (mut h, mut s, mut l) = rgb_to_hsl_f32(sr, sg, sb);
                h = (h + hue / 360.0).rem_euclid(1.0);
                s = (s + saturation).clamp(0.0, 1.0);
                l = (l + lightness).clamp(0.0, 1.0);
                hsl_to_rgb_f32(h, s, l)
            }
            AdjustmentSpec::Levels {
                black,
                gamma,
                white,
            } => {
                if let Some(lut) = levels_lut.as_ref() {
                    [lut.sample(sr), lut.sample(sg), lut.sample(sb)]
                } else {
                    let span = (white - black).max(1e-4);
                    let inv_gamma = 1.0 / gamma.max(0.05);
                    let map_c = |c: f32| ((c - black) / span).clamp(0.0, 1.0).powf(inv_gamma);
                    [map_c(sr), map_c(sg), map_c(sb)]
                }
            }
            AdjustmentSpec::BrightnessContrast {
                brightness,
                contrast,
            } => {
                let factor = (1.0 + contrast).clamp(0.0, 4.0);
                let map_c = |c: f32| ((c + brightness - 0.5) * factor + 0.5).clamp(0.0, 1.0);
                [map_c(sr), map_c(sg), map_c(sb)]
            }
            AdjustmentSpec::ColorBalance {
                shadows,
                midtones,
                highlights,
            } => {
                let lum = 0.2126 * sr + 0.7152 * sg + 0.0722 * sb;
                let ws = (1.0 - lum * 2.0).clamp(0.0, 1.0);
                let wh = ((lum - 0.5) * 2.0).clamp(0.0, 1.0);
                let wm = (1.0 - ws - wh).clamp(0.0, 1.0);
                [
                    (sr + shadows[0] * ws + midtones[0] * wm + highlights[0] * wh).clamp(0.0, 1.0),
                    (sg + shadows[1] * ws + midtones[1] * wm + highlights[1] * wh).clamp(0.0, 1.0),
                    (sb + shadows[2] * ws + midtones[2] * wm + highlights[2] * wh).clamp(0.0, 1.0),
                ]
            }
            AdjustmentSpec::GradientMap { stops } => evaluate_gradient_map(stops, [sr, sg, sb]),
            AdjustmentSpec::Curves { .. } => {
                let (lut_rgb, lut_r, lut_g, lut_b) = curves_luts.as_ref().unwrap();
                [
                    sample_curve_lut(lut_r, sample_curve_lut(lut_rgb, sr)),
                    sample_curve_lut(lut_g, sample_curve_lut(lut_rgb, sg)),
                    sample_curve_lut(lut_b, sample_curve_lut(lut_rgb, sb)),
                ]
            }
        };

        let lr = srgb_to_linear_f32(ar) * da;
        let lg = srgb_to_linear_f32(ag) * da;
        let lb = srgb_to_linear_f32(ab) * da;
        px[0] += (lr - px[0]) * w;
        px[1] += (lg - px[1]) * w;
        px[2] += (lb - px[2]) * w;
    }
    let _ = srgb_u8_to_linear(0);
}

/// Maps an encoded RGB color through the ordered stops of a Gradient Map adjustment.
#[must_use]
pub fn evaluate_gradient_map(stops: &[(f32, [f32; 4])], [r, g, b]: [f32; 3]) -> [f32; 3] {
    let lum = (0.2126 * r + 0.7152 * g + 0.0722 * b).clamp(0.0, 1.0);
    let rgb = |c: [f32; 4]| [c[0], c[1], c[2]];
    let Some(&(_, first)) = stops.first() else {
        return [lum; 3];
    };
    let &(last_pos, last) = &stops[stops.len() - 1];
    if lum >= last_pos {
        return rgb(last);
    }
    for pair in stops.windows(2) {
        let [(p0, c0), (p1, c1)] = [pair[0], pair[1]];
        if lum >= p0 && lum <= p1 {
            let t = ((lum - p0) / (p1 - p0).max(1e-5)).clamp(0.0, 1.0);
            return std::array::from_fn(|channel| c0[channel] + (c1[channel] - c0[channel]) * t);
        }
    }
    rgb(first)
}

/// Evaluates normalized `[x, y]` control points into a 256-entry tone curve lookup table
/// using monotone cubic Hermite interpolation (Fritsch-Carlson).
#[must_use]
pub fn build_curve_lut(points: &[[f32; 2]]) -> [f32; 256] {
    let mut lut = [0.0_f32; 256];
    for (i, slot) in lut.iter_mut().enumerate() {
        *slot = i as f32 / 255.0;
    }
    if points.is_empty() {
        return lut;
    }

    let mut pts: Vec<[f32; 2]> = points
        .iter()
        .map(|p| [p[0].clamp(0.0, 1.0), p[1].clamp(0.0, 1.0)])
        .collect();
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]));

    // Deduplicate very close X coordinates while keeping latest value.
    let mut clean: Vec<[f32; 2]> = Vec::with_capacity(pts.len());
    for pt in pts {
        if let Some(last) = clean.last_mut() {
            if (pt[0] - last[0]).abs() < 1e-4 {
                last[1] = pt[1];
                continue;
            }
        }
        clean.push(pt);
    }
    if clean.len() == 1 {
        lut.fill(clean[0][1]);
        return lut;
    }

    let n = clean.len();
    let mut dx = Vec::with_capacity(n - 1);
    let mut secant = Vec::with_capacity(n - 1);
    for i in 0..(n - 1) {
        let h = (clean[i + 1][0] - clean[i][0]).max(1e-5);
        dx.push(h);
        secant.push((clean[i + 1][1] - clean[i][1]) / h);
    }

    let mut m = vec![0.0_f32; n];
    m[0] = secant[0];
    m[n - 1] = secant[n - 2];
    for i in 1..(n - 1) {
        if secant[i - 1] * secant[i] <= 0.0 {
            m[i] = 0.0;
        } else {
            m[i] = 0.5 * (secant[i - 1] + secant[i]);
        }
    }
    for i in 0..(n - 1) {
        if secant[i].abs() <= 1e-6 {
            m[i] = 0.0;
            m[i + 1] = 0.0;
        } else {
            let alpha = m[i] / secant[i];
            let beta = m[i + 1] / secant[i];
            let sq = alpha * alpha + beta * beta;
            if sq > 9.0 {
                let tau = 3.0 / sq.sqrt();
                m[i] = tau * alpha * secant[i];
                m[i + 1] = tau * beta * secant[i];
            }
        }
    }

    for (i, slot) in lut.iter_mut().enumerate() {
        let x = i as f32 / 255.0;
        if x <= clean[0][0] {
            *slot = clean[0][1];
            continue;
        }
        if x >= clean[n - 1][0] {
            *slot = clean[n - 1][1];
            continue;
        }
        let seg = clean
            .windows(2)
            .position(|w| x >= w[0][0] && x <= w[1][0])
            .unwrap_or(n - 2);
        let h = dx[seg];
        let t = ((x - clean[seg][0]) / h).clamp(0.0, 1.0);
        let t2 = t * t;
        let t3 = t2 * t;
        let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
        let h10 = t3 - 2.0 * t2 + t;
        let h01 = -2.0 * t3 + 3.0 * t2;
        let h11 = t3 - t2;
        let y =
            h00 * clean[seg][1] + h10 * h * m[seg] + h01 * clean[seg + 1][1] + h11 * h * m[seg + 1];
        *slot = y.clamp(0.0, 1.0);
    }
    lut
}

/// Samples a precomputed 256-entry tone curve LUT linearly at `x` in `[0.0, 1.0]`.
#[inline]
#[must_use]
pub fn sample_curve_lut(lut: &[f32; 256], x: f32) -> f32 {
    let scaled = x.clamp(0.0, 1.0) * 255.0;
    let i0 = (scaled.floor() as usize).min(255);
    let i1 = (i0 + 1).min(255);
    let frac = scaled - i0 as f32;
    (lut[i0] + (lut[i1] - lut[i0]) * frac).clamp(0.0, 1.0)
}

fn sample_tiles_into_roi<T: TileSource>(
    tiles: &std::collections::BTreeMap<TileCoord, crate::types::TileId>,
    override_tiles: Option<&HashMap<TileCoord, TileBuffer>>,
    pool: &T,
    roi: RectU32,
    opacity: f32,
    out: &mut [[f32; 4]],
) {
    if (tiles.is_empty() && override_tiles.is_none_or(HashMap::is_empty))
        || roi.width == 0
        || roi.height == 0
    {
        return;
    }

    let min_tx = (roi.x as i32).div_euclid(TILE_SIZE as i32);
    let max_tx = ((roi.x + roi.width - 1) as i32).div_euclid(TILE_SIZE as i32);
    let min_ty = (roi.y as i32).div_euclid(TILE_SIZE as i32);
    let max_ty = ((roi.y + roi.height - 1) as i32).div_euclid(TILE_SIZE as i32);

    for ty in min_ty..=max_ty {
        for tx in min_tx..=max_tx {
            let coord = TileCoord { x: tx, y: ty };
            if let Some(tile) = override_tiles.and_then(|m| m.get(&coord)) {
                blit_tile_to_roi(tile, coord, roi, opacity, out);
                continue;
            }
            let Some(tile_id) = tiles.get(&coord) else {
                continue;
            };
            let Some(tile) = pool.get_tile(*tile_id) else {
                continue;
            };
            blit_tile_to_roi(&tile, coord, roi, opacity, out);
        }
    }
}

fn blit_tile_to_roi(
    tile: &TileBuffer,
    coord: TileCoord,
    roi: RectU32,
    opacity: f32,
    out: &mut [[f32; 4]],
) {
    let (ox, oy) = coord.pixel_origin();
    let tile_x0 = ox.max(roi.x as i32);
    let tile_y0 = oy.max(roi.y as i32);
    let tile_x1 = (ox + TILE_SIZE as i32).min((roi.x + roi.width) as i32);
    let tile_y1 = (oy + TILE_SIZE as i32).min((roi.y + roi.height) as i32);
    let span_w = (tile_x1 - tile_x0) as usize;
    let lx0 = (tile_x0 - ox) as usize;
    let roi_x0 = (tile_x0 - roi.x as i32) as usize;
    let roi_w = roi.width as usize;
    let src_pixels = tile.as_pixels();

    for doc_y in tile_y0..tile_y1 {
        let ly = (doc_y - oy) as usize;
        let roi_y = (doc_y - roi.y as i32) as usize;
        let src_row_start = ly * (TILE_SIZE as usize) + lx0;
        let dst_row_start = roi_y * roi_w + roi_x0;
        let src_row = &src_pixels[src_row_start..src_row_start + span_w];
        let dst_row = &mut out[dst_row_start..dst_row_start + span_w];

        for (dst, &px) in dst_row.iter_mut().zip(src_row.iter()) {
            if px[3] == 0 {
                continue;
            }
            *dst = [
                u16_to_f32(px[0]) * opacity,
                u16_to_f32(px[1]) * opacity,
                u16_to_f32(px[2]) * opacity,
                u16_to_f32(px[3]) * opacity,
            ];
        }
    }
}

fn blend_buffer_onto(
    dst: &mut [[f32; 4]],
    src: &[[f32; 4]],
    mode: BlendMode,
    clip_mask_alpha: Option<&[f32]>,
    encoded_gamut: Option<ColorGamut>,
) {
    for (idx, (d, &s_raw)) in dst.iter_mut().zip(src.iter()).enumerate() {
        let mask_a = clip_mask_alpha.map_or(1.0, |m| m[idx].clamp(0.0, 1.0));
        if mask_a <= 0.0 || s_raw[3] <= 0.0 {
            continue;
        }
        let s = [
            s_raw[0] * mask_a,
            s_raw[1] * mask_a,
            s_raw[2] * mask_a,
            s_raw[3] * mask_a,
        ];
        *d = blend_layer_pixel(*d, s, mode, encoded_gamut);
    }
}

/// Blends linear premultiplied pixels using the document's layer transfer encoding, when present.
/// The result is linear and premultiplied so it can go back into the scene or a raster tile.
#[inline]
#[must_use]
pub fn blend_layer_pixel(
    dst: [f32; 4],
    src: [f32; 4],
    mode: BlendMode,
    encoded_gamut: Option<ColorGamut>,
) -> [f32; 4] {
    let Some(gamut) = encoded_gamut else {
        return blend_premul_pixel(dst, src, mode);
    };
    if src[3] <= 0.0 {
        return dst;
    }
    if mode == BlendMode::Erase {
        return blend_premul_pixel(dst, src, mode);
    }
    if matches!(mode, BlendMode::Normal | BlendMode::PassThrough)
        && (src[3] >= 1.0 || dst[3] <= 0.0)
    {
        return src;
    }
    let dst = map_premul_rgb(dst, |v| linear_to_encoded_gamut(v, gamut));
    let src = map_premul_rgb(src, |v| linear_to_encoded_gamut(v, gamut));
    map_premul_rgb(blend_premul_pixel(dst, src, mode), |v| {
        encoded_to_linear_gamut(v, gamut)
    })
}

#[inline]
fn map_premul_rgb([r, g, b, a]: [f32; 4], transfer: impl Fn(f32) -> f32) -> [f32; 4] {
    if a <= 0.0 {
        return [0.0; 4];
    }
    let inv_a = a.recip();
    [
        transfer(r * inv_a) * a,
        transfer(g * inv_a) * a,
        transfer(b * inv_a) * a,
        a,
    ]
}

pub fn blend_premul_pixel(dst: [f32; 4], src: [f32; 4], mode: BlendMode) -> [f32; 4] {
    let sa = src[3].clamp(0.0, 1.0);
    if sa <= 0.0 {
        return dst;
    }
    let da = dst[3].clamp(0.0, 1.0);

    match mode {
        BlendMode::Normal | BlendMode::PassThrough => {
            let inv_sa = 1.0 - sa;
            [
                src[0] + dst[0] * inv_sa,
                src[1] + dst[1] * inv_sa,
                src[2] + dst[2] * inv_sa,
                sa + da * inv_sa,
            ]
        }
        BlendMode::Erase => {
            let keep = 1.0 - sa;
            [dst[0] * keep, dst[1] * keep, dst[2] * keep, dst[3] * keep]
        }
        BlendMode::AddGlow => [
            (dst[0] + src[0]).min(1.0),
            (dst[1] + src[1]).min(1.0),
            (dst[2] + src[2]).min(1.0),
            (da + sa * (1.0 - da)).min(1.0),
        ],
        BlendMode::BinaryColor => {
            if sa < 0.5 {
                dst
            } else {
                let sr = (src[0] / sa).clamp(0.0, 1.0);
                let sg = (src[1] / sa).clamp(0.0, 1.0);
                let sb = (src[2] / sa).clamp(0.0, 1.0);
                [
                    if sr >= 0.5 { 1.0 } else { 0.0 },
                    if sg >= 0.5 { 1.0 } else { 0.0 },
                    if sb >= 0.5 { 1.0 } else { 0.0 },
                    1.0,
                ]
            }
        }
        BlendMode::Hue | BlendMode::Saturation | BlendMode::Color | BlendMode::Luminosity => {
            let sr = (src[0] / sa).clamp(0.0, 1.0);
            let sg = (src[1] / sa).clamp(0.0, 1.0);
            let sb = (src[2] / sa).clamp(0.0, 1.0);

            let (dr, dg, db) = if da > 1e-6 {
                (
                    (dst[0] / da).clamp(0.0, 1.0),
                    (dst[1] / da).clamp(0.0, 1.0),
                    (dst[2] / da).clamp(0.0, 1.0),
                )
            } else {
                (sr, sg, sb)
            };

            let b_rgb = [dr, dg, db];
            let s_rgb = [sr, sg, sb];
            let [br, bg, bb] = match mode {
                BlendMode::Hue => set_lum(set_sat(s_rgb, sat(b_rgb)), lum(b_rgb)),
                BlendMode::Saturation => set_lum(set_sat(b_rgb, sat(s_rgb)), lum(b_rgb)),
                BlendMode::Color => set_lum(s_rgb, lum(b_rgb)),
                BlendMode::Luminosity => set_lum(b_rgb, lum(s_rgb)),
                _ => s_rgb,
            };

            let inv_sa = 1.0 - sa;
            let inv_da = 1.0 - da;
            [
                (src[0] * inv_da + dst[0] * inv_sa + sa * da * br).clamp(0.0, 1.0),
                (src[1] * inv_da + dst[1] * inv_sa + sa * da * bg).clamp(0.0, 1.0),
                (src[2] * inv_da + dst[2] * inv_sa + sa * da * bb).clamp(0.0, 1.0),
                (sa + da * inv_sa).clamp(0.0, 1.0),
            ]
        }
        BlendMode::Multiply
        | BlendMode::Screen
        | BlendMode::Overlay
        | BlendMode::Darken
        | BlendMode::Lighten
        | BlendMode::ColorDodge
        | BlendMode::ColorBurn
        | BlendMode::LinearBurn
        | BlendMode::SoftLight
        | BlendMode::HardLight
        | BlendMode::ShadeShine
        | BlendMode::Shade
        | BlendMode::Shine => {
            // Unpremultiply for separable blend math, then re-composite with Porter-Duff.
            let sr = (src[0] / sa).clamp(0.0, 1.0);
            let sg = (src[1] / sa).clamp(0.0, 1.0);
            let sb = (src[2] / sa).clamp(0.0, 1.0);

            let (dr, dg, db) = if da > 1e-6 {
                (
                    (dst[0] / da).clamp(0.0, 1.0),
                    (dst[1] / da).clamp(0.0, 1.0),
                    (dst[2] / da).clamp(0.0, 1.0),
                )
            } else {
                (sr, sg, sb)
            };

            let blend_channel = |b: f32, s: f32| -> f32 {
                match mode {
                    BlendMode::Multiply => b * s,
                    BlendMode::Screen => 1.0 - (1.0 - b) * (1.0 - s),
                    BlendMode::Overlay => {
                        if b < 0.5 {
                            2.0 * b * s
                        } else {
                            1.0 - 2.0 * (1.0 - b) * (1.0 - s)
                        }
                    }
                    BlendMode::Darken => b.min(s),
                    BlendMode::Lighten => b.max(s),
                    BlendMode::LinearBurn => (b + s - 1.0).max(0.0),
                    BlendMode::ColorDodge => {
                        if s >= 0.9999 {
                            1.0
                        } else {
                            (b / (1.0 - s)).min(1.0)
                        }
                    }
                    BlendMode::ColorBurn => {
                        if s <= 0.0001 {
                            0.0
                        } else {
                            (1.0 - (1.0 - b) / s).max(0.0)
                        }
                    }
                    BlendMode::HardLight => {
                        if s < 0.5 {
                            2.0 * b * s
                        } else {
                            1.0 - 2.0 * (1.0 - b) * (1.0 - s)
                        }
                    }
                    BlendMode::SoftLight => ((1.0 - 2.0 * s) * b * b + 2.0 * s * b).clamp(0.0, 1.0),
                    BlendMode::ShadeShine => {
                        if s >= 0.5 {
                            (b + (2.0 * s - 1.0)).min(1.0)
                        } else {
                            (b * (2.0 * s)).max(0.0)
                        }
                    }
                    BlendMode::Shade => {
                        let tone = b * s;
                        (tone * 0.75 + (b - (1.0 - s) * 0.25) * 0.25).clamp(0.0, 1.0)
                    }
                    BlendMode::Shine => (b + s * 0.85 * (1.0 - b * 0.65)).clamp(0.0, 1.0),
                    _ => s,
                }
            };

            let br = blend_channel(dr, sr);
            let bg = blend_channel(dg, sg);
            let bb = blend_channel(db, sb);

            let inv_sa = 1.0 - sa;
            let inv_da = 1.0 - da;
            // SVG/PDF compositing equation for premultiplied separable blend modes.
            let out_r = src[0] * inv_da + dst[0] * inv_sa + sa * da * br;
            let out_g = src[1] * inv_da + dst[1] * inv_sa + sa * da * bg;
            let out_b = src[2] * inv_da + dst[2] * inv_sa + sa * da * bb;
            let out_a = sa + da * inv_sa;
            [
                out_r.clamp(0.0, 1.0),
                out_g.clamp(0.0, 1.0),
                out_b.clamp(0.0, 1.0),
                out_a.clamp(0.0, 1.0),
            ]
        }
    }
}

#[inline]
fn lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

#[inline]
fn clip_color(c: [f32; 3]) -> [f32; 3] {
    let l = lum(c);
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    let mut out = c;
    if n < 0.0 && (l - n).abs() > 1e-6 {
        let denom = l - n;
        for ch in &mut out {
            *ch = l + ((*ch - l) * l) / denom;
        }
    }
    if x > 1.0 && (x - l).abs() > 1e-6 {
        let denom = x - l;
        for ch in &mut out {
            *ch = l + ((*ch - l) * (1.0 - l)) / denom;
        }
    }
    [
        out[0].clamp(0.0, 1.0),
        out[1].clamp(0.0, 1.0),
        out[2].clamp(0.0, 1.0),
    ]
}

#[inline]
fn set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - lum(c);
    clip_color([c[0] + d, c[1] + d, c[2] + d])
}

#[inline]
fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

#[inline]
fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let mut idx = [0usize, 1, 2];
    idx.sort_by(|&a, &b| c[a].total_cmp(&c[b]));
    let [min_i, mid_i, max_i] = idx;
    let mut out = [0.0_f32; 3];
    if c[max_i] > c[min_i] {
        out[mid_i] = ((c[mid_i] - c[min_i]) * s) / (c[max_i] - c[min_i]);
        out[max_i] = s;
    } else {
        out[mid_i] = 0.0;
        out[max_i] = 0.0;
    }
    out[min_i] = 0.0;
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tile::f32_to_u16;

    #[test]
    fn batch_srgb_conversion_preserves_every_linear_level_and_grid_pixels() {
        let linear: Vec<_> = (0..=u16::MAX)
            .map(|v| [u16_to_f32(v) * 0.5, -0.1, 0.75, 0.5])
            .collect();
        // Place the entire region between grid lines to exercise both conversion loops.
        let roi = RectU32::new(1, 1, 256, 256);
        let mut out = vec![0; linear.len() * 4];
        for grid in [None, Some(512)] {
            out.fill(0);
            linear_acc_to_srgb_into(&linear, roi, grid, &mut out);
            for (level, &pixel) in (0..=u16::MAX).zip(out.as_chunks::<4>().0) {
                let value = u16_to_f32(level);
                assert_eq!(f32_to_u16(value), level);
                let red = (linear_to_srgb_f32(value) * 255.0).round() as u8;
                assert_eq!(pixel, [red, 0, 255, 128], "level {level}");
            }
        }
    }

    #[test]
    fn linear_quantization_saturates_and_rounds_to_nearest() {
        for value in [f32::NEG_INFINITY, -1.0, f32::NAN] {
            assert_eq!(f32_to_u16(value), 0);
        }
        assert_eq!(f32_to_u16(0.5), 32768);
        assert_eq!(f32_to_u16(1.25), u16::MAX);
        assert_eq!(f32_to_u16(f32::INFINITY), u16::MAX);
    }

    #[test]
    fn levels_lut_matches_exact_powf_across_gammas_and_shadows() {
        let mut samples = vec![
            0.0_f32,
            1.0 / 65535.0,
            linear_to_srgb_f32(1.0 / 65535.0),
            1.0 / 4096.0,
            1.0 / 512.0,
            1.0 / 256.0,
            1.0 / 255.0,
            1.0,
        ];
        for i in 0..=255 {
            samples.push(i as f32 / 255.0);
        }
        for &gamma in &[0.1_f32, 0.5, 1.0, 2.2, 3.0, 5.0] {
            let lut = LevelsLut::new(0.0, gamma, 1.0);
            let inv_gamma = 1.0 / gamma;
            for &c in &samples {
                let exact = c.clamp(0.0, 1.0).powf(inv_gamma);
                let got = lut.sample(c);
                let err = (got - exact).abs();
                if c < 1.0 / 256.0 {
                    assert!(
                        err < 1e-7,
                        "shadow gamma={gamma} c={c}: got={got} exact={exact} err={err}"
                    );
                } else {
                    assert!(
                        err < 1e-4,
                        "gamma={gamma} c={c}: got={got} exact={exact} err={err}"
                    );
                }
            }
        }
        // Regression check for the exact Codex counterexample (linear 1/65535, gamma=3).
        let lut = LevelsLut::new(0.0, 3.0, 1.0);
        let c = linear_to_srgb_f32(1.0 / 65535.0);
        let exact = c.powf(1.0 / 3.0);
        assert!((lut.sample(c) - exact).abs() < 1e-7);
        assert_eq!(
            (lut.sample(c) * 255.0).round() as u8,
            (exact * 255.0).round() as u8
        );
    }
}
