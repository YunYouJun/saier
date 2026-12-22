use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::node::{NodeContent, SceneNode, DEFAULT_WATERCOLOR_FRINGE_RADIUS};
use crate::print_template::PrintTemplateSpec;
use crate::tile::{linear_to_srgb_u8, u16_to_f32, TileBuffer, TileSource};
use crate::types::{
    Affine2D, BlendMode, ColorGamut, ColorProfile, ImpastoLighting, LayerBlendSpace, NodeId, Rect,
    RevisionId, SemanticMeta, SemanticRole, TileCoord, TileId, TILE_SIZE,
};

/// Lightweight JSON projection of a node stripped of pixel buffers and tile maps.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutlineNode {
    pub id: NodeId,
    pub name: String,
    pub kind: String,
    pub visible: bool,
    pub opacity: f32,
    pub blend_mode: BlendMode,
    pub clipping_mask: bool,
    pub lock_alpha: bool,
    pub bounds: Rect,
    pub semantic: SemanticMeta,
    pub tile_count: usize,
    pub stroke_count: usize,
    pub children: Vec<OutlineNode>,
}

/// Lightweight structural outline of the entire document for MCP inspection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneOutline {
    pub revision_id: RevisionId,
    pub canvas_size: (u32, u32),
    pub color_profile: ColorProfile,
    pub root: OutlineNode,
}

/// Top-to-bottom pixel hit information returned by [`DocumentSnapshot::query_point`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PointHit {
    pub node_id: NodeId,
    pub name: String,
    pub role: SemanticRole,
    pub rgba_srgb: [u8; 4],
    pub alpha: f32,
}

/// Immutable O(1)-cloneable snapshot of the entire document at a single revision.
#[derive(Clone, Debug)]
pub struct DocumentSnapshot {
    pub revision_id: RevisionId,
    pub root_id: NodeId,
    pub nodes: Arc<BTreeMap<NodeId, Arc<SceneNode>>>,
    pub canvas_size: (u32, u32),
    pub color_profile: ColorProfile,
    pub layer_blend_space: LayerBlendSpace,
    pub dpi: f32,
    pub impasto_lighting: ImpastoLighting,
    pub print_template: Option<PrintTemplateSpec>,
}

impl DocumentSnapshot {
    /// Creates an empty document with a root group node `NodeId(0)`.
    #[must_use]
    pub fn new_empty(width: u32, height: u32, color_profile: ColorProfile) -> Self {
        let root_id = NodeId(0);
        let root = Arc::new(SceneNode {
            id: root_id,
            name: "Root".to_owned(),
            parent: None,
            children: Vec::new(),
            visible: true,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            clipping_mask: false,
            lock_alpha: false,
            transform: Affine2D::IDENTITY,
            bounds: Rect::EMPTY,
            mask_tiles: None,
            media_tiles: None,
            mask_enabled: true,
            watercolor_fringe: 0.0,
            watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
            locked: false,
            selection_source: false,
            paper_texture: None,
            semantic: SemanticMeta::default(),
            content: NodeContent::Group,
        });
        let mut nodes = BTreeMap::new();
        nodes.insert(root_id, root);

        Self {
            revision_id: RevisionId(0),
            root_id,
            nodes: Arc::new(nodes),
            canvas_size: (width, height),
            color_profile,
            layer_blend_space: LayerBlendSpace::default(),
            dpi: 300.0,
            impasto_lighting: ImpastoLighting::default(),
            print_template: None,
        }
    }

    /// Returns the gamut whose transfer function is used when compositing layers in encoded RGB.
    #[must_use]
    pub const fn encoded_layer_blend_gamut(&self) -> Option<ColorGamut> {
        match self.layer_blend_space {
            LayerBlendSpace::LinearRgb => None,
            LayerBlendSpace::EncodedRgb => Some(self.color_profile.gamut()),
        }
    }

    /// Looks up a node in the snapshot.
    #[must_use]
    pub fn node(&self, id: NodeId) -> Option<&Arc<SceneNode>> {
        self.nodes.get(&id)
    }

    /// Collects every [`TileId`] referenced by any node (including layer masks and media tiles) in this snapshot.
    pub fn collect_live_tile_ids(&self, out: &mut HashSet<TileId>) {
        for node in self.nodes.values() {
            if let Some(tiles) = node.tiles() {
                out.extend(tiles.values().copied());
            }
            if let Some(mask_tiles) = &node.mask_tiles {
                out.extend(mask_tiles.values().copied());
            }
            if let Some(media_tiles) = &node.media_tiles {
                out.extend(media_tiles.values().copied());
            }
        }
    }

