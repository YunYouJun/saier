use serde::{Deserialize, Serialize};

use saier_brush::{PressureEnvelope, VectorEraseMode};
use saier_command::{CommitId, MergeStrategy, NodePropsPatch};
use saier_scene::{BlendMode, NodeId, RectU32, SemanticMeta, SemanticRole};

fn default_main_branch() -> String {
    "main".to_owned()
}

fn default_subdivisions() -> usize {
    12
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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VectorDrawStrokesParams {
    #[serde(default = "default_main_branch")]
    pub branch: String,
    pub layer_id: NodeId,
    pub brush_preset: String,
    #[serde(default = "default_brush_radius")]
    pub radius: f32,
    pub color: [f32; 4],
    pub keypoints: Vec<[f32; 2]>,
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
pub struct SmartFloodFillParams {
    #[serde(default = "default_main_branch")]
    pub branch: String,
    pub target_layer: NodeId,
    #[serde(default)]
    pub reference_layers: Vec<NodeId>,
    pub seed_points: Vec<[u32; 2]>,
    pub color: [f32; 4],
    #[serde(default = "default_tolerance")]
    pub tolerance: f32,
    #[serde(default)]
    pub close_gap_px: u32,
    #[serde(default)]
    pub expand_px: u32,
    #[serde(default)]
    pub roi: Option<RectU32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmartFloodFillResult {
    pub commit_id: CommitId,
    pub filled_pixel_count: usize,
    pub touched_tile_count: usize,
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
