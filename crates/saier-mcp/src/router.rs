use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use thiserror::Error;

use saier_brush::{
    erase_vector_strokes_at, rasterize_dab_into_tile, rasterize_vector_strokes_to_tiles_bounded,
    sample_catmull_rom, sample_catmull_rom_with_pressures, sample_path_with_corners,
    sample_polyline_with_pressures, touched_tile_range_for_dab, try_vectorize_tiles_to_strokes,
    BrushDab, BrushPreset, BrushTextureKind, DabGenerator, PressureEnvelope, SmudgeConfig,
    SmudgeState, StrokePoint, VectorRasterLimits, VectorizeOptions,
};
use saier_command::{
    AuthorKind, CommandError, DocumentStore, KernelCommand, MergeReport, MergeStrategy, NodeKind,
    NodePropsPatch, StrokeMeta, TileDelta, TreeOp, VectorOp,
};
use saier_scene::{
    composite_roi_with_grid, rasterize_filled_polygon, resolve_contracted_sample_roi,
    resolve_working_roi, smart_flood_fill, srgb_u8_to_linear, DocumentSnapshot, FillShapeParams,
    FloodFillParams, NodeContent, NodeId, PointHit, Rect, RectU32, SceneOutline, SemanticMeta,
    TileBuffer, TileCoord, VectorStroke, VectorStrokeStyle, TILE_SIZE,
};
use saier_storage::{
    resolve_canonical_project_path, ProjectWriteLock, SaierProjectDb, StagedProjectDir,
    StorageError, StoredTimelapseFrame,
};
use saier_timelapse::{
    encode_fill_alpha_rle, encode_fill_mask_rle, remap_recorded_stroke_layers,
    resolve_ancestor_clip_groups, resolve_clip_base_ref, rgba8_to_sparse_tiles,
    RecordedBrushOverrides, RecordedFillOp, RecordedLayerMeta, RecordedStroke, TimelapseConfig,
    TimelapseError, TimelapseFrame, TimelapseRecorder, TrajectoryDocument, TrajectoryRecorder,
    TrajectoryReplayOptions, SAIER_TRAJECTORY_SCHEMA,
};