    /// Clones `Arc<TileBuffer>` handles for all tiles (including layer masks and media tiles) referenced by this snapshot.
    #[must_use]
    pub fn collect_tile_arcs<T: TileSource>(&self, pool: &T) -> HashMap<TileId, Arc<TileBuffer>> {
        let mut out = HashMap::new();
        for node in self.nodes.values() {
            for tile_map in [
                node.tiles(),
                node.mask_tiles.as_ref(),
                node.media_tiles.as_ref(),
            ]
            .into_iter()
            .flatten()
            {
                for &tid in tile_map.values() {
                    if let std::collections::hash_map::Entry::Vacant(entry) = out.entry(tid) {
                        if let Some(arc) = pool.get_tile(tid) {
                            entry.insert(arc);
                        }
                    }
                }
            }
        }
        out
    }

    /// Projects the scene graph into a compact, pixel-free JSON-ready [`SceneOutline`].
    #[must_use]
    pub fn to_outline(&self) -> SceneOutline {
        let root = self
            .build_outline_node(self.root_id)
            .expect("snapshot must contain root node");
        SceneOutline {
            revision_id: self.revision_id,
            canvas_size: self.canvas_size,
            color_profile: self.color_profile,
            root,
        }
    }

    fn build_outline_node(&self, id: NodeId) -> Option<OutlineNode> {
        let node = self.nodes.get(&id)?;
        let (kind, tile_count, stroke_count) = match &node.content {
            NodeContent::Group => ("group", 0, 0),
            NodeContent::Raster { tiles } => ("raster", tiles.len(), 0),
            NodeContent::Vector {
                strokes,
                cached_tiles,
            } => ("vector", cached_tiles.len(), strokes.len()),
            NodeContent::Adjustment(_) => ("adjustment", 0, 0),
            NodeContent::Text { cached_tiles, .. } => ("text", cached_tiles.len(), 0),
            NodeContent::Ruler(_) => ("ruler", 0, 0),
        };
        let children = node
            .children
            .iter()
            .filter_map(|child_id| self.build_outline_node(*child_id))
            .collect();

        Some(OutlineNode {
            id: node.id,
            name: node.name.clone(),
            kind: kind.to_owned(),
            visible: node.visible,
            opacity: node.opacity,
            blend_mode: node.blend_mode,
            clipping_mask: node.clipping_mask,
            lock_alpha: node.lock_alpha,
            bounds: node.bounds,
            semantic: node.semantic.clone(),
            tile_count,
            stroke_count,
            children,
        })
    }

    /// Queries all visible layers top-to-bottom whose pixel at `(x, y)` is non-transparent.
    #[must_use]
    pub fn query_point<T: TileSource>(&self, pool: &T, x: u32, y: u32) -> Vec<PointHit> {
        let mut hits = Vec::new();
        if x >= self.canvas_size.0 || y >= self.canvas_size.1 {
            return hits;
        }
        self.query_point_recursive(self.root_id, pool, x, y, &mut hits);
        hits
    }

    fn query_point_recursive<T: TileSource>(
        &self,
        node_id: NodeId,
        pool: &T,
        x: u32,
        y: u32,
        hits: &mut Vec<PointHit>,
    ) {
        let Some(node) = self.nodes.get(&node_id) else {
            return;
        };
        if !node.visible || node.opacity <= 0.0 {
            return;
        }

        // Children are ordered bottom-to-top, so iterate in reverse for top-to-bottom hits.
        for &child_id in node.children.iter().rev() {
            self.query_point_recursive(child_id, pool, x, y, hits);
        }

        if let Some(tiles) = node.tiles() {
            let coord = TileCoord::from_pixel(x as i32, y as i32);
            if let Some(tile_id) = tiles.get(&coord) {
                if let Some(buf) = pool.get_tile(*tile_id) {
                    let lx = x.rem_euclid(TILE_SIZE);
                    let ly = y.rem_euclid(TILE_SIZE);
                    let raw = buf.get_pixel(lx, ly);
                    let a = u16_to_f32(raw[3]) * node.opacity.clamp(0.0, 1.0);
                    if a > 0.0 {
                        let raw_a = u16_to_f32(raw[3]).max(1e-6);
                        let sr = linear_to_srgb_u8(u16_to_f32(raw[0]) / raw_a);
                        let sg = linear_to_srgb_u8(u16_to_f32(raw[1]) / raw_a);
                        let sb = linear_to_srgb_u8(u16_to_f32(raw[2]) / raw_a);
                        let sa = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
                        hits.push(PointHit {
                            node_id: node.id,
                            name: node.name.clone(),
                            role: node.semantic.role,
                            rgba_srgb: [sr, sg, sb, sa],
                            alpha: a,
                        });
                    }
                }
            }
        }
    }
}
