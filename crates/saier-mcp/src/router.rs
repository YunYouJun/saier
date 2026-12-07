use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use thiserror::Error;

use saier_brush::{
    erase_vector_strokes_at, rasterize_dab_into_tile, sample_catmull_rom, touched_tiles_for_dab,
    BrushPreset, DabGenerator, StrokePoint,
};
use saier_command::{
    AuthorKind, CommandError, DocumentStore, KernelCommand, MergeReport, NodeKind, NodePropsPatch,
    TileDelta, TreeOp, VectorOp,
};
use saier_scene::{
    composite_roi_with_grid, smart_flood_fill, srgb_u8_to_linear, FloodFillParams, NodeContent,
    PointHit, RectU32, SceneOutline, SemanticMeta, TileBuffer, TileCoord, VectorStroke,
};

use crate::render::{decode_png_to_rgba, downscale_rgba, draw_bounds_overlay, encode_rgba_to_png};
use crate::tools::{
    CanvasCaptureViewParams, CaptureViewResult, LayerKindInput, LayerMutateAction,
    LayerMutateParams, LayerMutateResult, ProposalBeginParams, ProposalBeginResult,
    ProposalCommitParams, ProposalDiscardParams, ProposalDiscardResult, RasterApplyPatchParams,
    RasterApplyPatchResult, SceneGetOutlineParams, SceneQueryPointParams, SmartFloodFillParams,
    SmartFloodFillResult, VectorDrawStrokesParams, VectorDrawStrokesResult,
    VectorEraseIntersectionParams, VectorEraseIntersectionResult,
};

/// Errors returned by [`McpToolRouter`].
#[derive(Debug, Error)]
pub enum McpError {
    #[error("unknown MCP tool: {0}")]
    UnknownTool(String),