use crate::render::{
    decode_png_to_rgba, downscale_rgba, draw_bounds_overlay, draw_grid_labels, encode_rgba_to_png,
};
use crate::tools::{
    BatchExecuteParams, BatchExecuteResult, CanvasCaptureViewParams, CaptureViewResult,
    HistoryStepParams, HistoryStepResult, LayerKindInput, LayerMutateAction, LayerMutateParams,
    LayerMutateResult, PointerMoveParams, PointerMoveResult, ProjectIoAction, ProjectIoParams,
    ProjectIoResult, ProposalBeginParams, ProposalBeginResult, ProposalCommitParams,
    ProposalDiscardParams, ProposalDiscardResult, RasterApplyPatchParams, RasterApplyPatchResult,
    RasterDrawStrokesParams, RasterDrawStrokesResult, RasterFillShapeParams, RasterFillShapeResult,
    RasterVectorizeToLayerParams, RasterVectorizeToLayerResult, RecordingConfigureParams,
    RecordingExportKind, RecordingExportParams, RecordingExportResult, RecordingGetStatusParams,
    RecordingImportMode, RecordingImportParams, RecordingImportResult, RecordingStatusResult,
    SceneGetOutlineParams, SceneQueryPointParams, SmartFloodFillParams, SmartFloodFillResult,
    StrokePointInput, VectorDrawStrokesParams, VectorDrawStrokesResult,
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

    #[error("timelapse error: {0}")]
    Timelapse(#[from] TimelapseError),

    #[error("storage error: {0}")]
    Storage(#[from] StorageError),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Clone, Debug)]
struct AutosaveBinding {
    canonical_path: PathBuf,
    expected_fingerprint: Option<(u64, u64)>,
    dirty: bool,
    detached: bool,
}

const MAX_MCP_STROKE_POINTS: usize = 100_000;
const MAX_MCP_SUBDIVISIONS_PER_SEGMENT: usize = 256;
const MAX_MCP_COORD_ABS: f32 = 1_000_000.0;
const MAX_MCP_RADIUS: f32 = 1024.0;
const MAX_MCP_DABS: usize = 250_000;
const MAX_MCP_DAB_TILE_TOUCHES: u64 = 2_000_000;
const MAX_MCP_SCRATCH_TILES: usize = 512;
const MAX_MCP_SHAPE_VERTICES: usize = 50_000;
const MAX_MCP_SHAPE_WORK: u64 = 250_000_000;
const MAX_MCP_FEATHER_PX: f32 = 64.0;

/// JSON dispatcher wrapping a [`DocumentStore`] plus optional timelapse and trajectory recording.
pub struct McpToolRouter {
    store: DocumentStore,
    proposal_titles: HashMap<String, String>,
    timelapse: Option<Arc<TimelapseRecorder>>,
    trajectory: TrajectoryRecorder,
    trajectory_enabled: bool,
    hover_trajectory_enabled: bool,
    staged_trajectories: HashMap<String, TrajectoryRecorder>,
    undone_trajectories: HashMap<String, Vec<(u64, Vec<RecordedStroke>)>>,
    dirty_since_last_project_io: bool,
    loaded_project_state: Option<(PathBuf, Option<(u64, u64)>)>,
    autosave_binding: Option<AutosaveBinding>,
    known_project_fingerprints: HashMap<PathBuf, Option<(u64, u64)>>,
}

impl McpToolRouter {
    #[must_use]
    pub fn new(store: DocumentStore) -> Self {
        Self {
            store,
            proposal_titles: HashMap::new(),
            timelapse: None,
            trajectory: TrajectoryRecorder::new(),
            trajectory_enabled: true,
            hover_trajectory_enabled: true,
            staged_trajectories: HashMap::new(),
            undone_trajectories: HashMap::new(),
            dirty_since_last_project_io: false,
            loaded_project_state: None,
            autosave_binding: None,
            known_project_fingerprints: HashMap::new(),
        }
    }

    /// Attaches an already-registered [`TimelapseRecorder`] without re-registering it as a store observer.
    ///
    /// Callers using this builder are responsible for having registered `timelapse` via
    /// [`DocumentStore::add_observer`] beforehand.
    #[must_use]
    pub fn with_timelapse(mut self, timelapse: Arc<TimelapseRecorder>) -> Self {
        self.timelapse = Some(timelapse);
        self
    }

    /// Creates a [`TimelapseRecorder`], registers it on the [`DocumentStore`], and attaches it to this router.
    pub fn attach_timelapse(&mut self, config: TimelapseConfig) -> Arc<TimelapseRecorder> {
        let tl = Arc::new(TimelapseRecorder::start(config));
        self.store.add_observer(tl.clone());
        self.timelapse = Some(tl.clone());
        tl
    }

    #[must_use]
    pub fn timelapse(&self) -> Option<&Arc<TimelapseRecorder>> {
        self.timelapse.as_ref()
    }

    #[must_use]
    pub const fn trajectory(&self) -> &TrajectoryRecorder {
        &self.trajectory
    }

    pub fn trajectory_mut(&mut self) -> &mut TrajectoryRecorder {
        &mut self.trajectory
    }

    pub fn set_trajectory_enabled(&mut self, enabled: bool) {
        self.trajectory_enabled = enabled;
    }

    #[must_use]
    pub const fn is_trajectory_enabled(&self) -> bool {
        self.trajectory_enabled
    }

    pub fn set_hover_trajectory_enabled(&mut self, enabled: bool) {
        self.hover_trajectory_enabled = enabled;
    }

    #[must_use]
    pub const fn is_hover_trajectory_enabled(&self) -> bool {
        self.hover_trajectory_enabled
    }

    #[must_use]
    pub const fn store(&self) -> &DocumentStore {
        &self.store
    }

    pub fn store_mut(&mut self) -> &mut DocumentStore {
        &mut self.store
    }

    #[must_use]
    pub const fn has_unsaved_mutations(&self) -> bool {
        self.dirty_since_last_project_io
    }

    /// Returns MCP `tools/list` schema descriptors for all supported native engine tools.
    #[must_use]
    pub fn tool_definitions() -> serde_json::Value {
        let mut raster_draw_strokes_tool = serde_json::json!({
            "name": "raster_draw_strokes",
            "description": "Draws or erases a brush stroke on a raster layer from keypoints or explicit StrokePoints and records it in the trajectory log. Use sai2_watercolor or sai_watercolor_blend for pressure-driven pickup and pigment mixing on the active layer.",
            "inputSchema": {
                "type": "object",
                "required": ["layer_id"],
                "anyOf": [
                    { "required": ["points"] },
                    { "required": ["keypoints"] }
                ],
                "properties": {
                    "branch": { "type": "string", "default": "main" },
                    "layer_id": { "type": "integer", "minimum": 1 },
                    "brush_preset": { "type": "string", "default": "pen" },
                    "radius": { "type": "number", "exclusiveMinimum": 0, "default": 4.0 },
                    "color": {
                        "type": "array",
                        "items": { "type": "number", "minimum": 0, "maximum": 1 },
                        "minItems": 4,
                        "maxItems": 4
                    },
                    "color_space": { "type": "string", "enum": ["srgb", "linear"], "default": "srgb" },
                    "opacity": { "type": "number", "minimum": 0, "maximum": 1 },
                    "erase": { "type": "boolean", "default": false },
                    "keypoints": {
                        "type": "array",
                        "minItems": 2,
                        "items": {
                            "type": "array",
                            "items": { "type": "number" },
                            "minItems": 2,
                            "maxItems": 2
                        }
                    },
                    "keypoint_pressures": {
                        "type": "array",
                        "items": { "type": "number", "minimum": 0, "maximum": 1 }
                    },
                    "closed": { "type": "boolean", "default": false },
                    "points": {
                        "type": "array",
                        "minItems": 1,
                        "items": {
                            "type": "object",
                            "required": ["x", "y"],
                            "properties": {
                                "x": { "type": "number" },
                                "y": { "type": "number" },
                                "pressure": { "type": "number", "minimum": 0, "maximum": 1, "default": 1.0 },
                                "tilt_x": { "type": "number", "default": 0.0 },
                                "tilt_y": { "type": "number", "default": 0.0 },
                                "time_ms": { "type": "number" }
                            }
                        }
                    },
                    "subdivisions_per_segment": { "type": "integer", "minimum": 1, "default": 12 },
                    "envelope": {
                        "type": "object",
                        "oneOf": [
                            {
                                "properties": { "kind": { "const": "Constant" } },
                                "required": ["kind"]
                            },
                            {
                                "properties": {
                                    "kind": { "const": "TaperBoth" },
                                    "min_end": { "type": "number", "minimum": 0, "maximum": 1 }
                                },
                                "required": ["kind", "min_end"]
                            },
                            {
                                "properties": {
                                    "kind": { "const": "TaperIn" },
                                    "min_start": { "type": "number", "minimum": 0, "maximum": 1 }
                                },
                                "required": ["kind", "min_start"]
                            },
                            {
                                "properties": {
                                    "kind": { "const": "TaperOut" },
                                    "min_end": { "type": "number", "minimum": 0, "maximum": 1 }
                                },
                                "required": ["kind", "min_end"]
                            }
                        ]
                    }
                }
            }
        });
        merge_brush_stroke_schema_props(&mut raster_draw_strokes_tool);
        let mut vector_draw_strokes_tool = serde_json::json!({
            "name": "vector_draw_strokes",
            "description": "Fits an open or closed Catmull-Rom curve through keypoints with a pressure envelope and renders with native brush stamps.",
            "inputSchema": {
                "type": "object",
                "required": ["branch", "layer_id", "brush_preset", "color", "keypoints"],
                "properties": {
                    "branch": { "type": "string" },
                    "layer_id": { "type": "integer", "minimum": 1 },
                    "brush_preset": { "type": "string" },
                    "radius": { "type": "number" },
                    "color": { "type": "array" },
                    "color_space": { "type": "string", "enum": ["srgb", "linear"], "default": "srgb" },
                    "opacity": { "type": "number", "minimum": 0, "maximum": 1 },
                    "keypoints": { "type": "array" },
                    "keypoint_pressures": {
                        "type": "array",
                        "items": { "type": "number", "minimum": 0, "maximum": 1 }
                    },
                    "closed": { "type": "boolean", "default": false },
                    "subdivisions_per_segment": { "type": "integer", "minimum": 1, "default": 12 },
                    "envelope": { "type": "object" }
                }
            }
        });
        merge_brush_stroke_schema_props(&mut vector_draw_strokes_tool);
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
                "description": "Creates, deletes, clears, reorders, or updates properties/semantic metadata of scene nodes.",
                "inputSchema": {
                    "type": "object",
                    "required": ["branch", "action"],
                    "properties": {
                        "branch": { "type": "string" },
                        "action": { "type": "string", "enum": ["create", "delete", "reorder", "set_props", "set_semantic", "clear"] },
                        "node_id": { "type": "integer", "minimum": 1 }
                    }
                }
            },
            vector_draw_strokes_tool,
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
                        "color_space": { "type": "string", "enum": ["srgb", "linear"], "default": "srgb" },
                        "tolerance": { "type": "number" },
                        "close_gap_px": { "type": "integer" },
                        "expand_px": { "type": "integer" },
                        "roi": { "type": "object" }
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
            },
            raster_draw_strokes_tool,
            {
                "name": "raster_fill_shape",
                "description": "Directly rasterizes and fills a closed smooth spline or polygon shape onto a raster layer without needing seed points.",
                "inputSchema": {
                    "type": "object",
                    "required": ["layer_id", "keypoints", "color"],
                    "properties": {
                        "branch": { "type": "string", "default": "main" },
                        "layer_id": { "type": "integer", "minimum": 1 },
                        "keypoints": {
                            "type": "array",
                            "minItems": 3,
                            "items": {
                                "type": "array",
                                "items": { "type": "number" },
                                "minItems": 2,
                                "maxItems": 2
                            }
                        },
                        "smooth": { "type": "boolean", "default": true },
                        "sharp_corners": {
                            "type": "array",
                            "items": { "type": "integer", "minimum": 0 }
                        },
                        "subdivisions_per_segment": { "type": "integer", "minimum": 1, "default": 8 },
                        "color": {
                            "type": "array",
                            "items": { "type": "number", "minimum": 0, "maximum": 1 },
                            "minItems": 4,
                            "maxItems": 4
                        },
                        "color_space": { "type": "string", "enum": ["srgb", "linear"], "default": "srgb" },
                        "feather_px": { "type": "number", "minimum": 0, "default": 0.0 }
                    }
                }
            },
            {
                "name": "raster_vectorize_to_layer",
                "description": "Deterministically vectorizes raster lineart in a layer or ROI into a new Vector layer placed right above the source layer.",
                "inputSchema": {
                    "type": "object",
                    "required": ["source_layer_id"],
                    "properties": {
                        "branch": { "type": "string", "default": "main" },
                        "source_layer_id": { "type": "integer", "minimum": 1 },
                        "target_layer_name": { "type": "string", "default": "Vectorized Lineart" },
                        "roi": {
                            "type": "object",
                            "required": ["x", "y", "width", "height"],
                            "properties": {
                                "x": { "type": "integer", "minimum": 0 },
                                "y": { "type": "integer", "minimum": 0 },
                                "width": { "type": "integer", "minimum": 1 },
                                "height": { "type": "integer", "minimum": 1 }
                            }
                        },
                        "brush_preset_id": { "type": "string", "default": "pen" },
                        "color": {
                            "type": "array",
                            "items": { "type": "number", "minimum": 0, "maximum": 1 },
                            "minItems": 4,
                            "maxItems": 4,
                            "default": [0.0, 0.0, 0.0, 1.0]
                        },
                        "color_space": { "type": "string", "enum": ["srgb", "linear"], "default": "srgb" },
                        "alpha_threshold": { "type": "integer", "minimum": 0, "maximum": 255, "default": 32 },
                        "use_luminance": { "type": "boolean", "default": false },
                        "rdp_epsilon": { "type": "number", "minimum": 0, "default": 1.1 },
                        "min_stroke_length_px": { "type": "number", "minimum": 0, "default": 4.0 },
                        "max_stroke_width_px": { "type": "number", "exclusiveMinimum": 0, "default": 28.0 },
                        "hide_source_layer": { "type": "boolean", "default": false }
                    }
                }
            },
            {
                "name": "recording_get_status",
                "description": "Inspects timelapse frame stats, trajectory stroke stats, and optional stroke payload or zstd blob.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "flush": { "type": "boolean", "default": true },
                        "include_strokes": { "type": "boolean", "default": false },
                        "include_zstd_base64": { "type": "boolean", "default": false }
                    }
                }
            },
            {
                "name": "recording_configure",
                "description": "Configures or clears timelapse and trajectory recording state.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "timelapse_enabled": { "type": "boolean" },
                        "trajectory_enabled": { "type": "boolean" },
                        "hover_trajectory_enabled": { "type": "boolean" },
                        "timelapse_max_dim": { "type": "integer", "minimum": 64 },
                        "clear_timelapse": { "type": "boolean", "default": false },
                        "clear_trajectory": { "type": "boolean", "default": false }
                    }
                }
            },
            {
                "name": "recording_export",
                "description": "Exports recorded trajectories as unified saier.trajectory.v1 JSON (writes file when output_path is set; otherwise returns inline trajectory / data_base64 / png_base64) or commit-driven timelapse (PNG sequence/video).",
                "inputSchema": {
                    "type": "object",
                    "required": ["kind"],
                    "properties": {
                        "kind": {
                            "type": "string",
                            "enum": [
                                "trajectory_json",
                                "trajectory_zstd",
                                "trajectory_replay_frame",
                                "trajectory_video",
                                "timelapse_png_sequence",
                                "timelapse_video"
                            ]
                        },
                        "branch": { "type": "string", "default": "main" },
                        "output_path": { "type": "string" },
                        "max_dim": { "type": "integer", "minimum": 16 },
                        "target_seconds": { "type": "integer", "minimum": 1 },
                        "end_hold_secs": { "type": "number", "minimum": 0, "maximum": 10 },
                        "fps": { "type": "integer", "minimum": 1 },
                        "progress": { "type": "number", "minimum": 0, "maximum": 1 },
                        "paper_rgba": { "type": "array" },
                        "include_png_base64": { "type": "boolean", "default": false },
                        "show_cursor": { "type": "boolean", "default": true },
                        "include_hover": { "type": "boolean", "default": true },
                        "animate_fills": { "type": "boolean", "default": true }
                    }
                }
            },
            {
                "name": "recording_import",
                "description": "Imports a unified saier.trajectory.v1 JSON file or inline trajectory document either for replay only (replay_only) or by atomically redrawing its layers onto the canvas (redraw_to_canvas).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "trajectory": { "type": "object" },
                        "branch": { "type": "string", "default": "main" },
                        "mode": {
                            "type": "string",
                            "enum": ["replay_only", "redraw_to_canvas"],
                            "default": "replay_only"
                        },
                        "append": { "type": "boolean", "default": false },
                        "resize_canvas": { "type": "boolean", "default": false }
                    }
                }
            },
            {
                "name": "pointer_move",
                "description": "Records a pen-up hover cursor travel path on the branch trajectory without stamping ink.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "branch": { "type": "string", "default": "main" },
                        "keypoints": { "type": "array" },
                        "points": { "type": "array" }
                    }
                }
            },
            {
                "name": "project_io",
                "description": "Saves or loads a .saier SQLite+zstd project container including layers, history, timelapse frames, and stroke trajectories.",
                "inputSchema": {
                    "type": "object",
                    "required": ["action", "path"],
                    "properties": {
                        "action": { "type": "string", "enum": ["save", "load"] },
                        "path": { "type": "string" }
                    }
                }
            },
            {
                "name": "history_undo",
                "description": "Undoes one or more commits on a branch and rolls back corresponding trajectory entries.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "branch": { "type": "string", "default": "main" },
                        "steps": { "type": "integer", "minimum": 1, "default": 1 }
                    }
                }
            },
            {
                "name": "history_redo",
                "description": "Redoes one or more previously undone commits on a branch.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "branch": { "type": "string", "default": "main" },
                        "steps": { "type": "integer", "minimum": 1, "default": 1 }
                    }
                }
            },
            {
                "name": "batch_execute",
                "description": "Executes multiple layer, drawing, or fill operations sequentially inside a single undoable transaction (1 timelapse frame, full trajectory preservation, atomic rollback on failure).",
                "inputSchema": {
                    "type": "object",
                    "required": ["operations"],
                    "properties": {
                        "branch": { "type": "string", "default": "main" },
                        "label": { "type": "string" },
                        "operations": {
                            "type": "array",
                            "minItems": 1,
                            "items": {
                                "type": "object",
                                "required": ["tool"],
                                "properties": {
                                    "tool": { "type": "string" },
                                    "arguments": { "type": "object" }
                                }
                            }
                        }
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
        let next_commit_before = self.store.counters().next_commit_id;
        let result = match tool_name {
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
            "raster_draw_strokes" => {
                let p: RasterDrawStrokesParams = serde_json::from_value(params)?;
                Ok(serde_json::to_value(self.raster_draw_strokes(p)?)?)
            }
            "raster_fill_shape" => {
                let p: RasterFillShapeParams = serde_json::from_value(params)?;
                Ok(serde_json::to_value(self.raster_fill_shape(p)?)?)
            }
            "raster_vectorize_to_layer" => {
                let p: RasterVectorizeToLayerParams = serde_json::from_value(params)?;
                Ok(serde_json::to_value(self.raster_vectorize_to_layer(p)?)?)
            }
            "recording_get_status" => {
                let p: RecordingGetStatusParams = serde_json::from_value(params)?;
                Ok(serde_json::to_value(self.recording_get_status(p)?)?)
            }
            "recording_configure" => {
                let p: RecordingConfigureParams = serde_json::from_value(params)?;
                Ok(serde_json::to_value(self.recording_configure(p)?)?)
            }
            "recording_export" => {
                let p: RecordingExportParams = serde_json::from_value(params)?;
                Ok(serde_json::to_value(self.recording_export(p)?)?)
            }
            "recording_import" => {
                let p: RecordingImportParams = serde_json::from_value(params)?;
                Ok(serde_json::to_value(self.recording_import(p)?)?)
            }
            "pointer_move" => {
                let p: PointerMoveParams = serde_json::from_value(params)?;
                Ok(serde_json::to_value(self.pointer_move(p)?)?)
            }
            "project_io" => {
                let p: ProjectIoParams = serde_json::from_value(params)?;
                Ok(serde_json::to_value(self.project_io(p)?)?)
            }
            "history_undo" => {
                let p: HistoryStepParams = serde_json::from_value(params)?;
                Ok(serde_json::to_value(self.history_undo(p)?)?)
            }
            "history_redo" => {
                let p: HistoryStepParams = serde_json::from_value(params)?;
                Ok(serde_json::to_value(self.history_redo(p)?)?)
            }
            "batch_execute" => {
                let p: BatchExecuteParams = serde_json::from_value(params)?;
                Ok(serde_json::to_value(self.batch_execute(p)?)?)
            }
            other => Err(McpError::UnknownTool(other.to_owned())),
        }?;
        let next_commit_after = self.store.counters().next_commit_id;
        let is_noop_erase =
            tool_name == "vector_erase_intersection" && next_commit_after == next_commit_before;
        if !is_noop_erase
            && !matches!(
                tool_name,
                "scene_get_outline"
                    | "scene_query_point"
                    | "canvas_capture_view"
                    | "recording_get_status"
                    | "recording_export"
                    | "project_io"
                    | "batch_execute"
            )
        {
            self.dirty_since_last_project_io = true;
            if let Some(binding) = &mut self.autosave_binding {
                binding.dirty = true;
            }
        }
        Ok(result)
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

        if let Some(grid_step) = params.grid_step_px.filter(|&s| s > 0) {
            draw_grid_labels(&mut rgba, out_w, out_h, effective_roi, grid_step);
        }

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
        if self.trajectory_enabled {
            let merged_snap = self.store.snapshot(&params.target_branch)?;
            let mut appended_any = false;
            if let Some(mut staged) = self.staged_trajectories.remove(&branch) {
                staged.retag_since(0, report.merge_commit.0);
                let mut strokes = staged.into_strokes();
                let mut skipped_sets: HashMap<NodeId, HashSet<TileCoord>> = HashMap::new();
                let mut skipped_coords: HashMap<NodeId, Vec<[i32; 2]>> = HashMap::new();
                for &(layer_id, coord) in report
                    .skipped_conflict_tiles
                    .iter()
                    .chain(report.preserved_target_tiles.iter())
                {
                    if skipped_sets.entry(layer_id).or_default().insert(coord) {
                        skipped_coords
                            .entry(layer_id)
                            .or_default()
                            .push([coord.x, coord.y]);
                    }
                }
                for list in skipped_coords.values_mut() {
                    list.sort_unstable();
                }

                strokes.retain_mut(|s| {
                    if s.hover {
                        return true;
                    }
                    let lid = NodeId(s.layer_id);
                    if s.delete_layer {
                        return merged_snap.node(lid).is_none();
                    }
                    if merged_snap.node(lid).is_none() {
                        return false;
                    }
                    if let Some(z) = compute_layer_z_index(&merged_snap, lid) {
                        s.layer_z = Some(z);
                    }
                    if let Some(meta) = extract_layer_meta(&merged_snap, lid) {
                        let lock_alpha = s
                            .layer_meta
                            .as_ref()
                            .map_or(meta.lock_alpha, |m| m.lock_alpha);
                        s.layer_meta = Some(RecordedLayerMeta {
                            blend_mode: meta.blend_mode,
                            clipping_mask: meta.clipping_mask,
                            opacity_u8: meta.opacity_u8,
                            lock_alpha,
                            visible: meta.visible,
                            clip_base: meta.clip_base,
                            ancestor_clip_groups: meta.ancestor_clip_groups,
                        });
                    }
                    if let Some(layer_skipped_vec) = skipped_coords.get(&lid) {
                        let is_vector_layer = matches!(
                            merged_snap.node(lid).map(|n| &n.content),
                            Some(NodeContent::Vector { .. })
                        );
                        if !s.clear_layer && s.fill.is_none() {
                            if let Some(layer_skipped_set) = skipped_sets.get(&lid) {
                                if is_vector_layer && params.strategy == MergeStrategy::PreferTarget
                                {
                                    if stroke_any_tile_skipped(s, layer_skipped_set) {
                                        return false;
                                    }
                                } else if stroke_all_tiles_skipped(s, layer_skipped_set) {
                                    return false;
                                }
                            }
                        }
                        if !(is_vector_layer && params.strategy == MergeStrategy::PreferTarget) {
                            s.excluded_tiles.extend_from_slice(layer_skipped_vec);
                            s.excluded_tiles.sort_unstable();
                            s.excluded_tiles.dedup();
                        }
                    }
                    true
                });
                if strokes.iter().all(|s| s.hover) {
                    strokes.clear();
                }
                if !strokes.is_empty() {
                    appended_any = true;
                    let first_ink = strokes
                        .iter()
                        .find(|s| !s.hover && !s.clear_layer && !s.delete_layer)
                        .map(|s| s.start_point());
                    if params.target_branch == self.record_branch() {
                        if self.hover_trajectory_enabled {
                            if let (Some(prev), Some(next)) =
                                (self.trajectory.last_point(), first_ink)
                            {
                                let len_before = self.trajectory.len();
                                if self.trajectory.record_travel_bridge(prev, next) > 0 {
                                    self.trajectory
                                        .retag_since(len_before, report.merge_commit.0);
                                }
                            }
                        }
                        self.trajectory.append_strokes(strokes);
                    } else {
                        let target = self
                            .staged_trajectories
                            .entry(params.target_branch.clone())
                            .or_default();
                        if self.hover_trajectory_enabled {
                            if let (Some(prev), Some(next)) = (target.last_point(), first_ink) {
                                let len_before = target.len();
                                if target.record_travel_bridge(prev, next) > 0 {
                                    target.retag_since(len_before, report.merge_commit.0);
                                }
                            }
                        }
                        target.append_strokes(strokes);
                    }
                }
            }
            let existing_nodes: HashSet<u64> = merged_snap.nodes.keys().map(|nid| nid.0).collect();
            if params.target_branch == self.record_branch() {
                self.trajectory
                    .record_missing_deleted_layers(&existing_nodes, Some(report.merge_commit.0));
            } else if let Some(target) = self.staged_trajectories.get_mut(&params.target_branch) {
                target.record_missing_deleted_layers(&existing_nodes, Some(report.merge_commit.0));
            }
            if appended_any
                || params.target_branch == self.record_branch()
                || self.staged_trajectories.contains_key(&params.target_branch)
            {
                self.sync_branch_all_layer_meta(&params.target_branch);
            }
            self.undone_trajectories.remove(&params.target_branch);
        } else {
            self.staged_trajectories.remove(&branch);
        }
        Ok(report)
    }

    pub fn proposal_discard(
        &mut self,
        params: ProposalDiscardParams,
    ) -> Result<ProposalDiscardResult, McpError> {
        let branch = proposal_branch_name(&params.proposal_id);
        self.store.discard_branch(&branch)?;
        self.proposal_titles.remove(&branch);
        self.staged_trajectories.remove(&branch);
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
                    ..Default::default()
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
                self.sync_branch_all_layer_meta(&params.branch);
                Ok(LayerMutateResult {
                    commit_id,
                    node_id: id,
                })
            }
            LayerMutateAction::Delete { node_id } => {
                let deleted_ids = collect_subtree_ids(&snap, node_id);
                let commit_id = self.store.commit(
                    &params.branch,
                    format!("Delete node {node_id:?}"),
                    author,
                    KernelCommand::MutateSceneTree(TreeOp::DeleteNode { node_id }),
                )?;
                for did in deleted_ids {
                    self.record_trajectory_delete(&params.branch, did.0, commit_id.0);
                }
                self.sync_branch_all_layer_meta(&params.branch);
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
                self.sync_branch_all_layer_meta(&params.branch);
                Ok(LayerMutateResult { commit_id, node_id })
            }
            LayerMutateAction::SetProps { node_id, patch } => {
                let commit_id = self.store.commit(
                    &params.branch,
                    format!("Set node props {node_id:?}"),
                    author,
                    KernelCommand::MutateSceneTree(TreeOp::SetNodeProps { node_id, patch }),
                )?;
                self.sync_branch_all_layer_meta(&params.branch);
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
            LayerMutateAction::Clear { node_id } => {
                let node = snap
                    .node(node_id)
                    .ok_or(CommandError::NodeNotFound(node_id))?;
                let layer_z = compute_layer_z_index(&snap, node_id);
                let layer_meta = extract_layer_meta(&snap, node_id);
                let cmd = match &node.content {
                    NodeContent::Raster { tiles } => {
                        let deltas = tiles
                            .iter()
                            .map(|(&coord, &tid)| TileDelta {
                                coord,
                                before: Some(tid),
                                after: None,
                            })
                            .collect();
                        KernelCommand::PatchRasterTiles {
                            layer_id: node_id,
                            deltas,
                            source_meta: None,
                        }
                    }
                    NodeContent::Vector {
                        strokes,
                        cached_tiles,
                    } => {
                        let ops = strokes
                            .iter()
                            .map(|s| VectorOp::RemoveStroke { stroke_id: s.id })
                            .collect();
                        let tile_deltas = cached_tiles
                            .iter()
                            .map(|(&coord, &tid)| TileDelta {
                                coord,
                                before: Some(tid),
                                after: None,
                            })
                            .collect();
                        KernelCommand::MutateVectorStrokes {
                            layer_id: node_id,
                            ops,
                            tile_deltas,
                        }
                    }
                    NodeContent::Group
                    | NodeContent::Adjustment(_)
                    | NodeContent::Text { .. }
                    | NodeContent::Ruler(_) => {
                        return Err(CommandError::InvalidNodeKind {
                            id: node_id,
                            expected: "Raster or Vector",
                        }
                        .into());
                    }
                };
                let commit_id = self.store.commit(
                    &params.branch,
                    format!("Clear layer {node_id:?}"),
                    author,
                    cmd,
                )?;
                self.record_trajectory_clear(
                    &params.branch,
                    node_id.0,
                    layer_z,
                    layer_meta,
                    commit_id.0,
                );
                Ok(LayerMutateResult { commit_id, node_id })
            }
        }
    }

    pub fn vector_draw_strokes(
        &mut self,
        params: VectorDrawStrokesParams,
    ) -> Result<VectorDrawStrokesResult, McpError> {
        validate_stroke_inputs(
            params.radius,
            None,
            &params.keypoints,
            params.subdivisions_per_segment,
            params.closed,
        )?;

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
        let canvas_size = snap.canvas_size;
        let layer_z = compute_layer_z_index(&snap, params.layer_id);
        let layer_meta = extract_layer_meta(&snap, params.layer_id);
        let linear_color = params.color_space.to_linear_rgba(params.color);
        let srgb_color = params.color_space.to_srgb_rgba(params.color);

        if let Some(ref ps) = params.keypoint_pressures {
            if !ps.is_empty() && ps.len() != params.keypoints.len() {
                return Err(McpError::Validation(format!(
                    "keypoint_pressures length ({}) must match keypoints length ({})",
                    ps.len(),
                    params.keypoints.len()
                )));
            }
        }

        let points = sample_stroke_path(
            &params.keypoints,
            params.keypoint_pressures.as_deref(),
            params.smooth,
            params.sharp_corners.as_deref(),
            params.subdivisions_per_segment.max(1),
            params.envelope,
            params.closed,
        );
        let point_count = points.len();

        let mut preset = BrushPreset::from_id(&params.brush_preset, params.radius);
        let stored_opacity = params.opacity.map(|o| o.clamp(0.0, 1.0));
        if let Some(opacity) = stored_opacity {
            preset.opacity = opacity;
        }
        let brush_overrides = apply_brush_overrides(
            &mut preset,
            BrushOverrideInputs {
                hardness: params.hardness,
                texture_kind: params.texture_kind.as_deref(),
                texture_strength: params.texture_strength,
                texture_scale: params.texture_scale,
                texture_edge_only: params.texture_edge_only,
                wet_edge: params.wet_edge,
                dilution: params.dilution,
                size_jitter: params.size_jitter,
                scatter: params.scatter,
                roundness: params.roundness,
                rotation: params.rotation,
            },
        )?;
        let stroke_points: Vec<StrokePoint> = points
            .iter()
            .enumerate()
            .map(|(idx, pt)| StrokePoint {
                x: pt.x,
                y: pt.y,
                pressure: pt.pressure,
                tilt_x: pt.tilt_x,
                tilt_y: pt.tilt_y,
                time_ms: (idx as f64) * 4.0,
            })
            .collect();
        let dabs = generate_and_budget_dabs(&preset, linear_color, &stroke_points, canvas_size)?;

        let mut scratch: HashMap<TileCoord, TileBuffer> = HashMap::new();
        for dab in &dabs {
            for coord in touched_canvas_tiles_for_dab(dab, canvas_size) {
                let buf = scratch.entry(coord).or_insert_with(|| {
                    existing_tiles
                        .get(&coord)
                        .and_then(|tid| self.store.pool().get(*tid))
                        .map(|arc_buf| (*arc_buf).clone())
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

        let stroke_style = VectorStrokeStyle {
            hardness: params.hardness.map(|_| preset.hardness),
            texture_kind: params
                .texture_kind
                .as_ref()
                .map(|_| preset.texture_kind.id().to_owned()),
            texture_strength: params.texture_strength.map(|_| preset.texture_strength),
            texture_scale: params.texture_scale.map(|_| preset.texture_scale),
            texture_edge_only: params.texture_edge_only.map(|_| preset.texture_edge_only),
            wet_edge: params.wet_edge.map(|_| preset.wet_edge),
            dilution: params.dilution.map(|_| preset.dilution),
            size_jitter: params.size_jitter.map(|_| preset.size_jitter),
            scatter: params.scatter.map(|_| preset.scatter),
            roundness: params.roundness.map(|_| preset.roundness),
            rotation: params.rotation.map(|_| preset.rotation),
            tilt_dynamics_v2: true,
            stamp_v2: true,
            lock_alpha,
            ..Default::default()
        };
        let stored_style = (!stroke_style.is_default()).then_some(stroke_style);
        let stroke_id = self.store.alloc_stroke_id();
        let stroke = VectorStroke {
            id: stroke_id,
            brush_preset_id: preset.id.clone(),
            color: linear_color,
            width: params.radius * 2.0,
            opacity: stored_opacity,
            style: stored_style,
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
        self.record_trajectory_stroke(
            &params.branch,
            params.layer_id.0,
            layer_z,
            layer_meta,
            Some(commit_id.0),
            &preset,
            srgb_color,
            params.radius,
            false,
            &stroke_points,
            brush_overrides,
        );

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

        let layer_z = compute_layer_z_index(&snap, params.target_layer);
        let layer_meta = extract_layer_meta(&snap, params.target_layer);
        let linear_color = params.color_space.to_linear_rgba(params.color);
        let srgb_color = params.color_space.to_srgb_rgba(params.color);
        let ref_layer_u64s: Vec<u64> = params.reference_layers.iter().map(|id| id.0).collect();
        let expand_px = params.expand_px.clamp(-128, 255);

        let ff_params = FloodFillParams {
            reference_layers: params.reference_layers,
            target_layer: params.target_layer,
            seed_points: params.seed_points.iter().map(|&[x, y]| (x, y)).collect(),
            color: linear_color,
            tolerance: params.tolerance,
            close_gap_px: params.close_gap_px,
            expand_px,
            roi: params.roi,
        };

        if expand_px < 0 {
            if let Some(roi) = resolve_working_roi(
                snap.canvas_size.0,
                snap.canvas_size.1,
                &ff_params.seed_points,
                ff_params.roi,
            ) {
                if resolve_contracted_sample_roi(
                    snap.canvas_size.0,
                    snap.canvas_size.1,
                    roi,
                    expand_px,
                    ff_params.close_gap_px,
                    ff_params.roi.is_some(),
                )
                .is_none()
                {
                    return Err(McpError::Validation(
                        "flood fill contraction halo exceeds working pixel budget".to_owned(),
                    ));
                }
            }
        }

        let output = smart_flood_fill(&snap, self.store.pool(), &ff_params)
            .ok_or_else(|| McpError::Validation("smart flood fill failed".to_owned()))?;

        let effective_roi = output.effective_roi.or(params.roi);
        let fill_mask = output.spread.as_ref().map(encode_fill_mask_rle);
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

        if output.filled_pixel_count > 0 && !params.seed_points.is_empty() {
            let (mask_bounds, mask_rle) = match fill_mask {
                Some((b, r)) => (Some(b), Some(r)),
                None => (None, None),
            };
            let (expand_px_u8, expand_px_signed) = RecordedFillOp::pack_expand_px(expand_px);
            self.record_trajectory_fill(
                &params.branch,
                params.target_layer.0,
                layer_z,
                layer_meta,
                Some(commit_id.0),
                srgb_color,
                RecordedFillOp {
                    seeds: params.seed_points,
                    reference_layers: ref_layer_u64s,
                    tolerance_u8: (params.tolerance.clamp(0.0, 1.0) * 255.0).round() as u8,
                    close_gap_px: params.close_gap_px.min(u32::from(u8::MAX)) as u8,
                    expand_px: expand_px_u8,
                    expand_px_signed,
                    clip_roi: effective_roi.map(|r| [r.x, r.y, r.width, r.height]),
                    mask_bounds,
                    mask_rle,
                    mask_alpha_rle: None,
                    instant: false,
                },
            );
        }

        Ok(SmartFloodFillResult {
            commit_id,
            filled_pixel_count: output.filled_pixel_count,
            touched_tile_count,
            ignored_seed_count: output.ignored_seed_count,
        })
    }

    pub fn raster_vectorize_to_layer(
        &mut self,
        params: RasterVectorizeToLayerParams,
    ) -> Result<RasterVectorizeToLayerResult, McpError> {
        if params.brush_preset_id.trim().is_empty() {
            return Err(McpError::Validation(
                "brush_preset_id must not be empty".to_owned(),
            ));
        }
        if !params.rdp_epsilon.is_finite() || params.rdp_epsilon < 0.0 {
            return Err(McpError::Validation(
                "rdp_epsilon must be finite and >= 0.0".to_owned(),
            ));
        }
        if !params.min_stroke_length_px.is_finite() || params.min_stroke_length_px < 0.0 {
            return Err(McpError::Validation(
                "min_stroke_length_px must be finite and >= 0.0".to_owned(),
            ));
        }
        if !params.max_stroke_width_px.is_finite() || params.max_stroke_width_px <= 0.0 {
            return Err(McpError::Validation(
                "max_stroke_width_px must be finite and > 0.0".to_owned(),
            ));
        }

        let snap = self.store.snapshot(&params.branch)?;
        let node = snap
            .node(params.source_layer_id)
            .ok_or(CommandError::NodeNotFound(params.source_layer_id))?;
        let source_tiles = match &node.content {
            NodeContent::Raster { tiles } => tiles,
            _ => {
                return Err(CommandError::InvalidNodeKind {
                    id: params.source_layer_id,
                    expected: "Raster",
                }
                .into());
            }
        };

        let (canvas_w, canvas_h) = snap.canvas_size;
        let roi = match params.roi {
            Some(r) => {
                let x0 = r.x.min(canvas_w);
                let y0 = r.y.min(canvas_h);
                let x1 = r.x.saturating_add(r.width).min(canvas_w);
                let y1 = r.y.saturating_add(r.height).min(canvas_h);
                RectU32::new(x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0))
            }
            None => {
                let mut min_x = canvas_w;
                let mut min_y = canvas_h;
                let mut max_x = 0u32;
                let mut max_y = 0u32;
                let tile_sz = TILE_SIZE as i32;
                for coord in source_tiles.keys() {
                    let (ox, oy) = coord.pixel_origin();
                    let tx0 = ox.max(0) as u32;
                    let ty0 = oy.max(0) as u32;
                    let tx1 = ox.saturating_add(tile_sz).max(0) as u32;
                    let ty1 = oy.saturating_add(tile_sz).max(0) as u32;
                    let cx0 = tx0.min(canvas_w);
                    let cy0 = ty0.min(canvas_h);
                    let cx1 = tx1.min(canvas_w);
                    let cy1 = ty1.min(canvas_h);
                    if cx1 > cx0 && cy1 > cy0 {
                        min_x = min_x.min(cx0);
                        min_y = min_y.min(cy0);
                        max_x = max_x.max(cx1);
                        max_y = max_y.max(cy1);
                    }
                }
                if max_x > min_x && max_y > min_y {
                    RectU32::new(min_x, min_y, max_x - min_x, max_y - min_y)
                } else {
                    RectU32::new(0, 0, 0, 0)
                }
            }
        };

        let linear_color = params.color_space.to_linear_rgba(params.color);
        let opts = VectorizeOptions {
            alpha_threshold: params.alpha_threshold,
            use_luminance: params.use_luminance,
            min_stroke_length_px: params.min_stroke_length_px,
            rdp_epsilon: params.rdp_epsilon,
            max_stroke_width_px: params.max_stroke_width_px,
            brush_preset_id: params.brush_preset_id,
            color: linear_color,
            ..Default::default()
        };

        let vec_result =
            try_vectorize_tiles_to_strokes(source_tiles, self.store.pool(), roi, &opts)
                .map_err(|e| McpError::Validation(e.to_string()))?;
        let stroke_count = vec_result.strokes.len();
        if stroke_count == 0 {
            return Err(McpError::Validation(
                "no vectorizable strokes found in the specified ROI".to_owned(),
            ));
        }
        let raster_limits = VectorRasterLimits::for_lineart_conversion(canvas_w, canvas_h);
        let rasterized =
            rasterize_vector_strokes_to_tiles_bounded(&vec_result.strokes, false, raster_limits)
                .map_err(|err| {
                    McpError::Validation(format!("vector raster budget exceeded: {err:?}"))
                })?;
        let rasterized: BTreeMap<_, _> = rasterized.into_iter().collect();
        let mut tile_deltas = Vec::new();
        for (coord, buf) in rasterized {
            if let Some(after) = self.store.pool_mut().insert(buf) {
                tile_deltas.push(TileDelta {
                    coord,
                    before: None,
                    after: Some(after),
                });
            }
        }

        let ops: Vec<VectorOp> = vec_result
            .strokes
            .into_iter()
            .map(VectorOp::AddStroke)
            .collect();

        let new_layer_id = self.store.alloc_node_id();
        let parent_id = node.parent.unwrap_or(snap.root_id);
        let insert_index = snap
            .node(parent_id)
            .and_then(|p| {
                p.children
                    .iter()
                    .position(|&id| id == params.source_layer_id)
            })
            .map(|pos| pos + 1);
        let target_name = params
            .target_layer_name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Vectorized Lineart".to_owned());

        let mut commands = vec![KernelCommand::MutateSceneTree(TreeOp::CreateNode {
            id: new_layer_id,
            parent: parent_id,
            index: insert_index,
            name: target_name,
            kind: NodeKind::Vector,
            semantic: SemanticMeta {
                role: saier_scene::SemanticRole::LineArt,
                tags: Vec::new(),
                notes: None,
            },
        })];

        if !ops.is_empty() || !tile_deltas.is_empty() {
            commands.push(KernelCommand::MutateVectorStrokes {
                layer_id: new_layer_id,
                ops,
                tile_deltas,
            });
        }

        if params.hide_source_layer {
            commands.push(KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                node_id: params.source_layer_id,
                patch: NodePropsPatch {
                    visible: Some(false),
                    ..Default::default()
                },
            }));
        }

        let author = AuthorKind::Agent {
            agent_id: "mcp".to_owned(),
        };
        let commit_id = self.store.commit(
            &params.branch,
            "Vectorize raster lineart to vector layer",
            author.clone(),
            KernelCommand::Transaction {
                label: "Vectorize raster lineart to vector layer".to_owned(),
                author,
                commands,
            },
        )?;
        self.sync_branch_all_layer_meta(&params.branch);

        Ok(RasterVectorizeToLayerResult {
            branch: params.branch,
            layer_id: new_layer_id,
            commit_id,
            stroke_count,
            foreground_pixels: vec_result.foreground_pixels,
            skeleton_pixels: vec_result.skeleton_pixels,
            merged_junctions: vec_result.merged_junctions,
        })
    }

    pub fn raster_fill_shape(
        &mut self,
        params: RasterFillShapeParams,
    ) -> Result<RasterFillShapeResult, McpError> {
        if params.keypoints.len() < 3 {
            return Err(McpError::Validation(
                "raster_fill_shape requires at least 3 keypoints".to_owned(),
            ));
        }
        if params.keypoints.len() > MAX_MCP_STROKE_POINTS {
            return Err(McpError::Validation(format!(
                "keypoints length ({}) exceeds maximum ({MAX_MCP_STROKE_POINTS})",
                params.keypoints.len()
            )));
        }
        if let Some(&[x, y]) = params.keypoints.iter().find(|pt| {
            !pt[0].is_finite()
                || !pt[1].is_finite()
                || pt[0].abs() > MAX_MCP_COORD_ABS
                || pt[1].abs() > MAX_MCP_COORD_ABS
        }) {
            return Err(McpError::Validation(format!(
                "keypoint contains out-of-range coordinate: ({x}, {y})"
            )));
        }
        if !params.feather_px.is_finite()
            || params.feather_px < 0.0
            || params.feather_px > MAX_MCP_FEATHER_PX
        {
            return Err(McpError::Validation(format!(
                "feather_px must be in [0.0, {MAX_MCP_FEATHER_PX}]"
            )));
        }
        if params.smooth {
            if params.subdivisions_per_segment > MAX_MCP_SUBDIVISIONS_PER_SEGMENT {
                return Err(McpError::Validation(format!(
                    "subdivisions_per_segment ({}) exceeds maximum ({MAX_MCP_SUBDIVISIONS_PER_SEGMENT})",
                    params.subdivisions_per_segment
                )));
            }
            let subs = params.subdivisions_per_segment.max(1);
            let total = params
                .keypoints
                .len()
                .checked_mul(subs)
                .and_then(|v| v.checked_add(1))
                .ok_or_else(|| {
                    McpError::Validation("smoothed polygon vertex count overflows limit".to_owned())
                })?;
            if total > MAX_MCP_STROKE_POINTS {
                return Err(McpError::Validation(format!(
                    "smoothed polygon vertex count ({total}) exceeds maximum ({MAX_MCP_STROKE_POINTS})"
                )));
            }
        }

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

        let layer_z = compute_layer_z_index(&snap, params.layer_id);
        let layer_meta = extract_layer_meta(&snap, params.layer_id);
        let linear_color = params.color_space.to_linear_rgba(params.color);
        let srgb_color = params.color_space.to_srgb_rgba(params.color);

        let polygon: Vec<[f32; 2]> = if params.smooth {
            sample_stroke_path(
                &params.keypoints,
                None,
                true,
                params.sharp_corners.as_deref(),
                params.subdivisions_per_segment.max(1),
                PressureEnvelope::Constant,
                true,
            )
            .into_iter()
            .map(|p| [p.x, p.y])
            .collect()
        } else {
            params.keypoints
        };
        validate_shape_raster_work(&polygon, snap.canvas_size, params.feather_px)?;

        let output = rasterize_filled_polygon(
            &snap,
            self.store.pool(),
            &FillShapeParams {
                target_layer: params.layer_id,
                polygon,
                color: linear_color,
                feather_px: params.feather_px.max(0.0),
            },
        )
        .ok_or_else(|| McpError::Validation("raster fill shape failed".to_owned()))?;

        let effective_roi = output.effective_roi;
        let fill_mask = output.spread.as_ref().map(|sp| {
            let w = sp.bounds.width.max(1) as usize;
            let seed_idx = sp.distances.iter().position(|&d| d == 0).unwrap_or(0);
            let sx = sp.bounds.x + (seed_idx % w) as u32;
            let sy = sp.bounds.y + (seed_idx / w) as u32;
            let alpha_rle = sp.coverage.as_deref().map(encode_fill_alpha_rle);
            ([sx, sy], encode_fill_mask_rle(sp), alpha_rle)
        });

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
            "Raster fill shape",
            AuthorKind::Agent {
                agent_id: "mcp".to_owned(),
            },
            KernelCommand::PatchRasterTiles {
                layer_id: params.layer_id,
                deltas,
                source_meta: None,
            },
        )?;

        if output.filled_pixel_count > 0 {
            if let Some((seed, (mask_bounds, mask_rle), mask_alpha_rle)) = fill_mask {
                self.record_trajectory_fill(
                    &params.branch,
                    params.layer_id.0,
                    layer_z,
                    layer_meta,
                    Some(commit_id.0),
                    srgb_color,
                    RecordedFillOp {
                        seeds: vec![seed],
                        reference_layers: Vec::new(),
                        tolerance_u8: 0,
                        close_gap_px: 0,
                        expand_px: 0,
                        expand_px_signed: None,
                        clip_roi: effective_roi.map(|r| [r.x, r.y, r.width, r.height]),
                        mask_bounds: Some(mask_bounds),
                        mask_rle: Some(mask_rle),
                        mask_alpha_rle,
                        instant: false,
                    },
                );
            }
        }

        Ok(RasterFillShapeResult {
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
                        .map(|arc_buf| (*arc_buf).clone())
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
        if updated_strokes == *strokes {
            return Ok(VectorEraseIntersectionResult {
                commit_id: self.store.head_commit_id(&params.branch)?,
                before_stroke_count,
                after_stroke_count,
                touched_tile_count: 0,
            });
        }

        let mut ops: Vec<VectorOp> = strokes
            .iter()
            .map(|s| VectorOp::RemoveStroke { stroke_id: s.id })
            .collect();
        for s in &updated_strokes {
            ops.push(VectorOp::AddStroke(s.clone()));
        }

        // Re-rasterize surviving strokes cleanly into fresh tiles after checking aggregate work/tile budget.
        let canvas_size = snap.canvas_size;
        let mut planned_strokes: Vec<(Vec<BrushDab>, bool)> =
            Vec::with_capacity(updated_strokes.len());
        let mut total_dabs: usize = 0;
        let mut total_tile_touches: u64 = 0;
        let mut distinct_tiles: HashSet<TileCoord> = HashSet::new();
        for stroke in &updated_strokes {
            let preset = saier_brush::preset_for_vector_stroke(stroke);
            let mut dab_gen = DabGenerator::new();
            dab_gen.begin_stroke();
            let mut stroke_dabs = Vec::new();
            for (idx, pt) in stroke.points.iter().enumerate() {
                let sp = StrokePoint {
                    x: pt.x,
                    y: pt.y,
                    pressure: pt.pressure,
                    tilt_x: pt.tilt_x,
                    tilt_y: pt.tilt_y,
                    time_ms: (idx as f64) * 4.0,
                };
                stroke_dabs.extend(dab_gen.add_point(&preset, stroke.color, sp));
                if total_dabs.saturating_add(stroke_dabs.len()) > MAX_MCP_DABS {
                    return Err(McpError::Validation(format!(
                        "vector erase rerasterization dab count exceeds budget ({MAX_MCP_DABS})"
                    )));
                }
            }
            stroke_dabs.extend(dab_gen.finish_stroke(&preset, stroke.color));
            total_dabs = total_dabs.saturating_add(stroke_dabs.len());
            if total_dabs > MAX_MCP_DABS {
                return Err(McpError::Validation(format!(
                    "vector erase rerasterization dab count ({total_dabs}) exceeds budget ({MAX_MCP_DABS})"
                )));
            }
            for dab in &stroke_dabs {
                let (raw_min_tx, raw_max_tx, raw_min_ty, raw_max_ty) =
                    touched_tile_range_for_dab(dab);
                if raw_max_tx >= raw_min_tx && raw_max_ty >= raw_min_ty {
                    let raw_w = (i64::from(raw_max_tx) - i64::from(raw_min_tx) + 1).max(0) as u64;
                    let raw_h = (i64::from(raw_max_ty) - i64::from(raw_min_ty) + 1).max(0) as u64;
                    total_tile_touches =
                        total_tile_touches.saturating_add(raw_w.saturating_mul(raw_h));
                    if total_tile_touches > MAX_MCP_DAB_TILE_TOUCHES {
                        return Err(McpError::Validation(format!(
                            "vector erase tile touch count ({total_tile_touches}) exceeds budget ({MAX_MCP_DAB_TILE_TOUCHES})"
                        )));
                    }
                }
                for coord in touched_canvas_tiles_for_dab(dab, canvas_size) {
                    distinct_tiles.insert(coord);
                    if distinct_tiles.len() > MAX_MCP_SCRATCH_TILES {
                        return Err(McpError::Validation(format!(
                            "vector erase distinct tile allocation ({}) exceeds budget ({MAX_MCP_SCRATCH_TILES})",
                            distinct_tiles.len()
                        )));
                    }
                }
            }
            planned_strokes.push((stroke_dabs, stroke.lock_alpha()));
        }

        let mut scratch: HashMap<TileCoord, TileBuffer> = HashMap::new();
        for (stroke_dabs, lock_alpha) in planned_strokes {
            for dab in &stroke_dabs {
                for coord in touched_canvas_tiles_for_dab(dab, canvas_size) {
                    let buf = scratch.entry(coord).or_default();
                    rasterize_dab_into_tile(buf, coord, dab, false, lock_alpha);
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

    pub fn raster_draw_strokes(
        &mut self,
        params: RasterDrawStrokesParams,
    ) -> Result<RasterDrawStrokesResult, McpError> {
        validate_stroke_inputs(
            params.radius,
            params.points.as_deref(),
            &params.keypoints,
            params.subdivisions_per_segment,
            params.closed,
        )?;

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
        let canvas_size = snap.canvas_size;
        let layer_z = compute_layer_z_index(&snap, params.layer_id);
        let layer_meta = extract_layer_meta(&snap, params.layer_id);
        let linear_color = params.color_space.to_linear_rgba(params.color);
        let srgb_color = params.color_space.to_srgb_rgba(params.color);

        let stroke_points: Vec<StrokePoint> = match params.points {
            Some(pts) if !pts.is_empty() => pts
                .into_iter()
                .enumerate()
                .map(|(idx, p)| StrokePoint {
                    x: p.x,
                    y: p.y,
                    pressure: p.pressure.clamp(0.0, 1.0),
                    tilt_x: p.tilt_x,
                    tilt_y: p.tilt_y,
                    time_ms: p.time_ms.unwrap_or((idx as f64) * 4.0),
                })
                .collect(),
            _ => {
                if params.keypoints.len() < 2 {
                    return Err(McpError::Validation(
                        "raster_draw_strokes requires non-empty points or at least 2 keypoints"
                            .to_owned(),
                    ));
                }
                if let Some(ref ps) = params.keypoint_pressures {
                    if !ps.is_empty() && ps.len() != params.keypoints.len() {
                        return Err(McpError::Validation(format!(
                            "keypoint_pressures length ({}) must match keypoints length ({})",
                            ps.len(),
                            params.keypoints.len()
                        )));
                    }
                }
                let sampled = sample_stroke_path(
                    &params.keypoints,
                    params.keypoint_pressures.as_deref(),
                    params.smooth,
                    params.sharp_corners.as_deref(),
                    params.subdivisions_per_segment.max(1),
                    params.envelope,
                    params.closed,
                );
                sampled
                    .into_iter()
                    .enumerate()
                    .map(|(idx, pt)| StrokePoint {
                        x: pt.x,
                        y: pt.y,
                        pressure: pt.pressure,
                        tilt_x: pt.tilt_x,
                        tilt_y: pt.tilt_y,
                        time_ms: (idx as f64) * 4.0,
                    })
                    .collect()
            }
        };
        let point_count = stroke_points.len();

        let mut preset = BrushPreset::from_id(&params.brush_preset, params.radius);
        if let Some(opacity) = params.opacity {
            preset.opacity = opacity.clamp(0.0, 1.0);
        }
        let brush_overrides = apply_brush_overrides(
            &mut preset,
            BrushOverrideInputs {
                hardness: params.hardness,
                texture_kind: params.texture_kind.as_deref(),
                texture_strength: params.texture_strength,
                texture_scale: params.texture_scale,
                texture_edge_only: params.texture_edge_only,
                wet_edge: params.wet_edge,
                dilution: params.dilution,
                size_jitter: params.size_jitter,
                scatter: params.scatter,
                roundness: params.roundness,
                rotation: params.rotation,
            },
        )?;
        let dabs = generate_and_budget_dabs(&preset, linear_color, &stroke_points, canvas_size)?;

        let bounds = compute_stroke_bounds(&stroke_points, &dabs, params.radius);
        let mut scratch: HashMap<TileCoord, TileBuffer> = HashMap::new();
        let wet = (!params.erase
            && matches!(
                preset.id.as_str(),
                "sai2_watercolor" | "sai_watercolor_blend"
            ))
        .then(|| {
            let mut paint_load = linear_color;
            paint_load[3] = paint_load[3].clamp(0.15, 1.0) * preset.color_amount;
            SmudgeConfig {
                persistence: preset.persistence,
                strength: preset.opacity.clamp(0.15, 1.0),
                hardness: preset.hardness,
                blending: preset.blending,
                pressure_color_load: preset.pressure_color_load,
                pressure_blending: preset.pressure_blending,
                pressure_dilution: preset.pressure_dilution,
                dilution: preset.dilution,
                keep_opacity: preset.keep_opacity,
                pigment_mix: preset.pigment_mix,
                color_mix_space: preset.color_mix_space,
                pigment_luminance_preserve: preset.pigment_luminance_preserve,
                paint_load,
            }
        });
        let mut bucket = SmudgeState::new();
        for dab in &dabs {
            let coords = || touched_canvas_tiles_for_dab(dab, canvas_size);
            for coord in coords() {
                let buf = scratch.entry(coord).or_insert_with(|| {
                    existing_tiles
                        .get(&coord)
                        .and_then(|tid| self.store.pool().get(*tid))
                        .map(|arc_buf| (*arc_buf).clone())
                        .unwrap_or_default()
                });
                if wet.is_none() {
                    rasterize_dab_into_tile(buf, coord, dab, params.erase, lock_alpha);
                }
            }
            // Load all intersecting tiles before pickup, including across tile seams.
            if let Some(config) = &wet {
                if let Some(mixed) =
                    saier_brush::smudge::prepare_mixing_dab(&scratch, &mut bucket, config, dab)
                {
                    for coord in coords() {
                        let buf = scratch.get_mut(&coord).expect("loaded dab tile");
                        rasterize_dab_into_tile(
                            buf,
                            coord,
                            &mixed,
                            false,
                            lock_alpha || config.keep_opacity,
                        );
                    }
                }
            }
        }

        let mut touched_coords: Vec<TileCoord> = scratch.keys().copied().collect();
        touched_coords.sort();
        let mut deltas = Vec::new();
        for coord in touched_coords {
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
            if params.erase {
                "Raster erase stroke"
            } else {
                "Raster draw stroke"
            },
            AuthorKind::Agent {
                agent_id: "mcp".to_owned(),
            },
            KernelCommand::PatchRasterTiles {
                layer_id: params.layer_id,
                deltas,
                source_meta: Some(StrokeMeta {
                    brush_preset_id: preset.id.clone(),
                    point_count,
                    bounds,
                }),
            },
        )?;

        let recorded_in_trajectory = self.record_trajectory_stroke(
            &params.branch,
            params.layer_id.0,
            layer_z,
            layer_meta,
            Some(commit_id.0),
            &preset,
            srgb_color,
            params.radius,
            params.erase,
            &stroke_points,
            brush_overrides,
        );

        if recorded_in_trajectory {
            if let Some(cfg) = &wet {
                self.trajectory_mut_for_branch(&params.branch)
                    .set_last_mix_op(saier_timelapse::RecordedMixOp::from_config(
                        saier_timelapse::RecordedMixKind::Watercolor,
                        cfg,
                        cfg.strength,
                        preset.color_amount,
                    ));
            }
        }

        Ok(RasterDrawStrokesResult {
            commit_id,
            point_count,
            dab_count: dabs.len(),
            touched_tile_count,
            recorded_in_trajectory,
        })
    }

    pub fn pointer_move(
        &mut self,
        params: PointerMoveParams,
    ) -> Result<PointerMoveResult, McpError> {
        validate_stroke_inputs(1.0, params.points.as_deref(), &params.keypoints, 4, false)?;
        let _ = self.store.snapshot(&params.branch)?;
        let points: Vec<StrokePoint> = match params.points {
            Some(pts) if pts.len() >= 2 => pts
                .into_iter()
                .enumerate()
                .map(|(idx, p)| StrokePoint {
                    x: p.x,
                    y: p.y,
                    pressure: 0.0,
                    tilt_x: p.tilt_x,
                    tilt_y: p.tilt_y,
                    time_ms: p.time_ms.unwrap_or((idx as f64) * 28.0),
                })
                .collect(),
            _ => {
                if params.keypoints.len() < 2 {
                    return Err(McpError::Validation(
                        "pointer_move requires at least 2 points or keypoints".to_owned(),
                    ));
                }
                let sampled = sample_catmull_rom(
                    &params.keypoints,
                    4,
                    saier_brush::PressureEnvelope::Constant,
                );
                sampled
                    .into_iter()
                    .enumerate()
                    .map(|(idx, pt)| StrokePoint {
                        x: pt.x,
                        y: pt.y,
                        pressure: 0.0,
                        tilt_x: pt.tilt_x,
                        tilt_y: pt.tilt_y,
                        time_ms: (idx as f64) * 28.0,
                    })
                    .collect()
            }
        };

        if !self.trajectory_enabled || !self.hover_trajectory_enabled {
            return Ok(PointerMoveResult {
                point_count: 0,
                recorded: false,
            });
        }

        let point_count = if params.branch == self.record_branch() {
            self.trajectory.record_hover_path(&points)
        } else {
            self.staged_trajectories
                .entry(params.branch)
                .or_default()
                .record_hover_path(&points)
        };
        Ok(PointerMoveResult {
            point_count,
            recorded: point_count > 0,
        })
    }

    pub fn recording_get_status(
        &self,
        params: RecordingGetStatusParams,
    ) -> Result<RecordingStatusResult, McpError> {
        let (
            timelapse_attached,
            timelapse_enabled,
            timelapse_record_branch,
            timelapse_max_dim,
            timelapse,
        ) = if let Some(tl) = &self.timelapse {
            let stats = if params.flush {
                tl.stats()
            } else {
                tl.stats_nonblocking()
            };
            (
                true,
                tl.is_enabled(),
                Some(tl.config().record_branch.clone()),
                Some(tl.config().target_max_dim),
                stats,
            )
        } else {
            (false, false, None, None, Default::default())
        };

        let staged_proposal_strokes: BTreeMap<String, usize> = self
            .staged_trajectories
            .iter()
            .filter_map(|(branch, rec)| {
                let n = rec.strokes().len();
                (n > 0).then(|| (branch.clone(), n))
            })
            .collect();

        let strokes = if params.include_strokes {
            Some(self.trajectory.strokes().to_vec())
        } else {
            None
        };
        let trajectory_zstd_base64 = if params.include_zstd_base64 {
            Some(BASE64.encode(self.trajectory.encode_zstd()?))
        } else {
            None
        };

        Ok(RecordingStatusResult {
            timelapse_attached,
            timelapse_enabled,
            timelapse_record_branch,
            timelapse_max_dim,
            timelapse,
            trajectory_enabled: self.trajectory_enabled,
            hover_trajectory_enabled: self.hover_trajectory_enabled,
            trajectory: self.trajectory.stats(),
            staged_proposal_strokes,
            strokes,
            trajectory_zstd_base64,
        })
    }

    pub fn recording_configure(
        &mut self,
        params: RecordingConfigureParams,
    ) -> Result<RecordingStatusResult, McpError> {
        if params.clear_timelapse {
            if let Some(tl) = &self.timelapse {
                tl.clear();
            }
        }
        if params.clear_trajectory {
            self.trajectory.clear();
            self.staged_trajectories.clear();
            self.undone_trajectories.clear();
        }
        if let Some(enabled) = params.timelapse_enabled {
            if enabled {
                if let Some(tl) = &self.timelapse {
                    tl.set_enabled(true);
                } else {
                    self.attach_timelapse(TimelapseConfig {
                        target_max_dim: params.timelapse_max_dim.unwrap_or(512).max(64),
                        record_branch: "main".to_owned(),
                        queue_capacity: 64,
                    });
                }
            } else if let Some(tl) = &self.timelapse {
                tl.set_enabled(false);
            }
        }
        if let Some(enabled) = params.trajectory_enabled {
            self.trajectory_enabled = enabled;
        }
        if let Some(enabled) = params.hover_trajectory_enabled {
            self.hover_trajectory_enabled = enabled;
        }

        self.recording_get_status(RecordingGetStatusParams {
            flush: true,
            include_strokes: false,
            include_zstd_base64: false,
        })
    }

    pub fn recording_export(
        &self,
        params: RecordingExportParams,
    ) -> Result<RecordingExportResult, McpError> {
        match params.kind {
            RecordingExportKind::TrajectoryJson => {
                let traj = self.trajectory_for_branch(&params.branch)?;
                let (cw, ch) = self
                    .store
                    .snapshot(&params.branch)
                    .map(|s| s.canvas_size)
                    .unwrap_or((1024, 1024));
                let paper = params.paper_rgba.unwrap_or([251, 250, 247, 255]);
                let doc = traj.export_document(cw, ch, paper, "saier-mcp");
                let stroke_count = doc
                    .summary
                    .map_or_else(|| traj.stats().stroke_count, |s| s.stroke_count);
                let bytes = serde_json::to_vec_pretty(&doc)?;
                let bytes_written = bytes.len();
                if let Some(ref path) = params.output_path {
                    ensure_parent_dir(Path::new(path))?;
                    std::fs::write(path, &bytes)?;
                    Ok(RecordingExportResult {
                        kind: params.kind,
                        output_path: Some(path.clone()),
                        backend: None,
                        frame_count: None,
                        stroke_count: Some(stroke_count),
                        width: Some(doc.canvas.width),
                        height: Some(doc.canvas.height),
                        duration_secs: None,
                        bytes_written,
                        data_base64: None,
                        strokes: None,
                        trajectory: None,
                        png_base64: None,
                    })
                } else {
                    Ok(RecordingExportResult {
                        kind: params.kind,
                        output_path: None,
                        backend: None,
                        frame_count: None,
                        stroke_count: Some(stroke_count),
                        width: Some(doc.canvas.width),
                        height: Some(doc.canvas.height),
                        duration_secs: None,
                        bytes_written,
                        data_base64: None,
                        strokes: None,
                        trajectory: Some(doc),
                        png_base64: None,
                    })
                }
            }
            RecordingExportKind::TrajectoryZstd => {
                let traj = self.trajectory_for_branch(&params.branch)?;
                let blob = traj.encode_zstd()?;
                let bytes_written = blob.len();
                let stroke_count = traj.strokes().len();
                if let Some(ref path) = params.output_path {
                    ensure_parent_dir(Path::new(path))?;
                    std::fs::write(path, &blob)?;
                    Ok(RecordingExportResult {
                        kind: params.kind,
                        output_path: Some(path.clone()),
                        backend: None,
                        frame_count: None,
                        stroke_count: Some(stroke_count),
                        width: None,
                        height: None,
                        duration_secs: None,
                        bytes_written,
                        data_base64: None,
                        strokes: None,
                        trajectory: None,
                        png_base64: None,
                    })
                } else {
                    Ok(RecordingExportResult {
                        kind: params.kind,
                        output_path: None,
                        backend: None,
                        frame_count: None,
                        stroke_count: Some(stroke_count),
                        width: None,
                        height: None,
                        duration_secs: None,
                        bytes_written,
                        data_base64: Some(BASE64.encode(blob)),
                        strokes: None,
                        trajectory: None,
                        png_base64: None,
                    })
                }
            }
            RecordingExportKind::TrajectoryReplayFrame => {
                let traj = self.trajectory_for_branch(&params.branch)?;
                if traj.is_empty() {
                    return Err(McpError::Validation(format!(
                        "no trajectory strokes recorded on branch '{}'",
                        params.branch
                    )));
                }
                let snap = self.store.snapshot(&params.branch)?;
                let (cw, ch) = snap.canvas_size;
                let progress = params.progress.unwrap_or(1.0).clamp(0.0, 1.0);
                let paper = params.paper_rgba.unwrap_or([255, 255, 255, 255]);
                let opts = TrajectoryReplayOptions {
                    paper_rgba: paper,
                    show_cursor: params.show_cursor,
                    include_hover: params.include_hover,
                    animate_fills: params.animate_fills,
                };
                let full_rgba = traj.render_replay_rgba_with_options(cw, ch, progress, opts);
                let (rgba, out_w, out_h) = match params.max_dim {
                    Some(max_d) => downscale_rgba(&full_rgba, cw, ch, max_d),
                    None => (full_rgba, cw, ch),
                };
                let png_bytes = encode_rgba_to_png(&rgba, out_w, out_h)?;
                let bytes_written = png_bytes.len();
                if let Some(ref path) = params.output_path {
                    ensure_parent_dir(Path::new(path))?;
                    std::fs::write(path, &png_bytes)?;
                }
                let png_base64 = params.include_png_base64.then(|| BASE64.encode(&png_bytes));
                Ok(RecordingExportResult {
                    kind: params.kind,
                    output_path: params.output_path,
                    backend: None,
                    frame_count: Some(1),
                    stroke_count: Some(traj.stats().stroke_count),
                    width: Some(out_w),
                    height: Some(out_h),
                    duration_secs: None,
                    bytes_written,
                    data_base64: None,
                    strokes: None,
                    trajectory: None,
                    png_base64,
                })
            }
            RecordingExportKind::TrajectoryVideo => {
                let path =
                    require_non_empty_path(params.output_path.as_deref(), "trajectory_video")?;
                let traj = self.trajectory_for_branch(&params.branch)?;
                if traj.is_empty() {
                    return Err(McpError::Validation(format!(
                        "no trajectory strokes recorded on branch '{}'",
                        params.branch
                    )));
                }
                let snap = self.store.snapshot(&params.branch)?;
                let (cw, ch) = snap.canvas_size;
                let opts = TrajectoryReplayOptions {
                    paper_rgba: params.paper_rgba.unwrap_or([255, 255, 255, 255]),
                    show_cursor: params.show_cursor,
                    include_hover: params.include_hover,
                    animate_fills: params.animate_fills,
                };
                let end_hold_ms = match params.end_hold_secs {
                    Some(secs) => {
                        check_finite_override("end_hold_secs", secs)?;
                        (secs.clamp(0.0, 10.0) * 1000.0).round() as u32
                    }
                    None => 500,
                };
                let report = traj.export_trajectory_mp4_with_hold_ms(
                    Path::new(path),
                    cw,
                    ch,
                    params.max_dim.unwrap_or(1024),
                    params.target_seconds.unwrap_or(10),
                    params.fps.unwrap_or(30),
                    opts,
                    end_hold_ms,
                )?;
                Ok(RecordingExportResult {
                    kind: params.kind,
                    output_path: Some(report.output_path.to_string_lossy().into_owned()),
                    backend: Some(report.backend),
                    frame_count: Some(report.frame_count),
                    stroke_count: Some(traj.stats().stroke_count),
                    width: None,
                    height: None,
                    duration_secs: Some(report.duration_secs),
                    bytes_written: report.file_bytes as usize,
                    data_base64: None,
                    strokes: None,
                    trajectory: None,
                    png_base64: None,
                })
            }
            RecordingExportKind::TimelapsePngSequence => {
                let path = require_non_empty_path(
                    params.output_path.as_deref(),
                    "timelapse_png_sequence",
                )?;
                let tl = self.timelapse.as_ref().ok_or_else(|| {
                    McpError::Validation("timelapse recorder is not attached".to_owned())
                })?;
                let out_dir = Path::new(path);
                let frame_count = tl.export_png_sequence(out_dir)?;
                Ok(RecordingExportResult {
                    kind: params.kind,
                    output_path: Some(out_dir.to_string_lossy().into_owned()),
                    backend: None,
                    frame_count: Some(frame_count),
                    stroke_count: None,
                    width: None,
                    height: None,
                    duration_secs: None,
                    bytes_written: 0,
                    data_base64: None,
                    strokes: None,
                    trajectory: None,
                    png_base64: None,
                })
            }
            RecordingExportKind::TimelapseVideo => {
                let path =
                    require_non_empty_path(params.output_path.as_deref(), "timelapse_video")?;
                let tl = self.timelapse.as_ref().ok_or_else(|| {
                    McpError::Validation("timelapse recorder is not attached".to_owned())
                })?;
                let out_path = Path::new(path);
                ensure_parent_dir(out_path)?;
                let report =
                    tl.export_mp4_smart(out_path, params.target_seconds, params.fps.unwrap_or(30))?;
                Ok(RecordingExportResult {
                    kind: params.kind,
                    output_path: Some(report.output_path.to_string_lossy().into_owned()),
                    backend: Some(report.backend),
                    frame_count: Some(report.frame_count),
                    stroke_count: None,
                    width: None,
                    height: None,
                    duration_secs: Some(report.duration_secs),
                    bytes_written: report.file_bytes as usize,
                    data_base64: None,
                    strokes: None,
                    trajectory: None,
                    png_base64: None,
                })
            }
        }
    }

    pub fn recording_import(
        &mut self,
        params: RecordingImportParams,
    ) -> Result<RecordingImportResult, McpError> {
        let doc = match (params.path.as_deref(), params.trajectory) {
            (Some(path), None) => {
                let text = std::fs::read_to_string(path)?;
                TrajectoryDocument::parse_json(&text)?
            }
            (None, Some(doc)) => {
                doc.validate()?;
                doc
            }
            (Some(_), Some(_)) => {
                return Err(McpError::Validation(
                    "pass either 'path' or 'trajectory', not both".to_owned(),
                ));
            }
            (None, None) => {
                return Err(McpError::Validation(
                    "either 'path' or 'trajectory' is required".to_owned(),
                ));
            }
        };

        let mut strokes = doc.to_recorded_strokes()?;
        let imported_operations = doc.operations.len();
        let imported_strokes = strokes.iter().filter(|s| !s.hover).count();

        let (canvas_width, canvas_height, created_layer_ids, commit_id) = match params.mode {
            RecordingImportMode::ReplayOnly => {
                let is_main = params.branch == self.record_branch();
                let traj = self.trajectory_mut_for_branch(&params.branch);
                if params.append {
                    traj.append_strokes(strokes);
                } else {
                    traj.replace_strokes(strokes);
                }
                if is_main {
                    self.dirty_since_last_project_io = true;
                }
                (doc.canvas.width, doc.canvas.height, Vec::new(), None)
            }
            RecordingImportMode::RedrawToCanvas => {
                let snap = self.store.snapshot(&params.branch)?;
                let root_id = snap.root_id;
                let (target_w, target_h) = if params.resize_canvas {
                    (doc.canvas.width.max(1), doc.canvas.height.max(1))
                } else {
                    snap.canvas_size
                };
                let mut temp_rec = TrajectoryRecorder::new();
                temp_rec.replace_strokes(strokes.clone());
                let rendered = temp_rec.render_final_layers(target_w, target_h);

                let layer_names: HashMap<u64, String> =
                    doc.layers
                        .iter()
                        .filter_map(|l| {
                            let id = l.id.parse::<u64>().ok().or_else(|| {
                                l.id.strip_prefix("layer-").and_then(|r| r.parse().ok())
                            })?;
                            Some((id, l.name.clone()?))
                        })
                        .collect();

                let mut cmds = Vec::new();
                if params.resize_canvas && (target_w, target_h) != snap.canvas_size {
                    cmds.push(KernelCommand::SetCanvasSize {
                        width: target_w,
                        height: target_h,
                    });
                }
                let mut id_map: HashMap<u64, u64> = HashMap::new();
                let mut created_ids: Vec<u64> = Vec::with_capacity(rendered.layers.len());
                for (idx, layer) in rendered.layers.into_iter().enumerate() {
                    let new_id = self.store.alloc_node_id();
                    id_map.insert(layer.layer_id, new_id.0);
                    created_ids.push(new_id.0);
                    let name = layer_names
                        .get(&layer.layer_id)
                        .cloned()
                        .unwrap_or_else(|| format!("Trajectory Layer {}", idx + 1));
                    cmds.push(KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: new_id,
                        parent: root_id,
                        index: None,
                        name,
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }));
                    cmds.push(KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                        node_id: new_id,
                        patch: NodePropsPatch {
                            visible: Some(layer.visible),
                            opacity: Some(layer.opacity),
                            blend_mode: Some(layer.blend_mode),
                            clipping_mask: Some(layer.clipping_mask),
                            lock_alpha: Some(layer.lock_alpha),
                            ..Default::default()
                        },
                    }));
                    let sparse = rgba8_to_sparse_tiles(&layer.rgba, target_w, target_h);
                    if !sparse.is_empty() {
                        let deltas: Vec<TileDelta> = sparse
                            .into_iter()
                            .map(|(coord, buf)| TileDelta {
                                coord,
                                before: None,
                                after: self.store.pool_mut().insert(buf),
                            })
                            .collect();
                        cmds.push(KernelCommand::PatchRasterTiles {
                            layer_id: new_id,
                            deltas,
                            source_meta: None,
                        });
                    }
                    if !layer.media_tiles.is_empty() {
                        let m_deltas: Vec<TileDelta> = layer
                            .media_tiles
                            .into_iter()
                            .map(|(coord, buf)| TileDelta {
                                coord,
                                before: None,
                                after: self.store.pool_mut().insert(buf),
                            })
                            .collect();
                        cmds.push(KernelCommand::PatchLayerMediaTiles {
                            layer_id: new_id,
                            deltas: m_deltas,
                        });
                    }
                }
                if rendered.impasto_lighting != saier_scene::ImpastoLighting::default() {
                    cmds.push(KernelCommand::SetImpastoLighting {
                        lighting: rendered.impasto_lighting,
                    });
                }

                if cmds.is_empty() {
                    let is_main = params.branch == self.record_branch();
                    let traj = self.trajectory_mut_for_branch(&params.branch);
                    if params.append {
                        traj.append_strokes(strokes);
                    } else {
                        traj.replace_strokes(strokes);
                    }
                    if is_main {
                        self.dirty_since_last_project_io = true;
                    }
                    (target_w, target_h, Vec::new(), None)
                } else {
                    let author = AuthorKind::Agent {
                        agent_id: "saier-mcp".to_owned(),
                    };
                    let cid = self.store.commit(
                        &params.branch,
                        format!("Import trajectory ({imported_strokes} strokes)"),
                        author.clone(),
                        KernelCommand::Transaction {
                            label: format!("Import trajectory ({imported_strokes} strokes)"),
                            author,
                            commands: cmds,
                        },
                    )?;
                    remap_recorded_stroke_layers(&mut strokes, &id_map);
                    for s in &mut strokes {
                        s.commit_id = Some(cid.0);
                    }
                    let traj = self.trajectory_mut_for_branch(&params.branch);
                    if params.append {
                        traj.append_strokes(strokes);
                    } else {
                        traj.replace_strokes(strokes);
                    }
                    self.dirty_since_last_project_io = true;
                    (target_w, target_h, created_ids, Some(cid.0))
                }
            }
        };

        let trajectory = self.trajectory_for_branch(&params.branch)?.stats();
        Ok(RecordingImportResult {
            schema: SAIER_TRAJECTORY_SCHEMA.to_owned(),
            mode: params.mode,
            imported_operations,
            imported_strokes,
            canvas_width,
            canvas_height,
            created_layer_ids,
            commit_id,
            trajectory,
        })
    }

    fn write_project_snapshot(&self, staging_path: &Path) -> Result<SavedProjectOutcome, McpError> {
        let mut db = SaierProjectDb::open(staging_path)?;
        let save_stats = db.save_store(&self.store)?;

        let timelapse_frames = if let Some(tl) = &self.timelapse {
            let frames = tl.flush_and_collect();
            let stored: Vec<StoredTimelapseFrame> = frames
                .iter()
                .map(|f| StoredTimelapseFrame {
                    seq: f.seq as i64,
                    commit_id: f.commit_id,
                    author: f.author_label.clone(),
                    width: f.width,
                    height: f.height,
                    png_bytes: f.png_bytes.clone(),
                })
                .collect();
            db.replace_timelapse_frames(&stored)?;
            stored.len()
        } else {
            0
        };

        let traj_blob = self.trajectory.encode_zstd()?;
        db.save_trajectory_blob(&traj_blob)?;
        let trajectory_strokes = self.trajectory.stats().stroke_count;

        let mut staged_entries = Vec::with_capacity(self.staged_trajectories.len());
        for (branch, rec) in &self.staged_trajectories {
            let blob = rec.encode_zstd()?;
            staged_entries.push((branch.clone(), blob));
        }
        db.replace_staged_trajectories(&staged_entries)?;

        let snap = self.store.snapshot("main")?;
        let canvas_size = snap.canvas_size;
        let (cw, ch) = canvas_size;
        if cw > 0 && ch > 0 {
            let full =
                composite_roi_with_grid(&snap, self.store.pool(), RectU32::new(0, 0, cw, ch), None);
            let (scaled, pw, ph) = downscale_rgba(&full, cw, ch, 512);
            if pw > 0 && ph > 0 {
                if let Ok(png_bytes) = saier_storage::encode_rgba8_to_compact_png(&scaled, pw, ph) {
                    let _ = db.save_preview_png(pw, ph, &png_bytes);
                }
            }
        }

        db.checkpoint_and_close()?;
        Ok(SavedProjectOutcome {
            save_stats,
            timelapse_frames,
            trajectory_strokes,
            canvas_size,
        })
    }

    /// Exports a standalone SQLite snapshot without changing the open project or autosave state.
    pub fn export_project_snapshot(&self) -> Result<Vec<u8>, McpError> {
        let staging_dir = StagedProjectDir::create()?;
        let path = staging_dir.db_path();
        self.write_project_snapshot(&path)?;
        Ok(std::fs::read(path)?)
    }

    fn save_project_inner(
        &mut self,
        canonical_project_path: &Path,
        expected_fingerprint: Option<Option<(u64, u64)>>,
    ) -> Result<SavedProjectOutcome, McpError> {
        ensure_parent_dir(canonical_project_path)?;
        let staging_dir = StagedProjectDir::create()?;
        let staging_path = staging_dir.db_path();

        let outcome = self.write_project_snapshot(&staging_path)?;
        let fingerprint = SaierProjectDb::replace_project_file_atomically_checked(
            &staging_path,
            canonical_project_path,
            expected_fingerprint,
        )?;
        self.record_project_state(canonical_project_path, Some(fingerprint));
        Ok(outcome)
    }

    fn record_project_state(&mut self, path: &Path, fingerprint: Option<(u64, u64)>) {
        self.dirty_since_last_project_io = false;
        self.loaded_project_state = Some((path.to_path_buf(), fingerprint));
        self.known_project_fingerprints
            .insert(path.to_path_buf(), fingerprint);
        if let Some(binding) = &mut self.autosave_binding {
            if binding.canonical_path == path {
                binding.expected_fingerprint = fingerprint;
                binding.dirty = false;
                binding.detached = false;
            }
        }
    }

    /// Binds `--autosave` exit persistence to the initial `--project` path so mid-session
    /// `project_io` calls on unrelated paths cannot bypass destination or fingerprint checks.
    pub fn bind_autosave_target(
        &mut self,
        path: &Path,
        loaded_existing: bool,
    ) -> Result<(), McpError> {
        let canonical_path = resolve_canonical_project_path(path)?;
        let expected_fingerprint = if loaded_existing {
            match self.loaded_project_state {
                Some((ref loaded_path, fp)) if *loaded_path == canonical_path => fp,
                _ => {
                    return Err(McpError::Validation(format!(
                        "cannot bind autosave for existing project '{}' before synchronized load",
                        canonical_path.display()
                    )));
                }
            }
        } else {
            None
        };
        self.known_project_fingerprints
            .insert(canonical_path.clone(), expected_fingerprint);
        self.autosave_binding = Some(AutosaveBinding {
            canonical_path,
            expected_fingerprint,
            dirty: false,
            detached: false,
        });
        Ok(())
    }

    /// Publishes an MCP `--autosave` exit snapshot only if the session modified the document
    /// (or created a brand-new project path) and the destination has not changed externally since load.
    pub fn autosave_project_if_changed(
        &mut self,
        path: &Path,
        loaded_existing: bool,
    ) -> Result<bool, McpError> {
        let canonical_project_path = resolve_canonical_project_path(path)?;
        let (is_dirty, expected_fingerprint) = if let Some(ref binding) = self.autosave_binding {
            if binding.canonical_path == canonical_project_path {
                if binding.detached {
                    return Ok(false);
                }
                (binding.dirty, binding.expected_fingerprint)
            } else {
                return Err(McpError::Validation(format!(
                    "autosave destination '{}' does not match bound project '{}'",
                    canonical_project_path.display(),
                    binding.canonical_path.display()
                )));
            }
        } else if loaded_existing {
            match self.loaded_project_state {
                Some((ref loaded_path, fp)) if *loaded_path == canonical_project_path => {
                    (self.dirty_since_last_project_io, fp)
                }
                _ => {
                    return Err(McpError::Validation(format!(
                        "refusing autosave to '{}' without synchronized baseline fingerprint",
                        canonical_project_path.display()
                    )));
                }
            }
        } else {
            (true, None)
        };

        if loaded_existing && !is_dirty {
            return Ok(false);
        }
        let _ = self.save_project_inner(&canonical_project_path, Some(expected_fingerprint))?;
        Ok(true)
    }

    pub fn project_io(&mut self, params: ProjectIoParams) -> Result<ProjectIoResult, McpError> {
        let trimmed = params.path.trim();
        if trimmed.is_empty() {
            return Err(McpError::Validation(
                "project_io requires a non-empty path".to_owned(),
            ));
        }
        let project_path = Path::new(trimmed);

        match params.action {
            ProjectIoAction::Save => {
                let canonical_project_path = resolve_canonical_project_path(project_path)?;
                let expected_fingerprint = match &self.loaded_project_state {
                    Some((loaded_path, fp)) if *loaded_path == canonical_project_path => Some(*fp),
                    _ => match &self.autosave_binding {
                        Some(binding) if binding.canonical_path == canonical_project_path => {
                            Some(binding.expected_fingerprint)
                        }
                        _ => self
                            .known_project_fingerprints
                            .get(&canonical_project_path)
                            .copied(),
                    },
                };
                let SavedProjectOutcome {
                    save_stats,
                    timelapse_frames,
                    trajectory_strokes,
                    canvas_size,
                } = self.save_project_inner(&canonical_project_path, expected_fingerprint)?;
                Ok(ProjectIoResult {
                    action: ProjectIoAction::Save,
                    path: trimmed.to_owned(),
                    canvas_size,
                    total_commits: save_stats.total_commits,
                    written_tiles: save_stats.written_tiles,
                    timelapse_frames,
                    trajectory_strokes,
                })
            }
            ProjectIoAction::Load => self.load_project_inner(project_path, ProjectSource::File),
        }
    }

    /// Replaces the current session from a standalone .saier upload. A bound autosave
    /// destination must accept the validated snapshot before any live state changes.
    pub fn import_project_snapshot(&mut self, bytes: &[u8]) -> Result<(), McpError> {
        let staging_dir = StagedProjectDir::create()?;
        let path = staging_dir.db_path();
        std::fs::write(&path, bytes)?;
        self.load_project_inner(&path, ProjectSource::Upload)?;
        Ok(())
    }

    fn load_project_inner(
        &mut self,
        project_path: &Path,
        source: ProjectSource,
    ) -> Result<ProjectIoResult, McpError> {
        if !project_path.is_file() {
            return Err(McpError::Validation(format!(
                "project file does not exist: {}",
                project_path.display()
            )));
        }
        let canonical_project_path = resolve_canonical_project_path(project_path)?;
        let _read_lock = ProjectWriteLock::try_acquire_lock_only(&canonical_project_path)?;
        let db = SaierProjectDb::open_readonly(&canonical_project_path)?;
        let mut store = db.load_store()?;
        let canvas_size = store.snapshot("main")?.canvas_size;

        let stored_frames = db.load_timelapse_frames()?;
        let frames: Vec<TimelapseFrame> = stored_frames
            .into_iter()
            .map(|f| TimelapseFrame {
                seq: f.seq.max(0) as u64,
                commit_id: f.commit_id,
                author_label: f.author,
                width: f.width,
                height: f.height,
                png_bytes: f.png_bytes,
            })
            .collect();

        let decoded_main_strokes = if let Some(blob) = db.load_trajectory_blob()? {
            Some(TrajectoryRecorder::decode_zstd(&blob)?)
        } else {
            None
        };

        let mut decoded_staged: HashMap<String, TrajectoryRecorder> = HashMap::new();
        for (branch, blob) in db.load_staged_trajectories()? {
            let strokes = TrajectoryRecorder::decode_zstd(&blob)?;
            let mut rec = TrajectoryRecorder::new();
            rec.replace_strokes(strokes);
            decoded_staged.insert(branch, rec);
        }
        let loaded_fp = db.source_fingerprint();
        drop(db);
        drop(_read_lock);

        match source {
            ProjectSource::File => {
                self.record_project_state(&canonical_project_path, loaded_fp);
                if let Some(binding) = &mut self.autosave_binding {
                    binding.detached = binding.canonical_path != canonical_project_path;
                }
            }
            ProjectSource::Upload => {
                // The staging path is temporary. Never use it as a project identity.
                if let Some(binding) = &self.autosave_binding {
                    let destination = binding.canonical_path.clone();
                    ensure_parent_dir(&destination)?;
                    let fingerprint = SaierProjectDb::replace_project_file_atomically_checked(
                        &canonical_project_path,
                        &destination,
                        Some(binding.expected_fingerprint),
                    )?;
                    self.record_project_state(&destination, Some(fingerprint));
                } else {
                    self.loaded_project_state = None;
                    self.dirty_since_last_project_io = false;
                }
            }
        }

        // All reads & decodes succeeded: commit atomically to live router state.
        let timelapse_frames = frames.len();
        if let Some(tl) = &self.timelapse {
            store.add_observer(tl.clone());
            tl.replace_frames(frames);
        } else if !frames.is_empty() {
            let tl = Arc::new(TimelapseRecorder::start(TimelapseConfig::default()));
            tl.set_enabled(false);
            store.add_observer(tl.clone());
            tl.replace_frames(frames);
            self.timelapse = Some(tl);
        }

        if let Some(strokes) = decoded_main_strokes {
            self.trajectory.replace_strokes(strokes);
        } else {
            self.trajectory.clear();
        }

        self.store = store;
        self.proposal_titles.clear();
        self.staged_trajectories = decoded_staged;
        self.undone_trajectories.clear();
        refresh_recorder_layer_meta(&self.store, "main", &mut self.trajectory);
        for (branch, rec) in &mut self.staged_trajectories {
            refresh_recorder_layer_meta(&self.store, branch, rec);
        }

        let total_commits = self.store.all_commits().count();
        Ok(ProjectIoResult {
            action: ProjectIoAction::Load,
            path: project_path.to_string_lossy().into_owned(),
            canvas_size,
            total_commits,
            written_tiles: 0,
            timelapse_frames,
            trajectory_strokes: self.trajectory.stats().stroke_count,
        })
    }

    pub fn history_undo(
        &mut self,
        params: HistoryStepParams,
    ) -> Result<HistoryStepResult, McpError> {
        let target_steps = params.steps.max(1);
        let mut applied_steps = 0usize;
        let mut current_commit = self.store.head_commit_id(&params.branch)?;
        let is_record_branch = params.branch == self.record_branch();

        for _ in 0..target_steps {
            let undone_id = current_commit;
            match self.store.undo(&params.branch) {
                Ok(new_head) => {
                    current_commit = new_head;
                    applied_steps += 1;
                    let removed = if is_record_branch {
                        self.trajectory.remove_by_commit_id(undone_id.0)
                    } else if let Some(staged) = self.staged_trajectories.get_mut(&params.branch) {
                        staged.remove_by_commit_id(undone_id.0)
                    } else {
                        Vec::new()
                    };
                    self.undone_trajectories
                        .entry(params.branch.clone())
                        .or_default()
                        .push((undone_id.0, removed));
                }
                Err(CommandError::NothingToUndo(_)) if applied_steps > 0 => break,
                Err(e) => return Err(e.into()),
            }
        }

        if applied_steps > 0 {
            self.sync_branch_all_layer_meta(&params.branch);
        }
        let can_redo = self.store.can_redo(&params.branch);
        Ok(HistoryStepResult {
            branch: params.branch,
            commit_id: current_commit,
            applied_steps,
            can_redo,
        })
    }

    pub fn history_redo(
        &mut self,
        params: HistoryStepParams,
    ) -> Result<HistoryStepResult, McpError> {
        let target_steps = params.steps.max(1);
        let mut applied_steps = 0usize;
        let mut current_commit = self.store.head_commit_id(&params.branch)?;
        let is_record_branch = params.branch == self.record_branch();

        for _ in 0..target_steps {
            match self.store.redo(&params.branch) {
                Ok(new_head) => {
                    current_commit = new_head;
                    applied_steps += 1;
                    if let Some(stack) = self.undone_trajectories.get_mut(&params.branch) {
                        if let Some((saved_cid, strokes)) = stack.pop() {
                            if saved_cid == new_head.0
                                && !strokes.is_empty()
                                && self.trajectory_enabled
                            {
                                if is_record_branch {
                                    self.trajectory.append_strokes(strokes);
                                } else {
                                    self.staged_trajectories
                                        .entry(params.branch.clone())
                                        .or_default()
                                        .append_strokes(strokes);
                                }
                            }
                        }
                    }
                }
                Err(CommandError::NothingToRedo(_)) if applied_steps > 0 => break,
                Err(e) => return Err(e.into()),
            }
        }

        if applied_steps > 0 {
            self.sync_branch_all_layer_meta(&params.branch);
        }
        let can_redo = self.store.can_redo(&params.branch);
        Ok(HistoryStepResult {
            branch: params.branch,
            commit_id: current_commit,
            applied_steps,
            can_redo,
        })
    }

    pub fn batch_execute(
        &mut self,
        params: BatchExecuteParams,
    ) -> Result<BatchExecuteResult, McpError> {
        if params.operations.is_empty() {
            return Err(McpError::Validation(
                "batch_execute requires at least one operation".to_owned(),
            ));
        }
        const ALLOWED_BATCH_TOOLS: &[&str] = &[
            "layer_mutate",
            "raster_draw_strokes",
            "raster_fill_shape",
            "raster_apply_patch",
            "vector_draw_strokes",
            "vector_erase_intersection",
            "smart_flood_fill",
            "pointer_move",
            "scene_get_outline",
            "scene_query_point",
            "canvas_capture_view",
        ];
        for (idx, op) in params.operations.iter().enumerate() {
            if !ALLOWED_BATCH_TOOLS.contains(&op.tool.as_str()) {
                return Err(McpError::Validation(format!(
                    "batch_execute op #{idx} uses unsupported or non-atomic tool '{}'",
                    op.tool
                )));
            }
            match &op.arguments {
                serde_json::Value::Null => {}
                serde_json::Value::Object(obj) => {
                    if let Some(branch_val) = obj.get("branch") {
                        if branch_val.as_str() != Some(params.branch.as_str()) {
                            return Err(McpError::Validation(format!(
                                "batch_execute op #{idx} branch must match batch branch '{}'",
                                params.branch
                            )));
                        }
                    }
                }
                _ => {
                    return Err(McpError::Validation(format!(
                        "batch_execute op #{idx} arguments must be an object"
                    )));
                }
            }
        }

        let base_commit = self.store.head_commit_id(&params.branch)?;
        let store_before = self.store.clone();
        let saved_undone_traj = self.undone_trajectories.get(&params.branch).cloned();
        let is_record_branch = params.branch == self.record_branch();
        let saved_main_traj = if is_record_branch {
            Some(self.trajectory.clone())
        } else {
            None
        };
        let saved_staged_traj = if !is_record_branch {
            self.staged_trajectories.get(&params.branch).cloned()
        } else {
            None
        };
        let traj_len_before = self.trajectory_len_for_branch(&params.branch);
        let saved_dirty = self.dirty_since_last_project_io;
        let saved_binding_dirty = self.autosave_binding.as_ref().map(|b| b.dirty);
        let operation_count = params.operations.len();
        let mut results = Vec::with_capacity(operation_count);

        self.store.set_observers_paused(true);
        for (idx, op) in params.operations.into_iter().enumerate() {
            let mut args = match op.arguments {
                serde_json::Value::Null => serde_json::json!({}),
                other => other,
            };
            if let Some(obj) = args.as_object_mut() {
                if !obj.contains_key("branch") {
                    obj.insert(
                        "branch".to_owned(),
                        serde_json::Value::String(params.branch.clone()),
                    );
                }
            }
            match self.dispatch(&op.tool, args) {
                Ok(res) => results.push(res),
                Err(err) => {
                    self.store = store_before;
                    self.store.set_observers_paused(false);
                    if let Some(prev_traj) = saved_main_traj {
                        self.trajectory = prev_traj;
                    } else if let Some(prev_staged) = saved_staged_traj {
                        self.staged_trajectories
                            .insert(params.branch.clone(), prev_staged);
                    } else {
                        self.staged_trajectories.remove(&params.branch);
                    }
                    if let Some(undone) = saved_undone_traj {
                        self.undone_trajectories
                            .insert(params.branch.clone(), undone);
                    } else {
                        self.undone_trajectories.remove(&params.branch);
                    }
                    self.dirty_since_last_project_io = saved_dirty;
                    if let (Some(binding), Some(prev_dirty)) =
                        (&mut self.autosave_binding, saved_binding_dirty)
                    {
                        binding.dirty = prev_dirty;
                    }
                    return Err(McpError::Validation(format!(
                        "batch_execute op #{idx} ({}) failed: {err}",
                        op.tool
                    )));
                }
            }
        }
        self.store.set_observers_paused(false);

        let label = params
            .label
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("Batch ({operation_count} ops)"));
        let squashed = self.store.squash_branch_commits_since(
            &params.branch,
            base_commit,
            label,
            AuthorKind::Agent {
                agent_id: "mcp".to_owned(),
            },
        )?;

        let commit_id = if let Some((squashed_id, _)) = squashed {
            self.retag_trajectory_since(&params.branch, traj_len_before, squashed_id.0);
            self.undone_trajectories.remove(&params.branch);
            for res in &mut results {
                if let Some(obj) = res.as_object_mut() {
                    if obj.contains_key("commit_id") {
                        obj.insert("commit_id".to_owned(), serde_json::json!(squashed_id));
                    }
                }
            }
            Some(squashed_id)
        } else {
            None
        };

        Ok(BatchExecuteResult {
            branch: params.branch,
            commit_id,
            operation_count,
            results,
        })
    }

    /// Primary stroke-trajectory branch stored in `self.trajectory` and the `.saier`
    /// `trajectory` blob. Always `"main"` so proposal branches cannot collide with
    /// `self.trajectory` even when an attached `TimelapseRecorder` watches another branch.
    const fn record_branch(&self) -> &'static str {
        "main"
    }

    fn trajectory_mut_for_branch(&mut self, branch: &str) -> &mut TrajectoryRecorder {
        if branch == self.record_branch() {
            &mut self.trajectory
        } else {
            self.staged_trajectories
                .entry(branch.to_owned())
                .or_default()
        }
    }

    fn trajectory_len_for_branch(&self, branch: &str) -> usize {
        if branch == self.record_branch() {
            self.trajectory.len()
        } else {
            self.staged_trajectories
                .get(branch)
                .map_or(0, TrajectoryRecorder::len)
        }
    }

    fn retag_trajectory_since(&mut self, branch: &str, start_idx: usize, new_commit_id: u64) {
        if branch == self.record_branch() {
            self.trajectory.retag_since(start_idx, new_commit_id);
        } else if let Some(rec) = self.staged_trajectories.get_mut(branch) {
            rec.retag_since(start_idx, new_commit_id);
        }
    }

    fn sync_branch_all_layer_meta(&mut self, branch: &str) {
        if !self.trajectory_enabled {
            return;
        }
        if branch == self.record_branch() {
            refresh_recorder_layer_meta(&self.store, branch, &mut self.trajectory);
        } else if let Some(rec) = self.staged_trajectories.get_mut(branch) {
            refresh_recorder_layer_meta(&self.store, branch, rec);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn record_trajectory_stroke(
        &mut self,
        branch: &str,
        layer_id: u64,
        layer_z: Option<i32>,
        layer_meta: Option<RecordedLayerMeta>,
        commit_id: Option<u64>,
        preset: &BrushPreset,
        color_srgb: [f32; 4],
        radius: f32,
        erase: bool,
        points: &[StrokePoint],
        brush_overrides: Option<RecordedBrushOverrides>,
    ) -> bool {
        if !self.trajectory_enabled || points.is_empty() {
            return false;
        }
        self.undone_trajectories.remove(branch);
        let hover_enabled = self.hover_trajectory_enabled;
        let rec = self.trajectory_mut_for_branch(branch);
        let len_before = rec.len();
        if hover_enabled {
            if let Some(prev) = rec.last_point() {
                let already_hover = rec.strokes().last().is_some_and(|s| s.hover);
                if !already_hover {
                    rec.record_travel_bridge(prev, [points[0].x, points[0].y]);
                }
            }
        }
        rec.record_stroke_with_meta(
            layer_id,
            layer_z,
            commit_id,
            &preset.id,
            color_srgb,
            radius,
            preset.opacity,
            preset.hardness,
            erase,
            points,
        );
        if let Some(meta) = layer_meta {
            rec.set_last_layer_meta(meta);
        }
        if let Some(overrides) = brush_overrides {
            rec.set_last_brush_overrides(overrides);
        }
        if let Some(cid) = commit_id {
            rec.retag_since(len_before, cid);
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn record_trajectory_fill(
        &mut self,
        branch: &str,
        layer_id: u64,
        layer_z: Option<i32>,
        layer_meta: Option<RecordedLayerMeta>,
        commit_id: Option<u64>,
        color_srgb: [f32; 4],
        fill: RecordedFillOp,
    ) {
        if !self.trajectory_enabled || fill.seeds.is_empty() {
            return;
        }
        self.undone_trajectories.remove(branch);
        let hover_enabled = self.hover_trajectory_enabled;
        let seed_pt = [fill.seeds[0][0] as f32, fill.seeds[0][1] as f32];
        let rec = self.trajectory_mut_for_branch(branch);
        let len_before = rec.len();
        if hover_enabled {
            if let Some(prev) = rec.last_point() {
                let already_hover = rec.strokes().last().is_some_and(|s| s.hover);
                if !already_hover {
                    rec.record_travel_bridge(prev, seed_pt);
                }
            }
        }
        rec.record_flood_fill(layer_id, layer_z, commit_id, color_srgb, fill);
        if let Some(meta) = layer_meta {
            rec.set_last_layer_meta(meta);
        }
        if let Some(cid) = commit_id {
            rec.retag_since(len_before, cid);
        }
    }

    fn record_trajectory_clear(
        &mut self,
        branch: &str,
        layer_id: u64,
        layer_z: Option<i32>,
        layer_meta: Option<RecordedLayerMeta>,
        commit_id: u64,
    ) {
        if !self.trajectory_enabled {
            return;
        }
        self.undone_trajectories.remove(branch);
        let rec = self.trajectory_mut_for_branch(branch);
        rec.record_clear_layer(layer_id, layer_z, Some(commit_id));
        if let Some(meta) = layer_meta {
            rec.set_last_layer_meta(meta);
        }
    }

    fn record_trajectory_delete(&mut self, branch: &str, layer_id: u64, commit_id: u64) {
        if !self.trajectory_enabled {
            return;
        }
        if branch != self.record_branch() && !self.staged_trajectories.contains_key(branch) {
            return;
        }
        self.undone_trajectories.remove(branch);
        let rec = self.trajectory_mut_for_branch(branch);
        if rec.has_live_layer(layer_id) {
            rec.record_delete_layer(layer_id, Some(commit_id));
        }
    }

    fn trajectory_for_branch(&self, branch: &str) -> Result<&TrajectoryRecorder, McpError> {
        if branch == self.record_branch() {
            Ok(&self.trajectory)
        } else {
            self.staged_trajectories.get(branch).ok_or_else(|| {
                McpError::Validation(format!(
                    "no trajectory strokes recorded on branch '{branch}'"
                ))
            })
        }
    }
}

fn effective_node_visible(snap: &DocumentSnapshot, node_id: NodeId) -> bool {
    let mut visited = HashSet::new();
    let mut cur = Some(node_id);
    while let Some(nid) = cur {
        if !visited.insert(nid) {
            return false;
        }
        let Some(node) = snap.node(nid) else {
            return false;
        };
        if !node.visible {
            return false;
        }
        cur = node.parent;
    }
    true
}

fn collect_subtree_ids(snap: &DocumentSnapshot, root: NodeId) -> Vec<NodeId> {
    fn walk(
        snap: &DocumentSnapshot,
        nid: NodeId,
        visited: &mut HashSet<NodeId>,
        out: &mut Vec<NodeId>,
    ) {
        if !visited.insert(nid) {
            return;
        }
        out.push(nid);
        if let Some(node) = snap.node(nid) {
            for &child in &node.children {
                walk(snap, child, visited, out);
            }
        }
    }
    let mut out = Vec::new();
    let mut visited = HashSet::new();
    if snap.node(root).is_some() {
        walk(snap, root, &mut visited, &mut out);
    }
    out
}

fn refresh_recorder_layer_meta(store: &DocumentStore, branch: &str, rec: &mut TrajectoryRecorder) {
    if rec.strokes().is_empty() {
        return;
    }
    let Ok(snap) = store.snapshot(branch) else {
        return;
    };
    let updates: HashMap<u64, (Option<i32>, RecordedLayerMeta)> = snap
        .nodes
        .keys()
        .filter_map(|&nid| {
            let meta = extract_layer_meta(&snap, nid)?;
            Some((nid.0, (compute_layer_z_index(&snap, nid), meta)))
        })
        .collect();
    rec.sync_all_layer_meta(&updates);
}

fn extract_layer_meta(snap: &DocumentSnapshot, layer_id: NodeId) -> Option<RecordedLayerMeta> {
    let node = snap.node(layer_id)?;
    let clip_base = resolve_clip_base_ref(snap, layer_id);
    Some(RecordedLayerMeta {
        blend_mode: node.blend_mode,
        clipping_mask: node.clipping_mask,
        opacity_u8: (node.opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
        lock_alpha: node.lock_alpha,
        visible: effective_node_visible(snap, layer_id),
        clip_base,
        ancestor_clip_groups: resolve_ancestor_clip_groups(snap, layer_id),
    })
}

fn compute_layer_z_index(snap: &DocumentSnapshot, target: NodeId) -> Option<i32> {
    fn walk(
        snap: &DocumentSnapshot,
        node_id: NodeId,
        target: NodeId,
        visited: &mut HashSet<NodeId>,
        counter: &mut i32,
    ) -> Option<i32> {
        if !visited.insert(node_id) {
            return None;
        }
        if node_id == target {
            return Some(*counter);
        }
        *counter += 1;
        let node = snap.node(node_id)?;
        for &child in &node.children {
            if let Some(found) = walk(snap, child, target, visited, counter) {
                return Some(found);
            }
        }
        None
    }
    let mut counter = 0i32;
    let mut visited = HashSet::new();
    walk(snap, snap.root_id, target, &mut visited, &mut counter)
}

fn compute_stroke_bounds(
    points: &[StrokePoint],
    dabs: &[saier_brush::BrushDab],
    fallback_radius: f32,
) -> Rect {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;

    if !dabs.is_empty() {
        for dab in dabs {
            let r = dab.radius.max(0.5);
            min_x = min_x.min(dab.x - r);
            min_y = min_y.min(dab.y - r);
            max_x = max_x.max(dab.x + r);
            max_y = max_y.max(dab.y + r);
        }
    } else {
        for pt in points {
            let r = fallback_radius.max(0.5);
            min_x = min_x.min(pt.x - r);
            min_y = min_y.min(pt.y - r);
            max_x = max_x.max(pt.x + r);
            max_y = max_y.max(pt.y + r);
        }
    }

    if min_x.is_finite() && min_y.is_finite() && max_x >= min_x && max_y >= min_y {
        Rect {
            x: min_x,
            y: min_y,
            width: max_x - min_x,
            height: max_y - min_y,
        }
    } else {
        Rect::EMPTY
    }
}

fn ensure_parent_dir(path: &Path) -> Result<(), McpError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    Ok(())
}

fn require_non_empty_path<'a>(path: Option<&'a str>, kind: &str) -> Result<&'a str, McpError> {
    match path.map(str::trim) {
        Some(p) if !p.is_empty() => Ok(p),
        _ => Err(McpError::Validation(format!(
            "{kind} export requires a non-empty output_path"
        ))),
    }
}

fn proposal_branch_name(proposal_id: &str) -> String {
    if proposal_id.starts_with("proposal/") {
        proposal_id.to_owned()
    } else {
        format!("proposal/{proposal_id}")
    }
}

enum ProjectSource {
    File,
    Upload,
}

struct SavedProjectOutcome {
    save_stats: saier_storage::SaveStats,
    timelapse_frames: usize,
    trajectory_strokes: usize,
    canvas_size: (u32, u32),
}

fn validate_stroke_inputs(
    radius: f32,
    points: Option<&[StrokePointInput]>,
    keypoints: &[[f32; 2]],
    subdivisions_per_segment: usize,
    closed: bool,
) -> Result<(), McpError> {
    if !radius.is_finite() || radius <= 0.0 || radius > MAX_MCP_RADIUS {
        return Err(McpError::Validation(format!(
            "radius must be a finite number in (0, {MAX_MCP_RADIUS}]"
        )));
    }
    if let Some(pts) = points.filter(|p| !p.is_empty()) {
        if pts.len() > MAX_MCP_STROKE_POINTS {
            return Err(McpError::Validation(format!(
                "stroke points ({}) exceeds maximum ({MAX_MCP_STROKE_POINTS})",
                pts.len()
            )));
        }
        if let Some(bad) = pts.iter().find(|p| {
            !p.x.is_finite()
                || !p.y.is_finite()
                || !p.pressure.is_finite()
                || p.x.abs() > MAX_MCP_COORD_ABS
                || p.y.abs() > MAX_MCP_COORD_ABS
        }) {
            return Err(McpError::Validation(format!(
                "stroke point contains out-of-range coordinate/pressure: ({}, {}, {})",
                bad.x, bad.y, bad.pressure
            )));
        }
        return Ok(());
    }
    if keypoints.len() < 2 {
        return Err(McpError::Validation(
            "stroke requires non-empty points or at least 2 keypoints".to_owned(),
        ));
    }
    if keypoints.len() > MAX_MCP_STROKE_POINTS {
        return Err(McpError::Validation(format!(
            "keypoints length ({}) exceeds maximum ({MAX_MCP_STROKE_POINTS})",
            keypoints.len()
        )));
    }
    if let Some(&[x, y]) = keypoints.iter().find(|pt| {
        !pt[0].is_finite()
            || !pt[1].is_finite()
            || pt[0].abs() > MAX_MCP_COORD_ABS
            || pt[1].abs() > MAX_MCP_COORD_ABS
    }) {
        return Err(McpError::Validation(format!(
            "keypoint contains out-of-range coordinate: ({x}, {y})"
        )));
    }
    if subdivisions_per_segment > MAX_MCP_SUBDIVISIONS_PER_SEGMENT {
        return Err(McpError::Validation(format!(
            "subdivisions_per_segment ({subdivisions_per_segment}) exceeds maximum ({MAX_MCP_SUBDIVISIONS_PER_SEGMENT})"
        )));
    }
    let segs = if closed && keypoints.len() >= 3 {
        keypoints.len()
    } else {
        keypoints.len() - 1
    };
    let subs = subdivisions_per_segment.max(1);
    let total = segs
        .checked_mul(subs)
        .and_then(|v| v.checked_add(1))
        .ok_or_else(|| {
            McpError::Validation("subdivided stroke point count overflows limit".to_owned())
        })?;
    if total > MAX_MCP_STROKE_POINTS {
        return Err(McpError::Validation(format!(
            "subdivided stroke point count ({total}) exceeds maximum ({MAX_MCP_STROKE_POINTS})"
        )));
    }
    Ok(())
}

struct CanvasTileRangeIter {
    tx: i32,
    ty: i32,
    min_tx: i32,
    max_tx: i32,
    max_ty: i32,
}

impl Iterator for CanvasTileRangeIter {
    type Item = TileCoord;

    fn next(&mut self) -> Option<Self::Item> {
        if self.ty > self.max_ty || self.tx > self.max_tx {
            return None;
        }
        let coord = TileCoord {
            x: self.tx,
            y: self.ty,
        };
        if self.tx < self.max_tx {
            self.tx += 1;
        } else {
            self.tx = self.min_tx;
            self.ty += 1;
        }
        Some(coord)
    }
}

fn canvas_tile_bounds(canvas_size: (u32, u32)) -> Option<(i32, i32)> {
    if canvas_size.0 == 0 || canvas_size.1 == 0 {
        return None;
    }
    let max_tx = (canvas_size.0.div_ceil(TILE_SIZE) as i32) - 1;
    let max_ty = (canvas_size.1.div_ceil(TILE_SIZE) as i32) - 1;
    Some((max_tx, max_ty))
}

fn touched_canvas_tiles_for_dab(dab: &BrushDab, canvas_size: (u32, u32)) -> CanvasTileRangeIter {
    let Some((canvas_max_tx, canvas_max_ty)) = canvas_tile_bounds(canvas_size) else {
        return CanvasTileRangeIter {
            tx: 0,
            ty: 1,
            min_tx: 0,
            max_tx: -1,
            max_ty: 0,
        };
    };
    let (raw_min_tx, raw_max_tx, raw_min_ty, raw_max_ty) = touched_tile_range_for_dab(dab);
    let min_tx = raw_min_tx.max(0);
    let max_tx = raw_max_tx.min(canvas_max_tx);
    let min_ty = raw_min_ty.max(0);
    let max_ty = raw_max_ty.min(canvas_max_ty);
    if min_tx > max_tx || min_ty > max_ty {
        return CanvasTileRangeIter {
            tx: 0,
            ty: 1,
            min_tx: 0,
            max_tx: -1,
            max_ty: 0,
        };
    }
    CanvasTileRangeIter {
        tx: min_tx,
        ty: min_ty,
        min_tx,
        max_tx,
        max_ty,
    }
}

fn validate_stroke_work(preset: &BrushPreset, points: &[StrokePoint]) -> Result<(), McpError> {
    let mut est_dabs: f64 = 1.0;
    let mut est_tile_touches: f64 = 0.0;
    let tile_sz = f64::from(TILE_SIZE);
    let spacing = f64::from(preset.spacing.clamp(0.05, 2.0));

    for seg in points.windows(2) {
        let seg_len = f64::from(seg[1].x - seg[0].x).hypot(f64::from(seg[1].y - seg[0].y));
        if !seg_len.is_finite() {
            return Err(McpError::Validation(
                "stroke segment length overflows limit".to_owned(),
            ));
        }
        let min_pressure = seg[0].pressure.min(seg[1].pressure);
        let max_pressure = seg[0].pressure.max(seg[1].pressure);
        let min_r = f64::from(
            (preset.base_radius * preset.pressure_size.evaluate(min_pressure)).clamp(0.5, 2048.0),
        );
        let max_r = f64::from(
            (preset.base_radius * preset.pressure_size.evaluate(max_pressure)).clamp(0.5, 2048.0),
        );
        let step = (min_r * 2.0 * spacing).max(0.5);
        let seg_dabs = (seg_len / step).ceil();
        let tiles_side = ((2.0 * max_r) / tile_sz).ceil() + 2.0;
        let tiles_per_dab = tiles_side * tiles_side;
        est_dabs += seg_dabs;
        est_tile_touches += seg_dabs * tiles_per_dab;
        if est_dabs > (MAX_MCP_DABS as f64) || est_tile_touches > (MAX_MCP_DAB_TILE_TOUCHES as f64)
        {
            return Err(McpError::Validation(format!(
                "stroke raster work exceeds budget (est_dabs={est_dabs:.0}, est_tile_touches={est_tile_touches:.0})"
            )));
        }
    }
    Ok(())
}

fn generate_and_budget_dabs(
    preset: &BrushPreset,
    linear_color: [f32; 4],
    stroke_points: &[StrokePoint],
    canvas_size: (u32, u32),
) -> Result<Vec<BrushDab>, McpError> {
    validate_stroke_work(preset, stroke_points)?;

    let mut dab_gen = DabGenerator::new();
    dab_gen.begin_stroke();
    let mut dabs = Vec::new();
    for &sp in stroke_points {
        dabs.extend(dab_gen.add_point(preset, linear_color, sp));
        if dabs.len() > MAX_MCP_DABS {
            return Err(McpError::Validation(format!(
                "stroke dab count ({}) exceeds budget ({MAX_MCP_DABS})",
                dabs.len()
            )));
        }
    }
    dabs.extend(dab_gen.finish_stroke(preset, linear_color));
    if dabs.len() > MAX_MCP_DABS {
        return Err(McpError::Validation(format!(
            "stroke dab count ({}) exceeds budget ({MAX_MCP_DABS})",
            dabs.len()
        )));
    }

    let mut actual_tile_touches: u64 = 0;
    let mut distinct_tiles: HashSet<TileCoord> = HashSet::new();
    for dab in &dabs {
        let (raw_min_tx, raw_max_tx, raw_min_ty, raw_max_ty) = touched_tile_range_for_dab(dab);
        if raw_max_tx >= raw_min_tx && raw_max_ty >= raw_min_ty {
            let raw_w = (i64::from(raw_max_tx) - i64::from(raw_min_tx) + 1).max(0) as u64;
            let raw_h = (i64::from(raw_max_ty) - i64::from(raw_min_ty) + 1).max(0) as u64;
            actual_tile_touches = actual_tile_touches.saturating_add(raw_w.saturating_mul(raw_h));
            if actual_tile_touches > MAX_MCP_DAB_TILE_TOUCHES {
                return Err(McpError::Validation(format!(
                    "stroke tile touch count ({actual_tile_touches}) exceeds budget ({MAX_MCP_DAB_TILE_TOUCHES})"
                )));
            }
        }
        for coord in touched_canvas_tiles_for_dab(dab, canvas_size) {
            distinct_tiles.insert(coord);
            if distinct_tiles.len() > MAX_MCP_SCRATCH_TILES {
                return Err(McpError::Validation(format!(
                    "stroke distinct tile allocation ({}) exceeds budget ({MAX_MCP_SCRATCH_TILES})",
                    distinct_tiles.len()
                )));
            }
        }
    }

    Ok(dabs)
}

fn validate_shape_raster_work(
    polygon: &[[f32; 2]],
    canvas_size: (u32, u32),
    feather_px: f32,
) -> Result<(), McpError> {
    if polygon.len() > MAX_MCP_SHAPE_VERTICES {
        return Err(McpError::Validation(format!(
            "polygon vertex count ({}) exceeds maximum ({MAX_MCP_SHAPE_VERTICES})",
            polygon.len()
        )));
    }
    if polygon.len() < 3 || canvas_size.0 == 0 || canvas_size.1 == 0 {
        return Ok(());
    }
    let mut min_xf = f32::INFINITY;
    let mut min_yf = f32::INFINITY;
    let mut max_xf = f32::NEG_INFINITY;
    let mut max_yf = f32::NEG_INFINITY;
    for &[x, y] in polygon {
        if !x.is_finite() || !y.is_finite() {
            return Err(McpError::Validation(
                "polygon vertex contains non-finite coordinate".to_owned(),
            ));
        }
        min_xf = min_xf.min(x);
        min_yf = min_yf.min(y);
        max_xf = max_xf.max(x);
        max_yf = max_yf.max(y);
    }
    let feather = feather_px.clamp(0.0, MAX_MCP_FEATHER_PX);
    let pad = f64::from(feather.ceil()) + 1.0;
    let x0 = (f64::from(min_xf).floor() - pad).clamp(0.0, f64::from(canvas_size.0)) as u64;
    let y0 = (f64::from(min_yf).floor() - pad).clamp(0.0, f64::from(canvas_size.1)) as u64;
    let x1 = (f64::from(max_xf).ceil() + pad).clamp(0.0, f64::from(canvas_size.0)) as u64;
    let y1 = (f64::from(max_yf).ceil() + pad).clamp(0.0, f64::from(canvas_size.1)) as u64;
    if x0 >= x1 || y0 >= y1 {
        return Ok(());
    }
    let area = (x1 - x0).saturating_mul(y1 - y0);
    let work = area.saturating_mul(polygon.len() as u64);
    if work > MAX_MCP_SHAPE_WORK {
        return Err(McpError::Validation(format!(
            "polygon fill work ({work}) exceeds maximum ({MAX_MCP_SHAPE_WORK})"
        )));
    }
    Ok(())
}

fn stroke_all_tiles_skipped(stroke: &RecordedStroke, skipped: &HashSet<TileCoord>) -> bool {
    let tiles = stroke.touched_tiles();
    !tiles.is_empty()
        && tiles
            .into_iter()
            .all(|[x, y]| skipped.contains(&TileCoord { x, y }))
}

fn stroke_any_tile_skipped(stroke: &RecordedStroke, skipped: &HashSet<TileCoord>) -> bool {
    stroke
        .touched_tiles()
        .into_iter()
        .any(|[x, y]| skipped.contains(&TileCoord { x, y }))
}

fn fnv1a_bytes(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn sample_stroke_path(
    keypoints: &[[f32; 2]],
    keypoint_pressures: Option<&[f32]>,
    smooth: bool,
    sharp_corners: Option<&[usize]>,
    subdivisions_per_segment: usize,
    envelope: PressureEnvelope,
    closed: bool,
) -> Vec<saier_scene::VectorPoint> {
    if !smooth {
        sample_polyline_with_pressures(
            keypoints,
            keypoint_pressures,
            subdivisions_per_segment,
            envelope,
            closed,
        )
    } else if let Some(corners) = sharp_corners.filter(|c| !c.is_empty()) {
        sample_path_with_corners(
            keypoints,
            corners,
            keypoint_pressures,
            subdivisions_per_segment,
            envelope,
            closed,
        )
    } else {
        sample_catmull_rom_with_pressures(
            keypoints,
            keypoint_pressures,
            subdivisions_per_segment,
            envelope,
            closed,
        )
    }
}

struct BrushOverrideInputs<'a> {
    hardness: Option<f32>,
    texture_kind: Option<&'a str>,
    texture_strength: Option<f32>,
    texture_scale: Option<f32>,
    texture_edge_only: Option<f32>,
    wet_edge: Option<f32>,
    dilution: Option<f32>,
    size_jitter: Option<f32>,
    scatter: Option<f32>,
    roundness: Option<f32>,
    rotation: Option<f32>,
}

fn parse_brush_texture_kind(raw: &str) -> Result<BrushTextureKind, McpError> {
    BrushTextureKind::parse(raw).ok_or_else(|| {
        McpError::Validation(format!(
            "unsupported texture_kind '{raw}' (expected none, paper_grain, watercolor_cold_press, canvas_weave, or charcoal_grain)"
        ))
    })
}

fn check_finite_override(name: &str, value: f32) -> Result<f32, McpError> {
    if !value.is_finite() {
        return Err(McpError::Validation(format!("{name} must be finite")));
    }
    Ok(value)
}

fn apply_brush_overrides(
    preset: &mut BrushPreset,
    inputs: BrushOverrideInputs<'_>,
) -> Result<Option<RecordedBrushOverrides>, McpError> {
    if let Some(hardness) = inputs.hardness {
        preset.hardness = check_finite_override("hardness", hardness)?.clamp(0.0, 1.0);
    }

    let mut overrides = RecordedBrushOverrides {
        pressure_spacing: preset.uses_pressure_spacing(),
        ..Default::default()
    };
    if let Some(raw_kind) = inputs.texture_kind {
        let kind = parse_brush_texture_kind(raw_kind)?;
        preset.texture_kind = kind;
        overrides.texture_kind = Some(kind);
    }
    if let Some(strength) = inputs.texture_strength {
        let v = check_finite_override("texture_strength", strength)?.clamp(0.0, 1.0);
        preset.texture_strength = v;
        overrides.texture_strength_u8 = Some((v * 255.0).round() as u8);
    }
    if let Some(scale) = inputs.texture_scale {
        let v = check_finite_override("texture_scale", scale)?;
        if v <= 0.0 {
            return Err(McpError::Validation(
                "texture_scale must be positive".to_owned(),
            ));
        }
        let clamped = v.clamp(0.1, 16.0);
        preset.texture_scale = clamped;
        overrides.texture_scale_q = Some((clamped * 10.0).clamp(1.0, 255.0).round() as u8);
    }
    if let Some(edge_only) = inputs.texture_edge_only {
        let v = check_finite_override("texture_edge_only", edge_only)?.clamp(0.0, 1.0);
        preset.texture_edge_only = v;
        overrides.texture_edge_only_u8 = Some((v * 255.0).round() as u8);
    }
    if let Some(wet_edge) = inputs.wet_edge {
        let v = check_finite_override("wet_edge", wet_edge)?.clamp(0.0, 1.0);
        preset.wet_edge = v;
        overrides.wet_edge_u8 = Some((v * 255.0).round() as u8);
    }
    if let Some(dilution) = inputs.dilution {
        let v = check_finite_override("dilution", dilution)?.clamp(0.0, 1.0);
        preset.dilution = v;
        overrides.dilution_u8 = Some((v * 255.0).round() as u8);
    }
    if let Some(jitter) = inputs.size_jitter {
        let v = check_finite_override("size_jitter", jitter)?.clamp(0.0, 1.0);
        preset.size_jitter = v;
        overrides.size_jitter_u8 = Some((v * 255.0).round() as u8);
    }
    if let Some(scatter) = inputs.scatter {
        let v = check_finite_override("scatter", scatter)?.clamp(0.0, 4.0);
        preset.scatter = v;
        overrides.scatter_u8 = Some((v * 50.0).clamp(0.0, 255.0).round() as u8);
    }
    if let Some(roundness) = inputs.roundness {
        let v = check_finite_override("roundness", roundness)?.clamp(0.05, 1.0);
        preset.roundness = v;
        overrides.roundness_u8 = Some((v * 255.0).clamp(1.0, 255.0).round() as u8);
    }
    if let Some(rotation) = inputs.rotation {
        let v = check_finite_override("rotation", rotation)?;
        preset.rotation = v;
        preset.angle_follow = false;
        overrides.rotation_deg = Some(v.to_degrees().rem_euclid(360.0).round() as i16);
    }

    Ok((!overrides.is_empty()).then_some(overrides))
}

fn merge_brush_stroke_schema_props(tool: &mut serde_json::Value) {
    let Some(props) = tool
        .get_mut("inputSchema")
        .and_then(|s| s.get_mut("properties"))
        .and_then(serde_json::Value::as_object_mut)
    else {
        return;
    };
    let extras = serde_json::json!({
        "hardness": { "type": "number", "minimum": 0, "maximum": 1 },
        "texture_kind": { "type": "string", "enum": ["none", "paper_grain", "watercolor_cold_press", "canvas_weave", "charcoal_grain"] },
        "texture_strength": { "type": "number", "minimum": 0, "maximum": 1 },
        "texture_scale": { "type": "number", "minimum": 0.1, "maximum": 16 },
        "texture_edge_only": { "type": "number", "minimum": 0, "maximum": 1 },
        "wet_edge": { "type": "number", "minimum": 0, "maximum": 1 },
        "dilution": { "type": "number", "minimum": 0, "maximum": 1 },
        "size_jitter": { "type": "number", "minimum": 0, "maximum": 1 },
        "scatter": { "type": "number", "minimum": 0, "maximum": 4 },
        "roundness": { "type": "number", "minimum": 0.05, "maximum": 1 },
        "rotation": { "type": "number" },
        "smooth": { "type": "boolean", "default": true },
        "sharp_corners": {
            "type": "array",
            "items": { "type": "integer", "minimum": 0 }
        }
    });
    if let Some(map) = extras.as_object() {
        for (k, v) in map {
            props.insert(k.clone(), v.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use saier_scene::ColorProfile;

    #[test]
    fn tool_definitions_includes_raster_vectorize_to_layer() {
        let defs = McpToolRouter::tool_definitions();
        let tools = defs.as_array().expect("tool_definitions must be an array");
        assert!(tools
            .iter()
            .any(|t| t["name"] == "raster_vectorize_to_layer"));
    }

    #[test]
    fn raster_vectorize_to_layer_e2e_proposal_commit_and_undo() {
        let store = DocumentStore::new(128, 128, ColorProfile::default());
        let mut router = McpToolRouter::new(store);

        let proposal = router
            .dispatch(
                "proposal_begin",
                serde_json::json!({
                    "proposal_id": "vec-1",
                    "title": "Vectorize lineart"
                }),
            )
            .unwrap();
        let branch = proposal["branch"].as_str().unwrap().to_owned();
        assert_eq!(branch, "proposal/vec-1");

        let created = router
            .dispatch(
                "layer_mutate",
                serde_json::json!({
                    "branch": branch,
                    "action": "create",
                    "name": "Ink Raster",
                    "kind": "raster",
                    "semantic_role": "LineArt"
                }),
            )
            .unwrap();
        let source_layer_id = created["node_id"].as_u64().unwrap();

        // Draw a clear cross on the raster layer.
        router
            .dispatch(
                "raster_draw_strokes",
                serde_json::json!({
                    "branch": branch,
                    "layer_id": source_layer_id,
                    "brush_preset": "pen",
                    "radius": 2.5,
                    "color": [0.0, 0.0, 0.0, 1.0],
                    "keypoints": [[16.0, 64.0], [112.0, 64.0]]
                }),
            )
            .unwrap();
        router
            .dispatch(
                "raster_draw_strokes",
                serde_json::json!({
                    "branch": branch,
                    "layer_id": source_layer_id,
                    "brush_preset": "pen",
                    "radius": 2.5,
                    "color": [0.0, 0.0, 0.0, 1.0],
                    "keypoints": [[64.0, 16.0], [64.0, 112.0]]
                }),
            )
            .unwrap();

        let vec_res = router
            .dispatch(
                "raster_vectorize_to_layer",
                serde_json::json!({
                    "branch": branch,
                    "source_layer_id": source_layer_id,
                    "hide_source_layer": true
                }),
            )
            .unwrap();

        let vec_layer_id = NodeId(vec_res["layer_id"].as_u64().unwrap());
        let stroke_count = vec_res["stroke_count"].as_u64().unwrap();
        assert!(stroke_count >= 1, "expected at least 1 vectorized stroke");
        assert!(vec_res["foreground_pixels"].as_u64().unwrap() > 0);
        assert!(vec_res["skeleton_pixels"].as_u64().unwrap() > 0);

        // Verify the created Vector layer on the proposal branch has strokes, non-empty tiles,
        // is positioned right above source_layer_id, and source_layer_id is hidden.
        let prop_snap = router.store().snapshot(&branch).unwrap();
        let vec_node = prop_snap.node(vec_layer_id).unwrap();
        assert_eq!(vec_node.name, "Vectorized Lineart");
        match &vec_node.content {
            NodeContent::Vector {
                strokes,
                cached_tiles,
            } => {
                assert_eq!(strokes.len(), stroke_count as usize);
                assert!(
                    !cached_tiles.is_empty(),
                    "expected non-empty rasterized tiles"
                );
            }
            other => panic!("expected Vector node, got {other:?}"),
        }
        assert!(!prop_snap.node(NodeId(source_layer_id)).unwrap().visible);
        let root_children = &prop_snap.node(prop_snap.root_id).unwrap().children;
        let src_pos = root_children
            .iter()
            .position(|&id| id == NodeId(source_layer_id))
            .unwrap();
        assert_eq!(root_children.get(src_pos + 1), Some(&vec_layer_id));

        // Commit proposal to main.
        router
            .dispatch(
                "proposal_commit",
                serde_json::json!({
                    "proposal_id": "vec-1",
                    "strategy": "FailOnConflict"
                }),
            )
            .unwrap();
        let main_snap = router.store().snapshot("main").unwrap();
        assert!(main_snap.node(vec_layer_id).is_some());

        // Undo and redo on main cleanly.
        let undo_res = router
            .dispatch("history_undo", serde_json::json!({ "branch": "main" }))
            .unwrap();
        assert_eq!(undo_res["applied_steps"].as_u64().unwrap(), 1);
        assert!(router
            .store()
            .snapshot("main")
            .unwrap()
            .node(vec_layer_id)
            .is_none());

        let redo_res = router
            .dispatch("history_redo", serde_json::json!({ "branch": "main" }))
            .unwrap();
        assert_eq!(redo_res["applied_steps"].as_u64().unwrap(), 1);
        assert!(router
            .store()
            .snapshot("main")
            .unwrap()
            .node(vec_layer_id)
            .is_some());
    }

    #[test]
    fn raster_vectorize_to_layer_blank_roi_errors_without_hiding_source() {
        let mut router = McpToolRouter::new(DocumentStore::new(
            128,
            128,
            saier_scene::ColorProfile::default(),
        ));
        let created = router
            .dispatch(
                "layer_mutate",
                serde_json::json!({
                    "branch": "main",
                    "action": "create",
                    "name": "Blank Raster",
                    "kind": "raster",
                    "semantic_role": "LineArt"
                }),
            )
            .unwrap();
        let source_layer_id = created["node_id"].as_u64().unwrap();
        let res = router.dispatch(
            "raster_vectorize_to_layer",
            serde_json::json!({
                "branch": "main",
                "source_layer_id": source_layer_id,
                "hide_source_layer": true
            }),
        );
        assert!(res.is_err(), "blank ROI should return a validation error");
        let snap = router.store().snapshot("main").unwrap();
        assert!(
            snap.node(NodeId(source_layer_id)).unwrap().visible,
            "source layer must remain visible when no strokes were generated"
        );
    }
}
