use serde::{Deserialize, Serialize};

use saier_scene::{
    AdjustmentSpec, Affine2D, BlendMode, LayerPaperTexture, NodeId, Rect, RulerLayerSpec,
    SemanticMeta, TextLayerSpec, TileCoord, TileId, VectorStroke,
};

/// Monotonic identifier of a commit node in the History DAG.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CommitId(pub u64);

/// Origin of a committed command or macro transaction.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthorKind {
    Human,
    Agent { agent_id: String },
}

/// Optional semantic summary attached to a committed raster stroke.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StrokeMeta {
    pub brush_preset_id: String,
    pub point_count: usize,
    pub bounds: Rect,
}

/// Copy-on-write tile reference delta for O(1) undo/redo pointer swaps.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileDelta {
    pub coord: TileCoord,
    pub before: Option<TileId>,
    pub after: Option<TileId>,
}

/// Vector stroke mutation inside a `Vector` node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum VectorOp {
    AddStroke(VectorStroke),
    RemoveStroke { stroke_id: u64 },
    ReplaceStroke(VectorStroke),
}

/// Kind of node to create via [`TreeOp::CreateNode`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum NodeKind {
    Group,
    Raster,
    Vector,
    Adjustment(AdjustmentSpec),
    Text(TextLayerSpec),
    Ruler(RulerLayerSpec),
}

fn deserialize_double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Deserialize::deserialize(deserializer).map(Some)
}

/// Partial property update applied by [`TreeOp::SetNodeProps`].
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct NodePropsPatch {
    pub name: Option<String>,
    pub visible: Option<bool>,
    pub opacity: Option<f32>,
    pub blend_mode: Option<BlendMode>,
    pub clipping_mask: Option<bool>,
    pub lock_alpha: Option<bool>,
    pub transform: Option<Affine2D>,
    #[serde(default)]
    pub watercolor_fringe: Option<f32>,
    #[serde(default)]
    pub watercolor_fringe_radius: Option<f32>,
    #[serde(default)]
    pub locked: Option<bool>,
    #[serde(default)]
    pub selection_source: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_double_option"
    )]
    pub paper_texture: Option<Option<LayerPaperTexture>>,
}

/// Structural or property mutation on the scene tree.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TreeOp {
    CreateNode {
        id: NodeId,
        parent: NodeId,
        index: Option<usize>,
        name: String,
        kind: NodeKind,
        semantic: SemanticMeta,
    },
    DeleteNode {
        node_id: NodeId,
    },
    ReorderNode {
        node_id: NodeId,
        new_parent: NodeId,
        new_index: usize,
    },
    SetNodeProps {
        node_id: NodeId,
        patch: NodePropsPatch,
    },
    SetSemantic {
        node_id: NodeId,
        semantic: SemanticMeta,
    },
    SetLayerMask {
        node_id: NodeId,
        enabled: bool,
        clear_mask: bool,
        init_fill_tiles: Option<Vec<(TileCoord, TileId)>>,
    },
    SetAdjustmentSpec {
        node_id: NodeId,
        spec: AdjustmentSpec,
    },
    SetTextSpec {
        node_id: NodeId,
        spec: TextLayerSpec,
        tile_deltas: Vec<TileDelta>,
    },
    SetRulerSpec {
        node_id: NodeId,
        spec: RulerLayerSpec,
    },
}

/// Deterministic, serializable kernel state-transition command.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum KernelCommand {
    PatchRasterTiles {
        layer_id: NodeId,
        deltas: Vec<TileDelta>,
        source_meta: Option<StrokeMeta>,
    },
    PatchLayerMaskTiles {
        layer_id: NodeId,
        deltas: Vec<TileDelta>,
    },
    PatchLayerMediaTiles {
        layer_id: NodeId,
        deltas: Vec<TileDelta>,
    },
    MutateVectorStrokes {
        layer_id: NodeId,
        ops: Vec<VectorOp>,
        tile_deltas: Vec<TileDelta>,
    },
    MutateSceneTree(TreeOp),
    SetCanvasSize {
        width: u32,
        height: u32,
    },
    SetCanvasDpi {
        dpi: f32,
    },
    SetColorProfile {
        color_profile: saier_scene::ColorProfile,
    },
    SetImpastoLighting {
        lighting: saier_scene::ImpastoLighting,
    },
    SetPrintTemplate {
        template: Option<saier_scene::PrintTemplateSpec>,
    },
    Transaction {
        label: String,
        author: AuthorKind,
        commands: Vec<KernelCommand>,
    },
}