    #[error("invalid tool parameters: {0}")]
    InvalidParams(#[from] serde_json::Error),

    #[error("command execution failed: {0}")]
    Command(#[from] CommandError),

    #[error("invalid input: {0}")]
    Validation(String),
}

/// Stateless JSON dispatcher wrapping a [`DocumentStore`] for MCP integration.
pub struct McpToolRouter {
    store: DocumentStore,
    proposal_titles: HashMap<String, String>,
}

impl McpToolRouter {
    #[must_use]
    pub fn new(store: DocumentStore) -> Self {
        Self {
            store,
            proposal_titles: HashMap::new(),
        }
    }

    #[must_use]
    pub const fn store(&self) -> &DocumentStore {
        &self.store
    }

    pub fn store_mut(&mut self) -> &mut DocumentStore {
        &mut self.store
    }

    /// Returns MCP `tools/list` schema descriptors for all supported native engine tools.
    #[must_use]
    pub fn tool_definitions() -> serde_json::Value {
        serde_json::json!([
            {
                "name": "scene_get_outline",
                "description": "Returns the compact scene graph outline (layers, bounds, blend modes, semantic roles) without pixel data.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "branch": { "type": "string", "default": "main" }
                    }
                }
            },
            {
                "name": "scene_query_point",
                "description": "Queries top-to-bottom visible layers hitting pixel coordinate (x, y) with sampled sRGB colors.",
                "inputSchema": {
                    "type": "object",
                    "required": ["x", "y"],
                    "properties": {
                        "branch": { "type": "string", "default": "main" },
                        "x": { "type": "integer", "minimum": 0 },
                        "y": { "type": "integer", "minimum": 0 }
                    }
                }
            },
            {
                "name": "canvas_capture_view",
                "description": "Renders an ROI or downscaled full canvas offscreen into PNG with optional coordinate grid and layer bounding boxes.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "branch": { "type": "string", "default": "main" },
                        "roi": { "type": "object" },
                        "max_dim": { "type": "integer", "minimum": 16 },
                        "grid_step_px": { "type": "integer", "minimum": 8 },
                        "draw_bounds_overlay": { "type": "boolean", "default": false }
                    }
                }
            },
            {
                "name": "proposal_begin",
                "description": "Creates an isolated MVCC proposal branch for non-disruptive AI edits.",
                "inputSchema": {
                    "type": "object",
                    "required": ["proposal_id", "title"],
                    "properties": {
                        "proposal_id": { "type": "string" },
                        "title": { "type": "string" },
                        "from_branch": { "type": "string", "default": "main" }
                    }
                }
            },
            {
                "name": "proposal_commit",
                "description": "Performs 3-way tile merge from a proposal branch into target_branch as a single undoable Transaction.",
                "inputSchema": {
                    "type": "object",
                    "required": ["proposal_id"],
                    "properties": {
                        "proposal_id": { "type": "string" },
                        "target_branch": { "type": "string", "default": "main" },
                        "strategy": { "type": "string", "enum": ["FailOnConflict", "PreferProposal", "PreferTarget", "ForkConflictingLayerToAiDraft"] }
                    }
                }
            },
            {
                "name": "proposal_discard",
                "description": "Discards a proposal branch and garbage-collects unreachable tiles.",
                "inputSchema": {
                    "type": "object",
                    "required": ["proposal_id"],
                    "properties": {
                        "proposal_id": { "type": "string" }
                    }
                }
            },
            {
                "name": "layer_mutate",
                "description": "Creates, deletes, reorders, or updates properties/semantic metadata of scene nodes.",
                "inputSchema": {
                    "type": "object",
                    "required": ["branch", "action"],
                    "properties": {
                        "branch": { "type": "string" },
                        "action": { "type": "string", "enum": ["create", "delete", "reorder", "set_props", "set_semantic"] }
                    }
                }
            },
            {
                "name": "vector_draw_strokes",
                "description": "Fits a Catmull-Rom curve through keypoints with a pressure envelope and renders with native brush stamps.",
                "inputSchema": {
                    "type": "object",
                    "required": ["branch", "layer_id", "brush_preset", "color", "keypoints"],
                    "properties": {
                        "branch": { "type": "string" },
                        "layer_id": { "type": "integer", "minimum": 1 },
                        "brush_preset": { "type": "string" },
                        "radius": { "type": "number" },
                        "color": { "type": "array" },
                        "keypoints": { "type": "array" }
                    }
                }
            },
            {
                "name": "smart_flood_fill",
                "description": "Reference-layer gap-closing flood fill for flatting and cel-shading.",
                "inputSchema": {
                    "type": "object",
                    "required": ["branch", "target_layer", "seed_points", "color"],
                    "properties": {
                        "branch": { "type": "string" },
                        "target_layer": { "type": "integer", "minimum": 1 },
                        "reference_layers": { "type": "array" },
                        "seed_points": { "type": "array" },
                        "color": { "type": "array" },
                        "tolerance": { "type": "number" },
                        "close_gap_px": { "type": "integer" },
                        "expand_px": { "type": "integer" }
                    }
                }
            },
            {
                "name": "raster_apply_patch",
                "description": "Injects an external PNG image (via local path or base64) into a raster layer ROI with optional edge feathering.",
                "inputSchema": {
                    "type": "object",
                    "required": ["branch", "layer_id", "roi"],
                    "properties": {
                        "branch": { "type": "string" },
                        "layer_id": { "type": "integer", "minimum": 1 },
                        "roi": { "type": "object" },
                        "image_path": { "type": "string" },
                        "png_base64": { "type": "string" },
                        "mask_feather_px": { "type": "integer" }
                    }
                }
            },
            {
                "name": "vector_erase_intersection",
                "description": "CSP-style vector eraser removing stroke segments up to intersections with crossing strokes.",
                "inputSchema": {
                    "type": "object",
                    "required": ["branch", "layer_id", "center", "radius"],
                    "properties": {
                        "branch": { "type": "string" },
                        "layer_id": { "type": "integer", "minimum": 1 },
                        "center": { "type": "array" },
                        "radius": { "type": "number" },
                        "mode": { "type": "string", "enum": ["whole_stroke", "segment", "up_to_intersection"] }
                    }
                }
            }
        ])
    }

    /// Dispatches a raw MCP tool call by name and JSON arguments.
    pub fn dispatch(
        &mut self,
        tool_name: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, McpError> {
        match tool_name {
            "scene_get_outline" => {
                let p: SceneGetOutlineParams = serde_json::from_value(params)?;
                Ok(serde_json::to_value(self.scene_get_outline(p)?)?)
            }
            "scene_query_point" => {
                let p: SceneQueryPointParams = serde_json::from_value(params)?;
                Ok(serde_json::to_value(self.scene_query_point(p)?)?)
            }
            "canvas_capture_view" => {
                let p: CanvasCaptureViewParams = serde_json::from_value(params)?;
                let (result, _) = self.canvas_capture_view_with_rgba(p)?;
                Ok(serde_json::to_value(result)?)
            }
            "proposal_begin" => {
                let p: ProposalBeginParams = serde_json::from_value(params)?;
                Ok(serde_json::to_value(self.proposal_begin(p)?)?)
            }
            "proposal_commit" => {
                let p: ProposalCommitParams = serde_json::from_value(params)?;
                Ok(serde_json::to_value(self.proposal_commit(p)?)?)
            }
            "proposal_discard" => {
                let p: ProposalDiscardParams = serde_json::from_value(params)?;
                Ok(serde_json::to_value(self.proposal_discard(p)?)?)
            }
            "layer_mutate" => {
                let p: LayerMutateParams = serde_json::from_value(params)?;
                Ok(serde_json::to_value(self.layer_mutate(p)?)?)
            }
            "vector_draw_strokes" => {
                let p: VectorDrawStrokesParams = serde_json::from_value(params)?;
                Ok(serde_json::to_value(self.vector_draw_strokes(p)?)?)
            }
            "smart_flood_fill" => {
                let p: SmartFloodFillParams = serde_json::from_value(params)?;
                Ok(serde_json::to_value(self.smart_flood_fill(p)?)?)
            }
            "raster_apply_patch" => {
                let p: RasterApplyPatchParams = serde_json::from_value(params)?;
                Ok(serde_json::to_value(self.raster_apply_patch(p)?)?)
            }
            "vector_erase_intersection" => {
                let p: VectorEraseIntersectionParams = serde_json::from_value(params)?;
                Ok(serde_json::to_value(self.vector_erase_intersection(p)?)?)
            }
            other => Err(McpError::UnknownTool(other.to_owned())),
        }
    }

    pub fn scene_get_outline(
        &self,
        params: SceneGetOutlineParams,
    ) -> Result<SceneOutline, McpError> {
        let snap = self.store.snapshot(&params.branch)?;
        Ok(snap.to_outline())
    }

    pub fn scene_query_point(
        &self,
        params: SceneQueryPointParams,
    ) -> Result<Vec<PointHit>, McpError> {
        let snap = self.store.snapshot(&params.branch)?;
        Ok(snap.query_point(self.store.pool(), params.x, params.y))
    }

    /// Renders an ROI offscreen using the deterministic CPU compositor and returns
    /// both the metadata summary (with optional PNG base64) and raw straight sRGB RGBA8 bytes.
    pub fn canvas_capture_view_with_rgba(
        &self,
        params: CanvasCaptureViewParams,
    ) -> Result<(CaptureViewResult, Vec<u8>), McpError> {
        let snap = self.store.snapshot(&params.branch)?;
        let (canvas_w, canvas_h) = snap.canvas_size;
        let roi = params
            .roi
            .unwrap_or_else(|| RectU32::new(0, 0, canvas_w, canvas_h));
        let clamped_w = roi.width.min(canvas_w.saturating_sub(roi.x));
        let clamped_h = roi.height.min(canvas_h.saturating_sub(roi.y));
        let effective_roi = RectU32::new(roi.x, roi.y, clamped_w, clamped_h);

        let full_rgba =
            composite_roi_with_grid(&snap, self.store.pool(), effective_roi, params.grid_step_px);
        let (mut rgba, out_w, out_h) = match params.max_dim {
            Some(max_d) => {
                downscale_rgba(&full_rgba, effective_roi.width, effective_roi.height, max_d)
            }
            None => (full_rgba, effective_roi.width, effective_roi.height),
        };

        if params.draw_bounds_overlay {
            draw_bounds_overlay(&mut rgba, out_w, out_h, effective_roi, &snap);
        }

        let png_base64 = if params.include_png_base64 && out_w > 0 && out_h > 0 {
            let png_bytes = encode_rgba_to_png(&rgba, out_w, out_h)?;
            Some(BASE64.encode(png_bytes))
        } else {
            None
        };

        let len = rgba.len();
        let hash = fnv1a_bytes(&rgba);
        let result = CaptureViewResult {
            width: out_w,
            height: out_h,
            rgba_byte_len: len,
            content_hash: hash,
            preview_rgba_len: len,
            png_base64,
        };
        Ok((result, rgba))
    }

    pub fn proposal_begin(
        &mut self,
        params: ProposalBeginParams,
    ) -> Result<ProposalBeginResult, McpError> {
        if params.proposal_id.trim().is_empty() {
            return Err(McpError::Validation(
                "proposal_id must not be empty".to_owned(),
            ));
        }
        let branch = proposal_branch_name(&params.proposal_id);
        let base_commit = self.store.create_branch(&branch, &params.from_branch)?;
        self.proposal_titles.insert(branch.clone(), params.title);
        Ok(ProposalBeginResult {
            branch,
            base_commit,
        })
    }

    pub fn proposal_commit(
        &mut self,
        params: ProposalCommitParams,
    ) -> Result<MergeReport, McpError> {
        let branch = proposal_branch_name(&params.proposal_id);
        let report = self
            .store
            .merge_proposal(&branch, &params.target_branch, params.strategy)?;
        self.store.discard_branch(&branch)?;
        self.proposal_titles.remove(&branch);
        Ok(report)
    }

    pub fn proposal_discard(
        &mut self,
        params: ProposalDiscardParams,
    ) -> Result<ProposalDiscardResult, McpError> {
        let branch = proposal_branch_name(&params.proposal_id);
        self.store.discard_branch(&branch)?;
        self.proposal_titles.remove(&branch);
        let reclaimed_tiles = self.store.gc_unreachable_tiles();
        Ok(ProposalDiscardResult {
            branch,
            reclaimed_tiles,
        })
    }

    pub fn layer_mutate(
        &mut self,
        params: LayerMutateParams,
    ) -> Result<LayerMutateResult, McpError> {
        let author = AuthorKind::Agent {
            agent_id: "mcp".to_owned(),
        };
        let snap = self.store.snapshot(&params.branch)?;

        match params.op {
            LayerMutateAction::Create {
                name,
                parent,
                index,
                kind,
                semantic_role,
                blend_mode,
                opacity,
                clipping_mask,
                lock_alpha,
            } => {
                let id = self.store.alloc_node_id();
                let parent_id = parent.unwrap_or(snap.root_id);
                let node_kind = match kind {
                    LayerKindInput::Group => NodeKind::Group,
                    LayerKindInput::Raster => NodeKind::Raster,
                    LayerKindInput::Vector => NodeKind::Vector,
                };
                let mut cmds = vec![KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                    id,
                    parent: parent_id,
                    index,
                    name: name.clone(),
                    kind: node_kind,
                    semantic: SemanticMeta {
                        role: semantic_role,
                        tags: Vec::new(),
                        notes: None,
                    },
                })];

                let patch = NodePropsPatch {
                    name: None,
                    visible: None,
                    opacity,
                    blend_mode,
                    clipping_mask,
                    lock_alpha,
                    transform: None,
                    watercolor_fringe: None,
                };
                if patch != NodePropsPatch::default() {
                    cmds.push(KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                        node_id: id,
                        patch,
                    }));
                }

                let commit_id = self.store.commit(
                    &params.branch,
                    format!("Create layer {name}"),
                    author.clone(),
                    KernelCommand::Transaction {
                        label: format!("Create layer {name}"),
                        author,
                        commands: cmds,
                    },
                )?;
                Ok(LayerMutateResult {
                    commit_id,
                    node_id: id,
                })
            }
            LayerMutateAction::Delete { node_id } => {
                let commit_id = self.store.commit(
                    &params.branch,
                    format!("Delete node {node_id:?}"),
                    author,
                    KernelCommand::MutateSceneTree(TreeOp::DeleteNode { node_id }),
                )?;
                Ok(LayerMutateResult { commit_id, node_id })
            }
            LayerMutateAction::Reorder {
                node_id,
                new_parent,
                new_index,
            } => {
                let commit_id = self.store.commit(
                    &params.branch,
                    format!("Reorder node {node_id:?}"),
                    author,
                    KernelCommand::MutateSceneTree(TreeOp::ReorderNode {
                        node_id,
                        new_parent,
                        new_index,
                    }),
                )?;
                Ok(LayerMutateResult { commit_id, node_id })
            }
            LayerMutateAction::SetProps { node_id, patch } => {
                let commit_id = self.store.commit(
                    &params.branch,
                    format!("Set node props {node_id:?}"),
                    author,
                    KernelCommand::MutateSceneTree(TreeOp::SetNodeProps { node_id, patch }),
                )?;
                Ok(LayerMutateResult { commit_id, node_id })
            }
            LayerMutateAction::SetSemantic { node_id, semantic } => {
                let commit_id = self.store.commit(
                    &params.branch,
                    format!("Set node semantic {node_id:?}"),
                    author,
                    KernelCommand::MutateSceneTree(TreeOp::SetSemantic { node_id, semantic }),
                )?;
                Ok(LayerMutateResult { commit_id, node_id })
            }
        }
    }

    pub fn vector_draw_strokes(
        &mut self,
        params: VectorDrawStrokesParams,
    ) -> Result<VectorDrawStrokesResult, McpError> {
        if params.keypoints.len() < 2 {
            return Err(McpError::Validation(
                "keypoints must contain at least 2 points".to_owned(),
            ));
        }

        let snap = self.store.snapshot(&params.branch)?;
        let node = snap
            .node(params.layer_id)
            .ok_or(CommandError::NodeNotFound(params.layer_id))?;
        let existing_tiles = match &node.content {
            NodeContent::Vector { cached_tiles, .. } => cached_tiles.clone(),
            _ => {
                return Err(CommandError::InvalidNodeKind {
                    id: params.layer_id,
                    expected: "Vector",
                }
                .into());
            }
        };

        let lock_alpha = node.lock_alpha;
        let points = sample_catmull_rom(
            &params.keypoints,
            params.subdivisions_per_segment,
            params.envelope,
        );
        let point_count = points.len();

        let preset = BrushPreset::from_id(&params.brush_preset, params.radius);
        let mut dab_gen = DabGenerator::new();
        dab_gen.begin_stroke();

        let mut dabs = Vec::new();
        for (idx, pt) in points.iter().enumerate() {
            let sp = StrokePoint {
                x: pt.x,
                y: pt.y,
                pressure: pt.pressure,
                tilt_x: pt.tilt_x,
                tilt_y: pt.tilt_y,
                time_ms: (idx as f64) * 4.0,
            };
            dabs.extend(dab_gen.add_point(&preset, params.color, sp));
        }
        dabs.extend(dab_gen.finish_stroke(&preset, params.color));

        let mut scratch: HashMap<TileCoord, TileBuffer> = HashMap::new();
        for dab in &dabs {
            for coord in touched_tiles_for_dab(dab) {
                let buf = scratch.entry(coord).or_insert_with(|| {
                    existing_tiles
                        .get(&coord)
                        .and_then(|tid| self.store.pool().get(*tid))
                        .map(|arc_buf| (**arc_buf).clone())
                        .unwrap_or_default()
                });
                rasterize_dab_into_tile(buf, coord, dab, false, lock_alpha);
            }
        }

        let mut touched_coords: Vec<TileCoord> = scratch.keys().copied().collect();
        touched_coords.sort();

        let mut tile_deltas = Vec::new();
        for coord in &touched_coords {
            let before = existing_tiles.get(coord).copied();
            let after = scratch
                .remove(coord)
                .and_then(|buf| self.store.pool_mut().insert(buf));
            if before != after {
                tile_deltas.push(TileDelta {
                    coord: *coord,
                    before,
                    after,
                });
            }
        }

        let stroke_id = self.store.alloc_stroke_id();
        let stroke = VectorStroke {
            id: stroke_id,
            brush_preset_id: preset.id,
            color: params.color,
            width: params.radius * 2.0,
            points: Arc::new(points),
        };

        let touched_tile_count = tile_deltas.len();
        let commit_id = self.store.commit(
            &params.branch,
            format!("Vector draw stroke #{stroke_id}"),
            AuthorKind::Agent {
                agent_id: "mcp".to_owned(),
            },
            KernelCommand::MutateVectorStrokes {
                layer_id: params.layer_id,
                ops: vec![VectorOp::AddStroke(stroke)],
                tile_deltas,
            },
        )?;

        Ok(VectorDrawStrokesResult {
            commit_id,
            stroke_id,
            point_count,
            dab_count: dabs.len(),
            touched_tile_count,
        })
    }

    pub fn smart_flood_fill(
        &mut self,
        params: SmartFloodFillParams,
    ) -> Result<SmartFloodFillResult, McpError> {
        let snap = self.store.snapshot(&params.branch)?;
        let node = snap
            .node(params.target_layer)
            .ok_or(CommandError::NodeNotFound(params.target_layer))?;
        let existing_tiles = match &node.content {
            NodeContent::Raster { tiles } => tiles.clone(),
            _ => {
                return Err(CommandError::InvalidNodeKind {
                    id: params.target_layer,
                    expected: "Raster",
                }
                .into());
            }
        };

        let ff_params = FloodFillParams {
            reference_layers: params.reference_layers,
            target_layer: params.target_layer,
            seed_points: params
                .seed_points
                .into_iter()
                .map(|[x, y]| (x, y))
                .collect(),
            color: params.color,
            tolerance: params.tolerance,
            close_gap_px: params.close_gap_px,
            expand_px: params.expand_px,
            roi: params.roi,
        };

        let output = smart_flood_fill(&snap, self.store.pool(), &ff_params)
            .ok_or_else(|| McpError::Validation("smart flood fill failed".to_owned()))?;

        let mut deltas = Vec::new();
        for (coord, buf) in output.dirty_tiles {
            let before = existing_tiles.get(&coord).copied();
            let after = self.store.pool_mut().insert(buf);
            if before != after {
                deltas.push(TileDelta {
                    coord,
                    before,
                    after,
                });
            }
        }
        let touched_tile_count = deltas.len();
        let commit_id = self.store.commit(
            &params.branch,
            "Smart flood fill",
            AuthorKind::Agent {
                agent_id: "mcp".to_owned(),
            },
            KernelCommand::PatchRasterTiles {
                layer_id: params.target_layer,
                deltas,
                source_meta: None,
            },
        )?;

        Ok(SmartFloodFillResult {
            commit_id,
            filled_pixel_count: output.filled_pixel_count,
            touched_tile_count,
        })
    }

    pub fn raster_apply_patch(
        &mut self,
        params: RasterApplyPatchParams,
    ) -> Result<RasterApplyPatchResult, McpError> {
        let png_bytes = if let Some(b64) = &params.png_base64 {
            BASE64
                .decode(b64)
                .map_err(|e| McpError::Validation(format!("invalid png_base64: {e}")))?
        } else if let Some(path) = &params.image_path {
            std::fs::read(path)
                .map_err(|e| McpError::Validation(format!("failed to read image_path: {e}")))?
        } else {
            return Err(McpError::Validation(
                "raster_apply_patch requires either image_path or png_base64".to_owned(),
            ));
        };

        let (src_rgba, src_w, src_h) = decode_png_to_rgba(&png_bytes)?;
        let snap = self.store.snapshot(&params.branch)?;
        let node = snap
            .node(params.layer_id)
            .ok_or(CommandError::NodeNotFound(params.layer_id))?;
        let existing_tiles = match &node.content {
            NodeContent::Raster { tiles } => tiles.clone(),
            _ => {
                return Err(CommandError::InvalidNodeKind {
                    id: params.layer_id,
                    expected: "Raster",
                }
                .into());
            }
        };
        let lock_alpha = node.lock_alpha;

        let apply_w = params.roi.width.min(src_w);
        let apply_h = params.roi.height.min(src_h);
        let mut scratch: HashMap<TileCoord, TileBuffer> = HashMap::new();

        for dy in 0..apply_h {
            for dx in 0..apply_w {
                let idx = ((dy * src_w + dx) as usize) * 4;
                let sr = srgb_u8_to_linear(src_rgba[idx]);
                let sg = srgb_u8_to_linear(src_rgba[idx + 1]);
                let sb = srgb_u8_to_linear(src_rgba[idx + 2]);
                let mut sa = f32::from(src_rgba[idx + 3]) / 255.0;

                if params.mask_feather_px > 0 {
                    let edge_dist = dx.min(dy).min(apply_w - 1 - dx).min(apply_h - 1 - dy);
                    let feather =
                        ((edge_dist + 1) as f32 / (params.mask_feather_px as f32)).clamp(0.0, 1.0);
                    sa *= feather;
                }
                if sa <= 0.0 {
                    continue;
                }

                let doc_x = (params.roi.x + dx) as i32;
                let doc_y = (params.roi.y + dy) as i32;
                let coord = TileCoord::from_pixel(doc_x, doc_y);
                let (ox, oy) = coord.pixel_origin();
                let lx = (doc_x - ox) as u32;
                let ly = (doc_y - oy) as u32;

                let buf = scratch.entry(coord).or_insert_with(|| {
                    existing_tiles
                        .get(&coord)
                        .and_then(|tid| self.store.pool().get(*tid))
                        .map(|arc_buf| (**arc_buf).clone())
                        .unwrap_or_default()
                });
                buf.blend_pixel_over(lx, ly, [sr, sg, sb, sa], lock_alpha);
            }
        }

        let mut coords: Vec<TileCoord> = scratch.keys().copied().collect();
        coords.sort();
        let mut deltas = Vec::new();
        for coord in coords {
            let before = existing_tiles.get(&coord).copied();
            let after = scratch
                .remove(&coord)
                .and_then(|buf| self.store.pool_mut().insert(buf));
            if before != after {
                deltas.push(TileDelta {
                    coord,
                    before,
                    after,
                });
            }
        }
        let touched_tile_count = deltas.len();
        let commit_id = self.store.commit(
            &params.branch,
            "Apply raster patch",
            AuthorKind::Agent {
                agent_id: "mcp".to_owned(),
            },
            KernelCommand::PatchRasterTiles {
                layer_id: params.layer_id,
                deltas,
                source_meta: None,
            },
        )?;

        Ok(RasterApplyPatchResult {
            commit_id,
            applied_width: apply_w,
            applied_height: apply_h,
            touched_tile_count,
        })
    }

    pub fn vector_erase_intersection(
        &mut self,
        params: VectorEraseIntersectionParams,
    ) -> Result<VectorEraseIntersectionResult, McpError> {
        let snap = self.store.snapshot(&params.branch)?;
        let node = snap
            .node(params.layer_id)
            .ok_or(CommandError::NodeNotFound(params.layer_id))?;
        let (strokes, existing_tiles) = match &node.content {
            NodeContent::Vector {
                strokes,
                cached_tiles,
            } => (strokes.clone(), cached_tiles.clone()),
            _ => {
                return Err(CommandError::InvalidNodeKind {
                    id: params.layer_id,
                    expected: "Vector",
                }
                .into());
            }
        };

        let before_stroke_count = strokes.len();
        let mut next_id = strokes.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        let updated_strokes = erase_vector_strokes_at(
            &strokes,
            params.center,
            params.radius,
            params.mode,
            &mut next_id,
        );
        let after_stroke_count = updated_strokes.len();

        let mut ops: Vec<VectorOp> = strokes
            .iter()
            .map(|s| VectorOp::RemoveStroke { stroke_id: s.id })
            .collect();
        for s in &updated_strokes {
            ops.push(VectorOp::AddStroke(s.clone()));
        }

        // Re-rasterize surviving strokes cleanly into fresh tiles.
        let mut scratch: HashMap<TileCoord, TileBuffer> = HashMap::new();
        for stroke in &updated_strokes {
            let radius = (stroke.width * 0.5).max(0.5);
            let preset = BrushPreset::from_id(&stroke.brush_preset_id, radius);
            let mut dab_gen = DabGenerator::new();
            dab_gen.begin_stroke();
            for (idx, pt) in stroke.points.iter().enumerate() {
                let sp = StrokePoint {
                    x: pt.x,
                    y: pt.y,
                    pressure: pt.pressure,
                    tilt_x: pt.tilt_x,
                    tilt_y: pt.tilt_y,
                    time_ms: (idx as f64) * 4.0,
                };
                for dab in dab_gen.add_point(&preset, stroke.color, sp) {
                    for coord in touched_tiles_for_dab(&dab) {
                        let buf = scratch.entry(coord).or_default();
                        rasterize_dab_into_tile(buf, coord, &dab, false, node.lock_alpha);
                    }
                }
            }
            for dab in dab_gen.finish_stroke(&preset, stroke.color) {
                for coord in touched_tiles_for_dab(&dab) {
                    let buf = scratch.entry(coord).or_default();
                    rasterize_dab_into_tile(buf, coord, &dab, false, node.lock_alpha);
                }
            }
        }

        let mut all_coords: HashSet<TileCoord> = existing_tiles.keys().copied().collect();
        all_coords.extend(scratch.keys().copied());
        let mut sorted_coords: Vec<TileCoord> = all_coords.into_iter().collect();
        sorted_coords.sort();

        let mut tile_deltas = Vec::new();
        for coord in sorted_coords {
            let before = existing_tiles.get(&coord).copied();
            let after = scratch
                .remove(&coord)
                .and_then(|buf| self.store.pool_mut().insert(buf));
            if before != after {
                tile_deltas.push(TileDelta {
                    coord,
                    before,
                    after,
                });
            }
        }

        let touched_tile_count = tile_deltas.len();
        let commit_id = self.store.commit(
            &params.branch,
            "Vector intersection erase",
            AuthorKind::Agent {
                agent_id: "mcp".to_owned(),
            },
            KernelCommand::MutateVectorStrokes {
                layer_id: params.layer_id,
                ops,
                tile_deltas,
            },
        )?;

        Ok(VectorEraseIntersectionResult {
            commit_id,
            before_stroke_count,
            after_stroke_count,
            touched_tile_count,
        })
    }
}

fn proposal_branch_name(proposal_id: &str) -> String {
    if proposal_id.starts_with("proposal/") {
        proposal_id.to_owned()
    } else {
        format!("proposal/{proposal_id}")
    }
}

fn fnv1a_bytes(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}
