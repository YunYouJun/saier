use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use saier_brush::{PressureEnvelope, VectorEraseMode};
use saier_command::{CommitId, MergeStrategy, NodePropsPatch};
use saier_scene::{
    linear_to_srgb_f32, srgb_to_linear_f32, BlendMode, NodeId, RectU32, SemanticMeta, SemanticRole,
};
use saier_timelapse::{
    RecordedStroke, TimelapseStats, TrajectoryDocument, TrajectoryStats, VideoEncoderBackend,
};

/// Color space encoding of `[r, g, b, a]` color parameters passed to MCP tools.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ColorSpaceInput {
    #[default]
    Srgb,
    Linear,
}

impl ColorSpaceInput {
    #[must_use]
    pub fn to_linear_rgba(self, rgba: [f32; 4]) -> [f32; 4] {
        let a = rgba[3].clamp(0.0, 1.0);
        match self {
            Self::Srgb => [
                srgb_to_linear_f32(rgba[0]),
                srgb_to_linear_f32(rgba[1]),
                srgb_to_linear_f32(rgba[2]),
                a,
            ],
            Self::Linear => [
                rgba[0].clamp(0.0, 1.0),
                rgba[1].clamp(0.0, 1.0),
                rgba[2].clamp(0.0, 1.0),
                a,
            ],
        }
    }

    #[must_use]
    pub fn to_srgb_rgba(self, rgba: [f32; 4]) -> [f32; 4] {
        let a = rgba[3].clamp(0.0, 1.0);
        match self {
            Self::Srgb => [
                rgba[0].clamp(0.0, 1.0),
                rgba[1].clamp(0.0, 1.0),
                rgba[2].clamp(0.0, 1.0),
                a,
            ],
            Self::Linear => [
                linear_to_srgb_f32(rgba[0]),
                linear_to_srgb_f32(rgba[1]),
                linear_to_srgb_f32(rgba[2]),
                a,
            ],
        }
    }
}

fn default_one() -> usize {
    1
}

fn default_main_branch() -> String {
    "main".to_owned()
}

fn default_subdivisions() -> usize {
    12
}

fn default_shape_subdivisions() -> usize {
    8
}

fn default_envelope() -> PressureEnvelope {
    PressureEnvelope::TaperBoth { min_end: 0.2 }
}

fn default_brush_radius() -> f32 {
    4.0
}

fn default_tolerance() -> f32 {
    0.1
}

fn default_brush_preset() -> String {
    "pen".to_owned()
}

fn default_stroke_color() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}

fn default_pressure() -> f32 {
    1.0
}

fn default_true() -> bool {
    true
}

