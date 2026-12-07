use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use saier_3d::{
    build_builtin_scene, compute_perspective_guide, load_model_from_path, render_reference_view,
    BuiltinModelKind, MannequinPose, PerspectiveGuide, PosePreset, Render3DConfig, Scene3D,
    ShadingMode,
};
use saier_brush::{
    apply_smudge_dab, erase_vector_strokes_at, export_single_preset_package,
    parse_brush_package_json, rasterize_dab_into_tile, sample_brush_texture, touched_tiles_for_dab,
    BrushDab, BrushPreset, BrushTextureKind, CustomBrushTip, DabGenerator, SmudgeConfig,
    SmudgeState, Stabilizer, StrokePoint, StrokePredictor, VectorEraseMode,
};
use saier_command::{
    AuthorKind, DocumentStore, KernelCommand, LiveStrokeSession, NodeKind, NodePropsPatch,
    TileDelta, TreeOp, VectorOp,
};
use saier_gpu::{FrameTelemetry, PresentUniforms};
use saier_mcp::McpToolRouter;
use saier_scene::{
    blend_premul_pixel, composite_roi, f32_to_u16, linear_to_srgb_u8, smart_flood_fill,
    srgb_u8_to_linear, u16_to_f32, BlendMode, ColorGamut, ColorProfile, DocumentSnapshot,
    FloodFillParams, NodeContent, NodeId, RectU32, SelectionMask, SelectionOp, SemanticMeta,
    SemanticRole, TileBuffer, TileCoord, TileId, TileSource, TILE_SIZE,
};
use saier_storage::{export_psd_to_path, import_psd_from_path, SaierProjectDb};
use saier_timelapse::{TimelapseConfig, TimelapseRecorder, TrajectoryRecorder};

use crate::bridge::{
    configured_bridge_port, BridgeDecodedSync, BridgeExportSnapshot, BridgeServer,
};

use crate::i18n::{
    key_command_label, keymap_preset_label, plugin_action_description, plugin_action_label,
    plugin_description, plugin_name, texture_label, theme_display_name, tool_label, Locale,
};
use crate::keymap::{KeyCommand, KeymapPreset, KeymapRegistry};
use crate::plugin::{register_builtin_plugins, PluginHost, PluginManifest, PluginRegistry};
use crate::theme::{ThemeRegistry, ThemeSpec};

pub const CANVAS_W: u32 = 1024;
pub const CANVAS_H: u32 = 1024;
pub const THUMB_SIZE: u32 = 48;
pub const NAV_SIZE: u32 = 256;
pub const DEFAULT_PROJECT_PATH: &str = "saier-studio-project.saier";
pub const DEFAULT_PSD_PATH: &str = "saier-studio-export.psd";
pub const DEFAULT_BRUSH_PACKAGE_PATH: &str = "saier-custom-brush.saierbrush";

/// Interactive drawing and editing tools exposed by the Studio UI.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum ActiveTool {
    Pen,
    Pencil,
    Marker,
    Watercolor,
    Airbrush,
    Smudge,
    Eraser,
    FloodFill,
    VectorIntersectionEraser,
    Eyedropper,
    SelectRect,
    SelectLasso,
    MagicWand,
}

impl ActiveTool {
    pub const ALL: [Self; 13] = [
        Self::Pen,
        Self::Pencil,
        Self::Marker,
        Self::Watercolor,
        Self::Airbrush,
        Self::Smudge,
        Self::Eraser,
        Self::FloodFill,
        Self::VectorIntersectionEraser,
        Self::Eyedropper,
        Self::SelectRect,
        Self::SelectLasso,
        Self::MagicWand,
    ];

    #[must_use]
    pub const fn is_selection_tool(self) -> bool {
        matches!(self, Self::SelectRect | Self::SelectLasso | Self::MagicWand)
    }

    #[must_use]
    pub const fn label_zh(self) -> &'static str {
        match self {
            Self::Pen => "勾线笔",
            Self::Pencil => "铅笔",
            Self::Marker => "马克笔",
            Self::Watercolor => "水彩笔",
            Self::Airbrush => "喷枪",
            Self::Smudge => "涂抹",
            Self::Eraser => "橡皮",
            Self::FloodFill => "油漆桶",
            Self::VectorIntersectionEraser => "矢擦",
            Self::Eyedropper => "吸管",
            Self::SelectRect => "矩形选区",
            Self::SelectLasso => "套索",
            Self::MagicWand => "魔棒",
        }
    }

    #[must_use]
    pub const fn shortcut(self) -> &'static str {
        match self {
            Self::Pen => "B",
            Self::Pencil => "N",
            Self::Marker => "M",
            Self::Watercolor => "W",
            Self::Airbrush => "A",
            Self::Smudge => "S",
            Self::Eraser => "E",
            Self::FloodFill => "G",
            Self::VectorIntersectionEraser => "V",
            Self::Eyedropper => "I",
            Self::SelectRect => "U",
            Self::SelectLasso => "Q",
            Self::MagicWand => "F",
        }
    }

    #[must_use]
    pub const fn key_command(self) -> KeyCommand {
        match self {
            Self::Pen => KeyCommand::ToolPen,
            Self::Pencil => KeyCommand::ToolPencil,
            Self::Marker => KeyCommand::ToolMarker,
            Self::Watercolor => KeyCommand::ToolWatercolor,
            Self::Airbrush => KeyCommand::ToolAirbrush,
            Self::Smudge => KeyCommand::ToolSmudge,
            Self::Eraser => KeyCommand::ToolEraser,
            Self::FloodFill => KeyCommand::ToolFloodFill,
            Self::VectorIntersectionEraser => KeyCommand::ToolVectorEraser,
            Self::Eyedropper => KeyCommand::ToolEyedropper,
            Self::SelectRect => KeyCommand::ToolSelectRect,
            Self::SelectLasso => KeyCommand::ToolSelectLasso,
            Self::MagicWand => KeyCommand::ToolMagicWand,
        }
    }
}

/// On-demand Procreate-style popover card currently open in the HUD.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum ActivePopover {
    #[default]
    None,
    Brush,
    Color,
    Layers,
    Actions,
    PluginsAndKeys,
    Reference3D,
}

/// Active tab inside the 3D Reference & Blender Bridge popover.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum Reference3DTab {
    #[default]
    BlenderBridge,
    Models3D,
}

/// Screen-projected 1/2/3-point perspective overlay derived from Blender or 3D Studio camera.
#[derive(Clone, Debug, Default)]
pub struct PerspectiveOverlayViewModel {
    pub enabled: bool,
    pub available: bool,
    pub opacity: f32,
    pub point_count: u8,
    pub focal_length_mm: f32,
    pub source_label: String,
    pub horizon_screen: Option<([f32; 2], [f32; 2])>,
    pub vanishing_points_screen: Vec<(char, [f32; 2], bool)>,
    pub rays_screen: Vec<(char, [f32; 2], [f32; 2])>,
}

/// Live Blender 5.2 LTS loopback bridge status exposed to UI.
#[derive(Clone, Debug)]
pub struct BlenderBridgeViewModel {
    pub running: bool,
    pub port: u16,
    pub sync_count: u64,
    pub last_scene: Option<String>,
    pub last_blender_version: Option<String>,
    pub active_pass_layers: usize,
    pub status_note: String,
}

/// Built-in 3D scene/mannequin studio state exposed to UI.
#[derive(Clone, Debug)]
pub struct Reference3DViewModel {
    pub tab: Reference3DTab,
    pub builtin_kind: BuiltinModelKind,
    pub external_model_name: Option<String>,
    pub humanoid_bones_count: usize,
    pub shading: ShadingMode,
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub distance: f32,
    pub focal_length_mm: f32,
    pub light_azimuth_deg: f32,
    pub light_elevation_deg: f32,
    pub show_ground_grid: bool,
    pub live_canvas_sync: bool,
    pub pose: MannequinPose,
    pub triangle_count: usize,
    pub has_canvas_layer: bool,
}

/// Pure UI projection of a single layer row.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerItemView {
    pub id: NodeId,
    pub name: String,
    pub kind_label: &'static str,
    pub is_group: bool,
    pub role: SemanticRole,
    pub visible: bool,
    pub opacity: f32,
    pub blend_mode: BlendMode,
    pub clipping_mask: bool,
    pub lock_alpha: bool,
    pub is_active: bool,
    pub tile_count: usize,
}

/// Pure read-only UI ViewModel consumed by any thin frontend skin (`egui`, `GPUI`, etc.).
#[derive(Clone, Debug)]
pub struct StudioViewModel {
    pub locale: Locale,
    pub fps: f64,
    pub p95_frame_ms: f64,
    pub tool: ActiveTool,
    pub brush_radius: f32,
    pub brush_opacity: f32,
    pub brush_hardness: f32,
    pub brush_texture: BrushTextureKind,
    pub brush_texture_strength: f32,
    pub brush_roundness: f32,
    pub brush_rotation: f32,
    pub brush_angle_follow: bool,
    pub brush_scatter: f32,
    pub brush_size_jitter: f32,
    pub brush_angle_jitter: f32,
    pub custom_presets: Vec<(String, String)>,
    pub active_custom_preset_id: Option<String>,
    pub stabilizer_strength: f32,
    pub stabilizer_level: u8,
    pub stabilizer_label: String,
    pub stabilizer_guide_screen: Option<([f32; 2], [f32; 2])>,
    pub watercolor_dilution: f32,
    pub watercolor_persistence: f32,
    pub color: [f32; 4],
    pub secondary_color: [f32; 4],
    pub transparent_erase_mode: bool,
    pub recent_colors: Vec<[f32; 4]>,
    pub zoom: f32,
    pub rotation_rad: f32,
    pub flip_h: bool,
    pub show_grid: bool,
    pub dark_theme: bool,
    pub immersive_mode: bool,
    pub show_left_dock: bool,
    pub show_right_dock: bool,
    pub show_layers_panel: bool,
    pub active_popover: ActivePopover,
    pub timelapse_frames: usize,
    pub timelapse_bytes: usize,
    pub trajectory_strokes: usize,
    pub trajectory_compressed_bytes: usize,
    pub replay_mode: bool,
    pub replay_progress: f32,
    pub replay_playing: bool,
    pub active_proposal_id: Option<String>,
    pub proposal_opacity: f32,
    pub proposal_split_mode: bool,
    pub proposal_split_x: f32,
    pub layers: Vec<LayerItemView>,
    pub active_layer: Option<LayerItemView>,
    pub status_message: String,
    pub cursor_screen_pos: Option<[f32; 2]>,
    pub cursor_doc_pos: Option<[f32; 2]>,
    pub eyedropper_loupe: Option<([f32; 2], [f32; 4])>,
    pub canvas_bounds_screen: [f32; 4],
    pub selection_op: SelectionOp,
    pub has_selection: bool,
    pub selection_bounds: Option<RectU32>,
    pub selection_segments_screen: Vec<([f32; 2], [f32; 2])>,
    pub active_rect_preview_screen: Option<[[f32; 2]; 4]>,
    pub active_lasso_preview_screen: Vec<[f32; 2]>,
    pub free_transform_active: bool,
    pub transform_corners_screen: Option<[[f32; 2]; 4]>,
    pub transform_rotate_knob_screen: Option<[f32; 2]>,
    pub transform_summary: Option<String>,
    pub active_theme: ThemeSpec,
    pub available_themes: Vec<(String, String, bool)>,
    pub keymap_preset: KeymapPreset,
    pub keymap_bindings: Vec<(String, String)>,
    pub tool_shortcuts: Vec<(ActiveTool, String)>,
    pub plugins: Vec<(PluginManifest, bool)>,
    pub perspective_overlay: PerspectiveOverlayViewModel,
    pub blender_bridge: BlenderBridgeViewModel,
    pub ref3d: Reference3DViewModel,
}

impl StudioViewModel {
    #[must_use]
    pub fn tool_shortcut(&self, tool: ActiveTool) -> &str {
        self.tool_shortcuts
            .iter()
            .find(|(t, _)| *t == tool)
            .map_or(tool.shortcut(), |(_, s)| s.as_str())
    }
}

/// UI-agnostic intent dispatched from any frontend skin back to [`StudioController`].
#[derive(Clone, Debug)]
pub enum StudioAction {
    SelectTool(ActiveTool),
    SetRadius(f32),
    SetOpacity(f32),
    SetHardness(f32),
    SetBrushTexture(BrushTextureKind),
    SetBrushTextureStrength(f32),
    SetBrushRoundness(f32),
    SetBrushRotation(f32),
    SetBrushAngleFollow(bool),
    SetBrushScatter(f32),
    SetBrushSizeJitter(f32),
    SetBrushAngleJitter(f32),
    SaveCustomBrushPreset,
    SelectCustomBrushPreset(String),
    ExportBrushPackage,
    ImportBrushPackage,
    SetStabilizer(f32),
    SetStabilizerLevel(u8),
    SetWatercolorDilution(f32),
    SetWatercolorPersistence(f32),
    SetColor([f32; 4]),
    SetSecondaryColor([f32; 4]),
    SwapColors,
    ToggleTransparentColor,
    PickColorAtScreen(f32, f32),
    Undo,
    Redo,
    ResetView,
    ZoomBy(f32),
    ToggleFlipHorizontal,
    RotateBy(f32),
    SetRotation(f32),
    ResetRotation,
    ToggleGrid,
    ToggleTheme,
    SelectTheme(String),
    SetLocale(Locale),
    ToggleLocale,
    ToggleImmersive,
    ToggleLeftDock,
    ToggleRightDock,
    ToggleLayersPanel,
    TogglePopover(ActivePopover),
    ClosePopovers,
    PanToDocPoint(f32, f32),
    SaveProject,
    LoadProject,
    ExportPsd,
    ImportPsd,
    ExportTimelapse,
    ExportTimelapseMp430s,
    ExportTrajectoryMp4,
    ToggleReplayMode,
    ToggleReplayPlaying,
    SetReplayProgress(f32),
    SetSelectionOp(SelectionOp),
    SelectAll,
    Deselect,
    InvertSelection,
    BeginFreeTransform,
    CommitFreeTransform,
    CancelFreeTransform,
    TransformNudge {
        dx: f32,
        dy: f32,
    },
    TransformRotateBy(f32),
    TransformScaleBy(f32),
    SetKeymapPreset(KeymapPreset),
    ExecuteKeyCommand(KeyCommand),
    RunPluginAction {
        plugin_id: String,
        action_id: String,
    },
    TogglePluginEnabled(String),
    TriggerDemoAiProposal,
    ProposalSetOpacity(f32),
    ProposalSetSplitMode(bool),
    ProposalSetSplitX(f32),
    ProposalAccept,
    ProposalFork,
    ProposalReject,
    AddRasterLayer,
    AddVectorLayer,
    AddGroupLayer,
    DeleteLayer(NodeId),
    MoveLayerUp(NodeId),
    MoveLayerDown(NodeId),
    ClearLayer(NodeId),
    MergeLayerDown(NodeId),
    SelectLayer(NodeId),
    SetLayerVisible(NodeId, bool),
    SetLayerClipping(NodeId, bool),
    SetLayerLockAlpha(NodeId, bool),
    SetLayerBlendMode(NodeId, BlendMode),
    SetLayerOpacity(NodeId, f32),
    SetLayerRole(NodeId, SemanticRole),
    ToggleBridgeServer,
    FreezeBlenderLayers,
    ClearBlenderLayers,
    TogglePerspectiveGuide,
    SetPerspectiveGuideOpacity(f32),
    SetRef3DTab(Reference3DTab),
    SelectBuiltin3DModel(BuiltinModelKind),
    LoadExternal3DModel(String),
    SetRef3DShading(ShadingMode),
    OrbitRef3D {
        dyaw_rad: f32,
        dpitch_rad: f32,
    },
    SetRef3DDistance(f32),
    SetRef3DFocalLength(f32),
    SetRef3DLight {
        azimuth_deg: f32,
        elevation_deg: f32,
    },
    ToggleRef3DGroundGrid,
    ToggleRef3DLiveCanvas,
    ApplyMannequinPosePreset(PosePreset),
    SetMannequinPose(MannequinPose),
    SyncRef3DToCanvas,
    BakeRef3DLineArtLayer,
    ResetRef3DCamera,
}

#[derive(Clone, Debug)]
enum SelectionDragState {
    Rect { start: [f32; 2], current: [f32; 2] },
    Lasso { points: Vec<[f32; 2]> },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum TransformDragKind {
    Move,
    Corner(usize),
    Rotate,
}

#[derive(Clone, Debug)]
struct TransformDragState {
    kind: TransformDragKind,
    start_doc: [f32; 2],
    start_tx: f32,
    start_ty: f32,
    start_sx: f32,
    start_sy: f32,
    start_rot: f32,
    start_pointer_angle: f32,
    start_pointer_dist: f32,
}

#[derive(Clone, Debug)]
struct FreeTransformSession {
    layer_id: NodeId,
    orig_bounds: RectU32,
    source_rgba: Vec<u16>,
    base_tiles_without_lifted: HashMap<TileCoord, TileBuffer>,
    tx: f32,
    ty: f32,
    scale_x: f32,
    scale_y: f32,
    rotation_rad: f32,
    drag: Option<TransformDragState>,
}

impl FreeTransformSession {
    fn orig_center(&self) -> [f32; 2] {
        [
            self.orig_bounds.x as f32 + self.orig_bounds.width as f32 * 0.5,
            self.orig_bounds.y as f32 + self.orig_bounds.height as f32 * 0.5,
        ]
    }

    fn current_center(&self) -> [f32; 2] {
        let c = self.orig_center();
        [c[0] + self.tx, c[1] + self.ty]
    }

    fn local_to_doc(&self, lx: f32, ly: f32) -> [f32; 2] {
        let sx = lx * self.scale_x;
        let sy = ly * self.scale_y;
        let (s, c) = self.rotation_rad.sin_cos();
        let center = self.current_center();
        [center[0] + sx * c - sy * s, center[1] + sx * s + sy * c]
    }

    fn doc_to_source_uv(&self, dx: f32, dy: f32) -> [f32; 2] {
        let center = self.current_center();
        let vx = dx - center[0];
        let vy = dy - center[1];
        let (s, c) = self.rotation_rad.sin_cos();
        let rx = vx * c + vy * s;
        let ry = -vx * s + vy * c;
        let sx = if self.scale_x.abs() > 1e-3 {
            rx / self.scale_x
        } else {
            rx
        };
        let sy = if self.scale_y.abs() > 1e-3 {
            ry / self.scale_y
        } else {
            ry
        };
        [
            sx + self.orig_bounds.width as f32 * 0.5,
            sy + self.orig_bounds.height as f32 * 0.5,
        ]
    }

    fn corners_doc(&self) -> [[f32; 2]; 4] {
        let hw = self.orig_bounds.width as f32 * 0.5;
        let hh = self.orig_bounds.height as f32 * 0.5;
        [
            self.local_to_doc(-hw, -hh),
            self.local_to_doc(hw, -hh),
            self.local_to_doc(hw, hh),
            self.local_to_doc(-hw, hh),
        ]
    }

    fn rotate_knob_doc(&self) -> [f32; 2] {
        let hh = self.orig_bounds.height as f32 * 0.5;
        self.local_to_doc(
            0.0,
            -(hh * self.scale_y.abs() + 26.0) / self.scale_y.abs().max(0.1),
        )
    }

    fn sample_bilinear_linear(&self, u: f32, v: f32) -> [f32; 4] {
        let w = self.orig_bounds.width as i32;
        let h = self.orig_bounds.height as i32;
        let fx = u - 0.5;
        let fy = v - 0.5;
        if fx < -0.5 || fy < -0.5 || fx >= w as f32 - 0.5 || fy >= h as f32 - 0.5 {
            return [0.0; 4];
        }
        let x0 = fx.floor() as i32;
        let y0 = fy.floor() as i32;
        let tx = (fx - x0 as f32).clamp(0.0, 1.0);
        let ty = (fy - y0 as f32).clamp(0.0, 1.0);

        let fetch = |px: i32, py: i32| -> [f32; 4] {
            if px < 0 || py < 0 || px >= w || py >= h {
                return [0.0; 4];
            }
            let idx = ((py as usize) * (w as usize) + (px as usize)) * 4;
            [
                u16_to_f32(self.source_rgba[idx]),
                u16_to_f32(self.source_rgba[idx + 1]),
                u16_to_f32(self.source_rgba[idx + 2]),
                u16_to_f32(self.source_rgba[idx + 3]),
            ]
        };

        let p00 = fetch(x0, y0);
        let p10 = fetch(x0 + 1, y0);
        let p01 = fetch(x0, y0 + 1);
        let p11 = fetch(x0 + 1, y0 + 1);
        let mut out = [0.0_f32; 4];
        for c in 0..4 {
            let top = p00[c] + (p10[c] - p00[c]) * tx;
            let bot = p01[c] + (p11[c] - p01[c]) * tx;
            out[c] = (top + (bot - top) * ty).clamp(0.0, 1.0);
        }
        out
    }

    fn transformed_bounds_doc(&self) -> (i32, i32, i32, i32) {
        let corners = self.corners_doc();
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for c in corners {
            min_x = min_x.min(c[0]);
            min_y = min_y.min(c[1]);
            max_x = max_x.max(c[0]);
            max_y = max_y.max(c[1]);
        }
        (
            (min_x.floor() as i32 - 2).clamp(0, CANVAS_W as i32 - 1),
            (min_y.floor() as i32 - 2).clamp(0, CANVAS_H as i32 - 1),
            (max_x.ceil() as i32 + 2).clamp(0, CANVAS_W as i32 - 1),
            (max_y.ceil() as i32 + 2).clamp(0, CANVAS_H as i32 - 1),
        )
    }
}

struct OverrideTileSource<'a> {
    base: &'a dyn TileSource,
    overrides: HashMap<TileId, Arc<TileBuffer>>,
}