fn is_zero_usize(v: &usize) -> bool {
    *v == 0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneGetOutlineParams {
    #[serde(default = "default_main_branch")]
    pub branch: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneQueryPointParams {
    #[serde(default = "default_main_branch")]
    pub branch: String,
    pub x: u32,
    pub y: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CanvasCaptureViewParams {
    #[serde(default = "default_main_branch")]
    pub branch: String,
    pub roi: Option<RectU32>,
    #[serde(default)]
    pub max_dim: Option<u32>,
    pub grid_step_px: Option<u32>,
    #[serde(default)]
    pub draw_bounds_overlay: bool,
    #[serde(default)]
    pub include_png_base64: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureViewResult {
    pub width: u32,
    pub height: u32,
    pub rgba_byte_len: usize,
    pub content_hash: u64,
    pub preview_rgba_len: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub png_base64: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProposalBeginParams {
    pub proposal_id: String,
    pub title: String,
    #[serde(default = "default_main_branch")]
    pub from_branch: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposalBeginResult {
    pub branch: String,
    pub base_commit: CommitId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProposalCommitParams {
    pub proposal_id: String,
    #[serde(default = "default_main_branch")]
    pub target_branch: String,
    #[serde(default)]
    pub strategy: MergeStrategy,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProposalDiscardParams {
    pub proposal_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposalDiscardResult {
    pub branch: String,
    pub reclaimed_tiles: usize,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LayerKindInput {
    Group,
    #[default]
    Raster,
    Vector,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum LayerMutateAction {
    Create {
        name: String,
        #[serde(default)]
        parent: Option<NodeId>,
        #[serde(default)]
        index: Option<usize>,
        #[serde(default)]
        kind: LayerKindInput,
        #[serde(default)]
        semantic_role: SemanticRole,
        #[serde(default)]
        blend_mode: Option<BlendMode>,
        #[serde(default)]
        opacity: Option<f32>,
        #[serde(default)]
        clipping_mask: Option<bool>,
        #[serde(default)]
        lock_alpha: Option<bool>,
    },
    Delete {
        node_id: NodeId,
    },
    Reorder {
        node_id: NodeId,
        new_parent: NodeId,
        new_index: usize,
    },
    SetProps {
        node_id: NodeId,
        patch: NodePropsPatch,
    },
    SetSemantic {
        node_id: NodeId,
        semantic: SemanticMeta,
    },
    Clear {
        node_id: NodeId,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LayerMutateParams {
    #[serde(default = "default_main_branch")]
    pub branch: String,
    #[serde(flatten)]
    pub op: LayerMutateAction,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayerMutateResult {
    pub commit_id: CommitId,
    pub node_id: NodeId,
}

fn default_feather_px() -> f32 {
    0.0
}

fn default_alpha_threshold() -> u8 {
    32
}

fn default_rdp_epsilon() -> f32 {
    1.1
}

fn default_min_stroke_length_px() -> f32 {
    4.0
}

fn default_max_stroke_width_px() -> f32 {
    28.0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VectorDrawStrokesParams {
    #[serde(default = "default_main_branch")]
    pub branch: String,
    pub layer_id: NodeId,
    pub brush_preset: String,
    #[serde(default = "default_brush_radius")]
    pub radius: f32,
    pub color: [f32; 4],
    #[serde(default)]
    pub color_space: ColorSpaceInput,
    #[serde(default)]
    pub opacity: Option<f32>,
    #[serde(default)]
    pub hardness: Option<f32>,
    #[serde(default)]
    pub texture_kind: Option<String>,
    #[serde(default)]
    pub texture_strength: Option<f32>,
    #[serde(default)]
    pub texture_scale: Option<f32>,
    #[serde(default)]
    pub texture_edge_only: Option<f32>,
    #[serde(default)]
    pub wet_edge: Option<f32>,
    #[serde(default)]
    pub dilution: Option<f32>,
    #[serde(default)]
    pub size_jitter: Option<f32>,
    #[serde(default)]
    pub scatter: Option<f32>,
    #[serde(default)]
    pub roundness: Option<f32>,
    #[serde(default)]
    pub rotation: Option<f32>,
    pub keypoints: Vec<[f32; 2]>,
    #[serde(default)]
    pub keypoint_pressures: Option<Vec<f32>>,
    #[serde(default = "default_true")]
    pub smooth: bool,
    #[serde(default)]
    pub sharp_corners: Option<Vec<usize>>,
    #[serde(default)]
    pub closed: bool,
    #[serde(default = "default_subdivisions")]
    pub subdivisions_per_segment: usize,
    #[serde(default = "default_envelope")]
    pub envelope: PressureEnvelope,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VectorDrawStrokesResult {
    pub commit_id: CommitId,
    pub stroke_id: u64,
    pub point_count: usize,
    pub dab_count: usize,
    pub touched_tile_count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RasterFillShapeParams {
    #[serde(default = "default_main_branch")]
    pub branch: String,
    pub layer_id: NodeId,
    pub keypoints: Vec<[f32; 2]>,
    #[serde(default = "default_true")]
    pub smooth: bool,
    #[serde(default)]
    pub sharp_corners: Option<Vec<usize>>,
    #[serde(default = "default_shape_subdivisions")]
    pub subdivisions_per_segment: usize,
    pub color: [f32; 4],
    #[serde(default)]
    pub color_space: ColorSpaceInput,
    #[serde(default = "default_feather_px")]
    pub feather_px: f32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RasterFillShapeResult {
    pub commit_id: CommitId,
    pub filled_pixel_count: usize,
    pub touched_tile_count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SmartFloodFillParams {
    #[serde(default = "default_main_branch")]
    pub branch: String,
    pub target_layer: NodeId,
    #[serde(default)]
    pub reference_layers: Vec<NodeId>,
    pub seed_points: Vec<[u32; 2]>,
    pub color: [f32; 4],
    #[serde(default)]
    pub color_space: ColorSpaceInput,
    #[serde(default = "default_tolerance")]
    pub tolerance: f32,
    #[serde(default)]
    pub close_gap_px: u32,
    #[serde(default)]
    pub expand_px: i32,
    #[serde(default)]
    pub roi: Option<RectU32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmartFloodFillResult {
    pub commit_id: CommitId,
    pub filled_pixel_count: usize,
    pub touched_tile_count: usize,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub ignored_seed_count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RasterApplyPatchParams {
    #[serde(default = "default_main_branch")]
    pub branch: String,
    pub layer_id: NodeId,
    pub roi: RectU32,
    #[serde(default)]
    pub image_path: Option<String>,
    #[serde(default)]
    pub png_base64: Option<String>,
    #[serde(default)]
    pub mask_feather_px: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RasterApplyPatchResult {
    pub commit_id: CommitId,
    pub applied_width: u32,
    pub applied_height: u32,
    pub touched_tile_count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RasterVectorizeToLayerParams {
    #[serde(default = "default_main_branch")]
    pub branch: String,
    pub source_layer_id: NodeId,
    #[serde(default)]
    pub target_layer_name: Option<String>,
    #[serde(default)]
    pub roi: Option<RectU32>,
    #[serde(default = "default_brush_preset")]
    pub brush_preset_id: String,
    #[serde(default = "default_stroke_color")]
    pub color: [f32; 4],
    #[serde(default)]
    pub color_space: ColorSpaceInput,
    #[serde(default = "default_alpha_threshold")]
    pub alpha_threshold: u8,
    #[serde(default)]
    pub use_luminance: bool,
    #[serde(default = "default_rdp_epsilon")]
    pub rdp_epsilon: f32,
    #[serde(default = "default_min_stroke_length_px")]
    pub min_stroke_length_px: f32,
    #[serde(default = "default_max_stroke_width_px")]
    pub max_stroke_width_px: f32,
    #[serde(default)]
    pub hide_source_layer: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RasterVectorizeToLayerResult {
    pub branch: String,
    pub layer_id: NodeId,
    pub commit_id: CommitId,
    pub stroke_count: usize,
    pub foreground_pixels: usize,
    pub skeleton_pixels: usize,
    pub merged_junctions: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VectorEraseIntersectionParams {
    #[serde(default = "default_main_branch")]
    pub branch: String,
    pub layer_id: NodeId,
    pub center: [f32; 2],
    pub radius: f32,
    #[serde(default)]
    pub mode: VectorEraseMode,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VectorEraseIntersectionResult {
    pub commit_id: CommitId,
    pub before_stroke_count: usize,
    pub after_stroke_count: usize,
    pub touched_tile_count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StrokePointInput {
    pub x: f32,
    pub y: f32,
    #[serde(default = "default_pressure")]
    pub pressure: f32,
    #[serde(default)]
    pub tilt_x: f32,
    #[serde(default)]
    pub tilt_y: f32,
    #[serde(default)]
    pub time_ms: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RasterDrawStrokesParams {
    #[serde(default = "default_main_branch")]
    pub branch: String,
    pub layer_id: NodeId,
    #[serde(default = "default_brush_preset")]
    pub brush_preset: String,
    #[serde(default = "default_brush_radius")]
    pub radius: f32,
    #[serde(default = "default_stroke_color")]
    pub color: [f32; 4],
    #[serde(default)]
    pub color_space: ColorSpaceInput,
    #[serde(default)]
    pub opacity: Option<f32>,
    #[serde(default)]
    pub hardness: Option<f32>,
    #[serde(default)]
    pub texture_kind: Option<String>,
    #[serde(default)]
    pub texture_strength: Option<f32>,
    #[serde(default)]
    pub texture_scale: Option<f32>,
    #[serde(default)]
    pub texture_edge_only: Option<f32>,
    #[serde(default)]
    pub wet_edge: Option<f32>,
    #[serde(default)]
    pub dilution: Option<f32>,
    #[serde(default)]
    pub size_jitter: Option<f32>,
    #[serde(default)]
    pub scatter: Option<f32>,
    #[serde(default)]
    pub roundness: Option<f32>,
    #[serde(default)]
    pub rotation: Option<f32>,
    #[serde(default)]
    pub erase: bool,
    #[serde(default)]
    pub keypoints: Vec<[f32; 2]>,
    #[serde(default)]
    pub keypoint_pressures: Option<Vec<f32>>,
    #[serde(default = "default_true")]
    pub smooth: bool,
    #[serde(default)]
    pub sharp_corners: Option<Vec<usize>>,
    #[serde(default)]
    pub closed: bool,
    #[serde(default)]
    pub points: Option<Vec<StrokePointInput>>,
    #[serde(default = "default_subdivisions")]
    pub subdivisions_per_segment: usize,
    #[serde(default = "default_envelope")]
    pub envelope: PressureEnvelope,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RasterDrawStrokesResult {
    pub commit_id: CommitId,
    pub point_count: usize,
    pub dab_count: usize,
    pub touched_tile_count: usize,
    pub recorded_in_trajectory: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecordingGetStatusParams {
    #[serde(default = "default_true")]
    pub flush: bool,
    #[serde(default)]
    pub include_strokes: bool,
    #[serde(default)]
    pub include_zstd_base64: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecordingStatusResult {
    pub timelapse_attached: bool,
    pub timelapse_enabled: bool,
    pub timelapse_record_branch: Option<String>,
    pub timelapse_max_dim: Option<u32>,
    pub timelapse: TimelapseStats,
    pub trajectory_enabled: bool,
    #[serde(default = "default_true")]
    pub hover_trajectory_enabled: bool,
    pub trajectory: TrajectoryStats,
    pub staged_proposal_strokes: BTreeMap<String, usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strokes: Option<Vec<RecordedStroke>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trajectory_zstd_base64: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RecordingConfigureParams {
    #[serde(default)]
    pub timelapse_enabled: Option<bool>,
    #[serde(default)]
    pub trajectory_enabled: Option<bool>,
    #[serde(default)]
    pub hover_trajectory_enabled: Option<bool>,
    #[serde(default)]
    pub timelapse_max_dim: Option<u32>,
    #[serde(default)]
    pub clear_timelapse: bool,
    #[serde(default)]
    pub clear_trajectory: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordingExportKind {
    TrajectoryJson,
    TrajectoryZstd,
    TrajectoryReplayFrame,
    TrajectoryVideo,
    TimelapsePngSequence,
    TimelapseVideo,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecordingExportParams {
    pub kind: RecordingExportKind,
    #[serde(default = "default_main_branch")]
    pub branch: String,
    #[serde(default)]
    pub output_path: Option<String>,
    #[serde(default)]
    pub max_dim: Option<u32>,
    #[serde(default)]
    pub target_seconds: Option<u32>,
    #[serde(default)]
    pub end_hold_secs: Option<f32>,
    #[serde(default)]
    pub fps: Option<u32>,
    #[serde(default)]
    pub progress: Option<f32>,
    #[serde(default)]
    pub paper_rgba: Option<[u8; 4]>,
    #[serde(default)]
    pub include_png_base64: bool,
    #[serde(default = "default_true")]
    pub show_cursor: bool,
    #[serde(default = "default_true")]
    pub include_hover: bool,
    #[serde(default = "default_true")]
    pub animate_fills: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecordingExportResult {
    pub kind: RecordingExportKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backend: Option<VideoEncoderBackend>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stroke_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<f32>,
    pub bytes_written: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_base64: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strokes: Option<Vec<RecordedStroke>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trajectory: Option<TrajectoryDocument>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub png_base64: Option<String>,
}

/// Import behavior when loading a `saier.trajectory.v1` JSON document.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordingImportMode {
    #[default]
    ReplayOnly,
    RedrawToCanvas,
}

/// Input parameters for `recording_import`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RecordingImportParams {
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub trajectory: Option<TrajectoryDocument>,
    #[serde(default = "default_main_branch")]
    pub branch: String,
    #[serde(default)]
    pub mode: RecordingImportMode,
    #[serde(default)]
    pub append: bool,
    #[serde(default)]
    pub resize_canvas: bool,
}

/// Result returned by `recording_import`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecordingImportResult {
    pub schema: String,
    pub mode: RecordingImportMode,
    pub imported_operations: usize,
    pub imported_strokes: usize,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub created_layer_ids: Vec<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit_id: Option<u64>,
    pub trajectory: TrajectoryStats,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectIoAction {
    Save,
    Load,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectIoParams {
    pub action: ProjectIoAction,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectIoResult {
    pub action: ProjectIoAction,
    pub path: String,
    pub canvas_size: (u32, u32),
    pub total_commits: usize,
    pub written_tiles: usize,
    pub timelapse_frames: usize,
    pub trajectory_strokes: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PointerMoveParams {
    #[serde(default = "default_main_branch")]
    pub branch: String,
    #[serde(default)]
    pub keypoints: Vec<[f32; 2]>,
    #[serde(default)]
    pub points: Option<Vec<StrokePointInput>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointerMoveResult {
    pub point_count: usize,
    pub recorded: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryStepParams {
    #[serde(default = "default_main_branch")]
    pub branch: String,
    #[serde(default = "default_one")]
    pub steps: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryStepResult {
    pub branch: String,
    pub commit_id: CommitId,
    pub applied_steps: usize,
    pub can_redo: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BatchOpInput {
    pub tool: String,
    #[serde(default)]
    pub arguments: serde_json::Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BatchExecuteParams {
    #[serde(default = "default_main_branch")]
    pub branch: String,
    #[serde(default)]
    pub label: Option<String>,
    pub operations: Vec<BatchOpInput>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BatchExecuteResult {
    pub branch: String,
    pub commit_id: Option<CommitId>,
    pub operation_count: usize,
    pub results: Vec<serde_json::Value>,
}