impl TileSource for OverrideTileSource<'_> {
    fn get_tile(&self, id: TileId) -> Option<&Arc<TileBuffer>> {
        if let Some(buf) = self.overrides.get(&id) {
            return Some(buf);
        }
        self.base.get_tile(id)
    }
}

/// Framework-agnostic headless controller driving `Saier Studio`.
pub struct StudioController {
    router: McpToolRouter,
    timelapse: Arc<TimelapseRecorder>,
    trajectory: TrajectoryRecorder,
    active_stroke_points: Vec<StrokePoint>,
    replay_mode: bool,
    replay_progress: f32,
    replay_playing: bool,
    active_layer: NodeId,
    tool: ActiveTool,
    brush_radius: f32,
    brush_opacity: f32,
    brush_hardness: f32,
    brush_texture: BrushTextureKind,
    brush_texture_strength: f32,
    brush_roundness: f32,
    brush_rotation: f32,
    brush_angle_follow: bool,
    brush_scatter: f32,
    brush_size_jitter: f32,
    brush_angle_jitter: f32,
    active_tip_id: String,
    custom_presets: Vec<BrushPreset>,
    custom_tips: HashMap<String, CustomBrushTip>,
    active_custom_preset_id: Option<String>,
    stabilizer_strength: f32,
    stabilizer_level: u8,
    watercolor_dilution: f32,
    watercolor_persistence: f32,
    color: [f32; 4],
    secondary_color: [f32; 4],
    transparent_erase_mode: bool,
    recent_colors: Vec<[f32; 4]>,
    pan: [f32; 2],
    zoom: f32,
    rotation_rad: f32,
    flip_h: bool,
    show_grid: bool,
    dark_theme: bool,
    immersive_mode: bool,
    show_left_dock: bool,
    show_right_dock: bool,
    active_popover: ActivePopover,
    cursor_screen_pos: Option<[f32; 2]>,
    eyedropper_loupe: Option<([f32; 2], [f32; 4])>,
    pen_pressure: f32,
    drawing_active: bool,
    live_session: Option<LiveStrokeSession>,
    smudge_tiles: HashMap<TileCoord, TileBuffer>,
    smudge_state: SmudgeState,
    smudge_dirty: bool,
    stabilizer: Stabilizer,
    predictor: StrokePredictor,
    dab_gen: DabGenerator,
    stroke_points_count: usize,
    last_doc_pos: Option<[f32; 2]>,
    last_stroke_end_doc: Option<[f32; 2]>,
    overlay_rgba: Vec<u8>,
    pub overlay_dirty: bool,
    pub committed_dirty: bool,
    pub proposal_dirty: bool,
    layer_thumbnails: HashMap<NodeId, Vec<u8>>,
    thumbnails_revision: u64,
    navigator_rgba: Vec<u8>,
    navigator_revision: u64,
    active_proposal_id: Option<String>,
    proposal_opacity: f32,
    proposal_split_mode: bool,
    proposal_split_x: f32,
    selection: SelectionMask,
    selection_op: SelectionOp,
    selection_contours_doc: Vec<([f32; 2], [f32; 2])>,
    active_selection_drag: Option<SelectionDragState>,
    free_transform: Option<FreeTransformSession>,
    themes: ThemeRegistry,
    keymap: KeymapRegistry,
    plugins: PluginRegistry,
    locale: Locale,
    status_message: String,
    pub telemetry: FrameTelemetry,
    bridge_export_cache: Arc<Mutex<BridgeExportSnapshot>>,
    bridge_server: Option<BridgeServer>,
    bridge_last_error: Option<String>,
    bridge_last_blender_version: Option<String>,
    bridge_slot_layers: HashMap<String, NodeId>,
    perspective_enabled: bool,
    perspective_opacity: f32,
    perspective_source_label: String,
    perspective_guide: Option<PerspectiveGuide>,
    ref3d_tab: Reference3DTab,
    ref3d_builtin_kind: BuiltinModelKind,
    ref3d_external_scene: Option<Scene3D>,
    ref3d_scene_cache: Scene3D,
    ref3d_pose: MannequinPose,
    ref3d_config: Render3DConfig,
    ref3d_live_canvas_sync: bool,
    ref3d_preview_rgba: Vec<u8>,
    ref3d_preview_rev: u64,
}

impl Default for StudioController {
    fn default() -> Self {
        Self::new()
    }
}

impl StudioController {
    #[must_use]
    pub fn new() -> Self {
        Self::new_with_locale(Locale::detect_system())
    }

    #[must_use]
    pub fn new_with_locale(locale: Locale) -> Self {
        let mut store = DocumentStore::new(
            CANVAS_W,
            CANVAS_H,
            ColorProfile::LinearRgba16 {
                gamut: ColorGamut::DisplayP3,
            },
        );
        let timelapse = Arc::new(TimelapseRecorder::start(TimelapseConfig {
            target_max_dim: 1024,
            record_branch: "main".to_owned(),
            queue_capacity: 64,
        }));
        store.add_observer(timelapse.clone());

        let paper_layer = store.alloc_node_id();
        let base_layer = store.alloc_node_id();
        let line_layer = store.alloc_node_id();

        // Populate warm white paper background tiles so artists start on a clean paper surface.
        let mut paper_buf = TileBuffer::new_empty();
        for y in 0..TILE_SIZE {
            for x in 0..TILE_SIZE {
                paper_buf.blend_pixel_over(x, y, [0.985, 0.98, 0.968, 1.0], false);
            }
        }
        let paper_tid = store.pool_mut().insert(paper_buf);
        let mut paper_deltas = Vec::new();
        if let Some(tid) = paper_tid {
            let tiles_x = CANVAS_W.div_ceil(TILE_SIZE) as i32;
            let tiles_y = CANVAS_H.div_ceil(TILE_SIZE) as i32;
            for ty in 0..tiles_y {
                for tx in 0..tiles_x {
                    paper_deltas.push(TileDelta {
                        coord: TileCoord { x: tx, y: ty },
                        before: None,
                        after: Some(tid),
                    });
                }
            }
        }

        let _ = store.commit(
            "main",
            "Initialize default canvas",
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: "Initialize default canvas".to_owned(),
                author: AuthorKind::Human,
                commands: vec![
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: paper_layer,
                        parent: NodeId(0),
                        index: None,
                        name: locale.pick("纸张底色", "Paper").to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta {
                            role: SemanticRole::Background,
                            ..Default::default()
                        },
                    }),
                    KernelCommand::PatchRasterTiles {
                        layer_id: paper_layer,
                        deltas: paper_deltas,
                        source_meta: None,
                    },
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: base_layer,
                        parent: NodeId(0),
                        index: None,
                        name: locale.pick("底色", "Base Color").to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta {
                            role: SemanticRole::BaseColor,
                            ..Default::default()
                        },
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: line_layer,
                        parent: NodeId(0),
                        index: None,
                        name: locale.pick("线稿", "Line Art").to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta {
                            role: SemanticRole::LineArt,
                            ..Default::default()
                        },
                    }),
                ],
            },
        );

        let default_pose = MannequinPose::default();
        let default_scene = build_builtin_scene(BuiltinModelKind::Mannequin, &default_pose);

        let mut ctrl = Self {
            router: McpToolRouter::new(store),
            timelapse,
            trajectory: TrajectoryRecorder::new(),
            active_stroke_points: Vec::with_capacity(256),
            replay_mode: false,
            replay_progress: 1.0,
            replay_playing: false,
            active_layer: line_layer,
            tool: ActiveTool::Pen,
            brush_radius: 6.0,
            brush_opacity: 1.0,
            brush_hardness: 0.9,
            brush_texture: BrushTextureKind::None,
            brush_texture_strength: 0.45,
            brush_roundness: 1.0,
            brush_rotation: 0.0,
            brush_angle_follow: false,
            brush_scatter: 0.0,
            brush_size_jitter: 0.0,
            brush_angle_jitter: 0.0,
            active_tip_id: "round-hard".to_owned(),
            custom_presets: Vec::new(),
            custom_tips: HashMap::new(),
            active_custom_preset_id: None,
            stabilizer_strength: 5.0 / 15.0,
            stabilizer_level: 5,
            watercolor_dilution: 0.35,
            watercolor_persistence: 0.78,
            color: [0.10, 0.12, 0.18, 1.0],
            secondary_color: [0.98, 0.98, 0.98, 1.0],
            transparent_erase_mode: false,
            recent_colors: vec![
                [0.10, 0.12, 0.18, 1.0],
                [0.145, 0.388, 0.922, 1.0],
                [0.024, 0.714, 0.831, 1.0],
                [0.133, 0.773, 0.369, 1.0],
                [1.0, 0.42, 0.29, 1.0],
                [0.925, 0.282, 0.60, 1.0],
            ],
            pan: [240.0, 70.0],
            zoom: 0.72,
            rotation_rad: 0.0,
            flip_h: false,
            show_grid: false,
            dark_theme: true,
            immersive_mode: false,
            show_left_dock: true,
            show_right_dock: true,
            active_popover: ActivePopover::None,
            cursor_screen_pos: None,
            eyedropper_loupe: None,
            pen_pressure: 1.0,
            drawing_active: false,
            live_session: None,
            smudge_tiles: HashMap::new(),
            smudge_state: SmudgeState::new(),
            smudge_dirty: false,
            stabilizer: Stabilizer::from_sai2_level(5),
            predictor: StrokePredictor::new(),
            dab_gen: DabGenerator::new(),
            stroke_points_count: 0,
            last_doc_pos: None,
            last_stroke_end_doc: None,
            overlay_rgba: vec![0u8; (CANVAS_W * CANVAS_H * 4) as usize],
            overlay_dirty: false,
            committed_dirty: true,
            proposal_dirty: false,
            layer_thumbnails: HashMap::new(),
            thumbnails_revision: 0,
            navigator_rgba: vec![250u8; (NAV_SIZE * NAV_SIZE * 4) as usize],
            navigator_revision: 0,
            active_proposal_id: None,
            proposal_opacity: 0.7,
            proposal_split_mode: false,
            proposal_split_x: 0.5,
            selection: SelectionMask::new_empty(CANVAS_W, CANVAS_H),
            selection_op: SelectionOp::Replace,
            selection_contours_doc: Vec::new(),
            active_selection_drag: None,
            free_transform: None,
            themes: {
                let mut reg = ThemeRegistry::new();
                reg.load_from_dir("themes");
                reg
            },
            keymap: KeymapRegistry::default(),
            plugins: PluginRegistry::new(),
            locale,
            status_message: locale
                .pick("就绪 · 压感笔/鼠标作画", "Ready · Pen or Mouse to Paint")
                .to_owned(),
            telemetry: FrameTelemetry::default(),
            bridge_export_cache: Arc::new(Mutex::new(BridgeExportSnapshot::empty(
                CANVAS_W, CANVAS_H,
            ))),
            bridge_server: None,
            bridge_last_error: None,
            bridge_last_blender_version: None,
            bridge_slot_layers: HashMap::new(),
            perspective_enabled: true,
            perspective_opacity: 0.55,
            perspective_source_label: String::new(),
            perspective_guide: None,
            ref3d_tab: Reference3DTab::BlenderBridge,
            ref3d_builtin_kind: BuiltinModelKind::Mannequin,
            ref3d_external_scene: None,
            ref3d_scene_cache: default_scene,
            ref3d_pose: default_pose,
            ref3d_config: Render3DConfig::default(),
            ref3d_live_canvas_sync: false,
            ref3d_preview_rgba: vec![0u8; 256 * 256 * 4],
            ref3d_preview_rev: 0,
        };
        register_builtin_plugins(&mut ctrl.plugins, &mut ctrl.themes);
        ctrl.dark_theme = ctrl.themes.active().is_dark;
        ctrl.center_canvas(1440.0, 900.0);
        ctrl.refresh_layer_thumbnails();
        ctrl.refresh_navigator_thumbnail();
        ctrl.refresh_bridge_export_cache();
        ctrl.render_ref3d_preview();
        ctrl
    }

    /// Fits and centers the document cleanly inside the visible central workspace between PC docks.
    pub fn center_canvas(&mut self, viewport_w: f32, viewport_h: f32) {
        let left_inset = if self.immersive_mode {
            0.0
        } else if self.show_left_dock {
            294.0
        } else {
            46.0
        };
        let right_inset = if self.immersive_mode {
            0.0
        } else if self.show_right_dock {
            278.0
        } else {
            0.0
        };
        let top_inset = if self.immersive_mode { 0.0 } else { 42.0 };
        let bottom_inset = if self.immersive_mode { 0.0 } else { 26.0 };

        let avail_w = (viewport_w - left_inset - right_inset - 40.0).max(200.0);
        let avail_h = (viewport_h - top_inset - bottom_inset - 40.0).max(200.0);
        let fit = (avail_w / (CANVAS_W as f32))
            .min(avail_h / (CANVAS_H as f32))
            .clamp(0.18, 1.5);
        let center_x = left_inset + (viewport_w - left_inset - right_inset) * 0.5;
        let center_y = top_inset + (viewport_h - top_inset - bottom_inset) * 0.5;

        self.zoom = fit;
        self.pan[0] = center_x - (CANVAS_W as f32) * fit * 0.5;
        self.pan[1] = center_y - (CANVAS_H as f32) * fit * 0.5;
    }

    pub fn set_cursor_pos(&mut self, pos: Option<[f32; 2]>) {
        self.cursor_screen_pos = pos;
    }

    pub fn set_pen_pressure(&mut self, pressure: f32) {
        self.pen_pressure = pressure.clamp(0.05, 1.0);
    }

    #[must_use]
    pub const fn pen_pressure(&self) -> f32 {
        self.pen_pressure
    }

    #[must_use]
    pub const fn is_drawing(&self) -> bool {
        self.drawing_active
    }

    pub fn pan_by(&mut self, dx: f32, dy: f32) {
        self.pan[0] += dx;
        self.pan[1] += dy;
    }

    pub fn zoom_at(&mut self, screen_x: f32, screen_y: f32, factor: f32) {
        let [doc_x, doc_y] = self.screen_to_doc(screen_x, screen_y);
        let new_zoom = (self.zoom * factor).clamp(0.15, 8.0);
        let cx = (CANVAS_W as f32) * 0.5;
        let cy = (CANVAS_H as f32) * 0.5;
        let mut fx = doc_x - cx;
        let fy = doc_y - cy;
        if self.flip_h {
            fx = -fx;
        }
        let (s, c) = self.rotation_rad.sin_cos();
        let rx = fx * c - fy * s;
        let ry = fx * s + fy * c;
        self.zoom = new_zoom;
        self.pan[0] = screen_x - (cx + rx) * new_zoom;
        self.pan[1] = screen_y - (cy + ry) * new_zoom;
    }

    pub fn set_eyedropper_loupe(&mut self, loupe: Option<([f32; 2], [f32; 4])>) {
        self.eyedropper_loupe = loupe;
    }

    /// Samples the flattened sRGB `[0..1; 4]` pixel color at screen coordinate `(sx, sy)`.
    #[must_use]
    pub fn sample_color_at_screen(&self, sx: f32, sy: f32) -> Option<[f32; 4]> {
        let [dx, dy] = self.screen_to_doc(sx, sy);
        if dx < 0.0 || dy < 0.0 || dx >= CANVAS_W as f32 || dy >= CANVAS_H as f32 {
            return None;
        }
        let snap = self.router.store().snapshot("main").ok()?;
        let rgba = composite_roi(
            &snap,
            self.router.store().pool(),
            RectU32::new(dx as u32, dy as u32, 1, 1),
        );
        if rgba.len() < 4 {
            return None;
        }
        let a = f32::from(rgba[3]) / 255.0;
        if a <= 1e-4 {
            return Some([1.0, 1.0, 1.0, 1.0]);
        }
        Some([
            f32::from(rgba[0]) / 255.0,
            f32::from(rgba[1]) / 255.0,
            f32::from(rgba[2]) / 255.0,
            1.0,
        ])
    }

    /// Rebuilds compact `48x48` sRGB layer thumbnails for the Layers popover.
    pub fn refresh_layer_thumbnails(&mut self) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let pool = self.router.store().pool();
        let mut next = HashMap::new();
        let px_count = (THUMB_SIZE as usize) * (THUMB_SIZE as usize);

        for (&nid, node) in snap.nodes.iter() {
            if nid == snap.root_id {
                continue;
            }
            let Some(tiles) = node.tiles() else {
                continue;
            };
            let mut rgba = vec![0u8; px_count * 4];
            if !tiles.is_empty() {
                for ty_i in 0..THUMB_SIZE {
                    let doc_y = ((ty_i * CANVAS_H + CANVAS_H / (2 * THUMB_SIZE)) / THUMB_SIZE)
                        .min(CANVAS_H - 1) as i32;
                    for tx_i in 0..THUMB_SIZE {
                        let doc_x = ((tx_i * CANVAS_W + CANVAS_W / (2 * THUMB_SIZE)) / THUMB_SIZE)
                            .min(CANVAS_W - 1) as i32;
                        let coord = TileCoord::from_pixel(doc_x, doc_y);
                        let Some(tid) = tiles.get(&coord) else {
                            continue;
                        };
                        let Some(tile) = pool.get(*tid) else {
                            continue;
                        };
                        let (ox, oy) = coord.pixel_origin();
                        let raw = tile.get_pixel((doc_x - ox) as u32, (doc_y - oy) as u32);
                        let a = u16_to_f32(raw[3]).clamp(0.0, 1.0);
                        if a > 1e-4 {
                            let idx = ((ty_i * THUMB_SIZE + tx_i) as usize) * 4;
                            rgba[idx] = linear_to_srgb_u8(u16_to_f32(raw[0]) / a);
                            rgba[idx + 1] = linear_to_srgb_u8(u16_to_f32(raw[1]) / a);
                            rgba[idx + 2] = linear_to_srgb_u8(u16_to_f32(raw[2]) / a);
                            rgba[idx + 3] = (a * 255.0).round() as u8;
                        }
                    }
                }
            }
            next.insert(nid, rgba);
        }

        self.layer_thumbnails = next;
        self.thumbnails_revision = self.thumbnails_revision.wrapping_add(1);
    }

    #[must_use]
    pub fn layer_thumbnail_rgba(&self, id: NodeId) -> Option<&[u8]> {
        self.layer_thumbnails.get(&id).map(Vec::as_slice)
    }

    #[must_use]
    pub const fn thumbnails_revision(&self) -> u64 {
        self.thumbnails_revision
    }

    /// Rebuilds the `128x128` flattened Navigator preview thumbnail from the active canvas.
    pub fn refresh_navigator_thumbnail(&mut self) {
        let Some(full) = self.composite_committed_rgba() else {
            return;
        };
        let mut nav = vec![0u8; (NAV_SIZE as usize) * (NAV_SIZE as usize) * 4];
        for ny in 0..NAV_SIZE {
            let sy = ((ny * CANVAS_H + CANVAS_H / (2 * NAV_SIZE)) / NAV_SIZE).min(CANVAS_H - 1);
            for nx in 0..NAV_SIZE {
                let sx = ((nx * CANVAS_W + CANVAS_W / (2 * NAV_SIZE)) / NAV_SIZE).min(CANVAS_W - 1);
                let src_idx = ((sy * CANVAS_W + sx) as usize) * 4;
                let dst_idx = ((ny * NAV_SIZE + nx) as usize) * 4;
                nav[dst_idx..dst_idx + 4].copy_from_slice(&full[src_idx..src_idx + 4]);
            }
        }
        self.navigator_rgba = nav;
        self.navigator_revision = self.navigator_revision.wrapping_add(1);
    }

    #[must_use]
    pub fn navigator_rgba(&self) -> &[u8] {
        &self.navigator_rgba
    }

    #[must_use]
    pub const fn navigator_revision(&self) -> u64 {
        self.navigator_revision
    }

    #[must_use]
    pub fn overlay_rgba(&self) -> &[u8] {
        &self.overlay_rgba
    }

    /// Advances trajectory replay animation while playing.
    pub fn tick_replay(&mut self, dt_secs: f32) {
        if self.replay_mode && self.replay_playing {
            self.replay_progress = (self.replay_progress + dt_secs.max(0.0) * 0.18).min(1.0);
            if self.replay_progress >= 1.0 {
                self.replay_playing = false;
                self.status_message = self
                    .locale
                    .pick("轨迹回放完成", "Trajectory replay finished")
                    .to_owned();
            }
            self.committed_dirty = true;
        }
    }

    /// Renders committed pixels for `"main"` (or active trajectory replay frame) if dirty.
    #[must_use]
    pub fn composite_committed_rgba(&self) -> Option<Vec<u8>> {
        if self.replay_mode {
            return Some(self.trajectory.render_replay_rgba(
                CANVAS_W,
                CANVAS_H,
                self.replay_progress,
                [251, 250, 247, 255],
            ));
        }
        let snap = self.router.store().snapshot("main").ok()?;
        if let Some(ft) = &self.free_transform {
            let mut nodes = (*snap.nodes).clone();
            let mut overrides = HashMap::new();
            let mut tile_map = BTreeMap::new();
            for (idx, (&coord, buf)) in ft.base_tiles_without_lifted.iter().enumerate() {
                let tid = TileId(0xFFFF_0000_0000_0000 + idx as u64);
                overrides.insert(tid, Arc::new(buf.clone()));
                tile_map.insert(coord, tid);
            }
            if let Some(node) = nodes.get_mut(&ft.layer_id) {
                let mut patched = (**node).clone();
                patched.content = NodeContent::Raster {
                    tiles: Arc::new(tile_map),
                };
                *node = Arc::new(patched);
            }
            let masked_snap = DocumentSnapshot {
                revision_id: snap.revision_id,
                root_id: snap.root_id,
                nodes: Arc::new(nodes),
                canvas_size: snap.canvas_size,
                color_profile: snap.color_profile,
            };
            let source = OverrideTileSource {
                base: self.router.store().pool(),
                overrides,
            };
            return Some(composite_roi(
                &masked_snap,
                &source,
                RectU32::new(0, 0, CANVAS_W, CANVAS_H),
            ));
        }
        Some(composite_roi(
            &snap,
            self.router.store().pool(),
            RectU32::new(0, 0, CANVAS_W, CANVAS_H),
        ))
    }

    #[must_use]
    pub const fn keymap(&self) -> &KeymapRegistry {
        &self.keymap
    }

    #[must_use]
    pub const fn themes(&self) -> &ThemeRegistry {
        &self.themes
    }

    #[must_use]
    pub const fn locale(&self) -> Locale {
        self.locale
    }

    #[must_use]
    pub const fn active_popover(&self) -> ActivePopover {
        self.active_popover
    }

    /// Pans the canvas so document coordinate `(doc_x, doc_y)` sits at the center of the central workspace.
    pub fn pan_to_doc_point(&mut self, doc_x: f32, doc_y: f32, viewport_w: f32, viewport_h: f32) {
        let left_inset = if self.immersive_mode {
            0.0
        } else if self.show_left_dock {
            294.0
        } else {
            46.0
        };
        let right_inset = if self.immersive_mode {
            0.0
        } else if self.show_right_dock {
            278.0
        } else {
            0.0
        };
        let top_inset = if self.immersive_mode { 0.0 } else { 42.0 };
        let bottom_inset = if self.immersive_mode { 0.0 } else { 26.0 };

        let target_sx = left_inset + (viewport_w - left_inset - right_inset) * 0.5;
        let target_sy = top_inset + (viewport_h - top_inset - bottom_inset) * 0.5;

        let cx = (CANVAS_W as f32) * 0.5;
        let cy = (CANVAS_H as f32) * 0.5;
        let mut fx = doc_x.clamp(0.0, CANVAS_W as f32) - cx;
        let fy = doc_y.clamp(0.0, CANVAS_H as f32) - cy;
        if self.flip_h {
            fx = -fx;
        }
        let (s, c) = self.rotation_rad.sin_cos();
        let rx = fx * c - fy * s;
        let ry = fx * s + fy * c;
        let zoom = self.zoom.max(0.05);
        self.pan[0] = target_sx - (cx + rx) * zoom;
        self.pan[1] = target_sy - (cy + ry) * zoom;
    }

    #[must_use]
    pub fn store(&self) -> &DocumentStore {
        self.router.store()
    }

    /// Renders active proposal pixels if an AI proposal branch is open.
    #[must_use]
    pub fn composite_proposal_rgba(&self) -> Option<Vec<u8>> {
        let pid = self.active_proposal_id.as_ref()?;
        let branch = format!("proposal/{pid}");
        let snap = self.router.store().snapshot(&branch).ok()?;
        Some(composite_roi(
            &snap,
            self.router.store().pool(),
            RectU32::new(0, 0, CANVAS_W, CANVAS_H),
        ))
    }

    /// Builds GPU present uniforms for the current viewport state.
    #[must_use]
    pub fn present_uniforms(&self, viewport_w: f32, viewport_h: f32) -> PresentUniforms {
        PresentUniforms {
            viewport_size: [viewport_w.max(1.0), viewport_h.max(1.0)],
            canvas_size: [CANVAS_W as f32, CANVAS_H as f32],
            pan: self.pan,
            zoom: self.zoom,
            proposal_opacity: self.proposal_opacity,
            split_x: if self.proposal_split_mode {
                self.proposal_split_x
            } else {
                -1.0
            },
            show_proposal: u32::from(self.active_proposal_id.is_some()),
            dark_theme: u32::from(self.themes.active().is_dark),
            rotation_rad: self.rotation_rad,
            flip_h: u32::from(self.flip_h),
            show_grid: u32::from(self.show_grid),
            _pad0: 0,
            _pad1: 0,
        }
    }

    /// Projects the internal engine state into a UI-agnostic [`StudioViewModel`].
    #[must_use]
    pub fn view_model(&self) -> StudioViewModel {
        let tel = self.telemetry.summary();
        let tl = self.timelapse.stats_nonblocking();
        let traj = self.trajectory.stats();
        let stabilizer_guide_screen = if self.drawing_active {
            self.stabilizer.guide_segment().map(|(ink, raw)| {
                (
                    self.doc_to_screen(ink[0], ink[1]),
                    self.doc_to_screen(raw[0], raw[1]),
                )
            })
        } else {
            None
        };

        let mut layers = Vec::new();
        let mut active_layer_view = None;
        if let Ok(snap) = self.router.store().snapshot("main") {
            if let Some(root) = snap.node(snap.root_id) {
                for &cid in root.children.iter().rev() {
                    if let Some(node) = snap.node(cid) {
                        let (kind_label, is_group, tile_count) = match &node.content {
                            NodeContent::Group => (self.locale.pick("组", "Group"), true, 0),
                            NodeContent::Raster { tiles } => {
                                (self.locale.pick("栅格", "Raster"), false, tiles.len())
                            }
                            NodeContent::Vector { cached_tiles, .. } => (
                                self.locale.pick("矢量", "Vector"),
                                false,
                                cached_tiles.len(),
                            ),
                            NodeContent::Adjustment(_) => {
                                (self.locale.pick("调色", "Adj"), false, 0)
                            }
                        };
                        let item = LayerItemView {
                            id: cid,
                            name: node.name.clone(),
                            kind_label,
                            is_group,
                            role: node.semantic.role,
                            visible: node.visible,
                            opacity: node.opacity,
                            blend_mode: node.blend_mode,
                            clipping_mask: node.clipping_mask,
                            lock_alpha: node.lock_alpha,
                            is_active: cid == self.active_layer,
                            tile_count,
                        };
                        if item.is_active {
                            active_layer_view = Some(item.clone());
                        }
                        layers.push(item);
                    }
                }
            }
        }

        let selection_segments_screen = self
            .selection_contours_doc
            .iter()
            .map(|&(a, b)| {
                (
                    self.doc_to_screen(a[0], a[1]),
                    self.doc_to_screen(b[0], b[1]),
                )
            })
            .collect();

        let (active_rect_preview_screen, active_lasso_preview_screen) =
            match &self.active_selection_drag {
                Some(SelectionDragState::Rect { start, current }) => {
                    let x0 = start[0].min(current[0]);
                    let y0 = start[1].min(current[1]);
                    let x1 = start[0].max(current[0]);
                    let y1 = start[1].max(current[1]);
                    (
                        Some([
                            self.doc_to_screen(x0, y0),
                            self.doc_to_screen(x1, y0),
                            self.doc_to_screen(x1, y1),
                            self.doc_to_screen(x0, y1),
                        ]),
                        Vec::new(),
                    )
                }
                Some(SelectionDragState::Lasso { points }) => (
                    None,
                    points
                        .iter()
                        .map(|&[dx, dy]| self.doc_to_screen(dx, dy))
                        .collect(),
                ),
                None => (None, Vec::new()),
            };

        let (
            free_transform_active,
            transform_corners_screen,
            transform_rotate_knob_screen,
            transform_summary,
        ) = if let Some(ft) = &self.free_transform {
            let corners = ft.corners_doc();
            let knob = ft.rotate_knob_doc();
            (
                true,
                Some([
                    self.doc_to_screen(corners[0][0], corners[0][1]),
                    self.doc_to_screen(corners[1][0], corners[1][1]),
                    self.doc_to_screen(corners[2][0], corners[2][1]),
                    self.doc_to_screen(corners[3][0], corners[3][1]),
                ]),
                Some(self.doc_to_screen(knob[0], knob[1])),
                Some(format!(
                    "{} ({:+.0}, {:+.0}) · {} {:.0}% · {} {:.1}°",
                    self.locale.pick("位移", "Pos"),
                    ft.tx,
                    ft.ty,
                    self.locale.pick("缩放", "Scale"),
                    ft.scale_x * 100.0,
                    self.locale.pick("旋转", "Rot"),
                    ft.rotation_rad.to_degrees()
                )),
            )
        } else {
            (false, None, None, None)
        };

        let active_theme = self.themes.active().clone();
        let available_themes = self
            .themes
            .list()
            .iter()
            .map(|t| {
                (
                    t.id.clone(),
                    theme_display_name(self.locale, &t.id, &t.name),
                    t.is_dark,
                )
            })
            .collect();
        let keymap_bindings = self
            .keymap
            .bindings_with_commands()
            .into_iter()
            .map(|(k, cmd)| (k, key_command_label(self.locale, cmd).to_owned()))
            .collect();
        let tool_shortcuts = ActiveTool::ALL
            .iter()
            .map(|&tool| {
                let s = self
                    .keymap
                    .shortcut_for(tool.key_command())
                    .unwrap_or_else(|| tool.shortcut().to_owned());
                (tool, s)
            })
            .collect();
        let plugins = self
            .plugins
            .list_manifests()
            .into_iter()
            .map(|(mut m, enabled)| {
                let pid = m.id.clone();
                m.name = plugin_name(self.locale, &pid, &m.name);
                m.description = plugin_description(self.locale, &pid, &m.description);
                for act in &mut m.actions {
                    act.label = plugin_action_label(self.locale, &pid, &act.id, &act.label);
                    act.description =
                        plugin_action_description(self.locale, &pid, &act.id, &act.description);
                }
                (m, enabled)
            })
            .collect();

        let perspective_overlay = if let Some(guide) = &self.perspective_guide {
            PerspectiveOverlayViewModel {
                enabled: self.perspective_enabled,
                available: true,
                opacity: self.perspective_opacity,
                point_count: guide.point_count,
                focal_length_mm: guide.focal_length_mm,
                source_label: self.perspective_source_label.clone(),
                horizon_screen: guide.horizon_segment.map(|(a, b)| {
                    (
                        self.doc_to_screen(a[0], a[1]),
                        self.doc_to_screen(b[0], b[1]),
                    )
                }),
                vanishing_points_screen: guide
                    .vanishing_points
                    .iter()
                    .map(|vp| {
                        (
                            vp.axis,
                            self.doc_to_screen(vp.pos_doc[0], vp.pos_doc[1]),
                            vp.visible_in_canvas,
                        )
                    })
                    .collect(),
                rays_screen: guide
                    .rays
                    .iter()
                    .map(|&(axis, a, b)| {
                        (
                            axis,
                            self.doc_to_screen(a[0], a[1]),
                            self.doc_to_screen(b[0], b[1]),
                        )
                    })
                    .collect(),
            }
        } else {
            PerspectiveOverlayViewModel {
                enabled: self.perspective_enabled,
                available: false,
                opacity: self.perspective_opacity,
                ..Default::default()
            }
        };

        let blender_pass_count = self
            .bridge_slot_layers
            .keys()
            .filter(|k| k.starts_with("blender:"))
            .count();
        let blender_bridge = if let Some(srv) = &self.bridge_server {
            BlenderBridgeViewModel {
                running: true,
                port: srv.port(),
                sync_count: srv.sync_count(),
                last_scene: srv.last_scene(),
                last_blender_version: self.bridge_last_blender_version.clone(),
                active_pass_layers: blender_pass_count,
                status_note: self
                    .locale
                    .pick(
                        "监听中 · 等待 Blender 推送",
                        "Listening · Ready for Blender",
                    )
                    .to_owned(),
            }
        } else {
            BlenderBridgeViewModel {
                running: false,
                port: configured_bridge_port(),
                sync_count: 0,
                last_scene: None,
                last_blender_version: self.bridge_last_blender_version.clone(),
                active_pass_layers: blender_pass_count,
                status_note: self.bridge_last_error.clone().unwrap_or_else(|| {
                    self.locale
                        .pick("桥接服务已暂停", "Bridge paused")
                        .to_owned()
                }),
            }
        };

        let ref3d = Reference3DViewModel {
            tab: self.ref3d_tab,
            builtin_kind: self.ref3d_builtin_kind,
            external_model_name: self.ref3d_external_scene.as_ref().map(|s| s.name.clone()),
            humanoid_bones_count: self.ref3d_scene_cache.humanoid_bones.len(),
            shading: self.ref3d_config.shading,
            yaw_deg: self.ref3d_config.yaw_rad.to_degrees(),
            pitch_deg: self.ref3d_config.pitch_rad.to_degrees(),
            distance: self.ref3d_config.distance,
            focal_length_mm: self.ref3d_config.focal_length_mm,
            light_azimuth_deg: self.ref3d_config.light_azimuth_deg,
            light_elevation_deg: self.ref3d_config.light_elevation_deg,
            show_ground_grid: self.ref3d_config.show_ground_grid,
            live_canvas_sync: self.ref3d_live_canvas_sync,
            pose: self.ref3d_pose.clone(),
            triangle_count: self.ref3d_scene_cache.triangle_count(),
            has_canvas_layer: self.bridge_slot_layers.contains_key("builtin:3d"),
        };

        StudioViewModel {
            locale: self.locale,
            fps: tel.fps,
            p95_frame_ms: tel.p95_frame_ms,
            tool: self.tool,
            brush_radius: self.brush_radius,
            brush_opacity: self.brush_opacity,
            brush_hardness: self.brush_hardness,
            brush_texture: self.brush_texture,
            brush_texture_strength: self.brush_texture_strength,
            brush_roundness: self.brush_roundness,
            brush_rotation: self.brush_rotation,
            brush_angle_follow: self.brush_angle_follow,
            brush_scatter: self.brush_scatter,
            brush_size_jitter: self.brush_size_jitter,
            brush_angle_jitter: self.brush_angle_jitter,
            custom_presets: self
                .custom_presets
                .iter()
                .map(|p| (p.id.clone(), p.name.clone()))
                .collect(),
            active_custom_preset_id: self.active_custom_preset_id.clone(),
            stabilizer_strength: self.stabilizer_strength,
            stabilizer_level: self.stabilizer_level,
            stabilizer_label: Stabilizer::sai2_label(self.stabilizer_level),
            stabilizer_guide_screen,
            watercolor_dilution: self.watercolor_dilution,
            watercolor_persistence: self.watercolor_persistence,
            color: self.color,
            secondary_color: self.secondary_color,
            transparent_erase_mode: self.transparent_erase_mode,
            recent_colors: self.recent_colors.clone(),
            zoom: self.zoom,
            rotation_rad: self.rotation_rad,
            flip_h: self.flip_h,
            show_grid: self.show_grid,
            dark_theme: active_theme.is_dark,
            immersive_mode: self.immersive_mode,
            show_left_dock: self.show_left_dock,
            show_right_dock: self.show_right_dock,
            show_layers_panel: self.show_right_dock,
            active_popover: self.active_popover,
            timelapse_frames: tl.recorded_frames,
            timelapse_bytes: tl.compressed_bytes,
            trajectory_strokes: traj.stroke_count,
            trajectory_compressed_bytes: traj.compressed_bytes,
            replay_mode: self.replay_mode,
            replay_progress: self.replay_progress,
            replay_playing: self.replay_playing,
            active_proposal_id: self.active_proposal_id.clone(),
            proposal_opacity: self.proposal_opacity,
            proposal_split_mode: self.proposal_split_mode,
            proposal_split_x: self.proposal_split_x,
            layers,
            active_layer: active_layer_view,
            status_message: self.status_message.clone(),
            cursor_screen_pos: self.cursor_screen_pos,
            cursor_doc_pos: self
                .cursor_screen_pos
                .map(|[sx, sy]| self.screen_to_doc(sx, sy)),
            eyedropper_loupe: self.eyedropper_loupe,
            canvas_bounds_screen: [
                self.pan[0],
                self.pan[1],
                (CANVAS_W as f32) * self.zoom,
                (CANVAS_H as f32) * self.zoom,
            ],
            selection_op: self.selection_op,
            has_selection: !self.selection.is_empty(),
            selection_bounds: self.selection.bounds(),
            selection_segments_screen,
            active_rect_preview_screen,
            active_lasso_preview_screen,
            free_transform_active,
            transform_corners_screen,
            transform_rotate_knob_screen,
            transform_summary,
            active_theme,
            available_themes,
            keymap_preset: self.keymap.preset(),
            keymap_bindings,
            tool_shortcuts,
            plugins,
            perspective_overlay,
            blender_bridge,
            ref3d,
        }
    }

    fn push_recent_color(&mut self, c: [f32; 4]) {
        self.recent_colors.retain(|old| {
            (old[0] - c[0]).abs() > 0.015
                || (old[1] - c[1]).abs() > 0.015
                || (old[2] - c[2]).abs() > 0.015
        });
        self.recent_colors.insert(0, c);
        self.recent_colors.truncate(12);
    }

    /// Applies a single [`StudioAction`] from any UI skin.
    pub fn apply_action(&mut self, action: StudioAction, viewport_w: f32, viewport_h: f32) {
        let loc = self.locale;
        match action {
            StudioAction::SelectTool(t) => {
                self.tool = t;
                if t == ActiveTool::Pencil && self.brush_texture == BrushTextureKind::None {
                    self.brush_texture = BrushTextureKind::PaperGrain;
                    self.brush_texture_strength = 0.45;
                }
                let sc = self
                    .keymap
                    .shortcut_for(t.key_command())
                    .unwrap_or_else(|| t.shortcut().to_owned());
                self.status_message = format!(
                    "{}: {} ({sc})",
                    loc.pick("切换工具", "Tool"),
                    tool_label(loc, t),
                );
            }
            StudioAction::SetRadius(r) => self.brush_radius = r.clamp(1.0, 120.0),
            StudioAction::SetOpacity(o) => self.brush_opacity = o.clamp(0.05, 1.0),
            StudioAction::SetHardness(h) => self.brush_hardness = h.clamp(0.0, 1.0),
            StudioAction::SetBrushTexture(kind) => {
                self.brush_texture = kind;
                if kind != BrushTextureKind::None && self.brush_texture_strength <= 0.05 {
                    self.brush_texture_strength = 0.48;
                }
                self.status_message = format!(
                    "{}: {}",
                    loc.pick("笔刷纸纹", "Brush Texture"),
                    texture_label(loc, kind)
                );
            }
            StudioAction::SetBrushTextureStrength(s) => {
                self.brush_texture_strength = s.clamp(0.0, 1.0);
            }
            StudioAction::SetBrushRoundness(r) => {
                self.brush_roundness = r.clamp(0.05, 1.0);
            }
            StudioAction::SetBrushRotation(rad) => {
                self.brush_rotation = rad;
            }
            StudioAction::SetBrushAngleFollow(enabled) => {
                self.brush_angle_follow = enabled;
            }
            StudioAction::SetBrushScatter(s) => {
                self.brush_scatter = s.clamp(0.0, 4.0);
            }
            StudioAction::SetBrushSizeJitter(j) => {
                self.brush_size_jitter = j.clamp(0.0, 1.0);
            }
            StudioAction::SetBrushAngleJitter(j) => {
                self.brush_angle_jitter = j.clamp(0.0, 1.0);
            }
            StudioAction::SaveCustomBrushPreset => {
                let idx = self.custom_presets.len() + 1;
                let mut preset = self.current_preset();
                preset.id = format!("custom-{idx}");
                preset.name = format!("{} #{idx}", loc.pick("自定义笔刷", "Custom Brush"));
                self.active_custom_preset_id = Some(preset.id.clone());
                self.custom_presets.push(preset.clone());
                self.status_message = format!(
                    "{}: {}",
                    loc.pick("已保存自定义笔刷", "Saved custom brush"),
                    preset.name
                );
            }
            StudioAction::SelectCustomBrushPreset(id) => {
                if let Some(preset) = self.custom_presets.iter().find(|p| p.id == id).cloned() {
                    self.active_custom_preset_id = Some(preset.id.clone());
                    self.brush_radius = preset.base_radius.clamp(1.0, 120.0);
                    self.brush_opacity = preset.opacity.clamp(0.05, 1.0);
                    self.brush_hardness = preset.hardness.clamp(0.0, 1.0);
                    self.brush_texture = preset.texture_kind;
                    self.brush_texture_strength = preset.texture_strength.clamp(0.0, 1.0);
                    self.brush_roundness = preset.roundness.clamp(0.05, 1.0);
                    self.brush_rotation = preset.rotation;
                    self.brush_angle_follow = preset.angle_follow;
                    self.brush_scatter = preset.scatter.clamp(0.0, 4.0);
                    self.brush_size_jitter = preset.size_jitter.clamp(0.0, 1.0);
                    self.brush_angle_jitter = preset.angle_jitter.clamp(0.0, 1.0);
                    self.active_tip_id = preset.tip_id.clone();
                    self.status_message = format!(
                        "{}: {}",
                        loc.pick("已切换自定义笔刷", "Selected custom brush"),
                        preset.name
                    );
                }
            }
            StudioAction::ExportBrushPackage => {
                let preset = self.current_preset();
                let tip = self.custom_tips.get(&self.active_tip_id);
                match export_single_preset_package(&preset, tip)
                    .map_err(|e| e.to_string())
                    .and_then(|json| {
                        std::fs::write(DEFAULT_BRUSH_PACKAGE_PATH, &json)
                            .map(|()| json.len())
                            .map_err(|e| e.to_string())
                    }) {
                    Ok(bytes) => {
                        self.status_message = format!(
                            "{}: {DEFAULT_BRUSH_PACKAGE_PATH} ({:.1} KB)",
                            loc.pick("已导出笔刷包", "Exported brush package"),
                            bytes as f64 / 1024.0
                        );
                    }
                    Err(e) => {
                        self.status_message = format!(
                            "{}: {e}",
                            loc.pick("导出笔刷包失败", "Brush package export failed")
                        );
                    }
                }
            }
            StudioAction::ImportBrushPackage => {
                match std::fs::read_to_string(DEFAULT_BRUSH_PACKAGE_PATH)
                    .map_err(|e| e.to_string())
                    .and_then(|json| parse_brush_package_json(&json).map_err(|e| e.to_string()))
                {
                    Ok(decoded) => {
                        for tip in decoded.tips {
                            self.custom_tips.insert(tip.id.clone(), tip);
                        }
                        if let Some(first) = decoded.presets.first().cloned() {
                            self.brush_radius = first.base_radius.clamp(1.0, 120.0);
                            self.brush_opacity = first.opacity.clamp(0.05, 1.0);
                            self.brush_hardness = first.hardness.clamp(0.0, 1.0);
                            self.brush_texture = first.texture_kind;
                            self.brush_texture_strength = first.texture_strength.clamp(0.0, 1.0);
                            self.brush_roundness = first.roundness.clamp(0.05, 1.0);
                            self.brush_rotation = first.rotation;
                            self.brush_angle_follow = first.angle_follow;
                            self.brush_scatter = first.scatter.clamp(0.0, 4.0);
                            self.brush_size_jitter = first.size_jitter.clamp(0.0, 1.0);
                            self.brush_angle_jitter = first.angle_jitter.clamp(0.0, 1.0);
                            self.active_tip_id = first.tip_id.clone();
                            self.active_custom_preset_id = Some(first.id.clone());
                            self.custom_presets.retain(|p| p.id != first.id);
                            self.custom_presets.push(first.clone());
                            self.status_message = format!(
                                "{}: {}",
                                loc.pick("已导入笔刷包", "Imported brush package"),
                                first.name
                            );
                        }
                    }
                    Err(e) => {
                        self.status_message = format!(
                            "{}: {e}",
                            loc.pick("导入笔刷包失败", "Brush package import failed")
                        );
                    }
                }
            }
            StudioAction::SetStabilizer(s) => {
                let s = s.clamp(0.0, 1.0);
                self.stabilizer_strength = s;
                self.stabilizer_level = (s * 15.0).round() as u8;
            }
            StudioAction::SetStabilizerLevel(lvl) => {
                let clamped = lvl.min(22);
                self.stabilizer_level = clamped;
                self.stabilizer_strength = f32::from(clamped.min(15)) / 15.0;
                let lbl = Stabilizer::sai2_label(clamped);
                self.status_message = if clamped > 15 {
                    format!(
                        "{}: {lbl}",
                        loc.pick("SAI2 牵引绳抖动修正", "SAI2 Pull-String Stabilizer")
                    )
                } else {
                    format!("{}: {lbl}", loc.pick("SAI2 抖动修正", "SAI2 Stabilizer"))
                };
            }
            StudioAction::SetWatercolorDilution(d) => {
                self.watercolor_dilution = d.clamp(0.0, 1.0);
            }
            StudioAction::SetWatercolorPersistence(p) => {
                self.watercolor_persistence = p.clamp(0.0, 0.99);
            }
            StudioAction::SetColor(c) => {
                self.color = c;
                self.transparent_erase_mode = false;
                self.push_recent_color(c);
            }
            StudioAction::SetSecondaryColor(c) => {
                self.secondary_color = c;
            }
            StudioAction::SwapColors => {
                std::mem::swap(&mut self.color, &mut self.secondary_color);
                self.transparent_erase_mode = false;
                self.status_message = loc
                    .pick("已交换前景色/背景色 (X)", "Swapped FG/BG colors (X)")
                    .to_owned();
            }
            StudioAction::ToggleTransparentColor => {
                self.transparent_erase_mode = !self.transparent_erase_mode;
                self.status_message = if self.transparent_erase_mode {
                    loc.pick(
                        "SAI2 透明色擦除已开启 (C) · 用当前笔刷形状擦除",
                        "Transparent Color Erase ON (C)",
                    )
                    .to_owned()
                } else {
                    loc.pick(
                        "已切回正常前景色绘制 (C)",
                        "Foreground paint mode restored (C)",
                    )
                    .to_owned()
                };
            }
            StudioAction::PickColorAtScreen(sx, sy) => {
                if let Some(sampled) = self.sample_color_at_screen(sx, sy) {
                    self.color = sampled;
                    self.transparent_erase_mode = false;
                    self.push_recent_color(sampled);
                    self.eyedropper_loupe = Some(([sx, sy], sampled));
                    self.status_message = format!(
                        "{}: #{:02X}{:02X}{:02X}",
                        loc.pick("吸管取色", "Sampled"),
                        (sampled[0] * 255.0).round() as u8,
                        (sampled[1] * 255.0).round() as u8,
                        (sampled[2] * 255.0).round() as u8,
                    );
                }
            }
            StudioAction::Undo => {
                if self.router.store_mut().undo("main").is_ok() {
                    self.committed_dirty = true;
                    self.refresh_layer_thumbnails();
                    self.status_message = loc.pick("已撤销一步", "Undid last action").to_owned();
                }
            }
            StudioAction::Redo => {
                if self.router.store_mut().redo("main").is_ok() {
                    self.committed_dirty = true;
                    self.refresh_layer_thumbnails();
                    self.status_message = loc.pick("已重做一步", "Redid action").to_owned();
                }
            }
            StudioAction::ResetView => {
                self.rotation_rad = 0.0;
                self.flip_h = false;
                self.center_canvas(viewport_w, viewport_h);
                self.status_message = loc
                    .pick("视图已居中复位", "View reset & centered")
                    .to_owned();
            }
            StudioAction::ZoomBy(factor) => {
                self.zoom_at(viewport_w * 0.5, viewport_h * 0.5, factor);
            }
            StudioAction::PanToDocPoint(dx, dy) => {
                self.pan_to_doc_point(dx, dy, viewport_w, viewport_h);
            }
            StudioAction::ToggleFlipHorizontal => {
                self.flip_h = !self.flip_h;
                self.status_message = if self.flip_h {
                    loc.pick("画布已水平镜像翻转 (H)", "Canvas flipped horizontally (H)")
                        .to_owned()
                } else {
                    loc.pick("已恢复画布正向显示 (H)", "Horizontal flip cleared (H)")
                        .to_owned()
                };
            }
            StudioAction::RotateBy(delta_rad) => {
                self.rotation_rad =
                    (self.rotation_rad + delta_rad).rem_euclid(std::f32::consts::TAU);
                if self.rotation_rad > std::f32::consts::PI {
                    self.rotation_rad -= std::f32::consts::TAU;
                }
                self.status_message = format!(
                    "{} {:.0}°",
                    loc.pick("画布旋转", "Canvas rotation"),
                    self.rotation_rad.to_degrees()
                );
            }
            StudioAction::SetRotation(rad) => {
                self.rotation_rad = rad;
            }
            StudioAction::ResetRotation => {
                self.rotation_rad = 0.0;
                self.status_message = loc
                    .pick("画布角度已归零 (R)", "Rotation reset to 0° (R)")
                    .to_owned();
            }
            StudioAction::ToggleGrid => {
                self.show_grid = !self.show_grid;
                self.status_message = if self.show_grid {
                    loc.pick("参考网格已显示", "Reference grid shown")
                        .to_owned()
                } else {
                    loc.pick("参考网格已隐藏", "Reference grid hidden")
                        .to_owned()
                };
            }
            StudioAction::ToggleTheme => {
                self.themes.toggle_light_dark();
                let active = self.themes.active();
                self.dark_theme = active.is_dark;
                let tname = theme_display_name(loc, &active.id, &active.name);
                self.status_message = format!("{}: {tname}", loc.pick("已切换主题", "Theme"));
            }
            StudioAction::SelectTheme(id) => {
                if self.themes.select(&id) {
                    let active = self.themes.active();
                    self.dark_theme = active.is_dark;
                    let tname = theme_display_name(loc, &active.id, &active.name);
                    self.status_message =
                        format!("{}: {tname}", loc.pick("已应用主题皮肤", "Applied skin"));
                }
            }
            StudioAction::SetLocale(next) => {
                self.locale = next;
                self.status_message =
                    format!("{}: {}", next.pick("界面语言", "Language"), next.label());
            }
            StudioAction::ToggleLocale => {
                let next = self.locale.toggle();
                self.locale = next;
                self.status_message =
                    format!("{}: {}", next.pick("界面语言", "Language"), next.label());
            }
            StudioAction::ToggleImmersive => {
                self.immersive_mode = !self.immersive_mode;
                self.status_message = if self.immersive_mode {
                    loc.pick(
                        "纯画布沉浸模式 (按 Tab 退出)",
                        "Immersive canvas mode (Tab to exit)",
                    )
                    .to_owned()
                } else {
                    loc.pick("已恢复工作台面板", "Workspace panels restored")
                        .to_owned()
                };
            }
            StudioAction::ToggleLeftDock => {
                self.show_left_dock = !self.show_left_dock;
            }
            StudioAction::ToggleRightDock | StudioAction::ToggleLayersPanel => {
                self.show_right_dock = !self.show_right_dock;
            }
            StudioAction::TogglePopover(pop) => {
                self.active_popover = if self.active_popover == pop {
                    ActivePopover::None
                } else {
                    pop
                };
            }
            StudioAction::ClosePopovers => {
                self.active_popover = ActivePopover::None;
            }
            StudioAction::SaveProject => {
                if let Ok(mut db) = SaierProjectDb::open(DEFAULT_PROJECT_PATH) {
                    if let Ok(stats) = db.save_store(self.router.store()) {
                        let traj_bytes = self
                            .trajectory
                            .encode_zstd()
                            .ok()
                            .map(|blob| {
                                let len = blob.len();
                                let _ = db.save_trajectory_blob(&blob);
                                len
                            })
                            .unwrap_or(0);
                        self.status_message = format!(
                            "{} {DEFAULT_PROJECT_PATH} (+{} {}, {} {} B)",
                            loc.pick("已保存", "Saved"),
                            stats.written_tiles,
                            loc.pick("瓦片", "tiles"),
                            loc.pick("轨迹", "trajectory"),
                            traj_bytes
                        );
                    }
                }
            }
            StudioAction::LoadProject => {
                if let Ok(db) = SaierProjectDb::open(DEFAULT_PROJECT_PATH) {
                    if let Ok(loaded) = db.load_store() {
                        *self.router.store_mut() = loaded;
                        if let Ok(Some(blob)) = db.load_trajectory_blob() {
                            if let Ok(strokes) = TrajectoryRecorder::decode_zstd(&blob) {
                                self.trajectory.replace_strokes(strokes);
                            }
                        }
                        self.committed_dirty = true;
                        self.refresh_layer_thumbnails();
                        self.status_message =
                            format!("{} {DEFAULT_PROJECT_PATH}", loc.pick("已载入", "Loaded"));
                    }
                }
            }
            StudioAction::ExportPsd => {
                if let Ok(snap) = self.router.store().snapshot("main") {
                    match export_psd_to_path(&snap, self.router.store().pool(), DEFAULT_PSD_PATH) {
                        Ok(st) => {
                            self.status_message = format!(
                                "{}: {DEFAULT_PSD_PATH} ({} {}, {:.1} KB)",
                                loc.pick("已导出 PSD", "Exported PSD"),
                                st.layer_count,
                                loc.pick("图层", "layers"),
                                (st.bytes_written as f64) / 1024.0
                            );
                        }
                        Err(e) => {
                            self.status_message =
                                format!("{}: {e}", loc.pick("导出 PSD 失败", "PSD export failed"));
                        }
                    }
                }
            }
            StudioAction::ImportPsd => match import_psd_from_path(DEFAULT_PSD_PATH) {
                Ok(loaded) => {
                    let top_id = loaded
                        .snapshot("main")
                        .ok()
                        .and_then(|s| s.node(s.root_id).and_then(|r| r.children.last().copied()))
                        .unwrap_or(NodeId(1));
                    *self.router.store_mut() = loaded;
                    self.active_layer = top_id;
                    self.selection.clear();
                    self.rebuild_selection_contours();
                    self.free_transform = None;
                    self.committed_dirty = true;
                    self.refresh_layer_thumbnails();
                    self.status_message = format!(
                        "{}: {DEFAULT_PSD_PATH}",
                        loc.pick("已导入 PSD", "Imported PSD")
                    );
                }
                Err(e) => {
                    self.status_message =
                        format!("{}: {e}", loc.pick("导入 PSD 失败", "PSD import failed"));
                }
            },
            StudioAction::SetSelectionOp(op) => {
                self.selection_op = op;
            }
            StudioAction::SelectAll => {
                self.selection = SelectionMask::select_all(CANVAS_W, CANVAS_H);
                self.rebuild_selection_contours();
                self.status_message = loc.pick("已全选画布", "Selected entire canvas").to_owned();
            }
            StudioAction::Deselect => {
                self.selection.clear();
                self.rebuild_selection_contours();
                self.status_message = loc.pick("已取消选区", "Selection cleared").to_owned();
            }
            StudioAction::InvertSelection => {
                self.selection.invert();
                self.rebuild_selection_contours();
                self.status_message = loc.pick("已反选区域", "Selection inverted").to_owned();
            }
            StudioAction::BeginFreeTransform => self.begin_free_transform(),
            StudioAction::CommitFreeTransform => self.commit_free_transform(),
            StudioAction::CancelFreeTransform => self.cancel_free_transform(),
            StudioAction::TransformNudge { dx, dy } => {
                if let Some(ft) = &mut self.free_transform {
                    ft.tx += dx;
                    ft.ty += dy;
                    self.sync_free_transform_overlay();
                }
            }
            StudioAction::TransformRotateBy(delta_rad) => {
                if let Some(ft) = &mut self.free_transform {
                    ft.rotation_rad += delta_rad;
                    self.sync_free_transform_overlay();
                }
            }
            StudioAction::TransformScaleBy(factor) => {
                if let Some(ft) = &mut self.free_transform {
                    ft.scale_x = (ft.scale_x * factor).clamp(0.1, 8.0);
                    ft.scale_y = (ft.scale_y * factor).clamp(0.1, 8.0);
                    self.sync_free_transform_overlay();
                }
            }
            StudioAction::SetKeymapPreset(preset) => {
                self.keymap = KeymapRegistry::from_preset(preset);
                self.status_message = format!(
                    "{}: {}",
                    loc.pick("已切换快捷键方案", "Keymap preset"),
                    keymap_preset_label(loc, preset)
                );
            }
            StudioAction::ExecuteKeyCommand(cmd) => {
                self.execute_key_command(cmd, viewport_w, viewport_h);
            }
            StudioAction::RunPluginAction {
                plugin_id,
                action_id,
            } => {
                let sel_clone = (!self.selection.is_empty()).then(|| self.selection.clone());
                let mut host = PluginHost::new(
                    self.router.store_mut(),
                    self.active_layer,
                    sel_clone.as_ref(),
                    &mut self.brush_texture,
                    &mut self.brush_texture_strength,
                    &mut self.watercolor_dilution,
                    &mut self.watercolor_persistence,
                );
                let res = self.plugins.execute(&plugin_id, &action_id, &mut host);
                let req_tool = host.requested_tool_id();
                let committed = host.did_commit_tiles();
                if let Some(tool_id) = req_tool {
                    self.tool = match tool_id {
                        "watercolor" => ActiveTool::Watercolor,
                        "pencil" => ActiveTool::Pencil,
                        "marker" => ActiveTool::Marker,
                        "airbrush" => ActiveTool::Airbrush,
                        _ => ActiveTool::Pen,
                    };
                }
                if committed {
                    self.committed_dirty = true;
                    self.refresh_layer_thumbnails();
                }
                match res {
                    Ok(msg) => {
                        self.status_message = if loc == Locale::En {
                            format!(
                                "Executed plugin action: {}",
                                plugin_action_label(loc, &plugin_id, &action_id, &action_id)
                            )
                        } else {
                            msg
                        };
                    }
                    Err(err) => {
                        self.status_message =
                            format!("{}: {err}", loc.pick("插件执行失败", "Plugin failed"));
                    }
                }
            }
            StudioAction::TogglePluginEnabled(id) => {
                self.plugins.toggle_enabled(&id);
            }
            StudioAction::ExportTimelapse => {
                let out_dir = PathBuf::from("saier-timelapse-export");
                if let Ok(n) = self.timelapse.export_png_sequence(&out_dir) {
                    self.status_message = format!(
                        "{} {n} {} saier-timelapse-export/",
                        loc.pick("已导出", "Exported"),
                        loc.pick("帧延时摄影至", "timelapse PNG frames to")
                    );
                }
            }
            StudioAction::ExportTimelapseMp430s => {
                let out_path = PathBuf::from("saier-timelapse-30s.mp4");
                match self.timelapse.export_mp4_smart(&out_path, Some(30), 30) {
                    Ok(rep) => {
                        self.status_message = format!(
                            "{} saier-timelapse-30s.mp4 ({} {}, {:.1} KB)",
                            loc.pick("已导出 30s 延时视频", "Exported 30s MP4"),
                            rep.frame_count,
                            loc.pick("帧", "frames"),
                            (rep.file_bytes as f64) / 1024.0
                        );
                    }
                    Err(err) => {
                        self.status_message = format!(
                            "{}: {err}",
                            loc.pick("导出延时 MP4 失败", "Timelapse MP4 export failed")
                        );
                    }
                }
            }
            StudioAction::ExportTrajectoryMp4 => {
                let out_path = PathBuf::from("saier-trajectory-replay.mp4");
                match self.trajectory.export_trajectory_mp4(
                    &out_path,
                    CANVAS_W,
                    CANVAS_H,
                    1024,
                    15,
                    30,
                    [251, 250, 247, 255],
                ) {
                    Ok(rep) => {
                        self.status_message = format!(
                            "{} saier-trajectory-replay.mp4 ({} {}, {:.1} KB)",
                            loc.pick("已导出逐笔轨迹视频", "Exported trajectory MP4"),
                            rep.frame_count,
                            loc.pick("帧", "frames"),
                            (rep.file_bytes as f64) / 1024.0
                        );
                    }
                    Err(err) => {
                        self.status_message = format!(
                            "{}: {err}",
                            loc.pick("导出轨迹 MP4 失败", "Trajectory MP4 export failed")
                        );
                    }
                }
            }
            StudioAction::ToggleReplayMode => {
                self.replay_mode = !self.replay_mode;
                if self.replay_mode {
                    self.replay_progress = 0.0;
                    self.replay_playing = self.trajectory.stats().stroke_count > 0;
                    self.active_popover = ActivePopover::None;
                    self.status_message = loc
                        .pick("已进入逐笔轨迹回放预览", "Trajectory replay preview active")
                        .to_owned();
                } else {
                    self.replay_playing = false;
                    self.status_message = loc
                        .pick(
                            "已退出回放，回到实时画布",
                            "Exited replay, live canvas active",
                        )
                        .to_owned();
                }
                self.committed_dirty = true;
            }
            StudioAction::ToggleReplayPlaying => {
                if self.replay_mode {
                    if !self.replay_playing && self.replay_progress >= 0.999 {
                        self.replay_progress = 0.0;
                    }
                    self.replay_playing = !self.replay_playing;
                    self.committed_dirty = true;
                }
            }
            StudioAction::SetReplayProgress(p) => {
                self.replay_progress = p.clamp(0.0, 1.0);
                self.replay_playing = false;
                if self.replay_mode {
                    self.committed_dirty = true;
                }
            }
            StudioAction::TriggerDemoAiProposal => self.trigger_demo_ai_proposal(),
            StudioAction::ProposalSetOpacity(a) => self.proposal_opacity = a.clamp(0.0, 1.0),
            StudioAction::ProposalSetSplitMode(on) => self.proposal_split_mode = on,
            StudioAction::ProposalSetSplitX(x) => self.proposal_split_x = x.clamp(0.05, 0.95),
            StudioAction::ProposalAccept => {
                if let Some(pid) = self.active_proposal_id.take() {
                    let _ = self.router.dispatch(
                        "proposal_commit",
                        serde_json::json!({
                            "proposal_id": pid,
                            "strategy": "FailOnConflict"
                        }),
                    );
                    self.committed_dirty = true;
                    self.refresh_layer_thumbnails();
                    self.status_message = loc
                        .pick(
                            "AI 提案已原子合并至主画布 (Ctrl/Cmd+Z 可一键撤回)",
                            "AI proposal merged (Cmd/Ctrl+Z to undo)",
                        )
                        .to_owned();
                }
            }
            StudioAction::ProposalFork => {
                if let Some(pid) = self.active_proposal_id.take() {
                    let _ = self.router.dispatch(
                        "proposal_commit",
                        serde_json::json!({
                            "proposal_id": pid,
                            "strategy": "ForkConflictingLayerToAiDraft"
                        }),
                    );
                    self.committed_dirty = true;
                    self.refresh_layer_thumbnails();
                    self.status_message = loc
                        .pick(
                            "AI 提案已安全分叉为 AI 草稿层",
                            "AI proposal forked as AI Draft layer",
                        )
                        .to_owned();
                }
            }
            StudioAction::ProposalReject => {
                if let Some(pid) = self.active_proposal_id.take() {
                    let _ = self.router.dispatch(
                        "proposal_discard",
                        serde_json::json!({ "proposal_id": pid }),
                    );
                    self.status_message = loc
                        .pick("已放弃 AI 提案并回收孤立瓦片", "Discarded AI proposal")
                        .to_owned();
                }
            }
            StudioAction::AddRasterLayer => {
                let id = self.router.store_mut().alloc_node_id();
                let name = format!("{} {}", loc.pick("栅格图层", "Raster Layer"), id.0);
                let _ = self.router.store_mut().commit(
                    "main",
                    loc.pick("新建栅格图层", "New Raster Layer"),
                    AuthorKind::Human,
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id,
                        parent: NodeId(0),
                        index: None,
                        name: name.clone(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                );
                self.active_layer = id;
                self.refresh_layer_thumbnails();
                self.status_message = format!("{} {name}", loc.pick("新建", "Created"));
            }
            StudioAction::AddVectorLayer => {
                let id = self.router.store_mut().alloc_node_id();
                let name = format!("{} {}", loc.pick("矢量图层", "Vector Layer"), id.0);
                let _ = self.router.store_mut().commit(
                    "main",
                    loc.pick("新建矢量图层", "New Vector Layer"),
                    AuthorKind::Human,
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id,
                        parent: NodeId(0),
                        index: None,
                        name: name.clone(),
                        kind: NodeKind::Vector,
                        semantic: SemanticMeta::default(),
                    }),
                );
                self.active_layer = id;
                self.refresh_layer_thumbnails();
                self.status_message = format!("{} {name}", loc.pick("新建", "Created"));
            }
            StudioAction::AddGroupLayer => {
                let id = self.router.store_mut().alloc_node_id();
                let name = format!("{} {}", loc.pick("图层组", "Group"), id.0);
                let _ = self.router.store_mut().commit(
                    "main",
                    loc.pick("新建图层组", "New Group"),
                    AuthorKind::Human,
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id,
                        parent: NodeId(0),
                        index: None,
                        name: name.clone(),
                        kind: NodeKind::Group,
                        semantic: SemanticMeta::default(),
                    }),
                );
                self.active_layer = id;
                self.refresh_layer_thumbnails();
                self.status_message = format!("{} {name}", loc.pick("新建", "Created"));
            }
            StudioAction::DeleteLayer(id) => self.delete_layer(id),
            StudioAction::MoveLayerUp(id) => self.move_layer(id, true),
            StudioAction::MoveLayerDown(id) => self.move_layer(id, false),
            StudioAction::ClearLayer(id) => self.clear_layer(id),
            StudioAction::MergeLayerDown(id) => self.merge_layer_down(id),
            StudioAction::SelectLayer(id) => self.active_layer = id,
            StudioAction::SetLayerVisible(id, visible) => {
                self.commit_layer_patch(
                    id,
                    NodePropsPatch {
                        visible: Some(visible),
                        ..Default::default()
                    },
                );
            }
            StudioAction::SetLayerClipping(id, clip) => {
                self.commit_layer_patch(
                    id,
                    NodePropsPatch {
                        clipping_mask: Some(clip),
                        ..Default::default()
                    },
                );
            }
            StudioAction::SetLayerLockAlpha(id, lock_alpha) => {
                self.commit_layer_patch(
                    id,
                    NodePropsPatch {
                        lock_alpha: Some(lock_alpha),
                        ..Default::default()
                    },
                );
            }
            StudioAction::SetLayerBlendMode(id, mode) => {
                self.commit_layer_patch(
                    id,
                    NodePropsPatch {
                        blend_mode: Some(mode),
                        ..Default::default()
                    },
                );
            }
            StudioAction::SetLayerOpacity(id, opacity) => {
                self.commit_layer_patch(
                    id,
                    NodePropsPatch {
                        opacity: Some(opacity),
                        ..Default::default()
                    },
                );
            }
            StudioAction::SetLayerRole(id, role) => {
                if let Ok(snap) = self.router.store().snapshot("main") {
                    if let Some(node) = snap.node(id) {
                        let mut semantic = node.semantic.clone();
                        semantic.role = role;
                        let _ = self.router.store_mut().commit(
                            "main",
                            "设置图层语义角色",
                            AuthorKind::Human,
                            KernelCommand::MutateSceneTree(TreeOp::SetSemantic {
                                node_id: id,
                                semantic,
                            }),
                        );
                        self.status_message = self
                            .locale
                            .pick("已更新图层角色", "Updated layer semantic role")
                            .to_owned();
                    }
                }
            }
            StudioAction::ToggleBridgeServer => {
                if self.bridge_server.is_some() {
                    self.stop_bridge();
                    self.status_message = loc
                        .pick("已暂停 Blender 实时桥接", "Paused Blender Live Bridge")
                        .to_owned();
                } else {
                    self.start_bridge_default();
                }
            }
            StudioAction::FreezeBlenderLayers => {
                self.freeze_blender_layers();
            }
            StudioAction::ClearBlenderLayers => {
                self.clear_blender_layers();
            }
            StudioAction::TogglePerspectiveGuide => {
                self.perspective_enabled = !self.perspective_enabled;
                if self.perspective_enabled && self.perspective_guide.is_none() {
                    let out = render_reference_view(&self.ref3d_scene_cache, &self.ref3d_config);
                    self.perspective_guide =
                        Some(compute_perspective_guide(&out.camera, CANVAS_W, CANVAS_H));
                    self.perspective_source_label = "3D Studio".to_owned();
                }
                self.status_message = if self.perspective_enabled {
                    loc.pick("已开启透视辅助线", "Perspective guide enabled")
                        .to_owned()
                } else {
                    loc.pick("已隐藏透视辅助线", "Perspective guide hidden")
                        .to_owned()
                };
            }
            StudioAction::SetPerspectiveGuideOpacity(op) => {
                self.perspective_opacity = op.clamp(0.1, 1.0);
            }
            StudioAction::SetRef3DTab(tab) => {
                self.ref3d_tab = tab;
            }
            StudioAction::SelectBuiltin3DModel(kind) => {
                self.ref3d_builtin_kind = kind;
                self.ref3d_external_scene = None;
                self.ref3d_scene_cache = build_builtin_scene(kind, &self.ref3d_pose);
                self.ref3d_config.target = match kind {
                    BuiltinModelKind::Mannequin => [0.0, 0.90, 0.0],
                    BuiltinModelKind::InteriorRoom => [0.0, 0.85, -0.30],
                    BuiltinModelKind::StreetCorner => [-0.25, 0.95, -0.35],
                    BuiltinModelKind::StillLifePrimitives => [0.0, 0.50, 0.0],
                };
                self.render_ref3d_preview();
                if self.ref3d_live_canvas_sync {
                    self.sync_ref3d_to_canvas(None, false);
                }
            }
            StudioAction::LoadExternal3DModel(path_str) => {
                let trimmed = path_str.trim().trim_matches('"').trim_matches('\'');
                if trimmed.is_empty() {
                    self.status_message = loc
                        .pick(
                            "请输入 .obj / .glb / .gltf / .vrm 模型路径",
                            "Enter a .obj / .glb / .gltf / .vrm model path",
                        )
                        .to_owned();
                } else {
                    match load_model_from_path(Path::new(trimmed)) {
                        Ok(scene) => {
                            let bones = scene.humanoid_bones.len();
                            let tris = scene.triangle_count();
                            let name = scene.name.clone();
                            self.ref3d_external_scene = Some(scene.clone());
                            self.ref3d_scene_cache = scene;
                            self.ref3d_config.target = [0.0, 0.90, 0.0];
                            self.render_ref3d_preview();
                            if self.ref3d_live_canvas_sync {
                                self.sync_ref3d_to_canvas(None, false);
                            }
                            self.status_message = format!(
                                "{} {name} ({tris} tris, {bones} VRM bones)",
                                loc.pick("已载入 3D 模型", "Loaded 3D model")
                            );
                        }
                        Err(err) => {
                            self.status_message = format!(
                                "{}: {err}",
                                loc.pick("载入 3D 模型失败", "Failed to load 3D model")
                            );
                        }
                    }
                }
            }
            StudioAction::SetRef3DShading(shading) => {
                self.ref3d_config.shading = shading;
                self.render_ref3d_preview();
                if self.ref3d_live_canvas_sync {
                    self.sync_ref3d_to_canvas(None, false);
                }
            }
            StudioAction::OrbitRef3D {
                dyaw_rad,
                dpitch_rad,
            } => {
                self.ref3d_config.yaw_rad += dyaw_rad;
                self.ref3d_config.pitch_rad =
                    (self.ref3d_config.pitch_rad + dpitch_rad).clamp(-1.42, 1.42);
                self.render_ref3d_preview();
                if self.ref3d_live_canvas_sync {
                    self.sync_ref3d_to_canvas(None, false);
                }
            }
            StudioAction::SetRef3DDistance(dist) => {
                self.ref3d_config.distance = dist.clamp(1.1, 10.0);
                self.render_ref3d_preview();
                if self.ref3d_live_canvas_sync {
                    self.sync_ref3d_to_canvas(None, false);
                }
            }
            StudioAction::SetRef3DFocalLength(mm) => {
                self.ref3d_config.focal_length_mm = mm.clamp(14.0, 150.0);
                self.render_ref3d_preview();
                if self.ref3d_live_canvas_sync {
                    self.sync_ref3d_to_canvas(None, false);
                }
            }
            StudioAction::SetRef3DLight {
                azimuth_deg,
                elevation_deg,
            } => {
                self.ref3d_config.light_azimuth_deg = azimuth_deg;
                self.ref3d_config.light_elevation_deg = elevation_deg.clamp(-20.0, 88.0);
                self.render_ref3d_preview();
                if self.ref3d_live_canvas_sync {
                    self.sync_ref3d_to_canvas(None, false);
                }
            }
            StudioAction::ToggleRef3DGroundGrid => {
                self.ref3d_config.show_ground_grid = !self.ref3d_config.show_ground_grid;
                self.render_ref3d_preview();
                if self.ref3d_live_canvas_sync {
                    self.sync_ref3d_to_canvas(None, false);
                }
            }
            StudioAction::ToggleRef3DLiveCanvas => {
                self.ref3d_live_canvas_sync = !self.ref3d_live_canvas_sync;
                if self.ref3d_live_canvas_sync {
                    self.sync_ref3d_to_canvas(None, false);
                }
            }
            StudioAction::ApplyMannequinPosePreset(preset) => {
                self.ref3d_builtin_kind = BuiltinModelKind::Mannequin;
                self.ref3d_external_scene = None;
                self.ref3d_pose = MannequinPose::from_preset(preset);
                self.ref3d_scene_cache =
                    build_builtin_scene(BuiltinModelKind::Mannequin, &self.ref3d_pose);
                self.render_ref3d_preview();
                if self.ref3d_live_canvas_sync {
                    self.sync_ref3d_to_canvas(None, false);
                }
            }
            StudioAction::SetMannequinPose(pose) => {
                self.ref3d_builtin_kind = BuiltinModelKind::Mannequin;
                self.ref3d_external_scene = None;
                self.ref3d_pose = pose;
                self.ref3d_scene_cache =
                    build_builtin_scene(BuiltinModelKind::Mannequin, &self.ref3d_pose);
                self.render_ref3d_preview();
                if self.ref3d_live_canvas_sync {
                    self.sync_ref3d_to_canvas(None, false);
                }
            }
            StudioAction::SyncRef3DToCanvas => {
                self.sync_ref3d_to_canvas(None, false);
            }
            StudioAction::BakeRef3DLineArtLayer => {
                self.sync_ref3d_to_canvas(Some(ShadingMode::LineArt), true);
            }
            StudioAction::ResetRef3DCamera => {
                let shading = self.ref3d_config.shading;
                let grid = self.ref3d_config.show_ground_grid;
                self.ref3d_config = Render3DConfig {
                    shading,
                    show_ground_grid: grid,
                    ..Render3DConfig::default()
                };
                self.render_ref3d_preview();
                if self.ref3d_live_canvas_sync {
                    self.sync_ref3d_to_canvas(None, false);
                }
            }
        }
    }

    fn delete_layer(&mut self, id: NodeId) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(root) = snap.node(snap.root_id) else {
            return;
        };
        if root.children.len() <= 1 || !root.children.contains(&id) {
            self.status_message = self
                .locale
                .pick("至少保留一个图层", "At least one layer is required")
                .to_owned();
            return;
        }
        let next_active = root.children.iter().copied().rfind(|&c| c != id);
        if self
            .router
            .store_mut()
            .commit(
                "main",
                self.locale.pick("删除图层", "Delete Layer"),
                AuthorKind::Human,
                KernelCommand::MutateSceneTree(TreeOp::DeleteNode { node_id: id }),
            )
            .is_ok()
        {
            if self.active_layer == id {
                if let Some(next_id) = next_active {
                    self.active_layer = next_id;
                }
            }
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
            self.status_message = self.locale.pick("已删除图层", "Deleted layer").to_owned();
        }
    }

    fn move_layer(&mut self, id: NodeId, up: bool) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(root) = snap.node(snap.root_id) else {
            return;
        };
        let Some(pos) = root.children.iter().position(|&c| c == id) else {
            return;
        };
        let target_idx = if up {
            if pos + 1 >= root.children.len() {
                return;
            }
            pos + 1
        } else {
            if pos == 0 {
                return;
            }
            pos - 1
        };
        if self
            .router
            .store_mut()
            .commit(
                "main",
                if up { "上移图层" } else { "下移图层" },
                AuthorKind::Human,
                KernelCommand::MutateSceneTree(TreeOp::ReorderNode {
                    node_id: id,
                    new_parent: snap.root_id,
                    new_index: target_idx,
                }),
            )
            .is_ok()
        {
            self.committed_dirty = true;
            self.status_message = if up {
                self.locale.pick("图层已上移", "Moved layer up").to_owned()
            } else {
                self.locale
                    .pick("图层已下移", "Moved layer down")
                    .to_owned()
            };
        }
    }

    fn clear_layer(&mut self, id: NodeId) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(id) else {
            return;
        };
        let Some(tiles) = node.tiles() else {
            return;
        };
        if tiles.is_empty() {
            return;
        }
        let deltas: Vec<TileDelta> = if self.selection.is_empty() {
            tiles
                .iter()
                .map(|(&coord, &tid)| TileDelta {
                    coord,
                    before: Some(tid),
                    after: None,
                })
                .collect()
        } else {
            let mut updated = Vec::new();
            for (&coord, &tid) in tiles.iter() {
                let Some(orig) = self.router.store().pool().get(tid) else {
                    continue;
                };
                let (ox, oy) = coord.pixel_origin();
                let mut next = (**orig).clone();
                let mut changed = false;
                for ly in 0..TILE_SIZE {
                    let dy = oy + ly as i32;
                    for lx in 0..TILE_SIZE {
                        let dx = ox + lx as i32;
                        let sel = self.selection.alpha_at(dx, dy);
                        if sel > 0.0 && next.get_pixel(lx, ly)[3] > 0 {
                            next.erase_pixel(lx, ly, sel);
                            changed = true;
                        }
                    }
                }
                if changed {
                    updated.push((coord, tid, next));
                }
            }
            let mut list = Vec::new();
            for (coord, before, buf) in updated {
                let after = self.router.store_mut().pool_mut().insert(buf);
                if Some(before) != after {
                    list.push(TileDelta {
                        coord,
                        before: Some(before),
                        after,
                    });
                }
            }
            list
        };
        if deltas.is_empty() {
            return;
        }
        let label = if self.selection.is_empty() {
            self.locale.pick("清空图层", "Clear Layer")
        } else {
            self.locale.pick("清除选区像素", "Clear Selection")
        };
        if self
            .router
            .store_mut()
            .commit(
                "main",
                label,
                AuthorKind::Human,
                KernelCommand::PatchRasterTiles {
                    layer_id: id,
                    deltas,
                    source_meta: None,
                },
            )
            .is_ok()
        {
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
            self.status_message = if self.selection.is_empty() {
                format!(
                    "{} 「{}」",
                    self.locale.pick("已清空图层", "Cleared layer"),
                    node.name
                )
            } else {
                format!(
                    "{} 「{}」",
                    self.locale.pick("已清除选区内像素", "Cleared selection in"),
                    node.name
                )
            };
        }
    }

    fn merge_layer_down(&mut self, upper_id: NodeId) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(root) = snap.node(snap.root_id) else {
            return;
        };
        let Some(pos) = root.children.iter().position(|&c| c == upper_id) else {
            return;
        };
        if pos == 0 {
            self.status_message = self
                .locale
                .pick("最底层无法继续向下合并", "Bottom layer cannot merge down")
                .to_owned();
            return;
        }
        let below_id = root.children[pos - 1];
        let (Some(upper), Some(below)) = (snap.node(upper_id), snap.node(below_id)) else {
            return;
        };
        let (Some(upper_tiles), Some(below_tiles)) = (upper.tiles(), below.tiles()) else {
            self.status_message = self
                .locale
                .pick(
                    "仅支持合并包含像素瓦片的图层",
                    "Only pixel layers can merge down",
                )
                .to_owned();
            return;
        };
        if !matches!(below.content, NodeContent::Raster { .. }) {
            self.status_message = self
                .locale
                .pick(
                    "下方目标层需为栅格图层",
                    "Target below must be a raster layer",
                )
                .to_owned();
            return;
        }

        let mut all_coords: Vec<TileCoord> = below_tiles.keys().copied().collect();
        for &coord in upper_tiles.keys() {
            if !all_coords.contains(&coord) {
                all_coords.push(coord);
            }
        }

        let upper_opacity = if upper.visible {
            upper.opacity.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let clip = upper.clipping_mask;
        let mode = upper.blend_mode;

        let mut new_bufs: Vec<(TileCoord, Option<_>, TileBuffer)> = Vec::new();
        {
            let pool = self.router.store().pool();
            for coord in all_coords {
                let before = below_tiles.get(&coord).copied();
                let below_buf = before
                    .and_then(|tid| pool.get(tid))
                    .map(|b| (**b).clone())
                    .unwrap_or_else(TileBuffer::new_empty);
                let Some(upper_tid) = upper_tiles.get(&coord) else {
                    continue;
                };
                let Some(upper_buf) = pool.get(*upper_tid) else {
                    continue;
                };
                if upper_opacity <= 0.0 {
                    continue;
                }
                let mut merged = below_buf.clone();
                for ly in 0..TILE_SIZE {
                    for lx in 0..TILE_SIZE {
                        let up_px = upper_buf.get_pixel(lx, ly);
                        if up_px[3] == 0 {
                            continue;
                        }
                        let dn_px = below_buf.get_pixel(lx, ly);
                        let dn = [
                            u16_to_f32(dn_px[0]),
                            u16_to_f32(dn_px[1]),
                            u16_to_f32(dn_px[2]),
                            u16_to_f32(dn_px[3]),
                        ];
                        let mask = if clip { dn[3].clamp(0.0, 1.0) } else { 1.0 };
                        let scale = upper_opacity * mask;
                        if scale <= 0.0 {
                            continue;
                        }
                        let up = [
                            u16_to_f32(up_px[0]) * scale,
                            u16_to_f32(up_px[1]) * scale,
                            u16_to_f32(up_px[2]) * scale,
                            u16_to_f32(up_px[3]) * scale,
                        ];
                        let out = blend_premul_pixel(dn, up, mode);
                        merged.set_pixel(
                            lx,
                            ly,
                            [
                                f32_to_u16(out[0]),
                                f32_to_u16(out[1]),
                                f32_to_u16(out[2]),
                                f32_to_u16(out[3]),
                            ],
                        );
                    }
                }
                new_bufs.push((coord, before, merged));
            }
        }

        let mut deltas = Vec::new();
        for (coord, before, buf) in new_bufs {
            let after = self.router.store_mut().pool_mut().insert(buf);
            if before != after {
                deltas.push(TileDelta {
                    coord,
                    before,
                    after,
                });
            }
        }

        let mut cmds = Vec::new();
        if !deltas.is_empty() {
            cmds.push(KernelCommand::PatchRasterTiles {
                layer_id: below_id,
                deltas,
                source_meta: None,
            });
        }
        cmds.push(KernelCommand::MutateSceneTree(TreeOp::DeleteNode {
            node_id: upper_id,
        }));

        if self
            .router
            .store_mut()
            .commit(
                "main",
                self.locale.pick("向下合并图层", "Merge Layer Down"),
                AuthorKind::Human,
                KernelCommand::Transaction {
                    label: self
                        .locale
                        .pick("向下合并图层", "Merge Layer Down")
                        .to_owned(),
                    author: AuthorKind::Human,
                    commands: cmds,
                },
            )
            .is_ok()
        {
            self.active_layer = below_id;
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
            self.status_message = self
                .locale
                .pick(
                    "已向下合并图层 (Cmd/Ctrl+Z 可一键撤回)",
                    "Merged layer down (Cmd/Ctrl+Z to undo)",
                )
                .to_owned();
        }
    }

    fn commit_layer_patch(&mut self, node_id: NodeId, patch: NodePropsPatch) {
        let _ = self.router.store_mut().commit(
            "main",
            "更新图层属性",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::SetNodeProps { node_id, patch }),
        );
        self.committed_dirty = true;
    }

    pub fn begin_pointer(&mut self, sx: f32, sy: f32, pressure: f32, timestamp_ms: f64) {
        let [dx, dy] = self.screen_to_doc(sx, sy);

        let hit_kind = self
            .free_transform
            .as_ref()
            .map(|ft| Self::hit_test_transform_handle(self, ft, sx, sy));
        if let (Some(kind), Some(ft)) = (hit_kind, &mut self.free_transform) {
            let center = ft.current_center();
            let ptr_vec = [dx - center[0], dy - center[1]];
            ft.drag = Some(TransformDragState {
                kind,
                start_doc: [dx, dy],
                start_tx: ft.tx,
                start_ty: ft.ty,
                start_sx: ft.scale_x,
                start_sy: ft.scale_y,
                start_rot: ft.rotation_rad,
                start_pointer_angle: ptr_vec[1].atan2(ptr_vec[0]),
                start_pointer_dist: ptr_vec[0].hypot(ptr_vec[1]).max(4.0),
            });
            self.drawing_active = true;
            return;
        }

        if dx < 0.0 || dy < 0.0 || dx >= CANVAS_W as f32 || dy >= CANVAS_H as f32 {
            return;
        }

        match self.tool {
            ActiveTool::SelectRect => {
                self.active_selection_drag = Some(SelectionDragState::Rect {
                    start: [dx, dy],
                    current: [dx, dy],
                });
                self.drawing_active = true;
            }
            ActiveTool::SelectLasso => {
                self.active_selection_drag = Some(SelectionDragState::Lasso {
                    points: vec![[dx, dy]],
                });
                self.drawing_active = true;
            }
            ActiveTool::MagicWand => {
                if let Ok(snap) = self.router.store().snapshot("main") {
                    let mut ref_layers = Vec::new();
                    for node in snap.nodes.values() {
                        if node.semantic.role == SemanticRole::LineArt {
                            ref_layers.push(node.id);
                        }
                    }
                    let count = self.selection.apply_magic_wand(
                        &snap,
                        self.router.store().pool(),
                        (dx as u32, dy as u32),
                        &ref_layers,
                        0.14,
                        self.selection_op,
                    );
                    self.rebuild_selection_contours();
                    self.status_message = format!(
                        "{} {count} px",
                        self.locale.pick("魔棒选区命中", "Magic wand selected")
                    );
                }
            }
            ActiveTool::Eyedropper => {
                if let Some(sampled) = self.sample_color_at_screen(sx, sy) {
                    self.color = sampled;
                    self.transparent_erase_mode = false;
                    self.push_recent_color(sampled);
                    self.eyedropper_loupe = Some(([sx, sy], sampled));
                    self.drawing_active = true;
                    self.status_message = format!(
                        "{}: #{:02X}{:02X}{:02X}",
                        self.locale.pick("吸管取色", "Sampled"),
                        (sampled[0] * 255.0).round() as u8,
                        (sampled[1] * 255.0).round() as u8,
                        (sampled[2] * 255.0).round() as u8,
                    );
                }
            }
            ActiveTool::FloodFill => {
                if let Ok(snap) = self.router.store().snapshot("main") {
                    let mut ref_layers = Vec::new();
                    for node in snap.nodes.values() {
                        if node.semantic.role == SemanticRole::LineArt {
                            ref_layers.push(node.id);
                        }
                    }
                    let ff = FloodFillParams {
                        reference_layers: ref_layers,
                        target_layer: self.active_layer,
                        seed_points: vec![(dx as u32, dy as u32)],
                        color: self.color,
                        tolerance: 0.12,
                        close_gap_px: 3,
                        expand_px: 1,
                        roi: None,
                    };
                    if let Some(output) = smart_flood_fill(&snap, self.router.store().pool(), &ff) {
                        let existing = snap
                            .node(self.active_layer)
                            .and_then(|n| n.tiles())
                            .cloned()
                            .unwrap_or_default();
                        let mut dirty_tiles = output.dirty_tiles;
                        if !self.selection.is_empty() {
                            for (&coord, buf) in &mut dirty_tiles {
                                Self::mask_tile_with_selection(
                                    coord,
                                    buf,
                                    existing.get(&coord).copied(),
                                    self.router.store().pool(),
                                    &self.selection,
                                );
                            }
                        }
                        let mut deltas = Vec::new();
                        for (coord, buf) in dirty_tiles {
                            let before = existing.get(&coord).copied();
                            let after = self.router.store_mut().pool_mut().insert(buf);
                            if before != after {
                                deltas.push(TileDelta {
                                    coord,
                                    before,
                                    after,
                                });
                            }
                        }
                        if !deltas.is_empty() {
                            let _ = self.router.store_mut().commit(
                                "main",
                                "参考层封闭填色",
                                AuthorKind::Human,
                                KernelCommand::PatchRasterTiles {
                                    layer_id: self.active_layer,
                                    deltas,
                                    source_meta: None,
                                },
                            );
                            self.committed_dirty = true;
                            self.status_message = format!(
                                "{} ({} px)",
                                self.locale.pick("封闭填色完成", "Flood fill complete"),
                                output.filled_pixel_count
                            );
                        }
                    }
                }
            }
            ActiveTool::VectorIntersectionEraser => {
                if let Ok(snap) = self.router.store().snapshot("main") {
                    if let Some(node) = snap.node(self.active_layer) {
                        if let NodeContent::Vector {
                            strokes,
                            cached_tiles,
                        } = &node.content
                        {
                            let mut next_id = strokes.iter().map(|s| s.id).max().unwrap_or(0) + 1;
                            let updated = erase_vector_strokes_at(
                                strokes,
                                [dx, dy],
                                self.brush_radius,
                                VectorEraseMode::UpToIntersection,
                                &mut next_id,
                            );
                            let mut ops: Vec<VectorOp> = strokes
                                .iter()
                                .map(|s| VectorOp::RemoveStroke { stroke_id: s.id })
                                .collect();
                            for s in &updated {
                                ops.push(VectorOp::AddStroke(s.clone()));
                            }
                            let mut scratch: HashMap<TileCoord, TileBuffer> = HashMap::new();
                            for stroke in &updated {
                                let preset = BrushPreset::from_id(
                                    &stroke.brush_preset_id,
                                    (stroke.width * 0.5).max(0.5),
                                );
                                let mut dg = DabGenerator::new();
                                dg.begin_stroke();
                                for (i, pt) in stroke.points.iter().enumerate() {
                                    let sp = StrokePoint {
                                        x: pt.x,
                                        y: pt.y,
                                        pressure: pt.pressure,
                                        tilt_x: pt.tilt_x,
                                        tilt_y: pt.tilt_y,
                                        time_ms: (i as f64) * 4.0,
                                    };
                                    for dab in dg.add_point(&preset, stroke.color, sp) {
                                        for coord in touched_tiles_for_dab(&dab) {
                                            let buf = scratch.entry(coord).or_default();
                                            rasterize_dab_into_tile(
                                                buf,
                                                coord,
                                                &dab,
                                                false,
                                                node.lock_alpha,
                                            );
                                        }
                                    }
                                }
                            }
                            let mut deltas = Vec::new();
                            for (coord, buf) in scratch {
                                let before = cached_tiles.get(&coord).copied();
                                let after = self.router.store_mut().pool_mut().insert(buf);
                                if before != after {
                                    deltas.push(TileDelta {
                                        coord,
                                        before,
                                        after,
                                    });
                                }
                            }
                            for coord in cached_tiles.keys() {
                                if !deltas.iter().any(|d| d.coord == *coord) {
                                    deltas.push(TileDelta {
                                        coord: *coord,
                                        before: cached_tiles.get(coord).copied(),
                                        after: None,
                                    });
                                }
                            }
                            let _ = self.router.store_mut().commit(
                                "main",
                                "矢量交点擦除",
                                AuthorKind::Human,
                                KernelCommand::MutateVectorStrokes {
                                    layer_id: self.active_layer,
                                    ops,
                                    tile_deltas: deltas,
                                },
                            );
                            self.committed_dirty = true;
                        } else {
                            self.status_message = self
                                .locale
                                .pick(
                                    "请先选中矢量图层再使用矢量交点擦",
                                    "Select a Vector layer to use Vector Eraser",
                                )
                                .to_owned();
                        }
                    }
                }
            }
            ActiveTool::Smudge | ActiveTool::Watercolor => {
                if let Ok(snap) = self.router.store().snapshot("main") {
                    if let Some(node) = snap.node(self.active_layer) {
                        if let Some(tiles) = node.tiles() {
                            self.smudge_tiles.clear();
                            for (&coord, &tid) in tiles.iter() {
                                if let Some(buf) = self.router.store().pool().get(tid) {
                                    self.smudge_tiles.insert(coord, (**buf).clone());
                                }
                            }
                            self.smudge_state = SmudgeState::new();
                            self.smudge_dirty = true;
                            self.drawing_active = true;
                            self.last_doc_pos = Some([dx, dy]);
                            self.clear_overlay();
                            let cfg = self.active_smudge_config();
                            apply_smudge_dab(
                                &mut self.smudge_tiles,
                                &mut self.smudge_state,
                                &cfg,
                                dx,
                                dy,
                                self.brush_radius,
                                node.lock_alpha,
                            );
                            self.sync_smudge_overlay_region(dx, dy, self.brush_radius);
                        }
                    }
                }
            }
            ActiveTool::Pen
            | ActiveTool::Pencil
            | ActiveTool::Marker
            | ActiveTool::Airbrush
            | ActiveTool::Eraser => {
                let erase = self.is_erase_active();
                if let Ok(snap) = self.router.store().snapshot("main") {
                    if let Ok(session) = LiveStrokeSession::begin(&snap, self.active_layer, erase) {
                        self.live_session = Some(session);
                        self.drawing_active = true;
                        self.stabilizer = Stabilizer::from_sai2_level(self.stabilizer_level);
                        self.predictor.reset();
                        self.dab_gen.begin_stroke();
                        self.stroke_points_count = 0;
                        self.active_stroke_points.clear();
                        self.last_doc_pos = Some([dx, dy]);
                        self.clear_overlay();
                        self.move_pointer(sx, sy, pressure, timestamp_ms);
                    } else {
                        self.status_message = self
                            .locale
                            .pick(
                                "当前图层不是栅格图层，请切换或新建栅格图层",
                                "Active layer is not a Raster layer",
                            )
                            .to_owned();
                    }
                }
            }
        }
    }

    pub fn move_pointer(&mut self, sx: f32, sy: f32, pressure: f32, timestamp_ms: f64) {
        if !self.drawing_active {
            return;
        }
        let [dx, dy] = self.screen_to_doc(sx, sy);
        if let Some(ft) = &mut self.free_transform {
            if let Some(drag) = &ft.drag {
                match drag.kind {
                    TransformDragKind::Move => {
                        ft.tx = drag.start_tx + (dx - drag.start_doc[0]);
                        ft.ty = drag.start_ty + (dy - drag.start_doc[1]);
                    }
                    TransformDragKind::Rotate => {
                        let center = [
                            ft.orig_center()[0] + drag.start_tx,
                            ft.orig_center()[1] + drag.start_ty,
                        ];
                        let ang = (dy - center[1]).atan2(dx - center[0]);
                        ft.rotation_rad = drag.start_rot + (ang - drag.start_pointer_angle);
                    }
                    TransformDragKind::Corner(_) => {
                        let center = [
                            ft.orig_center()[0] + drag.start_tx,
                            ft.orig_center()[1] + drag.start_ty,
                        ];
                        let cur_dist = (dx - center[0]).hypot(dy - center[1]).max(4.0);
                        let ratio = (cur_dist / drag.start_pointer_dist).clamp(0.1, 8.0);
                        ft.scale_x = (drag.start_sx * ratio).clamp(0.1, 8.0);
                        ft.scale_y = (drag.start_sy * ratio).clamp(0.1, 8.0);
                    }
                }
            }
            self.sync_free_transform_overlay();
            return;
        }
        if let Some(drag) = &mut self.active_selection_drag {
            let clamped = [
                dx.clamp(0.0, CANVAS_W as f32),
                dy.clamp(0.0, CANVAS_H as f32),
            ];
            match drag {
                SelectionDragState::Rect { current, .. } => *current = clamped,
                SelectionDragState::Lasso { points } => {
                    if let Some(last) = points.last() {
                        if (clamped[0] - last[0]).hypot(clamped[1] - last[1]) >= 2.5 {
                            points.push(clamped);
                        }
                    } else {
                        points.push(clamped);
                    }
                }
            }
            return;
        }
        if self.tool == ActiveTool::Eyedropper {
            if let Some(sampled) = self.sample_color_at_screen(sx, sy) {
                self.color = sampled;
                self.eyedropper_loupe = Some(([sx, sy], sampled));
            }
            return;
        }
        self.last_doc_pos = Some([dx, dy]);

        if matches!(self.tool, ActiveTool::Smudge | ActiveTool::Watercolor) && self.smudge_dirty {
            let lock_alpha = self
                .router
                .store()
                .snapshot("main")
                .ok()
                .and_then(|s| s.node(self.active_layer).map(|n| n.lock_alpha))
                .unwrap_or(false);
            let cfg = self.active_smudge_config();
            apply_smudge_dab(
                &mut self.smudge_tiles,
                &mut self.smudge_state,
                &cfg,
                dx,
                dy,
                self.brush_radius,
                lock_alpha,
            );
            self.sync_smudge_overlay_region(dx, dy, self.brush_radius);
            return;
        }

        let sp = self.stabilizer.push(StrokePoint {
            x: dx,
            y: dy,
            pressure,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: timestamp_ms,
        });
        self.predictor.push(sp);
        self.stroke_points_count += 1;
        self.active_stroke_points.push(sp);

        let preset = self.current_preset();
        let erase = self.is_erase_active();
        let dabs = self.dab_gen.add_point(&preset, self.color, sp);
        let custom_tip = self.custom_tips.get(&self.active_tip_id);
        {
            let sel_ref = (!self.selection.is_empty()).then_some(&self.selection);
            if let Ok(snap) = self.router.store().snapshot("main") {
                if let Some(session) = &mut self.live_session {
                    for dab in &dabs {
                        session.paint_dab_masked_with_assets(
                            &snap,
                            self.router.store().pool(),
                            dab,
                            sel_ref,
                            None,
                            custom_tip,
                        );
                    }
                }
            }
        }
        for dab in &dabs {
            self.stamp_overlay_dab(dab, erase);
        }
    }

    pub fn end_pointer(&mut self) {
        if !self.drawing_active {
            return;
        }
        self.drawing_active = false;

        if let Some(ft) = &mut self.free_transform {
            ft.drag = None;
            return;
        }

        if let Some(drag) = self.active_selection_drag.take() {
            match drag {
                SelectionDragState::Rect { start, current } => {
                    let x0 = start[0].min(current[0]).floor().clamp(0.0, CANVAS_W as f32) as u32;
                    let y0 = start[1].min(current[1]).floor().clamp(0.0, CANVAS_H as f32) as u32;
                    let x1 = start[0].max(current[0]).ceil().clamp(0.0, CANVAS_W as f32) as u32;
                    let y1 = start[1].max(current[1]).ceil().clamp(0.0, CANVAS_H as f32) as u32;
                    if x1 > x0 && y1 > y0 {
                        self.selection
                            .apply_rect(RectU32::new(x0, y0, x1 - x0, y1 - y0), self.selection_op);
                    } else if self.selection_op == SelectionOp::Replace {
                        self.selection.clear();
                    }
                }
                SelectionDragState::Lasso { points } => {
                    self.selection
                        .apply_lasso_polygon(&points, self.selection_op);
                }
            }
            self.rebuild_selection_contours();
            let px = self.selection.selected_pixel_count();
            self.status_message = if px > 0 {
                format!(
                    "{} ({px} px · {})",
                    self.locale.pick("选区已更新", "Selection updated"),
                    self.locale.pick(
                        "可作画或按 Cmd/Ctrl+T 自由变换",
                        "Paint inside or Cmd/Ctrl+T to transform"
                    )
                )
            } else {
                self.locale.pick("选区为空", "Selection empty").to_owned()
            };
            return;
        }

        if self.tool == ActiveTool::Eyedropper {
            self.eyedropper_loupe = None;
            return;
        }

        if let Some(doc) = self.last_doc_pos.take() {
            self.last_stroke_end_doc = Some(doc);
        }

        if matches!(self.tool, ActiveTool::Smudge | ActiveTool::Watercolor) && self.smudge_dirty {
            self.smudge_dirty = false;
            if let Ok(snap) = self.router.store().snapshot("main") {
                let existing = snap
                    .node(self.active_layer)
                    .and_then(|n| n.tiles())
                    .cloned()
                    .unwrap_or_default();
                let mut deltas = Vec::new();
                for (coord, mut buf) in std::mem::take(&mut self.smudge_tiles) {
                    let before = existing.get(&coord).copied();
                    if !self.selection.is_empty() {
                        Self::mask_tile_with_selection(
                            coord,
                            &mut buf,
                            before,
                            self.router.store().pool(),
                            &self.selection,
                        );
                    }
                    let after = self.router.store_mut().pool_mut().insert(buf);
                    if before != after {
                        deltas.push(TileDelta {
                            coord,
                            before,
                            after,
                        });
                    }
                }
                if !deltas.is_empty() {
                    let label = if self.tool == ActiveTool::Watercolor {
                        "水彩混色笔迹"
                    } else {
                        "涂抹笔迹"
                    };
                    let _ = self.router.store_mut().commit(
                        "main",
                        label,
                        AuthorKind::Human,
                        KernelCommand::PatchRasterTiles {
                            layer_id: self.active_layer,
                            deltas,
                            source_meta: None,
                        },
                    );
                    self.committed_dirty = true;
                }
            }
            self.clear_overlay();
            return;
        }

        // Catch up any remaining lag from SAI2 weighted/pull-string stabilizer on pen-up.
        let tail = self.stabilizer.flush_tail();
        if !tail.is_empty() {
            let preset = self.current_preset();
            let erase = self.is_erase_active();
            let snap_opt = self.router.store().snapshot("main").ok();
            let custom_tip = self.custom_tips.get(&self.active_tip_id).cloned();
            for pt in tail {
                self.stroke_points_count += 1;
                self.active_stroke_points.push(pt);
                let dabs = self.dab_gen.add_point(&preset, self.color, pt);
                {
                    let sel_ref = (!self.selection.is_empty()).then_some(&self.selection);
                    if let (Some(snap), Some(session)) = (&snap_opt, &mut self.live_session) {
                        for dab in &dabs {
                            session.paint_dab_masked_with_assets(
                                snap,
                                self.router.store().pool(),
                                dab,
                                sel_ref,
                                None,
                                custom_tip.as_ref(),
                            );
                        }
                    }
                }
                for dab in &dabs {
                    self.stamp_overlay_dab(dab, erase);
                }
            }
        }

        if let Some(session) = self.live_session.take() {
            let preset = self.current_preset();
            let preset_id = preset.id.clone();
            let pts = self.stroke_points_count;
            let _ = session.commit(
                self.router.store_mut(),
                "main",
                AuthorKind::Human,
                preset_id.clone(),
                pts,
            );
            let recorded_pts = std::mem::take(&mut self.active_stroke_points);
            self.trajectory.record_stroke(
                self.active_layer.0,
                &preset_id,
                self.color,
                self.brush_radius,
                self.brush_opacity,
                self.brush_hardness,
                self.is_erase_active(),
                &recorded_pts,
            );
            self.committed_dirty = true;
        } else {
            self.active_stroke_points.clear();
        }
        self.clear_overlay();
        self.dab_gen.end_stroke();
        self.predictor.reset();
    }

    /// Commits a straight line stroke from the previous stroke end point to `(sx, sy)` (`Shift`+Click).
    pub fn draw_straight_line_to(&mut self, sx: f32, sy: f32, pressure: f32, timestamp_ms: f64) {
        let [dx, dy] = self.screen_to_doc(sx, sy);
        if dx < 0.0 || dy < 0.0 || dx >= CANVAS_W as f32 || dy >= CANVAS_H as f32 {
            return;
        }
        let Some([x0, y0]) = self.last_stroke_end_doc else {
            self.begin_pointer(sx, sy, pressure, timestamp_ms);
            self.end_pointer();
            return;
        };
        if !matches!(
            self.tool,
            ActiveTool::Pen
                | ActiveTool::Pencil
                | ActiveTool::Marker
                | ActiveTool::Airbrush
                | ActiveTool::Eraser
        ) {
            self.begin_pointer(sx, sy, pressure, timestamp_ms);
            self.end_pointer();
            return;
        }
        let erase = self.is_erase_active();
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Ok(mut session) = LiveStrokeSession::begin(&snap, self.active_layer, erase) else {
            return;
        };
        let preset = self.current_preset();
        let mut dg = DabGenerator::new();
        dg.begin_stroke();
        let dist = (dx - x0).hypot(dy - y0);
        let steps = (dist / 2.0).ceil().clamp(2.0, 512.0) as usize;
        let mut line_pts = Vec::with_capacity(steps + 1);
        let sel_ref = (!self.selection.is_empty()).then_some(&self.selection);
        for i in 0..=steps {
            let t = (i as f32) / (steps as f32);
            let sp = StrokePoint {
                x: x0 + (dx - x0) * t,
                y: y0 + (dy - y0) * t,
                pressure,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: timestamp_ms + f64::from(i as u32) * 2.0,
            };
            line_pts.push(sp);
            for dab in dg.add_point(&preset, self.color, sp) {
                session.paint_dab_masked(&snap, self.router.store().pool(), &dab, sel_ref);
            }
        }
        let _ = session.commit(
            self.router.store_mut(),
            "main",
            AuthorKind::Human,
            preset.id.clone(),
            steps + 1,
        );
        self.trajectory.record_stroke(
            self.active_layer.0,
            &preset.id,
            self.color,
            self.brush_radius,
            self.brush_opacity,
            self.brush_hardness,
            erase,
            &line_pts,
        );
        self.last_stroke_end_doc = Some([dx, dy]);
        self.committed_dirty = true;
    }

    #[must_use]
    pub fn screen_to_doc(&self, sx: f32, sy: f32) -> [f32; 2] {
        let zoom = self.zoom.max(0.05);
        let cx = (CANVAS_W as f32) * 0.5;
        let cy = (CANVAS_H as f32) * 0.5;
        let center_sx = self.pan[0] + cx * zoom;
        let center_sy = self.pan[1] + cy * zoom;
        let dx = (sx - center_sx) / zoom;
        let dy = (sy - center_sy) / zoom;
        let (s, c) = self.rotation_rad.sin_cos();
        let mut ux = dx * c + dy * s;
        let uy = -dx * s + dy * c;
        if self.flip_h {
            ux = -ux;
        }
        [ux + cx, uy + cy]
    }

    #[must_use]
    pub fn doc_to_screen(&self, dx: f32, dy: f32) -> [f32; 2] {
        let zoom = self.zoom.max(0.05);
        let cx = (CANVAS_W as f32) * 0.5;
        let cy = (CANVAS_H as f32) * 0.5;
        let mut fx = dx - cx;
        let fy = dy - cy;
        if self.flip_h {
            fx = -fx;
        }
        let (s, c) = self.rotation_rad.sin_cos();
        let rx = fx * c - fy * s;
        let ry = fx * s + fy * c;
        [
            self.pan[0] + (cx + rx) * zoom,
            self.pan[1] + (cy + ry) * zoom,
        ]
    }

    const fn is_erase_active(&self) -> bool {
        self.tool as u8 == ActiveTool::Eraser as u8 || self.transparent_erase_mode
    }

    fn active_smudge_config(&self) -> SmudgeConfig {
        if self.tool == ActiveTool::Watercolor {
            SmudgeConfig {
                persistence: self.watercolor_persistence,
                strength: self.brush_opacity.clamp(0.15, 1.0),
                hardness: self.brush_hardness.min(0.65),
                paint_load: [
                    self.color[0],
                    self.color[1],
                    self.color[2],
                    (1.0 - self.watercolor_dilution * 0.75).clamp(0.15, 0.95),
                ],
            }
        } else {
            SmudgeConfig {
                hardness: self.brush_hardness.min(0.65),
                strength: self.brush_opacity.clamp(0.25, 1.0),
                ..SmudgeConfig::default()
            }
        }
    }

    fn current_preset(&self) -> BrushPreset {
        let mut preset = match self.tool {
            ActiveTool::Pencil => BrushPreset::default_pencil(self.brush_radius),
            ActiveTool::Marker => BrushPreset::default_marker(self.brush_radius),
            ActiveTool::Airbrush => BrushPreset::default_airbrush(self.brush_radius),
            _ => BrushPreset::default_pen(self.brush_radius),
        };
        preset.opacity = self.brush_opacity;
        preset.hardness = self.brush_hardness;
        preset.texture_kind = self.brush_texture;
        preset.texture_strength = if self.brush_texture == BrushTextureKind::None {
            0.0
        } else {
            self.brush_texture_strength
        };
        preset.tip_id = self.active_tip_id.clone();
        preset.roundness = self.brush_roundness;
        preset.rotation = self.brush_rotation;
        preset.angle_follow = self.brush_angle_follow;
        preset.scatter = self.brush_scatter;
        preset.size_jitter = self.brush_size_jitter;
        preset.angle_jitter = self.brush_angle_jitter;
        preset
    }

    fn clear_overlay(&mut self) {
        self.overlay_rgba.fill(0);
        self.overlay_dirty = true;
    }

    fn sync_smudge_overlay_region(&mut self, cx: f32, cy: f32, radius: f32) {
        let pad = radius.ceil() as i32 + 2;
        let x0 = (cx.floor() as i32 - pad).max(0);
        let x1 = (cx.ceil() as i32 + pad).min(CANVAS_W as i32 - 1);
        let y0 = (cy.floor() as i32 - pad).max(0);
        let y1 = (cy.ceil() as i32 + pad).min(CANVAS_H as i32 - 1);
        if x0 > x1 || y0 > y1 {
            return;
        }
        for py in y0..=y1 {
            for px in x0..=x1 {
                let coord = TileCoord::from_pixel(px, py);
                let Some(tile) = self.smudge_tiles.get(&coord) else {
                    continue;
                };
                let (ox, oy) = coord.pixel_origin();
                let lx = (px - ox) as u32;
                let ly = (py - oy) as u32;
                let raw = tile.get_pixel(lx, ly);
                let a = u16_to_f32(raw[3]).clamp(0.0, 1.0);
                let idx = ((py as u32 * CANVAS_W + px as u32) as usize) * 4;
                if a > 1e-4 {
                    self.overlay_rgba[idx] = linear_to_srgb_u8(u16_to_f32(raw[0]) / a);
                    self.overlay_rgba[idx + 1] = linear_to_srgb_u8(u16_to_f32(raw[1]) / a);
                    self.overlay_rgba[idx + 2] = linear_to_srgb_u8(u16_to_f32(raw[2]) / a);
                    self.overlay_rgba[idx + 3] = (a * 255.0).round() as u8;
                }
            }
        }
        self.overlay_dirty = true;
    }

    fn stamp_overlay_dab(&mut self, dab: &BrushDab, erase: bool) {
        let pad = dab.radius.ceil() as i32 + 1;
        let x0 = (dab.x.floor() as i32 - pad).max(0);
        let x1 = (dab.x.ceil() as i32 + pad).min(CANVAS_W as i32 - 1);
        let y0 = (dab.y.floor() as i32 - pad).max(0);
        let y1 = (dab.y.ceil() as i32 + pad).min(CANVAS_H as i32 - 1);
        if x0 > x1 || y0 > y1 {
            return;
        }
        let r = dab.radius.max(0.5);
        let roundness = dab.roundness.clamp(0.05, 1.0);
        let (sin_r, cos_r) = (-dab.rotation).sin_cos();
        let inner_norm = dab.hardness.clamp(0.0, 0.99);
        let edge_norm = (1.0 + 0.5 / r) - inner_norm;
        let custom_tip = self.custom_tips.get(&self.active_tip_id);
        let sr = (dab.color[0].clamp(0.0, 1.0) * 255.0).round();
        let sg = (dab.color[1].clamp(0.0, 1.0) * 255.0).round();
        let sb = (dab.color[2].clamp(0.0, 1.0) * 255.0).round();

        for py in y0..=y1 {
            let dy = (py as f32 + 0.5) - dab.y;
            for px in x0..=x1 {
                let dx = (px as f32 + 0.5) - dab.x;
                let (rx, ry) = if dab.rotation.abs() > 1e-4 {
                    ((dx * cos_r - dy * sin_r) / r, (dx * sin_r + dy * cos_r) / r)
                } else {
                    (dx / r, dy / r)
                };
                let ny = ry / roundness;
                let falloff = if let Some(tip) = custom_tip {
                    tip.sample_normalized(rx, ny)
                } else {
                    let norm_dist = rx.hypot(ny);
                    if norm_dist >= 1.0 + 0.5 / r {
                        continue;
                    }
                    if norm_dist <= inner_norm {
                        1.0
                    } else {
                        let t = ((norm_dist - inner_norm) / edge_norm.max(0.01)).clamp(0.0, 1.0);
                        1.0 - t * t * (3.0 - 2.0 * t)
                    }
                };
                if falloff <= 0.0 {
                    continue;
                }
                let sel_alpha = if self.selection.is_empty() {
                    1.0
                } else {
                    self.selection.alpha_at(px, py)
                };
                let tex_mul = sample_brush_texture(
                    dab.texture_kind,
                    px,
                    py,
                    dab.texture_scale,
                    dab.texture_strength,
                    None,
                );
                let sa = (dab.opacity * falloff * sel_alpha * tex_mul).clamp(0.0, 1.0);
                if sa <= 0.0 {
                    continue;
                }
                let idx = ((py as u32 * CANVAS_W + px as u32) as usize) * 4;
                if erase {
                    let keep = 1.0 - sa;
                    self.overlay_rgba[idx + 3] =
                        (f32::from(self.overlay_rgba[idx + 3]) * keep).round() as u8;
                } else {
                    let da = f32::from(self.overlay_rgba[idx + 3]) / 255.0;
                    let out_a = sa + da * (1.0 - sa);
                    if out_a > 1e-4 {
                        self.overlay_rgba[idx] =
                            ((sr * sa + f32::from(self.overlay_rgba[idx]) * da * (1.0 - sa))
                                / out_a)
                                .clamp(0.0, 255.0) as u8;
                        self.overlay_rgba[idx + 1] =
                            ((sg * sa + f32::from(self.overlay_rgba[idx + 1]) * da * (1.0 - sa))
                                / out_a)
                                .clamp(0.0, 255.0) as u8;
                        self.overlay_rgba[idx + 2] =
                            ((sb * sa + f32::from(self.overlay_rgba[idx + 2]) * da * (1.0 - sa))
                                / out_a)
                                .clamp(0.0, 255.0) as u8;
                        self.overlay_rgba[idx + 3] = (out_a * 255.0).round() as u8;
                    }
                }
            }
        }
        self.overlay_dirty = true;
    }

    fn trigger_demo_ai_proposal(&mut self) {
        let proposal_id = "ai-cel-shadow".to_owned();
        if self.active_proposal_id.is_some() {
            return;
        }
        if self
            .router
            .dispatch(
                "proposal_begin",
                serde_json::json!({
                    "proposal_id": proposal_id,
                    "title": "AI 赛璐璐阴影提案"
                }),
            )
            .is_err()
        {
            return;
        }
        if let Ok(created) = self.router.dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": format!("proposal/{proposal_id}"),
                "action": "create",
                "name": "AI 阴影提案",
                "kind": "vector",
                "semantic_role": "Shadow",
                "blend_mode": "Multiply",
                "clipping_mask": false
            }),
        ) {
            if let Some(layer_id) = created["node_id"].as_u64() {
                let _ = self.router.dispatch(
                    "vector_draw_strokes",
                    serde_json::json!({
                        "branch": format!("proposal/{proposal_id}"),
                        "layer_id": layer_id,
                        "brush_preset": "airbrush",
                        "radius": 28.0,
                        "color": [0.22, 0.24, 0.56, 0.55],
                        "keypoints": [[280.0, 280.0], [440.0, 440.0], [600.0, 580.0], [740.0, 460.0]],
                        "envelope": { "kind": "TaperBoth", "min_end": 0.25 }
                    }),
                );
            }
        }
        self.active_proposal_id = Some(proposal_id);
        self.proposal_dirty = true;
        self.status_message = self
            .locale
            .pick(
                "AI 提案已就绪 · 可切换叠加/分屏对比后按 Enter 采纳或 Esc 放弃",
                "AI Proposal ready · Enter to accept, Esc to discard",
            )
            .to_owned();
    }

    fn rebuild_selection_contours(&mut self) {
        self.selection_contours_doc = self.selection.boundary_segments(2);
    }

    fn mask_tile_with_selection(
        coord: TileCoord,
        modified: &mut TileBuffer,
        before_id: Option<TileId>,
        pool: &dyn TileSource,
        selection: &SelectionMask,
    ) {
        let orig = before_id
            .and_then(|tid| pool.get_tile(tid))
            .map(|a| (**a).clone())
            .unwrap_or_default();
        let (ox, oy) = coord.pixel_origin();
        for ly in 0..TILE_SIZE {
            let dy = oy + ly as i32;
            for lx in 0..TILE_SIZE {
                let dx = ox + lx as i32;
                if selection.alpha_at(dx, dy) <= 0.0 {
                    modified.set_pixel(lx, ly, orig.get_pixel(lx, ly));
                }
            }
        }
    }

    fn execute_key_command(&mut self, cmd: KeyCommand, viewport_w: f32, viewport_h: f32) {
        let action = match cmd {
            KeyCommand::ToolPen => StudioAction::SelectTool(ActiveTool::Pen),
            KeyCommand::ToolPencil => StudioAction::SelectTool(ActiveTool::Pencil),
            KeyCommand::ToolMarker => StudioAction::SelectTool(ActiveTool::Marker),
            KeyCommand::ToolWatercolor => StudioAction::SelectTool(ActiveTool::Watercolor),
            KeyCommand::ToolAirbrush => StudioAction::SelectTool(ActiveTool::Airbrush),
            KeyCommand::ToolSmudge => StudioAction::SelectTool(ActiveTool::Smudge),
            KeyCommand::ToolEraser => StudioAction::SelectTool(ActiveTool::Eraser),
            KeyCommand::ToolFloodFill => StudioAction::SelectTool(ActiveTool::FloodFill),
            KeyCommand::ToolVectorEraser => {
                StudioAction::SelectTool(ActiveTool::VectorIntersectionEraser)
            }
            KeyCommand::ToolEyedropper => StudioAction::SelectTool(ActiveTool::Eyedropper),
            KeyCommand::ToolSelectRect => StudioAction::SelectTool(ActiveTool::SelectRect),
            KeyCommand::ToolSelectLasso => StudioAction::SelectTool(ActiveTool::SelectLasso),
            KeyCommand::ToolMagicWand => StudioAction::SelectTool(ActiveTool::MagicWand),
            KeyCommand::Undo => StudioAction::Undo,
            KeyCommand::Redo => StudioAction::Redo,
            KeyCommand::ClearActiveLayer => StudioAction::ClearLayer(self.active_layer),
            KeyCommand::SaveProject => StudioAction::SaveProject,
            KeyCommand::LoadProject => StudioAction::LoadProject,
            KeyCommand::ExportPsd => StudioAction::ExportPsd,
            KeyCommand::ResetView => StudioAction::ResetView,
            KeyCommand::ToggleFlipHorizontal => StudioAction::ToggleFlipHorizontal,
            KeyCommand::ResetRotation => StudioAction::ResetRotation,
            KeyCommand::SwapColors => StudioAction::SwapColors,
            KeyCommand::ToggleTransparentColor => StudioAction::ToggleTransparentColor,
            KeyCommand::BrushSizeDown => {
                StudioAction::SetRadius((self.brush_radius - 2.0).max(1.0))
            }
            KeyCommand::BrushSizeUp => StudioAction::SetRadius((self.brush_radius + 2.0).min(64.0)),
            KeyCommand::ToggleImmersive => StudioAction::ToggleImmersive,
            KeyCommand::ToggleLeftDock => StudioAction::ToggleLeftDock,
            KeyCommand::ToggleRightDock => StudioAction::ToggleRightDock,
            KeyCommand::SelectAll => StudioAction::SelectAll,
            KeyCommand::Deselect => StudioAction::Deselect,
            KeyCommand::InvertSelection => StudioAction::InvertSelection,
            KeyCommand::FreeTransform => StudioAction::BeginFreeTransform,
            KeyCommand::ConfirmModal => {
                if self.free_transform.is_some() {
                    StudioAction::CommitFreeTransform
                } else {
                    StudioAction::ProposalAccept
                }
            }
            KeyCommand::CancelModal => {
                if self.free_transform.is_some() {
                    StudioAction::CancelFreeTransform
                } else if self.active_proposal_id.is_some() {
                    StudioAction::ProposalReject
                } else if self.active_popover != ActivePopover::None {
                    StudioAction::ClosePopovers
                } else {
                    StudioAction::Deselect
                }
            }
            KeyCommand::ToggleTheme => StudioAction::ToggleTheme,
        };
        self.apply_action(action, viewport_w, viewport_h);
    }

    fn begin_free_transform(&mut self) {
        if self.free_transform.is_some() {
            return;
        }
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return;
        };
        let Some(tiles) = node.tiles() else {
            self.status_message = self
                .locale
                .pick(
                    "自由变换仅支持栅格图层",
                    "Free Transform requires a Raster layer",
                )
                .to_owned();
            return;
        };
        if tiles.is_empty() {
            self.status_message = self
                .locale
                .pick("当前图层为空，无可变换像素", "Active layer is empty")
                .to_owned();
            return;
        }

        let pool = self.router.store().pool();
        let has_sel = !self.selection.is_empty();
        let search_bounds = self
            .selection
            .bounds()
            .unwrap_or_else(|| RectU32::new(0, 0, CANVAS_W, CANVAS_H));

        let mut base_tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
        for (&coord, &tid) in tiles.iter() {
            if let Some(buf) = pool.get(tid) {
                base_tiles.insert(coord, (**buf).clone());
            }
        }

        let mut min_x = u32::MAX;
        let mut min_y = u32::MAX;
        let mut max_x = 0u32;
        let mut max_y = 0u32;
        let mut any_pixel = false;

        let sx0 = search_bounds.x;
        let sy0 = search_bounds.y;
        let sx1 = (search_bounds.x + search_bounds.width).min(CANVAS_W);
        let sy1 = (search_bounds.y + search_bounds.height).min(CANVAS_H);

        for (&coord, buf) in &base_tiles {
            let (ox, oy) = coord.pixel_origin();
            let x0 = ox.max(sx0 as i32);
            let y0 = oy.max(sy0 as i32);
            let x1 = (ox + TILE_SIZE as i32).min(sx1 as i32);
            let y1 = (oy + TILE_SIZE as i32).min(sy1 as i32);
            for dy in y0..y1 {
                let ly = (dy - oy) as u32;
                for dx in x0..x1 {
                    if has_sel && !self.selection.is_selected(dx as u32, dy as u32) {
                        continue;
                    }
                    let lx = (dx - ox) as u32;
                    if buf.get_pixel(lx, ly)[3] > 0 {
                        any_pixel = true;
                        min_x = min_x.min(dx as u32);
                        min_y = min_y.min(dy as u32);
                        max_x = max_x.max(dx as u32);
                        max_y = max_y.max(dy as u32);
                    }
                }
            }
        }

        if !any_pixel {
            self.status_message = self
                .locale
                .pick(
                    "选区或当前图层内无非透明像素",
                    "No opaque pixels in selection/layer",
                )
                .to_owned();
            return;
        }

        let orig_bounds = RectU32::new(min_x, min_y, max_x - min_x + 1, max_y - min_y + 1);
        let bw = orig_bounds.width as usize;
        let bh = orig_bounds.height as usize;
        let mut source_rgba = vec![0u16; bw * bh * 4];

        for py in orig_bounds.y..(orig_bounds.y + orig_bounds.height) {
            for px in orig_bounds.x..(orig_bounds.x + orig_bounds.width) {
                if has_sel && !self.selection.is_selected(px, py) {
                    continue;
                }
                let coord = TileCoord::from_pixel(px as i32, py as i32);
                let Some(tile) = base_tiles.get_mut(&coord) else {
                    continue;
                };
                let (ox, oy) = coord.pixel_origin();
                let lx = (px as i32 - ox) as u32;
                let ly = (py as i32 - oy) as u32;
                let raw = tile.get_pixel(lx, ly);
                if raw[3] == 0 {
                    continue;
                }
                let idx =
                    (((py - orig_bounds.y) as usize) * bw + ((px - orig_bounds.x) as usize)) * 4;
                source_rgba[idx..idx + 4].copy_from_slice(&raw);
                tile.set_pixel(lx, ly, [0; 4]);
            }
        }

        self.free_transform = Some(FreeTransformSession {
            layer_id: self.active_layer,
            orig_bounds,
            source_rgba,
            base_tiles_without_lifted: base_tiles,
            tx: 0.0,
            ty: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation_rad: 0.0,
            drag: None,
        });
        self.committed_dirty = true;
        self.sync_free_transform_overlay();
        self.status_message = self
            .locale
            .pick(
                "自由变换已开启 · 拖动位移/四角缩放/顶部旋转 · Enter 确认 / Esc 取消",
                "Free Transform · Drag move / corners scale / top handle rotate · Enter / Esc",
            )
            .to_owned();
    }

    fn hit_test_transform_handle(
        ctrl: &Self,
        ft: &FreeTransformSession,
        sx: f32,
        sy: f32,
    ) -> TransformDragKind {
        let knob_doc = ft.rotate_knob_doc();
        let knob_scr = ctrl.doc_to_screen(knob_doc[0], knob_doc[1]);
        if (sx - knob_scr[0]).hypot(sy - knob_scr[1]) <= 14.0 {
            return TransformDragKind::Rotate;
        }
        let corners = ft.corners_doc();
        for (i, c) in corners.iter().enumerate() {
            let cs = ctrl.doc_to_screen(c[0], c[1]);
            if (sx - cs[0]).hypot(sy - cs[1]) <= 14.0 {
                return TransformDragKind::Corner(i);
            }
        }
        TransformDragKind::Move
    }

    fn sync_free_transform_overlay(&mut self) {
        self.overlay_rgba.fill(0);
        let Some(ft) = &self.free_transform else {
            self.overlay_dirty = true;
            return;
        };
        let (x0, y0, x1, y1) = ft.transformed_bounds_doc();
        for py in y0..=y1 {
            let row = (py as usize) * (CANVAS_W as usize);
            for px in x0..=x1 {
                let [u, v] = ft.doc_to_source_uv(px as f32 + 0.5, py as f32 + 0.5);
                let lin = ft.sample_bilinear_linear(u, v);
                let a = lin[3].clamp(0.0, 1.0);
                if a <= 1e-4 {
                    continue;
                }
                let idx = (row + px as usize) * 4;
                self.overlay_rgba[idx] = linear_to_srgb_u8(lin[0] / a);
                self.overlay_rgba[idx + 1] = linear_to_srgb_u8(lin[1] / a);
                self.overlay_rgba[idx + 2] = linear_to_srgb_u8(lin[2] / a);
                self.overlay_rgba[idx + 3] = (a * 255.0).round() as u8;
            }
        }
        self.overlay_dirty = true;
    }

    fn commit_free_transform(&mut self) {
        let Some(ft) = self.free_transform.take() else {
            return;
        };
        let Ok(snap) = self.router.store().snapshot("main") else {
            self.clear_overlay();
            return;
        };
        let existing = snap
            .node(ft.layer_id)
            .and_then(|n| n.tiles())
            .cloned()
            .unwrap_or_default();

        let mut merged_tiles = ft.base_tiles_without_lifted.clone();
        let (x0, y0, x1, y1) = ft.transformed_bounds_doc();
        for py in y0..=y1 {
            for px in x0..=x1 {
                let [u, v] = ft.doc_to_source_uv(px as f32 + 0.5, py as f32 + 0.5);
                let lin = ft.sample_bilinear_linear(u, v);
                let sa = lin[3].clamp(0.0, 1.0);
                if sa <= 1e-4 {
                    continue;
                }
                let coord = TileCoord::from_pixel(px, py);
                let (ox, oy) = coord.pixel_origin();
                let lx = (px - ox) as u32;
                let ly = (py - oy) as u32;
                let buf = merged_tiles.entry(coord).or_default();
                let dst_raw = buf.get_pixel(lx, ly);
                let inv = 1.0 - sa;
                buf.set_pixel(
                    lx,
                    ly,
                    [
                        f32_to_u16(lin[0] + u16_to_f32(dst_raw[0]) * inv),
                        f32_to_u16(lin[1] + u16_to_f32(dst_raw[1]) * inv),
                        f32_to_u16(lin[2] + u16_to_f32(dst_raw[2]) * inv),
                        f32_to_u16(sa + u16_to_f32(dst_raw[3]) * inv),
                    ],
                );
            }
        }

        let mut coords: Vec<TileCoord> = merged_tiles.keys().copied().collect();
        for &c in existing.keys() {
            if !coords.contains(&c) {
                coords.push(c);
            }
        }
        coords.sort();

        let mut deltas = Vec::new();
        for coord in coords {
            let before = existing.get(&coord).copied();
            let after = merged_tiles
                .remove(&coord)
                .and_then(|buf| self.router.store_mut().pool_mut().insert(buf));
            if before != after {
                deltas.push(TileDelta {
                    coord,
                    before,
                    after,
                });
            }
        }

        if !deltas.is_empty() {
            let _ = self.router.store_mut().commit(
                "main",
                self.locale.pick("自由变换", "Free Transform"),
                AuthorKind::Human,
                KernelCommand::PatchRasterTiles {
                    layer_id: ft.layer_id,
                    deltas,
                    source_meta: None,
                },
            );
            self.refresh_layer_thumbnails();
        }
        self.clear_overlay();
        self.selection.clear();
        self.rebuild_selection_contours();
        self.committed_dirty = true;
        self.status_message = self
            .locale
            .pick(
                "已应用自由变换 (Cmd/Ctrl+Z 可撤回)",
                "Applied Free Transform (Cmd/Ctrl+Z to undo)",
            )
            .to_owned();
    }

    fn cancel_free_transform(&mut self) {
        if self.free_transform.take().is_some() {
            self.clear_overlay();
            self.committed_dirty = true;
            self.status_message = self
                .locale
                .pick("已取消自由变换", "Canceled Free Transform")
                .to_owned();
        }
    }

    /// Starts the local loopback HTTP bridge on `port` (`0` picks an ephemeral port).
    pub fn start_bridge(&mut self, port: u16) -> Result<u16, String> {
        self.stop_bridge();
        match BridgeServer::start(
            port,
            (CANVAS_W, CANVAS_H),
            Arc::clone(&self.bridge_export_cache),
        ) {
            Ok(srv) => {
                let bound = srv.port();
                self.bridge_server = Some(srv);
                self.bridge_last_error = None;
                Ok(bound)
            }
            Err(err) => {
                self.bridge_last_error = Some(err.clone());
                Err(err)
            }
        }
    }

    /// Starts the Blender bridge using `SAIER_BRIDGE_PORT` or default `47392`, recording any error safely.
    pub fn start_bridge_default(&mut self) {
        let port = configured_bridge_port();
        if let Ok(bound) = self.start_bridge(port) {
            self.status_message = format!(
                "{} 127.0.0.1:{bound}",
                self.locale
                    .pick("Blender 实时桥接已就绪:", "Blender Live Bridge ready on")
            );
        } else if let Some(err) = &self.bridge_last_error {
            self.status_message = err.clone();
        }
    }

    pub fn stop_bridge(&mut self) {
        if let Some(mut srv) = self.bridge_server.take() {
            srv.stop();
        }
    }

    #[must_use]
    pub fn is_bridge_running(&self) -> bool {
        self.bridge_server.is_some()
    }

    #[must_use]
    pub fn bridge_port(&self) -> Option<u16> {
        self.bridge_server.as_ref().map(BridgeServer::port)
    }

    /// Drains any decoded Blender pushes queued by the background bridge thread.
    pub fn poll_bridge(&mut self) -> bool {
        let events = self
            .bridge_server
            .as_ref()
            .map(BridgeServer::poll_events)
            .unwrap_or_default();
        if events.is_empty() {
            return false;
        }
        for ev in events {
            self.apply_bridge_sync(ev);
        }
        true
    }

    /// Applies one decoded Blender sync payload into non-destructive `Reference` layers + perspective guide.
    pub fn apply_bridge_sync(&mut self, sync: BridgeDecodedSync) {
        let zh = self.locale == Locale::ZhCn;
        let pass_count = sync.passes.len();
        if let Some(ver) = sync.blender_version {
            self.bridge_last_blender_version = Some(ver);
        }

        for pass in sync.passes {
            let slot = pass.kind.slot_key();
            let layer_name = pass.kind.default_layer_name(zh);
            self.replace_or_create_reference_layer(
                slot,
                layer_name,
                SemanticRole::Reference,
                pass.blend_mode,
                pass.opacity,
                &pass.rgba,
                pass.width,
                pass.height,
                pass.auto_white_to_alpha,
            );
        }

        if sync.auto_perspective_guide {
            if let Some(cam) = sync.camera {
                self.perspective_guide = Some(compute_perspective_guide(&cam, CANVAS_W, CANVAS_H));
                self.perspective_source_label = format!("Blender · {}", sync.scene_name);
                self.perspective_enabled = true;
            }
        }

        self.refresh_layer_thumbnails();
        self.refresh_navigator_thumbnail();
        self.refresh_bridge_export_cache();
        self.committed_dirty = true;
        self.status_message = format!(
            "{} 「{}」({pass_count} {})",
            self.locale.pick("已同步 Blender", "Synced Blender"),
            sync.scene_name,
            self.locale.pick("通道", "pass(es)")
        );
    }

    /// Refreshes the shared PNG-export cache served by `GET /v1/canvas` for Blender pull.
    pub fn refresh_bridge_export_cache(&self) {
        let Some(composite) = self.composite_committed_rgba() else {
            return;
        };
        let active_rgba = self
            .render_single_layer_rgba(self.active_layer)
            .unwrap_or_else(|| vec![0u8; (CANVAS_W as usize) * (CANVAS_H as usize) * 4]);
        if let Ok(mut guard) = self.bridge_export_cache.lock() {
            guard.width = CANVAS_W;
            guard.height = CANVAS_H;
            guard.composite_rgba = composite;
            guard.active_layer_rgba = active_rgba;
        }
    }

    fn render_single_layer_rgba(&self, layer_id: NodeId) -> Option<Vec<u8>> {
        let snap = self.router.store().snapshot("main").ok()?;
        let root = snap.node(snap.root_id)?;
        if !root.children.contains(&layer_id) {
            return None;
        }
        let mut nodes = (*snap.nodes).clone();
        if let Some(root_mut) = nodes.get_mut(&snap.root_id) {
            let mut r = (**root_mut).clone();
            r.children = vec![layer_id];
            *root_mut = Arc::new(r);
        }
        if let Some(target_mut) = nodes.get_mut(&layer_id) {
            let mut n = (**target_mut).clone();
            n.visible = true;
            n.clipping_mask = false;
            *target_mut = Arc::new(n);
        }
        let isolated = DocumentSnapshot {
            revision_id: snap.revision_id,
            root_id: snap.root_id,
            nodes: Arc::new(nodes),
            canvas_size: snap.canvas_size,
            color_profile: snap.color_profile,
        };
        Some(composite_roi(
            &isolated,
            self.router.store().pool(),
            RectU32::new(0, 0, CANVAS_W, CANVAS_H),
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn replace_or_create_reference_layer(
        &mut self,
        slot_key: &str,
        layer_name: &str,
        role: SemanticRole,
        blend_mode: BlendMode,
        opacity: f32,
        rgba: &[u8],
        src_w: u32,
        src_h: u32,
        auto_white_to_alpha: bool,
    ) {
        if src_w == 0 || src_h == 0 || rgba.len() < (src_w as usize) * (src_h as usize) * 4 {
            return;
        }

        let mut target_layer = self.bridge_slot_layers.get(slot_key).copied();
        if let Some(lid) = target_layer {
            let still_exists = self
                .router
                .store()
                .snapshot("main")
                .ok()
                .and_then(|s| s.node(lid).cloned())
                .is_some();
            if !still_exists {
                target_layer = None;
            }
        }

        let mut commands = Vec::new();
        let layer_id = if let Some(lid) = target_layer {
            commands.push(KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                node_id: lid,
                patch: NodePropsPatch {
                    opacity: Some(opacity),
                    blend_mode: Some(blend_mode),
                    ..Default::default()
                },
            }));
            lid
        } else {
            let lid = self.router.store_mut().alloc_node_id();
            let insert_idx = self
                .router
                .store()
                .snapshot("main")
                .ok()
                .and_then(|s| s.node(s.root_id).map(|r| r.children.len().min(1)))
                .unwrap_or(0);
            commands.push(KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: lid,
                parent: NodeId(0),
                index: Some(insert_idx),
                name: layer_name.to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta {
                    role,
                    ..Default::default()
                },
            }));
            commands.push(KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                node_id: lid,
                patch: NodePropsPatch {
                    opacity: Some(opacity),
                    blend_mode: Some(blend_mode),
                    ..Default::default()
                },
            }));
            self.bridge_slot_layers.insert(slot_key.to_owned(), lid);
            lid
        };

        let existing_tiles = self
            .router
            .store()
            .snapshot("main")
            .ok()
            .and_then(|s| s.node(layer_id).and_then(|n| n.tiles().cloned()))
            .unwrap_or_default();

        // Aspect-preserving centered fit inside CANVAS_W x CANVAS_H
        let scale = ((CANVAS_W as f32) / (src_w as f32)).min((CANVAS_H as f32) / (src_h as f32));
        let dst_w = ((src_w as f32) * scale).round().max(1.0) as i32;
        let dst_h = ((src_h as f32) * scale).round().max(1.0) as i32;
        let off_x = ((CANVAS_W as i32) - dst_w) / 2;
        let off_y = ((CANVAS_H as i32) - dst_h) / 2;

        let mut next_tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
        for py in 0..dst_h {
            let doc_y = off_y + py;
            if doc_y < 0 || doc_y >= CANVAS_H as i32 {
                continue;
            }
            let sy = (((py as f32) + 0.5) / (dst_h as f32) * (src_h as f32) - 0.5)
                .clamp(0.0, (src_h - 1) as f32);
            let y0 = sy.floor() as u32;
            let y1 = (y0 + 1).min(src_h - 1);
            let fy = sy - y0 as f32;

            for px in 0..dst_w {
                let doc_x = off_x + px;
                if doc_x < 0 || doc_x >= CANVAS_W as i32 {
                    continue;
                }
                let sx = (((px as f32) + 0.5) / (dst_w as f32) * (src_w as f32) - 0.5)
                    .clamp(0.0, (src_w - 1) as f32);
                let x0 = sx.floor() as u32;
                let x1 = (x0 + 1).min(src_w - 1);
                let fx = sx - x0 as f32;

                let sample = |ix: u32, iy: u32| -> [f32; 4] {
                    let i = ((iy * src_w + ix) as usize) * 4;
                    [
                        f32::from(rgba[i]) / 255.0,
                        f32::from(rgba[i + 1]) / 255.0,
                        f32::from(rgba[i + 2]) / 255.0,
                        f32::from(rgba[i + 3]) / 255.0,
                    ]
                };
                let c00 = sample(x0, y0);
                let c10 = sample(x1, y0);
                let c01 = sample(x0, y1);
                let c11 = sample(x1, y1);
                let mut srgb = [0.0_f32; 4];
                for ch in 0..4 {
                    let top = c00[ch] + (c10[ch] - c00[ch]) * fx;
                    let bot = c01[ch] + (c11[ch] - c01[ch]) * fx;
                    srgb[ch] = (top + (bot - top) * fy).clamp(0.0, 1.0);
                }

                let (lin_r, lin_g, lin_b, lin_a) = if auto_white_to_alpha {
                    let lum =
                        (0.2126 * srgb[0] + 0.7152 * srgb[1] + 0.0722 * srgb[2]).clamp(0.0, 1.0);
                    let ink_alpha = ((1.0 - lum) * srgb[3] * 1.25).clamp(0.0, 1.0);
                    if ink_alpha <= 1e-3 {
                        continue;
                    }
                    let lr = srgb_u8_to_linear((srgb[0] * 0.25 * 255.0).round() as u8);
                    let lg = srgb_u8_to_linear((srgb[1] * 0.25 * 255.0).round() as u8);
                    let lb = srgb_u8_to_linear((srgb[2] * 0.25 * 255.0).round() as u8);
                    (lr * ink_alpha, lg * ink_alpha, lb * ink_alpha, ink_alpha)
                } else {
                    if srgb[3] <= 1e-4 {
                        continue;
                    }
                    let lr = srgb_u8_to_linear((srgb[0] * 255.0).round() as u8);
                    let lg = srgb_u8_to_linear((srgb[1] * 255.0).round() as u8);
                    let lb = srgb_u8_to_linear((srgb[2] * 255.0).round() as u8);
                    (lr * srgb[3], lg * srgb[3], lb * srgb[3], srgb[3])
                };

                let coord = TileCoord::from_pixel(doc_x, doc_y);
                let (ox, oy) = coord.pixel_origin();
                let lx = (doc_x - ox) as u32;
                let ly = (doc_y - oy) as u32;
                let buf = next_tiles.entry(coord).or_default();
                buf.set_pixel(
                    lx,
                    ly,
                    [
                        f32_to_u16(lin_r),
                        f32_to_u16(lin_g),
                        f32_to_u16(lin_b),
                        f32_to_u16(lin_a),
                    ],
                );
            }
        }

        let mut coords: Vec<TileCoord> = next_tiles.keys().copied().collect();
        for &c in existing_tiles.keys() {
            if !coords.contains(&c) {
                coords.push(c);
            }
        }
        coords.sort();

        let mut deltas = Vec::new();
        for coord in coords {
            let before = existing_tiles.get(&coord).copied();
            let after = next_tiles
                .remove(&coord)
                .and_then(|buf| self.router.store_mut().pool_mut().insert(buf));
            if before != after {
                deltas.push(TileDelta {
                    coord,
                    before,
                    after,
                });
            }
        }

        if !deltas.is_empty() {
            commands.push(KernelCommand::PatchRasterTiles {
                layer_id,
                deltas,
                source_meta: None,
            });
        }

        if !commands.is_empty() {
            let _ = self.router.store_mut().commit(
                "main",
                layer_name,
                AuthorKind::Human,
                KernelCommand::Transaction {
                    label: layer_name.to_owned(),
                    author: AuthorKind::Human,
                    commands,
                },
            );
        }
    }

    fn freeze_blender_layers(&mut self) {
        let keys: Vec<String> = self
            .bridge_slot_layers
            .keys()
            .filter(|k| k.starts_with("blender:"))
            .cloned()
            .collect();
        if keys.is_empty() {
            self.status_message = self
                .locale
                .pick(
                    "当前没有可固化的 Blender 参考层",
                    "No Blender reference layers to freeze",
                )
                .to_owned();
            return;
        }
        let mut frozen = 0usize;
        for key in keys {
            if let Some(id) = self.bridge_slot_layers.remove(&key) {
                let role = if key == "blender:lineart" {
                    SemanticRole::LineArt
                } else {
                    SemanticRole::Unspecified
                };
                let _ = self.router.store_mut().commit(
                    "main",
                    "固化 Blender 图层",
                    AuthorKind::Human,
                    KernelCommand::MutateSceneTree(TreeOp::SetSemantic {
                        node_id: id,
                        semantic: SemanticMeta {
                            role,
                            ..Default::default()
                        },
                    }),
                );
                frozen += 1;
            }
        }
        self.status_message = format!(
            "{} {frozen} {}",
            self.locale.pick("已固化", "Frozen"),
            self.locale.pick(
                "个 Blender 图层（不再被覆盖）",
                "Blender layer(s) into paintable layers"
            )
        );
    }

    fn clear_blender_layers(&mut self) {
        let keys: Vec<String> = self
            .bridge_slot_layers
            .keys()
            .filter(|k| k.starts_with("blender:"))
            .cloned()
            .collect();
        let mut removed = 0usize;
        for key in keys {
            if let Some(id) = self.bridge_slot_layers.remove(&key) {
                let can_delete = self
                    .router
                    .store()
                    .snapshot("main")
                    .ok()
                    .and_then(|s| s.node(s.root_id).map(|r| r.children.len() > 1))
                    .unwrap_or(false);
                if can_delete
                    && self
                        .router
                        .store_mut()
                        .commit(
                            "main",
                            "清除 Blender 参考层",
                            AuthorKind::Human,
                            KernelCommand::MutateSceneTree(TreeOp::DeleteNode { node_id: id }),
                        )
                        .is_ok()
                {
                    if self.active_layer == id {
                        if let Ok(s) = self.router.store().snapshot("main") {
                            if let Some(fallback) =
                                s.node(s.root_id).and_then(|r| r.children.last().copied())
                            {
                                self.active_layer = fallback;
                            }
                        }
                    }
                    removed += 1;
                }
            }
        }
        if removed > 0 {
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
            self.refresh_navigator_thumbnail();
            self.refresh_bridge_export_cache();
        }
        self.status_message = format!(
            "{} {removed} {}",
            self.locale.pick("已移除", "Removed"),
            self.locale.pick("个 Blender 参考层", "Blender layer(s)")
        );
    }

    fn render_ref3d_preview(&mut self) {
        let cfg = Render3DConfig {
            width: 256,
            height: 256,
            ..self.ref3d_config.clone()
        };
        let out = render_reference_view(&self.ref3d_scene_cache, &cfg);
        self.ref3d_preview_rgba = out.rgba;
        self.ref3d_preview_rev = self.ref3d_preview_rev.wrapping_add(1);
    }

    #[must_use]
    pub fn ref3d_preview_rgba(&self) -> &[u8] {
        &self.ref3d_preview_rgba
    }

    #[must_use]
    pub const fn ref3d_preview_revision(&self) -> u64 {
        self.ref3d_preview_rev
    }

    fn sync_ref3d_to_canvas(&mut self, shading_override: Option<ShadingMode>, bake_lineart: bool) {
        let shading = shading_override.unwrap_or(self.ref3d_config.shading);
        let cfg = Render3DConfig {
            width: CANVAS_W,
            height: CANVAS_H,
            shading,
            show_ground_grid: if bake_lineart {
                false
            } else {
                self.ref3d_config.show_ground_grid
            },
            ..self.ref3d_config.clone()
        };
        let out = render_reference_view(&self.ref3d_scene_cache, &cfg);
        self.perspective_guide = Some(out.perspective);
        self.perspective_source_label = format!("3D · {}", self.ref3d_scene_cache.name);
        self.perspective_enabled = true;

        if bake_lineart {
            let slot = format!("builtin:lineart:{}", self.ref3d_preview_rev);
            let name = format!(
                "{} · {}",
                self.locale.pick("3D 提取线稿", "3D LineArt"),
                self.ref3d_scene_cache.name
            );
            self.replace_or_create_reference_layer(
                &slot,
                &name,
                SemanticRole::LineArt,
                BlendMode::Normal,
                1.0,
                &out.rgba,
                out.width,
                out.height,
                false,
            );
            self.bridge_slot_layers.remove(&slot);
            self.status_message = self
                .locale
                .pick(
                    "已烘焙 3D 透明底线稿到独立图层",
                    "Baked 3D transparent Line Art layer",
                )
                .to_owned();
        } else {
            let name = format!(
                "{} · {}",
                self.locale.pick("3D 参考", "3D Ref"),
                self.ref3d_scene_cache.name
            );
            self.replace_or_create_reference_layer(
                "builtin:3d",
                &name,
                SemanticRole::Reference,
                BlendMode::Normal,
                0.85,
                &out.rgba,
                out.width,
                out.height,
                false,
            );
            self.status_message = self
                .locale
                .pick(
                    "已同步 3D 模型与透视尺到画布",
                    "Synced 3D reference & perspective guide to canvas",
                )
                .to_owned();
        }

        self.refresh_layer_thumbnails();
        self.refresh_navigator_thumbnail();
        self.refresh_bridge_export_cache();
        self.committed_dirty = true;
    }
}
