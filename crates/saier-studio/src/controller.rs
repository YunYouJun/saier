use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use saier_brush::{
    apply_blur_dab, apply_liquify_dab, apply_mixing_dab, erase_vector_strokes_at,
    export_single_preset_package, find_nearest_control_point, find_nearest_stroke_segment,
    join_vector_strokes, parse_brush_package_json, rasterize_vector_strokes_to_tiles_bounded,
    simplify_polyline_rdp, split_vector_stroke_at_anchor, touched_tile_range_for_dab,
    touched_tile_range_for_disk, transform_tilt_to_doc, transform_vector_stroke, BrushDab,
    BrushPreset, BrushTextureKind, CustomBrushTip, DabGenerator, GlobalPressureCurve, LiquifyMode,
    LiquifyParams, PressureCurvePreset, SmudgeConfig, SmudgeState, Stabilizer, StrokePoint,
    StrokePredictor, VectorEraseMode, VectorRasterLimits, DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
};
use saier_command::{
    AuthorKind, CommitId, DocumentStore, KernelCommand, LiveStrokeSession, NodeKind,
    NodePropsPatch, TileDelta, TreeOp, VectorOp,
};
use saier_gpu::{
    compute_overview_dimensions, gpu_blend_mode_id, visible_tile_range, FrameTelemetry, GpuEngine,
    GpuFilterPreviewSession, GpuFilterSpec, GpuLiquifyDab, GpuLiquifySession, GpuLiveDab,
    GpuTransformPreviewSession, GpuTransformUniformData, GpuWetMixSession, PendingLiquifyTile,
    PendingWetMixTile, PresentFrame, PresentRenderer, PresentUniforms, MAX_FILTER_PREVIEW_DIM,
    MAX_TILED_CANVAS_DIM, OVERVIEW_MAX_DIM, TILED_CANVAS_THRESHOLD,
};
use saier_mcp::McpToolRouter;
use saier_scene::{
    blend_premul_pixel, build_curve_lut, composite_roi, composite_roi_split_around_layer,
    composite_roi_with_layer_override, composite_roi_with_overrides, compute_fill_spread_field,
    eval_fill_spread_alpha, f32_to_u16, linear_to_srgb_f32, linear_to_srgb_u8, smart_flood_fill,
    srgb_u8_to_linear, u16_to_f32, ActiveLayerCompositeCache, AdjustmentSpec, BlendMode,
    ColorGamut, ColorProfile, DocumentSnapshot, FillSpreadField, FloodFillParams,
    LayerPaperTexture, NodeContent, NodeId, RectU32, RulerLayerKind, RulerLayerSpec, SelectionMask,
    SelectionOp, SemanticMeta, SemanticRole, TextLayerSpec, TextOrientation, TileBuffer, TileCoord,
    TileId, TilePool, TilePoolBudget, TilePoolStats, TileSource, UnpromotedTileSource, VectorPoint,
    VectorStroke, TILE_SIZE,
};
use saier_storage::{
    canonical_file_identity, decode_image_file_to_rgba8, export_psd_to_path,
    export_rgba8_to_jpeg_path_with_dpi, import_psd_from_path, import_sai2_from_path_with_limits,
    is_hard_linked_file, project_file_fingerprint, resolve_canonical_project_path,
    ProjectFileIdentity, ProjectWriteLock, Sai2DecodeLimits, Sai2ImportReport, SaierProjectDb,
    StagedProjectDir, StorageError, StoredTimelapseFrame,
};
pub use saier_timelapse::VideoEncoderBackend;
use saier_timelapse::{
    detect_video_backend, encode_fill_mask_rle, install_ffmpeg_on_demand,
    resolve_ancestor_clip_groups, resolve_clip_base_ref, RecordedFillOp, RecordedLayerMeta,
    TimelapseConfig, TimelapseFrame, TimelapseRecorder, TrajectoryRecorder,
    TrajectoryReplayOptions,
};

use crate::blender_runtime::{self, BlenderInstallation};
use crate::bridge::{
    configured_bridge_port, BridgeDecodedSync, BridgeExportSnapshot, BridgePassKind, BridgeServer,
};
use crate::cursor::{
    should_draw_brush_ring, BrushCursorSpec, BrushRingKind, CanvasCursorInput, CanvasNavState,
    TransformHoverZone,
};
use crate::diagnostics::{
    build_github_issue_url, crashes_dir, current_display_info, detect_unseen_crash_in_dir,
    export_diagnostic_bundle, mark_crash_seen_in_dir, recent_input_events, CanvasDiagnosticState,
    DiagnosticSnapshot, PendingCrashReport, INPUT_TRACE_CAPACITY,
};
use crate::filters::{
    apply_brightness_contrast, apply_chromatic_aberration, apply_drop_shadow, apply_film_grain,
    apply_gaussian_blur, apply_halftone_dots, apply_hue_saturation, apply_invert_colors,
    apply_levels, apply_outline_stroke, apply_tone_curves, poster_gradient_map_spec,
};
use crate::i18n::{
    key_command_label, keymap_preset_label, plugin_action_description, plugin_action_label,
    plugin_description, plugin_name, texture_label, theme_display_name, tool_label, Locale,
};
use crate::keymap::{KeyChord, KeyCommand, KeymapPreset, KeymapRegistry};
use crate::native_dialog::{open_external_url, pick_save_file, reveal_path_in_file_manager};
use crate::perspective::{
    compute_perspective_guide, split_rgba_by_depth_map, CameraSpec, PerspectiveGuide,
};
use crate::plugin::{register_builtin_plugins, PluginHost, PluginManifest, PluginRegistry};
use crate::prefs::{
    autosave_dir, autosave_project_path, default_local_library_dir, recent_paths_equal,
    recent_thumbnail_key, recent_thumbnails_dir, updates_cache_dir, DockSide, PenButtonAction,
    RecentArtworkEntry, SplitViewMode, StudioPanelId, StudioPreferences, StylusBackendPref,
    WindowGeometryPrefs, WorkspaceLayout, WorkspacePreset,
};
use crate::rulers::{
    apply_ruler_handle_drag, build_ruler_guide_rays_doc, compute_ruler_handles_doc,
    expand_symmetry_dabs, expand_symmetry_point, snap_stroke_point,
    snap_stroke_point_to_ruler_layer, RulerHandleKind, RulerMode, RulerState, SymmetryMode,
    SymmetryState,
};
use crate::stylus_backend::StylusRuntimeInfo;
use crate::sync_library::{
    decode_icon_base64_to_rgba, detect_cloud_drive_suggestion, encode_icon_rgba_to_base64,
    generate_device_id, library_dir_fast_fingerprint, load_and_merge_library_dir,
    publish_device_brushes, publish_device_keymap, publish_device_stylus, publish_device_swatches,
    swatch_rgba_key, ArtistLibraryState, CloudDriveSuggestion, LwwClock,
};
use crate::text_edit::{
    TextBoxHandle, TextEditDrag, TextEditKeyAction, TextEditOverlayView, TextEditSession,
};
use crate::text_render::{
    layout_text_layer, rasterize_text_layer_to_tiles, text_box_doc_corners,
    text_box_rotate_handle_doc, text_caret_segment_doc, text_hit_test_byte_index,
    text_point_in_box, text_selection_quads_doc,
};
use crate::theme::{ThemeRegistry, ThemeSpec};
use crate::updater::{self, TargetPlatform, UpdateInfo, UpdateJobEvent, UpdateState};

pub const CANVAS_W: u32 = 1024;
pub const CANVAS_H: u32 = 1024;
pub const THUMB_SIZE: u32 = 48;
pub const NAV_SIZE: u32 = 256;
pub const DEFAULT_PROJECT_PATH: &str = "saier-studio-project.saier";
pub const DEFAULT_PSD_PATH: &str = "saier-studio-export.psd";
pub const DEFAULT_BRUSH_PACKAGE_PATH: &str = "saier-custom-brush.saierbrush";

/// Reference source mode used by Flood Fill and Magic Wand tools.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SampleSourceMode {
    #[default]
    LineArt,
    AllVisible,
    ActiveLayer,
}

/// Interactive drawing and editing tools exposed by the Studio UI.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum ActiveTool {
    Pen,
    BinaryPen,
    Pencil,
    Marker,
    Watercolor,
    Airbrush,
    Smudge,
    Blur,
    Liquify,
    Eraser,
    FloodFill,
    VectorIntersectionEraser,
    VectorCurve,
    VectorLine,
    VectorEdit,
    VectorPressure,
    Gradient,
    Text,
    Eyedropper,
    SelectRect,
    SelectEllipse,
    SelectLasso,
    MagicWand,
    SelectionPen,
    SelectionEraser,
}

impl ActiveTool {
    pub const ALL: [Self; 25] = [
        Self::Pen,
        Self::BinaryPen,
        Self::Pencil,
        Self::Marker,
        Self::Watercolor,
        Self::Airbrush,
        Self::Smudge,
        Self::Blur,
        Self::Liquify,
        Self::Eraser,
        Self::FloodFill,
        Self::VectorIntersectionEraser,
        Self::VectorCurve,
        Self::VectorLine,
        Self::VectorEdit,
        Self::VectorPressure,
        Self::Gradient,
        Self::Text,
        Self::Eyedropper,
        Self::SelectRect,
        Self::SelectEllipse,
        Self::SelectLasso,
        Self::MagicWand,
        Self::SelectionPen,
        Self::SelectionEraser,
    ];

    #[must_use]
    pub const fn is_selection_tool(self) -> bool {
        matches!(
            self,
            Self::SelectRect
                | Self::SelectEllipse
                | Self::SelectLasso
                | Self::MagicWand
                | Self::SelectionPen
                | Self::SelectionEraser
        )
    }

    #[must_use]
    pub const fn label_zh(self) -> &'static str {
        match self {
            Self::Pen => "勾线笔",
            Self::BinaryPen => "二值笔",
            Self::Pencil => "铅笔",
            Self::Marker => "马克笔",
            Self::Watercolor => "水彩笔",
            Self::Airbrush => "喷枪",
            Self::Smudge => "涂抹",
            Self::Blur => "模糊笔",
            Self::Liquify => "液化",
            Self::Eraser => "橡皮",
            Self::FloodFill => "油漆桶",
            Self::VectorIntersectionEraser => "矢擦",
            Self::VectorCurve => "矢量曲线",
            Self::VectorLine => "矢量折线",
            Self::VectorEdit => "锚点编辑",
            Self::VectorPressure => "矢量笔压",
            Self::Gradient => "渐变",
            Self::Text => "文字",
            Self::Eyedropper => "吸管",
            Self::SelectRect => "矩形选区",
            Self::SelectEllipse => "椭圆选区",
            Self::SelectLasso => "套索",
            Self::MagicWand => "魔棒",
            Self::SelectionPen => "选区笔",
            Self::SelectionEraser => "选区擦",
        }
    }

    #[must_use]
    pub const fn shortcut(self) -> &'static str {
        match self {
            Self::Pen => "B",
            Self::BinaryPen => "D",
            Self::Pencil => "N",
            Self::Marker => "M",
            Self::Watercolor => "W",
            Self::Airbrush => "A",
            Self::Smudge => "S",
            Self::Blur => "⇧R",
            Self::Liquify => "⇧L",
            Self::Eraser => "E",
            Self::FloodFill => "G",
            Self::VectorIntersectionEraser => "V",
            Self::VectorCurve => "O",
            Self::VectorLine => "⇧O",
            Self::VectorEdit => "K",
            Self::VectorPressure => "P",
            Self::Gradient => "J",
            Self::Text => "T",
            Self::Eyedropper => "I",
            Self::SelectRect => "U",
            Self::SelectEllipse => "⇧U",
            Self::SelectLasso => "Q",
            Self::MagicWand => "F",
            Self::SelectionPen => "Y",
            Self::SelectionEraser => "Z",
        }
    }

    #[must_use]
    pub const fn key_command(self) -> KeyCommand {
        match self {
            Self::Pen => KeyCommand::ToolPen,
            Self::BinaryPen => KeyCommand::ToolBinaryPen,
            Self::Pencil => KeyCommand::ToolPencil,
            Self::Marker => KeyCommand::ToolMarker,
            Self::Watercolor => KeyCommand::ToolWatercolor,
            Self::Airbrush => KeyCommand::ToolAirbrush,
            Self::Smudge => KeyCommand::ToolSmudge,
            Self::Blur => KeyCommand::ToolBlur,
            Self::Liquify => KeyCommand::ToolLiquify,
            Self::Eraser => KeyCommand::ToolEraser,
            Self::FloodFill => KeyCommand::ToolFloodFill,
            Self::VectorIntersectionEraser => KeyCommand::ToolVectorEraser,
            Self::VectorCurve => KeyCommand::ToolVectorCurve,
            Self::VectorLine => KeyCommand::ToolVectorLine,
            Self::VectorEdit => KeyCommand::ToolVectorEdit,
            Self::VectorPressure => KeyCommand::ToolVectorPressure,
            Self::Gradient => KeyCommand::ToolGradient,
            Self::Text => KeyCommand::ToolText,
            Self::Eyedropper => KeyCommand::ToolEyedropper,
            Self::SelectRect => KeyCommand::ToolSelectRect,
            Self::SelectEllipse => KeyCommand::ToolSelectEllipse,
            Self::SelectLasso => KeyCommand::ToolSelectLasso,
            Self::MagicWand => KeyCommand::ToolMagicWand,
            Self::SelectionPen => KeyCommand::ToolSelectionPen,
            Self::SelectionEraser => KeyCommand::ToolSelectionEraser,
        }
    }

    #[must_use]
    pub const fn default_icon_id(self) -> &'static str {
        match self {
            Self::Pen => "pen",
            Self::BinaryPen => "binary-pen",
            Self::Pencil => "pencil",
            Self::Marker => "marker",
            Self::Watercolor => "watercolor",
            Self::Airbrush => "airbrush",
            Self::Smudge => "smudge",
            Self::Blur => "blur",
            Self::Liquify => "liquify",
            Self::Eraser => "eraser",
            Self::FloodFill => "flood-fill",
            Self::VectorIntersectionEraser => "vector-eraser",
            Self::VectorCurve => "vector-curve",
            Self::VectorLine => "vector-line",
            Self::VectorEdit => "vector-edit",
            Self::VectorPressure => "vector-pressure",
            Self::Gradient => "gradient",
            Self::Text => "text",
            Self::Eyedropper => "eyedropper",
            Self::SelectRect => "select-rect",
            Self::SelectEllipse => "select-ellipse",
            Self::SelectLasso => "select-lasso",
            Self::MagicWand => "magic-wand",
            Self::SelectionPen => "selection-pen",
            Self::SelectionEraser => "selection-eraser",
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
    BlenderBridge,
    Shortcuts,
    About,
    Welcome,
    Onboarding,
}

/// Rich view-model metadata for one recent artwork entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentArtworkView {
    pub path: String,
    pub title: String,
    pub parent_dir: String,
    pub format_badge: String,
    pub width: u32,
    pub height: u32,
    pub last_opened_unix_secs: u64,
    pub pinned: bool,
    pub exists: bool,
    pub thumbnail_key: String,
}

/// Screen-projected 1/2/3-point perspective overlay derived from Blender camera.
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

/// Live Blender loopback bridge & managed runtime status exposed to UI.
#[derive(Clone, Debug)]
pub struct BlenderBridgeViewModel {
    pub running: bool,
    pub port: u16,
    pub sync_count: u64,
    pub last_scene: Option<String>,
    pub last_blender_version: Option<String>,
    pub active_pass_layers: usize,
    pub has_depth_pass: bool,
    pub depth_split_t: f32,
    pub status_note: String,
    pub blender_detected: bool,
    pub blender_path: Option<String>,
    pub blender_version: Option<String>,
    pub blender_source: Option<String>,
    pub extension_installed: bool,
    pub install_in_progress: bool,
}

/// Pure UI projection of a single layer row.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerItemView {
    pub id: NodeId,
    pub parent_id: Option<NodeId>,
    pub depth: usize,
    pub name: String,
    pub kind_id: &'static str,
    pub kind_label: &'static str,
    pub is_group: bool,
    pub is_adjustment: bool,
    pub collapsed: bool,
    pub has_mask: bool,
    pub mask_enabled: bool,
    pub editing_mask: bool,
    pub watercolor_fringe: f32,
    pub locked: bool,
    pub selection_source: bool,
    pub paper_texture: Option<LayerPaperTexture>,
    pub adjustment_spec: Option<AdjustmentSpec>,
    pub text_spec: Option<TextLayerSpec>,
    pub ruler_spec: Option<RulerLayerSpec>,
    pub role: SemanticRole,
    pub visible: bool,
    pub opacity: f32,
    pub blend_mode: BlendMode,
    pub clipping_mask: bool,
    pub lock_alpha: bool,
    pub is_active: bool,
    pub is_selected: bool,
    pub tile_count: usize,
}

/// Screen-space UI projection of a single interactive ruler handle.
#[derive(Clone, Debug, PartialEq)]
pub struct RulerHandleOverlay {
    pub kind: RulerHandleKind,
    pub pos_screen: [f32; 2],
    pub pos_doc: [f32; 2],
    pub label: String,
    pub hovered: bool,
    pub active: bool,
}

/// Pure UI projection of an independent [`NodeContent::Ruler`] layer overlay.
#[derive(Clone, Debug, PartialEq)]
pub struct RulerLayerOverlayView {
    pub id: NodeId,
    pub visible: bool,
    pub is_active: bool,
    pub is_focused: bool,
    pub locked: bool,
    pub spec: RulerLayerSpec,
    pub origin_screen: [f32; 2],
    pub radii_screen: [f32; 2],
    pub vp_a_screen: [f32; 2],
    pub vp_b_screen: [f32; 2],
    pub vp_c_screen: [f32; 2],
    pub horizon_screen: Option<([f32; 2], [f32; 2])>,
    pub rays_screen: Vec<(u8, [f32; 2], [f32; 2])>,
    pub handles: Vec<RulerHandleOverlay>,
}

/// Pure UI projection of a saved custom brush preset.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomBrushPresetView {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub radius: f32,
    pub opacity: f32,
}

/// Decoded RGBA8 custom brush icon bitmap stored in controller state.
#[derive(Clone, Debug)]
pub struct CustomBrushIconAsset {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Pure read-only UI ViewModel consumed by any thin frontend skin (`egui`, `GPUI`, etc.).
#[derive(Clone, Debug)]
pub struct StudioViewModel {
    pub locale: Locale,
    pub fps: f64,
    pub p95_frame_ms: f64,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub current_project_path: Option<String>,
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
    pub brush_min_size: f32,
    pub brush_min_density: f32,
    pub brush_blending: f32,
    pub brush_keep_opacity: bool,
    pub brush_pigment_mix: f32,
    pub brush_pigment_luminance_preserve: f32,
    pub brush_tilt_size: f32,
    pub brush_tilt_roundness: f32,
    pub brush_tilt_angle_follow: f32,
    pub brush_tilt_scatter: f32,
    pub brush_tilt_texture_density: f32,
    pub active_tip_id: String,
    pub custom_presets: Vec<CustomBrushPresetView>,
    pub active_custom_preset_id: Option<String>,
    pub tool_icons: Vec<(ActiveTool, String)>,
    pub active_brush_icon: String,
    pub custom_icon_ids: Vec<String>,
    pub stabilizer_strength: f32,
    pub stabilizer_level: u8,
    pub stabilizer_label: String,
    pub stabilizer_guide_screen: Option<([f32; 2], [f32; 2])>,
    pub predicted_stroke_screen: Vec<[f32; 2]>,
    pub brush_resize_preview: Option<([f32; 2], f32)>,
    pub straight_line_preview_screen: Option<([f32; 2], [f32; 2])>,
    pub show_brush_cursor_ring: bool,
    pub canvas_hud_badge: Option<String>,
    pub watercolor_dilution: f32,
    pub watercolor_persistence: f32,
    pub watercolor_wet_edge: f32,
    pub smudge_sample_all_layers: bool,
    pub pressure_gamma: f32,
    pub pressure_affects_size: bool,
    pub pressure_affects_opacity: bool,
    pub global_pressure_curve: GlobalPressureCurve,
    pub live_raw_pressure: f32,
    pub live_mapped_pressure: f32,
    pub pen_button_1: PenButtonAction,
    pub pen_button_2: PenButtonAction,
    pub stylus_backend: StylusBackendPref,
    pub stylus_runtime: StylusRuntimeInfo,
    pub system_fonts: Vec<String>,
    pub fill_tolerance: f32,
    pub fill_close_gap_px: u32,
    pub fill_expand_px: i32,
    pub fill_sample_mode: SampleSourceMode,
    pub wand_tolerance: f32,
    pub wand_close_gap_px: u32,
    pub wand_contiguous: bool,
    pub wand_sample_mode: SampleSourceMode,
    pub canvas_dpi: f32,
    pub gradient_radial: bool,
    pub gradient_to_transparent: bool,
    pub gradient_preview_screen: Option<([f32; 2], [f32; 2])>,
    pub text_tool_content: String,
    pub text_tool_size: f32,
    pub color: [f32; 4],
    pub secondary_color: [f32; 4],
    pub transparent_erase_mode: bool,
    pub recent_colors: Vec<[f32; 4]>,
    pub user_swatches: Vec<[f32; 4]>,
    pub zoom: f32,
    pub rotation_rad: f32,
    pub flip_h: bool,
    pub show_grid: bool,
    pub dark_theme: bool,
    pub immersive_mode: bool,
    pub show_left_dock: bool,
    pub show_right_dock: bool,
    pub show_layers_panel: bool,
    pub workspace_layout: WorkspaceLayout,
    pub active_popover: ActivePopover,
    pub timelapse_frames: usize,
    pub timelapse_bytes: usize,
    pub timelapse_recording: bool,
    pub hover_trajectory_enabled: bool,
    pub trajectory_strokes: usize,
    pub trajectory_compressed_bytes: usize,
    pub replay_mode: bool,
    pub replay_progress: f32,
    pub replay_playing: bool,
    pub replay_source: ReplaySource,
    pub replay_show_cursor: bool,
    pub video_backend: VideoEncoderBackend,
    pub background_job_label: Option<String>,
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
    pub eyedropper_compare_color: Option<[f32; 4]>,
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
    pub transform_mode: TransformMode,
    pub ruler_mode: RulerMode,
    pub ruler_origin_screen: [f32; 2],
    pub ruler_angle_rad: f32,
    pub ruler_radii: [f32; 2],
    pub ruler_vps_screen: ([f32; 2], [f32; 2]),
    pub symmetry_mode: SymmetryMode,
    pub symmetry_axis_screen: [f32; 2],
    pub symmetry_radial_count: u8,
    pub active_layer_is_vector: bool,
    pub selected_vector_stroke_ids: Vec<u64>,
    pub selected_vector_anchor: Option<(u64, usize)>,
    pub selected_vector_anchor_corner: Option<bool>,
    pub vector_control_points_screen: Vec<([f32; 2], f32, bool)>,
    pub vector_curve_preview_screen: Vec<[f32; 2]>,
    pub active_theme: ThemeSpec,
    pub available_themes: Vec<(String, String, bool)>,
    pub keymap_preset: KeymapPreset,
    pub keymap_bindings: Vec<(String, String)>,
    pub keymap_snapshot: KeymapRegistry,
    pub tool_shortcuts: Vec<(ActiveTool, String)>,
    pub plugins: Vec<(PluginManifest, bool)>,
    pub perspective_overlay: PerspectiveOverlayViewModel,
    pub blender_bridge: BlenderBridgeViewModel,
    pub has_unsaved_changes: bool,
    pub external_conflict_path: Option<String>,
    pub quit_confirm_open: bool,
    pub pending_close_tab_title: Option<String>,
    pub autosave_available: bool,
    pub recent_files: Vec<String>,
    pub recent_artworks: Vec<RecentArtworkView>,
    pub onboarding_completed: bool,
    pub onboarding_step: u8,
    pub show_welcome_on_startup: bool,
    pub has_clipboard: bool,
    pub tabs: Vec<DocumentTabView>,
    pub active_tab_index: usize,
    pub liquify_mode: LiquifyMode,
    pub liquify_strength: f32,
    pub transform_mesh_cols: usize,
    pub transform_mesh_rows: usize,
    pub transform_mesh_points_screen: Vec<[f32; 2]>,
    pub selected_layer_ids: Vec<NodeId>,
    pub ref_image: ReferenceImageViewModel,
    pub animation: AnimationViewModel,
    pub update: UpdateViewModel,
    pub pending_crash_summary: Option<String>,
    pub pending_crash_path: Option<String>,
    pub sync_library_dir: Option<String>,
    pub suggested_cloud_provider: Option<String>,
    pub suggested_cloud_library_dir: Option<String>,
    pub sync_library_status: String,
    pub ruler_layers: Vec<RulerLayerOverlayView>,
    pub ruler_drag_active: bool,
    pub hovered_ruler_handle: Option<(NodeId, RulerHandleKind)>,
    pub focused_ruler_layer: Option<NodeId>,
    pub last_sai2_import_diagnostics: Vec<String>,
    pub text_edit_overlay: Option<TextEditOverlayView>,
}

/// Minimal per-frame overlay data needed while actively painting on the canvas,
/// avoiding full [`StudioViewModel`] projection and UI tree rebuilds.
#[derive(Clone, Debug)]
pub struct LiveStrokeOverlayData {
    pub predicted_stroke_screen: Vec<[f32; 2]>,
    pub stabilizer_guide_screen: Option<([f32; 2], [f32; 2])>,
    pub brush_color: [f32; 4],
    pub brush_opacity: f32,
    pub brush_radius: f32,
    pub zoom: f32,
    pub is_erase: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateViewModel {
    pub current_version: String,
    pub auto_check_updates: bool,
    pub env_disabled: bool,
    pub skipped_version: Option<String>,
    pub state: UpdateState,
    pub show_banner: bool,
}

impl UpdateViewModel {
    #[must_use]
    pub const fn has_available_or_ready_update(&self) -> bool {
        matches!(
            self.state,
            UpdateState::Available(_) | UpdateState::ReadyToInstall { .. }
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReferenceImageViewModel {
    pub visible: bool,
    pub loaded: bool,
    pub path: Option<String>,
    pub width: u32,
    pub height: u32,
    pub zoom: f32,
    pub flip_h: bool,
    pub grayscale: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnimationViewModel {
    pub enabled: bool,
    pub playing: bool,
    pub fps: f32,
    pub current_frame: usize,
    pub frame_count: usize,
    pub frame_ids: Vec<NodeId>,
    pub frame_names: Vec<String>,
    pub onion_skin_enabled: bool,
    pub onion_skin_opacity: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentTabView {
    pub id: u64,
    pub index: usize,
    pub title: String,
    pub dirty: bool,
    pub active: bool,
    pub document_generation: u64,
}

impl StudioViewModel {
    #[must_use]
    pub fn tool_shortcut(&self, tool: ActiveTool) -> &str {
        self.tool_shortcuts
            .iter()
            .find(|(t, _)| *t == tool)
            .map_or(tool.shortcut(), |(_, s)| s.as_str())
    }

    #[must_use]
    pub fn tool_icon_id(&self, tool: ActiveTool) -> &str {
        self.tool_icons
            .iter()
            .find(|(t, _)| *t == tool)
            .map_or(tool.default_icon_id(), |(_, id)| id.as_str())
    }

    #[must_use]
    pub fn shortcut_for(&self, cmd: KeyCommand) -> String {
        self.keymap_snapshot.shortcut_for(cmd).unwrap_or_default()
    }

    #[must_use]
    pub fn chord_for(&self, cmd: KeyCommand) -> Option<KeyChord> {
        self.keymap_snapshot.chord_for(cmd)
    }

    #[must_use]
    pub fn is_command_customized(&self, cmd: KeyCommand) -> bool {
        self.keymap_snapshot.is_customized(cmd)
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
    SetBrushMinSize(f32),
    SetBrushMinDensity(f32),
    SetBrushBlending(f32),
    SetBrushColorAmount(f32),
    SetBrushKeepOpacity(bool),
    SetBrushPigmentMix(f32),
    SetBrushPigmentLuminancePreserve(f32),
    SetBrushTiltSize(f32),
    SetBrushTiltRoundness(f32),
    SetBrushTiltAngleFollow(f32),
    SetBrushTiltScatter(f32),
    SetBrushTiltTextureDensity(f32),
    SelectBuiltinBrushTip(String),
    SaveCustomBrushPreset,
    SelectCustomBrushPreset(String),
    DeleteCustomBrushPreset(String),
    RenameCustomBrushPreset {
        id: String,
        name: String,
    },
    SetActiveBrushIcon(String),
    ResetActiveBrushIcon,
    LoadCustomBrushIconFromPath(String),
    ExportBrushPackage,
    ImportBrushPackage,
    SetStabilizer(f32),
    SetStabilizerLevel(u8),
    SetWatercolorDilution(f32),
    SetWatercolorPersistence(f32),
    SetWatercolorWetEdge(f32),
    SetSmudgeSampleAllLayers(bool),
    SetPressureGamma(f32),
    SetPressureAffectsSize(bool),
    SetPressureAffectsOpacity(bool),
    SetFillTolerance(f32),
    SetFillCloseGap(u32),
    SetFillExpand(i32),
    SetFillSampleMode(SampleSourceMode),
    SetWandTolerance(f32),
    SetWandCloseGap(u32),
    SetWandContiguous(bool),
    SetWandSampleMode(SampleSourceMode),
    ExpandSelection(u32),
    ContractSelection(u32),
    FeatherSelection(u32),
    SelectLayerOpacity(NodeId),
    FillSelection,
    StrokeSelection {
        width_px: f32,
    },
    SetCanvasDpi(f32),
    SetTransformMeshGrid {
        cols: usize,
        rows: usize,
    },
    SetGradientRadial(bool),
    SetGradientToTransparent(bool),
    SetTextToolContent(String),
    SetTextToolSize(f32),
    SetColor([f32; 4]),
    SetSecondaryColor([f32; 4]),
    SwapColors,
    ToggleTransparentColor,
    PickColorAtScreen(f32, f32),
    Undo,
    Redo,
    ResetView,
    ZoomBy(f32),
    ZoomActualPixels,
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
    SaveProjectAs(PathBuf),
    SaveTabProject {
        tab_id: u64,
        expected_generation: Option<u64>,
    },
    SaveTabProjectAs {
        tab_id: u64,
        expected_generation: Option<u64>,
        path: PathBuf,
    },
    LoadProject,
    LoadProjectFrom(PathBuf),
    LoadProjectFromStaged {
        display_path: PathBuf,
        staged_path: PathBuf,
    },
    ExportPsd,
    ExportPsdTo(PathBuf),
    ImportPsd,
    ImportPsdFrom(PathBuf),
    ImportSai2From(PathBuf),
    ExportPngTo(PathBuf),
    ExportJpegTo(PathBuf),
    ImportImageAsLayer(PathBuf),
    NewDocumentTab {
        width: u32,
        height: u32,
    },
    SwitchDocumentTab(usize),
    CloseDocumentTab(usize),
    RequestCloseDocumentTab(usize),
    ConfirmCloseTabDiscard,
    SaveAndCloseTab,
    CancelCloseTab,
    NewCanvas {
        width: u32,
        height: u32,
    },
    ResizeCanvas {
        width: u32,
        height: u32,
        anchor_center: bool,
    },
    RescaleImage {
        width: u32,
        height: u32,
    },
    CropToSelection,
    FlipCanvasDocumentHorizontal,
    FlipCanvasDocumentVertical,
    RotateCanvasDocument90Cw,
    ExportTimelapse,
    ExportTimelapseMp430s,
    ExportTrajectoryMp4,
    ExportTimelapsePngDir(PathBuf),
    ExportTimelapseMp4To {
        path: PathBuf,
        target_secs: Option<u32>,
    },
    ExportTrajectoryMp4To(PathBuf),
    InstallFfmpegOnDemand,
    ToggleTimelapseRecording,
    ToggleHoverTrajectory,
    ClearTimelapseRecording,
    ToggleReplayMode,
    SetReplaySource(ReplaySource),
    ToggleReplayShowCursor,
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
    SetTransformMode(TransformMode),
    SetTransformCorner {
        index: usize,
        pos: [f32; 2],
    },
    FlipTransformHorizontal,
    FlipTransformVertical,
    ApplyHueSaturation {
        hue_deg: f32,
        sat_delta: f32,
        light_delta: f32,
    },
    PreviewHueSaturation {
        hue_deg: f32,
        sat_delta: f32,
        light_delta: f32,
    },
    ApplyBrightnessContrast {
        brightness: f32,
        contrast: f32,
    },
    PreviewBrightnessContrast {
        brightness: f32,
        contrast: f32,
    },
    ApplyLevels {
        black: f32,
        gamma: f32,
        white: f32,
    },
    PreviewLevels {
        black: f32,
        gamma: f32,
        white: f32,
    },
    ApplyGaussianBlur(f32),
    PreviewGaussianBlur(f32),
    ApplyOutlineStroke {
        width_px: f32,
        color: [f32; 4],
    },
    PreviewOutlineStroke {
        width_px: f32,
        color: [f32; 4],
    },
    ApplyInvertColors,
    PreviewInvertColors,
    ApplyDropShadow {
        offset_x: f32,
        offset_y: f32,
        blur_radius: f32,
        color: [f32; 4],
    },
    PreviewDropShadow {
        offset_x: f32,
        offset_y: f32,
        blur_radius: f32,
        color: [f32; 4],
    },
    ApplyFilmGrain {
        amount: f32,
        monochrome: bool,
        seed: u32,
    },
    PreviewFilmGrain {
        amount: f32,
        monochrome: bool,
        seed: u32,
    },
    ApplyChromaticAberration {
        shift_px: f32,
        radial: bool,
    },
    PreviewChromaticAberration {
        shift_px: f32,
        radial: bool,
    },
    ApplyHalftoneDots {
        cell_size: f32,
        contrast: f32,
        angle_deg: f32,
    },
    PreviewHalftoneDots {
        cell_size: f32,
        contrast: f32,
        angle_deg: f32,
    },
    ClearFilterPreview,
    SetRulerMode(RulerMode),
    SetRulerOrigin([f32; 2]),
    SetRulerAngleDeg(f32),
    SetRulerRadii {
        rx: f32,
        ry: f32,
    },
    SetRulerVanishingPoints {
        vp_a: [f32; 2],
        vp_b: [f32; 2],
    },
    SetSymmetryMode(SymmetryMode),
    SetSymmetryAxis([f32; 2]),
    SetSymmetryRadialCount(u8),
    SetKeymapPreset(KeymapPreset),
    RebindKeyCommand {
        command: KeyCommand,
        chord: KeyChord,
    },
    UnbindKeyCommand(KeyCommand),
    ResetKeyCommand(KeyCommand),
    ResetKeymapToPreset,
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
    AddAdjustmentLayer(AdjustmentSpec),
    UpdateAdjustmentLayer {
        id: NodeId,
        spec: AdjustmentSpec,
    },
    AddTextLayer(TextLayerSpec),
    UpdateTextLayer {
        id: NodeId,
        spec: TextLayerSpec,
    },
    RasterizeTextLayer(NodeId),
    BeginTextEdit(NodeId),
    CommitTextEdit,
    CancelTextEdit,
    TextEditInsert(String),
    TextEditPreedit {
        text: String,
        start: i32,
        length: i32,
    },
    TextEditKey(TextEditKeyAction),
    UpdateActiveTextEditSpec(TextLayerSpec),
    AddRulerLayer(RulerLayerKind),
    FocusRulerLayer(NodeId),
    PreviewRulerLayer {
        id: NodeId,
        spec: RulerLayerSpec,
    },
    UpdateRulerLayer {
        id: NodeId,
        spec: RulerLayerSpec,
    },
    SetStylusBackend(StylusBackendPref),
    MoveLayerIntoGroup {
        layer_id: NodeId,
        group_id: NodeId,
    },
    MoveLayerOutOfGroup(NodeId),
    ToggleGroupCollapsed(NodeId),
    AddLayerMask(NodeId),
    DeleteLayerMask(NodeId),
    ToggleLayerMaskEnabled(NodeId),
    ToggleEditLayerMask(NodeId),
    SetLayerWatercolorFringe {
        id: NodeId,
        fringe: f32,
    },
    AddUserSwatch([f32; 4]),
    RemoveUserSwatch(usize),
    CommitActiveVectorCurve,
    CancelActiveVectorCurve,
    RasterizeVectorLayer(NodeId),
    RecolorActiveVectorLayer([f32; 4]),
    SelectVectorStroke {
        stroke_id: u64,
        additive: bool,
    },
    ClearVectorStrokeSelection,
    SetSelectedVectorStrokesWidth(f32),
    SetSelectedVectorStrokesColor([f32; 4]),
    SetSelectedVectorStrokesBrushPreset(String),
    ToggleSelectedVectorAnchorCorner,
    SplitSelectedVectorStroke,
    JoinSelectedVectorStrokes,
    TransformSelectedVectorStrokes {
        dx: f32,
        dy: f32,
        scale_x: f32,
        scale_y: f32,
        rotation_rad: f32,
    },
    DeleteLayer(NodeId),
    MoveLayerUp(NodeId),
    MoveLayerDown(NodeId),
    ClearLayer(NodeId),
    MergeLayerDown(NodeId),
    SelectLayer(NodeId),
    SelectLayerMulti {
        id: NodeId,
        additive: bool,
        range: bool,
    },
    SetSelectedLayersVisible(bool),
    SetSelectedLayersLocked(bool),
    DeleteSelectedLayers,
    GroupSelectedLayers,
    SetLayerVisible(NodeId, bool),
    SetLayerLocked(NodeId, bool),
    SetLayerSelectionSource(NodeId, bool),
    SetLayerPaperTexture {
        id: NodeId,
        texture: Option<LayerPaperTexture>,
    },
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
    SplitBlenderByDepth(f32),
    ApplyPosterGradientMapPreset(String),
    RefreshBlenderDetection,
    InstallBlenderOnDemand,
    InstallBlenderBridgeExtension,
    SetCustomBlenderPath(Option<String>),
    LaunchBlenderWithBridge {
        blend_path: Option<String>,
    },
    RequestQuit,
    ConfirmQuitDiscard,
    SaveAndQuit,
    CancelQuit,
    RestoreAutosave,
    DiscardAutosave,
    DiscardOwnedAutosaves,
    CheckExternalFileChanges,
    ResolveConflictSaveCopy,
    ResolveConflictReload,
    ResolveConflictOverwrite,
    DismissExternalConflict,
    SetSyncLibraryDir(Option<PathBuf>),
    SetSyncLibraryDirWithoutPersist(Option<PathBuf>),
    SyncLibraryNow,
    RevealSyncLibraryDir,
    DropFile(PathBuf),
    OpenExternalFile(PathBuf),
    CopySelection,
    CutSelection,
    PasteClipboard,
    DuplicateLayer(NodeId),
    RenameLayer {
        id: NodeId,
        name: String,
    },
    SetLiquifyMode(LiquifyMode),
    SetLiquifyStrength(f32),
    SetTransformMeshPoint {
        index: usize,
        pos: [f32; 2],
    },
    ApplyToneCurves {
        rgb: Vec<[f32; 2]>,
        r: Vec<[f32; 2]>,
        g: Vec<[f32; 2]>,
        b: Vec<[f32; 2]>,
    },
    PreviewToneCurves {
        rgb: Vec<[f32; 2]>,
        r: Vec<[f32; 2]>,
        g: Vec<[f32; 2]>,
        b: Vec<[f32; 2]>,
    },
    ToggleReferenceWindow,
    LoadReferenceImage(PathBuf),
    ClearReferenceImage,
    ToggleReferenceFlipH,
    ToggleReferenceGrayscale,
    SetReferenceZoom(f32),
    PickReferenceColor {
        x: u32,
        y: u32,
    },
    ToggleAnimationTimeline,
    AddAnimationFrame,
    DuplicateAnimationFrame,
    DeleteAnimationFrame,
    SelectAnimationFrame(usize),
    ToggleAnimationPlayback,
    SetAnimationFps(f32),
    ToggleOnionSkin,
    SetOnionSkinOpacity(f32),
    SetAutoCheckUpdates(bool),
    CheckForUpdates,
    DownloadUpdate,
    LaunchDownloadedUpdate,
    DismissUpdateBanner,
    SkipUpdateVersion(String),
    ExportDiagnostics,
    ExportDiagnosticsTo(PathBuf),
    OpenGitHubIssue,
    OpenCrashLogsDir,
    DismissCrashNotice,
    SetGlobalPressureCurve(GlobalPressureCurve),
    ApplyPressureCurvePreset(PressureCurvePreset),
    SetPenButtonAction {
        button: u8,
        action: PenButtonAction,
    },
    SetWorkspacePreset(WorkspacePreset),
    TogglePanelSide(StudioPanelId),
    TogglePanelCollapsed(StudioPanelId),
    SetSplitViewMode(SplitViewMode),
    ToggleSplitGrayscale,
    SetOnboardingStep(u8),
    CompleteOnboarding,
    ReopenOnboarding,
    SetShowWelcomeOnStartup(bool),
    OpenWelcomeHub,
    StartNewArtworkFromWelcome {
        width: u32,
        height: u32,
    },
    OpenRecentArtwork(PathBuf),
    TogglePinRecentArtwork(String),
    RemoveRecentArtwork(String),
    RevealRecentArtwork(PathBuf),
    PruneMissingRecentArtworks,
    ClearRecentArtworks,
}

#[derive(Clone, Debug)]
struct ClipboardBuffer {
    width: u32,
    height: u32,
    origin_x: u32,
    origin_y: u32,
    pixels: Vec<[u16; 4]>,
}

struct DocumentTabSnapshot {
    id: u64,
    document_generation: u64,
    title: String,
    canvas_w: u32,
    canvas_h: u32,
    current_project_path: Option<PathBuf>,
    last_loaded_file_fingerprint: Option<(PathBuf, Option<(u64, u64)>)>,
    last_loaded_file_meta: Option<ProjectDiskMeta>,
    external_conflict_path: Option<PathBuf>,
    autosave_session_path: PathBuf,
    restored_recovery_path: Option<PathBuf>,
    store: DocumentStore,
    active_layer: NodeId,
    selected_layers: HashSet<NodeId>,
    zoom: f32,
    pan: [f32; 2],
    rotation_rad: f32,
    flip_h: bool,
    selection: SelectionMask,
    timelapse: Arc<TimelapseRecorder>,
    trajectory: TrajectoryRecorder,
    last_saved_commit_id: Option<CommitId>,
    last_autosave_commit_id: Option<CommitId>,
    bridge_slot_layers: HashMap<String, NodeId>,
    bridge_depth_split_t: f32,
    bridge_last_shaded: Option<BridgeCachedPass>,
    bridge_last_depth: Option<BridgeCachedPass>,
    perspective_enabled: bool,
    perspective_source_label: String,
    perspective_guide: Option<PerspectiveGuide>,
    focused_ruler_layer: Option<NodeId>,
    focus_transitions: HashMap<CommitId, (Option<NodeId>, Option<NodeId>)>,
    last_sai2_import_report: Option<Sai2ImportReport>,
}

#[derive(Clone)]
struct BridgeCachedPass {
    sync_seq: u64,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl DocumentTabSnapshot {
    fn placeholder(
        id: u64,
        document_generation: u64,
        title: String,
        timelapse_enabled: bool,
    ) -> Self {
        let mut store = DocumentStore::new(
            1,
            1,
            ColorProfile::LinearRgba16 {
                gamut: ColorGamut::DisplayP3,
            },
        );
        let timelapse = make_fresh_timelapse(timelapse_enabled);
        store.add_observer(timelapse.clone());
        Self {
            id,
            document_generation,
            title,
            canvas_w: 1,
            canvas_h: 1,
            current_project_path: None,
            last_loaded_file_fingerprint: None,
            last_loaded_file_meta: None,
            external_conflict_path: None,
            autosave_session_path: next_autosave_session_path(),
            restored_recovery_path: None,
            store,
            active_layer: NodeId(1),
            selected_layers: HashSet::from([NodeId(1)]),
            zoom: 1.0,
            pan: [0.0, 0.0],
            rotation_rad: 0.0,
            flip_h: false,
            selection: SelectionMask::new_empty(1, 1),
            timelapse,
            trajectory: TrajectoryRecorder::new(),
            last_saved_commit_id: None,
            last_autosave_commit_id: None,
            bridge_slot_layers: HashMap::new(),
            bridge_depth_split_t: 0.50,
            bridge_last_shaded: None,
            bridge_last_depth: None,
            perspective_enabled: true,
            perspective_source_label: String::new(),
            perspective_guide: None,
            focused_ruler_layer: None,
            focus_transitions: HashMap::new(),
            last_sai2_import_report: None,
        }
    }
}

/// Active canvas playback source in replay preview mode.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ReplaySource {
    #[default]
    TimelapseFrames,
    StrokeTrajectory,
}

struct BgJobResult {
    message: String,
    refresh_backend: bool,
    refresh_blender: bool,
}

fn make_fresh_timelapse(enabled: bool) -> Arc<TimelapseRecorder> {
    let tl = Arc::new(TimelapseRecorder::start(TimelapseConfig {
        target_max_dim: 512,
        record_branch: "main".to_owned(),
        queue_capacity: 64,
    }));
    tl.set_enabled(enabled);
    tl
}

#[derive(Clone, Debug)]
enum SelectionDragState {
    Rect { start: [f32; 2], current: [f32; 2] },
    Ellipse { start: [f32; 2], current: [f32; 2] },
    Lasso { points: Vec<[f32; 2]> },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum TransformDragKind {
    Move,
    Corner(usize),
    Rotate,
    MeshPoint(usize),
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
    start_corners: [[f32; 2]; 4],
    start_mesh_points: Vec<[f32; 2]>,
    start_pointer_angle: f32,
    start_pointer_dist: f32,
}

#[derive(Clone, Debug)]
struct RulerDragState {
    node_id: NodeId,
    handle: RulerHandleKind,
    start_spec: RulerLayerSpec,
    preview_spec: RulerLayerSpec,
    start_focused_ruler: Option<NodeId>,
    start_doc: [f32; 2],
    pivot_doc: [f32; 2],
    start_pointer_angle: f32,
}

#[derive(Clone, Debug)]
enum VectorEditDragState {
    MoveAnchor {
        stroke_id: u64,
        pt_idx: usize,
        orig_stroke: VectorStroke,
    },
    AdjustPressure {
        stroke_id: u64,
        pt_idx: usize,
        start_sy: f32,
        start_pressure: f32,
        orig_stroke: VectorStroke,
    },
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum TransformMode {
    #[default]
    ScaleRotate,
    PerspectiveDeform,
    MeshWarp,
}

#[derive(Clone, Debug)]
enum TransformTargetKind {
    Raster {
        orig_tiles: BTreeMap<TileCoord, TileId>,
        base_tiles_without_lifted: HashMap<TileCoord, TileBuffer>,
        target_bounds: RectU32,
        source_rgba: Vec<u16>,
    },
    Vector {
        orig_strokes: Vec<VectorStroke>,
        affected_stroke_ids: HashSet<u64>,
        unaffected_buffers: HashMap<TileCoord, TileBuffer>,
        target_bounds: RectU32,
        preview_rgba: Vec<u16>,
    },
}

#[derive(Clone, Debug)]
struct TransformTargetNode {
    node_id: NodeId,
    kind: TransformTargetKind,
}

#[derive(Clone, Debug)]
struct FreeTransformSession {
    layer_id: NodeId,
    targets: Vec<TransformTargetNode>,
    canvas_size: (u32, u32),
    orig_bounds: RectU32,
    source_rgba: Vec<u16>,
    base_tiles_without_lifted: HashMap<TileCoord, TileBuffer>,
    mode: TransformMode,
    corners: [[f32; 2]; 4],
    inv_homography: Option<[f32; 9]>,
    mesh_cols: usize,
    mesh_rows: usize,
    mesh_points: Vec<[f32; 2]>,
    mesh_inv_homographies: Vec<Option<[f32; 9]>>,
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

    fn sync_corners_from_affine(&mut self) {
        let hw = self.orig_bounds.width as f32 * 0.5;
        let hh = self.orig_bounds.height as f32 * 0.5;
        self.corners = [
            self.local_to_doc(-hw, -hh),
            self.local_to_doc(hw, -hh),
            self.local_to_doc(hw, hh),
            self.local_to_doc(-hw, hh),
        ];
        self.recompute_homography();
    }

    fn recompute_homography(&mut self) {
        self.inv_homography = solve_quad_to_src_homography(
            &self.corners,
            self.orig_bounds.width as f32,
            self.orig_bounds.height as f32,
        );
    }

    fn init_mesh_from_corners(&mut self) {
        self.mesh_points = mesh_points_from_corners(&self.corners, self.mesh_cols, self.mesh_rows);
        self.recompute_mesh_homographies();
    }

    fn set_mesh_grid_dims(&mut self, cols: usize, rows: usize) {
        let cols = cols.clamp(2, 8);
        let rows = rows.clamp(2, 8);
        self.mesh_cols = cols;
        self.mesh_rows = rows;
        let corners = self.corners_doc();
        self.mesh_points = mesh_points_from_corners(&corners, cols, rows);
        self.recompute_mesh_homographies();
    }

    fn recompute_mesh_homographies(&mut self) {
        let cols = self.mesh_cols.clamp(2, 8);
        let rows = self.mesh_rows.clamp(2, 8);
        let cell_cols = cols - 1;
        let cell_rows = rows - 1;
        let cell_w = ((self.orig_bounds.width as f32).max(1.0) / cell_cols as f32).max(1e-4);
        let cell_h = ((self.orig_bounds.height as f32).max(1.0) / cell_rows as f32).max(1e-4);
        self.mesh_inv_homographies
            .resize(cell_cols * cell_rows, None);
        for cy in 0..cell_rows {
            for cx in 0..cell_cols {
                let p00 = self.mesh_points[cy * cols + cx];
                let p10 = self.mesh_points[cy * cols + cx + 1];
                let p11 = self.mesh_points[(cy + 1) * cols + cx + 1];
                let p01 = self.mesh_points[(cy + 1) * cols + cx];
                let quad = [p00, p10, p11, p01];
                self.mesh_inv_homographies[cy * cell_cols + cx] =
                    solve_quad_to_src_homography(&quad, cell_w, cell_h);
            }
        }
    }

    fn doc_to_source_uv(&self, dx: f32, dy: f32) -> [f32; 2] {
        if self.mode == TransformMode::MeshWarp {
            let cols = self.mesh_cols.clamp(2, 8);
            let rows = self.mesh_rows.clamp(2, 8);
            let cell_cols = cols - 1;
            let cell_rows = rows - 1;
            let cell_w = ((self.orig_bounds.width as f32).max(1.0) / cell_cols as f32).max(1e-4);
            let cell_h = ((self.orig_bounds.height as f32).max(1.0) / cell_rows as f32).max(1e-4);
            for cy in 0..cell_rows {
                for cx in 0..cell_cols {
                    let p00 = self.mesh_points[cy * cols + cx];
                    let p10 = self.mesh_points[cy * cols + cx + 1];
                    let p11 = self.mesh_points[(cy + 1) * cols + cx + 1];
                    let p01 = self.mesh_points[(cy + 1) * cols + cx];
                    let min_x = p00[0].min(p10[0]).min(p11[0]).min(p01[0]) - 1.0;
                    let max_x = p00[0].max(p10[0]).max(p11[0]).max(p01[0]) + 1.0;
                    let min_y = p00[1].min(p10[1]).min(p11[1]).min(p01[1]) - 1.0;
                    let max_y = p00[1].max(p10[1]).max(p11[1]).max(p01[1]) + 1.0;
                    if dx < min_x || dx > max_x || dy < min_y || dy > max_y {
                        continue;
                    }
                    if let Some(h) = self
                        .mesh_inv_homographies
                        .get(cy * cell_cols + cx)
                        .copied()
                        .flatten()
                    {
                        let denom = h[6] * dx + h[7] * dy + h[8];
                        if denom.abs() > 1e-6 {
                            let ul = (h[0] * dx + h[1] * dy + h[2]) / denom;
                            let vl = (h[3] * dx + h[4] * dy + h[5]) / denom;
                            if (-0.25..=cell_w + 0.25).contains(&ul)
                                && (-0.25..=cell_h + 0.25).contains(&vl)
                            {
                                return [cx as f32 * cell_w + ul, cy as f32 * cell_h + vl];
                            }
                        }
                    }
                }
            }
            return [-100.0, -100.0];
        }
        if self.mode == TransformMode::PerspectiveDeform {
            if let Some(h) = self.inv_homography {
                let denom = h[6] * dx + h[7] * dy + h[8];
                if denom.abs() > 1e-6 {
                    return [
                        (h[0] * dx + h[1] * dy + h[2]) / denom,
                        (h[3] * dx + h[4] * dy + h[5]) / denom,
                    ];
                }
            }
            return [-100.0, -100.0];
        }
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
        if self.mode == TransformMode::PerspectiveDeform {
            return self.corners;
        }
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
        if self.mode == TransformMode::PerspectiveDeform {
            let mid_x = (self.corners[0][0] + self.corners[1][0]) * 0.5;
            let mid_y = (self.corners[0][1] + self.corners[1][1]) * 0.5;
            return [mid_x, mid_y - 26.0];
        }
        let hh = self.orig_bounds.height as f32 * 0.5;
        self.local_to_doc(
            0.0,
            -(hh * self.scale_y.abs() + 26.0) / self.scale_y.abs().max(0.1),
        )
    }

    fn sample_bilinear_linear(&self, u: f32, v: f32) -> [f32; 4] {
        sample_rgba_bilinear_linear(
            &self.source_rgba,
            self.orig_bounds.width,
            self.orig_bounds.height,
            u,
            v,
        )
    }

    fn sample_targets_bilinear_linear(&self, u: f32, v: f32) -> [f32; 4] {
        let doc_x = self.orig_bounds.x as f32 + u;
        let doc_y = self.orig_bounds.y as f32 + v;
        let mut acc = [0.0_f32; 4];
        for target in &self.targets {
            let (tb, buf) = match &target.kind {
                TransformTargetKind::Raster {
                    target_bounds,
                    source_rgba,
                    ..
                } => (*target_bounds, source_rgba.as_slice()),
                TransformTargetKind::Vector {
                    target_bounds,
                    preview_rgba,
                    ..
                } => (*target_bounds, preview_rgba.as_slice()),
            };
            if tb.width == 0 || tb.height == 0 {
                continue;
            }
            let tu = doc_x - tb.x as f32;
            let tv = doc_y - tb.y as f32;
            if tu < -1.0 || tv < -1.0 || tu > tb.width as f32 + 1.0 || tv > tb.height as f32 + 1.0 {
                continue;
            }
            let s = sample_rgba_bilinear_linear(buf, tb.width, tb.height, tu, tv);
            if s[3] > 1e-4 {
                acc = blend_premul_pixel(acc, s, BlendMode::Normal);
            }
        }
        acc
    }

    fn source_doc_to_transformed_doc(&self, sx: f32, sy: f32) -> [f32; 2] {
        match self.mode {
            TransformMode::ScaleRotate => {
                let orig_center = self.orig_center();
                self.local_to_doc(sx - orig_center[0], sy - orig_center[1])
            }
            TransformMode::PerspectiveDeform => {
                if let Some(fwd) = self.inv_homography.and_then(invert_3x3) {
                    let u = sx - self.orig_bounds.x as f32;
                    let v = sy - self.orig_bounds.y as f32;
                    let denom = fwd[6] * u + fwd[7] * v + fwd[8];
                    if denom.abs() > 1e-6 {
                        return [
                            (fwd[0] * u + fwd[1] * v + fwd[2]) / denom,
                            (fwd[3] * u + fwd[4] * v + fwd[5]) / denom,
                        ];
                    }
                }
                let orig_center = self.orig_center();
                self.local_to_doc(sx - orig_center[0], sy - orig_center[1])
            }
            TransformMode::MeshWarp => {
                let cols = self.mesh_cols.clamp(2, 8);
                let rows = self.mesh_rows.clamp(2, 8);
                let cell_cols = cols - 1;
                let cell_rows = rows - 1;
                let total_w = (self.orig_bounds.width as f32).max(1.0);
                let total_h = (self.orig_bounds.height as f32).max(1.0);
                let cell_w = (total_w / cell_cols as f32).max(1e-4);
                let cell_h = (total_h / cell_rows as f32).max(1e-4);
                let u = (sx - self.orig_bounds.x as f32).clamp(0.0, total_w);
                let v = (sy - self.orig_bounds.y as f32).clamp(0.0, total_h);
                let cx = ((u / cell_w).floor() as usize).min(cell_cols - 1);
                let cy = ((v / cell_h).floor() as usize).min(cell_rows - 1);
                let ul = u - (cx as f32) * cell_w;
                let vl = v - (cy as f32) * cell_h;
                if let Some(fwd) = self
                    .mesh_inv_homographies
                    .get(cy * cell_cols + cx)
                    .copied()
                    .flatten()
                    .and_then(invert_3x3)
                {
                    let denom = fwd[6] * ul + fwd[7] * vl + fwd[8];
                    if denom.abs() > 1e-6 {
                        return [
                            (fwd[0] * ul + fwd[1] * vl + fwd[2]) / denom,
                            (fwd[3] * ul + fwd[4] * vl + fwd[5]) / denom,
                        ];
                    }
                }
                let tu = (ul / cell_w).clamp(0.0, 1.0);
                let tv = (vl / cell_h).clamp(0.0, 1.0);
                let p00 = self.mesh_points[cy * cols + cx];
                let p10 = self.mesh_points[cy * cols + cx + 1];
                let p11 = self.mesh_points[(cy + 1) * cols + cx + 1];
                let p01 = self.mesh_points[(cy + 1) * cols + cx];
                [
                    p00[0] * (1.0 - tu) * (1.0 - tv)
                        + p10[0] * tu * (1.0 - tv)
                        + p11[0] * tu * tv
                        + p01[0] * (1.0 - tu) * tv,
                    p00[1] * (1.0 - tu) * (1.0 - tv)
                        + p10[1] * tu * (1.0 - tv)
                        + p11[1] * tu * tv
                        + p01[1] * (1.0 - tu) * tv,
                ]
            }
        }
    }

    fn effective_scale_factor(&self) -> f32 {
        match self.mode {
            TransformMode::ScaleRotate => {
                ((self.scale_x.abs() + self.scale_y.abs()) * 0.5).clamp(0.05, 20.0)
            }
            TransformMode::PerspectiveDeform | TransformMode::MeshWarp => {
                let bw = self.orig_bounds.width as f32;
                let bh = self.orig_bounds.height as f32;
                if bw <= 1.0 && bh <= 1.0 {
                    return 1.0;
                }
                let c = self.orig_center();
                let o = self.source_doc_to_transformed_doc(c[0], c[1]);
                let step_x = (bw * 0.25).clamp(0.25, 10.0);
                let step_y = (bh * 0.25).clamp(0.25, 10.0);
                let dx = self.source_doc_to_transformed_doc(c[0] + step_x, c[1]);
                let dy = self.source_doc_to_transformed_doc(c[0], c[1] + step_y);
                let sx = (dx[0] - o[0]).hypot(dx[1] - o[1]) / step_x;
                let sy = (dy[0] - o[0]).hypot(dy[1] - o[1]) / step_y;
                if bw <= 1.0 {
                    sy.clamp(0.05, 20.0)
                } else if bh <= 1.0 {
                    sx.clamp(0.05, 20.0)
                } else {
                    ((sx + sy) * 0.5).clamp(0.05, 20.0)
                }
            }
        }
    }

    fn transformed_bounds_doc(&self) -> (i32, i32, i32, i32) {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        if self.mode == TransformMode::MeshWarp {
            for c in &self.mesh_points {
                min_x = min_x.min(c[0]);
                min_y = min_y.min(c[1]);
                max_x = max_x.max(c[0]);
                max_y = max_y.max(c[1]);
            }
        } else {
            for c in self.corners_doc() {
                min_x = min_x.min(c[0]);
                min_y = min_y.min(c[1]);
                max_x = max_x.max(c[0]);
                max_y = max_y.max(c[1]);
            }
        }
        (
            (min_x.floor() as i32 - 2).clamp(0, self.canvas_size.0 as i32 - 1),
            (min_y.floor() as i32 - 2).clamp(0, self.canvas_size.1 as i32 - 1),
            (max_x.ceil() as i32 + 2).clamp(0, self.canvas_size.0 as i32 - 1),
            (max_y.ceil() as i32 + 2).clamp(0, self.canvas_size.1 as i32 - 1),
        )
    }
}

fn sample_rgba_bilinear_linear(
    source_rgba: &[u16],
    width: u32,
    height: u32,
    u: f32,
    v: f32,
) -> [f32; 4] {
    let w = width as i32;
    let h = height as i32;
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
            u16_to_f32(source_rgba[idx]),
            u16_to_f32(source_rgba[idx + 1]),
            u16_to_f32(source_rgba[idx + 2]),
            u16_to_f32(source_rgba[idx + 3]),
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

fn mesh_points_from_corners(corners: &[[f32; 2]; 4], cols: usize, rows: usize) -> Vec<[f32; 2]> {
    let cols = cols.clamp(2, 8);
    let rows = rows.clamp(2, 8);
    let mut pts = Vec::with_capacity(cols * rows);
    let [tl, tr, br, bl] = *corners;
    for row in 0..rows {
        let v = row as f32 / (rows - 1) as f32;
        let lx = tl[0] + (bl[0] - tl[0]) * v;
        let ly = tl[1] + (bl[1] - tl[1]) * v;
        let rx = tr[0] + (br[0] - tr[0]) * v;
        let ry = tr[1] + (br[1] - tr[1]) * v;
        for col in 0..cols {
            let u = col as f32 / (cols - 1) as f32;
            pts.push([lx + (rx - lx) * u, ly + (ry - ly) * u]);
        }
    }
    pts
}

/// Converts pixels to inches at `dpi`.
#[must_use]
pub fn px_to_inches(px: f32, dpi: f32) -> f32 {
    px / dpi.max(1.0)
}

/// Converts inches to pixels at `dpi`.
#[must_use]
pub fn inches_to_px(inches: f32, dpi: f32) -> f32 {
    inches * dpi.max(1.0)
}

/// Converts pixels to centimeters at `dpi`.
#[must_use]
pub fn px_to_cm(px: f32, dpi: f32) -> f32 {
    px_to_inches(px, dpi) * 2.54
}

/// Converts pixels to millimeters at `dpi`.
#[must_use]
pub fn px_to_mm(px: f32, dpi: f32) -> f32 {
    px_to_inches(px, dpi) * 25.4
}

/// Converts millimeters to pixels at `dpi`.
#[must_use]
pub fn mm_to_px(mm: f32, dpi: f32) -> f32 {
    (mm / 25.4) * dpi.max(1.0)
}

/// Solves a projective 3x3 homography mapping document `(dx, dy)` to source `[0..w, 0..h]`
/// given the 4 transformed corners `[TL, TR, BR, BL]` in document space.
fn solve_quad_to_src_homography(quad: &[[f32; 2]; 4], w: f32, h: f32) -> Option<[f32; 9]> {
    let w = w.max(1e-4);
    let h = h.max(1e-4);
    let src = [
        [0.0_f64, 0.0],
        [w as f64, 0.0],
        [w as f64, h as f64],
        [0.0, h as f64],
    ];
    let mut a = [[0.0_f64; 9]; 8];
    for i in 0..4 {
        let x = quad[i][0] as f64;
        let y = quad[i][1] as f64;
        let u = src[i][0];
        let v = src[i][1];
        a[i * 2] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u];
        a[i * 2 + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v];
    }
    for col in 0..8 {
        let mut pivot_row = col;
        let mut max_val = a[col][col].abs();
        for (r, row) in a.iter().enumerate().skip(col + 1) {
            if row[col].abs() > max_val {
                max_val = row[col].abs();
                pivot_row = r;
            }
        }
        if max_val < 1e-10 {
            return None;
        }
        a.swap(col, pivot_row);
        let pivot = a[col][col];
        for v in &mut a[col][col..] {
            *v /= pivot;
        }
        let pivot_vals = a[col];
        for (r, row) in a.iter_mut().enumerate() {
            if r == col {
                continue;
            }
            let factor = row[col];
            if factor.abs() > 1e-14 {
                for (dst, &src) in row[col..].iter_mut().zip(&pivot_vals[col..]) {
                    *dst -= factor * src;
                }
            }
        }
    }
    Some([
        a[0][8] as f32,
        a[1][8] as f32,
        a[2][8] as f32,
        a[3][8] as f32,
        a[4][8] as f32,
        a[5][8] as f32,
        a[6][8] as f32,
        a[7][8] as f32,
        1.0,
    ])
}

fn invert_3x3(m: [f32; 9]) -> Option<[f32; 9]> {
    let m: [f64; 9] = m.map(f64::from);
    let c00 = m[4] * m[8] - m[5] * m[7];
    let c01 = -(m[3] * m[8] - m[5] * m[6]);
    let c02 = m[3] * m[7] - m[4] * m[6];
    let det = m[0] * c00 + m[1] * c01 + m[2] * c02;
    if det.abs() < 1e-12 || !det.is_finite() {
        return None;
    }
    let inv_det = 1.0 / det;
    let c10 = -(m[1] * m[8] - m[2] * m[7]);
    let c11 = m[0] * m[8] - m[2] * m[6];
    let c12 = -(m[0] * m[7] - m[1] * m[6]);
    let c20 = m[1] * m[5] - m[2] * m[4];
    let c21 = -(m[0] * m[5] - m[2] * m[3]);
    let c22 = m[0] * m[4] - m[1] * m[3];
    Some([
        (c00 * inv_det) as f32,
        (c10 * inv_det) as f32,
        (c20 * inv_det) as f32,
        (c01 * inv_det) as f32,
        (c11 * inv_det) as f32,
        (c21 * inv_det) as f32,
        (c02 * inv_det) as f32,
        (c12 * inv_det) as f32,
        (c22 * inv_det) as f32,
    ])
}

enum PreparedTileSource<'a> {
    Promoted(&'a TilePool),
    Unpromoted(UnpromotedTileSource<'a>),
    Override {
        promote: bool,
        pool: &'a TilePool,
        overrides: HashMap<TileId, Arc<TileBuffer>>,
    },
}

impl TileSource for PreparedTileSource<'_> {
    fn get_tile(&self, id: TileId) -> Option<Arc<TileBuffer>> {
        match self {
            Self::Promoted(pool) => pool.get_tile(id),
            Self::Unpromoted(src) => src.get_tile(id),
            Self::Override {
                promote,
                pool,
                overrides,
            } => {
                if let Some(buf) = overrides.get(&id) {
                    return Some(Arc::clone(buf));
                }
                if *promote {
                    pool.get_tile(id)
                } else {
                    pool.get_unpromoted(id)
                }
            }
        }
    }
}

struct PreparedComposite<'a> {
    snap: DocumentSnapshot,
    source: PreparedTileSource<'a>,
    filter_preview_valid: bool,
}

#[derive(Clone, Debug, Default)]
struct ReferenceImageState {
    visible: bool,
    path: Option<String>,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    revision: u64,
    zoom: f32,
    flip_h: bool,
    grayscale: bool,
}

#[derive(Clone, Debug)]
struct AnimationState {
    enabled: bool,
    playing: bool,
    fps: f32,
    accumulator_sec: f32,
    current_frame: usize,
    onion_skin_enabled: bool,
    onion_skin_opacity: f32,
}

impl Default for AnimationState {
    fn default() -> Self {
        Self {
            enabled: false,
            playing: false,
            fps: 12.0,
            accumulator_sec: 0.0,
            current_frame: 0,
            onion_skin_enabled: true,
            onion_skin_opacity: 0.35,
        }
    }
}

#[derive(Clone, Debug)]
struct ToolBrushProfile {
    radius: f32,
    opacity: f32,
    hardness: f32,
    texture: BrushTextureKind,
    texture_strength: f32,
    roundness: f32,
    rotation: f32,
    angle_follow: bool,
    scatter: f32,
    size_jitter: f32,
    angle_jitter: f32,
    stabilizer_level: u8,
    tip_id: String,
    watercolor_dilution: f32,
    watercolor_persistence: f32,
    min_size: f32,
    min_density: f32,
    blending: f32,
    color_amount: f32,
    keep_opacity: bool,
    pigment_mix: f32,
    pigment_luminance_preserve: f32,
    tilt_size: f32,
    tilt_roundness: f32,
    tilt_angle_follow: f32,
    tilt_scatter: f32,
    tilt_texture_density: f32,
    tilt_overridden: bool,
}

impl ToolBrushProfile {
    fn default_for(tool: ActiveTool) -> Self {
        match tool {
            ActiveTool::Pencil => {
                let p = BrushPreset::default_pencil(4.0);
                Self {
                    radius: 4.0,
                    opacity: 0.72,
                    hardness: 0.62,
                    texture: BrushTextureKind::PaperGrain,
                    texture_strength: 0.45,
                    roundness: 1.0,
                    rotation: 0.0,
                    angle_follow: false,
                    scatter: 0.0,
                    size_jitter: 0.0,
                    angle_jitter: 0.0,
                    stabilizer_level: 3,
                    tip_id: "pencil-grain".to_owned(),
                    watercolor_dilution: 0.35,
                    watercolor_persistence: 0.78,
                    min_size: 0.35,
                    min_density: 0.15,
                    blending: 0.0,
                    color_amount: 1.0,
                    keep_opacity: false,
                    pigment_mix: p.pigment_mix,
                    pigment_luminance_preserve: p.pigment_luminance_preserve,
                    tilt_size: p.tilt_size,
                    tilt_roundness: p.tilt_roundness,
                    tilt_angle_follow: p.tilt_angle_follow,
                    tilt_scatter: p.tilt_scatter,
                    tilt_texture_density: p.tilt_texture_density,
                    tilt_overridden: false,
                }
            }
            ActiveTool::Marker => {
                let p = BrushPreset::default_marker(14.0);
                Self {
                    radius: 14.0,
                    opacity: 0.85,
                    hardness: 0.78,
                    texture: BrushTextureKind::None,
                    texture_strength: 0.0,
                    roundness: 0.45,
                    rotation: -0.45,
                    angle_follow: false,
                    scatter: 0.0,
                    size_jitter: 0.0,
                    angle_jitter: 0.0,
                    stabilizer_level: 3,
                    tip_id: "marker-chisel".to_owned(),
                    watercolor_dilution: 0.35,
                    watercolor_persistence: 0.78,
                    min_size: 0.65,
                    min_density: 0.45,
                    blending: 0.0,
                    color_amount: 1.0,
                    keep_opacity: false,
                    pigment_mix: p.pigment_mix,
                    pigment_luminance_preserve: p.pigment_luminance_preserve,
                    tilt_size: p.tilt_size,
                    tilt_roundness: p.tilt_roundness,
                    tilt_angle_follow: p.tilt_angle_follow,
                    tilt_scatter: p.tilt_scatter,
                    tilt_texture_density: p.tilt_texture_density,
                    tilt_overridden: false,
                }
            }
            ActiveTool::Watercolor => {
                let p = BrushPreset::default_watercolor(18.0);
                Self {
                    radius: 18.0,
                    opacity: 0.78,
                    hardness: 0.45,
                    texture: BrushTextureKind::WatercolorColdPress,
                    texture_strength: 0.35,
                    roundness: 1.0,
                    rotation: 0.0,
                    angle_follow: false,
                    scatter: 0.0,
                    size_jitter: 0.0,
                    angle_jitter: 0.0,
                    stabilizer_level: 3,
                    tip_id: "round-soft".to_owned(),
                    watercolor_dilution: 0.35,
                    watercolor_persistence: 0.78,
                    min_size: 0.45,
                    min_density: 0.15,
                    blending: 0.65,
                    color_amount: 1.0,
                    keep_opacity: false,
                    pigment_mix: p.pigment_mix,
                    pigment_luminance_preserve: p.pigment_luminance_preserve,
                    tilt_size: p.tilt_size,
                    tilt_roundness: p.tilt_roundness,
                    tilt_angle_follow: p.tilt_angle_follow,
                    tilt_scatter: p.tilt_scatter,
                    tilt_texture_density: p.tilt_texture_density,
                    tilt_overridden: false,
                }
            }
            ActiveTool::Airbrush => {
                let p = BrushPreset::default_airbrush(28.0);
                Self {
                    radius: 28.0,
                    opacity: 0.35,
                    hardness: 0.15,
                    texture: BrushTextureKind::None,
                    texture_strength: 0.0,
                    roundness: 1.0,
                    rotation: 0.0,
                    angle_follow: false,
                    scatter: 0.0,
                    size_jitter: 0.0,
                    angle_jitter: 0.0,
                    stabilizer_level: 2,
                    tip_id: "airbrush-soft".to_owned(),
                    watercolor_dilution: 0.35,
                    watercolor_persistence: 0.78,
                    min_size: 0.50,
                    min_density: 0.05,
                    blending: 0.0,
                    color_amount: 1.0,
                    keep_opacity: false,
                    pigment_mix: p.pigment_mix,
                    pigment_luminance_preserve: p.pigment_luminance_preserve,
                    tilt_size: p.tilt_size,
                    tilt_roundness: p.tilt_roundness,
                    tilt_angle_follow: p.tilt_angle_follow,
                    tilt_scatter: p.tilt_scatter,
                    tilt_texture_density: p.tilt_texture_density,
                    tilt_overridden: false,
                }
            }
            ActiveTool::Smudge => Self {
                radius: 16.0,
                opacity: 0.75,
                hardness: 0.4,
                texture: BrushTextureKind::None,
                texture_strength: 0.0,
                roundness: 1.0,
                rotation: 0.0,
                angle_follow: false,
                scatter: 0.0,
                size_jitter: 0.0,
                angle_jitter: 0.0,
                stabilizer_level: 2,
                tip_id: "round-soft".to_owned(),
                watercolor_dilution: 0.35,
                watercolor_persistence: 0.78,
                min_size: 0.25,
                min_density: 0.35,
                blending: 1.0,
                color_amount: 1.0,
                keep_opacity: false,
                pigment_mix: 0.0,
                pigment_luminance_preserve: DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
                tilt_size: 0.0,
                tilt_roundness: 0.0,
                tilt_angle_follow: 0.0,
                tilt_scatter: 0.0,
                tilt_texture_density: 0.0,
                tilt_overridden: false,
            },
            ActiveTool::Blur => Self {
                radius: 18.0,
                opacity: 0.75,
                hardness: 0.35,
                texture: BrushTextureKind::None,
                texture_strength: 0.0,
                roundness: 1.0,
                rotation: 0.0,
                angle_follow: false,
                scatter: 0.0,
                size_jitter: 0.0,
                angle_jitter: 0.0,
                stabilizer_level: 2,
                tip_id: "round-soft".to_owned(),
                watercolor_dilution: 0.0,
                watercolor_persistence: 0.5,
                min_size: 0.30,
                min_density: 0.30,
                blending: 0.0,
                color_amount: 1.0,
                keep_opacity: false,
                pigment_mix: 0.0,
                pigment_luminance_preserve: DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
                tilt_size: 0.0,
                tilt_roundness: 0.0,
                tilt_angle_follow: 0.0,
                tilt_scatter: 0.0,
                tilt_texture_density: 0.0,
                tilt_overridden: false,
            },
            ActiveTool::Liquify => Self {
                radius: 32.0,
                opacity: 1.0,
                hardness: 0.6,
                texture: BrushTextureKind::None,
                texture_strength: 0.0,
                roundness: 1.0,
                rotation: 0.0,
                angle_follow: false,
                scatter: 0.0,
                size_jitter: 0.0,
                angle_jitter: 0.0,
                stabilizer_level: 1,
                tip_id: "liquify".to_owned(),
                watercolor_dilution: 0.35,
                watercolor_persistence: 0.78,
                min_size: 0.20,
                min_density: 0.65,
                blending: 0.0,
                color_amount: 1.0,
                keep_opacity: false,
                pigment_mix: 0.0,
                pigment_luminance_preserve: DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
                tilt_size: 0.0,
                tilt_roundness: 0.0,
                tilt_angle_follow: 0.0,
                tilt_scatter: 0.0,
                tilt_texture_density: 0.0,
                tilt_overridden: false,
            },
            ActiveTool::Eraser => Self {
                radius: 20.0,
                opacity: 1.0,
                hardness: 0.85,
                texture: BrushTextureKind::None,
                texture_strength: 0.0,
                roundness: 1.0,
                rotation: 0.0,
                angle_follow: false,
                scatter: 0.0,
                size_jitter: 0.0,
                angle_jitter: 0.0,
                stabilizer_level: 2,
                tip_id: "round-hard".to_owned(),
                watercolor_dilution: 0.35,
                watercolor_persistence: 0.78,
                min_size: 0.05,
                min_density: 0.65,
                blending: 0.0,
                color_amount: 1.0,
                keep_opacity: false,
                pigment_mix: 0.0,
                pigment_luminance_preserve: DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
                tilt_size: 0.0,
                tilt_roundness: 0.0,
                tilt_angle_follow: 0.0,
                tilt_scatter: 0.0,
                tilt_texture_density: 0.0,
                tilt_overridden: false,
            },
            _ => Self {
                radius: 6.0,
                opacity: 1.0,
                hardness: 0.9,
                texture: BrushTextureKind::None,
                texture_strength: 0.45,
                roundness: 1.0,
                rotation: 0.0,
                angle_follow: false,
                scatter: 0.0,
                size_jitter: 0.0,
                angle_jitter: 0.0,
                stabilizer_level: 3,
                tip_id: "round-hard".to_owned(),
                watercolor_dilution: 0.35,
                watercolor_persistence: 0.78,
                min_size: 0.05,
                min_density: 0.65,
                blending: 0.0,
                color_amount: 1.0,
                keep_opacity: false,
                pigment_mix: 0.0,
                pigment_luminance_preserve: DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
                tilt_size: 0.0,
                tilt_roundness: 0.0,
                tilt_angle_follow: 0.0,
                tilt_scatter: 0.0,
                tilt_texture_density: 0.0,
                tilt_overridden: false,
            },
        }
    }
}

struct ActiveFillSpread {
    spread: FillSpreadField,
    before_rgba: Vec<u8>,
    after_rgba: Vec<u8>,
    elapsed_secs: f32,
    duration_secs: f32,
}

struct FilterPreviewState {
    layer_id: NodeId,
    base_commit_id: Option<CommitId>,
    override_tiles: HashMap<TileCoord, TileBuffer>,
}

type LayerThumbKey = (u32, u32, Arc<BTreeMap<TileCoord, TileId>>);
type TileThumbCacheKey = (u32, u32, TileCoord, TileId);
type TileThumbContrib = Vec<(u16, [f32; 4])>;

type CachedGpuFilterPreviewSession = (
    NodeId,
    Option<CommitId>,
    u64,
    RectU32,
    (u32, u32),
    GpuFilterPreviewSession,
);

/// Framework-agnostic headless controller driving `Saier Studio`.
pub struct StudioController {
    canvas_w: u32,
    canvas_h: u32,
    current_project_path: Option<PathBuf>,
    last_loaded_file_fingerprint: Option<(PathBuf, Option<(u64, u64)>)>,
    last_loaded_file_meta: Option<ProjectDiskMeta>,
    external_conflict_path: Option<PathBuf>,
    document_generation: u64,
    next_document_generation: u64,
    last_save_succeeded: bool,
    router: McpToolRouter,
    timelapse: Arc<TimelapseRecorder>,
    timelapse_enabled: bool,
    hover_trajectory_enabled: bool,
    trajectory: TrajectoryRecorder,
    active_stroke_points: Vec<StrokePoint>,
    pending_hover_points: Vec<StrokePoint>,
    hover_origin: std::time::Instant,
    last_hover_doc_pos: Option<[f32; 2]>,
    last_hover_time_ms: f64,
    device_id: String,
    lww_clock: LwwClock,
    sync_library_dir: Option<PathBuf>,
    library_migrated: bool,
    library_state: ArtistLibraryState,
    last_library_dir_fingerprint: Option<u64>,
    pending_sync_domains: [bool; 4],
    sync_library_status: String,
    suggested_cloud_drive: Option<CloudDriveSuggestion>,
    pending_coordinated_saves: HashMap<u64, PendingCoordinatedSave>,
    next_coordinated_save_id: u64,
    replay_mode: bool,
    replay_progress: f32,
    replay_playing: bool,
    replay_source: ReplaySource,
    replay_show_cursor: bool,
    video_backend: VideoEncoderBackend,
    bg_job_label: Option<String>,
    bg_job_rx: Option<std::sync::mpsc::Receiver<BgJobResult>>,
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
    brush_min_size: f32,
    brush_min_density: f32,
    brush_blending: f32,
    brush_color_amount: f32,
    brush_keep_opacity: bool,
    brush_pigment_mix: f32,
    brush_pigment_luminance_preserve: f32,
    brush_package_path: PathBuf,
    brush_tilt_size: f32,
    brush_tilt_roundness: f32,
    brush_tilt_angle_follow: f32,
    brush_tilt_scatter: f32,
    brush_tilt_texture_density: f32,
    brush_tilt_overridden: bool,
    active_tip_id: String,
    custom_presets: Vec<BrushPreset>,
    custom_tips: HashMap<String, CustomBrushTip>,
    active_custom_preset_id: Option<String>,
    tool_profiles: HashMap<ActiveTool, ToolBrushProfile>,
    tool_icons: HashMap<ActiveTool, String>,
    custom_brush_icons: HashMap<String, CustomBrushIconAsset>,
    brush_icons_revision: u64,
    stabilizer_strength: f32,
    stabilizer_level: u8,
    watercolor_dilution: f32,
    watercolor_persistence: f32,
    watercolor_wet_edge: f32,
    smudge_sample_all_layers: bool,
    pressure_gamma: f32,
    pressure_affects_size: bool,
    pressure_affects_opacity: bool,
    global_pressure_curve: GlobalPressureCurve,
    pressure_curve_lut: [f32; 256],
    pen_button_1: PenButtonAction,
    pen_button_2: PenButtonAction,
    stylus_backend: StylusBackendPref,
    stylus_runtime_info: StylusRuntimeInfo,
    fill_tolerance: f32,
    fill_close_gap_px: u32,
    fill_expand_px: i32,
    fill_sample_mode: SampleSourceMode,
    wand_tolerance: f32,
    wand_close_gap_px: u32,
    wand_contiguous: bool,
    wand_sample_mode: SampleSourceMode,
    gradient_radial: bool,
    gradient_to_transparent: bool,
    active_gradient_drag: Option<([f32; 2], [f32; 2])>,
    text_tool_content: String,
    text_tool_size: f32,
    color: [f32; 4],
    secondary_color: [f32; 4],
    transparent_erase_mode: bool,
    recent_colors: Vec<[f32; 4]>,
    user_swatches: Vec<[f32; 4]>,
    collapsed_groups: HashSet<NodeId>,
    selected_layers: HashSet<NodeId>,
    editing_mask_layer: Option<NodeId>,
    pan: [f32; 2],
    zoom: f32,
    rotation_rad: f32,
    flip_h: bool,
    show_grid: bool,
    dark_theme: bool,
    immersive_mode: bool,
    show_left_dock: bool,
    show_right_dock: bool,
    workspace_layout: WorkspaceLayout,
    active_popover: ActivePopover,
    cursor_screen_pos: Option<[f32; 2]>,
    eyedropper_loupe: Option<([f32; 2], [f32; 4])>,
    eyedropper_compare_color: Option<[f32; 4]>,
    brush_resize_preview: Option<([f32; 2], f32)>,
    shift_held: bool,
    alt_held: bool,
    nav_state: CanvasNavState,
    pen_pressure: f32,
    pen_tilt_x: f32,
    pen_tilt_y: f32,
    drawing_active: bool,
    live_session: Option<LiveStrokeSession>,
    smudge_tiles: HashMap<TileCoord, TileBuffer>,
    smudge_sample_tiles: HashMap<TileCoord, TileBuffer>,
    smudge_touched: HashSet<TileCoord>,
    smudge_state: SmudgeState,
    smudge_dirty: bool,
    stabilizer: Stabilizer,
    predictor: StrokePredictor,
    dab_gen: DabGenerator,
    stroke_points_count: usize,
    last_doc_pos: Option<[f32; 2]>,
    last_stroke_end_doc: Option<[f32; 2]>,
    stroke_start_doc: Option<[f32; 2]>,
    ruler: RulerState,
    symmetry: SymmetryState,
    committed_rgba_cache: Vec<u8>,
    active_layer_cache: ActiveLayerCompositeCache,
    live_dirty_tiles: HashMap<TileCoord, RectU32>,
    tiled_dirty_coords: HashSet<TileCoord>,
    tiled_all_dirty: bool,
    pub tiled_streaming_pending: bool,
    active_fill_spread: Option<ActiveFillSpread>,
    pending_fill_spread_rect: Option<(RectU32, Vec<u8>)>,
    overlay_rgba: Vec<u8>,
    overlay_prev_bounds: Option<RectU32>,
    overlay_dirty_rect: Option<RectU32>,
    pub overlay_dirty: bool,
    pub committed_dirty: bool,
    pub thumbnails_dirty: bool,
    pub proposal_dirty: bool,
    layer_thumbnails: HashMap<NodeId, Vec<u8>>,
    layer_thumb_keys: HashMap<NodeId, LayerThumbKey>,
    tile_thumb_contrib_cache: HashMap<TileThumbCacheKey, TileThumbContrib>,
    thumbnails_revision: u64,
    navigator_rgba: Vec<u8>,
    navigator_dirty_rects: Vec<RectU32>,
    navigator_needs_full_rebuild: bool,
    navigator_revision: u64,
    split_preview_w: u32,
    split_preview_h: u32,
    split_preview_grayscale: bool,
    split_preview_rgba: Vec<u8>,
    split_preview_revision: u64,
    active_proposal_id: Option<String>,
    proposal_opacity: f32,
    proposal_split_mode: bool,
    proposal_split_x: f32,
    selection: SelectionMask,
    selection_op: SelectionOp,
    selection_contours_doc: Vec<([f32; 2], [f32; 2])>,
    selection_revision: u64,
    active_selection_drag: Option<SelectionDragState>,
    free_transform: Option<FreeTransformSession>,
    active_vector_freehand: Option<Vec<VectorPoint>>,
    active_vector_curve: Vec<VectorPoint>,
    active_vector_edit_drag: Option<VectorEditDragState>,
    selected_vector_anchor: Option<(u64, usize)>,
    selected_vector_strokes: HashSet<u64>,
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
    bridge_depth_split_t: f32,
    bridge_sync_seq: u64,
    bridge_last_shaded: Option<BridgeCachedPass>,
    bridge_last_depth: Option<BridgeCachedPass>,
    perspective_enabled: bool,
    perspective_opacity: f32,
    perspective_source_label: String,
    perspective_guide: Option<PerspectiveGuide>,
    focused_ruler_layer: Option<NodeId>,
    focus_transitions: HashMap<CommitId, (Option<NodeId>, Option<NodeId>)>,
    active_ruler_drag: Option<RulerDragState>,
    ruler_preview: Option<(NodeId, RulerLayerSpec)>,
    hovered_ruler_handle: Option<(NodeId, RulerHandleKind)>,
    blender_install: Option<BlenderInstallation>,
    blender_extension_installed: bool,
    blender_custom_path: Option<String>,
    blender_install_in_progress: bool,
    last_saved_commit_id: Option<CommitId>,
    quit_confirm_open: bool,
    pending_close_tab_id: Option<u64>,
    quit_approved: bool,
    filter_preview: Option<FilterPreviewState>,
    text_edit: Option<TextEditSession>,
    text_edit_created_commit: Option<CommitId>,
    max_gpu_canvas_dim: u32,
    autosave_session_path: PathBuf,
    custom_autosave_dir: Option<PathBuf>,
    restored_recovery_path: Option<PathBuf>,
    autosave_available_path: Option<PathBuf>,
    last_autosave_commit_id: Option<CommitId>,
    prefs_loaded: bool,
    theme_pinned: bool,
    window_geometry: Option<WindowGeometryPrefs>,
    left_dock_width: Option<f32>,
    right_dock_width: Option<f32>,
    auto_check_updates: bool,
    skipped_update_version: Option<String>,
    update_state: UpdateState,
    update_banner_dismissed: bool,
    update_job_rx: Option<std::sync::mpsc::Receiver<UpdateJobEvent>>,
    pending_update_installer_on_quit: Option<PathBuf>,
    recent_files: Vec<String>,
    recent_artworks: Vec<RecentArtworkEntry>,
    onboarding_completed: bool,
    onboarding_step: u8,
    show_welcome_on_startup: bool,
    recent_thumbnails: HashMap<String, (u32, u32, Vec<u8>)>,
    recent_thumbs_revision: u64,
    clipboard: Option<ClipboardBuffer>,
    sync_os_clipboard: bool,
    clipboard_os_seq: Option<u32>,
    tabs: Vec<DocumentTabSnapshot>,
    active_tab_index: usize,
    next_tab_id: u64,
    gpu_engine: Option<Arc<GpuEngine>>,
    gpu_live_stroke_enabled: bool,
    gpu_live_stroke_active: bool,
    gpu_live_stroke_clear_pending: bool,
    gpu_live_stroke_dabs: Vec<BrushDab>,
    gpu_live_pending_dabs: Vec<GpuLiveDab>,
    gpu_wet_mix_session: Option<GpuWetMixSession>,
    gpu_wet_mix_pending_dabs: Vec<BrushDab>,
    gpu_wet_mix_touched: HashSet<TileCoord>,
    gpu_wet_mix_layer: Option<NodeId>,
    gpu_wet_mix_seed_snapshot: Option<DocumentSnapshot>,
    gpu_wet_mix_baseline: HashMap<TileCoord, Option<TileId>>,
    gpu_wet_mix_sample_all: bool,
    gpu_wet_mix_config: SmudgeConfig,
    gpu_filter_preview_spec: Option<(NodeId, Option<CommitId>, GpuFilterSpec)>,
    gpu_filter_preview_session: Option<CachedGpuFilterPreviewSession>,
    gpu_filter_preview_dirty: bool,
    gpu_liquify_session: Option<GpuLiquifySession>,
    gpu_liquify_layer: Option<NodeId>,
    gpu_liquify_seed_snapshot: Option<DocumentSnapshot>,
    gpu_liquify_pending_dabs: Vec<GpuLiquifyDab>,
    gpu_liquify_reblit_coords: Vec<TileCoord>,
    gpu_transform_preview_session: Option<GpuTransformPreviewSession>,
    gpu_transform_preview_dirty: bool,
    gpu_transform_clear_overlay_pending: Option<GpuTransformPreviewSession>,
    liquify_mode: LiquifyMode,
    liquify_strength: f32,
    ref_image: ReferenceImageState,
    animation: AnimationState,
    pending_crash_report: Option<PendingCrashReport>,
    pub last_sai2_import_report: Option<Sai2ImportReport>,
}

impl Default for StudioController {
    fn default() -> Self {
        Self::new()
    }
}

type SimpleRasterLayerRef<'a> = (&'a BTreeMap<TileCoord, TileId>, BlendMode, f32);

struct FilterPreviewSampledBuffers {
    src_u16: Vec<u16>,
    below_rgba8: Vec<u8>,
    above_rgba8: Option<Vec<u8>>,
    sel_alpha: Option<Vec<u8>>,
    blend_mode_id: u32,
    layer_opacity: f32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum DocGeometryTransform {
    Identity,
    FlipH,
    FlipV,
    Rotate90Cw,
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
            target_max_dim: 512,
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

        let detected_blender = blender_runtime::detect_blender_fast(None);
        let extension_installed = blender_runtime::is_bridge_extension_installed();
        let initial_device_id = generate_device_id();
        let suggested_cloud_drive = detect_cloud_drive_suggestion();

        let mut ctrl = Self {
            canvas_w: CANVAS_W,
            canvas_h: CANVAS_H,
            current_project_path: None,
            last_loaded_file_fingerprint: None,
            last_loaded_file_meta: None,
            external_conflict_path: None,
            document_generation: 1,
            next_document_generation: 2,
            last_save_succeeded: false,
            router: McpToolRouter::new(store),
            timelapse,
            timelapse_enabled: true,
            hover_trajectory_enabled: true,
            trajectory: TrajectoryRecorder::new(),
            active_stroke_points: Vec::with_capacity(256),
            pending_hover_points: Vec::with_capacity(128),
            hover_origin: std::time::Instant::now(),
            last_hover_doc_pos: None,
            last_hover_time_ms: 0.0,
            device_id: initial_device_id.clone(),
            lww_clock: LwwClock::new(initial_device_id),
            sync_library_dir: None,
            library_migrated: false,
            library_state: ArtistLibraryState::default(),
            last_library_dir_fingerprint: None,
            pending_sync_domains: [false; 4],
            sync_library_status: String::new(),
            suggested_cloud_drive,
            pending_coordinated_saves: HashMap::new(),
            next_coordinated_save_id: 1,
            replay_mode: false,
            replay_progress: 1.0,
            replay_playing: false,
            replay_source: ReplaySource::TimelapseFrames,
            replay_show_cursor: true,
            video_backend: detect_video_backend().0,
            bg_job_label: None,
            bg_job_rx: None,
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
            brush_min_size: 0.05,
            brush_min_density: 0.65,
            brush_blending: 0.0,
            brush_color_amount: 1.0,
            brush_keep_opacity: false,
            brush_pigment_mix: 0.0,
            brush_pigment_luminance_preserve: DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
            brush_package_path: PathBuf::from(DEFAULT_BRUSH_PACKAGE_PATH),
            brush_tilt_size: 0.0,
            brush_tilt_roundness: 0.0,
            brush_tilt_angle_follow: 0.0,
            brush_tilt_scatter: 0.0,
            brush_tilt_texture_density: 0.0,
            brush_tilt_overridden: false,
            active_tip_id: "round-hard".to_owned(),
            custom_presets: Vec::new(),
            custom_tips: HashMap::new(),
            active_custom_preset_id: None,
            tool_profiles: ActiveTool::ALL
                .iter()
                .map(|&t| (t, ToolBrushProfile::default_for(t)))
                .collect(),
            tool_icons: HashMap::new(),
            custom_brush_icons: HashMap::new(),
            brush_icons_revision: 0,
            stabilizer_strength: 3.0 / 15.0,
            stabilizer_level: 3,
            watercolor_dilution: 0.35,
            watercolor_persistence: 0.78,
            watercolor_wet_edge: 0.18,
            smudge_sample_all_layers: false,
            pressure_gamma: 1.0,
            pressure_affects_size: true,
            pressure_affects_opacity: true,
            global_pressure_curve: GlobalPressureCurve::default(),
            pressure_curve_lut: GlobalPressureCurve::default().build_lut(),
            pen_button_1: PenButtonAction::Eyedropper,
            pen_button_2: PenButtonAction::PanCanvas,
            stylus_backend: StylusBackendPref::Auto,
            stylus_runtime_info: StylusRuntimeInfo::for_current_platform(StylusBackendPref::Auto),
            fill_tolerance: 0.12,
            fill_close_gap_px: 3,
            fill_expand_px: 1,
            fill_sample_mode: SampleSourceMode::LineArt,
            wand_tolerance: 0.14,
            wand_close_gap_px: 0,
            wand_contiguous: true,
            wand_sample_mode: SampleSourceMode::LineArt,
            gradient_radial: false,
            gradient_to_transparent: false,
            active_gradient_drag: None,
            text_tool_content: "Saier".to_owned(),
            text_tool_size: 42.0,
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
            user_swatches: vec![
                [0.10, 0.12, 0.18, 1.0],
                [0.95, 0.25, 0.30, 1.0],
                [0.18, 0.55, 0.92, 1.0],
                [0.20, 0.78, 0.52, 1.0],
            ],
            collapsed_groups: HashSet::new(),
            selected_layers: HashSet::from([NodeId(1)]),
            editing_mask_layer: None,
            pan: [240.0, 70.0],
            zoom: 0.72,
            rotation_rad: 0.0,
            flip_h: false,
            show_grid: false,
            dark_theme: true,
            immersive_mode: false,
            show_left_dock: true,
            show_right_dock: true,
            workspace_layout: WorkspaceLayout::default(),
            active_popover: ActivePopover::None,
            cursor_screen_pos: None,
            eyedropper_loupe: None,
            eyedropper_compare_color: None,
            brush_resize_preview: None,
            shift_held: false,
            alt_held: false,
            nav_state: CanvasNavState::default(),
            pen_pressure: 1.0,
            pen_tilt_x: 0.0,
            pen_tilt_y: 0.0,
            drawing_active: false,
            live_session: None,
            smudge_tiles: HashMap::new(),
            smudge_sample_tiles: HashMap::new(),
            smudge_touched: HashSet::new(),
            smudge_state: SmudgeState::new(),
            smudge_dirty: false,
            stabilizer: Stabilizer::from_sai2_level(3),
            predictor: StrokePredictor::new(),
            dab_gen: DabGenerator::new(),
            stroke_points_count: 0,
            last_doc_pos: None,
            last_stroke_end_doc: None,
            stroke_start_doc: None,
            ruler: RulerState::default(),
            symmetry: SymmetryState::default(),
            committed_rgba_cache: Vec::new(),
            active_layer_cache: ActiveLayerCompositeCache::new(),
            live_dirty_tiles: HashMap::new(),
            tiled_dirty_coords: HashSet::new(),
            tiled_all_dirty: true,
            tiled_streaming_pending: false,
            active_fill_spread: None,
            pending_fill_spread_rect: None,
            overlay_rgba: vec![0u8; (CANVAS_W * CANVAS_H * 4) as usize],
            overlay_prev_bounds: None,
            overlay_dirty_rect: None,
            overlay_dirty: false,
            committed_dirty: true,
            thumbnails_dirty: false,
            proposal_dirty: false,
            layer_thumbnails: HashMap::new(),
            layer_thumb_keys: HashMap::new(),
            tile_thumb_contrib_cache: HashMap::new(),
            thumbnails_revision: 0,
            navigator_rgba: vec![250u8; (NAV_SIZE * NAV_SIZE * 4) as usize],
            navigator_dirty_rects: Vec::new(),
            navigator_needs_full_rebuild: true,
            navigator_revision: 0,
            split_preview_w: 0,
            split_preview_h: 0,
            split_preview_grayscale: false,
            split_preview_rgba: Vec::new(),
            split_preview_revision: 0,
            active_proposal_id: None,
            proposal_opacity: 0.7,
            proposal_split_mode: false,
            proposal_split_x: 0.5,
            selection: SelectionMask::new_empty(CANVAS_W, CANVAS_H),
            selection_op: SelectionOp::Replace,
            selection_contours_doc: Vec::new(),
            selection_revision: 0,
            active_selection_drag: None,
            free_transform: None,
            active_vector_freehand: None,
            active_vector_curve: Vec::new(),
            active_vector_edit_drag: None,
            selected_vector_anchor: None,
            selected_vector_strokes: HashSet::new(),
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
            bridge_depth_split_t: 0.50,
            bridge_sync_seq: 0,
            bridge_last_shaded: None,
            bridge_last_depth: None,
            perspective_enabled: true,
            perspective_opacity: 0.55,
            perspective_source_label: String::new(),
            perspective_guide: None,
            focused_ruler_layer: None,
            focus_transitions: HashMap::new(),
            active_ruler_drag: None,
            ruler_preview: None,
            hovered_ruler_handle: None,
            blender_install: detected_blender,
            blender_extension_installed: extension_installed,
            blender_custom_path: None,
            blender_install_in_progress: false,
            last_saved_commit_id: None,
            quit_confirm_open: false,
            pending_close_tab_id: None,
            quit_approved: false,
            filter_preview: None,
            text_edit: None,
            text_edit_created_commit: None,
            max_gpu_canvas_dim: MAX_TILED_CANVAS_DIM,
            autosave_session_path: next_autosave_session_path(),
            custom_autosave_dir: None,
            restored_recovery_path: None,
            autosave_available_path: None,
            last_autosave_commit_id: None,
            prefs_loaded: false,
            theme_pinned: false,
            window_geometry: None,
            left_dock_width: None,
            right_dock_width: None,
            auto_check_updates: true,
            skipped_update_version: None,
            update_state: UpdateState::Idle,
            update_banner_dismissed: false,
            update_job_rx: None,
            pending_update_installer_on_quit: None,
            recent_files: Vec::new(),
            recent_artworks: Vec::new(),
            onboarding_completed: false,
            onboarding_step: 0,
            show_welcome_on_startup: true,
            recent_thumbnails: HashMap::new(),
            recent_thumbs_revision: 0,
            clipboard: None,
            sync_os_clipboard: false,
            clipboard_os_seq: None,
            tabs: vec![DocumentTabSnapshot::placeholder(
                1,
                1,
                locale.pick("未命名 1", "Untitled 1").to_owned(),
                true,
            )],
            active_tab_index: 0,
            next_tab_id: 2,
            gpu_engine: None,
            gpu_live_stroke_enabled: false,
            gpu_live_stroke_active: false,
            gpu_live_stroke_clear_pending: false,
            gpu_live_stroke_dabs: Vec::new(),
            gpu_live_pending_dabs: Vec::new(),
            gpu_wet_mix_session: None,
            gpu_wet_mix_pending_dabs: Vec::new(),
            gpu_wet_mix_touched: HashSet::new(),
            gpu_wet_mix_layer: None,
            gpu_wet_mix_seed_snapshot: None,
            gpu_wet_mix_baseline: HashMap::new(),
            gpu_wet_mix_sample_all: false,
            gpu_wet_mix_config: SmudgeConfig::default(),
            gpu_filter_preview_spec: None,
            gpu_filter_preview_session: None,
            gpu_filter_preview_dirty: false,
            gpu_liquify_session: None,
            gpu_liquify_layer: None,
            gpu_liquify_seed_snapshot: None,
            gpu_liquify_pending_dabs: Vec::new(),
            gpu_liquify_reblit_coords: Vec::new(),
            gpu_transform_preview_session: None,
            gpu_transform_preview_dirty: false,
            gpu_transform_clear_overlay_pending: None,
            liquify_mode: LiquifyMode::Push,
            liquify_strength: 0.55,
            ref_image: ReferenceImageState {
                zoom: 1.0,
                ..ReferenceImageState::default()
            },
            animation: AnimationState::default(),
            pending_crash_report: None,
            last_sai2_import_report: None,
        };
        register_builtin_plugins(&mut ctrl.plugins, &mut ctrl.themes);
        ctrl.dark_theme = ctrl.themes.active().is_dark;
        ctrl.center_canvas(1440.0, 900.0);
        let _ = ctrl.sync_committed_cache_full();
        ctrl.committed_dirty = true;
        ctrl.refresh_layer_thumbnails();
        ctrl.refresh_navigator_thumbnail();
        ctrl.refresh_bridge_export_cache();
        ctrl.last_saved_commit_id = ctrl.router.store().head_commit_id("main").ok();
        ctrl.last_autosave_commit_id = ctrl.last_saved_commit_id;
        ctrl
    }

    /// Current document canvas dimensions in pixels `(width, height)`.
    #[must_use]
    pub const fn canvas_size(&self) -> (u32, u32) {
        (self.canvas_w, self.canvas_h)
    }

    fn sync_canvas_dimensions_from_store(&mut self) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let (nw, nh) = (snap.canvas_size.0.max(1), snap.canvas_size.1.max(1));
        if nw != self.canvas_w || nh != self.canvas_h {
            self.clear_fill_spread();
            self.canvas_w = nw;
            self.canvas_h = nh;
            let (ow, oh) = self.overlay_dimensions();
            self.overlay_rgba = vec![0u8; (ow as usize) * (oh as usize) * 4];
            self.overlay_prev_bounds = None;
            self.overlay_dirty_rect = None;
            self.committed_rgba_cache.clear();
            self.navigator_dirty_rects.clear();
            self.navigator_needs_full_rebuild = true;
            self.layer_thumb_keys.clear();
            self.tile_thumb_contrib_cache.clear();
            self.selection = SelectionMask::new_empty(nw, nh);
            self.rebuild_selection_contours();
            self.free_transform = None;
            self.active_layer_cache.invalidate();
            self.live_dirty_tiles.clear();
            self.tiled_dirty_coords.clear();
            self.tiled_all_dirty = true;
            self.tiled_streaming_pending = false;
            self.reset_gpu_live_stroke();
            self.overlay_dirty = true;
            self.committed_dirty = true;
        }
    }

    /// Sets the maximum canvas side length allowed before user resize/new operations clamp.
    pub fn set_max_gpu_canvas_dim(&mut self, max_dim: u32) {
        self.max_gpu_canvas_dim = max_dim.clamp(1024, MAX_TILED_CANVAS_DIM);
    }

    /// Returns `true` when this document exceeds monolithic single-texture thresholds and
    /// presents via bounded physical GPU [`saier_gpu::PhysicalTileAtlas`] streaming.
    #[must_use]
    pub const fn is_tiled_canvas(&self) -> bool {
        self.canvas_w > TILED_CANVAS_THRESHOLD || self.canvas_h > TILED_CANVAS_THRESHOLD
    }

    /// Returns the CPU staging dimensions for overlay textures (bounded on giant canvases).
    #[must_use]
    pub fn overlay_dimensions(&self) -> (u32, u32) {
        if self.is_tiled_canvas() {
            compute_overview_dimensions(self.canvas_w, self.canvas_h, OVERVIEW_MAX_DIM)
        } else {
            (self.canvas_w.max(1), self.canvas_h.max(1))
        }
    }

    /// Returns live residency, LZ4 compression, and disk spill statistics for the tile pool.
    #[must_use]
    pub fn tile_pool_stats(&self) -> TilePoolStats {
        self.router.store().tile_pool_stats()
    }

    /// Configures memory & disk spill limits for historical tile eviction.
    pub fn set_tile_pool_budget(&mut self, budget: TilePoolBudget) {
        let _ = self.router.store_mut().set_tile_pool_budget(budget);
    }

    /// Returns whether the most recent save command persisted successfully.
    #[must_use]
    pub const fn last_save_succeeded(&self) -> bool {
        self.last_save_succeeded
    }

    fn bump_document_generation(&mut self) -> u64 {
        let gen_id = self.next_document_generation;
        self.next_document_generation = self.next_document_generation.saturating_add(1);
        self.document_generation = gen_id;
        gen_id
    }

    fn reset_document_bridge_state(&mut self) {
        self.bridge_slot_layers.clear();
        self.bridge_depth_split_t = 0.50;
        self.bridge_last_shaded = None;
        self.bridge_last_depth = None;
        self.perspective_enabled = true;
        self.perspective_source_label.clear();
        self.perspective_guide = None;
        self.focused_ruler_layer = None;
        self.focus_transitions.clear();
        self.active_ruler_drag = None;
        self.ruler_preview = None;
        self.hovered_ruler_handle = None;
        self.text_edit = None;
        self.text_edit_created_commit = None;
        self.gpu_filter_preview_spec = None;
        self.gpu_filter_preview_session = None;
        self.gpu_filter_preview_dirty = false;
        self.gpu_liquify_session = None;
        self.gpu_liquify_layer = None;
        self.gpu_liquify_seed_snapshot = None;
        self.gpu_liquify_pending_dabs.clear();
        self.gpu_liquify_reblit_coords.clear();
        if let Some(old) = self.gpu_transform_preview_session.take() {
            if self.free_transform.is_some() {
                drop(old);
                self.overlay_prev_bounds = None;
                self.overlay_dirty_rect = None;
                self.sync_free_transform_overlay();
                self.committed_dirty = true;
            } else {
                self.gpu_transform_clear_overlay_pending = Some(old);
            }
        }
        self.gpu_transform_preview_dirty = false;
    }

    /// Maximum canvas side length supported cleanly without exceeding GPU texture limits.
    #[must_use]
    pub const fn max_gpu_canvas_dim(&self) -> u32 {
        self.max_gpu_canvas_dim
    }

    fn validate_canvas_dimensions_for_gpu(&mut self, w: u32, h: u32) -> bool {
        let max_dim = self.max_gpu_canvas_dim.max(1024);
        if w == 0 || h == 0 || w > max_dim || h > max_dim {
            self.status_message = if self.locale == Locale::ZhCn {
                format!("画布尺寸 {w}×{h} 超出当前 GPU 纹理上限 ({max_dim}×{max_dim})")
            } else {
                format!("Canvas size {w}×{h} exceeds GPU 2D texture limit ({max_dim}×{max_dim})")
            };
            false
        } else {
            true
        }
    }

    fn workspace_canvas_insets(&self) -> (f32, f32) {
        if self.immersive_mode {
            return (0.0, 0.0);
        }
        let mut left_inset = if self.workspace_layout.tool_strip_side == DockSide::Left {
            46.0
        } else {
            0.0
        };
        let mut right_inset = if self.workspace_layout.tool_strip_side == DockSide::Right {
            46.0
        } else {
            0.0
        };
        if self.show_left_dock {
            left_inset += self.left_dock_width.unwrap_or(252.0).clamp(224.0, 340.0);
        }
        if self.show_right_dock {
            right_inset += self.right_dock_width.unwrap_or(276.0).clamp(248.0, 360.0);
        }
        if self.workspace_layout.split_view != SplitViewMode::Off {
            if self.workspace_layout.tool_strip_side == DockSide::Right {
                left_inset += 280.0;
            } else {
                right_inset += 280.0;
            }
        }
        (left_inset, right_inset)
    }

    /// Fits and centers the document cleanly inside the visible central workspace between PC docks.
    pub fn center_canvas(&mut self, viewport_w: f32, viewport_h: f32) {
        let (left_inset, right_inset) = self.workspace_canvas_insets();
        let top_inset = if self.immersive_mode { 0.0 } else { 88.0 };
        let bottom_inset = if self.immersive_mode { 0.0 } else { 26.0 };

        let avail_w = (viewport_w - left_inset - right_inset - 40.0).max(200.0);
        let avail_h = (viewport_h - top_inset - bottom_inset - 40.0).max(200.0);
        let fit = (avail_w / (self.canvas_w as f32))
            .min(avail_h / (self.canvas_h as f32))
            .clamp(0.01, 1.5);
        let center_x = left_inset + (viewport_w - left_inset - right_inset) * 0.5;
        let center_y = top_inset + (viewport_h - top_inset - bottom_inset) * 0.5;

        self.zoom = fit;
        self.pan[0] = center_x - (self.canvas_w as f32) * fit * 0.5;
        self.pan[1] = center_y - (self.canvas_h as f32) * fit * 0.5;
    }

    pub fn set_cursor_pos(&mut self, pos: Option<[f32; 2]>) {
        self.cursor_screen_pos = pos;
        self.hovered_ruler_handle = if let Some(drag) = &self.active_ruler_drag {
            Some((drag.node_id, drag.handle))
        } else {
            pos.and_then(|[sx, sy]| self.hit_test_ruler_handle_screen(sx, sy))
        };
        match pos {
            Some([sx, sy])
                if !self.drawing_active
                    && !self.replay_mode
                    && self.timelapse_enabled
                    && self.hover_trajectory_enabled =>
            {
                let [dx, dy] = self.screen_to_doc(sx, sy);
                if self.is_doc_point_in_bounds([dx, dy]) {
                    let now_ms = self.hover_origin.elapsed().as_secs_f64() * 1000.0;
                    let should_push = match self.last_hover_doc_pos {
                        None => true,
                        Some([px, py]) => {
                            let dist = (dx - px).hypot(dy - py);
                            let dt = now_ms - self.last_hover_time_ms;
                            dist >= 6.0 && (dt >= 25.0 || dist >= 24.0)
                        }
                    };
                    if should_push {
                        if self.pending_hover_points.len() >= 512 {
                            self.pending_hover_points.drain(..256);
                        }
                        self.pending_hover_points.push(StrokePoint {
                            x: dx,
                            y: dy,
                            pressure: 0.0,
                            tilt_x: 0.0,
                            tilt_y: 0.0,
                            time_ms: now_ms,
                        });
                        self.last_hover_doc_pos = Some([dx, dy]);
                        self.last_hover_time_ms = now_ms;
                    }
                }
            }
            None => {
                self.last_hover_doc_pos = None;
            }
            _ => {}
        }
    }

    pub fn set_brush_resize_preview(&mut self, preview: Option<([f32; 2], f32)>) {
        self.brush_resize_preview = preview;
    }

    pub fn set_shift_held(&mut self, held: bool) {
        self.shift_held = held;
    }

    #[must_use]
    pub const fn shift_held(&self) -> bool {
        self.shift_held
    }

    pub fn set_alt_held(&mut self, held: bool) {
        self.alt_held = held;
    }

    pub fn set_canvas_nav_state(&mut self, nav: CanvasNavState) {
        self.nav_state = nav;
        self.alt_held = nav.alt_held;
    }

    #[must_use]
    pub fn active_layer_editable(&self) -> bool {
        self.active_layer_is_visible()
    }

    /// Returns `true` when the user is currently dragging an interactive ruler handle on canvas.
    #[must_use]
    pub fn ruler_drag_active(&self) -> bool {
        self.active_ruler_drag.is_some()
    }

    /// Returns the hovered (or actively dragged) ruler handle `(node_id, handle_kind)`.
    #[must_use]
    pub fn hovered_ruler_handle(&self) -> Option<(NodeId, RulerHandleKind)> {
        if let Some(drag) = &self.active_ruler_drag {
            Some((drag.node_id, drag.handle))
        } else {
            self.hovered_ruler_handle
        }
    }

    /// Returns the effective focused ruler layer id, if any visible ruler layer exists.
    #[must_use]
    pub fn focused_ruler_layer(&self) -> Option<NodeId> {
        let snap = self.router.store().snapshot("main").ok()?;
        self.effective_focused_ruler_id(&snap)
    }

    /// Hit-tests interactive canvas ruler handles at logical screen coordinates `(sx, sy)`.
    #[must_use]
    pub fn hit_test_ruler_handle_screen(
        &self,
        sx: f32,
        sy: f32,
    ) -> Option<(NodeId, RulerHandleKind)> {
        self.hit_test_ruler_handle_detailed(sx, sy)
            .map(|(id, kind, _, _)| (id, kind))
    }

    /// Returns the hovered (or currently dragged) Free Transform handle zone at screen `(sx, sy)`.
    #[must_use]
    pub fn hover_transform_zone(&self, sx: f32, sy: f32) -> Option<TransformHoverZone> {
        let ft = self.free_transform.as_ref()?;
        let kind = match &ft.drag {
            Some(drag) => drag.kind,
            None => Self::hit_test_transform_handle(self, ft, sx, sy),
        };
        let zone = match kind {
            TransformDragKind::Move => TransformHoverZone::Move,
            TransformDragKind::Rotate => TransformHoverZone::Rotate,
            TransformDragKind::MeshPoint(index) => TransformHoverZone::MeshPoint {
                index,
                dragging: ft.drag.is_some(),
            },
            TransformDragKind::Corner(index) => {
                let center_doc = ft.current_center();
                let center_scr = self.doc_to_screen(center_doc[0], center_doc[1]);
                let corners = ft.corners_doc();
                let corner_scr = corners
                    .get(index)
                    .map(|c| self.doc_to_screen(c[0], c[1]))
                    .unwrap_or(center_scr);
                let effective_angle_rad =
                    (corner_scr[1] - center_scr[1]).atan2(corner_scr[0] - center_scr[0]);
                TransformHoverZone::Corner {
                    index,
                    effective_angle_rad,
                }
            }
        };
        Some(zone)
    }

    #[must_use]
    pub fn has_live_dirty(&self) -> bool {
        !self.live_dirty_tiles.is_empty() || self.pending_fill_spread_rect.is_some()
    }

    #[must_use]
    pub const fn has_active_fill_spread(&self) -> bool {
        self.active_fill_spread.is_some()
    }

    fn clear_fill_spread(&mut self) {
        self.active_fill_spread = None;
        self.pending_fill_spread_rect = None;
    }

    /// Advances an active Procreate-style flood-fill spread wave, patching the CPU cache
    /// and staging the tight bounding rect for GPU sub-rect upload.
    pub fn tick_fill_spread(&mut self, dt_secs: f32) -> bool {
        let Some(ref mut anim) = self.active_fill_spread else {
            return false;
        };
        let bounds = anim.spread.bounds;
        let expected_len = (bounds.width as usize)
            .saturating_mul(bounds.height as usize)
            .saturating_mul(4);
        if bounds.width == 0
            || bounds.height == 0
            || bounds.x.saturating_add(bounds.width) > self.canvas_w
            || bounds.y.saturating_add(bounds.height) > self.canvas_h
            || anim.before_rgba.len() != expected_len
            || anim.after_rgba.len() != expected_len
            || anim.spread.distances.len()
                != (bounds.width as usize).saturating_mul(bounds.height as usize)
        {
            self.clear_fill_spread();
            return false;
        }
        anim.elapsed_secs += dt_secs.max(0.0);
        let t = (anim.elapsed_secs / anim.duration_secs.max(0.01)).clamp(0.0, 1.0);
        let bounds = anim.spread.bounds;
        let len = expected_len;
        let mut blended = Vec::with_capacity(len);

        if t >= 1.0 {
            blended.extend_from_slice(&anim.after_rgba);
        } else {
            let feather = (f32::from(anim.spread.max_dist) * 0.14).clamp(4.0, 26.0);
            for (idx, &dist) in anim.spread.distances.iter().enumerate() {
                let p = idx * 4;
                let k = eval_fill_spread_alpha(dist, anim.spread.max_dist, t, feather);
                if k <= 0.0 {
                    blended.extend_from_slice(&anim.before_rgba[p..p + 4]);
                } else if k >= 0.999 {
                    blended.extend_from_slice(&anim.after_rgba[p..p + 4]);
                } else {
                    let crest = if k > 0.08 && k < 0.88 {
                        (1.0 - (2.0 * k - 1.0).abs()) * 16.0
                    } else {
                        0.0
                    };
                    let inv = 1.0 - k;
                    for c in 0..3 {
                        let b = f32::from(anim.before_rgba[p + c]);
                        let a = (f32::from(anim.after_rgba[p + c]) + crest).min(255.0);
                        blended.push((b * inv + a * k).round().clamp(0.0, 255.0) as u8);
                    }
                    let ba = f32::from(anim.before_rgba[p + 3]);
                    let aa = f32::from(anim.after_rgba[p + 3]);
                    blended.push((ba * inv + aa * k).round().clamp(0.0, 255.0) as u8);
                }
            }
        }

        if t >= 1.0 {
            self.active_fill_spread = None;
            self.thumbnails_dirty = true;
        }

        self.ensure_committed_cache_size();
        self.patch_committed_cache_rect(bounds, &blended);
        self.navigator_dirty_rects.push(bounds);
        self.pending_fill_spread_rect = Some((bounds, blended));
        true
    }

    #[must_use]
    pub fn committed_rgba_cache(&self) -> &[u8] {
        &self.committed_rgba_cache
    }

    #[must_use]
    pub const fn brush_icons_revision(&self) -> u64 {
        self.brush_icons_revision
    }

    #[must_use]
    pub fn custom_brush_icons(&self) -> &HashMap<String, CustomBrushIconAsset> {
        &self.custom_brush_icons
    }

    #[must_use]
    pub fn active_brush_icon_id(&self) -> String {
        if let Some(id) = &self.active_custom_preset_id {
            if let Some(preset) = self.custom_presets.iter().find(|p| p.id == *id) {
                if let Some(icon) = &preset.icon {
                    return icon.clone();
                }
            }
        }
        self.tool_icons
            .get(&self.tool)
            .cloned()
            .unwrap_or_else(|| self.tool.default_icon_id().to_owned())
    }

    fn save_active_tool_profile(&mut self) {
        self.tool_profiles.insert(
            self.tool,
            ToolBrushProfile {
                radius: self.brush_radius,
                opacity: self.brush_opacity,
                hardness: self.brush_hardness,
                texture: self.brush_texture,
                texture_strength: self.brush_texture_strength,
                roundness: self.brush_roundness,
                rotation: self.brush_rotation,
                angle_follow: self.brush_angle_follow,
                scatter: self.brush_scatter,
                size_jitter: self.brush_size_jitter,
                angle_jitter: self.brush_angle_jitter,
                stabilizer_level: self.stabilizer_level,
                tip_id: self.active_tip_id.clone(),
                watercolor_dilution: self.watercolor_dilution,
                watercolor_persistence: self.watercolor_persistence,
                min_size: self.brush_min_size,
                min_density: self.brush_min_density,
                blending: self.brush_blending,
                color_amount: self.brush_color_amount,
                keep_opacity: self.brush_keep_opacity,
                pigment_mix: self.brush_pigment_mix,
                pigment_luminance_preserve: self.brush_pigment_luminance_preserve,
                tilt_size: self.brush_tilt_size,
                tilt_roundness: self.brush_tilt_roundness,
                tilt_angle_follow: self.brush_tilt_angle_follow,
                tilt_scatter: self.brush_tilt_scatter,
                tilt_texture_density: self.brush_tilt_texture_density,
                tilt_overridden: self.brush_tilt_overridden,
            },
        );
    }

    fn load_tool_profile(&mut self, tool: ActiveTool) {
        if let Some(prof) = self.tool_profiles.get(&tool).cloned() {
            self.brush_radius = prof.radius;
            self.brush_opacity = prof.opacity;
            self.brush_hardness = prof.hardness;
            self.brush_texture = prof.texture;
            self.brush_texture_strength = prof.texture_strength;
            self.brush_roundness = prof.roundness;
            self.brush_rotation = prof.rotation;
            self.brush_angle_follow = prof.angle_follow;
            self.brush_scatter = prof.scatter;
            self.brush_size_jitter = prof.size_jitter;
            self.brush_angle_jitter = prof.angle_jitter;
            self.stabilizer_level = prof.stabilizer_level;
            self.stabilizer_strength = f32::from(prof.stabilizer_level.min(15)) / 15.0;
            self.active_tip_id = prof.tip_id;
            self.watercolor_dilution = prof.watercolor_dilution;
            self.watercolor_persistence = prof.watercolor_persistence;
            self.brush_min_size = prof.min_size;
            self.brush_min_density = prof.min_density;
            self.brush_blending = prof.blending;
            self.brush_color_amount = prof.color_amount;
            self.brush_keep_opacity = prof.keep_opacity;
            self.brush_pigment_mix = prof.pigment_mix;
            self.brush_pigment_luminance_preserve = prof.pigment_luminance_preserve;
            self.brush_tilt_size = prof.tilt_size;
            self.brush_tilt_roundness = prof.tilt_roundness;
            self.brush_tilt_angle_follow = prof.tilt_angle_follow;
            self.brush_tilt_scatter = prof.tilt_scatter;
            self.brush_tilt_texture_density = prof.tilt_texture_density;
            self.brush_tilt_overridden = prof.tilt_overridden;
        }
    }

    fn active_layer_is_visible(&self) -> bool {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return true;
        };
        snap.node(self.active_layer)
            .is_some_and(|n| n.visible && !n.locked)
    }

    fn accumulate_live_dirty(&mut self, rect: RectU32) {
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let x0 = rect.x.min(self.canvas_w);
        let y0 = rect.y.min(self.canvas_h);
        let x1 = rect.x.saturating_add(rect.width).min(self.canvas_w);
        let y1 = rect.y.saturating_add(rect.height).min(self.canvas_h);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let min_tx = (x0 / TILE_SIZE) as i32;
        let max_tx = ((x1 - 1) / TILE_SIZE) as i32;
        let min_ty = (y0 / TILE_SIZE) as i32;
        let max_ty = ((y1 - 1) / TILE_SIZE) as i32;

        for ty in min_ty..=max_ty {
            let tile_y0 = (ty as u32) * TILE_SIZE;
            let tile_y1 = tile_y0 + TILE_SIZE;
            let cy0 = y0.max(tile_y0);
            let cy1 = y1.min(tile_y1);
            for tx in min_tx..=max_tx {
                let tile_x0 = (tx as u32) * TILE_SIZE;
                let tile_x1 = tile_x0 + TILE_SIZE;
                let cx0 = x0.max(tile_x0);
                let cx1 = x1.min(tile_x1);
                if cx1 <= cx0 || cy1 <= cy0 {
                    continue;
                }
                let clipped = RectU32::new(cx0, cy0, cx1 - cx0, cy1 - cy0);
                let coord = TileCoord { x: tx, y: ty };
                self.live_dirty_tiles
                    .entry(coord)
                    .and_modify(|prev| {
                        let ux0 = prev.x.min(clipped.x);
                        let uy0 = prev.y.min(clipped.y);
                        let ux1 = (prev.x + prev.width).max(clipped.x + clipped.width);
                        let uy1 = (prev.y + prev.height).max(clipped.y + clipped.height);
                        *prev = RectU32::new(ux0, uy0, ux1 - ux0, uy1 - uy0);
                    })
                    .or_insert(clipped);
            }
        }
    }

    fn accumulate_dab_dirty(&mut self, x: f32, y: f32, radius: f32) {
        let pad = radius.ceil() as i32 + 2;
        let x0 = (x.floor() as i32 - pad).clamp(0, self.canvas_w as i32);
        let y0 = (y.floor() as i32 - pad).clamp(0, self.canvas_h as i32);
        let x1 = (x.ceil() as i32 + pad + 1).clamp(0, self.canvas_w as i32);
        let y1 = (y.ceil() as i32 + pad + 1).clamp(0, self.canvas_h as i32);
        if x1 > x0 && y1 > y0 {
            self.accumulate_live_dirty(RectU32::new(
                x0 as u32,
                y0 as u32,
                (x1 - x0) as u32,
                (y1 - y0) as u32,
            ));
        }
    }

    fn accumulate_dab_dirty_for_dab(&mut self, dab: &BrushDab) {
        let eff_r = if dab.rotation.abs() > 1e-4 {
            dab.radius * 1.45
        } else {
            dab.radius
        };
        self.accumulate_dab_dirty(dab.x, dab.y, eff_r);
    }

    /// Re-composites the full document into the CPU RGBA cache and clears dirty flags.
    ///
    /// On tiled canvases (`> 4096px`), full-canvas dense CPU buffers are intentionally skipped.
    pub fn sync_committed_cache_full(&mut self) -> Option<&[u8]> {
        self.active_fill_spread = None;
        self.pending_fill_spread_rect = None;
        if self.is_tiled_canvas() {
            self.committed_rgba_cache.clear();
            self.live_dirty_tiles.clear();
            self.tiled_dirty_coords.clear();
            self.tiled_all_dirty = true;
            self.tiled_streaming_pending = false;
            self.committed_dirty = false;
            self.navigator_dirty_rects.clear();
            self.navigator_needs_full_rebuild = true;
            self.active_layer_cache.invalidate();
            return None;
        }
        let rgba = self.composite_committed_rgba()?;
        self.committed_rgba_cache = rgba;
        self.live_dirty_tiles.clear();
        self.committed_dirty = false;
        self.navigator_dirty_rects.clear();
        self.navigator_needs_full_rebuild = true;
        self.active_layer_cache.invalidate();
        Some(&self.committed_rgba_cache)
    }

    fn ensure_committed_cache_size(&mut self) {
        if self.is_tiled_canvas() {
            self.committed_rgba_cache.clear();
            return;
        }
        let cache_len = (self.canvas_w as usize) * (self.canvas_h as usize) * 4;
        if self.committed_rgba_cache.len() != cache_len {
            if let Some(full) = self.composite_committed_rgba() {
                self.committed_rgba_cache = full;
            } else {
                self.committed_rgba_cache.resize(cache_len, 0);
            }
        }
    }

    fn patch_committed_cache_rect(&mut self, rect: RectU32, roi_rgba: &[u8]) {
        if rect.width == 0
            || rect.height == 0
            || rect.x.saturating_add(rect.width) > self.canvas_w
            || rect.y.saturating_add(rect.height) > self.canvas_h
        {
            return;
        }
        let row_bytes = (rect.width as usize) * 4;
        let expected_src = (rect.height as usize) * row_bytes;
        let expected_cache = (self.canvas_w as usize) * (self.canvas_h as usize) * 4;
        if roi_rgba.len() < expected_src || self.committed_rgba_cache.len() < expected_cache {
            return;
        }
        for row in 0..rect.height {
            let src_start = (row as usize) * row_bytes;
            let dst_start = (((rect.y + row) * self.canvas_w + rect.x) as usize) * 4;
            self.committed_rgba_cache[dst_start..dst_start + row_bytes]
                .copy_from_slice(&roi_rgba[src_start..src_start + row_bytes]);
        }
    }

    /// Composites only the accumulated per-tile live dirty rects (using the active-layer partition
    /// cache when eligible) and patches the CPU RGBA cache, returning tight sub-rects for GPU upload.
    pub fn flush_live_dirty_rects(&mut self) -> Vec<(RectU32, Vec<u8>)> {
        let pending_fill = self.pending_fill_spread_rect.take();
        if self.live_dirty_tiles.is_empty() {
            return pending_fill.into_iter().collect();
        }
        let mut items: Vec<(TileCoord, RectU32)> = self.live_dirty_tiles.drain().collect();
        items.sort_by_key(|(coord, _)| *coord);

        let Ok(snap) = self.router.store().snapshot("main") else {
            return Vec::new();
        };
        if !self.is_tiled_canvas()
            && self.free_transform.is_none()
            && !self.replay_mode
            && self.filter_preview.is_none()
            && self.text_edit.is_none()
        {
            self.active_layer_cache.ensure_valid(
                &snap,
                self.router.store().pool(),
                self.active_layer,
            );
        } else {
            self.active_layer_cache.invalidate();
        }
        self.ensure_committed_cache_size();

        let mut out = Vec::with_capacity(items.len());
        for (_, rect) in items {
            if rect.width == 0 || rect.height == 0 {
                continue;
            }
            let roi_rgba = if let Some(session) = &self.live_session {
                if session.is_mask_mode() {
                    composite_roi_with_overrides(
                        &snap,
                        self.router.store().pool(),
                        rect,
                        None,
                        Some((session.layer_id, session.scratch_tiles())),
                    )
                } else if session.layer_id == self.active_layer {
                    self.active_layer_cache
                        .composite_live_roi(
                            &snap,
                            self.router.store().pool(),
                            rect,
                            Some(session.scratch_tiles()),
                        )
                        .unwrap_or_else(|| {
                            composite_roi_with_layer_override(
                                &snap,
                                self.router.store().pool(),
                                rect,
                                Some((session.layer_id, session.scratch_tiles())),
                            )
                        })
                } else {
                    composite_roi_with_layer_override(
                        &snap,
                        self.router.store().pool(),
                        rect,
                        Some((session.layer_id, session.scratch_tiles())),
                    )
                }
            } else if self.smudge_dirty {
                self.active_layer_cache
                    .composite_live_roi(
                        &snap,
                        self.router.store().pool(),
                        rect,
                        Some(&self.smudge_tiles),
                    )
                    .unwrap_or_else(|| {
                        composite_roi_with_layer_override(
                            &snap,
                            self.router.store().pool(),
                            rect,
                            Some((self.active_layer, &self.smudge_tiles)),
                        )
                    })
            } else {
                self.active_layer_cache
                    .composite_live_roi(&snap, self.router.store().pool(), rect, None)
                    .unwrap_or_else(|| composite_roi(&snap, self.router.store().pool(), rect))
            };

            let expected = (rect.width as usize) * (rect.height as usize) * 4;
            if roi_rgba.len() != expected {
                continue;
            }
            self.patch_committed_cache_rect(rect, &roi_rgba);
            self.navigator_dirty_rects.push(rect);
            out.push((rect, roi_rgba));
        }
        if let Some(fill_rect) = pending_fill {
            out.push(fill_rect);
        }
        out
    }

    /// Composites the union of accumulated live dirty rects into a single `(rect, roi_rgba)` slice.
    pub fn flush_live_dirty_rect(&mut self) -> Option<(RectU32, Vec<u8>)> {
        if self.live_dirty_tiles.is_empty() {
            return None;
        }
        let mut union_rect: Option<RectU32> = None;
        for (_, r) in self.live_dirty_tiles.drain() {
            if r.width == 0 || r.height == 0 {
                continue;
            }
            union_rect = Some(match union_rect {
                Some(prev) => {
                    let ux0 = prev.x.min(r.x);
                    let uy0 = prev.y.min(r.y);
                    let ux1 = (prev.x + prev.width).max(r.x + r.width);
                    let uy1 = (prev.y + prev.height).max(r.y + r.height);
                    RectU32::new(ux0, uy0, ux1 - ux0, uy1 - uy0)
                }
                None => r,
            });
        }
        let rect = union_rect?;
        let snap = self.router.store().snapshot("main").ok()?;
        if !self.is_tiled_canvas()
            && self.free_transform.is_none()
            && !self.replay_mode
            && self.filter_preview.is_none()
            && self.text_edit.is_none()
        {
            self.active_layer_cache.ensure_valid(
                &snap,
                self.router.store().pool(),
                self.active_layer,
            );
        } else {
            self.active_layer_cache.invalidate();
        }
        let roi_rgba = if let Some(session) = &self.live_session {
            if session.is_mask_mode() {
                composite_roi_with_overrides(
                    &snap,
                    self.router.store().pool(),
                    rect,
                    None,
                    Some((session.layer_id, session.scratch_tiles())),
                )
            } else {
                self.active_layer_cache
                    .composite_live_roi(
                        &snap,
                        self.router.store().pool(),
                        rect,
                        Some(session.scratch_tiles()),
                    )
                    .unwrap_or_else(|| {
                        composite_roi_with_layer_override(
                            &snap,
                            self.router.store().pool(),
                            rect,
                            Some((session.layer_id, session.scratch_tiles())),
                        )
                    })
            }
        } else if self.smudge_dirty {
            self.active_layer_cache
                .composite_live_roi(
                    &snap,
                    self.router.store().pool(),
                    rect,
                    Some(&self.smudge_tiles),
                )
                .unwrap_or_else(|| {
                    composite_roi_with_layer_override(
                        &snap,
                        self.router.store().pool(),
                        rect,
                        Some((self.active_layer, &self.smudge_tiles)),
                    )
                })
        } else {
            self.active_layer_cache
                .composite_live_roi(&snap, self.router.store().pool(), rect, None)
                .unwrap_or_else(|| composite_roi(&snap, self.router.store().pool(), rect))
        };

        let expected = (rect.width as usize) * (rect.height as usize) * 4;
        if roi_rgba.len() != expected {
            return None;
        }
        self.ensure_committed_cache_size();
        self.patch_committed_cache_rect(rect, &roi_rgba);
        self.navigator_dirty_rects.push(rect);
        Some((rect, roi_rgba))
    }

    fn composite_tile_with_prepared(
        &self,
        prepared: &PreparedComposite<'_>,
        tx: u32,
        ty: u32,
    ) -> Option<(u32, u32, Vec<u8>)> {
        let x0 = tx.saturating_mul(TILE_SIZE);
        let y0 = ty.saturating_mul(TILE_SIZE);
        if x0 >= self.canvas_w || y0 >= self.canvas_h {
            return None;
        }
        let vw = (self.canvas_w - x0).min(TILE_SIZE);
        let vh = (self.canvas_h - y0).min(TILE_SIZE);
        let rect = RectU32::new(x0, y0, vw, vh);
        let rgba = self.composite_prepared_roi(prepared, rect)?;
        let expected = (vw as usize) * (vh as usize) * 4;
        (rgba.len() == expected).then_some((vw, vh, rgba))
    }

    /// Composites a single `(tx, ty)` `256x256` tile in document space, returning `(valid_w, valid_h, rgba)`.
    pub fn composite_tile_rgba(&mut self, tx: u32, ty: u32) -> Option<(u32, u32, Vec<u8>)> {
        let prepared = self.prepare_composite(true)?;
        self.composite_tile_with_prepared(&prepared, tx, ty)
    }

    fn composite_sampled_grid_rgba(&self, grid_w: u32, grid_h: u32) -> Option<Vec<u8>> {
        let gw = grid_w.max(1);
        let gh = grid_h.max(1);
        if self.replay_mode && self.replay_source == ReplaySource::TimelapseFrames {
            if let Some(frame_rgba) =
                self.timelapse
                    .render_frame_at_progress(self.replay_progress, gw, gh)
            {
                if frame_rgba.len() == (gw as usize) * (gh as usize) * 4 {
                    return Some(frame_rgba);
                }
            }
        }
        let prepared = self.prepare_composite(false)?;
        let mut out = vec![0u8; (gw as usize) * (gh as usize) * 4];
        for gy in 0..gh {
            let py =
                ((((gy as f64) + 0.5) / f64::from(gh)) * f64::from(self.canvas_h)).floor() as u32;
            let py = py.min(self.canvas_h.saturating_sub(1));
            for gx in 0..gw {
                let px = ((((gx as f64) + 0.5) / f64::from(gw)) * f64::from(self.canvas_w)).floor()
                    as u32;
                let px = px.min(self.canvas_w.saturating_sub(1));
                let sample = self.composite_prepared_roi(&prepared, RectU32::new(px, py, 1, 1))?;
                if sample.len() >= 4 {
                    let dst_idx = ((gy as usize) * (gw as usize) + (gx as usize)) * 4;
                    out[dst_idx..dst_idx + 4].copy_from_slice(&sample[..4]);
                }
            }
        }
        Some(out)
    }

    /// Synchronizes visible and dirty document tiles into `frame` for tiled GPU atlas mode.
    ///
    /// Caps the active high-res working set to the physical atlas slot capacity closest to viewport
    /// center so zooming far out converges in finite frames without eviction/re-stream thrash.
    pub fn sync_tiled_present_frame(
        &mut self,
        frame: &mut PresentFrame<'_>,
        queue: &wgpu::Queue,
        uniforms: &PresentUniforms,
    ) -> usize {
        const MAX_STREAM_TILES_PER_FRAME: usize = 32;

        if !frame.is_tiled_atlas_mode() {
            self.tiled_streaming_pending = false;
            return 0;
        }

        if self.replay_mode {
            if self.committed_dirty || self.tiled_all_dirty {
                frame.invalidate_all_tiles(queue);
                self.committed_rgba_cache.clear();
                self.active_layer_cache.invalidate();
                self.live_dirty_tiles.clear();
                self.tiled_dirty_coords.clear();
                self.committed_dirty = false;
                self.tiled_all_dirty = false;
                if let Some(coarse) = self.composite_sampled_grid_rgba(128, 128) {
                    frame.upload_committed_overview_coarse(queue, 128, 128, &coarse);
                }
            }
            self.tiled_streaming_pending = false;
            return 0;
        }

        let visible = visible_tile_range(uniforms, self.canvas_w, self.canvas_h, 1);

        if self.committed_dirty || self.tiled_all_dirty {
            frame.invalidate_all_tiles(queue);
            self.committed_rgba_cache.clear();
            self.active_layer_cache.invalidate();
            self.live_dirty_tiles.clear();
            self.tiled_dirty_coords.clear();
            self.active_fill_spread = None;
            self.pending_fill_spread_rect = None;
            self.committed_dirty = false;
            self.tiled_all_dirty = false;
            self.navigator_dirty_rects.clear();
            self.navigator_needs_full_rebuild = true;
            if let Some(coarse) = self.composite_sampled_grid_rgba(128, 128) {
                frame.upload_committed_overview_coarse(queue, 128, 128, &coarse);
            }
        }

        let mut dirty_coords: HashSet<(u32, u32)> = HashSet::new();
        for (coord, _) in self.live_dirty_tiles.drain() {
            if coord.x >= 0 && coord.y >= 0 {
                dirty_coords.insert((coord.x as u32, coord.y as u32));
            }
        }
        for coord in self.tiled_dirty_coords.drain() {
            if coord.x >= 0 && coord.y >= 0 {
                dirty_coords.insert((coord.x as u32, coord.y as u32));
            }
        }
        let non_fill_dirty = dirty_coords.clone();
        let pending_fill = self.pending_fill_spread_rect.take();
        if let Some((fill_rect, _)) = &pending_fill {
            if fill_rect.width > 0 && fill_rect.height > 0 {
                let min_tx = fill_rect.x / TILE_SIZE;
                let min_ty = fill_rect.y / TILE_SIZE;
                let max_tx = (fill_rect.x + fill_rect.width - 1) / TILE_SIZE;
                let max_ty = (fill_rect.y + fill_rect.height - 1) / TILE_SIZE;
                for ty in min_ty..=max_ty {
                    for tx in min_tx..=max_tx {
                        dirty_coords.insert((tx, ty));
                    }
                }
            }
        }

        let Some((min_tx, min_ty, max_tx, max_ty)) = visible else {
            for (tx, ty) in dirty_coords {
                frame.invalidate_tile(tx, ty);
            }
            self.tiled_streaming_pending = false;
            return 0;
        };

        let slot_cap = (frame.physical_atlas_stats().slot_count as usize).max(1);
        let center_tx = ((min_tx + max_tx) / 2) as i32;
        let center_ty = ((min_ty + max_ty) / 2) as i32;
        let mut sorted_visible = Vec::with_capacity(
            ((max_tx - min_tx + 1) as usize).saturating_mul((max_ty - min_ty + 1) as usize),
        );
        for ty in min_ty..=max_ty {
            for tx in min_tx..=max_tx {
                let dx = (tx as i32) - center_tx;
                let dy = (ty as i32) - center_ty;
                sorted_visible.push((dx * dx + dy * dy, tx, ty));
            }
        }
        sorted_visible.sort_unstable_by_key(|(dist2, tx, ty)| (*dist2, *ty, *tx));
        if sorted_visible.len() > slot_cap {
            sorted_visible.truncate(slot_cap);
        }
        let target_coords: Vec<(u32, u32)> =
            sorted_visible.iter().map(|&(_, tx, ty)| (tx, ty)).collect();
        let target_set: HashSet<(u32, u32)> = target_coords.iter().copied().collect();

        frame.begin_tile_frame_coords(&target_coords);

        if let Some((fill_rect, fill_rgba)) = &pending_fill {
            frame.upload_committed_subrect(
                queue,
                fill_rect.x,
                fill_rect.y,
                fill_rect.width,
                fill_rect.height,
                fill_rgba,
            );
        }

        let mut visible_dirty = Vec::new();
        let mut overview_dirty = Vec::new();
        for (tx, ty) in dirty_coords {
            if target_set.contains(&(tx, ty)) {
                visible_dirty.push((tx, ty));
            } else {
                frame.invalidate_tile(tx, ty);
                if tx >= min_tx
                    && tx <= max_tx
                    && ty >= min_ty
                    && ty <= max_ty
                    && non_fill_dirty.contains(&(tx, ty))
                {
                    overview_dirty.push((tx, ty));
                }
            }
        }
        visible_dirty.sort_unstable();
        overview_dirty.sort_unstable();

        let mut liquify_reblit = Vec::new();
        let mut filter_dirty = false;
        let prepared = self.prepare_composite(true);
        if let Some(prepared) = &prepared {
            for &(tx, ty) in &visible_dirty {
                if let Some((vw, vh, mut rgba)) =
                    self.composite_tile_with_prepared(prepared, tx, ty)
                {
                    if let Some((fill_rect, fill_rgba)) = &pending_fill {
                        patch_fill_rect_into_tile(tx, ty, vw, vh, &mut rgba, *fill_rect, fill_rgba);
                    }
                    frame.upload_committed_tile(queue, tx, ty, vw, vh, &rgba);
                    let coord = TileCoord {
                        x: tx as i32,
                        y: ty as i32,
                    };
                    if self
                        .gpu_liquify_session
                        .as_ref()
                        .is_some_and(|s| s.has_tile(coord))
                    {
                        liquify_reblit.push(coord);
                    }
                }
            }
            for &(tx, ty) in &overview_dirty {
                if let Some((vw, vh, mut rgba)) =
                    self.composite_tile_with_prepared(prepared, tx, ty)
                {
                    if let Some((fill_rect, fill_rgba)) = &pending_fill {
                        patch_fill_rect_into_tile(tx, ty, vw, vh, &mut rgba, *fill_rect, fill_rgba);
                    }
                    frame.upload_committed_tile_overview_only(queue, tx, ty, vw, vh, &rgba);
                }
            }

            let mut streamed = 0usize;
            for &(tx, ty) in &target_coords {
                if streamed >= MAX_STREAM_TILES_PER_FRAME {
                    break;
                }
                if !frame.is_tile_resident(tx, ty) {
                    if let Some((vw, vh, mut rgba)) =
                        self.composite_tile_with_prepared(prepared, tx, ty)
                    {
                        if let Some((fill_rect, fill_rgba)) = &pending_fill {
                            patch_fill_rect_into_tile(
                                tx, ty, vw, vh, &mut rgba, *fill_rect, fill_rgba,
                            );
                        }
                        frame.upload_committed_tile(queue, tx, ty, vw, vh, &rgba);
                        let coord = TileCoord {
                            x: tx as i32,
                            y: ty as i32,
                        };
                        if self
                            .gpu_liquify_session
                            .as_ref()
                            .is_some_and(|s| s.has_tile(coord))
                        {
                            liquify_reblit.push(coord);
                        }
                    }
                    streamed += 1;
                }
            }
            if (!visible_dirty.is_empty() || streamed > 0) && self.gpu_filter_preview_spec.is_some()
            {
                filter_dirty = true;
            }
        }
        drop(prepared);
        if filter_dirty {
            self.gpu_filter_preview_dirty = true;
        }
        if !liquify_reblit.is_empty() {
            self.gpu_liquify_reblit_coords.extend(liquify_reblit);
        }

        let remaining = target_coords
            .iter()
            .filter(|&&(tx, ty)| !frame.is_tile_resident(tx, ty))
            .count();
        self.tiled_streaming_pending = remaining > 0;
        remaining
    }

    pub fn set_pen_pressure(&mut self, pressure: f32) {
        self.pen_pressure = pressure.clamp(0.0, 1.0);
    }

    #[must_use]
    pub const fn stylus_backend(&self) -> StylusBackendPref {
        self.stylus_backend
    }

    pub fn set_stylus_runtime_info(&mut self, info: StylusRuntimeInfo) {
        self.stylus_runtime_info = info;
    }

    pub fn set_pen_tilt(&mut self, x_deg: f32, y_deg: f32) {
        let tx = if x_deg.is_finite() {
            (x_deg / 90.0).clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let ty = if y_deg.is_finite() {
            (y_deg / 90.0).clamp(-1.0, 1.0)
        } else {
            0.0
        };
        self.pen_tilt_x = tx;
        self.pen_tilt_y = ty;
    }

    #[must_use]
    pub const fn pen_pressure(&self) -> f32 {
        self.pen_pressure
    }

    #[must_use]
    pub const fn raw_pen_pressure(&self) -> f32 {
        self.pen_pressure
    }

    /// Evaluates `raw` through the cached global stylus pressure curve LUT.
    #[inline]
    #[must_use]
    pub fn map_stylus_pressure(&self, raw: f32) -> f32 {
        GlobalPressureCurve::evaluate_lut(&self.pressure_curve_lut, raw)
    }

    /// Returns the calibrated stylus pressure ready for brush dynamics.
    #[inline]
    #[must_use]
    pub fn mapped_pen_pressure(&self) -> f32 {
        self.map_stylus_pressure(self.pen_pressure)
    }

    /// Returns the configured barrel button action for SDL pen button `button`.
    #[must_use]
    pub const fn pen_button_action(&self, button: u8) -> PenButtonAction {
        match button {
            0 | 1 => self.pen_button_1,
            2 => self.pen_button_2,
            _ => PenButtonAction::None,
        }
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
        let new_zoom = (self.zoom * factor).clamp(0.01, 32.0);
        let cx = (self.canvas_w as f32) * 0.5;
        let cy = (self.canvas_h as f32) * 0.5;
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
        if loupe.is_none() {
            self.eyedropper_compare_color = None;
        }
        self.eyedropper_loupe = loupe;
    }

    /// Samples the flattened sRGB `[0..1; 4]` pixel color at screen coordinate `(sx, sy)`.
    #[must_use]
    pub fn sample_color_at_screen(&self, sx: f32, sy: f32) -> Option<[f32; 4]> {
        let [dx, dy] = self.screen_to_doc(sx, sy);
        if dx < 0.0 || dy < 0.0 || dx >= self.canvas_w as f32 || dy >= self.canvas_h as f32 {
            return None;
        }
        let cache_len = (self.canvas_w as usize) * (self.canvas_h as usize) * 4;
        let rgba: [u8; 4] = if !self.committed_dirty
            && self.live_dirty_tiles.is_empty()
            && self.committed_rgba_cache.len() == cache_len
        {
            let idx = ((dy as u32 * self.canvas_w + dx as u32) as usize) * 4;
            [
                self.committed_rgba_cache[idx],
                self.committed_rgba_cache[idx + 1],
                self.committed_rgba_cache[idx + 2],
                self.committed_rgba_cache[idx + 3],
            ]
        } else {
            let snap = self.router.store().snapshot("main").ok()?;
            let out = composite_roi(
                &snap,
                self.router.store().pool(),
                RectU32::new(dx as u32, dy as u32, 1, 1),
            );
            if out.len() < 4 {
                return None;
            }
            [out[0], out[1], out[2], out[3]]
        };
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

    fn build_layer_thumbnail_cached(
        &mut self,
        nid: NodeId,
        tiles: &Arc<BTreeMap<TileCoord, TileId>>,
    ) -> Vec<u8> {
        if let Some((cw, ch, cached_arc)) = self.layer_thumb_keys.get(&nid) {
            if *cw == self.canvas_w
                && *ch == self.canvas_h
                && (Arc::ptr_eq(cached_arc, tiles) || cached_arc.as_ref() == tiles.as_ref())
            {
                if let Some(existing) = self.layer_thumbnails.get(&nid) {
                    return existing.clone();
                }
            }
        }
        let px_count = (THUMB_SIZE as usize) * (THUMB_SIZE as usize);
        let rgba = if tiles.is_empty() || self.canvas_w == 0 || self.canvas_h == 0 {
            vec![0u8; px_count * 4]
        } else {
            let pool = self.router.store().pool();
            let mut accum = vec![[0.0_f32; 4]; px_count];
            if self.tile_thumb_contrib_cache.len() > 2048 {
                self.tile_thumb_contrib_cache.clear();
            }
            for (&coord, &tid) in tiles.iter() {
                let key = (self.canvas_w, self.canvas_h, coord, tid);
                if !self.tile_thumb_contrib_cache.contains_key(&key) {
                    if let Some(tile) = pool.get(tid) {
                        let contrib = saier_scene::compute_tile_thumbnail_contrib(
                            coord,
                            &tile,
                            self.canvas_w,
                            self.canvas_h,
                            THUMB_SIZE,
                            THUMB_SIZE,
                        );
                        self.tile_thumb_contrib_cache.insert(key, contrib);
                    }
                }
                if let Some(contrib) = self.tile_thumb_contrib_cache.get(&key) {
                    for &(cell_idx, val) in contrib {
                        let dst = &mut accum[usize::from(cell_idx)];
                        dst[0] += val[0];
                        dst[1] += val[1];
                        dst[2] += val[2];
                        dst[3] += val[3];
                    }
                }
            }
            saier_scene::finalize_thumbnail_accum(&accum)
        };
        self.layer_thumb_keys
            .insert(nid, (self.canvas_w, self.canvas_h, Arc::clone(tiles)));
        rgba
    }

    /// Rebuilds the `48x48` sRGB thumbnail for the active layer only (fast post-stroke update).
    pub fn refresh_active_layer_thumbnail(&mut self) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return;
        };
        let Some(tiles) = node.tiles().map(Arc::clone) else {
            return;
        };
        let rgba = self.build_layer_thumbnail_cached(self.active_layer, &tiles);
        self.layer_thumbnails.insert(self.active_layer, rgba);
        self.thumbnails_revision = self.thumbnails_revision.wrapping_add(1);
    }

    /// Rebuilds compact `48x48` sRGB layer thumbnails for the Layers popover.
    pub fn refresh_layer_thumbnails(&mut self) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let entries: Vec<(NodeId, Arc<BTreeMap<TileCoord, TileId>>)> = snap
            .nodes
            .iter()
            .filter(|(&nid, _)| nid != snap.root_id)
            .filter_map(|(&nid, node)| node.tiles().map(|t| (nid, Arc::clone(t))))
            .collect();

        let mut next = HashMap::with_capacity(entries.len());
        let mut live_ids = HashSet::with_capacity(entries.len());
        for (nid, tiles) in entries {
            live_ids.insert(nid);
            let thumb = self.build_layer_thumbnail_cached(nid, &tiles);
            next.insert(nid, thumb);
        }

        self.layer_thumb_keys.retain(|id, _| live_ids.contains(id));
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

    /// Rebuilds the `256x256` flattened Navigator preview thumbnail from the active canvas cache.
    pub fn refresh_navigator_thumbnail(&mut self) {
        let expected_len = (self.canvas_w as usize) * (self.canvas_h as usize) * 4;
        let nav_expected_len = (NAV_SIZE as usize) * (NAV_SIZE as usize) * 4;

        if !self.navigator_needs_full_rebuild
            && !self.committed_dirty
            && self.navigator_rgba.len() == nav_expected_len
            && self.committed_rgba_cache.len() == expected_len
        {
            let rects = std::mem::take(&mut self.navigator_dirty_rects);
            if !rects.is_empty() {
                for &rect in &rects {
                    saier_scene::downsample_rgba8_area_subrect(
                        &self.committed_rgba_cache,
                        self.canvas_w,
                        self.canvas_h,
                        &mut self.navigator_rgba,
                        NAV_SIZE,
                        NAV_SIZE,
                        rect,
                    );
                }
                self.navigator_revision = self.navigator_revision.wrapping_add(1);
            }
            if matches!(
                self.workspace_layout.split_view,
                SplitViewMode::CanvasPreview | SplitViewMode::CanvasMirror
            ) {
                let (sw, sh) = split_preview_dimensions(self.canvas_w, self.canvas_h);
                let split_ready = self.split_preview_w == sw
                    && self.split_preview_h == sh
                    && self.split_preview_rgba.len() == (sw as usize) * (sh as usize) * 4
                    && self.split_preview_grayscale == self.workspace_layout.split_grayscale;
                if split_ready {
                    if !rects.is_empty() {
                        for &rect in &rects {
                            let [dx0, dy0, dx1, dy1] = saier_scene::downsample_rgba8_area_subrect(
                                &self.committed_rgba_cache,
                                self.canvas_w,
                                self.canvas_h,
                                &mut self.split_preview_rgba,
                                sw,
                                sh,
                                rect,
                            );
                            if self.workspace_layout.split_grayscale {
                                convert_rgba_rect_grayscale(
                                    &mut self.split_preview_rgba,
                                    sw,
                                    dx0,
                                    dy0,
                                    dx1,
                                    dy1,
                                );
                            }
                        }
                        self.split_preview_revision = self.split_preview_revision.wrapping_add(1);
                    }
                } else if let Some((bw, bh, buf)) = build_split_preview_rgba(
                    self.canvas_w,
                    self.canvas_h,
                    self.workspace_layout.split_grayscale,
                    &self.committed_rgba_cache,
                ) {
                    self.split_preview_w = bw;
                    self.split_preview_h = bh;
                    self.split_preview_grayscale = self.workspace_layout.split_grayscale;
                    self.split_preview_rgba = buf;
                    self.split_preview_revision = self.split_preview_revision.wrapping_add(1);
                }
            }
            return;
        }

        if self.is_tiled_canvas() {
            const GRID_DIM: u32 = 128;
            let Some(coarse) = self.composite_sampled_grid_rgba(GRID_DIM, GRID_DIM) else {
                return;
            };
            let mut nav = vec![0u8; nav_expected_len];
            for ny in 0..NAV_SIZE {
                let sy = ((ny * GRID_DIM) / NAV_SIZE).min(GRID_DIM - 1);
                for nx in 0..NAV_SIZE {
                    let sx = ((nx * GRID_DIM) / NAV_SIZE).min(GRID_DIM - 1);
                    let src_idx = ((sy as usize) * (GRID_DIM as usize) + (sx as usize)) * 4;
                    let dst_idx = ((ny as usize) * (NAV_SIZE as usize) + (nx as usize)) * 4;
                    nav[dst_idx..dst_idx + 4].copy_from_slice(&coarse[src_idx..src_idx + 4]);
                }
            }
            self.navigator_rgba = nav;
            self.navigator_needs_full_rebuild = false;
            self.navigator_dirty_rects.clear();
            self.navigator_revision = self.navigator_revision.wrapping_add(1);
            if matches!(
                self.workspace_layout.split_view,
                SplitViewMode::CanvasPreview | SplitViewMode::CanvasMirror
            ) {
                if let Some((sw, sh, buf)) = build_split_preview_rgba(
                    GRID_DIM,
                    GRID_DIM,
                    self.workspace_layout.split_grayscale,
                    &coarse,
                ) {
                    self.split_preview_w = sw;
                    self.split_preview_h = sh;
                    self.split_preview_grayscale = self.workspace_layout.split_grayscale;
                    self.split_preview_rgba = buf;
                    self.split_preview_revision = self.split_preview_revision.wrapping_add(1);
                }
            }
            return;
        }

        let fallback;
        let full: &[u8] =
            if self.committed_rgba_cache.len() == expected_len && !self.committed_dirty {
                &self.committed_rgba_cache
            } else {
                let Some(rendered) = self.composite_committed_rgba() else {
                    return;
                };
                fallback = rendered;
                &fallback
            };
        self.navigator_rgba = saier_scene::downsample_rgba8_area(
            full,
            self.canvas_w,
            self.canvas_h,
            NAV_SIZE,
            NAV_SIZE,
        );
        self.navigator_needs_full_rebuild = false;
        self.navigator_dirty_rects.clear();
        self.navigator_revision = self.navigator_revision.wrapping_add(1);
        if matches!(
            self.workspace_layout.split_view,
            SplitViewMode::CanvasPreview | SplitViewMode::CanvasMirror
        ) {
            if let Some((sw, sh, buf)) = build_split_preview_rgba(
                self.canvas_w,
                self.canvas_h,
                self.workspace_layout.split_grayscale,
                full,
            ) {
                self.split_preview_w = sw;
                self.split_preview_h = sh;
                self.split_preview_grayscale = self.workspace_layout.split_grayscale;
                self.split_preview_rgba = buf;
                self.split_preview_revision = self.split_preview_revision.wrapping_add(1);
            }
        }
    }

    #[must_use]
    pub fn split_preview_pixels(&self) -> (u32, u32, &[u8], u64) {
        (
            self.split_preview_w,
            self.split_preview_h,
            &self.split_preview_rgba,
            self.split_preview_revision,
        )
    }

    #[must_use]
    pub const fn recent_thumbnails_revision(&self) -> u64 {
        self.recent_thumbs_revision
    }

    #[must_use]
    pub const fn recent_thumbnails(&self) -> &HashMap<String, (u32, u32, Vec<u8>)> {
        &self.recent_thumbnails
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

    /// Takes the tight dirty sub-rect of `overlay_rgba` for incremental GPU upload if smaller than full canvas.
    pub fn take_overlay_dirty_subrect(&mut self) -> Option<(RectU32, Vec<u8>)> {
        let rect = self.overlay_dirty_rect.take()?;
        if self.is_tiled_canvas() {
            return None;
        }
        if rect.width == 0
            || rect.height == 0
            || (rect.x == 0
                && rect.y == 0
                && rect.width >= self.canvas_w
                && rect.height >= self.canvas_h)
        {
            return None;
        }
        let x0 = rect.x.min(self.canvas_w);
        let y0 = rect.y.min(self.canvas_h);
        let x1 = rect.x.saturating_add(rect.width).min(self.canvas_w);
        let y1 = rect.y.saturating_add(rect.height).min(self.canvas_h);
        let w = x1.saturating_sub(x0);
        let h = y1.saturating_sub(y0);
        if w == 0 || h == 0 {
            return None;
        }
        let expected = (self.canvas_w as usize) * (self.canvas_h as usize) * 4;
        if self.overlay_rgba.len() < expected {
            return None;
        }
        let row_bytes = (w as usize) * 4;
        let mut sub = Vec::with_capacity((h as usize) * row_bytes);
        for y in y0..y1 {
            let start = ((y as usize) * (self.canvas_w as usize) + (x0 as usize)) * 4;
            sub.extend_from_slice(&self.overlay_rgba[start..start + row_bytes]);
        }
        Some((RectU32::new(x0, y0, w, h), sub))
    }

    /// Returns `true` when an async video export or FFmpeg install job is running in the background.
    #[must_use]
    pub const fn has_pending_background_job(&self) -> bool {
        self.bg_job_rx.is_some()
    }

    /// Flushes the background timelapse worker thread and returns the number of recorded frames.
    pub fn flush_timelapse_count(&self) -> usize {
        self.timelapse.flush_and_collect().len()
    }

    /// Polls any in-flight background export, FFmpeg install, or update job; returns `true` if a job finished.
    pub fn poll_background_jobs(&mut self) -> bool {
        let mut changed = self.poll_update_job();
        if let Some(rx) = self.bg_job_rx.as_ref() {
            match rx.try_recv() {
                Ok(res) => {
                    self.bg_job_rx = None;
                    self.bg_job_label = None;
                    self.status_message = res.message;
                    if res.refresh_backend {
                        self.video_backend = detect_video_backend().0;
                    }
                    if res.refresh_blender {
                        self.blender_install_in_progress = false;
                        self.refresh_blender_detection();
                    }
                    changed = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.bg_job_rx = None;
                    self.bg_job_label = None;
                    self.blender_install_in_progress = false;
                    changed = true;
                }
            }
        }
        changed
    }

    /// Returns `true` when an async update check or installer download is running in the background.
    #[must_use]
    pub const fn has_pending_update_job(&self) -> bool {
        self.update_job_rx.is_some()
    }

    /// Returns `true` when automatic startup update checks are enabled by user preference and environment.
    #[must_use]
    pub fn should_auto_check_updates(&self) -> bool {
        self.auto_check_updates && !updater::is_auto_update_disabled_by_env()
    }

    /// Starts a background startup update check when enabled by preference and environment.
    pub fn maybe_start_startup_update_check(&mut self) {
        if self.should_auto_check_updates() {
            self.start_update_check(false);
        }
    }

    /// Polls any in-flight update check or download job; returns `true` if state updated.
    pub fn poll_update_job(&mut self) -> bool {
        let Some(rx) = self.update_job_rx.as_ref() else {
            return false;
        };
        match rx.try_recv() {
            Ok(ev) => {
                self.update_job_rx = None;
                self.handle_update_job_event(ev);
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.update_job_rx = None;
                false
            }
        }
    }

    /// Applies an [`UpdateJobEvent`] produced by a background check/download (also used in tests).
    pub fn handle_update_job_event(&mut self, event: UpdateJobEvent) {
        let loc = self.locale;
        match event {
            UpdateJobEvent::CheckFinished { manual, result } => match result {
                Ok(manifest) => {
                    let current = crate::app_version();
                    if updater::is_newer_version(current, &manifest.version) {
                        if !manual
                            && self.skipped_update_version.as_deref()
                                == Some(manifest.version.as_str())
                        {
                            self.update_state = UpdateState::Idle;
                            return;
                        }
                        let info = UpdateInfo {
                            current_version: current.to_owned(),
                            latest_version: manifest.version.clone(),
                            tag: manifest.tag.clone(),
                            published_at: manifest.published_at.clone(),
                            release_url: manifest.release_url.clone(),
                            homepage: manifest.homepage.clone(),
                            asset: updater::pick_platform_asset(
                                &manifest,
                                TargetPlatform::current(),
                            ),
                        };
                        self.update_state = UpdateState::Available(info);
                        self.update_banner_dismissed = false;
                        self.status_message = format!(
                            "{} v{}",
                            loc.pick("发现新版本", "Update available"),
                            manifest.version
                        );
                    } else if manual {
                        self.update_state = UpdateState::UpToDate {
                            checked_version: current.to_owned(),
                        };
                        self.status_message = format!(
                            "{} (v{current})",
                            loc.pick("当前已是最新版本", "Already up to date")
                        );
                    } else {
                        self.update_state = UpdateState::Idle;
                    }
                }
                Err(err) => {
                    if manual {
                        self.status_message =
                            format!("{}: {err}", loc.pick("检查更新失败", "Update check failed"));
                        self.update_state = UpdateState::Failed(err);
                    } else {
                        self.update_state = UpdateState::Idle;
                    }
                }
            },
            UpdateJobEvent::DownloadFinished { info, result } => match result {
                Ok(installer_path) => {
                    let ver = info.latest_version.clone();
                    self.update_state = UpdateState::ReadyToInstall {
                        info,
                        installer_path,
                    };
                    self.update_banner_dismissed = false;
                    self.status_message = format!(
                        "{} v{}",
                        loc.pick("更新已下载并校验完成", "Update downloaded and verified"),
                        ver
                    );
                }
                Err(err) => {
                    self.status_message = format!(
                        "{}: {err}",
                        loc.pick("下载更新失败", "Update download failed")
                    );
                    self.update_state = UpdateState::Failed(err);
                }
            },
        }
    }

    fn start_update_check(&mut self, manual: bool) {
        if self.update_job_rx.is_some() {
            return;
        }
        let loc = self.locale;
        self.update_state = UpdateState::Checking { manual };
        if manual {
            self.status_message = loc
                .pick("正在检查更新…", "Checking for updates…")
                .to_owned();
        }
        let urls = updater::manifest_urls();
        let (tx, rx) = std::sync::mpsc::channel();
        self.update_job_rx = Some(rx);
        let _ = std::thread::Builder::new()
            .name("saier-update-check".to_owned())
            .spawn(move || {
                let result = updater::fetch_manifest(&urls);
                let _ = tx.send(UpdateJobEvent::CheckFinished { manual, result });
            });
    }

    fn start_update_download(&mut self) {
        if self.update_job_rx.is_some() {
            return;
        }
        let UpdateState::Available(info) = self.update_state.clone() else {
            return;
        };
        let Some(asset) = info.asset.clone() else {
            return;
        };
        let loc = self.locale;
        self.update_state = UpdateState::Downloading(info.clone());
        self.status_message = format!(
            "{} v{}…",
            loc.pick("正在下载更新", "Downloading update"),
            info.latest_version
        );
        let dest_dir = updates_cache_dir().join(&info.latest_version);
        let (tx, rx) = std::sync::mpsc::channel();
        self.update_job_rx = Some(rx);
        let _ = std::thread::Builder::new()
            .name("saier-update-download".to_owned())
            .spawn(move || {
                let result = updater::download_and_verify_asset(&asset, &dest_dir);
                let _ = tx.send(UpdateJobEvent::DownloadFinished { info, result });
            });
    }

    /// Advances timelapse / trajectory replay animation while playing.
    pub fn tick_replay(&mut self, dt_secs: f32) {
        if self.replay_mode && self.replay_playing {
            self.replay_progress = (self.replay_progress + dt_secs.max(0.0) * 0.18).min(1.0);
            if self.replay_progress >= 1.0 {
                self.replay_playing = false;
                self.status_message = self.locale.pick("回放完成", "Replay finished").to_owned();
            }
            self.committed_dirty = true;
        }
    }

    fn prepare_composite(&self, promote_tiles: bool) -> Option<PreparedComposite<'_>> {
        let mut snap = self.router.store().snapshot("main").ok()?;
        let pool = self.router.store().pool();
        let source = if let Some(ft) = &self.free_transform {
            let mut nodes = (*snap.nodes).clone();
            let mut overrides = HashMap::new();
            let mut next_override_id = 0xFFFF_0000_0000_0000_u64;
            if ft.targets.is_empty() {
                let mut tile_map = BTreeMap::new();
                for (&coord, buf) in &ft.base_tiles_without_lifted {
                    let tid = TileId(next_override_id);
                    next_override_id += 1;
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
            } else {
                for target in &ft.targets {
                    if let Some(node) = nodes.get_mut(&target.node_id) {
                        let mut patched = (**node).clone();
                        match &target.kind {
                            TransformTargetKind::Raster {
                                base_tiles_without_lifted,
                                ..
                            } => {
                                let mut tile_map = BTreeMap::new();
                                for (&coord, buf) in base_tiles_without_lifted {
                                    let tid = TileId(next_override_id);
                                    next_override_id += 1;
                                    overrides.insert(tid, Arc::new(buf.clone()));
                                    tile_map.insert(coord, tid);
                                }
                                patched.content = NodeContent::Raster {
                                    tiles: Arc::new(tile_map),
                                };
                            }
                            TransformTargetKind::Vector {
                                orig_strokes,
                                unaffected_buffers,
                                ..
                            } => {
                                let mut tile_map = BTreeMap::new();
                                for (&coord, buf) in unaffected_buffers {
                                    let tid = TileId(next_override_id);
                                    next_override_id += 1;
                                    overrides.insert(tid, Arc::new(buf.clone()));
                                    tile_map.insert(coord, tid);
                                }
                                patched.content = NodeContent::Vector {
                                    strokes: Arc::new(orig_strokes.clone()),
                                    cached_tiles: Arc::new(tile_map),
                                };
                            }
                        }
                        *node = Arc::new(patched);
                    }
                }
            }
            snap = DocumentSnapshot {
                revision_id: snap.revision_id,
                root_id: snap.root_id,
                nodes: Arc::new(nodes),
                canvas_size: snap.canvas_size,
                color_profile: snap.color_profile,
                dpi: snap.dpi,
            };
            PreparedTileSource::Override {
                promote: promote_tiles,
                pool,
                overrides,
            }
        } else if promote_tiles {
            PreparedTileSource::Promoted(pool)
        } else {
            PreparedTileSource::Unpromoted(pool.as_unpromoted_source())
        };
        let filter_preview_valid = self.filter_preview.as_ref().is_some_and(|fp| {
            fp.base_commit_id == self.router.store().head_commit_id("main").ok()
                && fp.layer_id == self.active_layer
        });
        Some(PreparedComposite {
            snap,
            source,
            filter_preview_valid,
        })
    }

    fn composite_prepared_roi(
        &self,
        prepared: &PreparedComposite<'_>,
        rect: RectU32,
    ) -> Option<Vec<u8>> {
        if rect.width == 0 || rect.height == 0 {
            return Some(Vec::new());
        }
        if matches!(prepared.source, PreparedTileSource::Override { .. }) {
            return Some(composite_roi(&prepared.snap, &prepared.source, rect));
        }
        if let Some(session) = &self.live_session {
            if session.is_mask_mode() {
                return Some(composite_roi_with_overrides(
                    &prepared.snap,
                    &prepared.source,
                    rect,
                    None,
                    Some((session.layer_id, session.scratch_tiles())),
                ));
            }
            return Some(composite_roi_with_layer_override(
                &prepared.snap,
                &prepared.source,
                rect,
                Some((session.layer_id, session.scratch_tiles())),
            ));
        }
        if self.smudge_dirty {
            return Some(composite_roi_with_layer_override(
                &prepared.snap,
                &prepared.source,
                rect,
                Some((self.active_layer, &self.smudge_tiles)),
            ));
        }
        if let Some(te) = &self.text_edit {
            let mut rgba = composite_roi_with_layer_override(
                &prepared.snap,
                &prepared.source,
                rect,
                Some((te.layer_id, &te.preview_tiles)),
            );
            if self.animation.enabled && self.animation.onion_skin_enabled {
                self.blend_onion_skin_overlay_roi(&prepared.snap, rect, &mut rgba);
            }
            return Some(rgba);
        }
        let mut rgba = if prepared.filter_preview_valid {
            if let Some(fp) = &self.filter_preview {
                composite_roi_with_layer_override(
                    &prepared.snap,
                    &prepared.source,
                    rect,
                    Some((fp.layer_id, &fp.override_tiles)),
                )
            } else {
                composite_roi(&prepared.snap, &prepared.source, rect)
            }
        } else {
            composite_roi(&prepared.snap, &prepared.source, rect)
        };
        if self.animation.enabled && self.animation.onion_skin_enabled {
            self.blend_onion_skin_overlay_roi(&prepared.snap, rect, &mut rgba);
        }
        Some(rgba)
    }

    /// Composites any document ROI honoring active Free Transform, live session, smudge, filter preview, and onion skin.
    fn composite_doc_roi(&self, rect: RectU32) -> Option<Vec<u8>> {
        if rect.width == 0 || rect.height == 0 {
            return Some(Vec::new());
        }
        let prepared = self.prepare_composite(true)?;
        self.composite_prepared_roi(&prepared, rect)
    }

    /// Renders committed pixels for `"main"` (or active timelapse / trajectory replay frame) if dirty.
    #[must_use]
    pub fn composite_committed_rgba(&self) -> Option<Vec<u8>> {
        if self.replay_mode {
            if self.replay_source == ReplaySource::TimelapseFrames {
                if let Some(frame_rgba) = self.timelapse.render_frame_at_progress(
                    self.replay_progress,
                    self.canvas_w,
                    self.canvas_h,
                ) {
                    return Some(frame_rgba);
                }
            }
            return Some(self.trajectory.render_replay_rgba_with_options(
                self.canvas_w,
                self.canvas_h,
                self.replay_progress,
                TrajectoryReplayOptions {
                    paper_rgba: [251, 250, 247, 255],
                    show_cursor: self.replay_show_cursor,
                    include_hover: self.hover_trajectory_enabled,
                    animate_fills: true,
                },
            ));
        }
        self.composite_doc_roi(RectU32::new(0, 0, self.canvas_w, self.canvas_h))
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

    #[must_use]
    pub const fn has_blocking_modal(&self) -> bool {
        self.quit_confirm_open || self.pending_close_tab_id.is_some()
    }

    #[must_use]
    pub const fn cursor_screen_pos(&self) -> Option<[f32; 2]> {
        self.cursor_screen_pos
    }

    #[must_use]
    pub const fn tool(&self) -> ActiveTool {
        self.tool
    }

    #[must_use]
    pub const fn free_transform_active(&self) -> bool {
        self.free_transform.is_some()
    }

    #[must_use]
    pub const fn is_replay_playing(&self) -> bool {
        self.replay_playing
    }

    #[must_use]
    pub const fn is_animation_playing(&self) -> bool {
        self.animation.enabled && self.animation.playing
    }

    #[must_use]
    pub const fn is_in_raster_stroke(&self) -> bool {
        self.drawing_active
            && (self.live_session.is_some() || self.gpu_wet_mix_session.is_some())
            && self.free_transform.is_none()
            && self.active_selection_drag.is_none()
            && self.active_gradient_drag.is_none()
            && self.active_vector_edit_drag.is_none()
            && self.active_vector_freehand.is_none()
    }

    #[must_use]
    pub fn brush_cursor_spec(&self) -> BrushCursorSpec {
        let radius_px = (self.brush_radius * self.zoom)
            .max(3.0)
            .round()
            .clamp(3.0, f32::from(u16::MAX)) as u16;
        let roundness_pct = (self.brush_roundness.clamp(0.05, 1.0) * 100.0).round() as u8;
        let eff_rot = if self.flip_h {
            -(self.brush_rotation + self.rotation_rad)
        } else {
            self.brush_rotation + self.rotation_rad
        };
        let rotation_deg = eff_rot.to_degrees().rem_euclid(360.0).round() as i16;
        let kind = if self.transparent_erase_mode {
            BrushRingKind::TransparentErase
        } else if self.tool == ActiveTool::Eraser {
            BrushRingKind::Eraser
        } else if self.tool == ActiveTool::SelectionPen {
            BrushRingKind::SelectionPen
        } else if self.tool == ActiveTool::SelectionEraser {
            BrushRingKind::SelectionEraser
        } else {
            BrushRingKind::Normal
        };
        BrushCursorSpec {
            radius_px,
            roundness_pct,
            rotation_deg,
            kind,
        }
    }

    fn build_predicted_stroke_screen(&self) -> Vec<[f32; 2]> {
        if !(self.drawing_active
            && self.stabilizer_level <= 15
            && matches!(
                self.tool,
                ActiveTool::Pen
                    | ActiveTool::Pencil
                    | ActiveTool::Marker
                    | ActiveTool::Airbrush
                    | ActiveTool::Eraser
            ))
        {
            return Vec::new();
        }
        let tail_doc = self.dab_gen.pending_tail_points();
        let mut pts = Vec::with_capacity(tail_doc.len() + 2);
        for [dx, dy] in tail_doc {
            pts.push(self.doc_to_screen(dx, dy));
        }
        if let Some(last_pt) = self.predictor.last_point() {
            let max_pred = (self.brush_radius * 1.5).clamp(4.0, 14.0);
            let future = self.predictor.predict_ahead(1, 6.0, max_pred);
            if !future.is_empty() {
                if pts.is_empty() {
                    pts.push(self.doc_to_screen(last_pt.x, last_pt.y));
                }
                for p in future {
                    pts.push(self.doc_to_screen(p.x, p.y));
                }
            }
        }
        pts
    }

    /// Lightweight per-frame live stroke overlay data used on the fast drawing path.
    #[must_use]
    pub fn live_stroke_overlay_data(&self) -> LiveStrokeOverlayData {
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
        LiveStrokeOverlayData {
            predicted_stroke_screen: self.build_predicted_stroke_screen(),
            stabilizer_guide_screen,
            brush_color: self.color,
            brush_opacity: self.brush_opacity,
            brush_radius: self.brush_radius,
            zoom: self.zoom,
            is_erase: self.tool == ActiveTool::Eraser || self.transparent_erase_mode,
        }
    }

    /// Pans the canvas so document coordinate `(doc_x, doc_y)` sits at the center of the central workspace.
    pub fn pan_to_doc_point(&mut self, doc_x: f32, doc_y: f32, viewport_w: f32, viewport_h: f32) {
        let (left_inset, right_inset) = self.workspace_canvas_insets();
        let top_inset = if self.immersive_mode { 0.0 } else { 88.0 };
        let bottom_inset = if self.immersive_mode { 0.0 } else { 26.0 };

        let target_sx = left_inset + (viewport_w - left_inset - right_inset) * 0.5;
        let target_sy = top_inset + (viewport_h - top_inset - bottom_inset) * 0.5;

        let cx = (self.canvas_w as f32) * 0.5;
        let cy = (self.canvas_h as f32) * 0.5;
        let mut fx = doc_x.clamp(0.0, self.canvas_w as f32) - cx;
        let fy = doc_y.clamp(0.0, self.canvas_h as f32) - cy;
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
        if let Some(session) = &self.live_session {
            if session.is_mask_mode() {
                return Some(composite_roi_with_overrides(
                    &snap,
                    self.router.store().pool(),
                    RectU32::new(0, 0, self.canvas_w, self.canvas_h),
                    None,
                    Some((session.layer_id, session.scratch_tiles())),
                ));
            }
        }
        if let Some(te) = &self.text_edit {
            let mut rgba = composite_roi_with_layer_override(
                &snap,
                self.router.store().pool(),
                RectU32::new(0, 0, self.canvas_w, self.canvas_h),
                Some((te.layer_id, &te.preview_tiles)),
            );
            if self.animation.enabled && self.animation.onion_skin_enabled {
                self.blend_onion_skin_overlay(&snap, &mut rgba);
            }
            return Some(rgba);
        }
        if let Some(fp) = &self.filter_preview {
            if fp.base_commit_id == self.router.store().head_commit_id("main").ok()
                && fp.layer_id == self.active_layer
            {
                let mut rgba = composite_roi_with_layer_override(
                    &snap,
                    self.router.store().pool(),
                    RectU32::new(0, 0, self.canvas_w, self.canvas_h),
                    Some((fp.layer_id, &fp.override_tiles)),
                );
                if self.animation.enabled && self.animation.onion_skin_enabled {
                    self.blend_onion_skin_overlay(&snap, &mut rgba);
                }
                return Some(rgba);
            }
        }
        Some(composite_roi(
            &snap,
            self.router.store().pool(),
            RectU32::new(0, 0, self.canvas_w, self.canvas_h),
        ))
        .map(|mut rgba| {
            if self.animation.enabled && self.animation.onion_skin_enabled {
                self.blend_onion_skin_overlay(&snap, &mut rgba);
            }
            rgba
        })
    }

    /// Builds GPU present uniforms for the current viewport state.
    #[must_use]
    pub fn present_uniforms(&self, viewport_w: f32, viewport_h: f32) -> PresentUniforms {
        PresentUniforms {
            viewport_size: [viewport_w.max(1.0), viewport_h.max(1.0)],
            canvas_size: [self.canvas_w as f32, self.canvas_h as f32],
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
            surface_is_srgb: 0,
            _pad1: 0,
        }
    }

    /// Returns the ordered layer IDs in `"main"` without allocating a full `StudioViewModel`.
    #[must_use]
    pub fn layer_ids(&self) -> Vec<NodeId> {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return Vec::new();
        };
        let mut out = Vec::new();
        collect_layer_ids_recursive(&snap, snap.root_id, &mut out);
        out
    }

    /// Projects the internal engine state into a UI-agnostic [`StudioViewModel`].
    #[must_use]
    pub fn view_model(&self) -> StudioViewModel {
        self.view_model_for_frame(true)
    }

    /// Projects engine state into [`StudioViewModel`], optionally skipping heavy settings lists
    /// (`available_themes`, `keymap_bindings`, `plugins`) when settings popovers are closed.
    #[must_use]
    pub fn view_model_for_frame(&self, include_settings_lists: bool) -> StudioViewModel {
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
        let mut canvas_dpi = 300.0_f32;
        let mut ruler_layers = Vec::new();
        let mut valid_selected_ids = Vec::new();
        if let Ok(snap) = self.router.store().snapshot("main") {
            canvas_dpi = snap.dpi;
            self.append_layer_tree_items(
                &snap,
                snap.root_id,
                0,
                &mut layers,
                &mut active_layer_view,
            );
            self.collect_ruler_overlays(&snap, snap.root_id, true, &mut ruler_layers);
            valid_selected_ids = self
                .selected_layers
                .iter()
                .copied()
                .filter(|id| *id != snap.root_id && snap.node(*id).is_some())
                .collect();
            valid_selected_ids.sort_by_key(|n| n.0);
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
                Some(SelectionDragState::Ellipse { start, current }) => {
                    let cx = (start[0] + current[0]) * 0.5;
                    let cy = (start[1] + current[1]) * 0.5;
                    let rx = (current[0] - start[0]).abs() * 0.5;
                    let ry = (current[1] - start[1]).abs() * 0.5;
                    let pts = (0..=32)
                        .map(|i| {
                            let a = (i as f32) * std::f32::consts::TAU / 32.0;
                            self.doc_to_screen(cx + a.cos() * rx, cy + a.sin() * ry)
                        })
                        .collect();
                    (None, pts)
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
        let available_themes: Vec<(String, String, bool)> = self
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
        let keymap_bindings = if include_settings_lists {
            self.keymap
                .bindings_with_commands()
                .into_iter()
                .map(|(k, cmd)| (k, key_command_label(self.locale, cmd).to_owned()))
                .collect()
        } else {
            Vec::new()
        };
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
        let plugins: Vec<(PluginManifest, bool)> = self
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
        let blender_has_depth = matches!(
            (&self.bridge_last_shaded, &self.bridge_last_depth),
            (Some(shaded), Some(depth))
                if shaded.sync_seq == depth.sync_seq
                    && shaded.width == depth.width
                    && shaded.height == depth.height
        );
        let blender_detected = self.blender_install.is_some();
        let blender_path = self
            .blender_install
            .as_ref()
            .map(|i| i.executable.to_string_lossy().into_owned());
        let blender_version = self
            .blender_install
            .as_ref()
            .and_then(|i| i.version.clone());
        let blender_source = self
            .blender_install
            .as_ref()
            .map(|i| i.source.as_str().to_owned());
        let blender_bridge = if let Some(srv) = &self.bridge_server {
            BlenderBridgeViewModel {
                running: true,
                port: srv.port(),
                sync_count: srv.sync_count(),
                last_scene: srv.last_scene(),
                last_blender_version: self.bridge_last_blender_version.clone(),
                active_pass_layers: blender_pass_count,
                has_depth_pass: blender_has_depth,
                depth_split_t: self.bridge_depth_split_t,
                status_note: self
                    .locale
                    .pick(
                        "监听中 · 等待 Blender 推送",
                        "Listening · Ready for Blender",
                    )
                    .to_owned(),
                blender_detected,
                blender_path,
                blender_version,
                blender_source,
                extension_installed: self.blender_extension_installed,
                install_in_progress: self.blender_install_in_progress,
            }
        } else {
            BlenderBridgeViewModel {
                running: false,
                port: configured_bridge_port(),
                sync_count: 0,
                last_scene: None,
                last_blender_version: self.bridge_last_blender_version.clone(),
                active_pass_layers: blender_pass_count,
                has_depth_pass: blender_has_depth,
                depth_split_t: self.bridge_depth_split_t,
                status_note: self.bridge_last_error.clone().unwrap_or_else(|| {
                    self.locale
                        .pick("桥接服务已暂停", "Bridge paused")
                        .to_owned()
                }),
                blender_detected,
                blender_path,
                blender_version,
                blender_source,
                extension_installed: self.blender_extension_installed,
                install_in_progress: self.blender_install_in_progress,
            }
        };

        let tool_icons = ActiveTool::ALL
            .iter()
            .map(|&tool| {
                let icon = self
                    .tool_icons
                    .get(&tool)
                    .cloned()
                    .unwrap_or_else(|| tool.default_icon_id().to_owned());
                (tool, icon)
            })
            .collect();
        let active_brush_icon = self.active_brush_icon_id();
        let mut custom_icon_ids: Vec<String> = self.custom_brush_icons.keys().cloned().collect();
        custom_icon_ids.sort();
        let straight_line_preview_screen = if self.shift_held
            && !self.drawing_active
            && self.hovered_ruler_handle().is_none()
            && self.active_ruler_drag.is_none()
            && !self.nav_state.space_held
            && !self.nav_state.alt_held
            && !self.nav_state.ctrl_or_gui_held
            && !self.nav_state.panning
            && !self.nav_state.rotating
            && !self.nav_state.scrub_zooming
            && self.free_transform.is_none()
            && matches!(
                self.tool,
                ActiveTool::Pen
                    | ActiveTool::BinaryPen
                    | ActiveTool::Pencil
                    | ActiveTool::Marker
                    | ActiveTool::Airbrush
                    | ActiveTool::Eraser
            ) {
            match (self.last_stroke_end_doc, self.cursor_screen_pos) {
                (Some([dx0, dy0]), Some([sx1, sy1])) => {
                    let [dx1, dy1] = self.screen_to_doc(sx1, sy1);
                    if self.is_doc_point_in_bounds([dx0, dy0])
                        && self.is_doc_point_in_bounds([dx1, dy1])
                    {
                        Some((self.doc_to_screen(dx0, dy0), [sx1, sy1]))
                    } else {
                        None
                    }
                }
                _ => None,
            }
        } else {
            None
        };

        let show_brush_cursor_ring = self.cursor_screen_pos.is_some_and(|[sx, sy]| {
            should_draw_brush_ring(&CanvasCursorInput {
                pointer_over_canvas: true,
                pointer_over_ui: false,
                nav: self.nav_state,
                tool: self.tool,
                active_layer_editable: self.active_layer_editable(),
                free_transform_active: self.free_transform.is_some(),
                transform_hover: self.hover_transform_zone(sx, sy),
            })
        });

        let canvas_hud_badge = if self.nav_state.rotating {
            let deg = self.rotation_rad.to_degrees();
            if self.shift_held {
                Some(format!("↻ {deg:.0}° · 15°"))
            } else {
                Some(format!("↻ {deg:.0}°"))
            }
        } else if self.nav_state.scrub_zooming {
            Some(format!("{:.0}%", self.zoom * 100.0))
        } else {
            None
        };

        let predicted_stroke_screen = self.build_predicted_stroke_screen();

        let (
            active_layer_is_vector,
            selected_vector_stroke_ids,
            selected_vector_anchor,
            selected_vector_anchor_corner,
            vector_control_points_screen,
            vector_curve_preview_screen,
        ) = {
            let mut is_vec = false;
            let mut sel_ids = Vec::new();
            let mut sel_anchor = None;
            let mut sel_corner = None;
            let mut pts_screen = Vec::new();
            let mut curve_screen = Vec::new();
            if let Ok(snap) = self.router.store().snapshot("main") {
                if let Some(node) = snap.node(self.active_layer) {
                    if let NodeContent::Vector { strokes, .. } = &node.content {
                        is_vec = true;
                        for st in strokes.iter() {
                            if self.selected_vector_strokes.contains(&st.id) {
                                sel_ids.push(st.id);
                            }
                        }
                        if let Some((sid, idx)) = self.selected_vector_anchor {
                            if let Some(st) = strokes.iter().find(|s| s.id == sid) {
                                if let Some(pt) = st.points.get(idx) {
                                    sel_anchor = Some((sid, idx));
                                    sel_corner = Some(pt.corner);
                                }
                            }
                        }
                        let show_anchors = matches!(
                            self.tool,
                            ActiveTool::VectorEdit
                                | ActiveTool::VectorPressure
                                | ActiveTool::VectorCurve
                                | ActiveTool::VectorLine
                                | ActiveTool::VectorIntersectionEraser
                        );
                        if show_anchors {
                            for stroke in strokes.iter() {
                                let override_stroke = match &self.active_vector_edit_drag {
                                    Some(VectorEditDragState::MoveAnchor {
                                        stroke_id,
                                        orig_stroke,
                                        ..
                                    }) if *stroke_id == stroke.id => Some(orig_stroke),
                                    Some(VectorEditDragState::AdjustPressure {
                                        stroke_id,
                                        orig_stroke,
                                        ..
                                    }) if *stroke_id == stroke.id => Some(orig_stroke),
                                    _ => None,
                                };
                                let st = override_stroke.unwrap_or(stroke);
                                for (idx, pt) in st.points.iter().enumerate() {
                                    let selected =
                                        self.selected_vector_anchor == Some((st.id, idx));
                                    pts_screen.push((
                                        self.doc_to_screen(pt.x, pt.y),
                                        pt.pressure,
                                        selected,
                                    ));
                                }
                                if override_stroke.is_some() {
                                    let sampled =
                                        saier_brush::evaluate_vector_stroke_samples(&st.points, 6);
                                    for sp in sampled {
                                        curve_screen.push(self.doc_to_screen(sp.x, sp.y));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if !self.active_vector_curve.is_empty() {
                for pt in &self.active_vector_curve {
                    pts_screen.push((self.doc_to_screen(pt.x, pt.y), pt.pressure, true));
                }
                let sampled =
                    saier_brush::evaluate_vector_stroke_samples(&self.active_vector_curve, 8);
                for sp in sampled {
                    curve_screen.push(self.doc_to_screen(sp.x, sp.y));
                }
            } else if let Some(free_pts) = &self.active_vector_freehand {
                for pt in free_pts {
                    curve_screen.push(self.doc_to_screen(pt.x, pt.y));
                }
            }
            (
                is_vec,
                sel_ids,
                sel_anchor,
                sel_corner,
                pts_screen,
                curve_screen,
            )
        };

        let gradient_preview_screen = self.active_gradient_drag.map(|(a, b)| {
            (
                self.doc_to_screen(a[0], a[1]),
                self.doc_to_screen(b[0], b[1]),
            )
        });

        StudioViewModel {
            locale: self.locale,
            fps: tel.fps,
            p95_frame_ms: tel.p95_frame_ms,
            canvas_width: self.canvas_w,
            canvas_height: self.canvas_h,
            current_project_path: self
                .current_project_path
                .as_ref()
                .map(|p| p.display().to_string()),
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
            brush_min_size: self.brush_min_size,
            brush_min_density: self.brush_min_density,
            brush_blending: self.brush_blending,
            brush_keep_opacity: self.brush_keep_opacity,
            brush_pigment_mix: self.brush_pigment_mix,
            brush_pigment_luminance_preserve: self.brush_pigment_luminance_preserve,
            brush_tilt_size: self.brush_tilt_size,
            brush_tilt_roundness: self.brush_tilt_roundness,
            brush_tilt_angle_follow: self.brush_tilt_angle_follow,
            brush_tilt_scatter: self.brush_tilt_scatter,
            brush_tilt_texture_density: self.brush_tilt_texture_density,
            active_tip_id: self.active_tip_id.clone(),
            custom_presets: self
                .custom_presets
                .iter()
                .map(|p| CustomBrushPresetView {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    icon: p
                        .icon
                        .clone()
                        .unwrap_or_else(|| self.tool.default_icon_id().to_owned()),
                    radius: p.base_radius,
                    opacity: p.opacity,
                })
                .collect(),
            active_custom_preset_id: self.active_custom_preset_id.clone(),
            tool_icons,
            active_brush_icon,
            custom_icon_ids,
            stabilizer_strength: self.stabilizer_strength,
            stabilizer_level: self.stabilizer_level,
            stabilizer_label: Stabilizer::sai2_label(self.stabilizer_level),
            stabilizer_guide_screen,
            predicted_stroke_screen,
            brush_resize_preview: self.brush_resize_preview,
            straight_line_preview_screen,
            show_brush_cursor_ring,
            canvas_hud_badge,
            watercolor_dilution: self.watercolor_dilution,
            watercolor_persistence: self.watercolor_persistence,
            watercolor_wet_edge: self.watercolor_wet_edge,
            smudge_sample_all_layers: self.smudge_sample_all_layers,
            pressure_gamma: self.pressure_gamma,
            pressure_affects_size: self.pressure_affects_size,
            pressure_affects_opacity: self.pressure_affects_opacity,
            global_pressure_curve: self.global_pressure_curve.clone(),
            live_raw_pressure: self.pen_pressure,
            live_mapped_pressure: self.mapped_pen_pressure(),
            pen_button_1: self.pen_button_1,
            pen_button_2: self.pen_button_2,
            stylus_backend: self.stylus_backend,
            stylus_runtime: self.stylus_runtime_info.clone(),
            system_fonts: crate::text_render::list_system_fonts().to_vec(),
            fill_tolerance: self.fill_tolerance,
            fill_close_gap_px: self.fill_close_gap_px,
            fill_expand_px: self.fill_expand_px,
            fill_sample_mode: self.fill_sample_mode,
            wand_tolerance: self.wand_tolerance,
            wand_close_gap_px: self.wand_close_gap_px,
            wand_contiguous: self.wand_contiguous,
            wand_sample_mode: self.wand_sample_mode,
            canvas_dpi,
            gradient_radial: self.gradient_radial,
            gradient_to_transparent: self.gradient_to_transparent,
            gradient_preview_screen,
            text_tool_content: self.text_tool_content.clone(),
            text_tool_size: self.text_tool_size,
            color: self.color,
            secondary_color: self.secondary_color,
            transparent_erase_mode: self.transparent_erase_mode,
            recent_colors: self.recent_colors.clone(),
            user_swatches: self.user_swatches.clone(),
            zoom: self.zoom,
            rotation_rad: self.rotation_rad,
            flip_h: self.flip_h,
            show_grid: self.show_grid,
            dark_theme: active_theme.is_dark,
            immersive_mode: self.immersive_mode,
            show_left_dock: self.show_left_dock,
            show_right_dock: self.show_right_dock,
            show_layers_panel: self.show_right_dock,
            workspace_layout: self.workspace_layout.clone(),
            active_popover: self.active_popover,
            timelapse_frames: tl.recorded_frames,
            timelapse_bytes: tl.compressed_bytes,
            timelapse_recording: self.timelapse_enabled,
            hover_trajectory_enabled: self.hover_trajectory_enabled,
            trajectory_strokes: traj.stroke_count,
            trajectory_compressed_bytes: traj.compressed_bytes,
            replay_mode: self.replay_mode,
            replay_progress: self.replay_progress,
            replay_playing: self.replay_playing,
            replay_source: self.replay_source,
            replay_show_cursor: self.replay_show_cursor,
            video_backend: self.video_backend,
            background_job_label: self.bg_job_label.clone(),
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
            eyedropper_compare_color: self.eyedropper_compare_color,
            canvas_bounds_screen: [
                self.pan[0],
                self.pan[1],
                (self.canvas_w as f32) * self.zoom,
                (self.canvas_h as f32) * self.zoom,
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
            transform_mode: self
                .free_transform
                .as_ref()
                .map_or(TransformMode::ScaleRotate, |ft| ft.mode),
            ruler_mode: self.ruler.mode,
            ruler_origin_screen: self.doc_to_screen(self.ruler.origin[0], self.ruler.origin[1]),
            ruler_angle_rad: self.ruler.angle_rad,
            ruler_radii: [
                self.ruler.radius_x * self.zoom,
                self.ruler.radius_y * self.zoom,
            ],
            ruler_vps_screen: (
                self.doc_to_screen(
                    self.ruler.vanishing_point_a[0],
                    self.ruler.vanishing_point_a[1],
                ),
                self.doc_to_screen(
                    self.ruler.vanishing_point_b[0],
                    self.ruler.vanishing_point_b[1],
                ),
            ),
            symmetry_mode: self.symmetry.mode,
            symmetry_axis_screen: self.doc_to_screen(self.symmetry.axis_x, self.symmetry.axis_y),
            symmetry_radial_count: self.symmetry.radial_count,
            active_layer_is_vector,
            selected_vector_stroke_ids,
            selected_vector_anchor,
            selected_vector_anchor_corner,
            vector_control_points_screen,
            vector_curve_preview_screen,
            active_theme,
            available_themes,
            keymap_preset: self.keymap.preset(),
            keymap_bindings,
            keymap_snapshot: self.keymap.clone(),
            tool_shortcuts,
            plugins,
            perspective_overlay,
            blender_bridge,
            has_unsaved_changes: self.has_unsaved_changes(),
            external_conflict_path: self
                .external_conflict_path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
            quit_confirm_open: self.quit_confirm_open,
            pending_close_tab_title: self
                .pending_close_tab_id
                .and_then(|id| self.tabs.iter().find(|t| t.id == id))
                .map(|t| t.title.clone()),
            autosave_available: self.autosave_available_path.is_some(),
            recent_files: self.recent_files.clone(),
            recent_artworks: self
                .recent_artworks
                .iter()
                .map(|entry| {
                    let p = Path::new(&entry.path);
                    let parent_dir = p
                        .parent()
                        .map(|d| d.display().to_string())
                        .unwrap_or_default();
                    let format_badge = p
                        .extension()
                        .and_then(|s| s.to_str())
                        .map(|s| s.to_ascii_uppercase())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "SAIER".to_owned());
                    let title = if entry.title.trim().is_empty() {
                        crate::prefs::fallback_title_from_path(&entry.path)
                    } else {
                        entry.title.clone()
                    };
                    let thumbnail_key = entry
                        .thumbnail_key
                        .clone()
                        .filter(|k| !k.trim().is_empty())
                        .unwrap_or_else(|| recent_thumbnail_key(&entry.path));
                    RecentArtworkView {
                        path: entry.path.clone(),
                        title,
                        parent_dir,
                        format_badge,
                        width: entry.width,
                        height: entry.height,
                        last_opened_unix_secs: entry.last_opened_unix_secs,
                        pinned: entry.pinned,
                        exists: path_or_icloud_stub_exists(p),
                        thumbnail_key,
                    }
                })
                .collect(),
            onboarding_completed: self.onboarding_completed,
            onboarding_step: self.onboarding_step,
            show_welcome_on_startup: self.show_welcome_on_startup,
            has_clipboard: self.clipboard.is_some()
                || (self.sync_os_clipboard && crate::os_clipboard::has_clipboard_image()),
            tabs: self
                .tabs
                .iter()
                .enumerate()
                .map(|(index, tab)| {
                    let active = index == self.active_tab_index;
                    let dirty = if active {
                        self.has_unsaved_changes()
                    } else {
                        tab.store.head_commit_id("main").ok() != tab.last_saved_commit_id
                    };
                    let document_generation = if active {
                        self.document_generation
                    } else {
                        tab.document_generation
                    };
                    DocumentTabView {
                        id: tab.id,
                        index,
                        title: tab.title.clone(),
                        dirty,
                        active,
                        document_generation,
                    }
                })
                .collect(),
            active_tab_index: self.active_tab_index,
            liquify_mode: self.liquify_mode,
            liquify_strength: self.liquify_strength,
            transform_mesh_cols: self.free_transform.as_ref().map_or(4, |ft| ft.mesh_cols),
            transform_mesh_rows: self.free_transform.as_ref().map_or(4, |ft| ft.mesh_rows),
            transform_mesh_points_screen: self
                .free_transform
                .as_ref()
                .filter(|ft| ft.mode == TransformMode::MeshWarp)
                .map(|ft| {
                    ft.mesh_points
                        .iter()
                        .map(|&[dx, dy]| self.doc_to_screen(dx, dy))
                        .collect()
                })
                .unwrap_or_default(),
            selected_layer_ids: valid_selected_ids,
            ref_image: ReferenceImageViewModel {
                visible: self.ref_image.visible,
                loaded: !self.ref_image.rgba.is_empty(),
                path: self.ref_image.path.clone(),
                width: self.ref_image.width,
                height: self.ref_image.height,
                zoom: self.ref_image.zoom,
                flip_h: self.ref_image.flip_h,
                grayscale: self.ref_image.grayscale,
            },
            animation: self.build_animation_view_model(),
            update: UpdateViewModel {
                current_version: crate::app_version().to_owned(),
                auto_check_updates: self.auto_check_updates,
                env_disabled: updater::is_auto_update_disabled_by_env(),
                skipped_version: self.skipped_update_version.clone(),
                state: self.update_state.clone(),
                show_banner: !self.update_banner_dismissed
                    && matches!(
                        self.update_state,
                        UpdateState::Available(_)
                            | UpdateState::Downloading(_)
                            | UpdateState::ReadyToInstall { .. }
                    ),
            },
            pending_crash_summary: self
                .pending_crash_report
                .as_ref()
                .map(|r| r.summary.clone()),
            pending_crash_path: self
                .pending_crash_report
                .as_ref()
                .map(|r| r.path.display().to_string()),
            sync_library_dir: self
                .sync_library_dir
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
            suggested_cloud_provider: self
                .suggested_cloud_drive
                .as_ref()
                .map(|s| s.provider_label.clone()),
            suggested_cloud_library_dir: self
                .suggested_cloud_drive
                .as_ref()
                .map(|s| s.suggested_dir.to_string_lossy().into_owned()),
            sync_library_status: self.sync_library_status.clone(),
            focused_ruler_layer: self
                .router
                .store()
                .snapshot("main")
                .ok()
                .and_then(|s| self.effective_focused_ruler_id(&s)),
            ruler_layers,
            ruler_drag_active: self.active_ruler_drag.is_some(),
            hovered_ruler_handle: self.hovered_ruler_handle(),
            last_sai2_import_diagnostics: self
                .last_sai2_import_report
                .as_ref()
                .map_or_else(Vec::new, Sai2ImportReport::detail_lines),
            text_edit_overlay: self.build_text_edit_overlay_view(),
        }
    }

    /// Captures a diagnostic snapshot of the current session, GPU/display info, and input trace.
    #[must_use]
    pub fn build_diagnostic_snapshot(&self) -> DiagnosticSnapshot {
        let tel = self.telemetry.summary();
        let timestamp_unix_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        DiagnosticSnapshot {
            app_version: crate::app_version().to_owned(),
            os: std::env::consts::OS.to_owned(),
            arch: std::env::consts::ARCH.to_owned(),
            locale: self.locale.code().to_owned(),
            timestamp_unix_secs,
            display: current_display_info(),
            stylus: self.stylus_runtime_info.clone(),
            canvas: CanvasDiagnosticState {
                canvas_size: [self.canvas_w, self.canvas_h],
                zoom: self.zoom,
                pan: self.pan,
                rotation_deg: self.rotation_rad.to_degrees(),
                flip_h: self.flip_h,
                tool: format!("{:?}", self.tool),
                brush_radius: self.brush_radius,
                stabilizer_label: Stabilizer::sai2_label(self.stabilizer_level),
                layer_count: self.layer_ids().len(),
                fps: tel.fps as f32,
                p95_frame_ms: tel.p95_frame_ms as f32,
                shift_held: self.shift_held,
                drawing_active: self.drawing_active,
            },
            latest_crash_summary: self
                .pending_crash_report
                .as_ref()
                .map(|r| r.summary.clone()),
            recent_input_events: recent_input_events(INPUT_TRACE_CAPACITY),
        }
    }

    fn read_latest_crash_text(&self) -> Option<String> {
        if let Some(report) = &self.pending_crash_report {
            if let Ok(text) = std::fs::read_to_string(&report.path) {
                return Some(text);
            }
        }
        if std::env::var_os("SAIER_DISABLE_PREFS").is_some() {
            return None;
        }
        let dir = crashes_dir();
        let entries = std::fs::read_dir(dir).ok()?;
        let newest = entries
            .flatten()
            .filter_map(|entry| {
                let p = entry.path();
                let name = p.file_name()?.to_str()?;
                if !(name.starts_with("crash-") && name.ends_with(".log") && p.is_file()) {
                    return None;
                }
                let modified = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::UNIX_EPOCH);
                Some((modified, p))
            })
            .max_by(|a, b| a.0.cmp(&b.0))?;
        std::fs::read_to_string(newest.1).ok()
    }

    fn export_diagnostics_to_path(&mut self, path: &Path) -> Result<(), String> {
        let snapshot = self.build_diagnostic_snapshot();
        let crash_text = self.read_latest_crash_text();
        export_diagnostic_bundle(path, &snapshot, crash_text.as_deref())?;
        self.status_message = format!(
            "{}: {}",
            self.locale.pick("已导出调试信息", "Exported diagnostics"),
            path.display()
        );
        Ok(())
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
                if t != self.tool {
                    if self.drawing_active {
                        self.end_pointer();
                    }
                    if t != ActiveTool::Text && self.text_edit.is_some() {
                        self.commit_text_edit();
                    }
                    self.save_active_tool_profile();
                    self.tool = t;
                    self.load_tool_profile(t);
                    self.active_custom_preset_id = None;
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
            StudioAction::SetRadius(r) => {
                self.brush_radius = r.clamp(1.0, 256.0);
                self.save_active_tool_profile();
            }
            StudioAction::SetOpacity(o) => {
                self.brush_opacity = o.clamp(0.05, 1.0);
                self.save_active_tool_profile();
            }
            StudioAction::SetHardness(h) => {
                self.brush_hardness = h.clamp(0.0, 1.0);
                self.save_active_tool_profile();
            }
            StudioAction::SetBrushTexture(kind) => {
                self.brush_texture = kind;
                if kind != BrushTextureKind::None && self.brush_texture_strength <= 0.05 {
                    self.brush_texture_strength = 0.48;
                }
                self.save_active_tool_profile();
                self.status_message = format!(
                    "{}: {}",
                    loc.pick("笔刷纸纹", "Brush Texture"),
                    texture_label(loc, kind)
                );
            }
            StudioAction::SetBrushTextureStrength(s) => {
                self.brush_texture_strength = s.clamp(0.0, 1.0);
                self.save_active_tool_profile();
            }
            StudioAction::SetBrushRoundness(r) => {
                self.brush_roundness = r.clamp(0.05, 1.0);
                self.save_active_tool_profile();
            }
            StudioAction::SetBrushRotation(rad) => {
                self.brush_rotation = rad;
                self.save_active_tool_profile();
            }
            StudioAction::SetBrushAngleFollow(enabled) => {
                self.brush_angle_follow = enabled;
                self.save_active_tool_profile();
            }
            StudioAction::SetBrushScatter(s) => {
                self.brush_scatter = s.clamp(0.0, 4.0);
                self.save_active_tool_profile();
            }
            StudioAction::SetBrushSizeJitter(j) => {
                self.brush_size_jitter = j.clamp(0.0, 1.0);
                self.save_active_tool_profile();
            }
            StudioAction::SetBrushAngleJitter(j) => {
                self.brush_angle_jitter = j.clamp(0.0, 1.0);
                self.save_active_tool_profile();
            }
            StudioAction::SetBrushMinSize(v) => {
                self.brush_min_size = v.clamp(0.0, 1.0);
                self.save_active_tool_profile();
            }
            StudioAction::SetBrushMinDensity(v) => {
                self.brush_min_density = v.clamp(0.0, 1.0);
                self.save_active_tool_profile();
            }
            StudioAction::SetBrushBlending(v) => {
                self.brush_blending = v.clamp(0.0, 1.0);
                self.save_active_tool_profile();
            }
            StudioAction::SetBrushColorAmount(v) => {
                self.brush_color_amount = v.clamp(0.0, 1.0);
                self.save_active_tool_profile();
            }
            StudioAction::SetBrushKeepOpacity(on) => {
                self.brush_keep_opacity = on;
                self.save_active_tool_profile();
            }
            StudioAction::SetBrushPigmentMix(v) => {
                self.brush_pigment_mix = v.clamp(0.0, 1.0);
                self.save_active_tool_profile();
            }
            StudioAction::SetBrushPigmentLuminancePreserve(v) => {
                self.brush_pigment_luminance_preserve = v.clamp(0.0, 1.0);
                self.save_active_tool_profile();
            }
            StudioAction::SetBrushTiltSize(v) => {
                self.brush_tilt_size = v.clamp(0.0, 2.0);
                self.brush_tilt_overridden = true;
                self.save_active_tool_profile();
            }
            StudioAction::SetBrushTiltRoundness(v) => {
                self.brush_tilt_roundness = v.clamp(0.0, 1.0);
                self.brush_tilt_overridden = true;
                self.save_active_tool_profile();
            }
            StudioAction::SetBrushTiltAngleFollow(v) => {
                self.brush_tilt_angle_follow = v.clamp(0.0, 1.0);
                self.brush_tilt_overridden = true;
                self.save_active_tool_profile();
            }
            StudioAction::SetBrushTiltScatter(v) => {
                self.brush_tilt_scatter = v.clamp(0.0, 2.0);
                self.brush_tilt_overridden = true;
                self.save_active_tool_profile();
            }
            StudioAction::SetBrushTiltTextureDensity(v) => {
                self.brush_tilt_texture_density = v.clamp(0.0, 1.0);
                self.brush_tilt_overridden = true;
                self.save_active_tool_profile();
            }
            StudioAction::SelectBuiltinBrushTip(tip_id) => {
                let normalized = match tip_id.as_str() {
                    "bristle" => "bristle",
                    "flat_bristle" | "flat-bristle" => "flat_bristle",
                    _ => "round-hard",
                };
                self.active_tip_id = normalized.to_owned();
                if normalized == "flat_bristle" {
                    self.brush_angle_follow = true;
                }
                if !self.brush_tilt_overridden {
                    if normalized == "bristle" || normalized == "flat_bristle" {
                        let def = BrushPreset::from_id(normalized, self.brush_radius);
                        self.brush_tilt_size = def.tilt_size;
                        self.brush_tilt_roundness = def.tilt_roundness;
                        self.brush_tilt_angle_follow = def.tilt_angle_follow;
                        self.brush_tilt_scatter = def.tilt_scatter;
                        self.brush_tilt_texture_density = def.tilt_texture_density;
                    } else {
                        let base = ToolBrushProfile::default_for(self.tool);
                        self.brush_tilt_size = base.tilt_size;
                        self.brush_tilt_roundness = base.tilt_roundness;
                        self.brush_tilt_angle_follow = base.tilt_angle_follow;
                        self.brush_tilt_scatter = base.tilt_scatter;
                        self.brush_tilt_texture_density = base.tilt_texture_density;
                    }
                }
                self.save_active_tool_profile();
            }
            StudioAction::SaveCustomBrushPreset => {
                static NEXT_BRUSH_ID_SEQ: AtomicU64 = AtomicU64::new(1);
                let idx = self.custom_presets.len() + 1;
                let stamp = self.lww_clock.tick();
                let short_dev = self.short_device_id();
                let uniq_seq = NEXT_BRUSH_ID_SEQ.fetch_add(1, Ordering::Relaxed);
                let mut preset = self.current_preset();
                preset.id = format!(
                    "brush-{short_dev}-{}-{}-{uniq_seq}",
                    stamp.updated_at_ms,
                    std::process::id()
                );
                preset.name = format!("{} #{idx}", loc.pick("自定义笔刷", "Custom Brush"));
                preset.icon = Some(self.active_brush_icon_id());
                self.active_custom_preset_id = Some(preset.id.clone());
                self.custom_presets.push(preset.clone());
                let brush_id = preset.id.clone();
                self.record_brush_preset_in_library(&preset, stamp);
                self.persist_sync_domain(SyncDomain::Brushes, Some(&brush_id));
                self.status_message = format!(
                    "{}: {}",
                    loc.pick("已保存自定义笔刷", "Saved custom brush"),
                    preset.name
                );
            }
            StudioAction::SelectCustomBrushPreset(id) => {
                if let Some(preset) = self.custom_presets.iter().find(|p| p.id == id).cloned() {
                    self.active_custom_preset_id = Some(preset.id.clone());
                    self.brush_radius = preset.base_radius.clamp(1.0, 256.0);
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
                    self.brush_min_size = preset.pressure_size.min.clamp(0.0, 1.0);
                    self.brush_min_density = preset.pressure_opacity.min.clamp(0.0, 1.0);
                    self.brush_blending = preset.blending.clamp(0.0, 1.0);
                    self.brush_color_amount = preset.color_amount.clamp(0.0, 1.0);
                    self.brush_keep_opacity = preset.keep_opacity;
                    self.brush_pigment_mix = preset.pigment_mix.clamp(0.0, 1.0);
                    self.brush_pigment_luminance_preserve =
                        preset.pigment_luminance_preserve.clamp(0.0, 1.0);
                    self.brush_tilt_size = preset.tilt_size.clamp(0.0, 2.0);
                    self.brush_tilt_roundness = preset.tilt_roundness.clamp(0.0, 1.0);
                    self.brush_tilt_angle_follow = preset.tilt_angle_follow.clamp(0.0, 1.0);
                    self.brush_tilt_scatter = preset.tilt_scatter.clamp(0.0, 2.0);
                    self.brush_tilt_texture_density = preset.tilt_texture_density.clamp(0.0, 1.0);
                    self.brush_tilt_overridden = true;
                    self.active_tip_id = preset.tip_id.clone();
                    self.save_active_tool_profile();
                    self.status_message = format!(
                        "{}: {}",
                        loc.pick("已切换自定义笔刷", "Selected custom brush"),
                        preset.name
                    );
                }
            }
            StudioAction::DeleteCustomBrushPreset(id) => {
                let before_len = self.custom_presets.len();
                self.custom_presets.retain(|p| p.id != id);
                if self.active_custom_preset_id.as_deref() == Some(id.as_str()) {
                    self.active_custom_preset_id = None;
                }
                if self.custom_presets.len() < before_len {
                    let stamp = self.lww_clock.tick();
                    self.library_state.record_brush_delete(&id, stamp);
                    self.persist_sync_domain(SyncDomain::Brushes, Some(&id));
                    self.status_message = loc
                        .pick("已删除自定义笔刷", "Deleted custom brush")
                        .to_owned();
                }
            }
            StudioAction::RenameCustomBrushPreset { id, name } => {
                let trimmed = name.trim();
                if !trimmed.is_empty() {
                    let mut updated = None;
                    if let Some(preset) = self.custom_presets.iter_mut().find(|p| p.id == id) {
                        preset.name = trimmed.to_owned();
                        updated = Some(preset.clone());
                    }
                    if let Some(preset) = updated {
                        let stamp = self.lww_clock.tick();
                        let brush_id = preset.id.clone();
                        self.record_brush_preset_in_library(&preset, stamp);
                        self.persist_sync_domain(SyncDomain::Brushes, Some(&brush_id));
                        self.status_message = format!(
                            "{}: {}",
                            loc.pick("已重命名笔刷", "Renamed brush"),
                            preset.name
                        );
                    }
                }
            }
            StudioAction::SetActiveBrushIcon(icon_id) => {
                let trimmed = icon_id.trim().to_owned();
                if !trimmed.is_empty() {
                    let mut updated = None;
                    if let Some(active_id) = self.active_custom_preset_id.clone() {
                        if let Some(preset) =
                            self.custom_presets.iter_mut().find(|p| p.id == active_id)
                        {
                            preset.icon = Some(trimmed.clone());
                            updated = Some(preset.clone());
                        }
                    } else {
                        self.tool_icons.insert(self.tool, trimmed.clone());
                    }
                    if let Some(preset) = updated {
                        let stamp = self.lww_clock.tick();
                        let brush_id = preset.id.clone();
                        self.record_brush_preset_in_library(&preset, stamp);
                        self.persist_sync_domain(SyncDomain::Brushes, Some(&brush_id));
                    }
                    self.status_message = format!(
                        "{}: {}",
                        loc.pick("已更新笔刷图标", "Updated brush icon"),
                        trimmed
                    );
                }
            }
            StudioAction::ResetActiveBrushIcon => {
                let mut updated = None;
                if let Some(active_id) = self.active_custom_preset_id.clone() {
                    if let Some(preset) = self.custom_presets.iter_mut().find(|p| p.id == active_id)
                    {
                        preset.icon = None;
                        updated = Some(preset.clone());
                    }
                } else {
                    self.tool_icons.remove(&self.tool);
                }
                if let Some(preset) = updated {
                    let stamp = self.lww_clock.tick();
                    let brush_id = preset.id.clone();
                    self.record_brush_preset_in_library(&preset, stamp);
                    self.persist_sync_domain(SyncDomain::Brushes, Some(&brush_id));
                }
                self.status_message = loc
                    .pick("已恢复默认笔刷图标", "Restored default brush icon")
                    .to_owned();
            }
            StudioAction::LoadCustomBrushIconFromPath(path_str) => {
                let trimmed = path_str.trim();
                if !trimmed.is_empty() {
                    let path = PathBuf::from(trimmed);
                    match crate::decode_custom_icon_png(&path, 64) {
                        Ok((w, h, rgba)) => {
                            let stem = path
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or("icon")
                                .chars()
                                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                                .collect::<String>();
                            let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
                            for &b in &rgba {
                                hash ^= u64::from(b);
                                hash = hash.wrapping_mul(0x0100_0000_01b3);
                            }
                            let asset_id = format!("custom:{stem}-{hash:016x}");
                            self.custom_brush_icons.insert(
                                asset_id.clone(),
                                CustomBrushIconAsset {
                                    id: asset_id.clone(),
                                    width: w,
                                    height: h,
                                    rgba,
                                },
                            );
                            self.brush_icons_revision = self.brush_icons_revision.wrapping_add(1);
                            let mut updated = None;
                            if let Some(active_id) = self.active_custom_preset_id.clone() {
                                if let Some(preset) =
                                    self.custom_presets.iter_mut().find(|p| p.id == active_id)
                                {
                                    preset.icon = Some(asset_id.clone());
                                    updated = Some(preset.clone());
                                }
                            } else {
                                self.tool_icons.insert(self.tool, asset_id.clone());
                            }
                            if let Some(preset) = updated {
                                let stamp = self.lww_clock.tick();
                                let brush_id = preset.id.clone();
                                self.record_brush_preset_in_library(&preset, stamp);
                                self.persist_sync_domain(SyncDomain::Brushes, Some(&brush_id));
                            }
                            self.status_message = format!(
                                "{}: {asset_id}",
                                loc.pick("已载入自定义 PNG 图标", "Loaded custom PNG brush icon")
                            );
                        }
                        Err(e) => {
                            self.status_message = format!(
                                "{}: {e}",
                                loc.pick("载入 PNG 图标失败", "Failed to load icon PNG")
                            );
                        }
                    }
                }
            }
            StudioAction::ExportBrushPackage => {
                let preset = self.current_preset();
                let tip = self.custom_tips.get(&self.active_tip_id);
                let pkg_path = self.brush_package_path.clone();
                match export_single_preset_package(&preset, tip)
                    .map_err(|e| e.to_string())
                    .and_then(|json| {
                        std::fs::write(&pkg_path, &json)
                            .map(|()| json.len())
                            .map_err(|e| e.to_string())
                    }) {
                    Ok(bytes) => {
                        self.status_message = format!(
                            "{}: {} ({:.1} KB)",
                            loc.pick("已导出笔刷包", "Exported brush package"),
                            pkg_path.display(),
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
                let pkg_path = self.brush_package_path.clone();
                self.import_brush_package_from_path(&pkg_path);
            }
            StudioAction::SetStabilizer(s) => {
                let s = s.clamp(0.0, 1.0);
                self.stabilizer_strength = s;
                self.stabilizer_level = (s * 15.0).round() as u8;
                self.save_active_tool_profile();
            }
            StudioAction::SetStabilizerLevel(lvl) => {
                let clamped = lvl.min(22);
                self.stabilizer_level = clamped;
                self.stabilizer_strength = f32::from(clamped.min(15)) / 15.0;
                self.save_active_tool_profile();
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
                self.save_active_tool_profile();
            }
            StudioAction::SetWatercolorPersistence(p) => {
                self.watercolor_persistence = p.clamp(0.0, 0.99);
                self.save_active_tool_profile();
            }
            StudioAction::SetWatercolorWetEdge(w) => {
                self.watercolor_wet_edge = w.clamp(0.0, 1.0);
            }
            StudioAction::SetSmudgeSampleAllLayers(on) => {
                self.smudge_sample_all_layers = on;
            }
            StudioAction::SetPressureGamma(g) => {
                self.pressure_gamma = g.clamp(0.2, 3.0);
            }
            StudioAction::SetPressureAffectsSize(on) => {
                self.pressure_affects_size = on;
            }
            StudioAction::SetPressureAffectsOpacity(on) => {
                self.pressure_affects_opacity = on;
            }
            StudioAction::SetFillTolerance(t) => {
                self.fill_tolerance = t.clamp(0.01, 0.95);
            }
            StudioAction::SetFillCloseGap(px) => {
                self.fill_close_gap_px = px.min(16);
            }
            StudioAction::SetFillExpand(px) => {
                self.fill_expand_px = px.clamp(-4, 8);
            }
            StudioAction::SetFillSampleMode(mode) => {
                self.fill_sample_mode = mode;
            }
            StudioAction::SetWandTolerance(t) => {
                self.wand_tolerance = t.clamp(0.01, 0.95);
            }
            StudioAction::SetWandCloseGap(px) => {
                self.wand_close_gap_px = px.min(16);
            }
            StudioAction::SetWandContiguous(contiguous) => {
                self.wand_contiguous = contiguous;
            }
            StudioAction::SetWandSampleMode(mode) => {
                self.wand_sample_mode = mode;
            }
            StudioAction::ExpandSelection(px) => {
                self.selection.expand(px);
                self.rebuild_selection_contours();
            }
            StudioAction::ContractSelection(px) => {
                self.selection.contract(px);
                self.rebuild_selection_contours();
            }
            StudioAction::FeatherSelection(px) => {
                self.selection.feather(px);
                self.rebuild_selection_contours();
            }
            StudioAction::SelectLayerOpacity(id) => {
                if let Ok(snap) = self.router.store().snapshot("main") {
                    if let Some(node) = snap.node(id) {
                        if let Some(tiles) = node.tiles() {
                            self.selection = SelectionMask::from_layer_alpha(
                                tiles,
                                self.router.store().pool(),
                                self.canvas_w,
                                self.canvas_h,
                            );
                            self.rebuild_selection_contours();
                            self.status_message = loc
                                .pick("已按图层不透明度创建选区", "Selected layer opacity")
                                .to_owned();
                        }
                    }
                }
            }
            StudioAction::FillSelection => {
                self.fill_selection();
            }
            StudioAction::StrokeSelection { width_px } => {
                self.stroke_selection(width_px);
            }
            StudioAction::SetCanvasDpi(dpi) => {
                let next_dpi = if dpi.is_finite() {
                    dpi.clamp(1.0, 2400.0)
                } else {
                    300.0
                };
                if self
                    .router
                    .store_mut()
                    .commit(
                        "main",
                        loc.pick("修改画布分辨率", "Set Canvas DPI"),
                        AuthorKind::Human,
                        KernelCommand::SetCanvasDpi { dpi: next_dpi },
                    )
                    .is_ok()
                {
                    self.committed_dirty = true;
                    self.status_message =
                        format!("{} {:.0} DPI", loc.pick("画布分辨率", "DPI"), next_dpi);
                }
            }
            StudioAction::SetTransformMeshGrid { cols, rows } => {
                if let Some(ft) = &mut self.free_transform {
                    ft.set_mesh_grid_dims(cols, rows);
                    ft.mode = TransformMode::MeshWarp;
                    self.sync_free_transform_overlay();
                }
            }
            StudioAction::SetGradientRadial(on) => {
                self.gradient_radial = on;
            }
            StudioAction::SetGradientToTransparent(on) => {
                self.gradient_to_transparent = on;
            }
            StudioAction::SetTextToolContent(txt) => {
                self.text_tool_content = txt;
            }
            StudioAction::SetTextToolSize(sz) => {
                self.text_tool_size = sz.clamp(8.0, 240.0);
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
                    if self.eyedropper_loupe.is_none() {
                        self.eyedropper_compare_color = Some(self.color);
                    }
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
                self.commit_text_edit();
                self.cancel_free_transform();
                self.clear_filter_preview();
                self.ruler_preview = None;
                if self.active_ruler_drag.take().is_some() {
                    self.drawing_active = false;
                    self.stroke_start_doc = None;
                    self.hovered_ruler_handle = None;
                }
                let undone_head = self.router.store().head_commit_id("main").ok();
                let leader_before = self
                    .router
                    .store()
                    .snapshot("main")
                    .ok()
                    .and_then(|s| Self::doc_focus_seq_leader(&s));
                if self.router.store_mut().undo("main").is_ok() {
                    if let Ok(snap) = self.router.store().snapshot("main") {
                        if !self.validate_canvas_dimensions_for_gpu(
                            snap.canvas_size.0,
                            snap.canvas_size.1,
                        ) {
                            let _ = self.router.store_mut().redo("main");
                            return;
                        }
                    }
                    let leader_after = self
                        .router
                        .store()
                        .snapshot("main")
                        .ok()
                        .and_then(|s| Self::doc_focus_seq_leader(&s));
                    if let Some(&(before, _)) =
                        undone_head.and_then(|c| self.focus_transitions.get(&c))
                    {
                        self.focused_ruler_layer = before;
                    } else if leader_before != leader_after {
                        self.focused_ruler_layer = None;
                    }
                    self.hovered_ruler_handle = None;
                    self.reset_gpu_live_stroke();
                    self.sync_canvas_dimensions_from_store();
                    self.reconcile_layer_selection_with_store();
                    self.last_stroke_end_doc = None;
                    self.committed_dirty = true;
                    self.refresh_layer_thumbnails();
                    self.status_message = loc.pick("已撤销一步", "Undid last action").to_owned();
                }
            }
            StudioAction::Redo => {
                self.commit_text_edit();
                self.cancel_free_transform();
                self.clear_filter_preview();
                self.ruler_preview = None;
                if self.active_ruler_drag.take().is_some() {
                    self.drawing_active = false;
                    self.stroke_start_doc = None;
                    self.hovered_ruler_handle = None;
                }
                let leader_before = self
                    .router
                    .store()
                    .snapshot("main")
                    .ok()
                    .and_then(|s| Self::doc_focus_seq_leader(&s));
                if self.router.store_mut().redo("main").is_ok() {
                    if let Ok(snap) = self.router.store().snapshot("main") {
                        if !self.validate_canvas_dimensions_for_gpu(
                            snap.canvas_size.0,
                            snap.canvas_size.1,
                        ) {
                            let _ = self.router.store_mut().undo("main");
                            return;
                        }
                    }
                    let new_head = self.router.store().head_commit_id("main").ok();
                    let leader_after = self
                        .router
                        .store()
                        .snapshot("main")
                        .ok()
                        .and_then(|s| Self::doc_focus_seq_leader(&s));
                    if let Some(&(_, after)) = new_head.and_then(|c| self.focus_transitions.get(&c))
                    {
                        self.focused_ruler_layer = after;
                    } else if leader_before != leader_after {
                        self.focused_ruler_layer = None;
                    }
                    self.hovered_ruler_handle = None;
                    self.reset_gpu_live_stroke();
                    self.sync_canvas_dimensions_from_store();
                    self.reconcile_layer_selection_with_store();
                    self.last_stroke_end_doc = None;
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
            StudioAction::ZoomActualPixels => {
                let cx = viewport_w * 0.5;
                let cy = viewport_h * 0.5;
                let factor = (1.0 / self.zoom.max(1e-4)).clamp(0.05, 32.0);
                self.zoom_at(cx, cy, factor);
                self.status_message = loc
                    .pick("已缩放到 100% 实际像素", "Zoomed to 100% actual pixels")
                    .to_owned();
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
                let mut normalized = rad.rem_euclid(std::f32::consts::TAU);
                if normalized > std::f32::consts::PI {
                    normalized -= std::f32::consts::TAU;
                }
                self.rotation_rad = normalized;
                self.status_message = format!(
                    "{} {:.0}°",
                    loc.pick("画布旋转", "Canvas rotation"),
                    self.rotation_rad.to_degrees()
                );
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
                self.theme_pinned = true;
                let active = self.themes.active();
                self.dark_theme = active.is_dark;
                let tname = theme_display_name(loc, &active.id, &active.name);
                self.status_message = format!("{}: {tname}", loc.pick("已切换主题", "Theme"));
                self.save_user_preferences_if_loaded();
            }
            StudioAction::SelectTheme(id) => {
                if self.themes.select(&id) {
                    self.theme_pinned = true;
                    let active = self.themes.active();
                    self.dark_theme = active.is_dark;
                    let tname = theme_display_name(loc, &active.id, &active.name);
                    self.status_message =
                        format!("{}: {tname}", loc.pick("已应用主题皮肤", "Applied skin"));
                    self.save_user_preferences_if_loaded();
                }
            }
            StudioAction::SetLocale(next) => {
                self.locale = next;
                self.status_message =
                    format!("{}: {}", next.pick("界面语言", "Language"), next.label());
                self.save_user_preferences_if_loaded();
            }
            StudioAction::ToggleLocale => {
                let next = self.locale.toggle();
                self.locale = next;
                self.status_message =
                    format!("{}: {}", next.pick("界面语言", "Language"), next.label());
                self.save_user_preferences_if_loaded();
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
                self.save_user_preferences_if_loaded();
            }
            StudioAction::ToggleRightDock | StudioAction::ToggleLayersPanel => {
                self.show_right_dock = !self.show_right_dock;
                self.save_user_preferences_if_loaded();
            }
            StudioAction::TogglePopover(pop) => {
                if self.active_popover == ActivePopover::Onboarding
                    && pop != ActivePopover::Onboarding
                {
                    self.onboarding_completed = true;
                    self.save_user_preferences_if_loaded();
                }
                self.active_popover = if self.active_popover == pop {
                    ActivePopover::None
                } else {
                    if pop == ActivePopover::Welcome {
                        self.hydrate_recent_thumbnails();
                    }
                    pop
                };
            }
            StudioAction::ClosePopovers => {
                if self.active_popover == ActivePopover::Onboarding {
                    self.onboarding_completed = true;
                    self.save_user_preferences_if_loaded();
                }
                self.active_popover = ActivePopover::None;
            }
            StudioAction::SaveProject => {
                self.last_save_succeeded = false;
                let (target, owned_empty_reservation) = match self.current_project_path.clone() {
                    Some(p) => (p, None),
                    None => {
                        let tab_id = self.tabs.get(self.active_tab_index).map_or(1, |t| t.id);
                        match reserve_non_colliding_project_path(tab_id, self.tabs.len() <= 1) {
                            Ok((p, reserved_id)) => (p, Some(reserved_id)),
                            Err(e) => {
                                self.status_message = format!(
                                    "{}: {e}",
                                    loc.pick("保存工程失败", "Save project failed")
                                );
                                return;
                            }
                        }
                    }
                };
                self.save_project_to_path(&target, owned_empty_reservation);
            }
            StudioAction::SaveProjectAs(path) => {
                self.last_save_succeeded = false;
                self.save_project_to_path(&path, None);
            }
            StudioAction::SaveTabProject {
                tab_id,
                expected_generation,
            } => {
                self.save_tab_project_by_id(
                    tab_id,
                    expected_generation,
                    None,
                    viewport_w,
                    viewport_h,
                );
            }
            StudioAction::SaveTabProjectAs {
                tab_id,
                expected_generation,
                path,
            } => {
                self.save_tab_project_by_id(
                    tab_id,
                    expected_generation,
                    Some(&path),
                    viewport_w,
                    viewport_h,
                );
            }
            StudioAction::LoadProject => {
                self.load_project_from_path(Path::new(DEFAULT_PROJECT_PATH));
            }
            StudioAction::LoadProjectFrom(path) => {
                self.load_project_from_path(&path);
            }
            StudioAction::LoadProjectFromStaged {
                display_path,
                staged_path,
            } => {
                self.load_project_from_staged_path(&display_path, &staged_path);
            }
            StudioAction::ExportPsd => {
                self.export_psd_to_path_action(Path::new(DEFAULT_PSD_PATH));
            }
            StudioAction::ExportPsdTo(path) => {
                self.export_psd_to_path_action(&path);
            }
            StudioAction::ImportPsd => {
                self.import_psd_from_paths_action(
                    Path::new(DEFAULT_PSD_PATH),
                    Path::new(DEFAULT_PSD_PATH),
                    true,
                    viewport_w,
                    viewport_h,
                );
            }
            StudioAction::ImportPsdFrom(path) => {
                self.import_psd_from_paths_action(&path, &path, true, viewport_w, viewport_h);
            }
            StudioAction::ImportSai2From(path) => {
                self.import_sai2_from_paths_action(&path, &path, true, viewport_w, viewport_h);
            }
            StudioAction::ExportPngTo(path) => {
                self.export_png_to_path(&path);
            }
            StudioAction::ExportJpegTo(path) => {
                self.export_jpeg_to_path(&path);
            }
            StudioAction::ImportImageAsLayer(path) => {
                self.import_image_as_layer(&path);
            }
            StudioAction::NewDocumentTab { width, height } => {
                self.last_stroke_end_doc = None;
                self.new_document_tab(width, height, viewport_w, viewport_h);
            }
            StudioAction::SwitchDocumentTab(idx) => {
                self.last_stroke_end_doc = None;
                self.switch_document_tab(idx);
            }
            StudioAction::CloseDocumentTab(idx) => {
                if self.tabs.get(idx).map(|t| t.id) == self.pending_close_tab_id {
                    self.pending_close_tab_id = None;
                }
                self.close_document_tab(idx);
            }
            StudioAction::RequestCloseDocumentTab(idx) => {
                if self.tabs.len() <= 1 || idx >= self.tabs.len() {
                    return;
                }
                let dirty = if idx == self.active_tab_index {
                    self.has_unsaved_changes()
                } else {
                    self.tabs[idx].store.head_commit_id("main").ok()
                        != self.tabs[idx].last_saved_commit_id
                };
                if dirty {
                    self.pending_close_tab_id = Some(self.tabs[idx].id);
                } else {
                    self.close_document_tab(idx);
                }
            }
            StudioAction::ConfirmCloseTabDiscard => {
                if let Some(tab_id) = self.pending_close_tab_id.take() {
                    if let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) {
                        self.close_document_tab(idx);
                    }
                }
            }
            StudioAction::SaveAndCloseTab => {
                if let Some(tab_id) = self.pending_close_tab_id.take() {
                    if let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) {
                        if idx != self.active_tab_index {
                            self.switch_document_tab(idx);
                        }
                        let (target, owned_empty_reservation) =
                            match self.current_project_path.clone() {
                                Some(p) => (p, None),
                                None => {
                                    match reserve_non_colliding_project_path(
                                        tab_id,
                                        self.tabs.len() <= 1,
                                    ) {
                                        Ok((p, reserved_id)) => (p, Some(reserved_id)),
                                        Err(e) => {
                                            self.status_message = format!(
                                                "{}: {e}",
                                                loc.pick("保存工程失败", "Save project failed")
                                            );
                                            return;
                                        }
                                    }
                                }
                            };
                        self.save_project_to_path(&target, owned_empty_reservation);
                        if !self.has_unsaved_changes() {
                            self.close_document_tab(self.active_tab_index);
                        }
                    }
                }
            }
            StudioAction::CancelCloseTab => {
                self.pending_close_tab_id = None;
            }
            StudioAction::NewCanvas { width, height } => {
                self.reset_to_new_canvas(width, height, viewport_w, viewport_h);
            }
            StudioAction::ResizeCanvas {
                width,
                height,
                anchor_center,
            } => {
                self.resize_canvas_document(width, height, anchor_center);
            }
            StudioAction::RescaleImage { width, height } => {
                self.rescale_image_document(width, height);
            }
            StudioAction::CropToSelection => {
                self.crop_canvas_to_selection();
            }
            StudioAction::FlipCanvasDocumentHorizontal => {
                self.flip_canvas_document(true);
            }
            StudioAction::FlipCanvasDocumentVertical => {
                self.flip_canvas_document(false);
            }
            StudioAction::RotateCanvasDocument90Cw => {
                self.rotate_canvas_document_90_cw();
            }
            StudioAction::SetSelectionOp(op) => {
                self.selection_op = op;
            }
            StudioAction::SelectAll => {
                self.selection = SelectionMask::select_all(self.canvas_w, self.canvas_h);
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
            StudioAction::BeginFreeTransform => {
                self.commit_text_edit();
                self.begin_free_transform();
            }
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
                    ft.sync_corners_from_affine();
                    self.sync_free_transform_overlay();
                }
            }
            StudioAction::TransformScaleBy(factor) => {
                if let Some(ft) = &mut self.free_transform {
                    ft.scale_x = (ft.scale_x * factor).clamp(0.1, 8.0);
                    ft.scale_y = (ft.scale_y * factor).clamp(0.1, 8.0);
                    ft.sync_corners_from_affine();
                    self.sync_free_transform_overlay();
                }
            }
            StudioAction::SetTransformMode(mode) => {
                if let Some(ft) = &mut self.free_transform {
                    if ft.mode != mode {
                        if mode == TransformMode::PerspectiveDeform {
                            ft.sync_corners_from_affine();
                        } else if mode == TransformMode::MeshWarp {
                            ft.sync_corners_from_affine();
                            ft.init_mesh_from_corners();
                        }
                        ft.mode = mode;
                        self.sync_free_transform_overlay();
                    }
                }
            }
            StudioAction::SetTransformCorner { index, pos } => {
                if let Some(ft) = &mut self.free_transform {
                    if index < 4 {
                        ft.mode = TransformMode::PerspectiveDeform;
                        ft.corners[index] = pos;
                        ft.recompute_homography();
                        self.sync_free_transform_overlay();
                    }
                }
            }
            StudioAction::FlipTransformHorizontal => {
                if let Some(ft) = &mut self.free_transform {
                    if ft.mode == TransformMode::PerspectiveDeform {
                        ft.corners.swap(0, 1);
                        ft.corners.swap(3, 2);
                        ft.recompute_homography();
                    } else {
                        ft.scale_x = -ft.scale_x;
                        ft.sync_corners_from_affine();
                    }
                    self.sync_free_transform_overlay();
                }
            }
            StudioAction::FlipTransformVertical => {
                if let Some(ft) = &mut self.free_transform {
                    if ft.mode == TransformMode::PerspectiveDeform {
                        ft.corners.swap(0, 3);
                        ft.corners.swap(1, 2);
                        ft.recompute_homography();
                    } else {
                        ft.scale_y = -ft.scale_y;
                        ft.sync_corners_from_affine();
                    }
                    self.sync_free_transform_overlay();
                }
            }
            StudioAction::ApplyHueSaturation {
                hue_deg,
                sat_delta,
                light_delta,
            } => {
                let cw = self.canvas_w;
                let ch = self.canvas_h;
                let sel = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.apply_raster_filter(
                    loc.pick("色相/饱和度", "Hue / Saturation"),
                    |tiles, pool| {
                        apply_hue_saturation(
                            tiles,
                            pool,
                            (cw, ch),
                            sel.as_ref(),
                            hue_deg,
                            sat_delta,
                            light_delta,
                        )
                    },
                );
            }
            StudioAction::PreviewHueSaturation {
                hue_deg,
                sat_delta,
                light_delta,
            } => {
                if self.try_queue_gpu_filter_preview(GpuFilterSpec::hue_saturation(
                    hue_deg,
                    sat_delta,
                    light_delta,
                )) {
                    return;
                }
                let cw = self.canvas_w;
                let ch = self.canvas_h;
                let sel = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.preview_raster_filter(|tiles, pool| {
                    apply_hue_saturation(
                        tiles,
                        pool,
                        (cw, ch),
                        sel.as_ref(),
                        hue_deg,
                        sat_delta,
                        light_delta,
                    )
                });
            }
            StudioAction::ApplyBrightnessContrast {
                brightness,
                contrast,
            } => {
                let cw = self.canvas_w;
                let ch = self.canvas_h;
                let sel = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.apply_raster_filter(
                    loc.pick("亮度/对比度", "Brightness / Contrast"),
                    |tiles, pool| {
                        apply_brightness_contrast(
                            tiles,
                            pool,
                            (cw, ch),
                            sel.as_ref(),
                            brightness,
                            contrast,
                        )
                    },
                );
            }
            StudioAction::PreviewBrightnessContrast {
                brightness,
                contrast,
            } => {
                if self.try_queue_gpu_filter_preview(GpuFilterSpec::brightness_contrast(
                    brightness, contrast,
                )) {
                    return;
                }
                let cw = self.canvas_w;
                let ch = self.canvas_h;
                let sel = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.preview_raster_filter(|tiles, pool| {
                    apply_brightness_contrast(
                        tiles,
                        pool,
                        (cw, ch),
                        sel.as_ref(),
                        brightness,
                        contrast,
                    )
                });
            }
            StudioAction::ApplyLevels {
                black,
                gamma,
                white,
            } => {
                let cw = self.canvas_w;
                let ch = self.canvas_h;
                let sel = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.apply_raster_filter(loc.pick("色阶", "Levels"), |tiles, pool| {
                    apply_levels(tiles, pool, (cw, ch), sel.as_ref(), black, gamma, white)
                });
            }
            StudioAction::PreviewLevels {
                black,
                gamma,
                white,
            } => {
                if self.try_queue_gpu_filter_preview(GpuFilterSpec::levels(black, gamma, white)) {
                    return;
                }
                let cw = self.canvas_w;
                let ch = self.canvas_h;
                let sel = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.preview_raster_filter(|tiles, pool| {
                    apply_levels(tiles, pool, (cw, ch), sel.as_ref(), black, gamma, white)
                });
            }
            StudioAction::ApplyGaussianBlur(radius_px) => {
                let cw = self.canvas_w;
                let ch = self.canvas_h;
                let sel = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.apply_raster_filter(
                    loc.pick("高斯模糊", "Gaussian Blur"),
                    |tiles, pool| {
                        apply_gaussian_blur(tiles, pool, (cw, ch), sel.as_ref(), radius_px)
                    },
                );
            }
            StudioAction::PreviewGaussianBlur(radius_px) => {
                if self.try_queue_gpu_filter_preview(GpuFilterSpec::gaussian_blur(radius_px)) {
                    return;
                }
                let cw = self.canvas_w;
                let ch = self.canvas_h;
                let sel = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.preview_raster_filter(|tiles, pool| {
                    apply_gaussian_blur(tiles, pool, (cw, ch), sel.as_ref(), radius_px)
                });
            }
            StudioAction::ApplyOutlineStroke { width_px, color } => {
                let cw = self.canvas_w;
                let ch = self.canvas_h;
                let sel = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.apply_raster_filter(loc.pick("图层描边", "Outline"), |tiles, pool| {
                    apply_outline_stroke(tiles, pool, (cw, ch), sel.as_ref(), width_px, color)
                });
            }
            StudioAction::PreviewOutlineStroke { width_px, color } => {
                if self.try_queue_gpu_filter_preview(GpuFilterSpec::outline_stroke(width_px, color))
                {
                    return;
                }
                let cw = self.canvas_w;
                let ch = self.canvas_h;
                let sel = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.preview_raster_filter(|tiles, pool| {
                    apply_outline_stroke(tiles, pool, (cw, ch), sel.as_ref(), width_px, color)
                });
            }
            StudioAction::ApplyInvertColors => {
                let cw = self.canvas_w;
                let ch = self.canvas_h;
                let sel = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.apply_raster_filter(loc.pick("反相", "Invert Colors"), |tiles, pool| {
                    apply_invert_colors(tiles, pool, (cw, ch), sel.as_ref())
                });
            }
            StudioAction::PreviewInvertColors => {
                if self.try_queue_gpu_filter_preview(GpuFilterSpec::invert_colors()) {
                    return;
                }
                let cw = self.canvas_w;
                let ch = self.canvas_h;
                let sel = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.preview_raster_filter(|tiles, pool| {
                    apply_invert_colors(tiles, pool, (cw, ch), sel.as_ref())
                });
            }
            StudioAction::ApplyDropShadow {
                offset_x,
                offset_y,
                blur_radius,
                color,
            } => {
                let cw = self.canvas_w;
                let ch = self.canvas_h;
                let sel = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.apply_raster_filter(loc.pick("投影", "Drop Shadow"), |tiles, pool| {
                    apply_drop_shadow(
                        tiles,
                        pool,
                        (cw, ch),
                        sel.as_ref(),
                        offset_x,
                        offset_y,
                        blur_radius,
                        color,
                    )
                });
            }
            StudioAction::PreviewDropShadow {
                offset_x,
                offset_y,
                blur_radius,
                color,
            } => {
                if self.try_queue_gpu_filter_preview(GpuFilterSpec::drop_shadow(
                    offset_x,
                    offset_y,
                    blur_radius,
                    color,
                )) {
                    return;
                }
                let cw = self.canvas_w;
                let ch = self.canvas_h;
                let sel = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.preview_raster_filter(|tiles, pool| {
                    apply_drop_shadow(
                        tiles,
                        pool,
                        (cw, ch),
                        sel.as_ref(),
                        offset_x,
                        offset_y,
                        blur_radius,
                        color,
                    )
                });
            }
            StudioAction::ApplyFilmGrain {
                amount,
                monochrome,
                seed,
            } => {
                let cw = self.canvas_w;
                let ch = self.canvas_h;
                let sel = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.apply_raster_filter(loc.pick("纸纹噪点", "Film Grain"), |tiles, pool| {
                    apply_film_grain(
                        tiles,
                        pool,
                        (cw, ch),
                        sel.as_ref(),
                        amount,
                        monochrome,
                        seed,
                    )
                });
            }
            StudioAction::PreviewFilmGrain {
                amount,
                monochrome,
                seed,
            } => {
                if self.try_queue_gpu_filter_preview(GpuFilterSpec::film_grain(
                    amount, monochrome, seed,
                )) {
                    return;
                }
                let cw = self.canvas_w;
                let ch = self.canvas_h;
                let sel = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.preview_raster_filter(|tiles, pool| {
                    apply_film_grain(
                        tiles,
                        pool,
                        (cw, ch),
                        sel.as_ref(),
                        amount,
                        monochrome,
                        seed,
                    )
                });
            }
            StudioAction::ApplyChromaticAberration { shift_px, radial } => {
                let cw = self.canvas_w;
                let ch = self.canvas_h;
                let sel = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.apply_raster_filter(
                    loc.pick("色散", "Chromatic Aberration"),
                    |tiles, pool| {
                        apply_chromatic_aberration(
                            tiles,
                            pool,
                            (cw, ch),
                            sel.as_ref(),
                            shift_px,
                            radial,
                        )
                    },
                );
            }
            StudioAction::PreviewChromaticAberration { shift_px, radial } => {
                if self.try_queue_gpu_filter_preview(GpuFilterSpec::chromatic_aberration(
                    shift_px, radial,
                )) {
                    return;
                }
                let cw = self.canvas_w;
                let ch = self.canvas_h;
                let sel = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.preview_raster_filter(|tiles, pool| {
                    apply_chromatic_aberration(
                        tiles,
                        pool,
                        (cw, ch),
                        sel.as_ref(),
                        shift_px,
                        radial,
                    )
                });
            }
            StudioAction::ApplyHalftoneDots {
                cell_size,
                contrast,
                angle_deg,
            } => {
                let cw = self.canvas_w;
                let ch = self.canvas_h;
                let sel = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.apply_raster_filter(
                    loc.pick("半调网点", "Halftone Dots"),
                    |tiles, pool| {
                        apply_halftone_dots(
                            tiles,
                            pool,
                            (cw, ch),
                            sel.as_ref(),
                            cell_size,
                            contrast,
                            angle_deg,
                        )
                    },
                );
            }
            StudioAction::PreviewHalftoneDots {
                cell_size,
                contrast,
                angle_deg,
            } => {
                if self.try_queue_gpu_filter_preview(GpuFilterSpec::halftone_dots(
                    cell_size, contrast, angle_deg,
                )) {
                    return;
                }
                let cw = self.canvas_w;
                let ch = self.canvas_h;
                let sel = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.preview_raster_filter(|tiles, pool| {
                    apply_halftone_dots(
                        tiles,
                        pool,
                        (cw, ch),
                        sel.as_ref(),
                        cell_size,
                        contrast,
                        angle_deg,
                    )
                });
            }
            StudioAction::ClearFilterPreview => {
                self.clear_filter_preview();
            }
            StudioAction::SetRulerMode(mode) => {
                self.ruler.mode = mode;
            }
            StudioAction::SetRulerOrigin(origin) => {
                self.ruler.origin = origin;
            }
            StudioAction::SetRulerAngleDeg(deg) => {
                self.ruler.angle_rad = deg.to_radians();
            }
            StudioAction::SetRulerRadii { rx, ry } => {
                self.ruler.radius_x = rx.clamp(16.0, 4096.0);
                self.ruler.radius_y = ry.clamp(16.0, 4096.0);
            }
            StudioAction::SetRulerVanishingPoints { vp_a, vp_b } => {
                self.ruler.vanishing_point_a = vp_a;
                self.ruler.vanishing_point_b = vp_b;
            }
            StudioAction::SetSymmetryMode(mode) => {
                self.symmetry.mode = mode;
                self.symmetry.axis_x = self.canvas_w as f32 * 0.5;
                self.symmetry.axis_y = self.canvas_h as f32 * 0.5;
            }
            StudioAction::SetSymmetryAxis(axis) => {
                self.symmetry.axis_x = axis[0];
                self.symmetry.axis_y = axis[1];
            }
            StudioAction::SetSymmetryRadialCount(cnt) => {
                self.symmetry.radial_count = cnt.clamp(2, 16);
            }
            StudioAction::SetKeymapPreset(preset) => {
                self.keymap = KeymapRegistry::from_preset(preset);
                self.record_keymap_in_library();
                self.persist_sync_domain(SyncDomain::Keymap, None);
                self.status_message = format!(
                    "{}: {}",
                    loc.pick("已切换快捷键方案", "Keymap preset"),
                    keymap_preset_label(loc, preset)
                );
                self.save_user_preferences_if_loaded();
            }
            StudioAction::RebindKeyCommand { command, chord } => {
                let displaced = self.keymap.rebind(command, chord);
                self.record_keymap_in_library();
                self.persist_sync_domain(SyncDomain::Keymap, None);
                let cmd_lbl = key_command_label(loc, command);
                let key_lbl = chord.display_label();
                self.status_message = match displaced {
                    Some(prev) => format!(
                        "{}: {cmd_lbl} -> {key_lbl} ({} {})",
                        loc.pick("快捷键已更新", "Shortcut updated"),
                        loc.pick("已替换原命令", "replaced"),
                        key_command_label(loc, prev),
                    ),
                    None => format!(
                        "{}: {cmd_lbl} -> {key_lbl}",
                        loc.pick("快捷键已更新", "Shortcut updated")
                    ),
                };
                self.save_user_preferences_if_loaded();
            }
            StudioAction::UnbindKeyCommand(command) => {
                self.keymap.unbind(command);
                self.record_keymap_in_library();
                self.persist_sync_domain(SyncDomain::Keymap, None);
                self.status_message = format!(
                    "{}: {}",
                    loc.pick("已清除快捷键", "Cleared shortcut"),
                    key_command_label(loc, command)
                );
                self.save_user_preferences_if_loaded();
            }
            StudioAction::ResetKeyCommand(command) => {
                self.keymap.reset_command(command);
                self.record_keymap_in_library();
                self.persist_sync_domain(SyncDomain::Keymap, None);
                self.status_message = format!(
                    "{}: {}",
                    loc.pick("已恢复默认快捷键", "Reset shortcut"),
                    key_command_label(loc, command)
                );
                self.save_user_preferences_if_loaded();
            }
            StudioAction::ResetKeymapToPreset => {
                self.keymap.reset_all();
                self.record_keymap_in_library();
                self.persist_sync_domain(SyncDomain::Keymap, None);
                self.status_message = loc
                    .pick(
                        "已恢复当前方案全部默认快捷键",
                        "Restored all default shortcuts for current preset",
                    )
                    .to_owned();
                self.save_user_preferences_if_loaded();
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
                    let next_tool = match tool_id {
                        "watercolor" => ActiveTool::Watercolor,
                        "pencil" => ActiveTool::Pencil,
                        "marker" => ActiveTool::Marker,
                        "airbrush" => ActiveTool::Airbrush,
                        _ => ActiveTool::Pen,
                    };
                    if next_tool != self.tool {
                        let tex = self.brush_texture;
                        let tex_s = self.brush_texture_strength;
                        let dil = self.watercolor_dilution;
                        let per = self.watercolor_persistence;
                        self.save_active_tool_profile();
                        self.tool = next_tool;
                        self.load_tool_profile(next_tool);
                        self.brush_texture = tex;
                        self.brush_texture_strength = tex_s;
                        self.watercolor_dilution = dil;
                        self.watercolor_persistence = per;
                    }
                    self.save_active_tool_profile();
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
                        let zh = matches!(loc, Locale::ZhCn);
                        self.status_message = format!(
                            "{} {} [{}] ({} {}, {:.1} KB)",
                            loc.pick("已导出 30s 延时视频", "Exported 30s timelapse"),
                            rep.output_path.display(),
                            rep.backend.label(zh),
                            rep.frame_count,
                            loc.pick("帧", "frames"),
                            (rep.file_bytes as f64) / 1024.0
                        );
                    }
                    Err(err) => {
                        self.status_message = format!(
                            "{}: {err}",
                            loc.pick("导出延时视频失败", "Timelapse export failed")
                        );
                    }
                }
            }
            StudioAction::ExportTrajectoryMp4 => {
                let out_path = PathBuf::from("saier-trajectory-replay.mp4");
                match self.trajectory.export_trajectory_mp4_with_options(
                    &out_path,
                    self.canvas_w,
                    self.canvas_h,
                    1024,
                    15,
                    30,
                    TrajectoryReplayOptions {
                        paper_rgba: [251, 250, 247, 255],
                        show_cursor: self.replay_show_cursor,
                        include_hover: self.hover_trajectory_enabled,
                        animate_fills: true,
                    },
                ) {
                    Ok(rep) => {
                        let zh = matches!(loc, Locale::ZhCn);
                        self.status_message = format!(
                            "{} {} [{}] ({} {}, {:.1} KB)",
                            loc.pick("已导出逐笔轨迹视频", "Exported trajectory video"),
                            rep.output_path.display(),
                            rep.backend.label(zh),
                            rep.frame_count,
                            loc.pick("帧", "frames"),
                            (rep.file_bytes as f64) / 1024.0
                        );
                    }
                    Err(err) => {
                        self.status_message = format!(
                            "{}: {err}",
                            loc.pick("导出轨迹视频失败", "Trajectory export failed")
                        );
                    }
                }
            }
            StudioAction::ExportTimelapsePngDir(out_dir) => {
                self.start_export_timelapse_png_dir(out_dir);
            }
            StudioAction::ExportTimelapseMp4To { path, target_secs } => {
                self.start_export_timelapse_mp4(path, target_secs);
            }
            StudioAction::ExportTrajectoryMp4To(path) => {
                self.start_export_trajectory_mp4(path);
            }
            StudioAction::InstallFfmpegOnDemand => {
                self.start_install_ffmpeg_on_demand();
            }
            StudioAction::ToggleTimelapseRecording => {
                self.timelapse_enabled = !self.timelapse_enabled;
                self.timelapse.set_enabled(self.timelapse_enabled);
                if !self.timelapse_enabled {
                    self.pending_hover_points.clear();
                    self.last_hover_doc_pos = None;
                }
                self.status_message = if self.timelapse_enabled {
                    loc.pick("已开启绘画过程录制", "Process recording resumed")
                } else {
                    loc.pick("已暂停绘画过程录制", "Process recording paused")
                }
                .to_owned();
            }
            StudioAction::ToggleHoverTrajectory => {
                self.hover_trajectory_enabled = !self.hover_trajectory_enabled;
                if !self.hover_trajectory_enabled {
                    self.pending_hover_points.clear();
                    self.last_hover_doc_pos = None;
                }
                self.status_message = if self.hover_trajectory_enabled {
                    loc.pick(
                        "已开启抬笔移动轨迹录制",
                        "Pen-up cursor travel recording enabled",
                    )
                } else {
                    loc.pick(
                        "已关闭抬笔移动轨迹录制",
                        "Pen-up cursor travel recording disabled",
                    )
                }
                .to_owned();
                if self.replay_mode && self.replay_source == ReplaySource::StrokeTrajectory {
                    self.committed_dirty = true;
                }
            }
            StudioAction::ClearTimelapseRecording => {
                self.timelapse.clear();
                self.trajectory.clear();
                self.pending_hover_points.clear();
                self.last_hover_doc_pos = None;
                self.status_message = loc
                    .pick(
                        "已清空当前文档录制缓存",
                        "Cleared timelapse and trajectory recording",
                    )
                    .to_owned();
                if self.replay_mode {
                    self.committed_dirty = true;
                }
            }
            StudioAction::ToggleReplayMode => {
                self.replay_mode = !self.replay_mode;
                if self.replay_mode {
                    self.replay_progress = 0.0;
                    let has_tl = self.timelapse.frame_count() >= 2;
                    let has_traj = self.trajectory.stats().stroke_count > 0;
                    self.replay_source = if has_tl {
                        ReplaySource::TimelapseFrames
                    } else {
                        ReplaySource::StrokeTrajectory
                    };
                    self.replay_playing = has_tl || has_traj;
                    self.active_popover = ActivePopover::None;
                    self.status_message = match (has_tl, has_traj) {
                        (true, _) => loc
                            .pick(
                                "已进入完整画布延时回放预览",
                                "Full-canvas timelapse replay preview active",
                            )
                            .to_owned(),
                        (false, true) => loc
                            .pick(
                                "已进入逐笔轨迹回放预览",
                                "Stroke trajectory replay preview active",
                            )
                            .to_owned(),
                        (false, false) => loc
                            .pick(
                                "当前暂无可回放帧，请先在画布作画",
                                "No recorded frames yet — draw on canvas first",
                            )
                            .to_owned(),
                    };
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
            StudioAction::SetReplaySource(src) => {
                self.replay_source = src;
                if self.replay_mode {
                    self.committed_dirty = true;
                }
            }
            StudioAction::ToggleReplayShowCursor => {
                self.replay_show_cursor = !self.replay_show_cursor;
                if self.replay_mode && self.replay_source == ReplaySource::StrokeTrajectory {
                    self.committed_dirty = true;
                }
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
                if let Ok(snap) = self.router.store().snapshot("main") {
                    if snap
                        .node(id)
                        .is_some_and(|n| matches!(n.content, NodeContent::Ruler(_)))
                    {
                        self.focused_ruler_layer = Some(id);
                    }
                }
                self.selected_layers.clear();
                self.selected_layers.insert(id);
                self.sync_desktop_trajectory_meta();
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
                if let Ok(snap) = self.router.store().snapshot("main") {
                    if snap
                        .node(id)
                        .is_some_and(|n| matches!(n.content, NodeContent::Ruler(_)))
                    {
                        self.focused_ruler_layer = Some(id);
                    }
                }
                self.selected_layers.clear();
                self.selected_layers.insert(id);
                self.sync_desktop_trajectory_meta();
                self.refresh_layer_thumbnails();
                self.status_message = format!("{} {name}", loc.pick("新建", "Created"));
            }
            StudioAction::CommitActiveVectorCurve => {
                self.commit_active_vector_curve();
            }
            StudioAction::CancelActiveVectorCurve => {
                self.active_vector_curve.clear();
                self.status_message = loc
                    .pick("已取消当前矢量曲线", "Canceled vector curve")
                    .to_owned();
            }
            StudioAction::RasterizeVectorLayer(id) => {
                self.rasterize_vector_layer(id);
            }
            StudioAction::RecolorActiveVectorLayer(col) => {
                self.recolor_active_vector_layer(col);
            }
            StudioAction::SelectVectorStroke {
                stroke_id,
                additive,
            } => {
                self.select_vector_stroke(stroke_id, additive);
            }
            StudioAction::ClearVectorStrokeSelection => {
                self.selected_vector_strokes.clear();
                self.selected_vector_anchor = None;
            }
            StudioAction::SetSelectedVectorStrokesWidth(width) => {
                self.set_selected_vector_strokes_width(width);
            }
            StudioAction::SetSelectedVectorStrokesColor(color) => {
                self.set_selected_vector_strokes_color(color);
            }
            StudioAction::SetSelectedVectorStrokesBrushPreset(preset_id) => {
                self.set_selected_vector_strokes_preset(preset_id);
            }
            StudioAction::ToggleSelectedVectorAnchorCorner => {
                self.toggle_selected_vector_anchor_corner();
            }
            StudioAction::SplitSelectedVectorStroke => {
                self.split_selected_vector_stroke();
            }
            StudioAction::JoinSelectedVectorStrokes => {
                self.join_selected_vector_strokes();
            }
            StudioAction::TransformSelectedVectorStrokes {
                dx,
                dy,
                scale_x,
                scale_y,
                rotation_rad,
            } => {
                self.transform_selected_vector_strokes(dx, dy, scale_x, scale_y, rotation_rad);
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
                if let Ok(snap) = self.router.store().snapshot("main") {
                    if snap
                        .node(id)
                        .is_some_and(|n| matches!(n.content, NodeContent::Ruler(_)))
                    {
                        self.focused_ruler_layer = Some(id);
                    }
                }
                self.selected_layers.clear();
                self.selected_layers.insert(id);
                self.sync_desktop_trajectory_meta();
                self.refresh_layer_thumbnails();
                self.status_message = format!("{} {name}", loc.pick("新建", "Created"));
            }
            StudioAction::AddAdjustmentLayer(spec) => {
                let id = self.router.store_mut().alloc_node_id();
                let name = format!("{} {}", loc.pick("调整图层", "Adjustment"), id.0);
                let _ = self.router.store_mut().commit(
                    "main",
                    loc.pick("新建调整图层", "New Adjustment Layer"),
                    AuthorKind::Human,
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id,
                        parent: NodeId(0),
                        index: None,
                        name: name.clone(),
                        kind: NodeKind::Adjustment(spec),
                        semantic: SemanticMeta::default(),
                    }),
                );
                self.active_layer = id;
                self.selected_layers.clear();
                self.selected_layers.insert(id);
                self.committed_dirty = true;
                self.refresh_layer_thumbnails();
                self.status_message = format!("{} {name}", loc.pick("新建", "Created"));
            }
            StudioAction::UpdateAdjustmentLayer { id, spec } => {
                if self
                    .router
                    .store_mut()
                    .commit(
                        "main",
                        loc.pick("调整图层参数", "Update Adjustment Layer"),
                        AuthorKind::Human,
                        KernelCommand::MutateSceneTree(TreeOp::SetAdjustmentSpec {
                            node_id: id,
                            spec,
                        }),
                    )
                    .is_ok()
                {
                    self.committed_dirty = true;
                }
            }
            StudioAction::AddTextLayer(spec) => {
                let _ = self.add_text_layer(spec);
            }
            StudioAction::UpdateTextLayer { id, spec } => {
                self.update_text_layer(id, spec);
            }
            StudioAction::RasterizeTextLayer(id) => {
                if self.text_edit.as_ref().is_some_and(|te| te.layer_id == id) {
                    self.commit_text_edit();
                }
                self.rasterize_text_layer(id);
            }
            StudioAction::BeginTextEdit(id) => {
                self.begin_text_edit(id, false, false, None);
            }
            StudioAction::CommitTextEdit => {
                self.commit_text_edit();
            }
            StudioAction::CancelTextEdit => {
                self.cancel_text_edit();
            }
            StudioAction::TextEditInsert(text) => {
                if let Some(te) = &mut self.text_edit {
                    te.insert_text(&text);
                    self.rebuild_text_edit_preview();
                }
            }
            StudioAction::TextEditPreedit {
                text,
                start,
                length,
            } => {
                if let Some(te) = &mut self.text_edit {
                    te.set_preedit(text, start, length);
                    self.rebuild_text_edit_preview();
                }
            }
            StudioAction::TextEditKey(key_action) => {
                if let Some(mut te) = self.text_edit.take() {
                    let (_, _, _, layout) = te.display_layout();
                    let changed = te.handle_key(key_action, &layout);
                    self.text_edit = Some(te);
                    if changed {
                        self.rebuild_text_edit_preview();
                    }
                }
            }
            StudioAction::UpdateActiveTextEditSpec(spec) => {
                if let Some(te) = &mut self.text_edit {
                    let len = spec.text.len();
                    te.working_spec = spec;
                    te.caret = te.caret.min(len);
                    te.anchor = te.anchor.min(len);
                    te.preedit = None;
                    self.rebuild_text_edit_preview();
                }
            }
            StudioAction::AddRulerLayer(kind) => {
                self.add_ruler_layer(kind);
            }
            StudioAction::FocusRulerLayer(id) => {
                let prev_focus = self.focused_ruler_layer();
                if let Ok(snap) = self.router.store().snapshot("main") {
                    let mut entries = Vec::new();
                    self.collect_visible_ruler_entries(&snap, snap.root_id, true, &mut entries);
                    if !entries.iter().any(|(eid, vis, _, _)| *eid == id && *vis) {
                        self.status_message = loc
                            .pick("尺规图层已隐藏", "Ruler layer is hidden")
                            .to_owned();
                    } else if let Some(node) = snap.node(id) {
                        let name = node.name.clone();
                        if prev_focus != Some(id) {
                            self.commit_ruler_focus_only(prev_focus, id);
                        }
                        self.status_message =
                            format!("{}: {}", loc.pick("已聚焦尺规", "Focused ruler"), name);
                    }
                }
            }
            StudioAction::PreviewRulerLayer { id, spec } => {
                if let Ok(snap) = self.router.store().snapshot("main") {
                    if snap
                        .node(id)
                        .is_some_and(|n| !n.locked && matches!(n.content, NodeContent::Ruler(_)))
                    {
                        self.ruler_preview = Some((id, spec));
                    }
                }
            }
            StudioAction::UpdateRulerLayer { id, spec } => {
                self.ruler_preview = None;
                self.update_ruler_layer(id, spec);
            }
            StudioAction::SetStylusBackend(pref) => {
                self.stylus_backend = pref;
                self.stylus_runtime_info.requested_pref = pref;
                crate::stylus_backend::apply_sdl_stylus_hints(pref);
                self.save_user_preferences_if_loaded();
                self.status_message = format!(
                    "{}: {:?}",
                    loc.pick("数位笔驱动已设为", "Stylus backend set to"),
                    pref
                );
            }
            StudioAction::MoveLayerIntoGroup { layer_id, group_id } => {
                self.move_layer_into_group(layer_id, group_id);
            }
            StudioAction::MoveLayerOutOfGroup(id) => {
                self.move_layer_out_of_group(id);
            }
            StudioAction::ToggleGroupCollapsed(id) => {
                if !self.collapsed_groups.remove(&id) {
                    self.collapsed_groups.insert(id);
                }
            }
            StudioAction::AddLayerMask(id) => self.add_layer_mask(id),
            StudioAction::DeleteLayerMask(id) => self.delete_layer_mask(id),
            StudioAction::ToggleLayerMaskEnabled(id) => self.toggle_layer_mask_enabled(id),
            StudioAction::ToggleEditLayerMask(id) => {
                let has_mask = self
                    .router
                    .store()
                    .snapshot("main")
                    .ok()
                    .and_then(|s| s.node(id).map(|n| n.mask_tiles.is_some()))
                    .unwrap_or(false);
                if has_mask {
                    if self.editing_mask_layer == Some(id) {
                        self.editing_mask_layer = None;
                    } else {
                        self.editing_mask_layer = Some(id);
                        self.active_layer = id;
                    }
                }
            }
            StudioAction::SetLayerWatercolorFringe { id, fringe } => {
                self.commit_layer_patch(
                    id,
                    NodePropsPatch {
                        watercolor_fringe: Some(fringe.clamp(0.0, 1.0)),
                        ..Default::default()
                    },
                );
            }
            StudioAction::AddUserSwatch(c) => {
                let c = [
                    c[0].clamp(0.0, 1.0),
                    c[1].clamp(0.0, 1.0),
                    c[2].clamp(0.0, 1.0),
                    1.0,
                ];
                if !self.user_swatches.iter().any(|s| {
                    (s[0] - c[0]).abs() < 0.01
                        && (s[1] - c[1]).abs() < 0.01
                        && (s[2] - c[2]).abs() < 0.01
                }) {
                    self.user_swatches.push(c);
                    let stamp = self.lww_clock.tick();
                    let sk = swatch_rgba_key(c);
                    self.library_state.record_swatch_upsert(c, stamp);
                    self.persist_sync_domain(SyncDomain::Swatches, Some(&sk));
                    self.save_user_preferences_if_loaded();
                }
            }
            StudioAction::RemoveUserSwatch(idx) => {
                if idx < self.user_swatches.len() {
                    let removed = self.user_swatches.remove(idx);
                    let stamp = self.lww_clock.tick();
                    let sk = swatch_rgba_key(removed);
                    self.library_state.record_swatch_delete(removed, stamp);
                    self.persist_sync_domain(SyncDomain::Swatches, Some(&sk));
                    self.save_user_preferences_if_loaded();
                }
            }
            StudioAction::DeleteLayer(id) => self.delete_layer(id),
            StudioAction::MoveLayerUp(id) => self.move_layer(id, true),
            StudioAction::MoveLayerDown(id) => self.move_layer(id, false),
            StudioAction::ClearLayer(id) => {
                self.last_stroke_end_doc = None;
                self.clear_layer(id);
            }
            StudioAction::MergeLayerDown(id) => self.merge_layer_down(id),
            StudioAction::SelectLayer(id) => {
                self.clear_filter_preview();
                self.last_stroke_end_doc = None;
                if self.active_layer != id {
                    self.selected_vector_strokes.clear();
                    self.selected_vector_anchor = None;
                }
                self.active_layer = id;
                if let Ok(snap) = self.router.store().snapshot("main") {
                    if snap
                        .node(id)
                        .is_some_and(|n| matches!(n.content, NodeContent::Ruler(_)))
                    {
                        self.focused_ruler_layer = Some(id);
                    }
                }
                self.selected_layers.clear();
                self.selected_layers.insert(id);
            }
            StudioAction::SelectLayerMulti {
                id,
                additive,
                range,
            } => {
                self.select_layer_multi(id, additive, range);
            }
            StudioAction::SetSelectedLayersVisible(visible) => {
                if let Ok(snap) = self.router.store().snapshot("main") {
                    let ids: Vec<NodeId> = self
                        .selected_layers
                        .iter()
                        .copied()
                        .filter(|id| *id != snap.root_id && snap.node(*id).is_some())
                        .collect();
                    if !ids.is_empty() {
                        let cmds: Vec<KernelCommand> = ids
                            .into_iter()
                            .map(|id| {
                                KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                                    node_id: id,
                                    patch: NodePropsPatch {
                                        visible: Some(visible),
                                        ..Default::default()
                                    },
                                })
                            })
                            .collect();
                        let _ = self.router.store_mut().commit(
                            "main",
                            loc.pick("批量切换可见性", "Set Layers Visible"),
                            AuthorKind::Human,
                            KernelCommand::Transaction {
                                label: "Set Layers Visible".to_owned(),
                                author: AuthorKind::Human,
                                commands: cmds,
                            },
                        );
                        self.committed_dirty = true;
                    }
                }
            }
            StudioAction::SetSelectedLayersLocked(locked) => {
                if let Ok(snap) = self.router.store().snapshot("main") {
                    let ids: Vec<NodeId> = self
                        .selected_layers
                        .iter()
                        .copied()
                        .filter(|id| *id != snap.root_id && snap.node(*id).is_some())
                        .collect();
                    if !ids.is_empty() {
                        let cmds: Vec<KernelCommand> = ids
                            .into_iter()
                            .map(|id| {
                                KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                                    node_id: id,
                                    patch: NodePropsPatch {
                                        locked: Some(locked),
                                        ..Default::default()
                                    },
                                })
                            })
                            .collect();
                        let _ = self.router.store_mut().commit(
                            "main",
                            loc.pick("批量切换锁定", "Set Layers Locked"),
                            AuthorKind::Human,
                            KernelCommand::Transaction {
                                label: "Set Layers Locked".to_owned(),
                                author: AuthorKind::Human,
                                commands: cmds,
                            },
                        );
                        self.committed_dirty = true;
                    }
                }
            }
            StudioAction::DeleteSelectedLayers => {
                if let Ok(snap) = self.router.store().snapshot("main") {
                    let ids: Vec<NodeId> = self
                        .selected_layers
                        .iter()
                        .copied()
                        .filter(|id| *id != snap.root_id && snap.node(*id).is_some())
                        .collect();
                    for id in ids {
                        self.delete_layer(id);
                    }
                }
                self.selected_layers.clear();
                self.selected_layers.insert(self.active_layer);
            }
            StudioAction::GroupSelectedLayers => {
                self.group_selected_layers();
            }
            StudioAction::SetLayerVisible(id, visible) => {
                self.commit_layer_patch(
                    id,
                    NodePropsPatch {
                        visible: Some(visible),
                        ..Default::default()
                    },
                );
            }
            StudioAction::SetLayerLocked(id, locked) => {
                self.commit_layer_patch(
                    id,
                    NodePropsPatch {
                        locked: Some(locked),
                        ..Default::default()
                    },
                );
            }
            StudioAction::SetLayerSelectionSource(id, selection_source) => {
                if selection_source {
                    let is_pixel_layer = self
                        .router
                        .store()
                        .snapshot("main")
                        .ok()
                        .and_then(|s| s.node(id).map(|n| n.tiles().is_some()))
                        .unwrap_or(false);
                    if !is_pixel_layer {
                        self.status_message = loc
                            .pick(
                                "仅包含像素或矢量的图层可设为参照图层",
                                "Only pixel or vector layers can be selection sources",
                            )
                            .to_owned();
                        return;
                    }
                }
                self.commit_layer_patch(
                    id,
                    NodePropsPatch {
                        selection_source: Some(selection_source),
                        ..Default::default()
                    },
                );
            }
            StudioAction::SetLayerPaperTexture { id, texture } => {
                self.commit_layer_patch(
                    id,
                    NodePropsPatch {
                        paper_texture: Some(texture),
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
                    self.perspective_guide = Some(compute_perspective_guide(
                        &CameraSpec::default(),
                        self.canvas_w,
                        self.canvas_h,
                    ));
                    self.perspective_source_label = "Default Camera".to_owned();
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
            StudioAction::SplitBlenderByDepth(threshold) => {
                self.bridge_depth_split_t = threshold.clamp(0.02, 0.98);
                self.split_blender_by_depth(self.bridge_depth_split_t);
            }
            StudioAction::ApplyPosterGradientMapPreset(preset) => {
                self.apply_poster_gradient_map_preset(&preset);
            }
            StudioAction::RefreshBlenderDetection => {
                self.refresh_blender_detection();
                self.status_message = match &self.blender_install {
                    Some(inst) => format!(
                        "{}: {}",
                        loc.pick("已检测到 Blender", "Detected Blender"),
                        inst.version.as_deref().unwrap_or("OK")
                    ),
                    None => loc
                        .pick("未检测到本地 Blender", "Blender not found locally")
                        .to_owned(),
                };
            }
            StudioAction::InstallBlenderOnDemand => {
                self.start_install_blender_on_demand();
            }
            StudioAction::InstallBlenderBridgeExtension => {
                self.start_install_blender_bridge_extension();
            }
            StudioAction::SetCustomBlenderPath(path) => {
                self.blender_custom_path =
                    path.map(|p| p.trim().to_owned()).filter(|p| !p.is_empty());
                self.refresh_blender_detection();
                self.save_user_preferences();
                self.status_message = match &self.blender_install {
                    Some(inst) => format!(
                        "{}: {}",
                        loc.pick("已绑定 Blender 路径", "Bound Blender path"),
                        inst.executable.display()
                    ),
                    None => loc
                        .pick(
                            "指定路径未找到有效 Blender",
                            "Valid Blender executable not found at path",
                        )
                        .to_owned(),
                };
            }
            StudioAction::LaunchBlenderWithBridge { blend_path } => {
                self.launch_blender_with_bridge(blend_path.as_deref());
            }
            StudioAction::RequestQuit => {
                if self.has_any_unsaved_changes() {
                    self.quit_confirm_open = true;
                } else {
                    self.quit_approved = true;
                }
            }
            StudioAction::ConfirmQuitDiscard => {
                self.quit_confirm_open = false;
                self.quit_approved = true;
                self.remove_owned_autosave_files();
            }
            StudioAction::SaveAndQuit => {
                let original_idx = self.active_tab_index;
                let single_tab = self.tabs.len() <= 1;
                let dirty_indices: Vec<usize> = (0..self.tabs.len())
                    .filter(|&idx| {
                        if idx == self.active_tab_index {
                            self.has_unsaved_changes()
                        } else {
                            self.tabs[idx].store.head_commit_id("main").ok()
                                != self.tabs[idx].last_saved_commit_id
                        }
                    })
                    .collect();
                let mut saved_targets: HashSet<ProjectFileIdentity> = HashSet::new();
                let mut saved_canonical_paths: HashSet<PathBuf> = HashSet::new();
                for idx in dirty_indices {
                    if idx != self.active_tab_index {
                        self.switch_document_tab(idx);
                    }
                    let existing_ok = match self.current_project_path.as_ref() {
                        Some(p) if !is_hard_linked_file(p) => {
                            let ident = canonical_file_identity(p)
                                .unwrap_or_else(|_| ProjectFileIdentity::CanonicalPath(p.clone()));
                            let canon_seen = resolve_canonical_project_path(p)
                                .ok()
                                .is_some_and(|cp| saved_canonical_paths.contains(&cp));
                            !saved_targets.contains(&ident) && !canon_seen
                        }
                        _ => false,
                    };
                    let (target, owned_empty_reservation) = if existing_ok {
                        (self.current_project_path.clone().unwrap(), None)
                    } else {
                        let tab_id = self.tabs.get(self.active_tab_index).map_or(1, |t| t.id);
                        let fallback_res = match self
                            .current_project_path
                            .as_deref()
                            .and_then(Path::parent)
                            .filter(|dir| !dir.as_os_str().is_empty())
                        {
                            Some(dir) => {
                                reserve_non_colliding_project_path_in_dir(dir, tab_id, single_tab)
                            }
                            None => reserve_non_colliding_project_path(tab_id, single_tab),
                        };
                        match fallback_res {
                            Ok((p, reserved_id)) => (p, Some(reserved_id)),
                            Err(e) => {
                                self.status_message = format!(
                                    "{}: {e}",
                                    loc.pick("保存工程失败", "Save project failed")
                                );
                                continue;
                            }
                        }
                    };
                    if let Ok(ident) = canonical_file_identity(&target) {
                        saved_targets.insert(ident);
                    }
                    if let Ok(cp) = resolve_canonical_project_path(&target) {
                        saved_canonical_paths.insert(cp);
                    }
                    if self.save_project_to_path(&target, owned_empty_reservation) {
                        if let Ok(ident) = canonical_file_identity(&target) {
                            saved_targets.insert(ident);
                        }
                    }
                }
                if original_idx < self.tabs.len() && original_idx != self.active_tab_index {
                    self.switch_document_tab(original_idx);
                }
                if !self.has_any_unsaved_changes() {
                    self.quit_confirm_open = false;
                    self.quit_approved = true;
                }
            }
            StudioAction::CancelQuit => {
                self.quit_confirm_open = false;
                self.pending_update_installer_on_quit = None;
            }
            StudioAction::RestoreAutosave => {
                self.restore_autosave_session(viewport_w, viewport_h);
            }
            StudioAction::DiscardAutosave => {
                if let Some(p) = self.autosave_available_path.take() {
                    remove_autosave_bundle(&p);
                    release_claimed_recovery_path(&p);
                }
                if let Some(p) = self.restored_recovery_path.take() {
                    remove_autosave_bundle(&p);
                    release_claimed_recovery_path(&p);
                }
                self.status_message = loc
                    .pick("已丢弃自动恢复文件", "Discarded autosave recovery")
                    .to_owned();
            }
            StudioAction::DiscardOwnedAutosaves => {
                self.remove_owned_autosave_files();
            }
            StudioAction::CheckExternalFileChanges => {
                self.check_external_project_change();
                self.refresh_sync_library_if_changed(false);
            }
            StudioAction::ResolveConflictSaveCopy => {
                self.resolve_conflict_save_copy();
            }
            StudioAction::ResolveConflictReload => {
                self.resolve_conflict_reload();
            }
            StudioAction::ResolveConflictOverwrite => {
                self.resolve_conflict_overwrite();
            }
            StudioAction::DismissExternalConflict => {
                self.external_conflict_path = None;
            }
            StudioAction::SetSyncLibraryDir(dir) => {
                self.set_sync_library_dir_with_persist(dir, true);
            }
            StudioAction::SetSyncLibraryDirWithoutPersist(dir) => {
                self.set_sync_library_dir_with_persist(dir, false);
            }
            StudioAction::SyncLibraryNow => {
                self.refresh_sync_library_if_changed(true);
            }
            StudioAction::RevealSyncLibraryDir => {
                let target = self
                    .sync_library_dir
                    .clone()
                    .unwrap_or_else(default_local_library_dir);
                let _ = std::fs::create_dir_all(&target);
                let _ = reveal_path_in_file_manager(&target);
            }
            StudioAction::DropFile(path) => {
                self.handle_drop_file(&path, viewport_w, viewport_h);
            }
            StudioAction::OpenExternalFile(path) => {
                self.handle_open_external_file(&path, viewport_w, viewport_h);
            }
            StudioAction::CopySelection => self.copy_selection(),
            StudioAction::CutSelection => self.cut_selection(),
            StudioAction::PasteClipboard => self.paste_clipboard(),
            StudioAction::DuplicateLayer(id) => self.duplicate_layer(id),
            StudioAction::RenameLayer { id, name } => self.rename_layer(id, name),
            StudioAction::SetLiquifyMode(mode) => {
                self.liquify_mode = mode;
            }
            StudioAction::SetLiquifyStrength(s) => {
                self.liquify_strength = s.clamp(0.05, 1.0);
            }
            StudioAction::SetTransformMeshPoint { index, pos } => {
                if let Some(ft) = &mut self.free_transform {
                    if index < ft.mesh_points.len() {
                        ft.mode = TransformMode::MeshWarp;
                        ft.mesh_points[index] = pos;
                        ft.recompute_mesh_homographies();
                        self.sync_free_transform_overlay();
                    }
                }
            }
            StudioAction::ApplyToneCurves { rgb, r, g, b } => {
                let cw = self.canvas_w;
                let ch = self.canvas_h;
                let sel = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.apply_raster_filter(loc.pick("色调曲线", "Tone Curves"), |tiles, pool| {
                    apply_tone_curves(tiles, pool, (cw, ch), sel.as_ref(), &rgb, &r, &g, &b)
                });
            }
            StudioAction::PreviewToneCurves { rgb, r, g, b } => {
                let mut luts = Vec::with_capacity(4 * 256);
                luts.extend(build_curve_lut(&rgb));
                luts.extend(build_curve_lut(&r));
                luts.extend(build_curve_lut(&g));
                luts.extend(build_curve_lut(&b));
                if self.try_queue_gpu_filter_preview(GpuFilterSpec::tone_curves(luts)) {
                    return;
                }
                let cw = self.canvas_w;
                let ch = self.canvas_h;
                let sel = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.preview_raster_filter(|tiles, pool| {
                    apply_tone_curves(tiles, pool, (cw, ch), sel.as_ref(), &rgb, &r, &g, &b)
                });
            }
            StudioAction::ToggleReferenceWindow => {
                self.ref_image.visible = !self.ref_image.visible;
            }
            StudioAction::LoadReferenceImage(path) => {
                self.load_reference_image(&path);
            }
            StudioAction::ClearReferenceImage => {
                self.ref_image.path = None;
                self.ref_image.width = 0;
                self.ref_image.height = 0;
                self.ref_image.rgba.clear();
                self.ref_image.revision = self.ref_image.revision.wrapping_add(1);
            }
            StudioAction::ToggleReferenceFlipH => {
                self.ref_image.flip_h = !self.ref_image.flip_h;
                self.ref_image.revision = self.ref_image.revision.wrapping_add(1);
            }
            StudioAction::ToggleReferenceGrayscale => {
                self.ref_image.grayscale = !self.ref_image.grayscale;
                self.ref_image.revision = self.ref_image.revision.wrapping_add(1);
            }
            StudioAction::SetReferenceZoom(z) => {
                self.ref_image.zoom = z.clamp(0.2, 4.0);
            }
            StudioAction::PickReferenceColor { x, y } => {
                self.pick_reference_color(x, y);
            }
            StudioAction::ToggleAnimationTimeline => {
                self.animation.enabled = !self.animation.enabled;
                if self.animation.enabled {
                    let cur = self.animation.current_frame;
                    self.select_animation_frame(cur);
                } else {
                    self.animation.playing = false;
                }
                self.committed_dirty = true;
            }
            StudioAction::AddAnimationFrame => self.add_animation_frame(false),
            StudioAction::DuplicateAnimationFrame => self.add_animation_frame(true),
            StudioAction::DeleteAnimationFrame => self.delete_animation_frame(),
            StudioAction::SelectAnimationFrame(idx) => self.select_animation_frame(idx),
            StudioAction::ToggleAnimationPlayback => {
                if self.animation.enabled {
                    self.animation.playing = !self.animation.playing;
                }
            }
            StudioAction::SetAnimationFps(fps) => {
                self.animation.fps = fps.clamp(1.0, 60.0);
            }
            StudioAction::ToggleOnionSkin => {
                self.animation.onion_skin_enabled = !self.animation.onion_skin_enabled;
                self.committed_dirty = true;
            }
            StudioAction::SetOnionSkinOpacity(op) => {
                self.animation.onion_skin_opacity = op.clamp(0.05, 1.0);
                if self.animation.enabled && self.animation.onion_skin_enabled {
                    self.committed_dirty = true;
                }
            }
            StudioAction::SetAutoCheckUpdates(enabled) => {
                self.auto_check_updates = enabled;
                self.save_user_preferences_if_loaded();
                self.status_message = if enabled {
                    loc.pick("已开启自动检查更新", "Automatic update checks enabled")
                } else {
                    loc.pick("已关闭自动检查更新", "Automatic update checks disabled")
                }
                .to_owned();
            }
            StudioAction::CheckForUpdates => {
                self.start_update_check(true);
            }
            StudioAction::DownloadUpdate => {
                self.start_update_download();
            }
            StudioAction::LaunchDownloadedUpdate => {
                if let UpdateState::ReadyToInstall {
                    info: _,
                    installer_path,
                } = self.update_state.clone()
                {
                    let is_exe = installer_path
                        .extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
                    if cfg!(target_os = "windows") && is_exe {
                        self.pending_update_installer_on_quit = Some(installer_path);
                        self.status_message = loc
                            .pick(
                                "退出后将自动启动安装程序",
                                "Update installer will launch on exit",
                            )
                            .to_owned();
                        self.apply_action(StudioAction::RequestQuit, viewport_w, viewport_h);
                    } else {
                        match updater::launch_downloaded_update(&installer_path) {
                            Ok(()) => {
                                self.status_message = loc
                                    .pick("已启动更新安装程序", "Launched update installer")
                                    .to_owned();
                            }
                            Err(err) => {
                                self.status_message = format!(
                                    "{}: {err}",
                                    loc.pick("启动安装程序失败", "Failed to launch installer")
                                );
                                self.update_state = UpdateState::Failed(err);
                            }
                        }
                    }
                }
            }
            StudioAction::DismissUpdateBanner => {
                self.update_banner_dismissed = true;
            }
            StudioAction::SkipUpdateVersion(ver) => {
                self.skipped_update_version = Some(ver.clone());
                self.update_banner_dismissed = true;
                self.save_user_preferences_if_loaded();
                self.status_message =
                    format!("{} v{ver}", loc.pick("已跳过更新版本", "Skipped update"));
            }
            StudioAction::ExportDiagnostics => {
                let ts = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                let default_name = format!("saier-studio-diagnostics-{ts}.json");
                let title = loc.pick("导出调试诊断信息", "Export Diagnostics");
                if let Some(path) = pick_save_file(title, &default_name, &["json", "txt"]) {
                    match self.export_diagnostics_to_path(&path) {
                        Ok(()) => {
                            let _ = reveal_path_in_file_manager(&path);
                        }
                        Err(err) => {
                            self.status_message = format!(
                                "{}: {err}",
                                loc.pick("导出调试信息失败", "Diagnostics export failed")
                            );
                        }
                    }
                }
            }
            StudioAction::ExportDiagnosticsTo(path) => {
                if let Err(err) = self.export_diagnostics_to_path(&path) {
                    self.status_message = format!(
                        "{}: {err}",
                        loc.pick("导出调试信息失败", "Diagnostics export failed")
                    );
                }
            }
            StudioAction::OpenGitHubIssue => {
                let snapshot = self.build_diagnostic_snapshot();
                let crash_summary = self
                    .pending_crash_report
                    .as_ref()
                    .map(|r| r.summary.as_str());
                let url = build_github_issue_url(&snapshot, crash_summary);
                match open_external_url(&url) {
                    Ok(()) => {
                        self.status_message = loc
                            .pick(
                                "已打开 GitHub 问题反馈页面",
                                "Opened GitHub issue page in browser",
                            )
                            .to_owned();
                    }
                    Err(err) => {
                        self.status_message = format!(
                            "{}: {err}",
                            loc.pick("无法打开浏览器", "Failed to open browser")
                        );
                    }
                }
            }
            StudioAction::OpenCrashLogsDir => {
                let dir = crashes_dir();
                if let Err(err) = std::fs::create_dir_all(&dir) {
                    self.status_message = format!(
                        "{}: {err}",
                        loc.pick("无法创建崩溃日志目录", "Failed to create crash logs dir")
                    );
                } else {
                    match reveal_path_in_file_manager(&dir) {
                        Ok(()) => {
                            self.status_message = format!(
                                "{}: {}",
                                loc.pick("已打开崩溃日志目录", "Opened crash logs dir"),
                                dir.display()
                            );
                        }
                        Err(err) => {
                            self.status_message = format!(
                                "{}: {err}",
                                loc.pick("无法打开崩溃日志目录", "Failed to open crash logs dir")
                            );
                        }
                    }
                }
            }
            StudioAction::DismissCrashNotice => {
                if std::env::var_os("SAIER_DISABLE_PREFS").is_none() {
                    mark_crash_seen_in_dir(&crashes_dir());
                }
                self.pending_crash_report = None;
            }
            StudioAction::SetGlobalPressureCurve(curve) => {
                let sanitized = curve.sanitized();
                self.pressure_curve_lut = sanitized.build_lut();
                self.global_pressure_curve = sanitized;
                self.record_stylus_in_library();
                self.persist_sync_domain(SyncDomain::Stylus, None);
                self.save_user_preferences_if_loaded();
            }
            StudioAction::ApplyPressureCurvePreset(preset) => {
                let curve = GlobalPressureCurve::from_preset(preset);
                self.pressure_curve_lut = curve.build_lut();
                self.global_pressure_curve = curve;
                self.record_stylus_in_library();
                self.persist_sync_domain(SyncDomain::Stylus, None);
                self.status_message = format!(
                    "{}: {}",
                    loc.pick("压感曲线预设", "Pressure curve"),
                    match preset {
                        PressureCurvePreset::Linear => loc.pick("线性", "Linear"),
                        PressureCurvePreset::Soft => loc.pick("轻手柔和", "Soft"),
                        PressureCurvePreset::Firm => loc.pick("重手硬朗", "Firm"),
                        PressureCurvePreset::FineInk => loc.pick("勾线 S 曲线", "Fine Ink"),
                    }
                );
                self.save_user_preferences_if_loaded();
            }
            StudioAction::SetPenButtonAction { button, action } => {
                match button {
                    0 | 1 => self.pen_button_1 = action,
                    2 => self.pen_button_2 = action,
                    _ => {}
                }
                self.record_stylus_in_library();
                self.persist_sync_domain(SyncDomain::Stylus, None);
                self.save_user_preferences_if_loaded();
            }
            StudioAction::SetWorkspacePreset(preset) => {
                let split_view = self.workspace_layout.split_view;
                let split_grayscale = self.workspace_layout.split_grayscale;
                let (mut layout, show_left, show_right) = WorkspaceLayout::from_preset(preset);
                layout.split_view = split_view;
                layout.split_grayscale = split_grayscale;
                self.workspace_layout = layout;
                self.show_left_dock = show_left;
                self.show_right_dock = show_right;
                self.center_canvas(viewport_w, viewport_h);
                self.status_message = format!(
                    "{}: {}",
                    loc.pick("工作区布局", "Workspace"),
                    match preset {
                        WorkspacePreset::Sai2Classic => loc.pick("SAI2 经典", "SAI2 Classic"),
                        WorkspacePreset::CspDualLeft => loc.pick("CSP 左双栏", "CSP Dual Left"),
                        WorkspacePreset::LeftHanded => loc.pick("左手模式", "Left-Handed"),
                        WorkspacePreset::MinimalFocus => loc.pick("极简专注", "Minimal Focus"),
                    }
                );
                self.save_user_preferences_if_loaded();
            }
            StudioAction::TogglePanelSide(panel) => {
                let new_side = self.workspace_layout.toggle_panel_side(panel);
                match new_side {
                    DockSide::Left => self.show_left_dock = true,
                    DockSide::Right => self.show_right_dock = true,
                }
                self.save_user_preferences_if_loaded();
            }
            StudioAction::TogglePanelCollapsed(panel) => {
                self.workspace_layout.toggle_collapsed(panel);
                self.save_user_preferences_if_loaded();
            }
            StudioAction::SetSplitViewMode(mode) => {
                let prev = self.workspace_layout.split_view;
                self.workspace_layout.split_view = mode;
                if matches!(
                    mode,
                    SplitViewMode::CanvasPreview | SplitViewMode::CanvasMirror
                ) && prev != mode
                {
                    self.refresh_navigator_thumbnail();
                }
                self.center_canvas(viewport_w, viewport_h);
                self.save_user_preferences_if_loaded();
            }
            StudioAction::ToggleSplitGrayscale => {
                self.workspace_layout.split_grayscale = !self.workspace_layout.split_grayscale;
                if matches!(
                    self.workspace_layout.split_view,
                    SplitViewMode::CanvasPreview | SplitViewMode::CanvasMirror
                ) {
                    self.refresh_navigator_thumbnail();
                }
                self.save_user_preferences_if_loaded();
            }
            StudioAction::SetOnboardingStep(step) => {
                self.onboarding_step = step.min(2);
            }
            StudioAction::CompleteOnboarding => {
                self.onboarding_completed = true;
                self.active_popover = ActivePopover::None;
                self.save_user_preferences_if_loaded();
                self.status_message = loc
                    .pick(
                        "已完成新手引导，祝创作愉快！",
                        "Setup complete — happy painting!",
                    )
                    .to_owned();
            }
            StudioAction::ReopenOnboarding => {
                self.onboarding_step = 0;
                self.active_popover = ActivePopover::Onboarding;
            }
            StudioAction::SetShowWelcomeOnStartup(show) => {
                self.show_welcome_on_startup = show;
                self.save_user_preferences_if_loaded();
            }
            StudioAction::OpenWelcomeHub => {
                self.hydrate_recent_thumbnails();
                self.active_popover = ActivePopover::Welcome;
            }
            StudioAction::StartNewArtworkFromWelcome { width, height } => {
                if self.active_popover == ActivePopover::Onboarding {
                    self.onboarding_completed = true;
                }
                if self.has_unsaved_changes() || self.current_project_path.is_some() {
                    self.new_document_tab(width, height, viewport_w, viewport_h);
                } else {
                    self.reset_to_new_canvas(width, height, viewport_w, viewport_h);
                }
                self.active_popover = ActivePopover::None;
                self.save_user_preferences_if_loaded();
            }
            StudioAction::OpenRecentArtwork(path) => {
                self.open_recent_artwork_path(&path, viewport_w, viewport_h);
            }
            StudioAction::TogglePinRecentArtwork(path) => {
                if let Some(entry) = self
                    .recent_artworks
                    .iter_mut()
                    .find(|e| recent_paths_equal(&e.path, &path))
                {
                    entry.pinned = !entry.pinned;
                }
                self.sort_and_trim_recent_artworks();
                self.sync_recent_files_from_artworks();
                self.save_user_preferences_if_loaded();
            }
            StudioAction::RemoveRecentArtwork(path) => {
                let removed_keys: Vec<String> = self
                    .recent_artworks
                    .iter()
                    .filter(|e| recent_paths_equal(&e.path, &path))
                    .filter_map(|e| {
                        e.thumbnail_key
                            .clone()
                            .or_else(|| Some(recent_thumbnail_key(&e.path)))
                    })
                    .collect();
                self.recent_artworks
                    .retain(|e| !recent_paths_equal(&e.path, &path));
                for key in removed_keys {
                    self.delete_cached_thumbnail(&key);
                }
                self.sync_recent_files_from_artworks();
                self.save_user_preferences_if_loaded();
            }
            StudioAction::RevealRecentArtwork(path) => {
                let target = if path.exists() {
                    Some(path.as_path())
                } else {
                    path.parent().filter(|p| p.exists())
                };
                if let Some(t) = target {
                    if let Err(err) = reveal_path_in_file_manager(t) {
                        self.status_message = format!(
                            "{}: {err}",
                            loc.pick("无法打开所在目录", "Failed to reveal file")
                        );
                    }
                } else {
                    self.status_message = loc
                        .pick("文件与所在目录均不存在", "File and folder no longer exist")
                        .to_owned();
                }
            }
            StudioAction::PruneMissingRecentArtworks => {
                let mut removed = 0usize;
                let mut removed_keys = Vec::new();
                self.recent_artworks.retain(|entry| {
                    if path_or_icloud_stub_exists(Path::new(&entry.path)) {
                        true
                    } else {
                        removed += 1;
                        let key = entry
                            .thumbnail_key
                            .clone()
                            .unwrap_or_else(|| recent_thumbnail_key(&entry.path));
                        removed_keys.push(key);
                        false
                    }
                });
                for key in removed_keys {
                    self.delete_cached_thumbnail(&key);
                }
                self.sync_recent_files_from_artworks();
                self.save_user_preferences_if_loaded();
                self.status_message = if removed > 0 {
                    format!(
                        "{} {removed} {}",
                        loc.pick("已清理", "Removed"),
                        loc.pick("条失效记录", "missing entries")
                    )
                } else {
                    loc.pick("所有最近画稿均有效", "All recent artworks exist")
                        .to_owned()
                };
            }
            StudioAction::ClearRecentArtworks => {
                let mut removed_keys = Vec::new();
                self.recent_artworks.retain(|entry| {
                    if entry.pinned {
                        true
                    } else {
                        let key = entry
                            .thumbnail_key
                            .clone()
                            .unwrap_or_else(|| recent_thumbnail_key(&entry.path));
                        removed_keys.push(key);
                        false
                    }
                });
                for key in removed_keys {
                    self.delete_cached_thumbnail(&key);
                }
                self.sync_recent_files_from_artworks();
                self.save_user_preferences_if_loaded();
                self.status_message = loc
                    .pick("已清空未置顶的最近画稿", "Cleared unpinned recent artworks")
                    .to_owned();
            }
        }
    }

    fn subtree_has_locked_node(snap: &DocumentSnapshot, root: NodeId) -> bool {
        desktop_collect_subtree_ids(snap, root)
            .into_iter()
            .any(|nid| snap.node(nid).is_some_and(|n| n.locked))
    }

    fn reconcile_layer_selection_with_store(&mut self) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        self.selected_layers
            .retain(|id| *id != snap.root_id && snap.node(*id).is_some());
        if self.active_layer == snap.root_id || snap.node(self.active_layer).is_none() {
            let fallback = snap
                .node(snap.root_id)
                .and_then(|r| r.children.last().copied())
                .unwrap_or(snap.root_id);
            self.active_layer = fallback;
        }
        if self.active_layer != snap.root_id && self.selected_layers.is_empty() {
            self.selected_layers.insert(self.active_layer);
        }
        if let Some(mid) = self.editing_mask_layer {
            if snap.node(mid).is_none_or(|n| n.mask_tiles.is_none()) {
                self.editing_mask_layer = None;
            }
        }
        if let Some(rid) = self.focused_ruler_layer {
            if snap
                .node(rid)
                .is_none_or(|n| !matches!(n.content, NodeContent::Ruler(_)))
            {
                self.focused_ruler_layer = None;
            }
        }
        if let Some(drag) = &self.active_ruler_drag {
            if snap.node(drag.node_id).is_none() {
                self.active_ruler_drag = None;
                self.hovered_ruler_handle = None;
            }
        }
    }

    fn collect_visible_ruler_entries(
        &self,
        snap: &DocumentSnapshot,
        parent_id: NodeId,
        ancestor_visible: bool,
        out: &mut Vec<(NodeId, bool, bool, RulerLayerSpec)>,
    ) {
        let Some(parent) = snap.node(parent_id) else {
            return;
        };
        for &cid in parent.children.iter().rev() {
            let Some(node) = snap.node(cid) else {
                continue;
            };
            let eff_visible = ancestor_visible && node.visible;
            match &node.content {
                NodeContent::Ruler(spec) => {
                    let effective_spec = self
                        .active_ruler_drag
                        .as_ref()
                        .filter(|d| d.node_id == cid)
                        .map(|d| d.preview_spec.clone())
                        .or_else(|| {
                            self.ruler_preview
                                .as_ref()
                                .filter(|(pid, _)| *pid == cid)
                                .map(|(_, pspec)| pspec.clone())
                        })
                        .unwrap_or_else(|| spec.clone());
                    out.push((cid, eff_visible, node.locked, effective_spec));
                }
                NodeContent::Group => {
                    self.collect_visible_ruler_entries(snap, cid, eff_visible, out);
                }
                _ => {}
            }
        }
    }

    fn effective_focused_ruler_id_from_entries(
        &self,
        entries: &[(NodeId, bool, bool, RulerLayerSpec)],
    ) -> Option<NodeId> {
        if let Some(fid) = self.focused_ruler_layer {
            if entries.iter().any(|(id, vis, _, _)| *vis && *id == fid) {
                return Some(fid);
            }
        }
        if let Some((id, _, _, _)) = entries
            .iter()
            .filter(|(_, vis, _, spec)| *vis && spec.focus_seq > 0)
            .max_by_key(|(_, _, _, spec)| spec.focus_seq)
        {
            return Some(*id);
        }
        if entries
            .iter()
            .any(|(id, vis, _, _)| *vis && *id == self.active_layer)
        {
            return Some(self.active_layer);
        }
        entries
            .iter()
            .find_map(|(id, vis, _, _)| (*vis).then_some(*id))
    }

    fn effective_focused_ruler_id(&self, snap: &DocumentSnapshot) -> Option<NodeId> {
        let mut entries = Vec::new();
        self.collect_visible_ruler_entries(snap, snap.root_id, true, &mut entries);
        self.effective_focused_ruler_id_from_entries(&entries)
    }

    fn non_focused_ruler_handle_screen(
        primary_screen: [f32; 2],
        occupied_screen: &[[f32; 2]],
    ) -> [f32; 2] {
        let mut pos = primary_screen;
        let dirs = [[24.0, -24.0], [-24.0, -24.0], [24.0, 24.0], [-24.0, 24.0]];
        for step in 0..8 {
            let collides = occupied_screen
                .iter()
                .any(|p| (pos[0] - p[0]).hypot(pos[1] - p[1]) < 16.0);
            if !collides {
                return pos;
            }
            let ring = f32::from((step / 4) as u8 + 1);
            let [ox, oy] = dirs[step % 4];
            pos = [primary_screen[0] + ox * ring, primary_screen[1] + oy * ring];
        }
        pos
    }

    fn collect_occupied_focused_handle_screens(
        &self,
        entries: &[(NodeId, bool, bool, RulerLayerSpec)],
        focused_id: Option<NodeId>,
    ) -> Vec<[f32; 2]> {
        let mut occupied = Vec::new();
        if let Some(fid) = focused_id {
            if let Some((_, _, _, spec)) = entries.iter().find(|(id, vis, _, _)| *vis && *id == fid)
            {
                for h in compute_ruler_handles_doc(spec, self.canvas_w, self.canvas_h, self.zoom) {
                    occupied.push(self.doc_to_screen(h.pos_doc[0], h.pos_doc[1]));
                }
            }
        }
        occupied
    }

    fn hit_test_ruler_handle_detailed(
        &self,
        sx: f32,
        sy: f32,
    ) -> Option<(NodeId, RulerHandleKind, RulerLayerSpec, [f32; 2])> {
        if self.free_transform.is_some() {
            return None;
        }
        let snap = self.router.store().snapshot("main").ok()?;
        let mut entries = Vec::new();
        self.collect_visible_ruler_entries(&snap, snap.root_id, true, &mut entries);
        let focused_id = self.effective_focused_ruler_id_from_entries(&entries);
        let mut occupied = self.collect_occupied_focused_handle_screens(&entries, focused_id);

        let mut horizon_hit: Option<(NodeId, RulerHandleKind, RulerLayerSpec, [f32; 2])> = None;
        if let Some(fid) = focused_id {
            if let Some((_, _, locked, spec)) =
                entries.iter().find(|(id, vis, _, _)| *vis && *id == fid)
            {
                if !*locked {
                    let handles =
                        compute_ruler_handles_doc(spec, self.canvas_w, self.canvas_h, self.zoom);
                    let mut best: Option<(f32, RulerHandleKind, [f32; 2])> = None;
                    for h in handles {
                        let hs = self.doc_to_screen(h.pos_doc[0], h.pos_doc[1]);
                        let dist = (sx - hs[0]).hypot(sy - hs[1]);
                        if dist <= 12.0 && best.as_ref().is_none_or(|b| dist < b.0) {
                            best = Some((dist, h.kind, h.pivot_doc));
                        }
                    }
                    if let Some((_, kind, pivot_doc)) = best {
                        return Some((fid, kind, spec.clone(), pivot_doc));
                    }

                    if fid == self.active_layer {
                        let (horizon_doc, _) =
                            build_ruler_guide_rays_doc(spec, self.canvas_w, self.canvas_h);
                        if let Some((ha, hb)) = horizon_doc {
                            let sa = self.doc_to_screen(ha[0], ha[1]);
                            let sb = self.doc_to_screen(hb[0], hb[1]);
                            let (dist, _) = point_to_segment_distance([sx, sy], sa, sb);
                            if dist <= 8.0 {
                                let mid_doc = [(ha[0] + hb[0]) * 0.5, (ha[1] + hb[1]) * 0.5];
                                horizon_hit = Some((
                                    fid,
                                    RulerHandleKind::HorizonMove,
                                    spec.clone(),
                                    mid_doc,
                                ));
                            }
                        }
                    }
                }
            }
        }

        let mut best_primary: Option<(f32, NodeId, RulerHandleKind, RulerLayerSpec, [f32; 2])> =
            None;
        for (id, vis, locked, spec) in entries {
            if !vis || locked || Some(id) == focused_id {
                continue;
            }
            for h in compute_ruler_handles_doc(&spec, self.canvas_w, self.canvas_h, self.zoom) {
                if !h.is_primary {
                    continue;
                }
                let raw_hs = self.doc_to_screen(h.pos_doc[0], h.pos_doc[1]);
                let hs = Self::non_focused_ruler_handle_screen(raw_hs, &occupied);
                occupied.push(hs);
                let dist = (sx - hs[0]).hypot(sy - hs[1]);
                if dist <= 12.0 && best_primary.as_ref().is_none_or(|b| dist < b.0) {
                    best_primary = Some((dist, id, h.kind, spec.clone(), h.pivot_doc));
                }
            }
        }
        best_primary
            .map(|(_, id, kind, spec, pivot_doc)| (id, kind, spec, pivot_doc))
            .or(horizon_hit)
    }

    fn collect_ruler_overlays(
        &self,
        snap: &DocumentSnapshot,
        parent_id: NodeId,
        ancestor_visible: bool,
        out: &mut Vec<RulerLayerOverlayView>,
    ) {
        let mut entries = Vec::new();
        self.collect_visible_ruler_entries(snap, parent_id, ancestor_visible, &mut entries);
        let focused_id = self.effective_focused_ruler_id_from_entries(&entries);
        let hovered = self.hovered_ruler_handle();
        let mut occupied = self.collect_occupied_focused_handle_screens(&entries, focused_id);

        for (cid, eff_visible, locked, spec) in entries {
            let is_focused = Some(cid) == focused_id;
            let (horizon_doc, rays_doc) =
                build_ruler_guide_rays_doc(&spec, self.canvas_w, self.canvas_h);
            let horizon_screen = horizon_doc.map(|(a, b)| {
                (
                    self.doc_to_screen(a[0], a[1]),
                    self.doc_to_screen(b[0], b[1]),
                )
            });
            let rays_screen = rays_doc
                .into_iter()
                .map(|(axis, a, b)| {
                    (
                        axis,
                        self.doc_to_screen(a[0], a[1]),
                        self.doc_to_screen(b[0], b[1]),
                    )
                })
                .collect();
            let handles = if !eff_visible || locked {
                Vec::new()
            } else {
                compute_ruler_handles_doc(&spec, self.canvas_w, self.canvas_h, self.zoom)
                    .into_iter()
                    .filter(|h| is_focused || h.is_primary)
                    .map(|h| {
                        let raw_screen = self.doc_to_screen(h.pos_doc[0], h.pos_doc[1]);
                        let pos_screen = if is_focused {
                            raw_screen
                        } else {
                            let placed =
                                Self::non_focused_ruler_handle_screen(raw_screen, &occupied);
                            occupied.push(placed);
                            placed
                        };
                        RulerHandleOverlay {
                            kind: h.kind,
                            pos_screen,
                            pos_doc: h.pos_doc,
                            label: h.label.to_owned(),
                            hovered: hovered == Some((cid, h.kind)),
                            active: self
                                .active_ruler_drag
                                .as_ref()
                                .is_some_and(|d| d.node_id == cid && d.handle == h.kind),
                        }
                    })
                    .collect()
            };
            out.push(RulerLayerOverlayView {
                id: cid,
                visible: eff_visible,
                is_active: cid == self.active_layer,
                is_focused,
                locked,
                spec: spec.clone(),
                origin_screen: self.doc_to_screen(spec.origin[0], spec.origin[1]),
                radii_screen: [spec.radii[0] * self.zoom, spec.radii[1] * self.zoom],
                vp_a_screen: self.doc_to_screen(spec.vp_a[0], spec.vp_a[1]),
                vp_b_screen: self.doc_to_screen(spec.vp_b[0], spec.vp_b[1]),
                vp_c_screen: self.doc_to_screen(spec.vp_c[0], spec.vp_c[1]),
                horizon_screen,
                rays_screen,
                handles,
            });
        }
    }

    fn delete_layer(&mut self, id: NodeId) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(target) = snap.node(id) else {
            return;
        };
        if target.locked || Self::subtree_has_locked_node(&snap, id) {
            self.status_message = self
                .locale
                .pick("图层已锁定，无法删除", "Layer is locked")
                .to_owned();
            return;
        }
        let parent_id = target.parent.unwrap_or(snap.root_id);
        let Some(parent) = snap.node(parent_id) else {
            return;
        };
        if parent_id == snap.root_id && parent.children.len() <= 1 {
            self.status_message = self
                .locale
                .pick("至少保留一个图层", "At least one layer is required")
                .to_owned();
            return;
        }
        let next_active = parent
            .children
            .iter()
            .copied()
            .rfind(|&c| c != id)
            .or_else(|| (parent_id != snap.root_id).then_some(parent_id));
        let deleted_ids = desktop_collect_subtree_ids(&snap, id);
        if let Ok(commit_id) = self.router.store_mut().commit(
            "main",
            self.locale.pick("删除图层", "Delete Layer"),
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::DeleteNode { node_id: id }),
        ) {
            if self.timelapse_enabled {
                for &did in &deleted_ids {
                    if self.trajectory.has_live_layer(did.0) {
                        self.trajectory
                            .record_delete_layer(did.0, Some(commit_id.0));
                    }
                }
                self.sync_desktop_trajectory_meta();
            }
            for did in deleted_ids {
                self.selected_layers.remove(&did);
                if self.text_edit.as_ref().is_some_and(|te| te.layer_id == did) {
                    self.text_edit = None;
                    self.text_edit_created_commit = None;
                    self.committed_dirty = true;
                }
            }
            if self.editing_mask_layer == Some(id) {
                self.editing_mask_layer = None;
            }
            if self.focused_ruler_layer == Some(id) {
                self.focused_ruler_layer = None;
            }
            if self
                .active_ruler_drag
                .as_ref()
                .is_some_and(|d| d.node_id == id)
            {
                self.active_ruler_drag = None;
                self.drawing_active = false;
                self.stroke_start_doc = None;
                self.hovered_ruler_handle = None;
            }
            if self
                .ruler_preview
                .as_ref()
                .is_some_and(|(pid, _)| *pid == id)
            {
                self.ruler_preview = None;
            }
            if self.active_layer == id {
                if let Some(next_id) = next_active {
                    self.active_layer = next_id;
                    self.selected_layers.insert(next_id);
                }
            }
            if self.selected_layers.is_empty() {
                self.selected_layers.insert(self.active_layer);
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
        let Some(node) = snap.node(id) else {
            return;
        };
        let parent_id = node.parent.unwrap_or(snap.root_id);
        let Some(parent) = snap.node(parent_id) else {
            return;
        };
        let Some(pos) = parent.children.iter().position(|&c| c == id) else {
            return;
        };
        let target_idx = if up {
            if pos + 1 >= parent.children.len() {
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
                    new_parent: parent_id,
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

    /// Reorders `dragged_id` relative to `target_id` in top-to-bottom UI order.
    pub fn reorder_layer_relative(
        &mut self,
        dragged_id: NodeId,
        target_id: NodeId,
        place_above: bool,
    ) -> bool {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return false;
        };
        if dragged_id == target_id || dragged_id == snap.root_id || target_id == snap.root_id {
            return false;
        }
        let Some(dragged_node) = snap.node(dragged_id) else {
            return false;
        };
        let Some(target_node) = snap.node(target_id) else {
            return false;
        };
        let new_parent = target_node.parent.unwrap_or(snap.root_id);
        if dragged_id == new_parent || is_node_ancestor(&snap, dragged_id, new_parent) {
            return false;
        }
        let Some(parent_node) = snap.node(new_parent) else {
            return false;
        };
        let mut simulated: Vec<NodeId> = parent_node
            .children
            .iter()
            .copied()
            .filter(|&c| c != dragged_id)
            .collect();
        let Some(target_pos) = simulated.iter().position(|&c| c == target_id) else {
            return false;
        };
        let new_index = if place_above {
            target_pos + 1
        } else {
            target_pos
        };
        simulated.insert(new_index, dragged_id);
        if dragged_node.parent == Some(new_parent) && simulated == parent_node.children {
            return false;
        }
        if self
            .router
            .store_mut()
            .commit(
                "main",
                self.locale.pick("调整图层顺序", "Reorder Layer"),
                AuthorKind::Human,
                KernelCommand::MutateSceneTree(TreeOp::ReorderNode {
                    node_id: dragged_id,
                    new_parent,
                    new_index,
                }),
            )
            .is_ok()
        {
            self.committed_dirty = true;
            self.status_message = self
                .locale
                .pick("已调整图层顺序", "Reordered layer")
                .to_owned();
            self.refresh_layer_thumbnails();
            true
        } else {
            false
        }
    }

    fn move_layer_into_group(&mut self, layer_id: NodeId, group_id: NodeId) {
        if layer_id == group_id {
            return;
        }
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(group) = snap.node(group_id) else {
            return;
        };
        if !matches!(group.content, NodeContent::Group) {
            return;
        }
        if is_node_ancestor(&snap, layer_id, group_id) {
            self.status_message = self
                .locale
                .pick(
                    "不能将组移入自身子孙目录",
                    "Cannot move a group into its descendant",
                )
                .to_owned();
            return;
        }
        let target_idx = group.children.len();
        if self
            .router
            .store_mut()
            .commit(
                "main",
                self.locale.pick("移入图层组", "Move Into Group"),
                AuthorKind::Human,
                KernelCommand::MutateSceneTree(TreeOp::ReorderNode {
                    node_id: layer_id,
                    new_parent: group_id,
                    new_index: target_idx,
                }),
            )
            .is_ok()
        {
            self.collapsed_groups.remove(&group_id);
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
        }
    }

    fn move_layer_out_of_group(&mut self, layer_id: NodeId) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(layer_id) else {
            return;
        };
        let Some(parent_id) = node.parent else {
            return;
        };
        if parent_id == snap.root_id {
            return;
        }
        let Some(parent) = snap.node(parent_id) else {
            return;
        };
        let grandparent_id = parent.parent.unwrap_or(snap.root_id);
        let Some(grandparent) = snap.node(grandparent_id) else {
            return;
        };
        let parent_pos = grandparent
            .children
            .iter()
            .position(|&c| c == parent_id)
            .unwrap_or(grandparent.children.len().saturating_sub(1));
        if self
            .router
            .store_mut()
            .commit(
                "main",
                self.locale.pick("移出图层组", "Move Out of Group"),
                AuthorKind::Human,
                KernelCommand::MutateSceneTree(TreeOp::ReorderNode {
                    node_id: layer_id,
                    new_parent: grandparent_id,
                    new_index: parent_pos + 1,
                }),
            )
            .is_ok()
        {
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
        }
    }

    fn add_layer_mask(&mut self, id: NodeId) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        if id == snap.root_id || snap.node(id).is_none() {
            return;
        }
        let white_tile = TileBuffer::from_raw_pixels(vec![
            [u16::MAX, u16::MAX, u16::MAX, u16::MAX];
            (TILE_SIZE * TILE_SIZE) as usize
        ])
        .expect("mask white tile");
        let Some(white_tid) = self.router.store_mut().pool_mut().insert(white_tile) else {
            return;
        };
        let cols = self.canvas_w.div_ceil(TILE_SIZE) as i32;
        let rows = self.canvas_h.div_ceil(TILE_SIZE) as i32;
        let mut init_fill_tiles = Vec::with_capacity((cols * rows) as usize);
        for ty in 0..rows {
            for tx in 0..cols {
                init_fill_tiles.push((TileCoord { x: tx, y: ty }, white_tid));
            }
        }
        if self
            .router
            .store_mut()
            .commit(
                "main",
                self.locale.pick("添加图层蒙版", "Add Layer Mask"),
                AuthorKind::Human,
                KernelCommand::MutateSceneTree(TreeOp::SetLayerMask {
                    node_id: id,
                    enabled: true,
                    clear_mask: false,
                    init_fill_tiles: Some(init_fill_tiles),
                }),
            )
            .is_ok()
        {
            self.editing_mask_layer = Some(id);
            self.active_layer = id;
            self.committed_dirty = true;
            self.status_message = self
                .locale
                .pick(
                    "已添加图层蒙版 (黑隐白显 · 可直接涂抹)",
                    "Added Layer Mask (Black hides / White reveals)",
                )
                .to_owned();
        }
    }

    fn delete_layer_mask(&mut self, id: NodeId) {
        if self
            .router
            .store_mut()
            .commit(
                "main",
                self.locale.pick("删除图层蒙版", "Delete Layer Mask"),
                AuthorKind::Human,
                KernelCommand::MutateSceneTree(TreeOp::SetLayerMask {
                    node_id: id,
                    enabled: false,
                    clear_mask: true,
                    init_fill_tiles: None,
                }),
            )
            .is_ok()
        {
            if self.editing_mask_layer == Some(id) {
                self.editing_mask_layer = None;
            }
            if self.focused_ruler_layer == Some(id) {
                self.focused_ruler_layer = None;
            }
            if self
                .active_ruler_drag
                .as_ref()
                .is_some_and(|d| d.node_id == id)
            {
                self.active_ruler_drag = None;
                self.drawing_active = false;
                self.stroke_start_doc = None;
                self.hovered_ruler_handle = None;
            }
            if self
                .ruler_preview
                .as_ref()
                .is_some_and(|(pid, _)| *pid == id)
            {
                self.ruler_preview = None;
            }
            self.committed_dirty = true;
        }
    }

    fn toggle_layer_mask_enabled(&mut self, id: NodeId) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(id) else {
            return;
        };
        if node.mask_tiles.is_none() {
            return;
        }
        let next_enabled = !node.mask_enabled;
        if self
            .router
            .store_mut()
            .commit(
                "main",
                self.locale.pick("切换蒙版启用", "Toggle Layer Mask"),
                AuthorKind::Human,
                KernelCommand::MutateSceneTree(TreeOp::SetLayerMask {
                    node_id: id,
                    enabled: next_enabled,
                    clear_mask: false,
                    init_fill_tiles: None,
                }),
            )
            .is_ok()
        {
            self.committed_dirty = true;
        }
    }

    fn append_layer_tree_items(
        &self,
        snap: &DocumentSnapshot,
        parent_id: NodeId,
        depth: usize,
        out: &mut Vec<LayerItemView>,
        active_out: &mut Option<LayerItemView>,
    ) {
        let Some(parent) = snap.node(parent_id) else {
            return;
        };
        for &cid in parent.children.iter().rev() {
            let Some(node) = snap.node(cid) else {
                continue;
            };
            let (
                kind_id,
                kind_label,
                is_group,
                is_adjustment,
                adjustment_spec,
                text_spec,
                ruler_spec,
                tile_count,
            ) = match &node.content {
                NodeContent::Group => (
                    "group",
                    self.locale.pick("组", "Group"),
                    true,
                    false,
                    None,
                    None,
                    None,
                    0,
                ),
                NodeContent::Raster { tiles } => (
                    "raster",
                    self.locale.pick("栅格", "Raster"),
                    false,
                    false,
                    None,
                    None,
                    None,
                    tiles.len(),
                ),
                NodeContent::Vector { cached_tiles, .. } => (
                    "vector",
                    self.locale.pick("矢量", "Vector"),
                    false,
                    false,
                    None,
                    None,
                    None,
                    cached_tiles.len(),
                ),
                NodeContent::Adjustment(spec) => (
                    "adjustment",
                    self.locale.pick("调色", "Adj"),
                    false,
                    true,
                    Some(spec.clone()),
                    None,
                    None,
                    0,
                ),
                NodeContent::Text { spec, cached_tiles } => (
                    "text",
                    self.locale.pick("文字", "Text"),
                    false,
                    false,
                    None,
                    Some(spec.clone()),
                    None,
                    cached_tiles.len(),
                ),
                NodeContent::Ruler(spec) => (
                    "ruler",
                    self.locale.pick("尺规", "Ruler"),
                    false,
                    false,
                    None,
                    None,
                    Some(
                        self.ruler_preview
                            .as_ref()
                            .filter(|(pid, _)| *pid == cid)
                            .map_or_else(|| spec.clone(), |(_, pspec)| pspec.clone()),
                    ),
                    0,
                ),
            };
            let collapsed = is_group && self.collapsed_groups.contains(&cid);
            let item = LayerItemView {
                id: cid,
                parent_id: node.parent,
                depth,
                name: node.name.clone(),
                kind_id,
                kind_label,
                is_group,
                is_adjustment,
                collapsed,
                has_mask: node.mask_tiles.is_some(),
                mask_enabled: node.mask_enabled,
                editing_mask: self.editing_mask_layer == Some(cid),
                watercolor_fringe: node.watercolor_fringe,
                locked: node.locked,
                selection_source: node.selection_source,
                paper_texture: node.paper_texture.clone(),
                adjustment_spec,
                text_spec,
                ruler_spec,
                role: node.semantic.role,
                visible: node.visible,
                opacity: node.opacity,
                blend_mode: node.blend_mode,
                clipping_mask: node.clipping_mask,
                lock_alpha: node.lock_alpha,
                is_active: cid == self.active_layer,
                is_selected: cid == self.active_layer || self.selected_layers.contains(&cid),
                tile_count,
            };
            if item.is_active {
                *active_out = Some(item.clone());
            }
            out.push(item);
            if is_group && !collapsed {
                self.append_layer_tree_items(snap, cid, depth + 1, out, active_out);
            }
        }
    }

    fn clear_layer(&mut self, id: NodeId) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(id) else {
            return;
        };
        if node.locked {
            self.status_message = self
                .locale
                .pick("图层已锁定，无法清空", "Layer is locked")
                .to_owned();
            return;
        }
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
                let mut next = (*orig).clone();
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
        let Some(upper_node) = snap.node(upper_id) else {
            return;
        };
        let parent_id = upper_node.parent.unwrap_or(snap.root_id);
        let Some(parent) = snap.node(parent_id) else {
            return;
        };
        let Some(pos) = parent.children.iter().position(|&c| c == upper_id) else {
            return;
        };
        if pos == 0 {
            self.status_message = self
                .locale
                .pick("最底层无法继续向下合并", "Bottom layer cannot merge down")
                .to_owned();
            return;
        }
        let below_id = parent.children[pos - 1];
        let (Some(upper), Some(below)) = (snap.node(upper_id), snap.node(below_id)) else {
            return;
        };
        if upper.locked || below.locked || Self::subtree_has_locked_node(&snap, upper_id) {
            self.status_message = self
                .locale
                .pick("图层已锁定，无法合并", "Layer is locked")
                .to_owned();
            return;
        }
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
                    .map(|b| (*b).clone())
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
            self.selected_layers.remove(&upper_id);
            self.selected_layers.insert(below_id);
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
        self.sync_desktop_trajectory_meta();
        self.committed_dirty = true;
    }

    pub fn begin_pointer(&mut self, sx: f32, sy: f32, pressure: f32, timestamp_ms: f64) {
        if !sx.is_finite() || !sy.is_finite() {
            return;
        }
        self.clear_filter_preview();
        if self.active_fill_spread.is_some() {
            self.clear_fill_spread();
            self.committed_dirty = true;
        }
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
                start_corners: ft.corners,
                start_mesh_points: ft.mesh_points.clone(),
                start_pointer_angle: ptr_vec[1].atan2(ptr_vec[0]),
                start_pointer_dist: ptr_vec[0].hypot(ptr_vec[1]).max(4.0),
            });
            self.drawing_active = true;
            return;
        }

        if let Some((node_id, kind, start_spec, pivot_doc)) =
            self.hit_test_ruler_handle_detailed(sx, sy)
        {
            let start_focused_ruler = self.focused_ruler_layer();
            self.focused_ruler_layer = Some(node_id);
            let start_pointer_angle = (dy - pivot_doc[1]).atan2(dx - pivot_doc[0]);
            self.active_ruler_drag = Some(RulerDragState {
                node_id,
                handle: kind,
                preview_spec: start_spec.clone(),
                start_spec,
                start_focused_ruler,
                start_doc: [dx, dy],
                pivot_doc,
                start_pointer_angle,
            });
            self.hovered_ruler_handle = Some((node_id, kind));
            self.drawing_active = true;
            return;
        }

        if let Some(handle) = self.hit_test_text_edit_handle(dx, dy) {
            if let Some(te) = &mut self.text_edit {
                let (disp_spec, _, _, layout) = te.display_layout();
                let corners = text_box_doc_corners(&disp_spec, &layout);
                match handle {
                    TextBoxHandle::Rotate => {
                        let center = [
                            (corners[0][0] + corners[2][0]) * 0.5,
                            (corners[0][1] + corners[2][1]) * 0.5,
                        ];
                        let start_angle_rad = (dy - center[1]).atan2(dx - center[0]);
                        let orig_rot_deg = te.working_spec.rotation_deg;
                        te.active_drag = Some(TextEditDrag::RotateBox {
                            pivot_doc: center,
                            start_angle_rad,
                            orig_rot_deg,
                        });
                    }
                    TextBoxHandle::TopLeft
                    | TextBoxHandle::TopRight
                    | TextBoxHandle::BottomRight
                    | TextBoxHandle::BottomLeft => {
                        te.active_drag = Some(TextEditDrag::ResizeCorner {
                            handle,
                            start_doc: [dx, dy],
                            orig_x: te.working_spec.x,
                            orig_y: te.working_spec.y,
                            orig_font_size: te.working_spec.font_size,
                            orig_box_w: (layout.local_bounds[2] - layout.local_bounds[0]).max(24.0),
                            orig_box_h: (layout.local_bounds[3] - layout.local_bounds[1]).max(24.0),
                        });
                    }
                    TextBoxHandle::Body => {
                        let zoom = self.zoom.max(0.05);
                        if !text_point_in_box(&disp_spec, &layout, [dx, dy], 0.0) {
                            te.active_drag = Some(TextEditDrag::MoveBox {
                                start_doc: [dx, dy],
                                orig_x: te.working_spec.x,
                                orig_y: te.working_spec.y,
                            });
                        } else {
                            te.preedit = None;
                            let byte_idx = text_hit_test_byte_index(&disp_spec, &layout, [dx, dy]);
                            let dist = (dx - te.last_click_pos[0]).hypot(dy - te.last_click_pos[1]);
                            let is_rapid = timestamp_ms >= te.last_click_ms
                                && (timestamp_ms - te.last_click_ms) <= 450.0
                                && dist <= 8.0 / zoom;
                            te.click_streak = if is_rapid {
                                (te.click_streak % 3) + 1
                            } else {
                                1
                            };
                            te.last_click_ms = timestamp_ms;
                            te.last_click_pos = [dx, dy];
                            match te.click_streak {
                                2 => te.select_word_at(byte_idx),
                                3 => {
                                    te.anchor = 0;
                                    te.caret = te.working_spec.text.len();
                                    te.active_drag = None;
                                }
                                _ => {
                                    te.caret = byte_idx;
                                    te.anchor = byte_idx;
                                    te.active_drag = Some(TextEditDrag::SelectChars);
                                }
                            }
                        }
                    }
                }
                self.drawing_active = true;
                return;
            }
        } else if self.text_edit.is_some() {
            self.commit_text_edit();
            if self.tool == ActiveTool::Text {
                if let Some((hit_id, _)) = self.find_text_layer_at_doc(dx, dy) {
                    self.begin_text_edit(hit_id, false, false, Some([dx, dy]));
                    if let Some(te) = &mut self.text_edit {
                        te.last_click_ms = timestamp_ms;
                        te.last_click_pos = [dx, dy];
                        te.click_streak = 1;
                        te.active_drag = Some(TextEditDrag::SelectChars);
                    }
                    self.drawing_active = true;
                }
            }
            return;
        }

        if dx < 0.0 || dy < 0.0 || dx >= self.canvas_w as f32 || dy >= self.canvas_h as f32 {
            return;
        }
        self.stroke_start_doc = Some([dx, dy]);

        match self.tool {
            ActiveTool::SelectRect => {
                self.active_selection_drag = Some(SelectionDragState::Rect {
                    start: [dx, dy],
                    current: [dx, dy],
                });
                self.drawing_active = true;
            }
            ActiveTool::SelectEllipse => {
                self.active_selection_drag = Some(SelectionDragState::Ellipse {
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
                    let ref_layers = self.resolve_reference_layers(&snap, self.wand_sample_mode);
                    let count = self.selection.apply_magic_wand_with_options(
                        &snap,
                        self.router.store().pool(),
                        (dx as u32, dy as u32),
                        &ref_layers,
                        self.wand_tolerance,
                        self.wand_close_gap_px,
                        self.wand_contiguous,
                        self.selection_op,
                    );
                    self.rebuild_selection_contours();
                    self.status_message = format!(
                        "{} {count} px",
                        self.locale.pick("魔棒选区命中", "Magic wand selected")
                    );
                }
            }
            ActiveTool::SelectionPen | ActiveTool::SelectionEraser => {
                self.drawing_active = true;
                self.stabilizer = Stabilizer::from_sai2_level(self.stabilizer_level);
                self.dab_gen.begin_stroke();
                self.last_doc_pos = Some([dx, dy]);
                self.move_pointer(sx, sy, pressure, timestamp_ms);
            }
            ActiveTool::Gradient => {
                if !self.active_layer_is_visible() {
                    return;
                }
                self.active_gradient_drag = Some(([dx, dy], [dx, dy]));
                self.drawing_active = true;
            }
            ActiveTool::Text => {
                self.begin_or_hit_text_at(dx, dy, timestamp_ms);
            }
            ActiveTool::Eyedropper => {
                if let Some(sampled) = self.sample_color_at_screen(sx, sy) {
                    if self.eyedropper_loupe.is_none() {
                        self.eyedropper_compare_color = Some(self.color);
                    }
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
                if !self.active_layer_is_visible() {
                    self.status_message = self
                        .locale
                        .pick("当前图层已隐藏，无法填充", "Active layer is hidden")
                        .to_owned();
                    return;
                }
                if self.active_fill_spread.is_some() {
                    self.active_fill_spread = None;
                    self.pending_fill_spread_rect = None;
                    let _ = self.sync_committed_cache_full();
                }
                if let Ok(snap) = self.router.store().snapshot("main") {
                    let ref_layers = self.resolve_reference_layers(&snap, self.fill_sample_mode);
                    let ref_layer_u64s: Vec<u64> = ref_layers.iter().map(|id| id.0).collect();
                    let ff = FloodFillParams {
                        reference_layers: ref_layers,
                        target_layer: self.active_layer,
                        seed_points: vec![(dx as u32, dy as u32)],
                        color: self.color,
                        tolerance: self.fill_tolerance,
                        close_gap_px: self.fill_close_gap_px,
                        expand_px: self.fill_expand_px.max(0) as u32,
                        roi: None,
                    };
                    if let Some(mut output) =
                        smart_flood_fill(&snap, self.router.store().pool(), &ff)
                    {
                        if !self.selection.is_empty() {
                            if let Some(sp) = output.spread.take() {
                                let bw = sp.bounds.width as usize;
                                let bh = sp.bounds.height as usize;
                                let mut masked = vec![false; bw * bh];
                                for ly in 0..bh {
                                    let doc_y = (sp.bounds.y + ly as u32) as i32;
                                    for lx in 0..bw {
                                        let doc_x = (sp.bounds.x + lx as u32) as i32;
                                        let idx = ly * bw + lx;
                                        if sp.distances[idx] != u16::MAX
                                            && self.selection.alpha_at(doc_x, doc_y) > 0.0
                                        {
                                            masked[idx] = true;
                                        }
                                    }
                                }
                                if masked.iter().any(|&v| v) {
                                    let sx = (dx as u32).saturating_sub(sp.bounds.x) as usize;
                                    let sy = (dy as u32).saturating_sub(sp.bounds.y) as usize;
                                    let mut seeds = Vec::new();
                                    if sx < bw && sy < bh && masked[sy * bw + sx] {
                                        seeds.push((sx, sy));
                                    } else if let Some((first_idx, _)) =
                                        masked.iter().enumerate().find(|(_, v)| **v)
                                    {
                                        seeds.push((first_idx % bw, first_idx / bw));
                                    }
                                    output.spread =
                                        compute_fill_spread_field(&masked, sp.bounds, &seeds);
                                }
                            }
                        }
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
                            let before_rgba = output.spread.as_ref().map(|spread| {
                                composite_roi(&snap, self.router.store().pool(), spread.bounds)
                            });
                            let commit_res = self.router.store_mut().commit(
                                "main",
                                "参考层封闭填色",
                                AuthorKind::Human,
                                KernelCommand::PatchRasterTiles {
                                    layer_id: self.active_layer,
                                    deltas,
                                    source_meta: None,
                                },
                            );
                            let spread_mask = output.spread.as_ref().map(encode_fill_mask_rle);
                            let effective_roi = output.effective_roi;
                            if let Ok(commit_id) = commit_res {
                                self.record_desktop_flood_fill(
                                    &snap,
                                    self.active_layer,
                                    commit_id.0,
                                    dx as u32,
                                    dy as u32,
                                    &ref_layer_u64s,
                                    self.fill_tolerance,
                                    self.fill_close_gap_px,
                                    self.fill_expand_px.max(0) as u32,
                                    effective_roi,
                                    spread_mask,
                                );
                            }
                            if let (Some(spread), Some(before_rgba)) = (output.spread, before_rgba)
                            {
                                if spread.max_dist >= 2
                                    && !self.replay_mode
                                    && self.free_transform.is_none()
                                {
                                    if let Ok(after_snap) = self.router.store().snapshot("main") {
                                        let after_rgba = composite_roi(
                                            &after_snap,
                                            self.router.store().pool(),
                                            spread.bounds,
                                        );
                                        let duration_secs = (0.11
                                            + (f32::from(spread.max_dist) / 1200.0))
                                            .clamp(0.11, 0.24);
                                        self.active_fill_spread = Some(ActiveFillSpread {
                                            spread,
                                            before_rgba,
                                            after_rgba,
                                            elapsed_secs: 0.0,
                                            duration_secs,
                                        });
                                        self.tick_fill_spread(0.016);
                                        self.thumbnails_dirty = true;
                                        self.status_message = format!(
                                            "{} ({} px)",
                                            self.locale.pick("封闭填色完成", "Flood fill complete"),
                                            output.filled_pixel_count
                                        );
                                        return;
                                    }
                                }
                            }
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
                        if node.locked {
                            self.status_message =
                                self.locale.pick("图层已锁定", "Layer is locked").to_owned();
                            return;
                        }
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
                            let ops: Vec<VectorOp> = strokes
                                .iter()
                                .map(|s| VectorOp::RemoveStroke { stroke_id: s.id })
                                .chain(updated.iter().cloned().map(VectorOp::AddStroke))
                                .collect();
                            let Ok(mut scratch) = Self::rasterize_vector_strokes_bounded_dims(
                                &updated,
                                self.canvas_w,
                                self.canvas_h,
                            ) else {
                                self.status_message = self
                                    .locale
                                    .pick(
                                        "矢量光栅化超出预算，已取消本次编辑",
                                        "Vector rasterization exceeded budget; edit canceled",
                                    )
                                    .to_owned();
                                return;
                            };
                            let mut deltas = Vec::new();
                            for (coord, buf) in scratch.drain() {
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
            ActiveTool::Smudge
            | ActiveTool::Watercolor
            | ActiveTool::Blur
            | ActiveTool::Liquify => {
                if !self.active_layer_is_visible() {
                    self.status_message = self
                        .locale
                        .pick("当前图层已隐藏，无法绘制", "Active layer is hidden")
                        .to_owned();
                    return;
                }
                if let Ok(snap) = self.router.store().snapshot("main") {
                    if let Some(node) = snap.node(self.active_layer) {
                        if node.tiles().is_some() {
                            self.start_wet_mix_or_smudge_stroke(
                                &snap,
                                dx,
                                dy,
                                sx,
                                sy,
                                pressure,
                                timestamp_ms,
                                self.tool != ActiveTool::Liquify,
                            );
                        }
                    }
                }
            }
            ActiveTool::VectorCurve | ActiveTool::VectorLine => {
                if !self.active_layer_is_visible() {
                    return;
                }
                let node_info = self.router.store().snapshot("main").ok().and_then(|s| {
                    s.node(self.active_layer)
                        .map(|n| (n.locked, matches!(n.content, NodeContent::Vector { .. })))
                });
                let Some((is_locked, is_vector)) = node_info else {
                    return;
                };
                if is_locked {
                    self.status_message =
                        self.locale.pick("图层已锁定", "Layer is locked").to_owned();
                    return;
                }
                if !is_vector {
                    self.status_message = self
                        .locale
                        .pick(
                            "请先选中矢量图层再绘制曲线",
                            "Select a Vector layer to draw curves",
                        )
                        .to_owned();
                    return;
                }
                // Double-click near the last point commits the curve/line
                if self.active_vector_curve.len() >= 2 {
                    if let Some(last) = self.active_vector_curve.last() {
                        if (last.x - dx).hypot(last.y - dy) <= 6.0 / self.zoom.max(0.1) {
                            self.commit_active_vector_curve();
                            return;
                        }
                    }
                }
                let is_line = self.tool == ActiveTool::VectorLine;
                let (tilt_x, tilt_y) = self.doc_tilt();
                self.active_vector_curve.push(VectorPoint {
                    x: dx,
                    y: dy,
                    pressure: pressure.clamp(0.1, 1.5),
                    tilt_x,
                    tilt_y,
                    corner: is_line,
                });
                self.status_message = format!(
                    "{} ({} {}) · {}",
                    if is_line {
                        self.locale.pick("折线控制点", "Line vertices")
                    } else {
                        self.locale.pick("曲线控制点", "Curve points")
                    },
                    self.active_vector_curve.len(),
                    self.locale.pick("点", "pts"),
                    self.locale.pick(
                        "Enter 或双击末点确认 / Esc 取消",
                        "Enter/double-click to commit"
                    )
                );
            }
            ActiveTool::VectorEdit | ActiveTool::VectorPressure => {
                let Ok(snap) = self.router.store().snapshot("main") else {
                    return;
                };
                let Some(node) = snap.node(self.active_layer) else {
                    return;
                };
                if node.locked {
                    self.status_message =
                        self.locale.pick("图层已锁定", "Layer is locked").to_owned();
                    return;
                }
                let NodeContent::Vector { strokes, .. } = &node.content else {
                    self.status_message = self
                        .locale
                        .pick("请先选中矢量图层", "Select a Vector layer first")
                        .to_owned();
                    return;
                };
                let pick_radius = 16.0 / self.zoom.max(0.1);
                if self.tool == ActiveTool::VectorEdit {
                    if self.alt_held {
                        if let Some((sid, pt_idx)) =
                            find_nearest_control_point(strokes, [dx, dy], pick_radius)
                        {
                            if let Some(st) = strokes.iter().find(|s| s.id == sid) {
                                if st.points.len() > 2 {
                                    let mut pts = (*st.points).clone();
                                    pts.remove(pt_idx);
                                    let mut updated = st.clone();
                                    updated.points = Arc::new(pts);
                                    self.selected_vector_strokes.clear();
                                    self.selected_vector_strokes.insert(sid);
                                    self.commit_vector_stroke_replace(updated, "删除矢量锚点");
                                    return;
                                }
                            }
                        }
                    } else if self.shift_held {
                        if let Some((sid, pt_idx)) =
                            find_nearest_control_point(strokes, [dx, dy], pick_radius)
                        {
                            self.select_vector_stroke(sid, true);
                            self.selected_vector_anchor = Some((sid, pt_idx));
                            return;
                        }
                        if let Some((sid, after_idx, t, proj)) =
                            find_nearest_stroke_segment(strokes, [dx, dy], pick_radius)
                        {
                            if let Some(st) = strokes.iter().find(|s| s.id == sid) {
                                let p_a = st.points[after_idx];
                                let p_b = st.points[after_idx + 1];
                                let mut pts = (*st.points).clone();
                                pts.insert(
                                    after_idx + 1,
                                    VectorPoint {
                                        x: proj[0],
                                        y: proj[1],
                                        pressure: p_a.pressure + (p_b.pressure - p_a.pressure) * t,
                                        tilt_x: p_a.tilt_x + (p_b.tilt_x - p_a.tilt_x) * t,
                                        tilt_y: p_a.tilt_y + (p_b.tilt_y - p_a.tilt_y) * t,
                                        corner: false,
                                    },
                                );
                                let mut updated = st.clone();
                                updated.points = Arc::new(pts);
                                self.selected_vector_strokes.insert(sid);
                                self.selected_vector_anchor = Some((sid, after_idx + 1));
                                self.commit_vector_stroke_replace(updated, "插入矢量锚点");
                                return;
                            }
                        }
                    }
                    if let Some((sid, pt_idx)) =
                        find_nearest_control_point(strokes, [dx, dy], pick_radius)
                    {
                        if let Some(st) = strokes.iter().find(|s| s.id == sid) {
                            self.selected_vector_strokes.clear();
                            self.selected_vector_strokes.insert(sid);
                            self.selected_vector_anchor = Some((sid, pt_idx));
                            self.active_vector_edit_drag = Some(VectorEditDragState::MoveAnchor {
                                stroke_id: sid,
                                pt_idx,
                                orig_stroke: st.clone(),
                            });
                            self.drawing_active = true;
                        }
                    } else if let Some((sid, _, _, _)) =
                        find_nearest_stroke_segment(strokes, [dx, dy], pick_radius)
                    {
                        self.selected_vector_strokes.clear();
                        self.selected_vector_strokes.insert(sid);
                        self.selected_vector_anchor = None;
                    } else if !self.shift_held && !self.alt_held {
                        self.selected_vector_strokes.clear();
                        self.selected_vector_anchor = None;
                    }
                } else if let Some((sid, pt_idx)) =
                    find_nearest_control_point(strokes, [dx, dy], pick_radius)
                {
                    if let Some(st) = strokes.iter().find(|s| s.id == sid) {
                        self.selected_vector_strokes.clear();
                        self.selected_vector_strokes.insert(sid);
                        self.selected_vector_anchor = Some((sid, pt_idx));
                        let start_pressure = st.points[pt_idx].pressure;
                        self.active_vector_edit_drag = Some(VectorEditDragState::AdjustPressure {
                            stroke_id: sid,
                            pt_idx,
                            start_sy: sy,
                            start_pressure,
                            orig_stroke: st.clone(),
                        });
                        self.drawing_active = true;
                    }
                }
            }
            ActiveTool::Pen
            | ActiveTool::BinaryPen
            | ActiveTool::Pencil
            | ActiveTool::Marker
            | ActiveTool::Airbrush
            | ActiveTool::Eraser => {
                if !self.active_layer_is_visible() {
                    self.status_message = self
                        .locale
                        .pick("当前图层已隐藏，无法绘制", "Active layer is hidden")
                        .to_owned();
                    return;
                }
                let erase = self.is_erase_active();
                if let Ok(snap) = self.router.store().snapshot("main") {
                    let editing_this_mask = self.editing_mask_layer == Some(self.active_layer)
                        && snap
                            .node(self.active_layer)
                            .is_some_and(|n| n.mask_tiles.is_some());
                    if editing_this_mask {
                        let lum = 0.2126 * self.color[0]
                            + 0.7152 * self.color[1]
                            + 0.0722 * self.color[2];
                        let mask_erase = erase || lum < 0.5;
                        if let Ok(session) =
                            LiveStrokeSession::begin_mask(&snap, self.active_layer, mask_erase)
                        {
                            self.live_session = Some(session);
                            self.drawing_active = true;
                            self.stabilizer = Stabilizer::from_sai2_level(self.stabilizer_level);
                            self.predictor.reset();
                            self.dab_gen.begin_stroke();
                            self.stroke_points_count = 0;
                            self.active_stroke_points.clear();
                            self.last_doc_pos = Some([dx, dy]);
                            self.move_pointer(sx, sy, pressure, timestamp_ms);
                            return;
                        }
                    }
                    if !erase
                        && snap
                            .node(self.active_layer)
                            .is_some_and(|n| matches!(n.content, NodeContent::Vector { .. }))
                    {
                        self.stabilizer = Stabilizer::from_sai2_level(self.stabilizer_level);
                        self.predictor.reset();
                        self.active_vector_freehand = Some(Vec::with_capacity(64));
                        self.drawing_active = true;
                        self.last_doc_pos = Some([dx, dy]);
                        self.move_pointer(sx, sy, pressure, timestamp_ms);
                        return;
                    }
                    if !erase
                        && self.brush_blending > 0.001
                        && snap
                            .node(self.active_layer)
                            .is_some_and(|n| n.tiles().is_some())
                    {
                        self.start_wet_mix_or_smudge_stroke(
                            &snap,
                            dx,
                            dy,
                            sx,
                            sy,
                            pressure,
                            timestamp_ms,
                            true,
                        );
                        return;
                    }
                    if let Ok(session) = LiveStrokeSession::begin(&snap, self.active_layer, erase) {
                        self.gpu_live_stroke_active = self.can_start_gpu_live_stroke(&snap, erase);
                        if self.gpu_live_stroke_active {
                            self.gpu_live_stroke_dabs.clear();
                            self.gpu_live_pending_dabs.clear();
                            self.gpu_live_stroke_clear_pending = true;
                        }
                        self.live_session = Some(session);
                        self.drawing_active = true;
                        self.stabilizer = Stabilizer::from_sai2_level(self.stabilizer_level);
                        self.predictor.reset();
                        self.dab_gen.begin_stroke();
                        self.stroke_points_count = 0;
                        self.active_stroke_points.clear();
                        self.last_doc_pos = Some([dx, dy]);
                        self.move_pointer(sx, sy, pressure, timestamp_ms);
                    } else {
                        self.status_message = self
                            .locale
                            .pick(
                                "当前图层不支持栅格擦除，请使用「矢擦」或切换栅格图层",
                                "Active layer is not a Raster layer",
                            )
                            .to_owned();
                    }
                }
            }
        }
    }

    pub fn move_pointer(&mut self, sx: f32, sy: f32, pressure: f32, timestamp_ms: f64) {
        if !self.drawing_active || !sx.is_finite() || !sy.is_finite() {
            return;
        }
        let [dx, dy] = self.screen_to_doc(sx, sy);
        if let Some(ft) = &mut self.free_transform {
            if let Some(drag) = &ft.drag {
                match drag.kind {
                    TransformDragKind::Move => {
                        let ddx = dx - drag.start_doc[0];
                        let ddy = dy - drag.start_doc[1];
                        ft.tx = drag.start_tx + ddx;
                        ft.ty = drag.start_ty + ddy;
                        if ft.mode == TransformMode::MeshWarp {
                            for (dst_p, src_p) in
                                ft.mesh_points.iter_mut().zip(drag.start_mesh_points.iter())
                            {
                                *dst_p = [src_p[0] + ddx, src_p[1] + ddy];
                            }
                            ft.recompute_mesh_homographies();
                        } else if ft.mode == TransformMode::PerspectiveDeform {
                            for (dst_c, src_c) in
                                ft.corners.iter_mut().zip(drag.start_corners.iter())
                            {
                                *dst_c = [src_c[0] + ddx, src_c[1] + ddy];
                            }
                            ft.recompute_homography();
                        } else {
                            ft.sync_corners_from_affine();
                        }
                    }
                    TransformDragKind::Rotate => {
                        let center = [
                            ft.orig_center()[0] + drag.start_tx,
                            ft.orig_center()[1] + drag.start_ty,
                        ];
                        let ang = (dy - center[1]).atan2(dx - center[0]);
                        ft.rotation_rad = drag.start_rot + (ang - drag.start_pointer_angle);
                        ft.sync_corners_from_affine();
                    }
                    TransformDragKind::Corner(idx) => {
                        if ft.mode == TransformMode::PerspectiveDeform {
                            if idx < 4 {
                                ft.corners[idx] = [dx, dy];
                                ft.recompute_homography();
                            }
                        } else {
                            let center = [
                                ft.orig_center()[0] + drag.start_tx,
                                ft.orig_center()[1] + drag.start_ty,
                            ];
                            let cur_dist = (dx - center[0]).hypot(dy - center[1]).max(4.0);
                            let ratio = (cur_dist / drag.start_pointer_dist).clamp(0.1, 8.0);
                            ft.scale_x = (drag.start_sx * ratio).clamp(0.1, 8.0);
                            ft.scale_y = (drag.start_sy * ratio).clamp(0.1, 8.0);
                            ft.sync_corners_from_affine();
                        }
                    }
                    TransformDragKind::MeshPoint(idx) => {
                        if idx < ft.mesh_points.len() {
                            ft.mesh_points[idx] = [dx, dy];
                            ft.recompute_mesh_homographies();
                        }
                    }
                }
            }
            self.sync_free_transform_overlay();
            return;
        }
        if let Some(drag) = &mut self.active_ruler_drag {
            let next_spec = apply_ruler_handle_drag(
                &drag.start_spec,
                drag.handle,
                drag.start_doc,
                [dx, dy],
                drag.pivot_doc,
                drag.start_pointer_angle,
                self.shift_held,
            );
            drag.preview_spec = next_spec;
            let s = &drag.preview_spec;
            self.status_message = match drag.handle {
                RulerHandleKind::Origin => format!(
                    "{} ({:.0}, {:.0})",
                    self.locale.pick("尺规中心", "Ruler Origin"),
                    s.origin[0],
                    s.origin[1]
                ),
                RulerHandleKind::Angle
                | RulerHandleKind::Rotate
                | RulerHandleKind::HorizonRotate => {
                    format!(
                        "{} {:.1}°",
                        self.locale.pick("尺规角度", "Ruler Angle"),
                        s.angle_rad.to_degrees()
                    )
                }
                RulerHandleKind::RadiusX | RulerHandleKind::RadiusY => {
                    format!(
                        "{} {:.0}×{:.0}",
                        self.locale.pick("椭圆轴", "Ellipse Radii"),
                        s.radii[0],
                        s.radii[1]
                    )
                }
                RulerHandleKind::VpA | RulerHandleKind::HorizonMove => {
                    format!("VP1 ({:.0}, {:.0})", s.vp_a[0], s.vp_a[1])
                }
                RulerHandleKind::VpB => format!("VP2 ({:.0}, {:.0})", s.vp_b[0], s.vp_b[1]),
                RulerHandleKind::VpC => format!("VP3 ({:.0}, {:.0})", s.vp_c[0], s.vp_c[1]),
            };
            return;
        }
        if let Some(mut te) = self.text_edit.take() {
            let mut needs_preview_rebuild = false;
            if let Some(drag) = &te.active_drag {
                match drag.clone() {
                    TextEditDrag::SelectChars => {
                        te.preedit = None;
                        let (disp_spec, _, _, layout) = te.display_layout();
                        te.caret = text_hit_test_byte_index(&disp_spec, &layout, [dx, dy]);
                    }
                    TextEditDrag::MoveBox {
                        start_doc,
                        orig_x,
                        orig_y,
                    } => {
                        te.working_spec.x = orig_x + (dx - start_doc[0]);
                        te.working_spec.y = orig_y + (dy - start_doc[1]);
                        needs_preview_rebuild = true;
                    }
                    TextEditDrag::ResizeCorner {
                        handle,
                        start_doc,
                        orig_x,
                        orig_y,
                        orig_font_size,
                        orig_box_w,
                        orig_box_h,
                    } => {
                        let v = [dx - start_doc[0], dy - start_doc[1]];
                        let (s, c) = te.working_spec.rotation_deg.to_radians().sin_cos();
                        let rx = v[0] * c + v[1] * s;
                        let ry = -v[0] * s + v[1] * c;
                        let lx = if te.working_spec.flip_x { -rx } else { rx };
                        let ly = if te.working_spec.flip_y { -ry } else { ry };
                        let sign_x = match handle {
                            TextBoxHandle::TopRight | TextBoxHandle::BottomRight => 1.0,
                            _ => -1.0,
                        };
                        let sign_y = match handle {
                            TextBoxHandle::BottomLeft | TextBoxHandle::BottomRight => 1.0,
                            _ => -1.0,
                        };
                        if self.shift_held {
                            let scale =
                                ((orig_box_w + sign_x * lx) / orig_box_w.max(16.0)).clamp(0.2, 8.0);
                            te.working_spec.font_size = (orig_font_size * scale).clamp(8.0, 480.0);
                            if te.working_spec.box_width.is_some() {
                                te.working_spec.box_width =
                                    Some((orig_box_w * scale).clamp(24.0, 4096.0));
                            }
                            if te.working_spec.box_height.is_some() {
                                te.working_spec.box_height =
                                    Some((orig_box_h * scale).clamp(24.0, 4096.0));
                            }
                        } else {
                            let new_w = (orig_box_w + sign_x * lx).clamp(24.0, 4096.0);
                            let new_h = (orig_box_h + sign_y * ly).clamp(24.0, 4096.0);
                            let shift_lx = if matches!(
                                handle,
                                TextBoxHandle::TopLeft | TextBoxHandle::BottomLeft
                            ) {
                                orig_box_w - new_w
                            } else {
                                0.0
                            };
                            let shift_ly = if matches!(
                                handle,
                                TextBoxHandle::TopLeft | TextBoxHandle::TopRight
                            ) {
                                orig_box_h - new_h
                            } else {
                                0.0
                            };
                            let sx = if te.working_spec.flip_x {
                                -shift_lx
                            } else {
                                shift_lx
                            };
                            let sy_local = if te.working_spec.flip_y {
                                -shift_ly
                            } else {
                                shift_ly
                            };
                            te.working_spec.x = orig_x + (sx * c - sy_local * s);
                            te.working_spec.y = orig_y + (sx * s + sy_local * c);
                            te.working_spec.box_width = Some(new_w);
                            te.working_spec.box_height = Some(new_h);
                        }
                        needs_preview_rebuild = true;
                    }
                    TextEditDrag::RotateBox {
                        pivot_doc,
                        start_angle_rad,
                        orig_rot_deg,
                    } => {
                        let angle_now = (dy - pivot_doc[1]).atan2(dx - pivot_doc[0]);
                        let mut deg = orig_rot_deg + (angle_now - start_angle_rad).to_degrees();
                        if self.shift_held {
                            deg = (deg / 15.0).round() * 15.0;
                        }
                        while deg > 180.0 {
                            deg -= 360.0;
                        }
                        while deg < -180.0 {
                            deg += 360.0;
                        }
                        te.working_spec.rotation_deg = deg;
                        needs_preview_rebuild = true;
                    }
                }
            }
            self.text_edit = Some(te);
            if needs_preview_rebuild {
                self.rebuild_text_edit_preview();
            }
            return;
        }
        if let Some(drag) = &mut self.active_vector_edit_drag {
            match drag {
                VectorEditDragState::MoveAnchor {
                    pt_idx,
                    orig_stroke,
                    ..
                } => {
                    let mut pts = (*orig_stroke.points).clone();
                    if let Some(pt) = pts.get_mut(*pt_idx) {
                        pt.x = dx;
                        pt.y = dy;
                        orig_stroke.points = Arc::new(pts);
                    }
                }
                VectorEditDragState::AdjustPressure {
                    pt_idx,
                    start_sy,
                    start_pressure,
                    orig_stroke,
                    ..
                } => {
                    let next_p = (*start_pressure + (*start_sy - sy) * 0.012).clamp(0.05, 2.5);
                    let mut pts = (*orig_stroke.points).clone();
                    if let Some(pt) = pts.get_mut(*pt_idx) {
                        pt.pressure = next_p;
                        orig_stroke.points = Arc::new(pts);
                    }
                }
            }
            return;
        }
        if self.active_vector_freehand.is_some() {
            if self.tool == ActiveTool::Liquify && self.smudge_dirty {
                let prev = self.last_doc_pos.unwrap_or([dx, dy]);
                self.last_doc_pos = Some([dx, dy]);
                self.apply_liquify_step([dx, dy], [dx - prev[0], dy - prev[1]]);
                return;
            }
            let [sdx, sdy] = self.snap_point_with_active_rulers([dx, dy]);
            let (tilt_x, tilt_y) = self.doc_tilt();
            let sp = self.stabilizer.push(StrokePoint {
                x: sdx,
                y: sdy,
                pressure,
                tilt_x,
                tilt_y,
                time_ms: timestamp_ms,
            });
            self.last_doc_pos = Some([sp.x, sp.y]);
            if let Some(pts) = &mut self.active_vector_freehand {
                if pts
                    .last()
                    .is_none_or(|p| (p.x - sp.x).hypot(p.y - sp.y) >= 1.0)
                {
                    pts.push(VectorPoint {
                        x: sp.x,
                        y: sp.y,
                        pressure: sp.pressure,
                        tilt_x: sp.tilt_x,
                        tilt_y: sp.tilt_y,
                        corner: false,
                    });
                }
            }
            return;
        }
        if let Some((_, current)) = &mut self.active_gradient_drag {
            *current = [dx, dy];
            return;
        }
        if matches!(
            self.tool,
            ActiveTool::SelectionPen | ActiveTool::SelectionEraser
        ) {
            let erase = self.tool == ActiveTool::SelectionEraser;
            if self.tool == ActiveTool::Liquify && self.smudge_dirty {
                let prev = self.last_doc_pos.unwrap_or([dx, dy]);
                self.last_doc_pos = Some([dx, dy]);
                self.apply_liquify_step([dx, dy], [dx - prev[0], dy - prev[1]]);
                return;
            }
            let [sdx, sdy] = self.snap_point_with_active_rulers([dx, dy]);
            let (tilt_x, tilt_y) = self.doc_tilt();
            let sp = self.stabilizer.push(StrokePoint {
                x: sdx,
                y: sdy,
                pressure,
                tilt_x,
                tilt_y,
                time_ms: timestamp_ms,
            });
            let preset = self.current_preset();
            let dabs = self.dab_gen.add_point(&preset, self.color, sp);
            let sym_dabs = expand_symmetry_dabs(&dabs, &self.symmetry);
            for dab in sym_dabs {
                self.selection
                    .paint_disk(dab.x, dab.y, dab.radius, self.brush_hardness, erase);
            }
            self.rebuild_selection_contours();
            self.last_doc_pos = Some([sdx, sdy]);
            return;
        }
        if let Some(drag) = &mut self.active_selection_drag {
            let clamped = [
                dx.clamp(0.0, self.canvas_w as f32),
                dy.clamp(0.0, self.canvas_h as f32),
            ];
            match drag {
                SelectionDragState::Rect { current, .. }
                | SelectionDragState::Ellipse { current, .. } => *current = clamped,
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
        if self.tool == ActiveTool::Liquify && self.gpu_liquify_session.is_some() {
            let prev = self.last_doc_pos.unwrap_or([dx, dy]);
            self.last_doc_pos = Some([dx, dy]);
            self.gpu_liquify_pending_dabs.push(GpuLiquifyDab {
                center: [dx, dy],
                delta: [dx - prev[0], dy - prev[1]],
                params: LiquifyParams {
                    mode: self.liquify_mode,
                    radius: self.brush_radius.max(4.0),
                    strength: self.liquify_strength,
                },
            });
            return;
        }
        if self.tool == ActiveTool::Liquify && self.smudge_dirty {
            let prev = self.last_doc_pos.unwrap_or([dx, dy]);
            self.last_doc_pos = Some([dx, dy]);
            self.apply_liquify_step([dx, dy], [dx - prev[0], dy - prev[1]]);
            return;
        }
        let [sdx, sdy] = self.snap_point_with_active_rulers([dx, dy]);
        self.last_doc_pos = Some([sdx, sdy]);

        if self.gpu_wet_mix_session.is_some() {
            let (tilt_x, tilt_y) = self.doc_tilt();
            let sp = self.stabilizer.push(StrokePoint {
                x: sdx,
                y: sdy,
                pressure,
                tilt_x,
                tilt_y,
                time_ms: timestamp_ms,
            });
            self.stroke_points_count += 1;
            self.active_stroke_points.push(sp);
            let preset = self.current_preset();
            let dabs = self.dab_gen.add_point(&preset, self.color, sp);
            let sym_dabs = expand_symmetry_dabs(&dabs, &self.symmetry);
            self.gpu_wet_mix_pending_dabs.extend(sym_dabs);
            return;
        }

        if self.smudge_dirty {
            let (tilt_x, tilt_y) = self.doc_tilt();
            let sp = self.stabilizer.push(StrokePoint {
                x: sdx,
                y: sdy,
                pressure,
                tilt_x,
                tilt_y,
                time_ms: timestamp_ms,
            });
            self.stroke_points_count += 1;
            self.active_stroke_points.push(sp);
            let preset = self.current_preset();
            let dabs = self.dab_gen.add_point(&preset, self.color, sp);
            let sym_dabs = expand_symmetry_dabs(&dabs, &self.symmetry);
            self.apply_smudge_dabs(&sym_dabs);
            return;
        }

        let (tilt_x, tilt_y) = self.doc_tilt();
        let sp = self.stabilizer.push(StrokePoint {
            x: sdx,
            y: sdy,
            pressure,
            tilt_x,
            tilt_y,
            time_ms: timestamp_ms,
        });
        self.predictor.push(sp);
        self.stroke_points_count += 1;
        self.active_stroke_points.push(sp);

        let preset = self.current_preset();
        let dab_color = if self
            .live_session
            .as_ref()
            .is_some_and(LiveStrokeSession::is_mask_mode)
        {
            [1.0, 1.0, 1.0, 1.0]
        } else {
            self.color
        };
        let mut raw_dabs = self.dab_gen.add_point(&preset, dab_color, sp);
        if self.tool == ActiveTool::BinaryPen {
            for d in &mut raw_dabs {
                d.binary_mode = true;
            }
        }
        let dabs = expand_symmetry_dabs(&raw_dabs, &self.symmetry);
        if self.gpu_live_stroke_active {
            if !dabs.is_empty() {
                self.gpu_live_pending_dabs
                    .extend(dabs.iter().map(GpuLiveDab::from_brush_dab));
                self.gpu_live_stroke_dabs.extend(dabs);
            }
            return;
        }
        let resolved_tip = self.resolve_active_tip();
        let custom_tip = resolved_tip.as_ref();
        let can_gpu = self.can_use_gpu_brush(
            custom_tip,
            (!self.selection.is_empty()).then_some(&self.selection),
            &dabs,
        );
        {
            let sel_ref = (!self.selection.is_empty()).then_some(&self.selection);
            let gpu_opt = if can_gpu {
                self.gpu_engine.clone()
            } else {
                None
            };
            if let Ok(snap) = self.router.store().snapshot("main") {
                if let Some(session) = &mut self.live_session {
                    if let Some(gpu) = gpu_opt {
                        session.paint_dabs_with_tile_accelerator(
                            &snap,
                            self.router.store().pool(),
                            &dabs,
                            |coord, tile, tile_dabs, erase, lock_alpha| {
                                gpu.dispatch_brush_dabs_on_tile(
                                    tile, coord, tile_dabs, erase, lock_alpha,
                                )
                                .ok()
                            },
                        );
                    } else {
                        session.paint_dabs_masked_with_assets(
                            &snap,
                            self.router.store().pool(),
                            &dabs,
                            sel_ref,
                            None,
                            custom_tip,
                        );
                    }
                }
            }
        }
        for dab in &dabs {
            self.accumulate_dab_dirty_for_dab(dab);
        }
    }

    pub fn end_pointer(&mut self) {
        if !self.drawing_active {
            return;
        }
        self.drawing_active = false;
        self.stroke_start_doc = None;

        if let Some(ft) = &mut self.free_transform {
            ft.drag = None;
            return;
        }
        if let Some(te) = &mut self.text_edit {
            te.active_drag = None;
            return;
        }

        if let Some(drag) = self.active_ruler_drag.take() {
            if drag.preview_spec != drag.start_spec {
                let next_seq = self
                    .router
                    .store()
                    .snapshot("main")
                    .map_or(1, |s| Self::next_ruler_focus_seq(&s));
                let mut committed = drag.preview_spec;
                committed.focus_seq = next_seq;
                self.update_ruler_layer_with_focus(
                    drag.node_id,
                    committed,
                    drag.start_focused_ruler,
                    true,
                );
            } else if drag.start_focused_ruler != Some(drag.node_id) {
                self.commit_ruler_focus_only(drag.start_focused_ruler, drag.node_id);
            }
            self.hovered_ruler_handle = self
                .cursor_screen_pos
                .and_then(|[cx, cy]| self.hit_test_ruler_handle_screen(cx, cy));
            return;
        }

        if let Some((start, end)) = self.active_gradient_drag.take() {
            self.commit_gradient(start, end);
            return;
        }

        if matches!(
            self.tool,
            ActiveTool::SelectionPen | ActiveTool::SelectionEraser
        ) {
            let erase = self.tool == ActiveTool::SelectionEraser;
            let preset = self.current_preset();
            for sp in self.stabilizer.flush_tail() {
                for dab in self.dab_gen.add_point(&preset, self.color, sp) {
                    for sd in expand_symmetry_dabs(std::slice::from_ref(&dab), &self.symmetry) {
                        self.selection.paint_disk(
                            sd.x,
                            sd.y,
                            sd.radius,
                            self.brush_hardness,
                            erase,
                        );
                    }
                }
            }
            for dab in self.dab_gen.finish_stroke(&preset, self.color) {
                for sd in expand_symmetry_dabs(std::slice::from_ref(&dab), &self.symmetry) {
                    self.selection
                        .paint_disk(sd.x, sd.y, sd.radius, self.brush_hardness, erase);
                }
            }
            self.rebuild_selection_contours();
            return;
        }

        if let Some(drag) = self.active_vector_edit_drag.take() {
            match drag {
                VectorEditDragState::MoveAnchor { orig_stroke, .. } => {
                    self.commit_vector_stroke_replace(orig_stroke, "移动矢量锚点");
                }
                VectorEditDragState::AdjustPressure { orig_stroke, .. } => {
                    self.commit_vector_stroke_replace(orig_stroke, "调整矢量笔压");
                }
            }
            return;
        }

        if let Some(mut raw_pts) = self.active_vector_freehand.take() {
            for sp in self.stabilizer.flush_tail() {
                raw_pts.push(VectorPoint {
                    x: sp.x,
                    y: sp.y,
                    pressure: sp.pressure,
                    tilt_x: sp.tilt_x,
                    tilt_y: sp.tilt_y,
                    corner: false,
                });
            }
            if !raw_pts.is_empty() {
                if raw_pts.len() == 1 {
                    let p0 = raw_pts[0];
                    raw_pts.push(VectorPoint {
                        x: p0.x + 0.25,
                        y: p0.y,
                        ..p0
                    });
                }
                let simplified = simplify_polyline_rdp(&raw_pts, 1.5);
                if self.symmetry.mode == SymmetryMode::None {
                    let preset_id = self.current_preset().id;
                    let style = self.active_vector_stroke_style(&preset_id);
                    let sid = self.router.store_mut().alloc_stroke_id();
                    let stroke = VectorStroke {
                        id: sid,
                        brush_preset_id: preset_id,
                        color: self.color,
                        width: self.brush_radius * 2.0,
                        opacity: None,
                        style,
                        points: Arc::new(simplified),
                    };
                    self.commit_vector_stroke_add(stroke, "矢量手绘笔迹");
                } else {
                    let preset_id = self.current_preset().id;
                    let style = self.active_vector_stroke_style(&preset_id);
                    let count = expand_symmetry_point([0.0, 0.0], &self.symmetry)
                        .len()
                        .max(1);
                    let mut strokes_pts = vec![Vec::with_capacity(simplified.len()); count];
                    for p in &simplified {
                        for (mp, target) in expand_symmetry_point([p.x, p.y], &self.symmetry)
                            .into_iter()
                            .zip(strokes_pts.iter_mut())
                        {
                            target.push(VectorPoint {
                                x: mp[0],
                                y: mp[1],
                                ..*p
                            });
                        }
                    }
                    for pts in strokes_pts {
                        let sid = self.router.store_mut().alloc_stroke_id();
                        let stroke = VectorStroke {
                            id: sid,
                            brush_preset_id: preset_id.clone(),
                            color: self.color,
                            width: self.brush_radius * 2.0,
                            opacity: None,
                            style: style.clone(),
                            points: Arc::new(pts),
                        };
                        self.commit_vector_stroke_add(stroke, "矢量对称手绘");
                    }
                }
            }
            return;
        }

        if let Some(drag) = self.active_selection_drag.take() {
            match drag {
                SelectionDragState::Rect { start, current } => {
                    let x0 = start[0]
                        .min(current[0])
                        .floor()
                        .clamp(0.0, self.canvas_w as f32) as u32;
                    let y0 = start[1]
                        .min(current[1])
                        .floor()
                        .clamp(0.0, self.canvas_h as f32) as u32;
                    let x1 = start[0]
                        .max(current[0])
                        .ceil()
                        .clamp(0.0, self.canvas_w as f32) as u32;
                    let y1 = start[1]
                        .max(current[1])
                        .ceil()
                        .clamp(0.0, self.canvas_h as f32) as u32;
                    if x1 > x0 && y1 > y0 {
                        self.selection
                            .apply_rect(RectU32::new(x0, y0, x1 - x0, y1 - y0), self.selection_op);
                    } else if self.selection_op == SelectionOp::Replace {
                        self.selection.clear();
                    }
                }
                SelectionDragState::Ellipse { start, current } => {
                    let cx = (start[0] + current[0]) * 0.5;
                    let cy = (start[1] + current[1]) * 0.5;
                    let rx = (current[0] - start[0]).abs() * 0.5;
                    let ry = (current[1] - start[1]).abs() * 0.5;
                    if rx >= 0.5 && ry >= 0.5 {
                        self.selection
                            .apply_ellipse(cx, cy, rx, ry, self.selection_op);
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

        if self.tool == ActiveTool::Eyedropper
            && self.gpu_wet_mix_session.is_none()
            && !self.smudge_dirty
            && self.live_session.is_none()
            && !self.gpu_live_stroke_active
        {
            self.eyedropper_loupe = None;
            self.eyedropper_compare_color = None;
            return;
        }

        if let Some(doc) = self.last_doc_pos.take() {
            if self.is_doc_point_in_bounds(doc) {
                self.last_stroke_end_doc = Some(doc);
            } else {
                self.last_stroke_end_doc = None;
            }
        }

        if self.gpu_wet_mix_session.is_some() {
            let preset = self.current_preset();
            let tail = self.stabilizer.flush_tail();
            let mut dabs = Vec::new();
            for pt in tail {
                self.stroke_points_count += 1;
                self.active_stroke_points.push(pt);
                dabs.extend(self.dab_gen.add_point(&preset, self.color, pt));
            }
            dabs.extend(self.dab_gen.finish_stroke(&preset, self.color));
            if !dabs.is_empty() {
                let sym_dabs = expand_symmetry_dabs(&dabs, &self.symmetry);
                self.gpu_wet_mix_pending_dabs.extend(sym_dabs);
            }
            let pending = std::mem::take(&mut self.gpu_wet_mix_pending_dabs);
            let pending_tiles = self.collect_pending_gpu_wet_mix_tiles(&pending);
            self.dab_gen.end_stroke();
            self.predictor.reset();
            let recorded_pts = std::mem::take(&mut self.active_stroke_points);
            let cfg = self.gpu_wet_mix_config;
            let touched = std::mem::take(&mut self.gpu_wet_mix_touched);
            let target_layer = self.gpu_wet_mix_layer.take().unwrap_or(self.active_layer);
            let _seed_snap = self.gpu_wet_mix_seed_snapshot.take();
            let baseline = std::mem::take(&mut self.gpu_wet_mix_baseline);

            if let Some(session) = self.gpu_wet_mix_session.take() {
                let loc = self.locale;
                match session.finish_with_tail_readback(pending_tiles, &pending) {
                    Ok((tiles, final_state)) => {
                        let Ok(snap) = self.router.store().snapshot("main") else {
                            self.committed_dirty = true;
                            self.status_message = loc
                                .pick(
                                    "混色提交失败：画布快照不可用",
                                    "Wet-mix commit failed: snapshot unavailable",
                                )
                                .to_owned();
                            return;
                        };
                        let Some(target_node) = snap.node(target_layer) else {
                            self.committed_dirty = true;
                            self.status_message = loc
                                .pick(
                                    "混色提交取消：目标图层已移除",
                                    "Wet-mix commit canceled: target layer removed",
                                )
                                .to_owned();
                            return;
                        };
                        if target_node.locked || target_node.tiles().is_none() {
                            self.committed_dirty = true;
                            self.status_message = loc
                                .pick(
                                    "混色提交取消：目标图层已锁定或不可编辑",
                                    "Wet-mix commit canceled: layer locked or non-raster",
                                )
                                .to_owned();
                            return;
                        }
                        let existing = target_node.tiles().cloned().unwrap_or_default();
                        let conflict = tiles.iter().any(|(coord, _)| {
                            baseline
                                .get(coord)
                                .copied()
                                .unwrap_or_else(|| existing.get(coord).copied())
                                != existing.get(coord).copied()
                        });
                        if conflict {
                            self.committed_dirty = true;
                            self.status_message = loc
                                .pick(
                                    "混色提交冲突：绘制期间图层瓦片已变更",
                                    "Wet-mix commit conflict: tiles changed mid-stroke",
                                )
                                .to_owned();
                            return;
                        }

                        self.smudge_state = final_state;
                        let mut deltas = Vec::new();
                        for (coord, buf) in tiles {
                            let before = baseline
                                .get(&coord)
                                .copied()
                                .unwrap_or_else(|| existing.get(&coord).copied());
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
                            let label = match self.tool {
                                ActiveTool::Watercolor => "水彩混色笔迹",
                                ActiveTool::Smudge => "涂抹笔迹",
                                _ => "混色笔迹",
                            };
                            match self.router.store_mut().commit(
                                "main",
                                label,
                                AuthorKind::Human,
                                KernelCommand::PatchRasterTiles {
                                    layer_id: target_layer,
                                    deltas,
                                    source_meta: None,
                                },
                            ) {
                                Ok(_) => {
                                    if !recorded_pts.is_empty() {
                                        let (preset_id, mix_kind) = match self.tool {
                                            ActiveTool::Smudge => {
                                                ("smudge", saier_timelapse::RecordedMixKind::Smudge)
                                            }
                                            _ => (
                                                "watercolor",
                                                saier_timelapse::RecordedMixKind::Watercolor,
                                            ),
                                        };
                                        self.record_completed_stroke_trajectory(
                                            target_layer.0,
                                            preset_id,
                                            self.brush_radius,
                                            self.brush_opacity,
                                            self.brush_hardness,
                                            false,
                                            &recorded_pts,
                                        );
                                        self.trajectory.set_last_mix_op(
                                            saier_timelapse::RecordedMixOp {
                                                kind: mix_kind,
                                                strength_u8: (cfg.strength.clamp(0.0, 1.0) * 255.0)
                                                    .round()
                                                    as u8,
                                                hardness_u8: (cfg.hardness.clamp(0.0, 1.0) * 255.0)
                                                    .round()
                                                    as u8,
                                                persistence_u8: (cfg.persistence.clamp(0.0, 1.0)
                                                    * 255.0)
                                                    .round()
                                                    as u8,
                                                blending_u8: (cfg.blending.clamp(0.0, 1.0) * 255.0)
                                                    .round()
                                                    as u8,
                                                dilution_u8: (cfg.dilution.clamp(0.0, 1.0) * 255.0)
                                                    .round()
                                                    as u8,
                                                keep_opacity: cfg.keep_opacity,
                                                color_amount_u8: (self
                                                    .brush_color_amount
                                                    .clamp(0.0, 1.0)
                                                    * 255.0)
                                                    .round()
                                                    as u8,
                                            },
                                        );
                                    }
                                    for coord in &touched {
                                        let (ox, oy) = coord.pixel_origin();
                                        let x0 = ox.max(0) as u32;
                                        let y0 = oy.max(0) as u32;
                                        let x1 = (ox + TILE_SIZE as i32).min(self.canvas_w as i32)
                                            as u32;
                                        let y1 = (oy + TILE_SIZE as i32).min(self.canvas_h as i32)
                                            as u32;
                                        if x1 > x0 && y1 > y0 {
                                            let rect = RectU32::new(x0, y0, x1 - x0, y1 - y0);
                                            self.accumulate_live_dirty(rect);
                                            self.navigator_dirty_rects.push(rect);
                                        }
                                    }
                                    self.thumbnails_dirty = true;
                                }
                                Err(err) => {
                                    self.committed_dirty = true;
                                    self.status_message = format!(
                                        "{}: {err}",
                                        loc.pick("混色提交失败", "Wet-mix commit failed")
                                    );
                                }
                            }
                        }
                    }
                    Err(err) => {
                        self.committed_dirty = true;
                        self.status_message = format!(
                            "{}: {err}",
                            loc.pick("GPU 混色回读失败", "GPU wet-mix readback failed")
                        );
                    }
                }
            }
            return;
        }

        let mut smudge_target_layer = self.active_layer;
        if let Some(mut session) = self.gpu_liquify_session.take() {
            let target_layer = self.gpu_liquify_layer.take().unwrap_or(self.active_layer);
            let seed_snap = self.gpu_liquify_seed_snapshot.take();
            let pending = std::mem::take(&mut self.gpu_liquify_pending_dabs);
            self.gpu_liquify_reblit_coords.clear();
            let loc = self.locale;
            let mut overflowed = session.is_capacity_exceeded();
            if !overflowed && !pending.is_empty() {
                if let Some(pending_tiles) = self.collect_pending_gpu_liquify_tiles(
                    &session,
                    &pending,
                    target_layer,
                    seed_snap.as_ref(),
                ) {
                    if let Some(gpu) = &self.gpu_engine {
                        let mut encoder =
                            gpu.device
                                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                                    label: Some("saier-gpu-liquify-tail"),
                                });
                        for tile in pending_tiles {
                            if !session.ensure_tile_uploaded_with_encoder(Some(&mut encoder), tile)
                            {
                                overflowed = true;
                                break;
                            }
                        }
                        if !overflowed && !session.is_capacity_exceeded() {
                            session.reset_step_cursor();
                            let _ = session.record_dabs_staged(&mut encoder, &pending);
                            gpu.queue.submit(Some(encoder.finish()));
                        } else {
                            overflowed = true;
                        }
                    }
                } else {
                    overflowed = true;
                }
            }
            if overflowed {
                smudge_target_layer = target_layer;
                self.spill_gpu_liquify_session_to_cpu(session, target_layer, &pending);
            } else {
                match session.finish_and_readback_tiles() {
                    Ok(tiles) => {
                        if let Ok(snap) = self.router.store().snapshot("main") {
                            let Some(target_node) = snap.node(target_layer) else {
                                self.committed_dirty = true;
                                return;
                            };
                            if target_node.locked || target_node.tiles().is_none() {
                                self.committed_dirty = true;
                                self.status_message = loc
                                    .pick(
                                        "液化提交取消：目标图层已锁定或不可编辑",
                                        "Liquify commit canceled: layer locked or non-raster",
                                    )
                                    .to_owned();
                                return;
                            }
                            let existing = target_node.tiles().cloned().unwrap_or_default();
                            let mut deltas = Vec::new();
                            let mut changed_coords = Vec::new();
                            for (coord, buf) in tiles {
                                let before = existing.get(&coord).copied();
                                let after = self.router.store_mut().pool_mut().insert(buf);
                                if before != after {
                                    changed_coords.push(coord);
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
                                    loc.pick("液化变形", "Liquify"),
                                    AuthorKind::Human,
                                    KernelCommand::PatchRasterTiles {
                                        layer_id: target_layer,
                                        deltas,
                                        source_meta: None,
                                    },
                                );
                                if self.is_tiled_canvas() {
                                    for coord in changed_coords {
                                        self.tiled_dirty_coords.insert(coord);
                                    }
                                } else {
                                    self.committed_dirty = true;
                                }
                                self.refresh_layer_thumbnails();
                            }
                        } else {
                            self.committed_dirty = true;
                        }
                    }
                    Err(err) => {
                        self.committed_dirty = true;
                        self.status_message = format!(
                            "{}: {err}",
                            loc.pick("GPU 液化回读失败", "GPU liquify readback failed")
                        );
                    }
                }
                return;
            }
        }

        if self.smudge_dirty {
            if self.tool != ActiveTool::Liquify {
                let preset = self.current_preset();
                let tail = self.stabilizer.flush_tail();
                let mut dabs = Vec::new();
                for pt in tail {
                    self.stroke_points_count += 1;
                    self.active_stroke_points.push(pt);
                    dabs.extend(self.dab_gen.add_point(&preset, self.color, pt));
                }
                dabs.extend(self.dab_gen.finish_stroke(&preset, self.color));
                if !dabs.is_empty() {
                    let sym_dabs = expand_symmetry_dabs(&dabs, &self.symmetry);
                    self.apply_smudge_dabs(&sym_dabs);
                }
            } else {
                self.dab_gen.end_stroke();
            }
            self.smudge_dirty = false;
            self.smudge_sample_tiles.clear();
            let touched = std::mem::take(&mut self.smudge_touched);
            let mut smudge_tiles = std::mem::take(&mut self.smudge_tiles);
            let recorded_pts = std::mem::take(&mut self.active_stroke_points);
            if let Ok(snap) = self.router.store().snapshot("main") {
                let existing = snap
                    .node(smudge_target_layer)
                    .and_then(|n| n.tiles())
                    .cloned()
                    .unwrap_or_default();
                let mut deltas = Vec::new();
                for coord in touched {
                    let Some(mut buf) = smudge_tiles.remove(&coord) else {
                        continue;
                    };
                    let before = existing.get(&coord).copied();
                    if !self.selection.is_empty()
                        && !matches!(self.tool, ActiveTool::Liquify | ActiveTool::Blur)
                    {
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
                    let label = match self.tool {
                        ActiveTool::Watercolor => "水彩混色笔迹",
                        ActiveTool::Blur => "模糊柔化",
                        ActiveTool::Liquify => "液化变形",
                        ActiveTool::Smudge => "涂抹笔迹",
                        _ => "混色笔迹",
                    };
                    let _ = self.router.store_mut().commit(
                        "main",
                        label,
                        AuthorKind::Human,
                        KernelCommand::PatchRasterTiles {
                            layer_id: smudge_target_layer,
                            deltas,
                            source_meta: None,
                        },
                    );
                    if self.tool != ActiveTool::Liquify && !recorded_pts.is_empty() {
                        let (preset_id, mix_kind) = match self.tool {
                            ActiveTool::Blur => ("blur", saier_timelapse::RecordedMixKind::Blur),
                            ActiveTool::Smudge => {
                                ("smudge", saier_timelapse::RecordedMixKind::Smudge)
                            }
                            _ => ("watercolor", saier_timelapse::RecordedMixKind::Watercolor),
                        };
                        let cfg = self.active_smudge_config();
                        let strength = if self.tool == ActiveTool::Blur {
                            self.brush_opacity.clamp(0.1, 1.0)
                        } else {
                            cfg.strength
                        };
                        self.record_completed_stroke_trajectory(
                            smudge_target_layer.0,
                            preset_id,
                            self.brush_radius,
                            self.brush_opacity,
                            self.brush_hardness,
                            false,
                            &recorded_pts,
                        );
                        self.trajectory
                            .set_last_mix_op(saier_timelapse::RecordedMixOp {
                                kind: mix_kind,
                                strength_u8: (strength.clamp(0.0, 1.0) * 255.0).round() as u8,
                                hardness_u8: (cfg.hardness.clamp(0.0, 1.0) * 255.0).round() as u8,
                                persistence_u8: (cfg.persistence.clamp(0.0, 1.0) * 255.0).round()
                                    as u8,
                                blending_u8: (cfg.blending.clamp(0.0, 1.0) * 255.0).round() as u8,
                                dilution_u8: (cfg.dilution.clamp(0.0, 1.0) * 255.0).round() as u8,
                                keep_opacity: cfg.keep_opacity,
                                color_amount_u8: (self.brush_color_amount.clamp(0.0, 1.0) * 255.0)
                                    .round() as u8,
                            });
                    }
                    if self.selection.is_empty() {
                        self.thumbnails_dirty = true;
                    } else {
                        self.committed_dirty = true;
                    }
                }
            }
            return;
        }

        // Catch up any remaining lag from SAI2 weighted/pull-string stabilizer on pen-up,
        // then flush the pending 1-point-lag Catmull-Rom tail segment.
        let tail = self.stabilizer.flush_tail();
        {
            let preset = self.current_preset();
            let dab_color = if self
                .live_session
                .as_ref()
                .is_some_and(LiveStrokeSession::is_mask_mode)
            {
                [1.0, 1.0, 1.0, 1.0]
            } else {
                self.color
            };
            let mut raw_dabs = Vec::new();
            for pt in tail {
                self.stroke_points_count += 1;
                self.active_stroke_points.push(pt);
                raw_dabs.extend(self.dab_gen.add_point(&preset, dab_color, pt));
            }
            raw_dabs.extend(self.dab_gen.finish_stroke(&preset, dab_color));
            if self.tool == ActiveTool::BinaryPen {
                for d in &mut raw_dabs {
                    d.binary_mode = true;
                }
            }
            let dabs = expand_symmetry_dabs(&raw_dabs, &self.symmetry);
            if !dabs.is_empty() {
                if self.gpu_live_stroke_active {
                    self.gpu_live_stroke_dabs.extend(dabs);
                } else {
                    let snap_opt = self.router.store().snapshot("main").ok();
                    let custom_tip = self.resolve_active_tip();
                    {
                        let sel_ref = (!self.selection.is_empty()).then_some(&self.selection);
                        if let (Some(snap), Some(session)) = (&snap_opt, &mut self.live_session) {
                            session.paint_dabs_masked_with_assets(
                                snap,
                                self.router.store().pool(),
                                &dabs,
                                sel_ref,
                                None,
                                custom_tip.as_ref(),
                            );
                        }
                    }
                    for dab in &dabs {
                        self.accumulate_dab_dirty_for_dab(dab);
                    }
                }
            }
        }

        if self.gpu_live_stroke_active {
            self.gpu_live_stroke_active = false;
            self.gpu_live_pending_dabs.clear();
            self.gpu_live_stroke_clear_pending = true;
            let all_dabs = std::mem::take(&mut self.gpu_live_stroke_dabs);
            if !all_dabs.is_empty() {
                let custom_tip = self.resolve_active_tip();
                if let (Ok(snap), Some(session)) =
                    (self.router.store().snapshot("main"), &mut self.live_session)
                {
                    let sel_ref = (!self.selection.is_empty()).then_some(&self.selection);
                    let used_gpu_batch = if let Some(gpu) = self.gpu_engine.as_ref().filter(|_| {
                        self.selection.is_empty()
                            && (self.brush_radius >= 24.0 || all_dabs.len() >= 24)
                    }) {
                        session.paint_dabs_with_batch_accelerator(
                            &snap,
                            self.router.store().pool(),
                            &all_dabs,
                            |tiles, batch_dabs, erase, lock_alpha| {
                                gpu.dispatch_brush_dabs_on_tiles_batch(
                                    tiles,
                                    batch_dabs,
                                    erase,
                                    lock_alpha,
                                    None,
                                    custom_tip.as_ref(),
                                )
                                .ok()
                            },
                        )
                    } else {
                        false
                    };
                    if !used_gpu_batch {
                        session.paint_dabs_masked_with_assets(
                            &snap,
                            self.router.store().pool(),
                            &all_dabs,
                            sel_ref,
                            None,
                            custom_tip.as_ref(),
                        );
                    }
                }
                for dab in &all_dabs {
                    self.accumulate_dab_dirty_for_dab(dab);
                }
            }
        }

        if let Some(session) = self.live_session.take() {
            let was_mask = session.is_mask_mode();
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
            if was_mask {
                self.committed_dirty = true;
            }
            let recorded_pts = std::mem::take(&mut self.active_stroke_points);
            self.record_completed_stroke_trajectory(
                self.active_layer.0,
                &preset_id,
                self.brush_radius,
                self.brush_opacity,
                self.brush_hardness,
                self.is_erase_active(),
                &recorded_pts,
            );
            self.thumbnails_dirty = true;
        } else {
            self.active_stroke_points.clear();
        }
        self.dab_gen.end_stroke();
        self.predictor.reset();
    }

    /// Commits a straight line stroke from the previous stroke end point to `(sx, sy)` (`Shift`+Click).
    pub fn draw_straight_line_to(&mut self, sx: f32, sy: f32, pressure: f32, timestamp_ms: f64) {
        let [dx, dy] = self.screen_to_doc(sx, sy);
        if let Some((node_id, kind, start_spec, pivot_doc)) =
            self.hit_test_ruler_handle_detailed(sx, sy)
        {
            let start_focused_ruler = self.focused_ruler_layer();
            self.focused_ruler_layer = Some(node_id);
            let start_pointer_angle = (dy - pivot_doc[1]).atan2(dx - pivot_doc[0]);
            self.active_ruler_drag = Some(RulerDragState {
                node_id,
                handle: kind,
                preview_spec: start_spec.clone(),
                start_spec,
                start_focused_ruler,
                start_doc: [dx, dy],
                pivot_doc,
                start_pointer_angle,
            });
            self.hovered_ruler_handle = Some((node_id, kind));
            self.drawing_active = true;
            return;
        }

        if dx < 0.0 || dy < 0.0 || dx >= self.canvas_w as f32 || dy >= self.canvas_h as f32 {
            return;
        }
        if !self.active_layer_is_visible() {
            self.status_message = self
                .locale
                .pick("当前图层已隐藏，无法绘制", "Active layer is hidden")
                .to_owned();
            return;
        }
        let Some([x0, y0]) = self
            .last_stroke_end_doc
            .filter(|&p| self.is_doc_point_in_bounds(p))
        else {
            self.last_stroke_end_doc = None;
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
        let mut dirty_dabs: Vec<[f32; 3]> = Vec::new();
        {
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
                    dirty_dabs.push([dab.x, dab.y, dab.radius]);
                }
            }
            for dab in dg.finish_stroke(&preset, self.color) {
                session.paint_dab_masked(&snap, self.router.store().pool(), &dab, sel_ref);
                dirty_dabs.push([dab.x, dab.y, dab.radius]);
            }
        }
        for [bx, by, br] in dirty_dabs {
            self.accumulate_dab_dirty(bx, by, br);
        }
        let _ = session.commit(
            self.router.store_mut(),
            "main",
            AuthorKind::Human,
            preset.id.clone(),
            steps + 1,
        );
        self.record_completed_stroke_trajectory(
            self.active_layer.0,
            &preset.id,
            self.brush_radius,
            self.brush_opacity,
            self.brush_hardness,
            erase,
            &line_pts,
        );
        self.last_stroke_end_doc = Some([dx, dy]);
        self.thumbnails_dirty = true;
    }

    #[allow(clippy::too_many_arguments)]
    fn record_completed_stroke_trajectory(
        &mut self,
        layer_id: u64,
        preset_id: &str,
        radius: f32,
        opacity: f32,
        hardness: f32,
        erase: bool,
        points: &[StrokePoint],
    ) {
        let hover_pts = std::mem::take(&mut self.pending_hover_points);
        self.last_hover_doc_pos = None;
        if !self.timelapse_enabled || points.is_empty() {
            return;
        }
        if self.hover_trajectory_enabled {
            if hover_pts.len() >= 2 {
                self.trajectory.record_hover_path(&hover_pts);
            } else if let (Some(prev), Some(first)) = (self.trajectory.last_point(), points.first())
            {
                self.trajectory
                    .record_travel_bridge(prev, [first.x, first.y]);
            }
        }
        let layer_meta = self.router.store().snapshot("main").ok().and_then(|snap| {
            snap.node(NodeId(layer_id)).map(|node| RecordedLayerMeta {
                blend_mode: node.blend_mode,
                clipping_mask: node.clipping_mask,
                opacity_u8: (node.opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
                lock_alpha: node.lock_alpha,
                visible: desktop_node_effective_visible(&snap, NodeId(layer_id)),
                clip_base: resolve_clip_base_ref(&snap, NodeId(layer_id)),
                ancestor_clip_groups: resolve_ancestor_clip_groups(&snap, NodeId(layer_id)),
            })
        });
        let color_srgb = [
            linear_to_srgb_f32(self.color[0]),
            linear_to_srgb_f32(self.color[1]),
            linear_to_srgb_f32(self.color[2]),
            self.color[3].clamp(0.0, 1.0),
        ];
        let overrides = self.build_tilt_brush_overrides(preset_id, radius);
        self.trajectory.record_stroke_complete(
            layer_id,
            None,
            None,
            preset_id,
            color_srgb,
            radius,
            opacity,
            hardness,
            erase,
            points,
            layer_meta,
            (!overrides.is_empty()).then_some(overrides),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn record_desktop_flood_fill(
        &mut self,
        snap: &DocumentSnapshot,
        layer_id: NodeId,
        commit_id: u64,
        sx: u32,
        sy: u32,
        reference_layers: &[u64],
        tolerance: f32,
        close_gap_px: u32,
        expand_px: u32,
        effective_roi: Option<RectU32>,
        fill_mask: Option<([u32; 4], Vec<u32>)>,
    ) {
        let hover_pts = std::mem::take(&mut self.pending_hover_points);
        self.last_hover_doc_pos = None;
        if !self.timelapse_enabled {
            return;
        }
        if self.hover_trajectory_enabled {
            if hover_pts.len() >= 2 {
                self.trajectory.record_hover_path(&hover_pts);
            } else if let Some(prev) = self.trajectory.last_point() {
                self.trajectory
                    .record_travel_bridge(prev, [sx as f32, sy as f32]);
            }
        }
        let srgb = [
            linear_to_srgb_f32(self.color[0]),
            linear_to_srgb_f32(self.color[1]),
            linear_to_srgb_f32(self.color[2]),
            self.color[3].clamp(0.0, 1.0),
        ];
        let layer_z = desktop_layer_z_index(snap, layer_id);
        let (mask_bounds, mask_rle) = match fill_mask {
            Some((b, r)) => (Some(b), Some(r)),
            None => (None, None),
        };
        self.trajectory.record_flood_fill(
            layer_id.0,
            layer_z,
            Some(commit_id),
            srgb,
            RecordedFillOp {
                seeds: vec![[sx, sy]],
                reference_layers: reference_layers.to_vec(),
                tolerance_u8: (tolerance.clamp(0.0, 1.0) * 255.0).round() as u8,
                close_gap_px: close_gap_px.min(u32::from(u8::MAX)) as u8,
                expand_px: expand_px.min(u32::from(u8::MAX)) as u8,
                clip_roi: effective_roi.map(|r| [r.x, r.y, r.width, r.height]),
                mask_bounds,
                mask_rle,
                mask_alpha_rle: None,
            },
        );
        if let Some(node) = snap.node(layer_id) {
            self.trajectory.set_last_layer_meta(RecordedLayerMeta {
                blend_mode: node.blend_mode,
                clipping_mask: node.clipping_mask,
                opacity_u8: (node.opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
                lock_alpha: node.lock_alpha,
                visible: desktop_node_effective_visible(snap, layer_id),
                clip_base: resolve_clip_base_ref(snap, layer_id),
                ancestor_clip_groups: resolve_ancestor_clip_groups(snap, layer_id),
            });
        }
    }

    fn sync_desktop_trajectory_meta(&mut self) {
        if !self.timelapse_enabled {
            return;
        }
        self.refresh_desktop_trajectory_meta();
    }

    fn refresh_desktop_trajectory_meta(&mut self) {
        if self.trajectory.strokes().is_empty() {
            return;
        }
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let updates: HashMap<u64, (Option<i32>, RecordedLayerMeta)> = snap
            .nodes
            .iter()
            .map(|(&nid, node)| {
                (
                    nid.0,
                    (
                        desktop_layer_z_index(&snap, nid),
                        RecordedLayerMeta {
                            blend_mode: node.blend_mode,
                            clipping_mask: node.clipping_mask,
                            opacity_u8: (node.opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
                            lock_alpha: node.lock_alpha,
                            visible: desktop_node_effective_visible(&snap, nid),
                            clip_base: resolve_clip_base_ref(&snap, nid),
                            ancestor_clip_groups: resolve_ancestor_clip_groups(&snap, nid),
                        },
                    ),
                )
            })
            .collect();
        self.trajectory.sync_all_layer_meta(&updates);
    }

    #[must_use]
    pub fn is_doc_point_in_bounds(&self, doc: [f32; 2]) -> bool {
        doc[0].is_finite()
            && doc[1].is_finite()
            && doc[0] >= 0.0
            && doc[1] >= 0.0
            && doc[0] < self.canvas_w as f32
            && doc[1] < self.canvas_h as f32
    }

    #[must_use]
    pub fn screen_to_doc(&self, sx: f32, sy: f32) -> [f32; 2] {
        let zoom = self.zoom.max(0.05);
        let cx = (self.canvas_w as f32) * 0.5;
        let cy = (self.canvas_h as f32) * 0.5;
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

    #[inline]
    #[must_use]
    fn doc_tilt(&self) -> (f32, f32) {
        transform_tilt_to_doc(
            self.pen_tilt_x,
            self.pen_tilt_y,
            self.rotation_rad,
            self.flip_h,
        )
    }

    #[must_use]
    pub fn doc_to_screen(&self, dx: f32, dy: f32) -> [f32; 2] {
        let zoom = self.zoom.max(0.05);
        let cx = (self.canvas_w as f32) * 0.5;
        let cy = (self.canvas_h as f32) * 0.5;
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

    fn ensure_smudge_tiles_for_dab_in(
        smudge_tiles: &mut HashMap<TileCoord, TileBuffer>,
        smudge_touched: &mut HashSet<TileCoord>,
        base_tiles: &BTreeMap<TileCoord, TileId>,
        pool: &saier_scene::TilePool,
        dab: &BrushDab,
    ) {
        let (min_tx, max_tx, min_ty, max_ty) = touched_tile_range_for_dab(dab);
        for ty in min_ty..=max_ty {
            for tx in min_tx..=max_tx {
                let coord = TileCoord { x: tx, y: ty };
                smudge_touched.insert(coord);
                smudge_tiles.entry(coord).or_insert_with(|| {
                    base_tiles
                        .get(&coord)
                        .and_then(|tid| pool.get(*tid))
                        .map(|arc_buf| (*arc_buf).clone())
                        .unwrap_or_default()
                });
            }
        }
    }

    fn resolve_active_tip(&self) -> Option<CustomBrushTip> {
        if let Some(t) = self.custom_tips.get(&self.active_tip_id) {
            return Some(t.clone());
        }
        CustomBrushTip::builtin_by_id_cached(&self.active_tip_id).cloned()
    }

    fn active_smudge_config(&self) -> SmudgeConfig {
        let pigment_mix = self.brush_pigment_mix.clamp(0.0, 1.0);
        let pigment_luminance_preserve = self.brush_pigment_luminance_preserve.clamp(0.0, 1.0);
        if self.tool == ActiveTool::Smudge {
            SmudgeConfig {
                persistence: self.watercolor_persistence,
                hardness: self.brush_hardness.min(0.65),
                strength: self.brush_opacity.clamp(0.15, 1.0),
                blending: 1.0,
                dilution: 0.0,
                keep_opacity: self.brush_keep_opacity,
                pigment_mix,
                pigment_luminance_preserve,
                paint_load: [0.0, 0.0, 0.0, 0.0],
            }
        } else {
            let blending = self.brush_blending.clamp(0.0, 1.0);
            let amt = self.brush_color_amount.clamp(0.0, 1.0);
            let load_a = if amt <= 1e-4 {
                0.0
            } else {
                (self.color[3].clamp(0.15, 1.0) * amt).clamp(0.0, 1.0)
            };
            SmudgeConfig {
                persistence: self.watercolor_persistence,
                strength: self.brush_opacity.clamp(0.15, 1.0),
                hardness: self.brush_hardness,
                blending,
                dilution: self.watercolor_dilution,
                keep_opacity: self.brush_keep_opacity,
                pigment_mix,
                pigment_luminance_preserve,
                paint_load: [self.color[0], self.color[1], self.color[2], load_a],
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
        preset.hardness = if self.tool == ActiveTool::BinaryPen {
            1.0
        } else {
            self.brush_hardness
        };
        preset.texture_kind = if self.tool == ActiveTool::BinaryPen {
            BrushTextureKind::None
        } else {
            self.brush_texture
        };
        preset.texture_strength = if preset.texture_kind == BrushTextureKind::None {
            0.0
        } else {
            self.brush_texture_strength
        };
        preset.pressure_size.gamma = self.pressure_gamma;
        preset.pressure_opacity.gamma = self.pressure_gamma;
        if self.pressure_affects_size {
            preset.pressure_size.min = self.brush_min_size.clamp(0.0, 1.0);
        } else {
            preset.pressure_size.min = 1.0;
            preset.pressure_size.max = 1.0;
        }
        if self.pressure_affects_opacity {
            preset.pressure_opacity.min = self.brush_min_density.clamp(0.0, 1.0);
        } else {
            preset.pressure_opacity.min = 1.0;
            preset.pressure_opacity.max = 1.0;
        }
        if self.tool == ActiveTool::Watercolor {
            preset.wet_edge = self.watercolor_wet_edge;
        }
        preset.blending = self.brush_blending;
        preset.color_amount = self.brush_color_amount;
        preset.keep_opacity = self.brush_keep_opacity;
        preset.pigment_mix = self.brush_pigment_mix.clamp(0.0, 1.0);
        preset.pigment_luminance_preserve = self.brush_pigment_luminance_preserve.clamp(0.0, 1.0);
        if self.tool == ActiveTool::Watercolor || self.brush_blending > 0.001 {
            preset.dilution = self.watercolor_dilution;
            preset.persistence = self.watercolor_persistence;
        } else if self.tool == ActiveTool::Smudge {
            preset.persistence = self.watercolor_persistence;
        }
        preset.tip_id = self.active_tip_id.clone();
        preset.roundness = self.brush_roundness;
        preset.rotation = self.brush_rotation;
        preset.angle_follow = self.brush_angle_follow;
        preset.scatter = self.brush_scatter;
        preset.size_jitter = self.brush_size_jitter;
        preset.angle_jitter = self.brush_angle_jitter;
        preset.tilt_size = self.brush_tilt_size;
        preset.tilt_roundness = self.brush_tilt_roundness;
        preset.tilt_angle_follow = self.brush_tilt_angle_follow;
        preset.tilt_scatter = self.brush_tilt_scatter;
        preset.tilt_texture_density = self.brush_tilt_texture_density;
        preset.icon = Some(self.active_brush_icon_id());
        preset
    }

    fn active_vector_stroke_style(
        &self,
        preset_id: &str,
    ) -> Option<saier_scene::VectorStrokeStyle> {
        let base = BrushPreset::from_id(preset_id, self.brush_radius);
        let style = saier_scene::VectorStrokeStyle {
            tilt_size: ((self.brush_tilt_size - base.tilt_size).abs() > 1e-3)
                .then_some(self.brush_tilt_size),
            tilt_roundness: ((self.brush_tilt_roundness - base.tilt_roundness).abs() > 1e-3)
                .then_some(self.brush_tilt_roundness),
            tilt_angle_follow: ((self.brush_tilt_angle_follow - base.tilt_angle_follow).abs()
                > 1e-3)
                .then_some(self.brush_tilt_angle_follow),
            tilt_scatter: ((self.brush_tilt_scatter - base.tilt_scatter).abs() > 1e-3)
                .then_some(self.brush_tilt_scatter),
            tilt_texture_density: ((self.brush_tilt_texture_density - base.tilt_texture_density)
                .abs()
                > 1e-3)
                .then_some(self.brush_tilt_texture_density),
            tilt_dynamics_v2: true,
            ..Default::default()
        };
        (!style.is_default()).then_some(style)
    }

    fn build_tilt_brush_overrides(
        &self,
        preset_id: &str,
        radius: f32,
    ) -> saier_timelapse::RecordedBrushOverrides {
        let base = BrushPreset::from_id(preset_id, radius);
        let encode_u8_unit = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let encode_u8_two = |v: f32| ((v.clamp(0.0, 2.0) * 0.5) * 255.0).round() as u8;
        saier_timelapse::RecordedBrushOverrides {
            tilt_size_u8: ((self.brush_tilt_size - base.tilt_size).abs() > 1e-3)
                .then(|| encode_u8_two(self.brush_tilt_size)),
            tilt_roundness_u8: ((self.brush_tilt_roundness - base.tilt_roundness).abs() > 1e-3)
                .then(|| encode_u8_unit(self.brush_tilt_roundness)),
            tilt_angle_follow_u8: ((self.brush_tilt_angle_follow - base.tilt_angle_follow).abs()
                > 1e-3)
                .then(|| encode_u8_unit(self.brush_tilt_angle_follow)),
            tilt_scatter_u8: ((self.brush_tilt_scatter - base.tilt_scatter).abs() > 1e-3)
                .then(|| encode_u8_two(self.brush_tilt_scatter)),
            tilt_texture_density_u8: ((self.brush_tilt_texture_density
                - base.tilt_texture_density)
                .abs()
                > 1e-3)
                .then(|| encode_u8_unit(self.brush_tilt_texture_density)),
            pigment_mix: ((self.brush_pigment_mix - base.pigment_mix).abs() > 1e-5)
                .then(|| self.brush_pigment_mix.clamp(0.0, 1.0)),
            pigment_luminance_preserve: ((self.brush_pigment_luminance_preserve
                - base.pigment_luminance_preserve)
                .abs()
                > 1e-5)
                .then(|| self.brush_pigment_luminance_preserve.clamp(0.0, 1.0)),
            ..Default::default()
        }
    }

    fn clear_overlay_rect_bytes(&mut self, rect: RectU32) {
        let (ow, oh) = self.overlay_dimensions();
        let expected = (ow as usize) * (oh as usize) * 4;
        if self.overlay_rgba.len() < expected {
            return;
        }
        let cw = u64::from(self.canvas_w.max(1));
        let ch = u64::from(self.canvas_h.max(1));
        let x0 = ((u64::from(rect.x.min(self.canvas_w)) * u64::from(ow)) / cw) as u32;
        let y0 = ((u64::from(rect.y.min(self.canvas_h)) * u64::from(oh)) / ch) as u32;
        let x1 = ((u64::from(rect.x.saturating_add(rect.width).min(self.canvas_w)) * u64::from(ow))
            .div_ceil(cw) as u32)
            .min(ow);
        let y1 =
            ((u64::from(rect.y.saturating_add(rect.height).min(self.canvas_h)) * u64::from(oh))
                .div_ceil(ch) as u32)
                .min(oh);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let row_bytes = ((x1 - x0) as usize) * 4;
        for y in y0..y1 {
            let start = ((y as usize) * (ow as usize) + (x0 as usize)) * 4;
            self.overlay_rgba[start..start + row_bytes].fill(0);
        }
    }

    fn clear_overlay(&mut self) {
        if let Some(prev) = self.overlay_prev_bounds.take() {
            self.clear_overlay_rect_bytes(prev);
            self.overlay_dirty_rect = Some(match self.overlay_dirty_rect {
                Some(d) => rect_u32_union(d, prev),
                None => prev,
            });
        } else {
            self.overlay_rgba.fill(0);
            self.overlay_dirty_rect = None;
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
        self.selection_revision = self.selection_revision.wrapping_add(1);
        self.gpu_filter_preview_session = None;
        if self.gpu_filter_preview_spec.is_some() {
            self.gpu_filter_preview_dirty = true;
        }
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
            .map(|a| (*a).clone())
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
            KeyCommand::ToolBinaryPen => StudioAction::SelectTool(ActiveTool::BinaryPen),
            KeyCommand::ToolPencil => StudioAction::SelectTool(ActiveTool::Pencil),
            KeyCommand::ToolMarker => StudioAction::SelectTool(ActiveTool::Marker),
            KeyCommand::ToolWatercolor => StudioAction::SelectTool(ActiveTool::Watercolor),
            KeyCommand::ToolAirbrush => StudioAction::SelectTool(ActiveTool::Airbrush),
            KeyCommand::ToolSmudge => StudioAction::SelectTool(ActiveTool::Smudge),
            KeyCommand::ToolBlur => StudioAction::SelectTool(ActiveTool::Blur),
            KeyCommand::ToolLiquify => StudioAction::SelectTool(ActiveTool::Liquify),
            KeyCommand::ToolEraser => StudioAction::SelectTool(ActiveTool::Eraser),
            KeyCommand::ToolFloodFill => StudioAction::SelectTool(ActiveTool::FloodFill),
            KeyCommand::ToolVectorEraser => {
                StudioAction::SelectTool(ActiveTool::VectorIntersectionEraser)
            }
            KeyCommand::ToolVectorCurve => StudioAction::SelectTool(ActiveTool::VectorCurve),
            KeyCommand::ToolVectorLine => StudioAction::SelectTool(ActiveTool::VectorLine),
            KeyCommand::ToolVectorEdit => StudioAction::SelectTool(ActiveTool::VectorEdit),
            KeyCommand::ToolVectorPressure => StudioAction::SelectTool(ActiveTool::VectorPressure),
            KeyCommand::ToolGradient => StudioAction::SelectTool(ActiveTool::Gradient),
            KeyCommand::ToolText => StudioAction::SelectTool(ActiveTool::Text),
            KeyCommand::ToolEyedropper => StudioAction::SelectTool(ActiveTool::Eyedropper),
            KeyCommand::ToolSelectRect => StudioAction::SelectTool(ActiveTool::SelectRect),
            KeyCommand::ToolSelectEllipse => StudioAction::SelectTool(ActiveTool::SelectEllipse),
            KeyCommand::ToolSelectLasso => StudioAction::SelectTool(ActiveTool::SelectLasso),
            KeyCommand::ToolMagicWand => StudioAction::SelectTool(ActiveTool::MagicWand),
            KeyCommand::ToolSelectionPen => StudioAction::SelectTool(ActiveTool::SelectionPen),
            KeyCommand::ToolSelectionEraser => {
                StudioAction::SelectTool(ActiveTool::SelectionEraser)
            }
            KeyCommand::Undo => StudioAction::Undo,
            KeyCommand::Redo => StudioAction::Redo,
            KeyCommand::Copy => StudioAction::CopySelection,
            KeyCommand::Cut => StudioAction::CutSelection,
            KeyCommand::Paste => StudioAction::PasteClipboard,
            KeyCommand::NewRasterLayer => StudioAction::AddRasterLayer,
            KeyCommand::DuplicateLayer => StudioAction::DuplicateLayer(self.active_layer),
            KeyCommand::MergeLayerDown => StudioAction::MergeLayerDown(self.active_layer),
            KeyCommand::ClearActiveLayer => StudioAction::ClearLayer(self.active_layer),
            KeyCommand::NewDocument => StudioAction::NewDocumentTab {
                width: self.canvas_w,
                height: self.canvas_h,
            },
            KeyCommand::CloseTab => {
                if self.tabs.len() > 1 {
                    StudioAction::RequestCloseDocumentTab(self.active_tab_index)
                } else {
                    StudioAction::ClosePopovers
                }
            }
            KeyCommand::SaveProject => StudioAction::SaveProject,
            KeyCommand::LoadProject => StudioAction::LoadProject,
            KeyCommand::ExportPsd => StudioAction::ExportPsd,
            KeyCommand::ResetView => StudioAction::ResetView,
            KeyCommand::ZoomIn => StudioAction::ZoomBy(1.25),
            KeyCommand::ZoomOut => StudioAction::ZoomBy(0.8),
            KeyCommand::ZoomActualPixels => StudioAction::ZoomActualPixels,
            KeyCommand::ToggleFlipHorizontal => StudioAction::ToggleFlipHorizontal,
            KeyCommand::ResetRotation => StudioAction::ResetRotation,
            KeyCommand::ToggleGrid => StudioAction::ToggleGrid,
            KeyCommand::SwapColors => StudioAction::SwapColors,
            KeyCommand::ToggleTransparentColor => StudioAction::ToggleTransparentColor,
            KeyCommand::BrushSizeDown => {
                let r = self.brush_radius;
                let step = if r <= 10.0 {
                    1.0
                } else if r <= 30.0 {
                    2.0
                } else if r <= 80.0 {
                    5.0
                } else {
                    10.0
                };
                StudioAction::SetRadius((r - step).max(1.0))
            }
            KeyCommand::BrushSizeUp => {
                let r = self.brush_radius;
                let step = if r < 10.0 {
                    1.0
                } else if r < 30.0 {
                    2.0
                } else if r < 80.0 {
                    5.0
                } else {
                    10.0
                };
                StudioAction::SetRadius((r + step).min(256.0))
            }
            KeyCommand::ToggleImmersive => StudioAction::ToggleImmersive,
            KeyCommand::ToggleLeftDock => StudioAction::ToggleLeftDock,
            KeyCommand::ToggleRightDock => StudioAction::ToggleRightDock,
            KeyCommand::ToggleReferenceWindow => StudioAction::ToggleReferenceWindow,
            KeyCommand::ToggleAnimationTimeline => StudioAction::ToggleAnimationTimeline,
            KeyCommand::OpenShortcuts => StudioAction::TogglePopover(ActivePopover::Shortcuts),
            KeyCommand::SelectAll => StudioAction::SelectAll,
            KeyCommand::Deselect => StudioAction::Deselect,
            KeyCommand::InvertSelection => StudioAction::InvertSelection,
            KeyCommand::InvertColors => StudioAction::ApplyInvertColors,
            KeyCommand::FreeTransform => StudioAction::BeginFreeTransform,
            KeyCommand::ConfirmModal => {
                if !self.active_vector_curve.is_empty() {
                    StudioAction::CommitActiveVectorCurve
                } else if self.free_transform.is_some() {
                    StudioAction::CommitFreeTransform
                } else {
                    StudioAction::ProposalAccept
                }
            }
            KeyCommand::CancelModal => {
                if !self.active_vector_curve.is_empty() {
                    StudioAction::CancelActiveVectorCurve
                } else if self.free_transform.is_some() {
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

    /// Resolves a normalized [`KeyChord`] against the active keymap preset and executes it.
    pub fn handle_key_chord(&mut self, chord: KeyChord, viewport_w: f32, viewport_h: f32) -> bool {
        let Some(cmd) = self.keymap.resolve(chord) else {
            return false;
        };
        self.execute_key_command(cmd, viewport_w, viewport_h);
        true
    }

    fn collect_transform_target_ids(&self, snap: &DocumentSnapshot) -> Result<Vec<NodeId>, String> {
        let mut seeds = Vec::new();
        if self.selected_layers.len() > 1 {
            fn collect_visual_selected(
                snap: &DocumentSnapshot,
                parent: NodeId,
                sel: &HashSet<NodeId>,
                out: &mut Vec<NodeId>,
            ) {
                if let Some(p) = snap.node(parent) {
                    for &cid in &p.children {
                        if sel.contains(&cid) {
                            out.push(cid);
                        } else {
                            collect_visual_selected(snap, cid, sel, out);
                        }
                    }
                }
            }
            collect_visual_selected(snap, snap.root_id, &self.selected_layers, &mut seeds);
            if seeds.is_empty() {
                seeds.push(self.active_layer);
            }
        } else {
            seeds.push(self.active_layer);
        }

        let mut leaf_ids = Vec::new();
        let mut seen = HashSet::new();
        fn push_subtree(
            snap: &DocumentSnapshot,
            id: NodeId,
            seen: &mut HashSet<NodeId>,
            out: &mut Vec<NodeId>,
        ) -> Result<(), String> {
            let Some(node) = snap.node(id) else {
                return Ok(());
            };
            if node.locked {
                return Err("locked".to_owned());
            }
            match &node.content {
                NodeContent::Group => {
                    for &cid in &node.children {
                        push_subtree(snap, cid, seen, out)?;
                    }
                }
                NodeContent::Raster { .. } | NodeContent::Vector { .. } => {
                    if seen.insert(id) {
                        out.push(id);
                    }
                }
                NodeContent::Adjustment(_) | NodeContent::Text { .. } | NodeContent::Ruler(_) => {}
            }
            Ok(())
        }
        for seed in seeds {
            push_subtree(snap, seed, &mut seen, &mut leaf_ids)?;
        }
        Ok(leaf_ids)
    }

    fn begin_free_transform(&mut self) {
        if self.free_transform.is_some() {
            return;
        }
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let target_ids = match self.collect_transform_target_ids(&snap) {
            Ok(ids) => ids,
            Err(_) => {
                self.status_message = self
                    .locale
                    .pick("图层已锁定，无法自由变换", "Layer is locked")
                    .to_owned();
                return;
            }
        };
        if target_ids.is_empty() {
            self.status_message = self
                .locale
                .pick(
                    "当前图层无可自由变换内容",
                    "Nothing editable in active layer(s) to transform",
                )
                .to_owned();
            return;
        }
        let is_single_raster = target_ids.len() == 1
            && snap
                .node(target_ids[0])
                .is_some_and(|n| matches!(n.content, NodeContent::Raster { .. }));
        if is_single_raster {
            let Some(node) = snap.node(target_ids[0]) else {
                return;
            };
            let Some(tiles) = node.tiles() else {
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
                .unwrap_or_else(|| RectU32::new(0, 0, self.canvas_w, self.canvas_h));

            let mut base_tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
            for (&coord, &tid) in tiles.iter() {
                if let Some(buf) = pool.get(tid) {
                    base_tiles.insert(coord, (*buf).clone());
                }
            }

            let mut min_x = u32::MAX;
            let mut min_y = u32::MAX;
            let mut max_x = 0u32;
            let mut max_y = 0u32;
            let mut any_pixel = false;

            let sx0 = search_bounds.x;
            let sy0 = search_bounds.y;
            let sx1 = (search_bounds.x + search_bounds.width).min(self.canvas_w);
            let sy1 = (search_bounds.y + search_bounds.height).min(self.canvas_h);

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
                    let idx = (((py - orig_bounds.y) as usize) * bw
                        + ((px - orig_bounds.x) as usize))
                        * 4;
                    source_rgba[idx..idx + 4].copy_from_slice(&raw);
                    tile.set_pixel(lx, ly, [0; 4]);
                }
            }

            let hw = orig_bounds.width as f32 * 0.5;
            let hh = orig_bounds.height as f32 * 0.5;
            let cx = orig_bounds.x as f32 + hw;
            let cy = orig_bounds.y as f32 + hh;
            let init_corners = [
                [cx - hw, cy - hh],
                [cx + hw, cy - hh],
                [cx + hw, cy + hh],
                [cx - hw, cy + hh],
            ];
            let mut ft_session = FreeTransformSession {
                layer_id: target_ids[0],
                targets: Vec::new(),
                canvas_size: (self.canvas_w, self.canvas_h),
                orig_bounds,
                source_rgba,
                base_tiles_without_lifted: base_tiles,
                mode: TransformMode::ScaleRotate,
                corners: init_corners,
                inv_homography: solve_quad_to_src_homography(
                    &init_corners,
                    orig_bounds.width as f32,
                    orig_bounds.height as f32,
                ),
                mesh_cols: 4,
                mesh_rows: 4,
                mesh_points: mesh_points_from_corners(&init_corners, 4, 4),
                mesh_inv_homographies: vec![None; 9],
                tx: 0.0,
                ty: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                rotation_rad: 0.0,
                drag: None,
            };
            ft_session.recompute_mesh_homographies();
            if let Some(old) = self.gpu_transform_preview_session.take() {
                self.gpu_transform_clear_overlay_pending = Some(old);
            }
            self.gpu_transform_preview_dirty = false;
            if let Some(gpu) = &self.gpu_engine {
                let source_bytes = ft_session
                    .source_rgba
                    .len()
                    .saturating_mul(std::mem::size_of::<u16>())
                    as u64;
                let limits = gpu.device.limits();
                if !ft_session.source_rgba.is_empty()
                    && source_bytes <= limits.max_storage_buffer_binding_size
                    && source_bytes <= limits.max_buffer_size
                {
                    self.gpu_transform_preview_session =
                        Some(gpu.begin_transform_preview_session(&ft_session.source_rgba));
                    self.gpu_transform_preview_dirty = true;
                }
            }
            self.free_transform = Some(ft_session);
        } else {
            // Multi-layer, Group, or Vector Free Transform with sparse per-target buffers
            let pool = self.router.store().pool();
            let has_sel = !self.selection.is_empty();
            let search_bounds = self
                .selection
                .bounds()
                .unwrap_or_else(|| RectU32::new(0, 0, self.canvas_w, self.canvas_h));
            let sx0 = search_bounds.x;
            let sy0 = search_bounds.y;
            let sx1 = (search_bounds.x + search_bounds.width).min(self.canvas_w);
            let sy1 = (search_bounds.y + search_bounds.height).min(self.canvas_h);

            let mut union_min_x = u32::MAX;
            let mut union_min_y = u32::MAX;
            let mut union_max_x = 0u32;
            let mut union_max_y = 0u32;
            let mut targets = Vec::new();

            for &nid in &target_ids {
                let Some(node) = snap.node(nid) else {
                    continue;
                };
                match &node.content {
                    NodeContent::Raster { tiles } => {
                        let mut l_min_x = u32::MAX;
                        let mut l_min_y = u32::MAX;
                        let mut l_max_x = 0u32;
                        let mut l_max_y = 0u32;
                        let mut l_any = false;
                        for (&coord, &tile_id) in tiles.iter() {
                            let Some(buf) = pool.get(tile_id) else {
                                continue;
                            };
                            let (ox, oy) = coord.pixel_origin();
                            let x0 = ox.max(sx0 as i32);
                            let y0 = oy.max(sy0 as i32);
                            let x1 = (ox + TILE_SIZE as i32).min(sx1 as i32);
                            let y1 = (oy + TILE_SIZE as i32).min(sy1 as i32);
                            for dy in y0..y1 {
                                let ly = (dy - oy) as u32;
                                for dx in x0..x1 {
                                    if has_sel && !self.selection.is_selected(dx as u32, dy as u32)
                                    {
                                        continue;
                                    }
                                    let lx = (dx - ox) as u32;
                                    if buf.get_pixel(lx, ly)[3] > 0 {
                                        l_any = true;
                                        l_min_x = l_min_x.min(dx as u32);
                                        l_min_y = l_min_y.min(dy as u32);
                                        l_max_x = l_max_x.max(dx as u32);
                                        l_max_y = l_max_y.max(dy as u32);
                                    }
                                }
                            }
                        }
                        if !l_any {
                            continue;
                        }
                        let tb = RectU32::new(
                            l_min_x,
                            l_min_y,
                            l_max_x - l_min_x + 1,
                            l_max_y - l_min_y + 1,
                        );
                        union_min_x = union_min_x.min(tb.x);
                        union_min_y = union_min_y.min(tb.y);
                        union_max_x = union_max_x.max(l_max_x);
                        union_max_y = union_max_y.max(l_max_y);

                        let orig_tiles = (**tiles).clone();
                        let mut base_tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
                        for (&coord, &tile_id) in tiles.iter() {
                            if let Some(buf) = pool.get(tile_id) {
                                base_tiles.insert(coord, (*buf).clone());
                            }
                        }
                        let tbw = tb.width as usize;
                        let tbh = tb.height as usize;
                        let mut layer_rgba = vec![0u16; tbw * tbh * 4];
                        for py in tb.y..(tb.y + tb.height) {
                            for px in tb.x..(tb.x + tb.width) {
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
                                let p_idx = ((py - tb.y) as usize) * tbw + ((px - tb.x) as usize);
                                layer_rgba[p_idx * 4..p_idx * 4 + 4].copy_from_slice(&raw);
                                tile.set_pixel(lx, ly, [0; 4]);
                            }
                        }
                        targets.push(TransformTargetNode {
                            node_id: nid,
                            kind: TransformTargetKind::Raster {
                                orig_tiles,
                                base_tiles_without_lifted: base_tiles,
                                target_bounds: tb,
                                source_rgba: layer_rgba,
                            },
                        });
                    }
                    NodeContent::Vector { strokes, .. } => {
                        let orig_strokes = (**strokes).clone();
                        let stroke_in_sel = |st: &VectorStroke| -> bool {
                            if !has_sel {
                                return true;
                            }
                            let mut any = false;
                            for (i, pt) in st.points.iter().enumerate() {
                                if pt.x >= 0.0
                                    && pt.y >= 0.0
                                    && self.selection.is_selected(pt.x as u32, pt.y as u32)
                                {
                                    any = true;
                                    break;
                                }
                                if let Some(next) = st.points.get(i + 1) {
                                    let mx = (pt.x + next.x) * 0.5;
                                    let my = (pt.y + next.y) * 0.5;
                                    if mx >= 0.0
                                        && my >= 0.0
                                        && self.selection.is_selected(mx as u32, my as u32)
                                    {
                                        any = true;
                                        break;
                                    }
                                }
                            }
                            any
                        };
                        let mut affected_strokes = Vec::new();
                        let mut unaffected_strokes = Vec::new();
                        let mut affected_stroke_ids = HashSet::new();
                        for st in &orig_strokes {
                            if stroke_in_sel(st) {
                                affected_stroke_ids.insert(st.id);
                                affected_strokes.push(st.clone());
                            } else {
                                unaffected_strokes.push(st.clone());
                            }
                        }
                        if affected_strokes.is_empty() {
                            continue;
                        }
                        let unaffected_buffers = if unaffected_strokes.is_empty() {
                            HashMap::new()
                        } else {
                            let Ok(bufs) = Self::rasterize_vector_strokes_bounded_dims(
                                &unaffected_strokes,
                                self.canvas_w,
                                self.canvas_h,
                            ) else {
                                self.status_message = self
                                    .locale
                                    .pick(
                                        "矢量光栅化超出预算，已取消本次变换",
                                        "Vector rasterization exceeded budget; transform canceled",
                                    )
                                    .to_owned();
                                return;
                            };
                            bufs
                        };
                        let Ok(affected_buffers) = Self::rasterize_vector_strokes_bounded_dims(
                            &affected_strokes,
                            self.canvas_w,
                            self.canvas_h,
                        ) else {
                            self.status_message = self
                                .locale
                                .pick(
                                    "矢量光栅化超出预算，已取消本次变换",
                                    "Vector rasterization exceeded budget; transform canceled",
                                )
                                .to_owned();
                            return;
                        };
                        let mut v_min_x = u32::MAX;
                        let mut v_min_y = u32::MAX;
                        let mut v_max_x = 0u32;
                        let mut v_max_y = 0u32;
                        let mut v_any = false;
                        for (&coord, buf) in &affected_buffers {
                            let (ox, oy) = coord.pixel_origin();
                            let x0 = ox.max(0);
                            let y0 = oy.max(0);
                            let x1 = (ox + TILE_SIZE as i32).min(self.canvas_w as i32);
                            let y1 = (oy + TILE_SIZE as i32).min(self.canvas_h as i32);
                            for dy in y0..y1 {
                                let ly = (dy - oy) as u32;
                                for dx in x0..x1 {
                                    if buf.get_pixel((dx - ox) as u32, ly)[3] > 0 {
                                        v_any = true;
                                        v_min_x = v_min_x.min(dx as u32);
                                        v_min_y = v_min_y.min(dy as u32);
                                        v_max_x = v_max_x.max(dx as u32);
                                        v_max_y = v_max_y.max(dy as u32);
                                    }
                                }
                            }
                        }
                        if !v_any {
                            continue;
                        }
                        let tb = RectU32::new(
                            v_min_x,
                            v_min_y,
                            v_max_x - v_min_x + 1,
                            v_max_y - v_min_y + 1,
                        );
                        union_min_x = union_min_x.min(tb.x);
                        union_min_y = union_min_y.min(tb.y);
                        union_max_x = union_max_x.max(v_max_x);
                        union_max_y = union_max_y.max(v_max_y);
                        let tbw = tb.width as usize;
                        let tbh = tb.height as usize;
                        let mut preview_rgba = vec![0u16; tbw * tbh * 4];
                        for (&coord, buf) in &affected_buffers {
                            let (ox, oy) = coord.pixel_origin();
                            let x0 = ox.max(tb.x as i32);
                            let y0 = oy.max(tb.y as i32);
                            let x1 = (ox + TILE_SIZE as i32).min((tb.x + tb.width) as i32);
                            let y1 = (oy + TILE_SIZE as i32).min((tb.y + tb.height) as i32);
                            for py in y0..y1 {
                                let ly = (py - oy) as u32;
                                for px in x0..x1 {
                                    let raw = buf.get_pixel((px - ox) as u32, ly);
                                    if raw[3] == 0 {
                                        continue;
                                    }
                                    let idx = (((py as u32 - tb.y) as usize) * tbw
                                        + ((px as u32 - tb.x) as usize))
                                        * 4;
                                    preview_rgba[idx..idx + 4].copy_from_slice(&raw);
                                }
                            }
                        }
                        targets.push(TransformTargetNode {
                            node_id: nid,
                            kind: TransformTargetKind::Vector {
                                orig_strokes,
                                affected_stroke_ids,
                                unaffected_buffers,
                                target_bounds: tb,
                                preview_rgba,
                            },
                        });
                    }
                    _ => {}
                }
            }

            if targets.is_empty() || union_min_x > union_max_x || union_min_y > union_max_y {
                self.status_message = self
                    .locale
                    .pick(
                        "选区或图层内无可变换内容",
                        "Nothing opaque in selection/layers",
                    )
                    .to_owned();
                return;
            }

            let orig_bounds = RectU32::new(
                union_min_x,
                union_min_y,
                union_max_x - union_min_x + 1,
                union_max_y - union_min_y + 1,
            );
            let hw = orig_bounds.width as f32 * 0.5;
            let hh = orig_bounds.height as f32 * 0.5;
            let cx = orig_bounds.x as f32 + hw;
            let cy = orig_bounds.y as f32 + hh;
            let init_corners = [
                [cx - hw, cy - hh],
                [cx + hw, cy - hh],
                [cx + hw, cy + hh],
                [cx - hw, cy + hh],
            ];
            let mut ft_session = FreeTransformSession {
                layer_id: target_ids[0],
                targets,
                canvas_size: (self.canvas_w, self.canvas_h),
                orig_bounds,
                source_rgba: Vec::new(),
                base_tiles_without_lifted: HashMap::new(),
                mode: TransformMode::ScaleRotate,
                corners: init_corners,
                inv_homography: solve_quad_to_src_homography(
                    &init_corners,
                    orig_bounds.width as f32,
                    orig_bounds.height as f32,
                ),
                mesh_cols: 4,
                mesh_rows: 4,
                mesh_points: mesh_points_from_corners(&init_corners, 4, 4),
                mesh_inv_homographies: vec![None; 9],
                tx: 0.0,
                ty: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                rotation_rad: 0.0,
                drag: None,
            };
            ft_session.recompute_mesh_homographies();
            if let Some(old) = self.gpu_transform_preview_session.take() {
                self.gpu_transform_clear_overlay_pending = Some(old);
            }
            self.gpu_transform_preview_dirty = false;
            self.free_transform = Some(ft_session);
        }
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
        if ft.mode == TransformMode::MeshWarp {
            for (i, mp) in ft.mesh_points.iter().enumerate() {
                let ps = ctrl.doc_to_screen(mp[0], mp[1]);
                if (sx - ps[0]).hypot(sy - ps[1]) <= 12.0 {
                    return TransformDragKind::MeshPoint(i);
                }
            }
            return TransformDragKind::Move;
        }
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
        if self.gpu_transform_preview_session.is_some()
            && self
                .free_transform
                .as_ref()
                .is_some_and(|ft| ft.targets.is_empty())
        {
            self.gpu_transform_preview_dirty = true;
            return;
        }
        let prev_bounds = self.overlay_prev_bounds.take();
        if let Some(prev) = prev_bounds {
            self.clear_overlay_rect_bytes(prev);
        } else {
            self.overlay_rgba.fill(0);
        }
        let Some(ft) = &self.free_transform else {
            if let Some(prev) = prev_bounds {
                self.overlay_dirty_rect = Some(match self.overlay_dirty_rect {
                    Some(d) => rect_u32_union(d, prev),
                    None => prev,
                });
            } else {
                self.overlay_dirty_rect = None;
            }
            self.overlay_dirty = true;
            return;
        };
        let (x0, y0, x1, y1) = ft.transformed_bounds_doc();
        let (ow, oh) = self.overlay_dimensions();
        let expected_overlay = (ow as usize) * (oh as usize) * 4;
        if self.overlay_rgba.len() < expected_overlay {
            self.overlay_rgba.resize(expected_overlay, 0);
        }
        let sx = (self.canvas_w.max(1) as f32) / (ow.max(1) as f32);
        let sy = (self.canvas_h.max(1) as f32) / (oh.max(1) as f32);
        let ox0 = ((x0 as f32 / sx).floor() as i32).clamp(0, ow as i32 - 1);
        let oy0 = ((y0 as f32 / sy).floor() as i32).clamp(0, oh as i32 - 1);
        let ox1 = ((x1 as f32 / sx).ceil() as i32).clamp(0, ow as i32 - 1);
        let oy1 = ((y1 as f32 / sy).ceil() as i32).clamp(0, oh as i32 - 1);
        for py in oy0..=oy1 {
            let row = (py as usize) * (ow as usize);
            let doc_y = (py as f32 + 0.5) * sy;
            for px in ox0..=ox1 {
                let doc_x = (px as f32 + 0.5) * sx;
                let [u, v] = ft.doc_to_source_uv(doc_x, doc_y);
                let lin = if ft.targets.is_empty() {
                    ft.sample_bilinear_linear(u, v)
                } else {
                    ft.sample_targets_bilinear_linear(u, v)
                };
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
        if x1 >= x0 && y1 >= y0 {
            let new_bounds = RectU32::new(
                x0 as u32,
                y0 as u32,
                (x1 - x0 + 1) as u32,
                (y1 - y0 + 1) as u32,
            );
            let dirty = match prev_bounds {
                Some(prev) => rect_u32_union(prev, new_bounds),
                None => new_bounds,
            };
            self.overlay_prev_bounds = Some(new_bounds);
            self.overlay_dirty_rect = Some(match self.overlay_dirty_rect {
                Some(d) => rect_u32_union(d, dirty),
                None => dirty,
            });
        } else if let Some(prev) = prev_bounds {
            self.overlay_dirty_rect = Some(match self.overlay_dirty_rect {
                Some(d) => rect_u32_union(d, prev),
                None => prev,
            });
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

        if ft.targets.is_empty() {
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
        } else {
            let (x0, y0, x1, y1) = ft.transformed_bounds_doc();
            let width_scale = ft.effective_scale_factor();
            let mut tx_cmds = Vec::new();
            for target in &ft.targets {
                match &target.kind {
                    TransformTargetKind::Raster {
                        orig_tiles,
                        base_tiles_without_lifted,
                        target_bounds,
                        source_rgba,
                    } => {
                        let mut merged_tiles = base_tiles_without_lifted.clone();
                        for py in y0..=y1 {
                            for px in x0..=x1 {
                                let [u, v] = ft.doc_to_source_uv(px as f32 + 0.5, py as f32 + 0.5);
                                let doc_u = ft.orig_bounds.x as f32 + u;
                                let doc_v = ft.orig_bounds.y as f32 + v;
                                let tu = doc_u - target_bounds.x as f32;
                                let tv = doc_v - target_bounds.y as f32;
                                if tu < -1.0
                                    || tv < -1.0
                                    || tu > target_bounds.width as f32 + 1.0
                                    || tv > target_bounds.height as f32 + 1.0
                                {
                                    continue;
                                }
                                let lin = sample_rgba_bilinear_linear(
                                    source_rgba,
                                    target_bounds.width,
                                    target_bounds.height,
                                    tu,
                                    tv,
                                );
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
                        for &c in orig_tiles.keys() {
                            if !coords.contains(&c) {
                                coords.push(c);
                            }
                        }
                        coords.sort();
                        let mut deltas = Vec::new();
                        for coord in coords {
                            let before = orig_tiles.get(&coord).copied();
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
                            tx_cmds.push(KernelCommand::PatchRasterTiles {
                                layer_id: target.node_id,
                                deltas,
                                source_meta: None,
                            });
                        }
                    }
                    TransformTargetKind::Vector {
                        orig_strokes,
                        affected_stroke_ids,
                        ..
                    } => {
                        let Some(node) = snap.node(target.node_id) else {
                            continue;
                        };
                        let existing_tiles = node.tiles().cloned().unwrap_or_default();
                        let mut ops = Vec::new();
                        let updated_all: Vec<VectorStroke> = orig_strokes
                            .iter()
                            .map(|st| {
                                if affected_stroke_ids.contains(&st.id) {
                                    let pts: Vec<VectorPoint> = st
                                        .points
                                        .iter()
                                        .map(|pt| {
                                            let [nx, ny] =
                                                ft.source_doc_to_transformed_doc(pt.x, pt.y);
                                            VectorPoint {
                                                x: nx,
                                                y: ny,
                                                pressure: pt.pressure,
                                                tilt_x: pt.tilt_x,
                                                tilt_y: pt.tilt_y,
                                                corner: pt.corner,
                                            }
                                        })
                                        .collect();
                                    let transformed = VectorStroke {
                                        id: st.id,
                                        brush_preset_id: st.brush_preset_id.clone(),
                                        color: st.color,
                                        width: (st.width * width_scale).clamp(0.5, 512.0),
                                        opacity: st.opacity,
                                        style: st.style.clone(),
                                        points: Arc::new(pts),
                                    };
                                    ops.push(VectorOp::ReplaceStroke(transformed.clone()));
                                    transformed
                                } else {
                                    st.clone()
                                }
                            })
                            .collect();
                        let Ok(mut scratch) = Self::rasterize_vector_strokes_bounded_dims(
                            &updated_all,
                            self.canvas_w,
                            self.canvas_h,
                        ) else {
                            self.status_message = self
                                .locale
                                .pick(
                                    "矢量光栅化超出预算，已取消本次变换",
                                    "Vector rasterization exceeded budget; transform canceled",
                                )
                                .to_owned();
                            return;
                        };
                        let mut deltas = Vec::new();
                        for (coord, buf) in scratch.drain() {
                            let before = existing_tiles.get(&coord).copied();
                            let after = self.router.store_mut().pool_mut().insert(buf);
                            if before != after {
                                deltas.push(TileDelta {
                                    coord,
                                    before,
                                    after,
                                });
                            }
                        }
                        for &coord in existing_tiles.keys() {
                            if !deltas.iter().any(|d| d.coord == coord) {
                                deltas.push(TileDelta {
                                    coord,
                                    before: existing_tiles.get(&coord).copied(),
                                    after: None,
                                });
                            }
                        }
                        if !ops.is_empty() || !deltas.is_empty() {
                            tx_cmds.push(KernelCommand::MutateVectorStrokes {
                                layer_id: target.node_id,
                                ops,
                                tile_deltas: deltas,
                            });
                        }
                    }
                }
            }
            if !tx_cmds.is_empty() {
                let _ = self.router.store_mut().commit(
                    "main",
                    self.locale.pick("自由变换", "Free Transform"),
                    AuthorKind::Human,
                    KernelCommand::Transaction {
                        label: "Free Transform".to_owned(),
                        author: AuthorKind::Human,
                        commands: tx_cmds,
                    },
                );
                self.refresh_layer_thumbnails();
            }
        }
        if let Some(session) = self.gpu_transform_preview_session.take() {
            self.gpu_transform_clear_overlay_pending = Some(session);
        }
        self.gpu_transform_preview_dirty = false;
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
            if let Some(session) = self.gpu_transform_preview_session.take() {
                self.gpu_transform_clear_overlay_pending = Some(session);
            }
            self.gpu_transform_preview_dirty = false;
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
            (self.canvas_w, self.canvas_h),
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

        if let Some(depth_t) = sync.ref_plane_depth_norm {
            if depth_t.is_finite() {
                self.bridge_depth_split_t = depth_t.clamp(0.02, 0.98);
            }
        }

        self.bridge_sync_seq = self.bridge_sync_seq.wrapping_add(1);
        let sync_seq = self.bridge_sync_seq;
        let mut received_depth = false;
        for pass in sync.passes {
            if pass.kind == BridgePassKind::Shaded && pass.slot_name.is_none() {
                self.bridge_last_shaded = Some(BridgeCachedPass {
                    sync_seq,
                    width: pass.width,
                    height: pass.height,
                    rgba: pass.rgba.clone(),
                });
            } else if pass.kind == BridgePassKind::Depth {
                self.bridge_last_depth = Some(BridgeCachedPass {
                    sync_seq,
                    width: pass.width,
                    height: pass.height,
                    rgba: pass.rgba.clone(),
                });
                received_depth = true;
            }
            let slot = pass
                .slot_name
                .as_deref()
                .map(|s| format!("blender:{s}"))
                .unwrap_or_else(|| pass.kind.slot_key().to_owned());
            let layer_name = pass
                .layer_name
                .as_deref()
                .unwrap_or_else(|| pass.kind.default_layer_name(zh));
            let insert_above = pass.insert_above_active
                || matches!(
                    pass.kind,
                    BridgePassKind::ShadowAo | BridgePassKind::Emission
                );
            self.replace_or_create_reference_layer(
                &slot,
                layer_name,
                SemanticRole::Reference,
                pass.blend_mode,
                pass.opacity,
                &pass.rgba,
                pass.width,
                pass.height,
                pass.auto_white_to_alpha,
                insert_above,
            );
        }

        if received_depth {
            self.split_blender_by_depth(self.bridge_depth_split_t);
        }

        if sync.auto_perspective_guide {
            if let Some(cam) = sync.camera {
                self.perspective_guide = Some(compute_perspective_guide(
                    &cam,
                    self.canvas_w,
                    self.canvas_h,
                ));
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

    /// Refreshes the shared PNG-export cache only when an active Blender client has touched the bridge.
    pub fn refresh_bridge_export_cache_if_needed(&self) {
        if self
            .bridge_server
            .as_ref()
            .is_some_and(BridgeServer::has_active_client)
        {
            self.refresh_bridge_export_cache();
        }
    }

    /// Refreshes the shared PNG-export cache served by `GET /v1/canvas` for Blender pull.
    pub fn refresh_bridge_export_cache(&self) {
        if self.bridge_server.is_none() {
            return;
        }
        let expected_len = (self.canvas_w as usize) * (self.canvas_h as usize) * 4;
        let composite = if self.committed_rgba_cache.len() == expected_len && !self.committed_dirty
        {
            self.committed_rgba_cache.clone()
        } else {
            let Some(c) = self.composite_committed_rgba() else {
                return;
            };
            c
        };
        let active_rgba = self
            .render_single_layer_rgba(self.active_layer)
            .unwrap_or_else(|| vec![0u8; expected_len]);
        let blender_excluded: HashSet<NodeId> = self
            .bridge_slot_layers
            .iter()
            .filter(|(k, _)| k.starts_with("blender:"))
            .map(|(_, &id)| id)
            .collect();
        let art_2d_rgba = if blender_excluded.is_empty() {
            composite.clone()
        } else {
            self.composite_excluding_layers(&blender_excluded)
                .unwrap_or_else(|| composite.clone())
        };
        if let Ok(mut guard) = self.bridge_export_cache.lock() {
            guard.width = self.canvas_w;
            guard.height = self.canvas_h;
            guard.composite_rgba = composite;
            guard.active_layer_rgba = active_rgba;
            guard.art_2d_rgba = art_2d_rgba;
        }
    }

    fn composite_excluding_layers(&self, excluded: &HashSet<NodeId>) -> Option<Vec<u8>> {
        let snap = self.router.store().snapshot("main").ok()?;
        let root = snap.node(snap.root_id)?;
        let mut nodes = (*snap.nodes).clone();
        if let Some(root_mut) = nodes.get_mut(&snap.root_id) {
            let mut r = (**root_mut).clone();
            r.children.retain(|id| !excluded.contains(id));
            *root_mut = Arc::new(r);
        }
        for node_arc in nodes.values_mut() {
            if node_arc.children.iter().any(|id| excluded.contains(id)) {
                let mut n = (**node_arc).clone();
                n.children.retain(|id| !excluded.contains(id));
                *node_arc = Arc::new(n);
            }
        }
        let _ = root;
        let filtered = DocumentSnapshot {
            revision_id: snap.revision_id,
            root_id: snap.root_id,
            nodes: Arc::new(nodes),
            canvas_size: snap.canvas_size,
            color_profile: snap.color_profile,
            dpi: snap.dpi,
        };
        Some(composite_roi(
            &filtered,
            self.router.store().pool(),
            RectU32::new(0, 0, self.canvas_w, self.canvas_h),
        ))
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
            dpi: snap.dpi,
        };
        Some(composite_roi(
            &isolated,
            self.router.store().pool(),
            RectU32::new(0, 0, self.canvas_w, self.canvas_h),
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
        insert_top: bool,
    ) {
        if src_w == 0 || src_h == 0 || rgba.len() < (src_w as usize) * (src_h as usize) * 4 {
            return;
        }

        let mut target_layer = self.bridge_slot_layers.get(slot_key).copied();
        if let Some(lid) = target_layer {
            let valid_slot_layer = self
                .router
                .store()
                .snapshot("main")
                .ok()
                .and_then(|s| s.node(lid).cloned())
                .is_some_and(|n| {
                    n.semantic.role == role && matches!(n.content, NodeContent::Raster { .. })
                });
            if !valid_slot_layer {
                target_layer = None;
            }
        }

        let mut commands = Vec::new();
        let layer_id = if let Some(lid) = target_layer {
            commands.push(KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                node_id: lid,
                patch: NodePropsPatch {
                    visible: Some(true),
                    opacity: Some(opacity),
                    blend_mode: Some(blend_mode),
                    ..Default::default()
                },
            }));
            lid
        } else {
            let lid = self.router.store_mut().alloc_node_id();
            let insert_idx = if insert_top {
                None
            } else {
                self.router.store().snapshot("main").ok().and_then(|s| {
                    s.node(s.root_id).map(|r| {
                        r.children
                            .iter()
                            .position(|id| {
                                s.node(*id)
                                    .is_some_and(|n| n.semantic.role != SemanticRole::Background)
                            })
                            .unwrap_or(r.children.len())
                    })
                })
            };
            commands.push(KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: lid,
                parent: NodeId(0),
                index: insert_idx,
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

        // Aspect-preserving centered fit inside canvas_w x canvas_h
        let scale =
            ((self.canvas_w as f32) / (src_w as f32)).min((self.canvas_h as f32) / (src_h as f32));
        let dst_w = ((src_w as f32) * scale).round().max(1.0) as i32;
        let dst_h = ((src_h as f32) * scale).round().max(1.0) as i32;
        let off_x = ((self.canvas_w as i32) - dst_w) / 2;
        let off_y = ((self.canvas_h as i32) - dst_h) / 2;

        let mut next_tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
        for py in 0..dst_h {
            let doc_y = off_y + py;
            if doc_y < 0 || doc_y >= self.canvas_h as i32 {
                continue;
            }
            let sy = (((py as f32) + 0.5) / (dst_h as f32) * (src_h as f32) - 0.5)
                .clamp(0.0, (src_h - 1) as f32);
            let y0 = sy.floor() as u32;
            let y1 = (y0 + 1).min(src_h - 1);
            let fy = sy - y0 as f32;

            for px in 0..dst_w {
                let doc_x = off_x + px;
                if doc_x < 0 || doc_x >= self.canvas_w as i32 {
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

    fn set_slot_layer_visible(&mut self, slot_key: &str, visible: bool) {
        let Some(&lid) = self.bridge_slot_layers.get(slot_key) else {
            return;
        };
        let _ = self.router.store_mut().commit(
            "main",
            "Toggle reference slot visibility",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                node_id: lid,
                patch: NodePropsPatch {
                    visible: Some(visible),
                    ..Default::default()
                },
            }),
        );
    }

    fn split_blender_by_depth(&mut self, threshold: f32) {
        let (Some(shaded), Some(depth)) = (&self.bridge_last_shaded, &self.bridge_last_depth)
        else {
            self.status_message = self
                .locale
                .pick(
                    "请先从 Blender 推送 Shaded 与 Depth 通道",
                    "Push both Shaded and Depth passes from Blender first",
                )
                .to_owned();
            return;
        };
        if shaded.sync_seq != depth.sync_seq
            || shaded.width != depth.width
            || shaded.height != depth.height
        {
            self.status_message = self
                .locale
                .pick(
                    "请同时推送同一帧的 Shaded 与 Depth 通道后再拆分",
                    "Push paired Shaded and Depth passes from the same Blender sync before splitting",
                )
                .to_owned();
            return;
        }
        let w = shaded.width;
        let h = shaded.height;
        let (fg_rgba, bg_rgba) =
            split_rgba_by_depth_map(&shaded.rgba, &depth.rgba, w, h, threshold, 0.04);
        let bg_name = self
            .locale
            .pick("Blender · 背景层 (BG)", "Blender · Background (BG)");
        let fg_name = self
            .locale
            .pick("Blender · 前景层 (FG)", "Blender · Foreground (FG)");

        self.set_slot_layer_visible("blender:shaded", false);
        self.replace_or_create_reference_layer(
            "blender:bg",
            bg_name,
            SemanticRole::Reference,
            BlendMode::Normal,
            0.90,
            &bg_rgba,
            w,
            h,
            false,
            false,
        );
        self.replace_or_create_reference_layer(
            "blender:fg",
            fg_name,
            SemanticRole::Reference,
            BlendMode::Normal,
            0.95,
            &fg_rgba,
            w,
            h,
            false,
            true,
        );
        self.refresh_layer_thumbnails();
        self.refresh_navigator_thumbnail();
        self.refresh_bridge_export_cache();
        self.committed_dirty = true;
        self.status_message = format!(
            "{} ({:.0}%)",
            self.locale.pick(
                "已按深度拆分为 Blender 前景/背景层",
                "Split Blender into FG/BG layers"
            ),
            threshold * 100.0
        );
    }

    /// Refreshes local Blender detection (`--version` + extension installed status).
    pub fn refresh_blender_detection(&mut self) {
        let report = blender_runtime::detect_blender_full(self.blender_custom_path.as_deref());
        self.blender_install = report.installation;
        self.blender_extension_installed = report.extension_installed;
    }

    fn start_install_blender_on_demand(&mut self) {
        let loc = self.locale;
        let label = loc
            .pick(
                "正在按需下载安装独立 Blender 组件，请稍候…",
                "Downloading & installing Blender on demand…",
            )
            .to_owned();
        self.blender_install_in_progress = true;
        self.spawn_background_job(
            label,
            move || match blender_runtime::install_blender_on_demand() {
                Ok(inst) => BgJobResult {
                    message: format!(
                        "{}: {} ({})",
                        loc.pick("Blender 按需安装完成", "Blender installed on demand"),
                        inst.executable.display(),
                        inst.version.as_deref().unwrap_or("LTS")
                    ),
                    refresh_backend: false,
                    refresh_blender: true,
                },
                Err(err) => BgJobResult {
                    message: format!(
                        "{}: {err}",
                        loc.pick("按需安装 Blender 失败", "On-demand Blender install failed")
                    ),
                    refresh_backend: false,
                    refresh_blender: true,
                },
            },
        );
    }

    fn start_install_blender_bridge_extension(&mut self) {
        let loc = self.locale;
        let Some(exe) = self.blender_install.as_ref().map(|i| i.executable.clone()) else {
            self.status_message = loc
                .pick(
                    "未检测到本地 Blender，请先按需安装或手动指定路径",
                    "Blender not found; install on demand or choose Blender path first",
                )
                .to_owned();
            return;
        };
        let label = loc
            .pick(
                "正在向 Blender 安装 Saier 桥接扩展…",
                "Installing Saier Bridge extension into Blender…",
            )
            .to_owned();
        self.blender_install_in_progress = true;
        self.spawn_background_job(
            label,
            move || match blender_runtime::install_bridge_extension(&exe) {
                Ok(msg) => BgJobResult {
                    message: format!(
                        "{} ({msg})",
                        loc.pick(
                            "已安装 Blender 桥接扩展",
                            "Installed Blender bridge extension"
                        )
                    ),
                    refresh_backend: false,
                    refresh_blender: true,
                },
                Err(err) => BgJobResult {
                    message: format!(
                        "{}: {err}",
                        loc.pick(
                            "安装 Blender 桥接扩展失败",
                            "Bridge extension install failed"
                        )
                    ),
                    refresh_backend: false,
                    refresh_blender: true,
                },
            },
        );
    }

    fn launch_blender_with_bridge(&mut self, blend_path: Option<&str>) {
        let loc = self.locale;
        if self.blender_install.is_none() {
            self.refresh_blender_detection();
        }
        let Some(exe) = self.blender_install.as_ref().map(|i| i.executable.clone()) else {
            self.status_message = loc
                .pick(
                    "未检测到本地 Blender，请先一键安装或指定路径",
                    "Blender not found; install on demand or set Blender path first",
                )
                .to_owned();
            return;
        };

        if self.bridge_server.is_none() {
            self.start_bridge_default();
        }
        let Some(port) = self.bridge_port() else {
            return;
        };
        self.refresh_bridge_export_cache();

        if !blender_runtime::is_bridge_extension_up_to_date(&exe) {
            if let Err(err) = blender_runtime::install_bridge_extension(&exe) {
                self.blender_extension_installed = false;
                self.status_message = format!(
                    "{}: {err}",
                    loc.pick(
                        "安装或启用 Blender 桥接扩展失败，已中止启动",
                        "Failed to install or enable Blender bridge extension; launch aborted",
                    )
                );
                return;
            }
            if !blender_runtime::is_bridge_extension_up_to_date(&exe) {
                self.blender_extension_installed = false;
                self.status_message = loc
                    .pick(
                        "Blender 桥接扩展安装后校验未通过（未启用或版本不匹配），已中止启动",
                        "Blender bridge extension failed post-install enabled/version verification; launch aborted",
                    )
                    .to_owned();
                return;
            }
            self.blender_extension_installed = true;
        } else {
            self.blender_extension_installed = true;
        }

        let blend = blend_path
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(Path::new);
        match blender_runtime::launch_blender_with_bridge(&exe, port, self.canvas_size(), blend) {
            Ok(()) => {
                self.status_message = format!(
                    "{} (127.0.0.1:{port})",
                    loc.pick(
                        "已启动 Blender 并自动回连 Saier 桥接",
                        "Launched Blender pre-wired to Saier Bridge"
                    )
                );
            }
            Err(err) => {
                self.status_message = format!(
                    "{}: {err}",
                    loc.pick("启动 Blender 失败", "Failed to launch Blender")
                );
            }
        }
    }

    fn apply_poster_gradient_map_preset(&mut self, preset: &str) {
        let Some(spec) = poster_gradient_map_spec(preset) else {
            return;
        };
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(root) = snap.node(snap.root_id) else {
            return;
        };
        let active_idx = root.children.iter().position(|&id| id == self.active_layer);
        let active_node = snap.node(self.active_layer);
        let should_clip = active_idx.is_some_and(|idx| idx > 0)
            && active_node.is_some_and(|n| {
                n.semantic.role == SemanticRole::Reference
                    || n.tiles().is_some_and(|t| !t.is_empty())
            });
        let insert_idx = if should_clip {
            active_idx.map(|idx| idx + 1)
        } else {
            None
        };
        let id = self.router.store_mut().alloc_node_id();
        let name = format!(
            "{} · {}",
            self.locale.pick("渐变映射", "Gradient Map"),
            preset
        );
        let mut commands = vec![KernelCommand::MutateSceneTree(TreeOp::CreateNode {
            id,
            parent: NodeId(0),
            index: insert_idx,
            name: name.clone(),
            kind: NodeKind::Adjustment(spec),
            semantic: SemanticMeta::default(),
        })];
        if should_clip {
            commands.push(KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                node_id: id,
                patch: NodePropsPatch {
                    clipping_mask: Some(true),
                    ..Default::default()
                },
            }));
        }
        let _ = self.router.store_mut().commit(
            "main",
            &name,
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: name.clone(),
                author: AuthorKind::Human,
                commands,
            },
        );
        self.active_layer = id;
        self.committed_dirty = true;
        self.refresh_layer_thumbnails();
        self.refresh_navigator_thumbnail();
        self.status_message = format!("{} {name}", self.locale.pick("已套用", "Applied"));
    }

    fn persist_timelapse_and_trajectory(
        &self,
        db: &mut SaierProjectDb,
    ) -> Result<(usize, usize), String> {
        persist_tab_timelapse_and_trajectory(db, &self.timelapse, &self.trajectory)
    }

    fn restore_timelapse_and_trajectory(&mut self, db: &SaierProjectDb) {
        if let Ok(stored) = db.load_timelapse_frames() {
            let frames: Vec<TimelapseFrame> = stored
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
            self.timelapse.replace_frames(frames);
        } else {
            self.timelapse.clear();
        }
        if let Ok(Some(blob)) = db.load_trajectory_blob() {
            if let Ok(strokes) = TrajectoryRecorder::decode_zstd(&blob) {
                self.trajectory.replace_strokes(strokes);
                self.refresh_desktop_trajectory_meta();
                return;
            }
        }
        self.trajectory.replace_strokes(Vec::new());
    }

    fn spawn_background_job<F>(&mut self, label: String, work: F)
    where
        F: FnOnce() -> BgJobResult + Send + 'static,
    {
        if self.bg_job_rx.is_some() {
            self.status_message = self
                .locale
                .pick(
                    "已有后台导出或安装任务正在运行，请稍候…",
                    "A background export or install job is already running…",
                )
                .to_owned();
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.bg_job_label = Some(label.clone());
        self.status_message = label;
        self.bg_job_rx = Some(rx);
        let _ = std::thread::Builder::new()
            .name("saier-bg-job".to_owned())
            .spawn(move || {
                let result = work();
                let _ = tx.send(result);
            });
    }

    fn start_export_timelapse_png_dir(&mut self, out_dir: PathBuf) {
        let loc = self.locale;
        let tl = self.timelapse.clone();
        let label = format!(
            "{} {}…",
            loc.pick("正在导出 PNG 帧序列至", "Exporting PNG sequence to"),
            out_dir.display()
        );
        self.spawn_background_job(label, move || match tl.export_png_sequence(&out_dir) {
            Ok(n) => BgJobResult {
                message: format!(
                    "{} {n} {} {}",
                    loc.pick("已导出", "Exported"),
                    loc.pick("帧延时摄影至", "timelapse PNG frames to"),
                    out_dir.display()
                ),
                refresh_backend: false,
                refresh_blender: false,
            },
            Err(err) => BgJobResult {
                message: format!(
                    "{}: {err}",
                    loc.pick("导出 PNG 帧序列失败", "PNG sequence export failed")
                ),
                refresh_backend: false,
                refresh_blender: false,
            },
        });
    }

    fn start_export_timelapse_mp4(&mut self, out_path: PathBuf, target_secs: Option<u32>) {
        let loc = self.locale;
        let zh = matches!(loc, Locale::ZhCn);
        let tl = self.timelapse.clone();
        let dur_label = match target_secs {
            Some(s) => format!("{s}s"),
            None => loc.pick("完整", "Full").to_owned(),
        };
        let label = format!(
            "{} ({dur_label})…",
            loc.pick("正在后台渲染延时视频", "Rendering timelapse video")
        );
        self.spawn_background_job(label, move || {
            match tl.export_mp4_smart(&out_path, target_secs, 30) {
                Ok(rep) => BgJobResult {
                    message: format!(
                        "{} ({dur_label}) -> {} [{}] ({} {}, {:.1} KB)",
                        loc.pick("已导出延时视频", "Exported timelapse"),
                        rep.output_path.display(),
                        rep.backend.label(zh),
                        rep.frame_count,
                        loc.pick("帧", "frames"),
                        (rep.file_bytes as f64) / 1024.0
                    ),
                    refresh_backend: true,
                    refresh_blender: false,
                },
                Err(err) => BgJobResult {
                    message: format!(
                        "{}: {err}",
                        loc.pick("导出延时视频失败", "Timelapse export failed")
                    ),
                    refresh_backend: false,
                    refresh_blender: false,
                },
            }
        });
    }

    fn start_export_trajectory_mp4(&mut self, out_path: PathBuf) {
        let loc = self.locale;
        let zh = matches!(loc, Locale::ZhCn);
        let traj = self.trajectory.clone();
        let cw = self.canvas_w;
        let ch = self.canvas_h;
        let opts = TrajectoryReplayOptions {
            paper_rgba: [251, 250, 247, 255],
            show_cursor: self.replay_show_cursor,
            include_hover: self.hover_trajectory_enabled,
            animate_fills: true,
        };
        let label = loc
            .pick(
                "正在后台渲染逐笔轨迹视频…",
                "Rendering stroke trajectory video…",
            )
            .to_owned();
        self.spawn_background_job(label, move || {
            match traj.export_trajectory_mp4_with_options(&out_path, cw, ch, 1024, 15, 30, opts) {
                Ok(rep) => BgJobResult {
                    message: format!(
                        "{} -> {} [{}] ({} {}, {:.1} KB)",
                        loc.pick("已导出逐笔轨迹视频", "Exported trajectory video"),
                        rep.output_path.display(),
                        rep.backend.label(zh),
                        rep.frame_count,
                        loc.pick("帧", "frames"),
                        (rep.file_bytes as f64) / 1024.0
                    ),
                    refresh_backend: true,
                    refresh_blender: false,
                },
                Err(err) => BgJobResult {
                    message: format!(
                        "{}: {err}",
                        loc.pick("导出轨迹视频失败", "Trajectory export failed")
                    ),
                    refresh_backend: false,
                    refresh_blender: false,
                },
            }
        });
    }

    fn start_install_ffmpeg_on_demand(&mut self) {
        let loc = self.locale;
        let label = loc
            .pick(
                "正在按需下载安装独立 FFmpeg 组件，请稍候…",
                "Installing standalone FFmpeg on demand…",
            )
            .to_owned();
        self.spawn_background_job(label, move || match install_ffmpeg_on_demand(None) {
            Ok(bin_path) => BgJobResult {
                message: format!(
                    "{}: {}",
                    loc.pick(
                        "FFmpeg 按需安装就绪 (支持 H.264 MP4)",
                        "FFmpeg ready for H.264 MP4"
                    ),
                    bin_path.display()
                ),
                refresh_backend: true,
                refresh_blender: false,
            },
            Err(err) => BgJobResult {
                message: format!(
                    "{}: {err}",
                    loc.pick(
                        "按需安装 FFmpeg 失败（仍可使用内置视频导出）",
                        "On-demand FFmpeg install failed (built-in export still works)"
                    )
                ),
                refresh_backend: true,
                refresh_blender: false,
            },
        });
    }

    fn save_tab_project_by_id(
        &mut self,
        tab_id: u64,
        expected_generation: Option<u64>,
        explicit_path: Option<&Path>,
        _viewport_w: f32,
        _viewport_h: f32,
    ) -> bool {
        self.last_save_succeeded = false;
        let loc = self.locale;
        let Some(target_idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return false;
        };
        let tab_gen = if target_idx == self.active_tab_index {
            self.document_generation
        } else {
            self.tabs[target_idx].document_generation
        };
        if let Some(expected_gen) = expected_generation {
            if tab_gen != expected_gen {
                self.status_message = loc
                    .pick(
                        "标签页文档已更换，已取消过期的保存操作",
                        "Tab document changed; cancelled stale save operation",
                    )
                    .to_owned();
                return false;
            }
        }
        let orig_tab_id = self.tabs.get(self.active_tab_index).map(|t| t.id);
        if target_idx != self.active_tab_index {
            self.switch_document_tab(target_idx);
        }
        let (target_path, owned_empty_reservation) = match explicit_path {
            Some(p) => (p.to_path_buf(), None),
            None => match self.current_project_path.clone() {
                Some(p) => (p, None),
                None => {
                    let res = match self.custom_autosave_dir.as_deref() {
                        Some(dir) => reserve_non_colliding_project_path_in_dir(
                            dir,
                            tab_id,
                            self.tabs.len() <= 1,
                        ),
                        None => reserve_non_colliding_project_path(tab_id, self.tabs.len() <= 1),
                    };
                    match res {
                        Ok((p, reserved_id)) => (p, Some(reserved_id)),
                        Err(e) => {
                            self.status_message =
                                format!("{}: {e}", loc.pick("保存工程失败", "Save project failed"));
                            if let Some(orig_id) = orig_tab_id.filter(|&id| id != tab_id) {
                                if let Some(orig_idx) =
                                    self.tabs.iter().position(|t| t.id == orig_id)
                                {
                                    if orig_idx != self.active_tab_index {
                                        self.switch_document_tab(orig_idx);
                                    }
                                }
                            }
                            return false;
                        }
                    }
                }
            },
        };
        let ok = self.save_project_to_path(&target_path, owned_empty_reservation);
        if let Some(orig_id) = orig_tab_id.filter(|&id| id != tab_id) {
            if let Some(orig_idx) = self.tabs.iter().position(|t| t.id == orig_id) {
                if orig_idx != self.active_tab_index {
                    self.switch_document_tab(orig_idx);
                }
            }
        }
        self.last_save_succeeded = ok;
        ok
    }

    pub fn check_external_project_change(&mut self) -> bool {
        let Some(display_path) = self.current_project_path.clone() else {
            return false;
        };
        let Some((ref io_path, Some(loaded_fp))) = self.last_loaded_file_fingerprint else {
            return false;
        };
        let io_path = io_path.clone();

        let disk_meta = match std::fs::metadata(&io_path) {
            Ok(_) => file_meta_tuple(&io_path),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let changed = self.external_conflict_path.as_ref() != Some(&display_path);
                self.external_conflict_path = Some(display_path);
                return changed;
            }
            Err(_) => return false,
        };

        if self.last_loaded_file_meta.is_some() && disk_meta == self.last_loaded_file_meta {
            return false;
        }

        let Ok(_read_lock) = ProjectWriteLock::try_acquire_lock_only(&io_path) else {
            return false;
        };
        let Ok(current_fp) = project_file_fingerprint(&io_path) else {
            return false;
        };
        if current_fp == Some(loaded_fp) {
            self.last_loaded_file_meta = disk_meta;
            let cleared = self.external_conflict_path.take().is_some();
            return cleared;
        }

        let changed = self.external_conflict_path.as_ref() != Some(&display_path);
        self.external_conflict_path = Some(display_path);
        changed
    }

    fn resolve_conflict_save_copy(&mut self) {
        let loc = self.locale;
        let Some(target) = self
            .external_conflict_path
            .clone()
            .or_else(|| self.current_project_path.clone())
        else {
            return;
        };
        let conflict_path = build_conflict_copy_path(&target);
        if self.save_project_to_path_with_policy(
            &conflict_path,
            None,
            SaveConflictPolicy::NoClobber,
        ) {
            self.status_message = format!(
                "{}: {}",
                loc.pick("已另存冲突副本", "Saved conflict copy"),
                conflict_path.display()
            );
        }
    }

    fn resolve_conflict_reload(&mut self) {
        let Some(target) = self
            .external_conflict_path
            .clone()
            .or_else(|| self.current_project_path.clone())
        else {
            return;
        };
        self.load_project_from_path(&target);
    }

    fn resolve_conflict_overwrite(&mut self) {
        let Some(target) = self
            .external_conflict_path
            .clone()
            .or_else(|| self.current_project_path.clone())
        else {
            return;
        };
        self.save_project_to_path_with_policy(&target, None, SaveConflictPolicy::ForceOverwrite);
    }

    fn save_project_to_path(
        &mut self,
        path: &Path,
        owned_empty_reservation: Option<ProjectFileIdentity>,
    ) -> bool {
        self.save_project_to_path_with_policy(
            path,
            owned_empty_reservation,
            SaveConflictPolicy::Checked,
        )
    }

    fn prepare_staged_project_bundle(
        &mut self,
        path: &Path,
        owned_empty_reservation: Option<ProjectFileIdentity>,
        policy: SaveConflictPolicy,
        save_id: u64,
    ) -> Result<PendingCoordinatedSave, String> {
        let loc = self.locale;
        let io_path = match resolve_canonical_project_path(path) {
            Ok(resolved) => resolved,
            Err(e) => {
                cleanup_reserved_empty_file(path, owned_empty_reservation.as_ref());
                return Err(format!(
                    "{}: {e}",
                    loc.pick("保存工程失败", "Save project failed")
                ));
            }
        };
        let canonical_session = resolve_canonical_project_path(&self.autosave_session_path)
            .unwrap_or_else(|_| self.autosave_session_path.clone());
        let canonical_legacy_autosave = resolve_canonical_project_path(&autosave_project_path())
            .unwrap_or_else(|_| autosave_project_path());
        let canonical_autosave_dir = resolve_canonical_project_path(&self.effective_autosave_dir())
            .unwrap_or_else(|_| self.effective_autosave_dir());
        let canonical_restored = self
            .restored_recovery_path
            .as_deref()
            .map(|p| resolve_canonical_project_path(p).unwrap_or_else(|_| p.to_path_buf()));
        let io_identity = canonical_file_identity(&io_path).ok();
        let is_recovery_identity = |candidate: &Path| -> bool {
            io_identity.is_some() && canonical_file_identity(candidate).ok() == io_identity
        };
        if io_path == canonical_session
            || io_path == canonical_legacy_autosave
            || io_path.starts_with(&canonical_autosave_dir)
            || canonical_restored.as_deref() == Some(io_path.as_path())
            || is_recovery_identity(&self.autosave_session_path)
            || is_recovery_identity(&autosave_project_path())
            || self
                .restored_recovery_path
                .as_deref()
                .is_some_and(is_recovery_identity)
        {
            cleanup_reserved_empty_file(&io_path, owned_empty_reservation.as_ref());
            return Err(loc
                .pick(
                    "不能覆盖内部自动恢复路径，请选择其他保存位置",
                    "Cannot overwrite internal autosave recovery path; choose another destination",
                )
                .to_owned());
        }

        if let Some(parent) = io_path.parent() {
            if !parent.as_os_str().is_empty() {
                if let Err(e) = std::fs::create_dir_all(parent) {
                    cleanup_reserved_empty_file(&io_path, owned_empty_reservation.as_ref());
                    return Err(format!(
                        "{}: {e}",
                        loc.pick("保存工程失败", "Save project failed")
                    ));
                }
            }
        }

        if let Some(ref reserved_ident) = owned_empty_reservation {
            if canonical_file_identity(&io_path).ok().as_ref() != Some(reserved_ident) {
                return Err(format!(
                    "{}: {}",
                    loc.pick("保存工程失败", "Save project failed"),
                    loc.pick(
                        "目标保留文件在保存前已发生外部变更",
                        "Reserved project file changed externally before save"
                    )
                ));
            }
        }

        let expected_fp = match policy {
            SaveConflictPolicy::NoClobber => Some(None),
            SaveConflictPolicy::ForceOverwrite => None,
            SaveConflictPolicy::Checked => {
                if owned_empty_reservation.is_some() {
                    Some(Some((0, 0xcbf2_9ce4_8422_2325)))
                } else {
                    match &self.last_loaded_file_fingerprint {
                        Some((loaded_path, fp)) if *loaded_path == io_path => Some(*fp),
                        _ => None,
                    }
                }
            }
        };

        let saved_commit_id = self.router.store().head_commit_id("main").ok();
        let tab_id = self.tabs.get(self.active_tab_index).map_or(1, |t| t.id);
        let target_doc_gen = self.document_generation;

        let prep_res = (|| -> Result<PendingCoordinatedSave, StorageError> {
            let staging_dir = StagedProjectDir::create()?;
            let staging_path = staging_dir.db_path();
            let mut db = SaierProjectDb::open(&staging_path)?;
            let stats = db.save_store(self.router.store())?;
            let (tl_frames, traj_bytes) = self
                .persist_timelapse_and_trajectory(&mut db)
                .map_err(|e| StorageError::Io(std::io::Error::other(e)))?;
            let captured = self.capture_current_canvas_thumbnail();
            if let Some((tw, th, _, ref png_bytes)) = captured {
                db.save_preview_png(tw, th, png_bytes)?;
            }
            db.checkpoint_and_close()?;
            Ok(PendingCoordinatedSave {
                save_id,
                tab_id,
                target_doc_gen,
                display_path: path.to_path_buf(),
                io_path: io_path.clone(),
                staging_dir,
                staging_path,
                expected_fp,
                owned_empty_reservation: owned_empty_reservation.clone(),
                saved_commit_id,
                written_tiles: stats.written_tiles,
                tl_frames,
                traj_bytes,
                captured,
            })
        })();

        match prep_res {
            Ok(pending) => Ok(pending),
            Err(e) => {
                cleanup_reserved_empty_file(&io_path, owned_empty_reservation.as_ref());
                Err(format!(
                    "{}: {e}",
                    loc.pick("保存工程失败", "Save project failed")
                ))
            }
        }
    }

    fn apply_save_publish_outcome(
        &mut self,
        pending: PendingCoordinatedSave,
        publish_result: Result<(u64, u64), StorageError>,
    ) -> bool {
        let loc = self.locale;
        match publish_result {
            Ok(new_fp) => {
                self.current_project_path = Some(pending.display_path.clone());
                self.last_loaded_file_meta = file_meta_tuple(&pending.io_path);
                self.last_loaded_file_fingerprint = Some((pending.io_path.clone(), Some(new_fp)));
                self.external_conflict_path = None;
                if let Some(tab) = self.tabs.get_mut(self.active_tab_index) {
                    if let Some(stem) = pending.display_path.file_stem().and_then(|s| s.to_str()) {
                        if !stem.is_empty() {
                            tab.title = stem.to_owned();
                        }
                    }
                }
                self.last_saved_commit_id = pending.saved_commit_id;
                if self.router.store().head_commit_id("main").ok() == pending.saved_commit_id {
                    self.last_autosave_commit_id = pending.saved_commit_id;
                    remove_tab_autosave_files(
                        &self.autosave_session_path,
                        &mut self.restored_recovery_path,
                    );
                }
                self.record_recent_artwork_with_preview(&pending.display_path, pending.captured);
                self.status_message = format!(
                    "{} {} (+{} {}, {} {}, {} {} B)",
                    loc.pick("已保存", "Saved"),
                    pending.display_path.display(),
                    pending.written_tiles,
                    loc.pick("瓦片", "tiles"),
                    loc.pick("延时", "timelapse"),
                    pending.tl_frames,
                    loc.pick("轨迹", "trajectory"),
                    pending.traj_bytes
                );
                self.last_save_succeeded = true;
                true
            }
            Err(StorageError::ExternalConflict { .. }) => {
                cleanup_reserved_empty_file(
                    &pending.io_path,
                    pending.owned_empty_reservation.as_ref(),
                );
                self.external_conflict_path = Some(pending.display_path);
                self.status_message = loc
                    .pick(
                        "磁盘上的工程已被外部修改，已阻止覆盖；请选择处理方式",
                        "Project changed on disk; save paused to prevent overwrite",
                    )
                    .to_owned();
                false
            }
            Err(e) => {
                cleanup_reserved_empty_file(
                    &pending.io_path,
                    pending.owned_empty_reservation.as_ref(),
                );
                self.status_message =
                    format!("{}: {e}", loc.pick("保存工程失败", "Save project failed"));
                false
            }
        }
    }

    fn save_project_to_path_with_policy(
        &mut self,
        path: &Path,
        owned_empty_reservation: Option<ProjectFileIdentity>,
        policy: SaveConflictPolicy,
    ) -> bool {
        self.last_save_succeeded = false;
        let pending =
            match self.prepare_staged_project_bundle(path, owned_empty_reservation, policy, 0) {
                Ok(p) => p,
                Err(msg) => {
                    self.status_message = msg;
                    return false;
                }
            };
        let publish_result = SaierProjectDb::replace_project_file_atomically_checked_with_identity(
            &pending.staging_path,
            &pending.io_path,
            pending.expected_fp,
            pending.owned_empty_reservation.as_ref(),
        );
        self.apply_save_publish_outcome(pending, publish_result)
    }

    /// Stages the active/specified tab's `.saier` bundle off-volume so an external coordinator
    /// (such as macOS `NSFileCoordinator`) can publish `staging_path` onto `dest_path` without
    /// blocking the UI thread or holding controller borrows across coordination callbacks.
    pub fn prepare_coordinated_save(
        &mut self,
        explicit_path: Option<&Path>,
        target_tab_id: Option<u64>,
        expected_generation: Option<u64>,
        policy: SaveConflictPolicy,
    ) -> CoordinatedSavePrep {
        let loc = self.locale;
        let target_idx = match target_tab_id {
            Some(id) => match self.tabs.iter().position(|t| t.id == id) {
                Some(idx) => idx,
                None => {
                    return CoordinatedSavePrep {
                        ok: false,
                        conflict: false,
                        error: Some(
                            loc.pick("保存目标标签页不存在", "Target tab no longer exists")
                                .to_owned(),
                        ),
                        save_id: 0,
                        staging_path: String::new(),
                        dest_path: String::new(),
                        expected_fp_mode: "none".to_owned(),
                        expected_fp_len: None,
                        expected_fp_hash: None,
                    };
                }
            },
            None => self.active_tab_index,
        };
        let tab_gen = if target_idx == self.active_tab_index {
            self.document_generation
        } else {
            self.tabs[target_idx].document_generation
        };
        if let Some(expected_gen) = expected_generation {
            if tab_gen != expected_gen {
                return CoordinatedSavePrep {
                    ok: false,
                    conflict: false,
                    error: Some(
                        loc.pick(
                            "标签页文档已更换，已取消过期的保存操作",
                            "Tab document changed; cancelled stale save operation",
                        )
                        .to_owned(),
                    ),
                    save_id: 0,
                    staging_path: String::new(),
                    dest_path: String::new(),
                    expected_fp_mode: "none".to_owned(),
                    expected_fp_len: None,
                    expected_fp_hash: None,
                };
            }
        }

        let orig_tab_id = self.tabs.get(self.active_tab_index).map(|t| t.id);
        let switched_tab_id = self.tabs.get(target_idx).map(|t| t.id);
        if target_idx != self.active_tab_index {
            self.switch_document_tab(target_idx);
        }

        let target_path = explicit_path
            .map(Path::to_path_buf)
            .or_else(|| self.current_project_path.clone());
        let prep_result = match target_path {
            Some(ref p) => {
                let save_id = self.next_coordinated_save_id;
                self.next_coordinated_save_id =
                    self.next_coordinated_save_id.wrapping_add(1).max(1);
                self.prepare_staged_project_bundle(p, None, policy, save_id)
            }
            None => Err(loc
                .pick("尚未指定保存路径", "No save destination specified")
                .to_owned()),
        };

        if let (Some(orig_id), Some(target_id)) = (orig_tab_id, switched_tab_id) {
            if orig_id != target_id {
                if let Some(orig_idx) = self.tabs.iter().position(|t| t.id == orig_id) {
                    if orig_idx != self.active_tab_index {
                        self.switch_document_tab(orig_idx);
                    }
                }
            }
        }

        match prep_result {
            Ok(pending) => {
                let save_id = pending.save_id;
                let staging_path = pending.staging_path.to_string_lossy().into_owned();
                let dest_path = pending.io_path.to_string_lossy().into_owned();
                let (expected_fp_mode, expected_fp_len, expected_fp_hash) =
                    match pending.expected_fp {
                        None => ("none".to_owned(), None, None),
                        Some(None) => ("absent".to_owned(), None, None),
                        Some(Some((len, hash))) => ("present".to_owned(), Some(len), Some(hash)),
                    };
                self.pending_coordinated_saves.insert(save_id, pending);
                CoordinatedSavePrep {
                    ok: true,
                    conflict: false,
                    error: None,
                    save_id,
                    staging_path,
                    dest_path,
                    expected_fp_mode,
                    expected_fp_len,
                    expected_fp_hash,
                }
            }
            Err(msg) => {
                self.status_message = msg.clone();
                CoordinatedSavePrep {
                    ok: false,
                    conflict: false,
                    error: Some(msg),
                    save_id: 0,
                    staging_path: String::new(),
                    dest_path: String::new(),
                    expected_fp_mode: "none".to_owned(),
                    expected_fp_len: None,
                    expected_fp_hash: None,
                }
            }
        }
    }

    /// Completes a previously staged coordinated save once the host's file coordinator finishes.
    pub fn finalize_coordinated_save(
        &mut self,
        save_id: u64,
        outcome: &str,
        new_fp: Option<(u64, u64)>,
        error_message: Option<&str>,
    ) -> bool {
        let Some(pending) = self.pending_coordinated_saves.remove(&save_id) else {
            return false;
        };
        let target_idx = self.tabs.iter().position(|t| t.id == pending.tab_id);
        let Some(target_idx) = target_idx else {
            return false;
        };
        let target_doc_gen = if target_idx == self.active_tab_index {
            self.document_generation
        } else {
            self.tabs[target_idx].document_generation
        };
        if target_doc_gen != pending.target_doc_gen {
            return false;
        }

        let orig_tab_id = self.tabs.get(self.active_tab_index).map(|t| t.id);
        let target_tab_id = pending.tab_id;
        if target_idx != self.active_tab_index {
            self.switch_document_tab(target_idx);
        }

        let publish_res = match outcome {
            "ok" => match new_fp {
                Some(fp) => Ok(fp),
                None => Err(StorageError::Io(std::io::Error::other(
                    error_message.unwrap_or("missing fingerprint from coordinated save"),
                ))),
            },
            "conflict" => Err(StorageError::ExternalConflict {
                path: pending.display_path.clone(),
            }),
            _ => Err(StorageError::Io(std::io::Error::other(
                error_message.unwrap_or("coordinated save failed"),
            ))),
        };
        let ok = self.apply_save_publish_outcome(pending, publish_res);

        if let Some(orig_id) = orig_tab_id.filter(|&id| id != target_tab_id) {
            if let Some(orig_idx) = self.tabs.iter().position(|t| t.id == orig_id) {
                if orig_idx != self.active_tab_index {
                    self.switch_document_tab(orig_idx);
                }
            }
        }
        self.last_save_succeeded = ok;
        ok
    }

    fn load_project_from_open_db(
        &mut self,
        display_path: &Path,
        io_path: PathBuf,
        db: SaierProjectDb,
    ) {
        let loc = self.locale;
        match db.load_store() {
            Ok(loaded) => {
                let Ok(snap) = loaded.snapshot("main") else {
                    self.status_message =
                        loc.pick("读取工程失败", "Load project failed").to_owned();
                    return;
                };
                if !self.validate_canvas_dimensions_for_gpu(snap.canvas_size.0, snap.canvas_size.1)
                {
                    return;
                }
                let loaded_fp = db.source_fingerprint();
                let loaded_meta = file_meta_tuple(&io_path);
                let top_id = snap
                    .node(snap.root_id)
                    .and_then(|r| r.children.last().copied())
                    .unwrap_or(NodeId(1));
                self.clear_fill_spread();
                *self.router.store_mut() = loaded;
                self.router.store_mut().add_observer(self.timelapse.clone());
                self.active_layer = top_id;
                self.selected_layers.clear();
                self.selected_layers.insert(top_id);
                self.restore_timelapse_and_trajectory(&db);
                drop(db);
                self.current_project_path = Some(display_path.to_path_buf());
                self.last_loaded_file_meta = loaded_meta;
                self.last_loaded_file_fingerprint = Some((io_path, loaded_fp));
                self.external_conflict_path = None;
                self.bump_document_generation();
                self.reset_document_bridge_state();
                if let Some(tab) = self.tabs.get_mut(self.active_tab_index) {
                    if let Some(stem) = display_path.file_stem().and_then(|s| s.to_str()) {
                        if !stem.is_empty() {
                            tab.title = stem.to_owned();
                        }
                    }
                }
                self.last_saved_commit_id = self.router.store().head_commit_id("main").ok();
                self.last_autosave_commit_id = self.last_saved_commit_id;
                self.last_sai2_import_report = None;
                self.sync_canvas_dimensions_from_store();
                self.committed_dirty = true;
                self.refresh_layer_thumbnails();
                self.refresh_navigator_thumbnail();
                let captured = self.capture_current_canvas_thumbnail();
                self.record_recent_artwork_with_preview(display_path, captured);
                self.status_message = format!(
                    "{} {}",
                    loc.pick("已载入", "Loaded"),
                    display_path.display()
                );
            }
            Err(e) => {
                self.status_message =
                    format!("{}: {e}", loc.pick("读取工程失败", "Load project failed"));
            }
        }
    }

    fn load_project_from_staged_path(&mut self, display_path: &Path, staged_path: &Path) {
        self.clear_filter_preview();
        let ext = display_path
            .extension()
            .and_then(|s| s.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        match ext.as_str() {
            "psd" => {
                self.import_psd_from_paths_action(display_path, staged_path, false, 1440.0, 900.0);
                return;
            }
            "sai2" => {
                self.import_sai2_from_paths_action(display_path, staged_path, false, 1440.0, 900.0);
                return;
            }
            _ => {}
        }
        self.last_sai2_import_report = None;
        let loc = self.locale;
        let io_path = resolve_canonical_project_path(display_path)
            .unwrap_or_else(|_| display_path.to_path_buf());
        let Ok(db) = SaierProjectDb::open_readonly(staged_path) else {
            self.status_message = format!(
                "{}: {}",
                loc.pick("无法打开工程", "Cannot open project"),
                display_path.display()
            );
            return;
        };
        self.load_project_from_open_db(display_path, io_path, db);
        // Clear disk metadata shortcut because `display_path` could have been replaced between
        // coordinator staging and load completion; next focus check verifies full fingerprint.
        self.last_loaded_file_meta = None;
    }

    fn load_project_from_path(&mut self, path: &Path) {
        self.clear_filter_preview();
        self.last_sai2_import_report = None;
        let loc = self.locale;
        let Ok(io_path) = resolve_canonical_project_path(path) else {
            self.status_message = format!(
                "{}: {}",
                loc.pick("无法打开工程", "Cannot open project"),
                path.display()
            );
            return;
        };
        let _read_lock = match ProjectWriteLock::try_acquire_lock_only(&io_path) {
            Ok(lock) => lock,
            Err(e) => {
                self.status_message = format_read_lock_error_message(loc, path, &e);
                return;
            }
        };
        let Ok(db) = SaierProjectDb::open_readonly(&io_path) else {
            self.status_message = format!(
                "{}: {}",
                loc.pick("无法打开工程", "Cannot open project"),
                path.display()
            );
            return;
        };
        self.load_project_from_open_db(path, io_path, db);
    }

    fn export_psd_to_path_action(&mut self, path: &Path) {
        let loc = self.locale;
        if let Ok(snap) = self.router.store().snapshot("main") {
            match export_psd_to_path(&snap, self.router.store().pool(), path) {
                Ok(st) => {
                    self.status_message = format!(
                        "{}: {} ({} {}, {:.1} KB)",
                        loc.pick("已导出 PSD", "Exported PSD"),
                        path.display(),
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

    fn install_imported_document(
        &mut self,
        loaded: DocumentStore,
        display_path: &Path,
        status: String,
        imported_selection: Option<SelectionMask>,
        preserve_unsaved_in_new_tab: bool,
        viewport: [f32; 2],
    ) -> bool {
        let Ok(snap) = loaded.snapshot("main") else {
            return false;
        };
        if !self.validate_canvas_dimensions_for_gpu(snap.canvas_size.0, snap.canvas_size.1) {
            return false;
        }
        if preserve_unsaved_in_new_tab
            && (self.has_unsaved_changes() || self.current_project_path.is_some())
        {
            self.new_document_tab(
                snap.canvas_size.0,
                snap.canvas_size.1,
                viewport[0],
                viewport[1],
            );
        }
        let top_id = snap
            .node(snap.root_id)
            .and_then(|r| r.children.last().copied())
            .unwrap_or(NodeId(1));
        self.clear_fill_spread();
        *self.router.store_mut() = loaded;
        self.timelapse.clear();
        self.trajectory = TrajectoryRecorder::new();
        self.router.store_mut().add_observer(self.timelapse.clone());
        self.active_layer = top_id;
        self.selected_layers.clear();
        self.selected_layers.insert(top_id);
        self.current_project_path = None;
        self.last_loaded_file_fingerprint = None;
        self.last_loaded_file_meta = None;
        self.external_conflict_path = None;
        self.last_saved_commit_id = None;
        self.last_autosave_commit_id = None;
        self.bump_document_generation();
        self.reset_document_bridge_state();
        if let Some(tab) = self.tabs.get_mut(self.active_tab_index) {
            if let Some(stem) = display_path.file_stem().and_then(|s| s.to_str()) {
                if !stem.is_empty() {
                    tab.title = stem.to_owned();
                }
            }
        }
        self.sync_canvas_dimensions_from_store();
        if let Some(sel) = imported_selection.filter(|s| !s.is_empty()) {
            self.selection = sel;
        } else {
            self.selection.clear();
        }
        self.rebuild_selection_contours();
        self.free_transform = None;
        self.committed_dirty = true;
        self.layer_thumbnails.clear();
        self.layer_thumb_keys.clear();
        self.tile_thumb_contrib_cache.clear();
        self.refresh_layer_thumbnails();
        self.refresh_navigator_thumbnail();
        let captured = self.capture_current_canvas_thumbnail();
        self.record_recent_artwork_with_preview(display_path, captured);
        self.status_message = status;
        true
    }

    fn import_psd_from_paths_action(
        &mut self,
        display_path: &Path,
        read_path: &Path,
        preserve_unsaved_in_new_tab: bool,
        viewport_w: f32,
        viewport_h: f32,
    ) {
        self.clear_filter_preview();
        let loc = self.locale;
        match import_psd_from_path(read_path) {
            Ok(loaded) => {
                if loaded.snapshot("main").is_err() {
                    self.status_message = loc.pick("读取 PSD 失败", "Load PSD failed").to_owned();
                    return;
                }
                let status = format!(
                    "{}: {}",
                    loc.pick("已导入 PSD", "Imported PSD"),
                    display_path.display()
                );
                if self.install_imported_document(
                    loaded,
                    display_path,
                    status,
                    None,
                    preserve_unsaved_in_new_tab,
                    [viewport_w, viewport_h],
                ) {
                    self.last_sai2_import_report = None;
                }
            }
            Err(e) => {
                self.status_message =
                    format!("{}: {e}", loc.pick("导入 PSD 失败", "PSD import failed"));
            }
        }
    }

    fn import_sai2_from_paths_action(
        &mut self,
        display_path: &Path,
        read_path: &Path,
        preserve_unsaved_in_new_tab: bool,
        viewport_w: f32,
        viewport_h: f32,
    ) {
        self.clear_filter_preview();
        let loc = self.locale;
        let limits = Sai2DecodeLimits {
            max_canvas_dim: self.max_gpu_canvas_dim.max(1024),
            ..Sai2DecodeLimits::default()
        };
        match import_sai2_from_path_with_limits(read_path, limits) {
            Ok(outcome) => {
                if outcome.store.snapshot("main").is_err() {
                    self.status_message = loc.pick("读取 SAI2 失败", "Load SAI2 failed").to_owned();
                    return;
                }
                let is_zh = matches!(loc, Locale::ZhCn);
                let summary = outcome.report.summary_text(is_zh);
                let status = format!(
                    "{}: {} ({summary})",
                    loc.pick("已导入 SAI2", "Imported SAI2"),
                    display_path.display()
                );
                if self.install_imported_document(
                    outcome.store,
                    display_path,
                    status,
                    outcome.selection_mask,
                    preserve_unsaved_in_new_tab,
                    [viewport_w, viewport_h],
                ) {
                    self.last_sai2_import_report = Some(outcome.report);
                }
            }
            Err(e) => {
                self.status_message =
                    format!("{}: {e}", loc.pick("导入 SAI2 失败", "SAI2 import failed"));
            }
        }
    }

    fn export_png_to_path(&mut self, path: &Path) {
        let loc = self.locale;
        let Some(rgba) = self.composite_committed_rgba() else {
            return;
        };
        let dpi = self
            .router
            .store()
            .snapshot("main")
            .ok()
            .map_or(300.0, |s| s.dpi);
        let ppm = (dpi.clamp(1.0, 2400.0) / 0.0254).round() as u32;
        let write_res = (|| -> Result<(), String> {
            let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
            let w = std::io::BufWriter::new(file);
            let mut encoder = png::Encoder::new(w, self.canvas_w, self.canvas_h);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_pixel_dims(Some(png::PixelDimensions {
                xppu: ppm,
                yppu: ppm,
                unit: png::Unit::Meter,
            }));
            let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
            writer.write_image_data(&rgba).map_err(|e| e.to_string())?;
            Ok(())
        })();
        match write_res {
            Ok(()) => {
                self.status_message = format!(
                    "{}: {} ({}×{})",
                    loc.pick("已导出 PNG", "Exported PNG"),
                    path.display(),
                    self.canvas_w,
                    self.canvas_h
                );
            }
            Err(e) => {
                self.status_message =
                    format!("{}: {e}", loc.pick("导出 PNG 失败", "PNG export failed"));
            }
        }
    }

    fn export_jpeg_to_path(&mut self, path: &Path) {
        let loc = self.locale;
        let Some(rgba) = self.composite_committed_rgba() else {
            return;
        };
        let dpi = self
            .router
            .store()
            .snapshot("main")
            .ok()
            .map_or(300.0, |s| s.dpi);
        match export_rgba8_to_jpeg_path_with_dpi(&rgba, self.canvas_w, self.canvas_h, 92, dpi, path)
        {
            Ok(()) => {
                self.status_message = format!(
                    "{}: {} ({}×{})",
                    loc.pick("已导出 JPEG", "Exported JPEG"),
                    path.display(),
                    self.canvas_w,
                    self.canvas_h
                );
            }
            Err(e) => {
                self.status_message =
                    format!("{}: {e}", loc.pick("导出 JPEG 失败", "JPEG export failed"));
            }
        }
    }

    fn rgba8_to_tile_deltas(
        store: &mut DocumentStore,
        copy_w: u32,
        copy_h: u32,
        src_w: u32,
        rgba: &[u8],
    ) -> Vec<TileDelta> {
        let mut tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
        for py in 0..copy_h {
            for px in 0..copy_w {
                let i = ((py * src_w + px) as usize) * 4;
                let a = f32::from(rgba[i + 3]) / 255.0;
                if a <= 1e-4 {
                    continue;
                }
                let lr = srgb_u8_to_linear(rgba[i]) * a;
                let lg = srgb_u8_to_linear(rgba[i + 1]) * a;
                let lb = srgb_u8_to_linear(rgba[i + 2]) * a;
                let coord = TileCoord::from_pixel(px as i32, py as i32);
                let (ox, oy) = coord.pixel_origin();
                let buf = tiles.entry(coord).or_default();
                buf.set_pixel(
                    (px as i32 - ox) as u32,
                    (py as i32 - oy) as u32,
                    [
                        f32_to_u16(lr),
                        f32_to_u16(lg),
                        f32_to_u16(lb),
                        f32_to_u16(a),
                    ],
                );
            }
        }
        let mut deltas = Vec::new();
        for (coord, buf) in tiles {
            if let Some(after) = store.pool_mut().insert(buf) {
                deltas.push(TileDelta {
                    coord,
                    before: None,
                    after: Some(after),
                });
            }
        }
        deltas
    }

    fn import_image_as_layer(&mut self, path: &Path) {
        let loc = self.locale;
        let (src_w, src_h, rgba) = match decode_image_file_to_rgba8(path) {
            Ok(decoded) => decoded,
            Err(e) => {
                self.status_message = format!(
                    "{}: {e}",
                    loc.pick("读取或解码图片失败", "Failed to decode image")
                );
                return;
            }
        };
        if src_w == 0 || src_h == 0 {
            return;
        }
        let layer_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Image")
            .to_owned();
        let lid = self.router.store_mut().alloc_node_id();
        let copy_w = src_w.min(self.canvas_w);
        let copy_h = src_h.min(self.canvas_h);
        let deltas =
            Self::rgba8_to_tile_deltas(self.router.store_mut(), copy_w, copy_h, src_w, &rgba);
        let mut cmds = vec![KernelCommand::MutateSceneTree(TreeOp::CreateNode {
            id: lid,
            parent: NodeId(0),
            index: None,
            name: layer_name.clone(),
            kind: NodeKind::Raster,
            semantic: SemanticMeta::default(),
        })];
        if !deltas.is_empty() {
            cmds.push(KernelCommand::PatchRasterTiles {
                layer_id: lid,
                deltas,
                source_meta: None,
            });
        }
        let _ = self.router.store_mut().commit(
            "main",
            loc.pick("导入图片图层", "Import Image Layer"),
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: loc.pick("导入图片图层", "Import Image Layer").to_owned(),
                author: AuthorKind::Human,
                commands: cmds,
            },
        );
        self.active_layer = lid;
        self.committed_dirty = true;
        self.refresh_layer_thumbnails();
        self.refresh_navigator_thumbnail();
        self.status_message = format!(
            "{} 「{}」({src_w}×{src_h})",
            loc.pick("已导入图层", "Imported layer"),
            layer_name
        );
    }

    fn open_image_as_new_tab(&mut self, path: &Path, viewport_w: f32, viewport_h: f32) {
        let loc = self.locale;
        let (src_w, src_h, rgba) = match decode_image_file_to_rgba8(path) {
            Ok(decoded) => decoded,
            Err(e) => {
                self.status_message = format!(
                    "{}: {e}",
                    loc.pick("读取或解码图片失败", "Failed to decode image")
                );
                return;
            }
        };
        if !self.validate_canvas_dimensions_for_gpu(src_w, src_h) {
            return;
        }
        let layer_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Image")
            .to_owned();
        let mut store = DocumentStore::new(
            src_w,
            src_h,
            ColorProfile::LinearRgba16 {
                gamut: ColorGamut::DisplayP3,
            },
        );
        let lid = store.alloc_node_id();
        let deltas = Self::rgba8_to_tile_deltas(&mut store, src_w, src_h, src_w, &rgba);
        let mut cmds = vec![KernelCommand::MutateSceneTree(TreeOp::CreateNode {
            id: lid,
            parent: NodeId(0),
            index: None,
            name: layer_name,
            kind: NodeKind::Raster,
            semantic: SemanticMeta::default(),
        })];
        if !deltas.is_empty() {
            cmds.push(KernelCommand::PatchRasterTiles {
                layer_id: lid,
                deltas,
                source_meta: None,
            });
        }
        let _ = store.commit(
            "main",
            loc.pick("打开图片", "Open Image"),
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: loc.pick("打开图片", "Open Image").to_owned(),
                author: AuthorKind::Human,
                commands: cmds,
            },
        );
        let status = format!(
            "{}: {} ({src_w}×{src_h})",
            loc.pick("已打开图片", "Opened image"),
            path.display()
        );
        if self.install_imported_document(store, path, status, None, true, [viewport_w, viewport_h])
        {
            self.last_sai2_import_report = None;
        }
    }

    fn reset_to_new_canvas(&mut self, width: u32, height: u32, viewport_w: f32, viewport_h: f32) {
        self.clear_filter_preview();
        self.clear_fill_spread();
        remove_tab_autosave_files(
            &self.autosave_session_path,
            &mut self.restored_recovery_path,
        );
        let max_dim = self.max_gpu_canvas_dim.clamp(16, MAX_TILED_CANVAS_DIM);
        let w = width.clamp(16, max_dim);
        let h = height.clamp(16, max_dim);
        let loc = self.locale;
        let mut store = DocumentStore::new(
            w,
            h,
            ColorProfile::LinearRgba16 {
                gamut: ColorGamut::DisplayP3,
            },
        );
        self.timelapse = make_fresh_timelapse(self.timelapse_enabled);
        store.add_observer(self.timelapse.clone());

        let paper_layer = store.alloc_node_id();
        let base_layer = store.alloc_node_id();
        let line_layer = store.alloc_node_id();

        let mut paper_buf = TileBuffer::new_empty();
        for y in 0..TILE_SIZE {
            for x in 0..TILE_SIZE {
                paper_buf.blend_pixel_over(x, y, [0.985, 0.98, 0.968, 1.0], false);
            }
        }
        let paper_tid = store.pool_mut().insert(paper_buf);
        let mut paper_deltas = Vec::new();
        if let Some(tid) = paper_tid {
            let tiles_x = w.div_ceil(TILE_SIZE) as i32;
            let tiles_y = h.div_ceil(TILE_SIZE) as i32;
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
            "Initialize new canvas",
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: "Initialize new canvas".to_owned(),
                author: AuthorKind::Human,
                commands: vec![
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: paper_layer,
                        parent: NodeId(0),
                        index: None,
                        name: loc.pick("纸张底色", "Paper").to_owned(),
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
                        name: loc.pick("底色", "Base Color").to_owned(),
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
                        name: loc.pick("线稿", "Line Art").to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta {
                            role: SemanticRole::LineArt,
                            ..Default::default()
                        },
                    }),
                ],
            },
        );

        *self.router.store_mut() = store;
        self.active_layer = line_layer;
        self.selected_layers.clear();
        self.selected_layers.insert(line_layer);
        self.current_project_path = None;
        self.last_loaded_file_fingerprint = None;
        self.last_loaded_file_meta = None;
        self.external_conflict_path = None;
        self.bump_document_generation();
        self.last_saved_commit_id = self.router.store().head_commit_id("main").ok();
        self.last_autosave_commit_id = self.last_saved_commit_id;
        self.last_sai2_import_report = None;
        self.trajectory = TrajectoryRecorder::new();
        self.active_proposal_id = None;
        self.reset_document_bridge_state();
        self.sync_canvas_dimensions_from_store();
        self.reset_gpu_live_stroke();
        self.rotation_rad = 0.0;
        self.flip_h = false;
        self.center_canvas(viewport_w, viewport_h);
        self.committed_dirty = true;
        self.refresh_layer_thumbnails();
        self.refresh_navigator_thumbnail();
        self.status_message = format!("{} {w}×{h}", loc.pick("新建画布", "New canvas"));
    }

    #[allow(clippy::too_many_arguments)]
    fn transform_document_geometry(
        &mut self,
        new_w: u32,
        new_h: u32,
        label: &str,
        geo_xform: DocGeometryTransform,
        map_raster: impl Fn(
            &BTreeMap<TileCoord, TileId>,
            &saier_scene::TilePool,
            u32,
            u32,
        ) -> HashMap<TileCoord, TileBuffer>,
        map_vector_pt: impl Fn(VectorPoint) -> VectorPoint,
        scale_width: f32,
    ) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let old_w = self.canvas_w;
        let old_h = self.canvas_h;
        let max_dim = self.max_gpu_canvas_dim.clamp(16, MAX_TILED_CANVAS_DIM);
        let nw = new_w.clamp(16, max_dim);
        let nh = new_h.clamp(16, max_dim);

        let mut layer_raster_updates = Vec::new();
        let mut layer_vector_updates = Vec::new();
        let mut layer_text_updates = Vec::new();
        let mut layer_ruler_updates = Vec::new();

        {
            let pool = self.router.store().pool();
            let map_xy = |x: f32, y: f32| -> [f32; 2] {
                let mp = map_vector_pt(VectorPoint {
                    x,
                    y,
                    pressure: 1.0,
                    tilt_x: 0.0,
                    tilt_y: 0.0,
                    corner: false,
                });
                [mp.x, mp.y]
            };
            for (&nid, node) in snap.nodes.iter() {
                if nid == snap.root_id {
                    continue;
                }
                match &node.content {
                    NodeContent::Raster { tiles } => {
                        let next = map_raster(tiles, pool, old_w, old_h);
                        layer_raster_updates.push((nid, (**tiles).clone(), next));
                    }
                    NodeContent::Vector {
                        strokes,
                        cached_tiles,
                    } => {
                        let old_s = (**strokes).clone();
                        let new_s: Vec<VectorStroke> = old_s
                            .iter()
                            .map(|st| {
                                let pts: Vec<VectorPoint> =
                                    st.points.iter().copied().map(&map_vector_pt).collect();
                                VectorStroke {
                                    id: st.id,
                                    brush_preset_id: st.brush_preset_id.clone(),
                                    color: st.color,
                                    width: (st.width * scale_width).max(0.5),
                                    opacity: st.opacity,
                                    style: st.style.clone(),
                                    points: Arc::new(pts),
                                }
                            })
                            .collect();
                        layer_vector_updates.push((nid, old_s, new_s, (**cached_tiles).clone()));
                    }
                    NodeContent::Text { spec, cached_tiles } => {
                        let mut next_spec = spec.clone();
                        let [nx, ny] = map_xy(spec.x, spec.y);
                        next_spec.x = nx;
                        next_spec.y = ny;
                        next_spec.font_size = (spec.font_size * scale_width).clamp(8.0, 240.0);
                        next_spec.outline_width =
                            (spec.outline_width * scale_width).clamp(0.0, 24.0);
                        match geo_xform {
                            DocGeometryTransform::Identity => {}
                            DocGeometryTransform::FlipH => {
                                next_spec.flip_x = !next_spec.flip_x;
                                next_spec.rotation_deg =
                                    (-next_spec.rotation_deg).rem_euclid(360.0);
                            }
                            DocGeometryTransform::FlipV => {
                                next_spec.flip_y = !next_spec.flip_y;
                                next_spec.rotation_deg =
                                    (-next_spec.rotation_deg).rem_euclid(360.0);
                            }
                            DocGeometryTransform::Rotate90Cw => {
                                next_spec.rotation_deg =
                                    (next_spec.rotation_deg + 90.0).rem_euclid(360.0);
                            }
                        }
                        layer_text_updates.push((nid, next_spec, (**cached_tiles).clone()));
                    }
                    NodeContent::Ruler(spec) => {
                        let mut next_spec = spec.clone();
                        next_spec.origin = map_xy(spec.origin[0], spec.origin[1]);
                        next_spec.vp_a = map_xy(spec.vp_a[0], spec.vp_a[1]);
                        next_spec.vp_b = map_xy(spec.vp_b[0], spec.vp_b[1]);
                        next_spec.vp_c = map_xy(spec.vp_c[0], spec.vp_c[1]);
                        next_spec.radii = [
                            (spec.radii[0] * scale_width).max(8.0),
                            (spec.radii[1] * scale_width).max(8.0),
                        ];
                        match geo_xform {
                            DocGeometryTransform::Identity => {}
                            DocGeometryTransform::FlipH => {
                                next_spec.angle_rad = std::f32::consts::PI - spec.angle_rad;
                            }
                            DocGeometryTransform::FlipV => {
                                next_spec.angle_rad = -spec.angle_rad;
                            }
                            DocGeometryTransform::Rotate90Cw => {
                                next_spec.angle_rad = spec.angle_rad + std::f32::consts::FRAC_PI_2;
                            }
                        }
                        layer_ruler_updates.push((nid, next_spec));
                    }
                    _ => {}
                }
            }
        }

        let mut cmds = vec![KernelCommand::SetCanvasSize {
            width: nw,
            height: nh,
        }];

        for (nid, old_tiles, mut next_tiles) in layer_raster_updates {
            let mut coords: Vec<TileCoord> = next_tiles.keys().copied().collect();
            for &c in old_tiles.keys() {
                if !coords.contains(&c) {
                    coords.push(c);
                }
            }
            coords.sort();
            let mut deltas = Vec::new();
            for coord in coords {
                let before = old_tiles.get(&coord).copied();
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
                cmds.push(KernelCommand::PatchRasterTiles {
                    layer_id: nid,
                    deltas,
                    source_meta: None,
                });
            }
        }

        for (nid, old_strokes, new_strokes, old_cached) in layer_vector_updates {
            let Ok(mut scratch) = Self::rasterize_vector_strokes_bounded_dims(&new_strokes, nw, nh)
            else {
                self.status_message = self
                    .locale
                    .pick(
                        "矢量光栅化超出预算，已取消画布尺寸修改",
                        "Vector rasterization exceeded budget; canvas resize canceled",
                    )
                    .to_owned();
                return;
            };
            scratch.retain(|coord, _| {
                let (ox, oy) = coord.pixel_origin();
                ox < nw as i32
                    && oy < nh as i32
                    && ox + TILE_SIZE as i32 > 0
                    && oy + TILE_SIZE as i32 > 0
            });
            let mut ops: Vec<VectorOp> = old_strokes
                .iter()
                .map(|s| VectorOp::RemoveStroke { stroke_id: s.id })
                .collect();
            for s in new_strokes {
                ops.push(VectorOp::AddStroke(s));
            }
            let mut coords: Vec<TileCoord> = scratch.keys().copied().collect();
            for &c in old_cached.keys() {
                if !coords.contains(&c) {
                    coords.push(c);
                }
            }
            coords.sort();
            let mut deltas = Vec::new();
            for coord in coords {
                let before = old_cached.get(&coord).copied();
                let after = scratch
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
            cmds.push(KernelCommand::MutateVectorStrokes {
                layer_id: nid,
                ops,
                tile_deltas: deltas,
            });
        }

        for (nid, next_spec, old_cached) in layer_text_updates {
            let mut scratch = crate::text_render::rasterize_text_layer_to_tiles(&next_spec, nw, nh);
            let mut coords: Vec<TileCoord> = scratch.keys().copied().collect();
            for &c in old_cached.keys() {
                if !coords.contains(&c) {
                    coords.push(c);
                }
            }
            coords.sort();
            let mut deltas = Vec::new();
            for coord in coords {
                let before = old_cached.get(&coord).copied();
                let after = scratch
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
            cmds.push(KernelCommand::MutateSceneTree(TreeOp::SetTextSpec {
                node_id: nid,
                spec: next_spec,
                tile_deltas: deltas,
            }));
        }

        for (nid, next_spec) in layer_ruler_updates {
            cmds.push(KernelCommand::MutateSceneTree(TreeOp::SetRulerSpec {
                node_id: nid,
                spec: next_spec,
            }));
        }

        if self
            .router
            .store_mut()
            .commit(
                "main",
                label,
                AuthorKind::Human,
                KernelCommand::Transaction {
                    label: label.to_owned(),
                    author: AuthorKind::Human,
                    commands: cmds,
                },
            )
            .is_ok()
        {
            self.sync_canvas_dimensions_from_store();
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
            self.refresh_navigator_thumbnail();
        }
    }

    fn shift_and_clip_tiles(
        tiles: &BTreeMap<TileCoord, TileId>,
        pool: &saier_scene::TilePool,
        old_size: (u32, u32),
        new_size: (u32, u32),
        offset: (i32, i32),
    ) -> HashMap<TileCoord, TileBuffer> {
        let (old_w, old_h) = old_size;
        let (new_w, new_h) = new_size;
        let (dx, dy) = offset;
        let mut out: HashMap<TileCoord, TileBuffer> = HashMap::new();
        for (&coord, &tid) in tiles {
            let Some(src) = pool.get(tid) else {
                continue;
            };
            let (ox, oy) = coord.pixel_origin();
            for ly in 0..TILE_SIZE {
                let sy = oy + ly as i32;
                if sy < 0 || sy >= old_h as i32 {
                    continue;
                }
                let ny = sy + dy;
                if ny < 0 || ny >= new_h as i32 {
                    continue;
                }
                for lx in 0..TILE_SIZE {
                    let sx = ox + lx as i32;
                    if sx < 0 || sx >= old_w as i32 {
                        continue;
                    }
                    let nx = sx + dx;
                    if nx < 0 || nx >= new_w as i32 {
                        continue;
                    }
                    let px = src.get_pixel(lx, ly);
                    if px[3] == 0 {
                        continue;
                    }
                    let dcoord = TileCoord::from_pixel(nx, ny);
                    let (dox, doy) = dcoord.pixel_origin();
                    let dst = out.entry(dcoord).or_default();
                    dst.set_pixel((nx - dox) as u32, (ny - doy) as u32, px);
                }
            }
        }
        out
    }

    fn resize_canvas_document(&mut self, width: u32, height: u32, anchor_center: bool) {
        let max_dim = self.max_gpu_canvas_dim.clamp(16, MAX_TILED_CANVAS_DIM);
        let nw = width.clamp(16, max_dim);
        let nh = height.clamp(16, max_dim);
        let dx = if anchor_center {
            (nw as i32 - self.canvas_w as i32) / 2
        } else {
            0
        };
        let dy = if anchor_center {
            (nh as i32 - self.canvas_h as i32) / 2
        } else {
            0
        };
        let label = self.locale.pick("调整画布大小", "Resize Canvas").to_owned();
        self.transform_document_geometry(
            nw,
            nh,
            &label,
            DocGeometryTransform::Identity,
            |tiles, pool, ow, oh| {
                Self::shift_and_clip_tiles(tiles, pool, (ow, oh), (nw, nh), (dx, dy))
            },
            |mut pt| {
                pt.x += dx as f32;
                pt.y += dy as f32;
                pt
            },
            1.0,
        );
        self.status_message = format!("{label}: {nw}×{nh}");
    }

    fn crop_canvas_to_selection(&mut self) {
        let Some(bounds) = self.selection.bounds() else {
            self.status_message = self
                .locale
                .pick(
                    "请先创建选区再裁剪画布",
                    "Create a selection before cropping",
                )
                .to_owned();
            return;
        };
        let max_dim = self.max_gpu_canvas_dim.clamp(16, MAX_TILED_CANVAS_DIM);
        let nw = bounds.width.clamp(16, max_dim);
        let nh = bounds.height.clamp(16, max_dim);
        let dx = -(bounds.x as i32);
        let dy = -(bounds.y as i32);
        let label = self.locale.pick("裁剪画布", "Crop Canvas").to_owned();
        self.transform_document_geometry(
            nw,
            nh,
            &label,
            DocGeometryTransform::Identity,
            |tiles, pool, ow, oh| {
                Self::shift_and_clip_tiles(tiles, pool, (ow, oh), (nw, nh), (dx, dy))
            },
            |mut pt| {
                pt.x += dx as f32;
                pt.y += dy as f32;
                pt
            },
            1.0,
        );
        self.selection.clear();
        self.rebuild_selection_contours();
        self.status_message = format!("{label}: {nw}×{nh}");
    }

    fn rescale_image_document(&mut self, width: u32, height: u32) {
        let max_dim = self.max_gpu_canvas_dim.clamp(16, MAX_TILED_CANVAS_DIM);
        let nw = width.clamp(16, max_dim);
        let nh = height.clamp(16, max_dim);
        let sx = (nw as f32) / (self.canvas_w.max(1) as f32);
        let sy = (nh as f32) / (self.canvas_h.max(1) as f32);
        let label = self
            .locale
            .pick("缩放图像分辨率", "Rescale Image")
            .to_owned();
        self.transform_document_geometry(
            nw,
            nh,
            &label,
            DocGeometryTransform::Identity,
            |tiles, pool, ow, oh| {
                let mut out: HashMap<TileCoord, TileBuffer> = HashMap::new();
                if tiles.is_empty() || ow == 0 || oh == 0 {
                    return out;
                }
                let sample_src = |px: i32, py: i32| -> [f32; 4] {
                    if px < 0 || py < 0 || px >= ow as i32 || py >= oh as i32 {
                        return [0.0; 4];
                    }
                    let c = TileCoord::from_pixel(px, py);
                    let Some(tid) = tiles.get(&c) else {
                        return [0.0; 4];
                    };
                    let Some(buf) = pool.get(*tid) else {
                        return [0.0; 4];
                    };
                    let (ox, oy) = c.pixel_origin();
                    let raw = buf.get_pixel((px - ox) as u32, (py - oy) as u32);
                    [
                        u16_to_f32(raw[0]),
                        u16_to_f32(raw[1]),
                        u16_to_f32(raw[2]),
                        u16_to_f32(raw[3]),
                    ]
                };
                for ny in 0..nh {
                    let src_y = ((ny as f32 + 0.5) / (nh as f32) * (oh as f32) - 0.5)
                        .clamp(0.0, (oh - 1) as f32);
                    let y0 = src_y.floor() as i32;
                    let y1 = (y0 + 1).min(oh as i32 - 1);
                    let ty = src_y - y0 as f32;
                    for nx in 0..nw {
                        let src_x = ((nx as f32 + 0.5) / (nw as f32) * (ow as f32) - 0.5)
                            .clamp(0.0, (ow - 1) as f32);
                        let x0 = src_x.floor() as i32;
                        let x1 = (x0 + 1).min(ow as i32 - 1);
                        let tx = src_x - x0 as f32;
                        let p00 = sample_src(x0, y0);
                        let p10 = sample_src(x1, y0);
                        let p01 = sample_src(x0, y1);
                        let p11 = sample_src(x1, y1);
                        let a_top = p00[3] + (p10[3] - p00[3]) * tx;
                        let a_bot = p01[3] + (p11[3] - p01[3]) * tx;
                        let a = (a_top + (a_bot - a_top) * ty).clamp(0.0, 1.0);
                        if a <= 1e-5 {
                            continue;
                        }
                        let mut px = [0u16; 4];
                        for ch in 0..4 {
                            let top = p00[ch] + (p10[ch] - p00[ch]) * tx;
                            let bot = p01[ch] + (p11[ch] - p01[ch]) * tx;
                            px[ch] = f32_to_u16((top + (bot - top) * ty).clamp(0.0, 1.0));
                        }
                        let coord = TileCoord::from_pixel(nx as i32, ny as i32);
                        let (ox, oy) = coord.pixel_origin();
                        let buf = out.entry(coord).or_default();
                        buf.set_pixel((nx as i32 - ox) as u32, (ny as i32 - oy) as u32, px);
                    }
                }
                out
            },
            |mut pt| {
                pt.x *= sx;
                pt.y *= sy;
                pt
            },
            (sx + sy) * 0.5,
        );
        self.status_message = format!("{label}: {nw}×{nh}");
    }

    fn flip_canvas_document(&mut self, horizontal: bool) {
        let w = self.canvas_w;
        let h = self.canvas_h;
        let label = if horizontal {
            self.locale
                .pick("水平翻转画布图像", "Flip Document Horizontally")
        } else {
            self.locale
                .pick("垂直翻转画布图像", "Flip Document Vertically")
        }
        .to_owned();
        self.transform_document_geometry(
            w,
            h,
            &label,
            if horizontal {
                DocGeometryTransform::FlipH
            } else {
                DocGeometryTransform::FlipV
            },
            |tiles, pool, ow, oh| {
                let mut out: HashMap<TileCoord, TileBuffer> = HashMap::new();
                for (&coord, &tid) in tiles {
                    let Some(src) = pool.get(tid) else {
                        continue;
                    };
                    let (ox, oy) = coord.pixel_origin();
                    for ly in 0..TILE_SIZE {
                        let sy = oy + ly as i32;
                        if sy < 0 || sy >= oh as i32 {
                            continue;
                        }
                        let ny = if horizontal { sy } else { (oh as i32 - 1) - sy };
                        for lx in 0..TILE_SIZE {
                            let sx = ox + lx as i32;
                            if sx < 0 || sx >= ow as i32 {
                                continue;
                            }
                            let px = src.get_pixel(lx, ly);
                            if px[3] == 0 {
                                continue;
                            }
                            let nx = if horizontal { (ow as i32 - 1) - sx } else { sx };
                            let dcoord = TileCoord::from_pixel(nx, ny);
                            let (dox, doy) = dcoord.pixel_origin();
                            out.entry(dcoord).or_default().set_pixel(
                                (nx - dox) as u32,
                                (ny - doy) as u32,
                                px,
                            );
                        }
                    }
                }
                out
            },
            |mut pt| {
                if horizontal {
                    pt.x = (w as f32) - pt.x;
                } else {
                    pt.y = (h as f32) - pt.y;
                }
                pt
            },
            1.0,
        );
        self.status_message = label;
    }

    fn rotate_canvas_document_90_cw(&mut self) {
        let ow = self.canvas_w;
        let oh = self.canvas_h;
        let nw = oh;
        let nh = ow;
        let label = self
            .locale
            .pick("顺时针旋转画布 90°", "Rotate Document 90° CW")
            .to_owned();
        self.transform_document_geometry(
            nw,
            nh,
            &label,
            DocGeometryTransform::Rotate90Cw,
            |tiles, pool, old_w, old_h| {
                let mut out: HashMap<TileCoord, TileBuffer> = HashMap::new();
                for (&coord, &tid) in tiles {
                    let Some(src) = pool.get(tid) else {
                        continue;
                    };
                    let (ox, oy) = coord.pixel_origin();
                    for ly in 0..TILE_SIZE {
                        let sy = oy + ly as i32;
                        if sy < 0 || sy >= old_h as i32 {
                            continue;
                        }
                        let nx = (old_h as i32 - 1) - sy;
                        for lx in 0..TILE_SIZE {
                            let sx = ox + lx as i32;
                            if sx < 0 || sx >= old_w as i32 {
                                continue;
                            }
                            let px = src.get_pixel(lx, ly);
                            if px[3] == 0 {
                                continue;
                            }
                            let ny = sx;
                            let dcoord = TileCoord::from_pixel(nx, ny);
                            let (dox, doy) = dcoord.pixel_origin();
                            out.entry(dcoord).or_default().set_pixel(
                                (nx - dox) as u32,
                                (ny - doy) as u32,
                                px,
                            );
                        }
                    }
                }
                out
            },
            |mut pt| {
                let old_x = pt.x;
                pt.x = (oh as f32) - pt.y;
                pt.y = old_x;
                pt
            },
            1.0,
        );
        self.status_message = format!("{label} ({nw}×{nh})");
    }

    fn commit_active_vector_curve(&mut self) {
        if self.active_vector_curve.len() < 2 {
            self.active_vector_curve.clear();
            return;
        }
        let pts = std::mem::take(&mut self.active_vector_curve);
        let sid = self.router.store_mut().alloc_stroke_id();
        let is_line = self.tool == ActiveTool::VectorLine || pts.iter().all(|p| p.corner);
        let preset_id = self.current_preset().id;
        let style = self.active_vector_stroke_style(&preset_id);
        let stroke = VectorStroke {
            id: sid,
            brush_preset_id: preset_id,
            color: self.color,
            width: self.brush_radius * 2.0,
            opacity: None,
            style,
            points: Arc::new(pts),
        };
        let label = if is_line {
            "绘制矢量折线"
        } else {
            "绘制矢量曲线"
        };
        self.selected_vector_strokes.clear();
        self.selected_vector_strokes.insert(sid);
        self.commit_vector_stroke_add(stroke, label);
    }

    fn commit_vector_layer_mutation(
        &mut self,
        ops: Vec<VectorOp>,
        updated_strokes: Vec<VectorStroke>,
        label: &str,
    ) -> bool {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return false;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return false;
        };
        if node.locked {
            self.status_message = self.locale.pick("图层已锁定", "Layer is locked").to_owned();
            return false;
        }
        let NodeContent::Vector { cached_tiles, .. } = &node.content else {
            return false;
        };
        let Ok(mut scratch) = Self::rasterize_vector_strokes_bounded_dims(
            &updated_strokes,
            self.canvas_w,
            self.canvas_h,
        ) else {
            self.status_message = self
                .locale
                .pick(
                    "矢量光栅化超出预算，已取消本次编辑",
                    "Vector rasterization exceeded budget; edit canceled",
                )
                .to_owned();
            return false;
        };
        let mut deltas = Vec::new();
        for (coord, buf) in scratch.drain() {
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
        for &coord in cached_tiles.keys() {
            if !deltas.iter().any(|d| d.coord == coord) {
                deltas.push(TileDelta {
                    coord,
                    before: cached_tiles.get(&coord).copied(),
                    after: None,
                });
            }
        }
        if self
            .router
            .store_mut()
            .commit(
                "main",
                label,
                AuthorKind::Human,
                KernelCommand::MutateVectorStrokes {
                    layer_id: self.active_layer,
                    ops,
                    tile_deltas: deltas,
                },
            )
            .is_ok()
        {
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
            true
        } else {
            false
        }
    }

    fn select_vector_stroke(&mut self, stroke_id: u64, additive: bool) {
        if !additive {
            self.selected_vector_strokes.clear();
            self.selected_vector_strokes.insert(stroke_id);
        } else if !self.selected_vector_strokes.remove(&stroke_id) {
            self.selected_vector_strokes.insert(stroke_id);
        }
    }

    fn target_vector_stroke_ids(&self) -> Vec<u64> {
        let mut ids: Vec<u64> = self.selected_vector_strokes.iter().copied().collect();
        if ids.is_empty() {
            if let Some((sid, _)) = self.selected_vector_anchor {
                ids.push(sid);
            }
        }
        ids.sort_unstable();
        ids
    }

    fn set_selected_vector_strokes_width(&mut self, width: f32) {
        let target_ids = self.target_vector_stroke_ids();
        if target_ids.is_empty() {
            return;
        }
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return;
        };
        let NodeContent::Vector { strokes, .. } = &node.content else {
            return;
        };
        let target_set: HashSet<u64> = target_ids.into_iter().collect();
        let w = width.clamp(0.5, 200.0);
        let mut updated = Vec::with_capacity(strokes.len());
        let mut ops = Vec::new();
        for st in strokes.iter() {
            if target_set.contains(&st.id) {
                let mut next = st.clone();
                next.width = w;
                ops.push(VectorOp::ReplaceStroke(next.clone()));
                updated.push(next);
            } else {
                updated.push(st.clone());
            }
        }
        if !ops.is_empty()
            && self.commit_vector_layer_mutation(
                ops,
                updated,
                self.locale
                    .pick("修改选中线宽", "Set Selected Stroke Width"),
            )
        {
            self.status_message = self
                .locale
                .pick("已修改选中矢量线宽", "Updated vector stroke width")
                .to_owned();
        }
    }

    fn set_selected_vector_strokes_color(&mut self, color: [f32; 4]) {
        let target_ids = self.target_vector_stroke_ids();
        if target_ids.is_empty() {
            return;
        }
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return;
        };
        let NodeContent::Vector { strokes, .. } = &node.content else {
            return;
        };
        let target_set: HashSet<u64> = target_ids.into_iter().collect();
        let mut updated = Vec::with_capacity(strokes.len());
        let mut ops = Vec::new();
        for st in strokes.iter() {
            if target_set.contains(&st.id) {
                let mut next = st.clone();
                next.color = color;
                ops.push(VectorOp::ReplaceStroke(next.clone()));
                updated.push(next);
            } else {
                updated.push(st.clone());
            }
        }
        if !ops.is_empty()
            && self.commit_vector_layer_mutation(
                ops,
                updated,
                self.locale
                    .pick("修改选中线色", "Set Selected Stroke Color"),
            )
        {
            self.status_message = self
                .locale
                .pick("已修改选中矢量线色", "Updated vector stroke color")
                .to_owned();
        }
    }

    fn set_selected_vector_strokes_preset(&mut self, preset_id: String) {
        let target_ids = self.target_vector_stroke_ids();
        if target_ids.is_empty() {
            return;
        }
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return;
        };
        let NodeContent::Vector { strokes, .. } = &node.content else {
            return;
        };
        let canonical = BrushPreset::from_id(&preset_id, 1.0).id;
        let target_set: HashSet<u64> = target_ids.into_iter().collect();
        let mut updated = Vec::with_capacity(strokes.len());
        let mut ops = Vec::new();
        for st in strokes.iter() {
            if target_set.contains(&st.id) {
                let mut next = st.clone();
                next.brush_preset_id = canonical.clone();
                ops.push(VectorOp::ReplaceStroke(next.clone()));
                updated.push(next);
            } else {
                updated.push(st.clone());
            }
        }
        if !ops.is_empty()
            && self.commit_vector_layer_mutation(
                ops,
                updated,
                self.locale
                    .pick("修改矢量笔刷预设", "Set Vector Stroke Preset"),
            )
        {
            self.status_message = self
                .locale
                .pick(
                    "已更新选中矢量笔刷样式",
                    "Updated vector stroke brush preset",
                )
                .to_owned();
        }
    }

    fn toggle_selected_vector_anchor_corner(&mut self) {
        let Some((sid, idx)) = self.selected_vector_anchor else {
            return;
        };
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return;
        };
        let NodeContent::Vector { strokes, .. } = &node.content else {
            return;
        };
        let Some(st) = strokes.iter().find(|s| s.id == sid) else {
            return;
        };
        if idx >= st.points.len() {
            return;
        }
        let mut pts = (*st.points).clone();
        pts[idx].corner = !pts[idx].corner;
        let now_corner = pts[idx].corner;
        let mut updated = st.clone();
        updated.points = Arc::new(pts);
        self.commit_vector_stroke_replace(
            updated,
            self.locale
                .pick("切换锚点尖角/平滑", "Toggle Anchor Corner"),
        );
        self.status_message = if now_corner {
            self.locale.pick("锚点已切换为尖角", "Anchor set to corner")
        } else {
            self.locale.pick("锚点已切换为平滑", "Anchor set to smooth")
        }
        .to_owned();
    }

    fn split_selected_vector_stroke(&mut self) {
        let Some((sid, idx)) = self.selected_vector_anchor else {
            return;
        };
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return;
        };
        let NodeContent::Vector { strokes, .. } = &node.content else {
            return;
        };
        let Some(pos) = strokes.iter().position(|s| s.id == sid) else {
            return;
        };
        let st = &strokes[pos];
        let new_id = self.router.store_mut().alloc_stroke_id();
        let Some((first, second)) = split_vector_stroke_at_anchor(st, idx, new_id) else {
            self.status_message = self
                .locale
                .pick(
                    "请选择中间锚点后再拆分路径",
                    "Select an interior anchor to split",
                )
                .to_owned();
            return;
        };
        let mut updated = Vec::with_capacity(strokes.len() + 1);
        for s in strokes.iter() {
            if s.id == sid {
                updated.push(first.clone());
                updated.push(second.clone());
            } else {
                updated.push(s.clone());
            }
        }
        // Replace tail from `pos..` in exact Z-order so later strokes stay on top of both halves.
        let mut ops: Vec<VectorOp> = strokes[pos..]
            .iter()
            .map(|s| VectorOp::RemoveStroke { stroke_id: s.id })
            .collect();
        ops.extend(updated[pos..].iter().cloned().map(VectorOp::AddStroke));
        if self.commit_vector_layer_mutation(
            ops,
            updated,
            self.locale.pick("拆分矢量路径", "Split Vector Stroke"),
        ) {
            self.selected_vector_strokes.clear();
            self.selected_vector_strokes.insert(first.id);
            self.selected_vector_strokes.insert(second.id);
            self.status_message = self
                .locale
                .pick("已从锚点拆分路径", "Split vector stroke at anchor")
                .to_owned();
        }
    }

    fn join_selected_vector_strokes(&mut self) {
        if self.selected_vector_strokes.len() < 2 {
            return;
        }
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return;
        };
        let NodeContent::Vector { strokes, .. } = &node.content else {
            return;
        };
        let selected: Vec<&VectorStroke> = strokes
            .iter()
            .filter(|s| self.selected_vector_strokes.contains(&s.id))
            .take(2)
            .collect();
        if selected.len() < 2 {
            return;
        }
        let (a, b) = (selected[0], selected[1]);
        if a.points.is_empty() || b.points.is_empty() {
            return;
        }
        let candidates = [(true, false), (true, true), (false, false), (false, true)];
        let (best_a_end, best_b_end) = candidates
            .into_iter()
            .min_by(|&(ae1, be1), &(ae2, be2)| {
                let pa1 = if ae1 {
                    a.points.last().unwrap()
                } else {
                    &a.points[0]
                };
                let pb1 = if be1 {
                    b.points.last().unwrap()
                } else {
                    &b.points[0]
                };
                let d1 = (pa1.x - pb1.x).hypot(pa1.y - pb1.y);
                let pa2 = if ae2 {
                    a.points.last().unwrap()
                } else {
                    &a.points[0]
                };
                let pb2 = if be2 {
                    b.points.last().unwrap()
                } else {
                    &b.points[0]
                };
                let d2 = (pa2.x - pb2.x).hypot(pa2.y - pb2.y);
                d1.total_cmp(&d2)
            })
            .unwrap_or((true, false));
        let joined = join_vector_strokes(a, best_a_end, b, best_b_end);
        let mut updated = Vec::with_capacity(strokes.len() - 1);
        for s in strokes.iter() {
            if s.id == a.id {
                updated.push(joined.clone());
            } else if s.id != b.id {
                updated.push(s.clone());
            }
        }
        let ops = vec![
            VectorOp::ReplaceStroke(joined.clone()),
            VectorOp::RemoveStroke { stroke_id: b.id },
        ];
        if self.commit_vector_layer_mutation(
            ops,
            updated,
            self.locale.pick("合并矢量路径", "Join Vector Strokes"),
        ) {
            self.selected_vector_strokes.clear();
            self.selected_vector_strokes.insert(joined.id);
            self.selected_vector_anchor = None;
            self.status_message = self
                .locale
                .pick("已合并两条矢量路径", "Joined vector strokes")
                .to_owned();
        }
    }

    fn transform_selected_vector_strokes(
        &mut self,
        dx: f32,
        dy: f32,
        scale_x: f32,
        scale_y: f32,
        rotation_rad: f32,
    ) {
        let target_ids = self.target_vector_stroke_ids();
        if target_ids.is_empty() {
            return;
        }
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return;
        };
        let NodeContent::Vector { strokes, .. } = &node.content else {
            return;
        };
        let target_set: HashSet<u64> = target_ids.into_iter().collect();
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for st in strokes.iter() {
            if target_set.contains(&st.id) {
                for p in st.points.iter() {
                    min_x = min_x.min(p.x);
                    min_y = min_y.min(p.y);
                    max_x = max_x.max(p.x);
                    max_y = max_y.max(p.y);
                }
            }
        }
        if !min_x.is_finite() {
            return;
        }
        let origin = [(min_x + max_x) * 0.5, (min_y + max_y) * 0.5];
        let mut updated = Vec::with_capacity(strokes.len());
        let mut ops = Vec::new();
        for st in strokes.iter() {
            if target_set.contains(&st.id) {
                let xformed =
                    transform_vector_stroke(st, origin, dx, dy, scale_x, scale_y, rotation_rad);
                ops.push(VectorOp::ReplaceStroke(xformed.clone()));
                updated.push(xformed);
            } else {
                updated.push(st.clone());
            }
        }
        if !ops.is_empty()
            && self.commit_vector_layer_mutation(
                ops,
                updated,
                self.locale.pick("变换矢量路径", "Transform Vector Strokes"),
            )
        {
            self.status_message = self
                .locale
                .pick("已变换选中矢量路径", "Transformed vector strokes")
                .to_owned();
        }
    }

    fn commit_vector_stroke_add(&mut self, stroke: VectorStroke, label: &str) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return;
        };
        if node.locked {
            self.status_message = self.locale.pick("图层已锁定", "Layer is locked").to_owned();
            return;
        }
        let NodeContent::Vector {
            strokes,
            cached_tiles,
        } = &node.content
        else {
            return;
        };
        let mut updated = (**strokes).clone();
        updated.push(stroke.clone());
        let Ok(mut scratch) =
            Self::rasterize_vector_strokes_bounded_dims(&updated, self.canvas_w, self.canvas_h)
        else {
            self.status_message = self
                .locale
                .pick(
                    "矢量光栅化超出预算，已取消添加矢量笔画",
                    "Vector rasterization exceeded budget; stroke canceled",
                )
                .to_owned();
            return;
        };
        let mut deltas = Vec::new();
        for (coord, buf) in scratch.drain() {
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
        for &coord in cached_tiles.keys() {
            if !deltas.iter().any(|d| d.coord == coord) {
                deltas.push(TileDelta {
                    coord,
                    before: cached_tiles.get(&coord).copied(),
                    after: None,
                });
            }
        }
        if self
            .router
            .store_mut()
            .commit(
                "main",
                label,
                AuthorKind::Human,
                KernelCommand::MutateVectorStrokes {
                    layer_id: self.active_layer,
                    ops: vec![VectorOp::AddStroke(stroke)],
                    tile_deltas: deltas,
                },
            )
            .is_ok()
        {
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
        }
    }

    fn commit_vector_stroke_replace(&mut self, replacement: VectorStroke, label: &str) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return;
        };
        if node.locked {
            self.status_message = self.locale.pick("图层已锁定", "Layer is locked").to_owned();
            return;
        }
        let NodeContent::Vector {
            strokes,
            cached_tiles,
        } = &node.content
        else {
            return;
        };
        let mut updated = (**strokes).clone();
        if let Some(slot) = updated.iter_mut().find(|s| s.id == replacement.id) {
            *slot = replacement.clone();
        } else {
            return;
        }
        let Ok(mut scratch) =
            Self::rasterize_vector_strokes_bounded_dims(&updated, self.canvas_w, self.canvas_h)
        else {
            self.status_message = self
                .locale
                .pick(
                    "矢量光栅化超出预算，已取消本次编辑",
                    "Vector rasterization exceeded budget; edit canceled",
                )
                .to_owned();
            return;
        };
        let mut deltas = Vec::new();
        for (coord, buf) in scratch.drain() {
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
        for &coord in cached_tiles.keys() {
            if !deltas.iter().any(|d| d.coord == coord) {
                deltas.push(TileDelta {
                    coord,
                    before: cached_tiles.get(&coord).copied(),
                    after: None,
                });
            }
        }
        if self
            .router
            .store_mut()
            .commit(
                "main",
                label,
                AuthorKind::Human,
                KernelCommand::MutateVectorStrokes {
                    layer_id: self.active_layer,
                    ops: vec![VectorOp::ReplaceStroke(replacement)],
                    tile_deltas: deltas,
                },
            )
            .is_ok()
        {
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
        }
    }

    fn rasterize_vector_strokes_bounded_dims(
        strokes: &[VectorStroke],
        width: u32,
        height: u32,
    ) -> Result<HashMap<TileCoord, TileBuffer>, saier_brush::VectorRasterBudgetError> {
        let max_tx = (width.max(1).div_ceil(TILE_SIZE) as i32).saturating_add(1);
        let max_ty = (height.max(1).div_ceil(TILE_SIZE) as i32).saturating_add(1);
        rasterize_vector_strokes_to_tiles_bounded(
            strokes,
            false,
            VectorRasterLimits {
                max_tiles: 8192,
                max_work_pixels: 256_000_000,
                allowed_tile_bounds: Some((-2, -2, max_tx, max_ty)),
            },
        )
    }

    fn recolor_active_vector_layer(&mut self, color: [f32; 4]) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return;
        };
        let NodeContent::Vector {
            strokes,
            cached_tiles,
        } = &node.content
        else {
            return;
        };
        if strokes.is_empty() {
            return;
        }
        let updated: Vec<VectorStroke> = strokes
            .iter()
            .map(|s| {
                let mut cloned = s.clone();
                cloned.color = color;
                cloned
            })
            .collect();
        let ops: Vec<VectorOp> = updated
            .iter()
            .cloned()
            .map(VectorOp::ReplaceStroke)
            .collect();
        let _ = cached_tiles;
        if self.commit_vector_layer_mutation(
            ops,
            updated,
            self.locale.pick("矢量图层统一改色", "Recolor Vector Layer"),
        ) {
            self.status_message = self
                .locale
                .pick("已更新矢量图层线色", "Updated vector layer stroke color")
                .to_owned();
        }
    }

    fn rasterize_vector_layer(&mut self, id: NodeId) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(id) else {
            return;
        };
        if node.locked {
            self.status_message = self.locale.pick("图层已锁定", "Layer is locked").to_owned();
            return;
        }
        let NodeContent::Vector { cached_tiles, .. } = &node.content else {
            return;
        };
        let parent_id = node.parent.unwrap_or(snap.root_id);
        let insert_idx = snap
            .node(parent_id)
            .and_then(|p| p.children.iter().position(|&c| c == id));
        let new_id = self.router.store_mut().alloc_node_id();
        let deltas: Vec<TileDelta> = cached_tiles
            .iter()
            .map(|(&coord, &tid)| TileDelta {
                coord,
                before: None,
                after: Some(tid),
            })
            .collect();
        let mut cmds = vec![
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: new_id,
                parent: parent_id,
                index: insert_idx,
                name: format!("{} ({})", node.name, self.locale.pick("栅格", "Raster")),
                kind: NodeKind::Raster,
                semantic: node.semantic.clone(),
            }),
            KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                node_id: new_id,
                patch: NodePropsPatch {
                    name: None,
                    visible: Some(node.visible),
                    opacity: Some(node.opacity),
                    blend_mode: Some(node.blend_mode),
                    clipping_mask: Some(node.clipping_mask),
                    lock_alpha: Some(node.lock_alpha),
                    transform: Some(node.transform),
                    watercolor_fringe: Some(node.watercolor_fringe),
                    locked: Some(node.locked),
                    selection_source: Some(node.selection_source),
                    paper_texture: Some(node.paper_texture.clone()),
                },
            }),
        ];
        if let Some(mask_tiles) = &node.mask_tiles {
            let init_fill: Vec<(TileCoord, TileId)> =
                mask_tiles.iter().map(|(&c, &tid)| (c, tid)).collect();
            cmds.push(KernelCommand::MutateSceneTree(TreeOp::SetLayerMask {
                node_id: new_id,
                enabled: node.mask_enabled,
                clear_mask: false,
                init_fill_tiles: Some(init_fill),
            }));
        }
        if !deltas.is_empty() {
            cmds.push(KernelCommand::PatchRasterTiles {
                layer_id: new_id,
                deltas,
                source_meta: None,
            });
        }
        cmds.push(KernelCommand::MutateSceneTree(TreeOp::DeleteNode {
            node_id: id,
        }));
        if self
            .router
            .store_mut()
            .commit(
                "main",
                self.locale.pick("矢量图层栅格化", "Rasterize Vector Layer"),
                AuthorKind::Human,
                KernelCommand::Transaction {
                    label: self
                        .locale
                        .pick("矢量图层栅格化", "Rasterize Vector Layer")
                        .to_owned(),
                    author: AuthorKind::Human,
                    commands: cmds,
                },
            )
            .is_ok()
        {
            let was_selected = self.selected_layers.remove(&id);
            if self.active_layer == id {
                self.active_layer = new_id;
                self.selected_layers.clear();
                self.selected_layers.insert(new_id);
            } else if was_selected {
                self.selected_layers.insert(new_id);
            }
            self.active_vector_curve.clear();
            self.active_vector_edit_drag = None;
            self.selected_vector_anchor = None;
            self.selected_vector_strokes.clear();
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
            self.status_message = self
                .locale
                .pick("已将矢量图层转为栅格图层", "Rasterized vector layer")
                .to_owned();
        }
    }

    fn resolve_reference_layers(
        &self,
        snap: &DocumentSnapshot,
        mode: SampleSourceMode,
    ) -> Vec<NodeId> {
        match mode {
            SampleSourceMode::LineArt => {
                let explicit: Vec<NodeId> = snap
                    .nodes
                    .values()
                    .filter(|n| {
                        desktop_node_effective_visible(snap, n.id)
                            && n.selection_source
                            && n.tiles().is_some()
                    })
                    .map(|n| n.id)
                    .collect();
                if !explicit.is_empty() {
                    return explicit;
                }
                snap.nodes
                    .values()
                    .filter(|n| n.semantic.role == SemanticRole::LineArt && n.tiles().is_some())
                    .map(|n| n.id)
                    .collect()
            }
            SampleSourceMode::AllVisible => Vec::new(),
            SampleSourceMode::ActiveLayer => vec![self.active_layer],
        }
    }

    fn select_layer_multi(&mut self, id: NodeId, additive: bool, range: bool) {
        self.clear_filter_preview();
        self.last_stroke_end_doc = None;
        if range {
            let ordered = self.layer_ids();
            if let (Some(a), Some(b)) = (
                ordered.iter().position(|&n| n == self.active_layer),
                ordered.iter().position(|&n| n == id),
            ) {
                let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                for &nid in &ordered[lo..=hi] {
                    self.selected_layers.insert(nid);
                }
                self.active_layer = id;
                return;
            }
        }
        if additive {
            if id != self.active_layer {
                self.selected_layers.insert(self.active_layer);
            }
            if self.selected_layers.contains(&id) && self.selected_layers.len() > 1 {
                self.selected_layers.remove(&id);
                if self.active_layer == id {
                    if let Some(&next) = self.selected_layers.iter().next() {
                        self.active_layer = next;
                    }
                }
            } else {
                self.selected_layers.insert(id);
                self.active_layer = id;
            }
        } else {
            self.selected_layers.clear();
            self.selected_layers.insert(id);
            self.active_layer = id;
        }
    }

    fn group_selected_layers(&mut self) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let ids: Vec<NodeId> = self
            .layer_ids()
            .into_iter()
            .filter(|id| {
                self.selected_layers.contains(id)
                    && snap
                        .node(*id)
                        .is_some_and(|n| n.parent == Some(snap.root_id))
            })
            .collect();
        if ids.is_empty() {
            return;
        }
        let group_id = self.router.store_mut().alloc_node_id();
        let group_name = format!("{} {}", self.locale.pick("图层组", "Group"), group_id.0);
        let insert_idx = snap.node(snap.root_id).and_then(|root| {
            ids.iter()
                .filter_map(|id| root.children.iter().position(|&c| c == *id))
                .max()
                .map(|i| i + 1)
        });
        let mut cmds = vec![KernelCommand::MutateSceneTree(TreeOp::CreateNode {
            id: group_id,
            parent: snap.root_id,
            index: insert_idx,
            name: group_name,
            kind: NodeKind::Group,
            semantic: SemanticMeta::default(),
        })];
        for (idx, nid) in ids.into_iter().rev().enumerate() {
            cmds.push(KernelCommand::MutateSceneTree(TreeOp::ReorderNode {
                node_id: nid,
                new_parent: group_id,
                new_index: idx,
            }));
        }
        if self
            .router
            .store_mut()
            .commit(
                "main",
                self.locale.pick("编组选中图层", "Group Selected Layers"),
                AuthorKind::Human,
                KernelCommand::Transaction {
                    label: "Group Selected Layers".to_owned(),
                    author: AuthorKind::Human,
                    commands: cmds,
                },
            )
            .is_ok()
        {
            self.active_layer = group_id;
            self.selected_layers.clear();
            self.selected_layers.insert(group_id);
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
        }
    }

    fn fill_selection(&mut self) {
        if self.selection.is_empty() {
            return;
        }
        let Some(bounds) = self.selection.bounds() else {
            return;
        };
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return;
        };
        if node.locked || !node.visible {
            self.status_message = self
                .locale
                .pick(
                    "图层已锁定或隐藏，无法填充选区",
                    "Layer is locked or hidden",
                )
                .to_owned();
            return;
        }
        let NodeContent::Raster { tiles } = &node.content else {
            return;
        };
        let existing = (**tiles).clone();
        let lock_alpha = node.lock_alpha;
        let fill_a = self.color[3].clamp(0.0, 1.0);
        let fill_rgba = [
            self.color[0].clamp(0.0, 1.0) * fill_a,
            self.color[1].clamp(0.0, 1.0) * fill_a,
            self.color[2].clamp(0.0, 1.0) * fill_a,
            fill_a,
        ];
        let mut modified: HashMap<TileCoord, TileBuffer> = HashMap::new();
        let x0 = bounds.x.min(self.canvas_w);
        let y0 = bounds.y.min(self.canvas_h);
        let x1 = (bounds.x + bounds.width).min(self.canvas_w);
        let y1 = (bounds.y + bounds.height).min(self.canvas_h);
        let mut touched = 0usize;
        for py in y0..y1 {
            for px in x0..x1 {
                let cov = self.selection.alpha_at(px as i32, py as i32);
                if cov <= 1e-4 {
                    continue;
                }
                let src = [
                    fill_rgba[0] * cov,
                    fill_rgba[1] * cov,
                    fill_rgba[2] * cov,
                    fill_rgba[3] * cov,
                ];
                let coord = TileCoord::from_pixel(px as i32, py as i32);
                let buf = modified.entry(coord).or_insert_with(|| {
                    existing
                        .get(&coord)
                        .and_then(|tid| self.router.store().pool().get(*tid))
                        .map(|t| (*t).clone())
                        .unwrap_or_default()
                });
                let (ox, oy) = coord.pixel_origin();
                let lx = (px as i32 - ox) as u32;
                let ly = (py as i32 - oy) as u32;
                let dst_raw = buf.get_pixel(lx, ly);
                let dst = [
                    u16_to_f32(dst_raw[0]),
                    u16_to_f32(dst_raw[1]),
                    u16_to_f32(dst_raw[2]),
                    u16_to_f32(dst_raw[3]),
                ];
                let mut out = blend_premul_pixel(dst, src, BlendMode::Normal);
                if lock_alpha {
                    let da = dst[3];
                    out = if da > 1e-6 && out[3] > 1e-6 {
                        [
                            out[0] / out[3] * da,
                            out[1] / out[3] * da,
                            out[2] / out[3] * da,
                            da,
                        ]
                    } else {
                        dst
                    };
                }
                buf.set_pixel(
                    lx,
                    ly,
                    [
                        f32_to_u16(out[0]),
                        f32_to_u16(out[1]),
                        f32_to_u16(out[2]),
                        f32_to_u16(out[3]),
                    ],
                );
                touched += 1;
            }
        }
        if touched == 0 {
            return;
        }
        let mut deltas = Vec::new();
        for (coord, buf) in modified {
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
        if !deltas.is_empty()
            && self
                .router
                .store_mut()
                .commit(
                    "main",
                    self.locale.pick("填充选区", "Fill Selection"),
                    AuthorKind::Human,
                    KernelCommand::PatchRasterTiles {
                        layer_id: self.active_layer,
                        deltas,
                        source_meta: None,
                    },
                )
                .is_ok()
        {
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
            self.status_message = self
                .locale
                .pick("已填充选区", "Filled selection")
                .to_owned();
        }
    }

    fn stroke_selection(&mut self, width_px: f32) {
        if self.selection.is_empty() {
            return;
        }
        let Some(bounds) = self.selection.bounds() else {
            return;
        };
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return;
        };
        if node.locked || !node.visible {
            self.status_message = self
                .locale
                .pick(
                    "图层已锁定或隐藏，无法描边选区",
                    "Layer is locked or hidden",
                )
                .to_owned();
            return;
        }
        let NodeContent::Raster { tiles } = &node.content else {
            return;
        };
        let existing = (**tiles).clone();
        let lock_alpha = node.lock_alpha;
        let half_w = (width_px.clamp(1.0, 64.0) * 0.5).max(0.5);
        let pad = half_w.ceil() as u32 + 1;
        let x0 = bounds.x.min(self.canvas_w);
        let y0 = bounds.y.min(self.canvas_h);
        let x1 = (bounds.x + bounds.width).min(self.canvas_w);
        let y1 = (bounds.y + bounds.height).min(self.canvas_h);
        let mut edge_pts = Vec::new();
        for py in y0..y1 {
            for px in x0..x1 {
                if !self.selection.is_selected(px, py) {
                    continue;
                }
                let on_edge = px == 0
                    || py == 0
                    || px + 1 >= self.canvas_w
                    || py + 1 >= self.canvas_h
                    || !self.selection.is_selected(px - 1, py)
                    || !self.selection.is_selected(px + 1, py)
                    || !self.selection.is_selected(px, py - 1)
                    || !self.selection.is_selected(px, py + 1);
                if on_edge {
                    edge_pts.push((px, py));
                }
            }
        }
        if edge_pts.is_empty() {
            return;
        }
        let r2 = half_w * half_w;
        let sx0 = x0.saturating_sub(pad);
        let sy0 = y0.saturating_sub(pad);
        let sx1 = (x1 + pad).min(self.canvas_w);
        let sy1 = (y1 + pad).min(self.canvas_h);
        let stroke_a = self.color[3].clamp(0.0, 1.0);
        let stroke_rgba = [
            self.color[0].clamp(0.0, 1.0) * stroke_a,
            self.color[1].clamp(0.0, 1.0) * stroke_a,
            self.color[2].clamp(0.0, 1.0) * stroke_a,
            stroke_a,
        ];
        let mut hit_mask: HashSet<(u32, u32)> = HashSet::new();
        let ir = half_w.ceil() as i32;
        for (ex, ey) in edge_pts {
            for oy in -ir..=ir {
                let py = ex as i32;
                let ny = ey as i32 + oy;
                if ny < sy0 as i32 || ny >= sy1 as i32 {
                    continue;
                }
                for ox in -ir..=ir {
                    let nx = py + ox;
                    if nx < sx0 as i32 || nx >= sx1 as i32 {
                        continue;
                    }
                    if ((ox * ox + oy * oy) as f32) <= r2 {
                        hit_mask.insert((nx as u32, ny as u32));
                    }
                }
            }
        }
        let mut modified: HashMap<TileCoord, TileBuffer> = HashMap::new();
        for (px, py) in hit_mask {
            let coord = TileCoord::from_pixel(px as i32, py as i32);
            let buf = modified.entry(coord).or_insert_with(|| {
                existing
                    .get(&coord)
                    .and_then(|tid| self.router.store().pool().get(*tid))
                    .map(|t| (*t).clone())
                    .unwrap_or_default()
            });
            let (ox, oy) = coord.pixel_origin();
            let lx = (px as i32 - ox) as u32;
            let ly = (py as i32 - oy) as u32;
            let dst_raw = buf.get_pixel(lx, ly);
            let dst = [
                u16_to_f32(dst_raw[0]),
                u16_to_f32(dst_raw[1]),
                u16_to_f32(dst_raw[2]),
                u16_to_f32(dst_raw[3]),
            ];
            let mut out = blend_premul_pixel(dst, stroke_rgba, BlendMode::Normal);
            if lock_alpha {
                let da = dst[3];
                out = if da > 1e-6 && out[3] > 1e-6 {
                    [
                        out[0] / out[3] * da,
                        out[1] / out[3] * da,
                        out[2] / out[3] * da,
                        da,
                    ]
                } else {
                    dst
                };
            }
            buf.set_pixel(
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
        let mut deltas = Vec::new();
        for (coord, buf) in modified {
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
        if !deltas.is_empty()
            && self
                .router
                .store_mut()
                .commit(
                    "main",
                    self.locale.pick("选区描边", "Stroke Selection"),
                    AuthorKind::Human,
                    KernelCommand::PatchRasterTiles {
                        layer_id: self.active_layer,
                        deltas,
                        source_meta: None,
                    },
                )
                .is_ok()
        {
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
            self.status_message = self
                .locale
                .pick("已描边选区", "Stroked selection")
                .to_owned();
        }
    }

    fn apply_smudge_dabs(&mut self, dabs: &[saier_brush::BrushDab]) {
        if dabs.is_empty() {
            return;
        }
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return;
        };
        let Some(tiles) = node.tiles() else {
            return;
        };
        let lock_alpha = node.lock_alpha;
        let cfg = self.active_smudge_config();
        let sample_all = self.smudge_sample_all_layers;

        let cached_custom_tip = self.resolve_active_tip();
        for dab in dabs {
            Self::ensure_smudge_tiles_for_dab_in(
                &mut self.smudge_tiles,
                &mut self.smudge_touched,
                tiles,
                self.router.store().pool(),
                dab,
            );
            if sample_all {
                let (min_tx, max_tx, min_ty, max_ty) = touched_tile_range_for_dab(dab);
                for ty in min_ty..=max_ty {
                    for tx in min_tx..=max_tx {
                        let coord = TileCoord { x: tx, y: ty };
                        if self.smudge_sample_tiles.contains_key(&coord) {
                            continue;
                        }
                        let (ox, oy) = coord.pixel_origin();
                        let rx0 = ox.max(0) as u32;
                        let ry0 = oy.max(0) as u32;
                        let rx1 = (ox + TILE_SIZE as i32).min(self.canvas_w as i32) as u32;
                        let ry1 = (oy + TILE_SIZE as i32).min(self.canvas_h as i32) as u32;
                        let mut buf = TileBuffer::new_empty();
                        if rx1 > rx0 && ry1 > ry0 {
                            let roi = RectU32::new(rx0, ry0, rx1 - rx0, ry1 - ry0);
                            let flat = composite_roi(&snap, self.router.store().pool(), roi);
                            for py in 0..roi.height {
                                let ly = (roi.y + py) as i32 - oy;
                                for px in 0..roi.width {
                                    let lx = (roi.x + px) as i32 - ox;
                                    let i = ((py * roi.width + px) as usize) * 4;
                                    let a = f32::from(flat[i + 3]) / 255.0;
                                    if a > 1e-4 {
                                        buf.set_pixel(
                                            lx as u32,
                                            ly as u32,
                                            [
                                                f32_to_u16(srgb_u8_to_linear(flat[i]) * a),
                                                f32_to_u16(srgb_u8_to_linear(flat[i + 1]) * a),
                                                f32_to_u16(srgb_u8_to_linear(flat[i + 2]) * a),
                                                f32_to_u16(a),
                                            ],
                                        );
                                    }
                                }
                            }
                        }
                        self.smudge_sample_tiles.insert(coord, buf);
                    }
                }
            }
            let src_opt = sample_all.then_some(&self.smudge_sample_tiles);
            let sel_ref = (!self.selection.is_empty()).then_some(&self.selection);
            if self.tool == ActiveTool::Blur {
                apply_blur_dab(
                    &mut self.smudge_tiles,
                    dab.x,
                    dab.y,
                    dab.radius,
                    self.brush_opacity.clamp(0.1, 1.0),
                    self.brush_hardness,
                    lock_alpha,
                    sel_ref,
                );
            } else {
                apply_mixing_dab(
                    &mut self.smudge_tiles,
                    src_opt,
                    &mut self.smudge_state,
                    &cfg,
                    dab,
                    lock_alpha,
                    sel_ref,
                    None,
                    cached_custom_tip.as_ref(),
                );
            }
            self.accumulate_dab_dirty_for_dab(dab);
        }
        if let Some(last) = dabs.last() {
            self.last_doc_pos = Some([last.x, last.y]);
        }
    }

    fn commit_gradient(&mut self, start: [f32; 2], end: [f32; 2]) {
        let len = (end[0] - start[0]).hypot(end[1] - start[1]);
        if len < 2.0 {
            return;
        }
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return;
        };
        if node.locked || !node.visible {
            self.status_message = self
                .locale
                .pick(
                    "图层已锁定或隐藏，无法填充渐变",
                    "Layer is locked or hidden",
                )
                .to_owned();
            return;
        }
        let Some(existing) = node.tiles() else {
            return;
        };
        let lock_alpha = node.lock_alpha;
        let has_sel = !self.selection.is_empty();
        let c0 = self.color;
        let c1 = if self.gradient_to_transparent {
            [c0[0], c0[1], c0[2], 0.0]
        } else {
            self.secondary_color
        };
        let dx = end[0] - start[0];
        let dy = end[1] - start[1];
        let len2 = (dx * dx + dy * dy).max(1e-4);

        let (x0, y0, x1, y1) = if let Some(b) = self.selection.bounds() {
            (
                b.x,
                b.y,
                (b.x + b.width).min(self.canvas_w),
                (b.y + b.height).min(self.canvas_h),
            )
        } else {
            (0, 0, self.canvas_w, self.canvas_h)
        };

        let mut working: HashMap<TileCoord, TileBuffer> = HashMap::new();
        let pool = self.router.store().pool();
        for py in y0..y1 {
            let fy = py as f32 + 0.5;
            for px in x0..x1 {
                let sel_a = if has_sel {
                    self.selection.alpha_at(px as i32, py as i32)
                } else {
                    1.0
                };
                if sel_a <= 0.0 {
                    continue;
                }
                let fx = px as f32 + 0.5;
                let t = if self.gradient_radial {
                    ((fx - start[0]).hypot(fy - start[1]) / len).clamp(0.0, 1.0)
                } else {
                    (((fx - start[0]) * dx + (fy - start[1]) * dy) / len2).clamp(0.0, 1.0)
                };
                let r = c0[0] + (c1[0] - c0[0]) * t;
                let g = c0[1] + (c1[1] - c0[1]) * t;
                let b = c0[2] + (c1[2] - c0[2]) * t;
                let a =
                    ((c0[3] + (c1[3] - c0[3]) * t) * sel_a * self.brush_opacity).clamp(0.0, 1.0);
                if a <= 1e-4 {
                    continue;
                }
                let coord = TileCoord::from_pixel(px as i32, py as i32);
                let buf = working.entry(coord).or_insert_with(|| {
                    existing
                        .get(&coord)
                        .and_then(|tid| pool.get(*tid))
                        .map(|arc| (*arc).clone())
                        .unwrap_or_default()
                });
                let (ox, oy) = coord.pixel_origin();
                buf.blend_pixel_over(
                    (px as i32 - ox) as u32,
                    (py as i32 - oy) as u32,
                    [r, g, b, a],
                    lock_alpha,
                );
            }
        }

        let mut deltas = Vec::new();
        for (coord, buf) in working {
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
                self.locale.pick("渐变填充", "Gradient Fill"),
                AuthorKind::Human,
                KernelCommand::PatchRasterTiles {
                    layer_id: self.active_layer,
                    deltas,
                    source_meta: None,
                },
            );
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
            self.status_message = self
                .locale
                .pick("渐变填充完成", "Gradient fill complete")
                .to_owned();
        }
    }

    fn clear_filter_preview(&mut self) {
        let had_spec = self.gpu_filter_preview_spec.take().is_some();
        let had_session = self.gpu_filter_preview_session.take().is_some();
        self.gpu_filter_preview_dirty = false;
        if self.filter_preview.take().is_some() || had_spec || had_session {
            self.committed_dirty = true;
        }
    }

    fn preview_raster_filter<F>(&mut self, f: F)
    where
        F: FnOnce(&BTreeMap<TileCoord, TileId>, &mut saier_scene::TilePool) -> Vec<TileDelta>,
    {
        let base_commit_id = self.router.store().head_commit_id("main").ok();
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return;
        };
        if node.locked {
            self.status_message = self
                .locale
                .pick("图层已锁定，无法应用滤镜", "Layer is locked")
                .to_owned();
            return;
        }
        let NodeContent::Raster { tiles } = &node.content else {
            self.status_message = self
                .locale
                .pick(
                    "滤镜仅支持栅格图层",
                    "Filters require an active Raster layer",
                )
                .to_owned();
            return;
        };
        let mut scratch_pool = self.router.store().pool().clone();
        let deltas = f(tiles, &mut scratch_pool);
        if deltas.is_empty() {
            self.clear_filter_preview();
            return;
        }
        let mut override_tiles = HashMap::with_capacity(deltas.len());
        for delta in deltas {
            let buf = delta
                .after
                .and_then(|tid| scratch_pool.get_tile(tid).map(|arc| (*arc).clone()))
                .unwrap_or_else(TileBuffer::new_empty);
            override_tiles.insert(delta.coord, buf);
        }
        self.filter_preview = Some(FilterPreviewState {
            layer_id: self.active_layer,
            base_commit_id,
            override_tiles,
        });
        self.committed_dirty = true;
    }

    fn apply_raster_filter<F>(&mut self, label: &str, f: F)
    where
        F: FnOnce(&BTreeMap<TileCoord, TileId>, &mut saier_scene::TilePool) -> Vec<TileDelta>,
    {
        self.clear_filter_preview();
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return;
        };
        if node.locked {
            self.status_message = self
                .locale
                .pick("图层已锁定，无法应用滤镜", "Layer is locked")
                .to_owned();
            return;
        }
        let NodeContent::Raster { tiles } = &node.content else {
            self.status_message = self
                .locale
                .pick(
                    "滤镜仅支持栅格图层",
                    "Filters require an active Raster layer",
                )
                .to_owned();
            return;
        };
        let deltas = f(tiles, self.router.store_mut().pool_mut());
        if !deltas.is_empty() {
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
            self.refresh_layer_thumbnails();
            self.status_message = format!(
                "{}: {label}",
                self.locale.pick("已应用滤镜", "Applied filter")
            );
        }
    }

    fn stamp_text_at(&mut self, dx: f32, dy: f32) -> Option<NodeId> {
        let default_font = crate::text_render::list_system_fonts()
            .first()
            .cloned()
            .unwrap_or_else(|| "Default".to_owned());
        let spec = TextLayerSpec {
            text: self.text_tool_content.clone(),
            font_family: default_font,
            font_size: self.text_tool_size,
            color: self.color,
            x: dx,
            y: dy,
            orientation: TextOrientation::Horizontal,
            ..TextLayerSpec::default()
        };
        self.add_text_layer(spec)
    }

    fn add_text_layer(&mut self, spec: TextLayerSpec) -> Option<NodeId> {
        let tiles =
            crate::text_render::rasterize_text_layer_to_tiles(&spec, self.canvas_w, self.canvas_h);
        let lid = self.router.store_mut().alloc_node_id();
        let label = format!(
            "{}: {}",
            self.locale.pick("文字", "Text"),
            spec.text.chars().take(12).collect::<String>()
        );
        let mut deltas = Vec::new();
        for (coord, buf) in tiles {
            if let Some(after) = self.router.store_mut().pool_mut().insert(buf) {
                deltas.push(TileDelta {
                    coord,
                    before: None,
                    after: Some(after),
                });
            }
        }
        let mut cmds = vec![KernelCommand::MutateSceneTree(TreeOp::CreateNode {
            id: lid,
            parent: NodeId(0),
            index: None,
            name: label.clone(),
            kind: NodeKind::Text(spec.clone()),
            semantic: SemanticMeta::default(),
        })];
        if !deltas.is_empty() {
            cmds.push(KernelCommand::MutateSceneTree(TreeOp::SetTextSpec {
                node_id: lid,
                spec,
                tile_deltas: deltas,
            }));
        }
        if self
            .router
            .store_mut()
            .commit(
                "main",
                label.clone(),
                AuthorKind::Human,
                KernelCommand::Transaction {
                    label,
                    author: AuthorKind::Human,
                    commands: cmds,
                },
            )
            .is_ok()
        {
            self.active_layer = lid;
            self.selected_layers.clear();
            self.selected_layers.insert(lid);
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
            self.refresh_navigator_thumbnail();
            self.status_message = self
                .locale
                .pick("已创建文字图层", "Created text layer")
                .to_owned();
            Some(lid)
        } else {
            None
        }
    }

    fn update_text_layer(&mut self, id: NodeId, spec: TextLayerSpec) {
        if let Some(te) = &mut self.text_edit {
            if te.layer_id == id {
                let len = spec.text.len();
                te.working_spec = spec.clone();
                te.original_spec = spec.clone();
                te.caret = te.caret.min(len);
                te.anchor = te.anchor.min(len);
                te.preedit = None;
            }
        }
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(id) else {
            return;
        };
        if node.locked {
            self.status_message = self.locale.pick("图层已锁定", "Layer is locked").to_owned();
            return;
        }
        let NodeContent::Text { cached_tiles, .. } = &node.content else {
            return;
        };
        let mut scratch =
            crate::text_render::rasterize_text_layer_to_tiles(&spec, self.canvas_w, self.canvas_h);
        let mut deltas = Vec::new();
        for (coord, buf) in scratch.drain() {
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
        for (&coord, &before) in cached_tiles.iter() {
            if !deltas.iter().any(|d| d.coord == coord) {
                deltas.push(TileDelta {
                    coord,
                    before: Some(before),
                    after: None,
                });
            }
        }
        if self
            .router
            .store_mut()
            .commit(
                "main",
                self.locale.pick("编辑文字图层", "Update Text Layer"),
                AuthorKind::Human,
                KernelCommand::MutateSceneTree(TreeOp::SetTextSpec {
                    node_id: id,
                    spec,
                    tile_deltas: deltas,
                }),
            )
            .is_ok()
        {
            self.committed_dirty = true;
            if let Some(te) = &mut self.text_edit {
                if te.layer_id == id {
                    te.preview_tiles = rasterize_text_layer_to_tiles(
                        &te.working_spec,
                        self.canvas_w,
                        self.canvas_h,
                    );
                }
            }
            self.refresh_layer_thumbnails();
            self.refresh_navigator_thumbnail();
        }
    }

    fn rasterize_text_layer(&mut self, id: NodeId) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(id) else {
            return;
        };
        if node.locked {
            self.status_message = self.locale.pick("图层已锁定", "Layer is locked").to_owned();
            return;
        }
        let NodeContent::Text { cached_tiles, .. } = &node.content else {
            return;
        };
        let parent_id = node.parent.unwrap_or(snap.root_id);
        let insert_idx = snap
            .node(parent_id)
            .and_then(|p| p.children.iter().position(|&c| c == id));
        let new_id = self.router.store_mut().alloc_node_id();
        let deltas: Vec<TileDelta> = cached_tiles
            .iter()
            .map(|(&coord, &tid)| TileDelta {
                coord,
                before: None,
                after: Some(tid),
            })
            .collect();
        let mut cmds = vec![
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: new_id,
                parent: parent_id,
                index: insert_idx,
                name: format!("{} ({})", node.name, self.locale.pick("栅格", "Raster")),
                kind: NodeKind::Raster,
                semantic: node.semantic.clone(),
            }),
            KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                node_id: new_id,
                patch: NodePropsPatch {
                    name: None,
                    visible: Some(node.visible),
                    opacity: Some(node.opacity),
                    blend_mode: Some(node.blend_mode),
                    clipping_mask: Some(node.clipping_mask),
                    lock_alpha: Some(node.lock_alpha),
                    transform: Some(node.transform),
                    watercolor_fringe: Some(node.watercolor_fringe),
                    locked: Some(node.locked),
                    selection_source: Some(node.selection_source),
                    paper_texture: Some(node.paper_texture.clone()),
                },
            }),
        ];
        if let Some(mask_tiles) = &node.mask_tiles {
            let init_fill: Vec<(TileCoord, TileId)> =
                mask_tiles.iter().map(|(&c, &tid)| (c, tid)).collect();
            cmds.push(KernelCommand::MutateSceneTree(TreeOp::SetLayerMask {
                node_id: new_id,
                enabled: node.mask_enabled,
                clear_mask: false,
                init_fill_tiles: Some(init_fill),
            }));
        }
        if !deltas.is_empty() {
            cmds.push(KernelCommand::PatchRasterTiles {
                layer_id: new_id,
                deltas,
                source_meta: None,
            });
        }
        cmds.push(KernelCommand::MutateSceneTree(TreeOp::DeleteNode {
            node_id: id,
        }));
        if self
            .router
            .store_mut()
            .commit(
                "main",
                self.locale.pick("文字图层栅格化", "Rasterize Text Layer"),
                AuthorKind::Human,
                KernelCommand::Transaction {
                    label: self
                        .locale
                        .pick("文字图层栅格化", "Rasterize Text Layer")
                        .to_owned(),
                    author: AuthorKind::Human,
                    commands: cmds,
                },
            )
            .is_ok()
        {
            self.active_layer = new_id;
            self.selected_layers.clear();
            self.selected_layers.insert(new_id);
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
            self.refresh_navigator_thumbnail();
            self.status_message = self
                .locale
                .pick("已栅格化文字图层", "Rasterized text layer")
                .to_owned();
        }
    }

    /// Returns `true` when an interactive on-canvas text editing session is open.
    #[must_use]
    pub const fn is_text_editing(&self) -> bool {
        self.text_edit.is_some()
    }

    /// Returns the layer id currently being edited on canvas, if any.
    #[must_use]
    pub fn text_edit_layer_id(&self) -> Option<NodeId> {
        self.text_edit.as_ref().map(|te| te.layer_id)
    }

    /// Returns the currently selected substring in the active on-canvas text editor.
    #[must_use]
    pub fn text_edit_selected_text(&self) -> Option<String> {
        let te = self.text_edit.as_ref()?;
        let range = te.selection_range()?;
        Some(te.working_spec.text[range].to_owned())
    }

    /// Cuts the currently selected substring from the active on-canvas text editor and refreshes tiles.
    pub fn text_edit_cut_selected_text(&mut self) -> Option<String> {
        let text = self.text_edit_selected_text()?;
        if let Some(te) = &mut self.text_edit {
            te.preedit = None;
            let _ = te.delete_selection();
        }
        self.rebuild_text_edit_preview();
        Some(text)
    }

    /// Returns the screen-space IME candidate anchor rectangle `[x, y, w, h]` in logical UI points.
    #[must_use]
    pub fn text_edit_ime_rect_screen(&self) -> Option<[f32; 4]> {
        self.build_text_edit_overlay_view()
            .map(|o| o.ime_rect_screen)
    }

    fn rebuild_text_edit_preview(&mut self) {
        let Some(te) = &mut self.text_edit else {
            return;
        };
        let (disp_spec, _, _) = te.display_spec_and_preedit();
        te.preview_tiles = rasterize_text_layer_to_tiles(&disp_spec, self.canvas_w, self.canvas_h);
        self.committed_dirty = true;
    }

    fn build_text_edit_overlay_view(&self) -> Option<TextEditOverlayView> {
        let te = self.text_edit.as_ref()?;
        let (spec, pre_range, eff_caret, layout) = te.display_layout();
        let corners_doc = text_box_doc_corners(&spec, &layout);
        let box_corners_screen = [
            self.doc_to_screen(corners_doc[0][0], corners_doc[0][1]),
            self.doc_to_screen(corners_doc[1][0], corners_doc[1][1]),
            self.doc_to_screen(corners_doc[2][0], corners_doc[2][1]),
            self.doc_to_screen(corners_doc[3][0], corners_doc[3][1]),
        ];
        let rot_doc = text_box_rotate_handle_doc(&spec, &layout, 24.0 / self.zoom.max(0.05));
        let rotate_knob_screen = self.doc_to_screen(rot_doc[0], rot_doc[1]);
        let (c0_doc, c1_doc) = text_caret_segment_doc(&spec, &layout, eff_caret);
        let c0 = self.doc_to_screen(c0_doc[0], c0_doc[1]);
        let c1 = self.doc_to_screen(c1_doc[0], c1_doc[1]);

        let project_quads = |quads: Vec<[[f32; 2]; 4]>| -> Vec<[[f32; 2]; 4]> {
            quads
                .into_iter()
                .map(|q| {
                    [
                        self.doc_to_screen(q[0][0], q[0][1]),
                        self.doc_to_screen(q[1][0], q[1][1]),
                        self.doc_to_screen(q[2][0], q[2][1]),
                        self.doc_to_screen(q[3][0], q[3][1]),
                    ]
                })
                .collect()
        };

        let selection_quads_screen = if pre_range.is_none() {
            te.selection_range()
                .map(|r| project_quads(text_selection_quads_doc(&spec, &layout, r)))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let preedit_quads_screen = pre_range
            .clone()
            .map(|r| project_quads(text_selection_quads_doc(&spec, &layout, r)))
            .unwrap_or_default();

        let ime_rect_screen = if !preedit_quads_screen.is_empty() {
            let mut min_x = f32::INFINITY;
            let mut min_y = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            for q in &preedit_quads_screen {
                for p in q {
                    min_x = min_x.min(p[0]);
                    min_y = min_y.min(p[1]);
                    max_x = max_x.max(p[0]);
                    max_y = max_y.max(p[1]);
                }
            }
            [
                min_x,
                min_y,
                (max_x - min_x).max(8.0),
                (max_y - min_y).max(16.0),
            ]
        } else {
            let min_x = c0[0].min(c1[0]);
            let min_y = c0[1].min(c1[1]);
            let max_x = c0[0].max(c1[0]);
            let max_y = c0[1].max(c1[1]);
            [
                min_x,
                min_y,
                (max_x - min_x).max(4.0),
                (max_y - min_y).max(16.0),
            ]
        };

        Some(TextEditOverlayView {
            layer_id: te.layer_id,
            box_corners_screen,
            rotate_knob_screen,
            caret_screen: (c0, c1),
            selection_quads_screen,
            preedit_quads_screen,
            ime_rect_screen,
            spec: te.working_spec.clone(),
            has_preedit: pre_range.is_some(),
            has_selection: te.selection_range().is_some(),
        })
    }

    fn hit_test_text_edit_handle(&self, dx: f32, dy: f32) -> Option<TextBoxHandle> {
        let te = self.text_edit.as_ref()?;
        let (spec, _, _, layout) = te.display_layout();
        let zoom = self.zoom.max(0.05);
        let rot_doc = text_box_rotate_handle_doc(&spec, &layout, 24.0 / zoom);
        if (dx - rot_doc[0]).hypot(dy - rot_doc[1]) <= 14.0 / zoom {
            return Some(TextBoxHandle::Rotate);
        }
        let corners = text_box_doc_corners(&spec, &layout);
        let corner_handles = [
            TextBoxHandle::TopLeft,
            TextBoxHandle::TopRight,
            TextBoxHandle::BottomRight,
            TextBoxHandle::BottomLeft,
        ];
        for (corner, handle) in corners.iter().zip(corner_handles) {
            if (dx - corner[0]).hypot(dy - corner[1]) <= 12.0 / zoom {
                return Some(handle);
            }
        }
        if text_point_in_box(&spec, &layout, [dx, dy], 12.0 / zoom) {
            Some(TextBoxHandle::Body)
        } else {
            None
        }
    }

    fn find_text_layer_at_doc(&self, dx: f32, dy: f32) -> Option<(NodeId, TextLayerSpec)> {
        let snap = self.router.store().snapshot("main").ok()?;
        let zoom = self.zoom.max(0.05);
        let mut ordered = Vec::new();
        Self::collect_visible_text_nodes_top_down(&snap, snap.root_id, true, &mut ordered);
        for (id, spec) in ordered {
            let layout = layout_text_layer(&spec);
            if text_point_in_box(&spec, &layout, [dx, dy], 8.0 / zoom) {
                return Some((id, spec));
            }
        }
        None
    }

    fn collect_visible_text_nodes_top_down(
        snap: &DocumentSnapshot,
        node_id: NodeId,
        parent_visible: bool,
        out: &mut Vec<(NodeId, TextLayerSpec)>,
    ) {
        let Some(node) = snap.node(node_id) else {
            return;
        };
        let eff_visible = parent_visible && node.visible;
        if !eff_visible {
            return;
        }
        for &child in node.children.iter().rev() {
            Self::collect_visible_text_nodes_top_down(snap, child, eff_visible, out);
        }
        if !node.locked {
            if let NodeContent::Text { spec, .. } = &node.content {
                out.push((node_id, spec.clone()));
            }
        }
    }

    fn begin_text_edit(
        &mut self,
        id: NodeId,
        created_new: bool,
        select_all: bool,
        click_doc: Option<[f32; 2]>,
    ) {
        if self.text_edit.as_ref().is_some_and(|te| te.layer_id == id) {
            if let Some(pt) = click_doc {
                if let Some(te) = &mut self.text_edit {
                    let (disp_spec, _, _, layout) = te.display_layout();
                    let idx = text_hit_test_byte_index(&disp_spec, &layout, pt);
                    te.preedit = None;
                    te.caret = idx;
                    te.anchor = idx;
                }
            }
            return;
        }
        self.commit_text_edit();
        self.cancel_free_transform();
        self.clear_filter_preview();
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(id) else {
            return;
        };
        if node.locked {
            self.status_message = self.locale.pick("图层已锁定", "Layer is locked").to_owned();
            return;
        }
        let NodeContent::Text { spec, .. } = &node.content else {
            return;
        };
        self.active_layer = id;
        self.selected_layers.clear();
        self.selected_layers.insert(id);
        let preview_tiles = rasterize_text_layer_to_tiles(spec, self.canvas_w, self.canvas_h);
        let mut session = TextEditSession::new(id, spec.clone(), created_new, preview_tiles);
        if select_all {
            session.anchor = 0;
            session.caret = session.working_spec.text.len();
        } else if let Some(pt) = click_doc {
            let (disp_spec, _, _, layout) = session.display_layout();
            let idx = text_hit_test_byte_index(&disp_spec, &layout, pt);
            session.anchor = idx;
            session.caret = idx;
        }
        if !created_new {
            self.text_edit_created_commit = None;
        }
        self.text_edit = Some(session);
        self.tool = ActiveTool::Text;
        self.committed_dirty = true;
        self.status_message = self
            .locale
            .pick(
                "画布文字编辑中 (Esc / Ctrl+Enter 完成)",
                "Editing text on canvas (Esc / Ctrl+Enter to finish)",
            )
            .to_owned();
    }

    fn begin_or_hit_text_at(&mut self, dx: f32, dy: f32, timestamp_ms: f64) {
        if let Some((hit_id, _)) = self.find_text_layer_at_doc(dx, dy) {
            self.begin_text_edit(hit_id, false, false, Some([dx, dy]));
            if let Some(te) = &mut self.text_edit {
                te.last_click_ms = timestamp_ms;
                te.last_click_pos = [dx, dy];
                te.click_streak = 1;
                te.active_drag = Some(TextEditDrag::SelectChars);
            }
            self.drawing_active = true;
            return;
        }
        if let Some(new_id) = self.stamp_text_at(dx, dy) {
            self.text_edit_created_commit = self.router.store().head_commit_id("main").ok();
            self.begin_text_edit(new_id, true, true, None);
        }
    }

    fn remove_empty_created_text_layer(&mut self, layer_id: NodeId) {
        let head = self.router.store().head_commit_id("main").ok();
        if self.text_edit_created_commit.is_some() && head == self.text_edit_created_commit {
            let _ = self.router.store_mut().undo("main");
        } else {
            let _ = self.router.store_mut().commit(
                "main",
                self.locale
                    .pick("清理空文字图层", "Remove Empty Text Layer"),
                AuthorKind::Human,
                KernelCommand::MutateSceneTree(TreeOp::DeleteNode { node_id: layer_id }),
            );
        }
        self.text_edit_created_commit = None;
        self.reconcile_layer_selection_with_store();
        self.refresh_layer_thumbnails();
        self.refresh_navigator_thumbnail();
    }

    fn commit_text_edit(&mut self) {
        let Some(te) = self.text_edit.take() else {
            return;
        };
        let created_commit = self.text_edit_created_commit.take();
        self.committed_dirty = true;
        if te.created_new && te.working_spec.text.trim().is_empty() {
            self.text_edit_created_commit = created_commit;
            self.remove_empty_created_text_layer(te.layer_id);
            return;
        }
        if te.working_spec != te.original_spec {
            self.text_tool_content = te.working_spec.text.clone();
            self.text_tool_size = te.working_spec.font_size;
            self.update_text_layer(te.layer_id, te.working_spec);
        }
        self.status_message = self
            .locale
            .pick("已完成文字编辑", "Finished text editing")
            .to_owned();
    }

    fn cancel_text_edit(&mut self) {
        let Some(te) = self.text_edit.take() else {
            return;
        };
        let created_commit = self.text_edit_created_commit.take();
        self.committed_dirty = true;
        if te.created_new && te.working_spec.text.trim().is_empty() {
            self.text_edit_created_commit = created_commit;
            self.remove_empty_created_text_layer(te.layer_id);
        }
        self.status_message = self
            .locale
            .pick("已取消文字编辑", "Canceled text editing")
            .to_owned();
    }

    fn doc_focus_seq_leader(snap: &DocumentSnapshot) -> Option<NodeId> {
        snap.nodes
            .iter()
            .filter_map(|(id, node)| match &node.content {
                NodeContent::Ruler(spec) if spec.focus_seq > 0 => Some((*id, spec.focus_seq)),
                _ => None,
            })
            .max_by_key(|(_, seq)| *seq)
            .map(|(id, _)| id)
    }

    fn next_ruler_focus_seq(snap: &DocumentSnapshot) -> u64 {
        snap.nodes
            .values()
            .filter_map(|node| match &node.content {
                NodeContent::Ruler(spec) => Some(spec.focus_seq),
                _ => None,
            })
            .max()
            .unwrap_or(0)
            .saturating_add(1)
            .max(1)
    }

    fn add_ruler_layer(&mut self, kind: RulerLayerKind) {
        let cw = self.canvas_w as f32;
        let ch = self.canvas_h as f32;
        let (existing_count, next_seq) =
            self.router
                .store()
                .snapshot("main")
                .map_or((0usize, 1u64), |s| {
                    let count = s
                        .nodes
                        .values()
                        .filter(|n| matches!(n.content, NodeContent::Ruler(_)))
                        .count();
                    (count, Self::next_ruler_focus_seq(&s))
                });
        let raw_stagger = (existing_count % 4) as f32 * 28.0;
        let stagger_x = raw_stagger.min(cw * 0.20);
        let stagger_y = raw_stagger.min(ch * 0.20);
        let spec = RulerLayerSpec {
            kind,
            origin: [cw * 0.5 + stagger_x, ch * 0.5 + stagger_y],
            radii: [cw * 0.30, ch * 0.20],
            vp_a: [cw * 0.15 + stagger_x, ch * 0.35 + stagger_y],
            vp_b: [cw * 0.85 - stagger_x, ch * 0.35 + stagger_y],
            vp_c: [cw * 0.50 + stagger_x, ch * 1.35],
            focus_seq: next_seq,
            ..RulerLayerSpec::default()
        };
        let id = self.router.store_mut().alloc_node_id();
        let kind_name = match kind {
            RulerLayerKind::Parallel => self.locale.pick("平行尺", "Parallel"),
            RulerLayerKind::Ellipse => self.locale.pick("椭圆尺", "Ellipse"),
            RulerLayerKind::Concentric => self.locale.pick("同心圆尺", "Concentric"),
            RulerLayerKind::Radial => self.locale.pick("放射线尺", "Radial"),
            RulerLayerKind::Perspective1P => self.locale.pick("一点透视", "1P Perspective"),
            RulerLayerKind::Perspective2P => self.locale.pick("两点透视", "2P Perspective"),
            RulerLayerKind::Perspective3P => self.locale.pick("三点透视", "3P Perspective"),
        };
        let name = format!("{} · {kind_name}", self.locale.pick("尺规", "Ruler"));
        let prev_focus = self.focused_ruler_layer();
        if let Ok(new_head) = self.router.store_mut().commit(
            "main",
            self.locale.pick("新建尺规图层", "New Ruler Layer"),
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id,
                parent: NodeId(0),
                index: None,
                name: name.clone(),
                kind: NodeKind::Ruler(spec),
                semantic: SemanticMeta::default(),
            }),
        ) {
            self.focus_transitions.insert(new_head, (prev_focus, None));
            self.active_layer = id;
            self.focused_ruler_layer = None;
            self.selected_layers.clear();
            self.selected_layers.insert(id);
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
            self.status_message = format!("{} {name}", self.locale.pick("新建", "Created"));
        }
    }

    fn commit_ruler_focus_only(&mut self, prev_focus: Option<NodeId>, next_id: NodeId) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(next_id) else {
            return;
        };
        let NodeContent::Ruler(existing) = &node.content else {
            return;
        };
        let mut next_spec = existing.clone();
        next_spec.focus_seq = Self::next_ruler_focus_seq(&snap);
        if let Ok(new_head) = self.router.store_mut().commit(
            "main",
            self.locale.pick("切换尺规焦点", "Focus Ruler"),
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::SetRulerSpec {
                node_id: next_id,
                spec: next_spec,
            }),
        ) {
            self.focus_transitions.insert(new_head, (prev_focus, None));
            self.focused_ruler_layer = None;
            self.committed_dirty = true;
        }
    }

    fn update_ruler_layer_with_focus(
        &mut self,
        id: NodeId,
        spec: RulerLayerSpec,
        prev_focus: Option<NodeId>,
        record_focus_transition: bool,
    ) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(id) else {
            return;
        };
        if node.locked {
            self.status_message = self.locale.pick("图层已锁定", "Layer is locked").to_owned();
            return;
        }
        if matches!(&node.content, NodeContent::Ruler(existing) if existing == &spec) {
            return;
        }
        if let Ok(new_head) = self.router.store_mut().commit(
            "main",
            self.locale.pick("更新尺规图层", "Update Ruler Layer"),
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::SetRulerSpec { node_id: id, spec }),
        ) {
            if record_focus_transition {
                self.focus_transitions.insert(new_head, (prev_focus, None));
                self.focused_ruler_layer = None;
            }
            self.committed_dirty = true;
        }
    }

    fn update_ruler_layer(&mut self, id: NodeId, spec: RulerLayerSpec) {
        let prev_focus = self.focused_ruler_layer();
        self.update_ruler_layer_with_focus(id, spec, prev_focus, false);
    }

    fn snap_point_with_active_rulers(&self, pt: [f32; 2]) -> [f32; 2] {
        if let Ok(snap) = self.router.store().snapshot("main") {
            let mut entries = Vec::new();
            self.collect_visible_ruler_entries(&snap, snap.root_id, true, &mut entries);
            if let Some(fid) = self.effective_focused_ruler_id_from_entries(&entries) {
                if let Some((_, vis, _, spec)) = entries.iter().find(|(id, _, _, _)| *id == fid) {
                    if *vis && spec.snap_enabled {
                        return snap_stroke_point_to_ruler_layer(spec, self.stroke_start_doc, pt);
                    }
                }
            }
            if let Some((_, _, _, spec)) = entries
                .iter()
                .find(|(_, vis, _, spec)| *vis && spec.snap_enabled)
            {
                return snap_stroke_point_to_ruler_layer(spec, self.stroke_start_doc, pt);
            }
        }
        snap_stroke_point(pt, self.stroke_start_doc, &self.ruler)
    }

    /// Initializes desktop session preferences and checks for crash/autosave recovery.
    pub fn init_desktop_session(&mut self) {
        self.init_desktop_session_with_options(false);
    }

    /// Initializes desktop session preferences with startup UI options.
    pub fn init_desktop_session_with_options(&mut self, has_initial_file: bool) {
        let prefs = StudioPreferences::load();
        let auto_open = std::env::var_os("SAIER_DISABLE_PREFS").is_none();
        self.apply_loaded_preferences(prefs, has_initial_file, auto_open);
        self.prefs_loaded = true;
        if auto_open {
            self.init_sync_library_on_startup();
            self.hydrate_recent_thumbnails();
        }
    }

    /// Applies pre-loaded preferences to this controller (testable without touching user config files).
    pub fn apply_loaded_preferences(
        &mut self,
        prefs: StudioPreferences,
        has_initial_file: bool,
        auto_open_startup_ui: bool,
    ) {
        if let Some(dev_id) = prefs
            .device_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            self.device_id = dev_id.to_owned();
            self.lww_clock.set_device_id(dev_id);
        }
        self.sync_library_dir = prefs
            .sync_library_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        self.library_migrated = prefs.library_migrated;
        self.theme_pinned = prefs.theme_id.is_some();
        self.window_geometry = prefs.window_geometry.clone();
        self.left_dock_width = prefs
            .left_dock_width
            .filter(|w| w.is_finite())
            .map(|w| w.clamp(224.0, 340.0));
        self.right_dock_width = prefs
            .right_dock_width
            .filter(|w| w.is_finite())
            .map(|w| w.clamp(248.0, 360.0));
        if let Some(loc) = prefs.locale {
            self.locale = loc;
        }
        if let Some(theme_id) = &prefs.theme_id {
            if self.themes.select(theme_id) {
                self.dark_theme = self.themes.active().is_dark;
            }
        }
        if let Some(preset) = prefs.keymap_preset {
            self.keymap = KeymapRegistry::from_preset(preset);
        }
        if !prefs.keymap_overrides.is_empty() {
            self.keymap.apply_overrides(&prefs.keymap_overrides);
        }
        if !prefs.user_swatches.is_empty() {
            self.user_swatches = prefs.user_swatches.clone();
        }
        self.recent_artworks = prefs.resolved_recent_artworks();
        self.sort_and_trim_recent_artworks();
        self.sync_recent_files_from_artworks();
        self.onboarding_completed = prefs.onboarding_completed;
        self.show_welcome_on_startup = prefs.show_welcome_on_startup;
        self.show_left_dock = prefs.show_left_dock;
        self.show_right_dock = prefs.show_right_dock;
        self.auto_check_updates = prefs.auto_check_updates;
        self.skipped_update_version = prefs.skipped_update_version;
        let sanitized_curve = prefs.pressure_curve.sanitized();
        self.pressure_curve_lut = sanitized_curve.build_lut();
        self.global_pressure_curve = sanitized_curve;
        self.pen_button_1 = prefs.pen_button_1;
        self.pen_button_2 = prefs.pen_button_2;
        self.stylus_backend = prefs.stylus_backend;
        self.stylus_runtime_info = StylusRuntimeInfo::for_current_platform(self.stylus_backend);
        crate::stylus_backend::apply_sdl_stylus_hints(self.stylus_backend);
        self.workspace_layout = prefs.workspace_layout;
        self.blender_custom_path = prefs
            .blender_executable_path
            .map(|p| p.trim().to_owned())
            .filter(|p| !p.is_empty());
        if self.blender_custom_path.is_some() {
            self.blender_install =
                blender_runtime::detect_blender_fast(self.blender_custom_path.as_deref());
        }

        if std::env::var_os("SAIER_DISABLE_PREFS").is_none() {
            self.autosave_available_path =
                claim_orphaned_recovery_path(&self.autosave_session_path);
            self.pending_crash_report = detect_unseen_crash_in_dir(&crashes_dir());
            if self.prefs_loaded {
                self.hydrate_recent_thumbnails();
            }
        }
        if auto_open_startup_ui && !has_initial_file {
            if !self.onboarding_completed {
                self.onboarding_step = 0;
                self.active_popover = ActivePopover::Onboarding;
            } else if self.show_welcome_on_startup {
                self.active_popover = ActivePopover::Welcome;
            }
        }
    }

    fn build_studio_preferences(&self) -> StudioPreferences {
        StudioPreferences {
            locale: Some(self.locale),
            theme_id: self.theme_pinned.then(|| self.themes.active().id.clone()),
            keymap_preset: Some(self.keymap.preset()),
            keymap_overrides: self.keymap.export_overrides(),
            user_swatches: self.user_swatches.clone(),
            recent_files: self.recent_files.clone(),
            recent_artworks: self.recent_artworks.clone(),
            onboarding_completed: self.onboarding_completed,
            show_welcome_on_startup: self.show_welcome_on_startup,
            show_left_dock: self.show_left_dock,
            show_right_dock: self.show_right_dock,
            auto_check_updates: self.auto_check_updates,
            skipped_update_version: self.skipped_update_version.clone(),
            pressure_curve: self.global_pressure_curve.clone(),
            pen_button_1: self.pen_button_1,
            pen_button_2: self.pen_button_2,
            stylus_backend: self.stylus_backend,
            workspace_layout: self.workspace_layout.clone(),
            window_geometry: self.window_geometry.clone(),
            left_dock_width: self.left_dock_width,
            right_dock_width: self.right_dock_width,
            blender_executable_path: self.blender_custom_path.clone(),
            device_id: Some(self.device_id.clone()),
            sync_library_dir: self
                .sync_library_dir
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
            library_migrated: self.library_migrated,
        }
    }

    /// Persists user preferences (locale, theme, keymap, swatches, recent artworks, onboarding, dock visibility, updates).
    pub fn save_user_preferences(&self) {
        self.build_studio_preferences().save();
    }

    fn short_device_id(&self) -> &str {
        let trimmed = self
            .device_id
            .strip_prefix("dev-")
            .unwrap_or(&self.device_id);
        &trimmed[..trimmed.len().min(6)]
    }

    fn record_brush_preset_in_library(
        &mut self,
        preset: &BrushPreset,
        stamp: crate::sync_library::LwwStamp,
    ) {
        let tip = self.custom_tips.get(&preset.tip_id).cloned();
        let icon_b64 = preset
            .icon
            .as_deref()
            .filter(|id| id.starts_with("custom:"))
            .and_then(|id| self.custom_brush_icons.get(id))
            .and_then(|asset| encode_icon_rgba_to_base64(asset.width, asset.height, &asset.rgba));
        self.library_state.record_brush_upsert(
            stamp,
            preset.clone(),
            tip,
            preset.icon.clone(),
            icon_b64,
        );
    }

    fn record_keymap_in_library(&mut self) {
        let stamp = self.lww_clock.tick();
        self.library_state.record_keymap(
            stamp,
            self.keymap.preset(),
            self.keymap.export_overrides(),
        );
    }

    fn record_stylus_in_library(&mut self) {
        let stamp = self.lww_clock.tick();
        self.library_state.record_stylus(
            stamp,
            self.global_pressure_curve.clone(),
            self.pen_button_1,
            self.pen_button_2,
        );
    }

    fn publish_domain_on_state(
        device_id: &str,
        dir: &Path,
        state: &mut ArtistLibraryState,
        clock: &mut LwwClock,
        domain: SyncDomain,
        edited_key: Option<&str>,
        local_edit_made: bool,
    ) -> std::io::Result<()> {
        match domain {
            SyncDomain::Brushes => publish_device_brushes(dir, device_id, state, clock, edited_key),
            SyncDomain::Swatches => {
                publish_device_swatches(dir, device_id, state, clock, edited_key)
            }
            SyncDomain::Keymap => {
                publish_device_keymap(dir, device_id, state, clock, local_edit_made)
            }
            SyncDomain::Stylus => {
                publish_device_stylus(dir, device_id, state, clock, local_edit_made)
            }
        }
    }

    fn persist_sync_domain(&mut self, domain: SyncDomain, edited_key: Option<&str>) {
        let prefs_enabled = self.prefs_loaded && std::env::var_os("SAIER_DISABLE_PREFS").is_none();
        let mut local_ok = true;
        let mut local_err_msg = None;
        if prefs_enabled {
            let local_dir = default_local_library_dir();
            if let Err(err) = Self::publish_domain_on_state(
                &self.device_id,
                &local_dir,
                &mut self.library_state,
                &mut self.lww_clock,
                domain,
                edited_key,
                true,
            ) {
                local_ok = false;
                local_err_msg = Some(err.to_string());
            }
        }
        if let Some(ref sync_dir) = self.sync_library_dir.clone() {
            match Self::publish_domain_on_state(
                &self.device_id,
                sync_dir,
                &mut self.library_state,
                &mut self.lww_clock,
                domain,
                edited_key,
                true,
            ) {
                Ok(()) => {
                    self.pending_sync_domains[domain as usize] = false;
                    self.apply_library_state_to_controller();
                    self.sync_library_status = if local_ok {
                        self.locale
                            .pick(
                                "已保存本地变更至同步目录",
                                "Local changes saved to sync folder",
                            )
                            .to_owned()
                    } else {
                        format!(
                            "{}: {}",
                            self.locale.pick(
                                "同步目录已保存，本地镜像写入失败",
                                "Saved to sync folder; local mirror failed"
                            ),
                            local_err_msg.as_deref().unwrap_or("")
                        )
                    };
                }
                Err(err) => {
                    self.pending_sync_domains[domain as usize] = true;
                    self.sync_library_status = if local_ok {
                        format!(
                            "{}: {err}",
                            self.locale.pick(
                                "同步目录写入失败（已保留本地副本）",
                                "Sync folder write failed (kept locally)"
                            )
                        )
                    } else {
                        format!(
                            "{}: sync={err}; local={}",
                            self.locale.pick(
                                "本地与同步目录写入均失败",
                                "Both local and sync library writes failed"
                            ),
                            local_err_msg.as_deref().unwrap_or("")
                        )
                    };
                }
            }
        } else if !local_ok {
            self.sync_library_status = format!(
                "{}: {}",
                self.locale
                    .pick("本地资源库写入失败", "Local library write failed"),
                local_err_msg.as_deref().unwrap_or("")
            );
        }
    }

    fn apply_library_state_to_controller(&mut self) {
        if !self.library_state.brushes.is_empty() {
            let mut presets = Vec::new();
            for entry in self.library_state.active_brushes() {
                if let Some(ref preset) = entry.preset {
                    presets.push(preset.clone());
                }
                if let Some(ref tip) = entry.tip {
                    self.custom_tips.insert(tip.id.clone(), tip.clone());
                }
                if let (Some(ref icon_id), Some(ref b64)) = (&entry.icon_id, &entry.icon_png_base64)
                {
                    if !self.custom_brush_icons.contains_key(icon_id) {
                        if let Some((w, h, rgba)) = decode_icon_base64_to_rgba(b64) {
                            self.custom_brush_icons.insert(
                                icon_id.clone(),
                                CustomBrushIconAsset {
                                    id: icon_id.clone(),
                                    width: w,
                                    height: h,
                                    rgba,
                                },
                            );
                            self.brush_icons_revision = self.brush_icons_revision.wrapping_add(1);
                        }
                    }
                }
            }
            self.custom_presets = presets;
            if let Some(ref active_id) = self.active_custom_preset_id {
                if !self.custom_presets.iter().any(|p| p.id == *active_id) {
                    self.active_custom_preset_id = None;
                }
            }
        }

        if !self.library_state.swatches.is_empty() {
            self.user_swatches = self.library_state.active_swatches();
        }

        if let Some(ref km) = self.library_state.keymap {
            let mut next_keymap = KeymapRegistry::from_preset(km.preset);
            next_keymap.apply_overrides(&km.overrides);
            self.keymap = next_keymap;
        }

        if let Some(ref st) = self.library_state.stylus {
            let sanitized = st.pressure_curve.sanitized();
            self.pressure_curve_lut = sanitized.build_lut();
            self.global_pressure_curve = sanitized;
            self.pen_button_1 = st.pen_button_1;
            self.pen_button_2 = st.pen_button_2;
        }
    }

    fn init_sync_library_on_startup(&mut self) {
        let local_dir = default_local_library_dir();
        let _ = load_and_merge_library_dir(
            &local_dir,
            &mut self.library_state,
            Some(&mut self.lww_clock),
        );
        if let Some(ref sync_dir) = self.sync_library_dir.clone() {
            let report = load_and_merge_library_dir(
                sync_dir,
                &mut self.library_state,
                Some(&mut self.lww_clock),
            );
            self.last_library_dir_fingerprint = Some(report.directory_fingerprint);
            if report.files_read > 0 {
                self.sync_library_status = self
                    .locale
                    .pick(
                        "已从同步目录刷新资源库",
                        "Library refreshed from sync folder",
                    )
                    .to_owned();
            }
        }

        if !self.library_migrated {
            let mut seeded_any = false;
            if self.library_state.swatches.is_empty() && !self.user_swatches.is_empty() {
                for c in self.user_swatches.clone() {
                    let stamp = self.lww_clock.tick();
                    self.library_state.record_swatch_upsert(c, stamp);
                }
                seeded_any = true;
            }
            if self.library_state.keymap.is_none()
                && (self.keymap.preset() != KeymapPreset::default()
                    || !self.keymap.export_overrides().is_empty())
            {
                self.record_keymap_in_library();
                seeded_any = true;
            }
            if self.library_state.stylus.is_none()
                && (self.global_pressure_curve != GlobalPressureCurve::default()
                    || self.pen_button_1 != PenButtonAction::Eyedropper
                    || self.pen_button_2 != PenButtonAction::PanCanvas)
            {
                self.record_stylus_in_library();
                seeded_any = true;
            }
            self.library_migrated = true;
            if seeded_any {
                for d in [SyncDomain::Swatches, SyncDomain::Keymap, SyncDomain::Stylus] {
                    let _ = Self::publish_domain_on_state(
                        &self.device_id,
                        &local_dir,
                        &mut self.library_state,
                        &mut self.lww_clock,
                        d,
                        None,
                        false,
                    );
                }
            }
            let _ = self.build_studio_preferences().save_checked();
        } else {
            let _ = self.build_studio_preferences().save_checked();
        }

        self.apply_library_state_to_controller();
    }

    fn set_sync_library_dir_with_persist(
        &mut self,
        next_dir: Option<PathBuf>,
        persist_prefs: bool,
    ) {
        let loc = self.locale;
        let prefs_enabled =
            persist_prefs && self.prefs_loaded && std::env::var_os("SAIER_DISABLE_PREFS").is_none();

        let Some(dir) = next_dir.filter(|p| !p.as_os_str().is_empty()) else {
            if prefs_enabled {
                let local_dir = default_local_library_dir();
                for d in SyncDomain::ALL {
                    let _ = Self::publish_domain_on_state(
                        &self.device_id,
                        &local_dir,
                        &mut self.library_state,
                        &mut self.lww_clock,
                        d,
                        None,
                        false,
                    );
                }
            }
            let prev_dir = self.sync_library_dir.take();
            self.last_library_dir_fingerprint = None;
            self.pending_sync_domains = [false; 4];
            if prefs_enabled {
                if let Err(err) = self.build_studio_preferences().save_checked() {
                    self.sync_library_dir = prev_dir;
                    self.sync_library_status = format!(
                        "{}: {err}",
                        loc.pick("保存设置失败", "Failed saving settings")
                    );
                    return;
                }
            }
            self.sync_library_status = loc
                .pick("已切换回本地默认资源库", "Using local default library")
                .to_owned();
            self.status_message = self.sync_library_status.clone();
            return;
        };

        if dir.is_file() {
            self.sync_library_status = loc
                .pick(
                    "同步目录不能是现有文件",
                    "Sync library path must be a folder",
                )
                .to_owned();
            self.status_message = self.sync_library_status.clone();
            return;
        }

        let Ok(canonical_dir) = resolve_canonical_project_path(&dir) else {
            self.sync_library_status = loc
                .pick("无效的同步目录路径", "Invalid sync library path")
                .to_owned();
            self.status_message = self.sync_library_status.clone();
            return;
        };
        let canonical_autosave_dir = resolve_canonical_project_path(&self.effective_autosave_dir())
            .unwrap_or_else(|_| self.effective_autosave_dir());
        let canonical_legacy_autosave = resolve_canonical_project_path(&autosave_project_path())
            .unwrap_or_else(|_| autosave_project_path());
        if canonical_dir == canonical_autosave_dir
            || canonical_dir.starts_with(&canonical_autosave_dir)
            || canonical_dir == canonical_legacy_autosave
        {
            self.sync_library_status = loc
                .pick(
                    "同步目录不能指向内部自动恢复目录",
                    "Sync library cannot point inside internal autosave directory",
                )
                .to_owned();
            self.status_message = self.sync_library_status.clone();
            return;
        }

        if let Err(err) = std::fs::create_dir_all(&dir) {
            self.sync_library_status = format!(
                "{}: {err}",
                loc.pick("无法创建同步目录", "Cannot create sync folder")
            );
            self.status_message = self.sync_library_status.clone();
            return;
        }

        // Non-destructive merge with any existing remote replicas in `dir`. Do not stamp
        // defaults when remote `.icloud` stubs or unreadable/unsupported files are present.
        let mut staged_state = self.library_state.clone();
        let mut staged_clock = self.lww_clock.clone();
        let report = load_and_merge_library_dir(&dir, &mut staged_state, Some(&mut staged_clock));
        if report.pending_icloud_files == 0
            && staged_state.keymap.is_none()
            && (self.keymap.preset() != KeymapPreset::default()
                || !self.keymap.export_overrides().is_empty())
        {
            let stamp = staged_clock.tick();
            staged_state.record_keymap(stamp, self.keymap.preset(), self.keymap.export_overrides());
        }
        if report.pending_icloud_files == 0
            && staged_state.stylus.is_none()
            && (self.global_pressure_curve != GlobalPressureCurve::default()
                || self.pen_button_1 != PenButtonAction::Eyedropper
                || self.pen_button_2 != PenButtonAction::PanCanvas)
        {
            let stamp = staged_clock.tick();
            staged_state.record_stylus(
                stamp,
                self.global_pressure_curve.clone(),
                self.pen_button_1,
                self.pen_button_2,
            );
        }

        let prev_state = std::mem::replace(&mut self.library_state, staged_state);
        let prev_clock = std::mem::replace(&mut self.lww_clock, staged_clock);
        let prev_dir = self.sync_library_dir.clone();

        let mut skipped_schema_domains = 0usize;
        for d in SyncDomain::ALL {
            match Self::publish_domain_on_state(
                &self.device_id,
                &dir,
                &mut self.library_state,
                &mut self.lww_clock,
                d,
                None,
                false,
            ) {
                Ok(()) => {
                    self.pending_sync_domains[d as usize] = false;
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    // Same-device evicted `.icloud` stub pending hydration: queue retry without clobbering.
                    self.pending_sync_domains[d as usize] = true;
                    skipped_schema_domains += 1;
                }
                Err(err) if err.kind() == std::io::ErrorKind::InvalidData => {
                    // Existing file has unsupported schema or is corrupt; preserve on disk rather than clobbering.
                    skipped_schema_domains += 1;
                }
                Err(err) => {
                    self.library_state = prev_state;
                    self.lww_clock = prev_clock;
                    self.sync_library_status = format!(
                        "{}: {err}",
                        loc.pick("写入同步目录失败", "Failed writing sync folder")
                    );
                    self.status_message = self.sync_library_status.clone();
                    return;
                }
            }
        }

        self.sync_library_dir = Some(dir.clone());
        if prefs_enabled {
            if let Err(err) = self.build_studio_preferences().save_checked() {
                self.sync_library_dir = prev_dir;
                self.library_state = prev_state;
                self.lww_clock = prev_clock;
                self.sync_library_status = format!(
                    "{}: {err}",
                    loc.pick("保存设置失败", "Failed saving settings")
                );
                self.status_message = self.sync_library_status.clone();
                return;
            }
            let local_dir = default_local_library_dir();
            for d in SyncDomain::ALL {
                let _ = Self::publish_domain_on_state(
                    &self.device_id,
                    &local_dir,
                    &mut self.library_state,
                    &mut self.lww_clock,
                    d,
                    None,
                    false,
                );
            }
        }

        self.apply_library_state_to_controller();
        self.last_library_dir_fingerprint = if report.pending_icloud_files == 0 {
            Some(library_dir_fast_fingerprint(&dir))
        } else {
            None
        };
        self.sync_library_status = if report.pending_icloud_files > 0 {
            format!(
                "{} ({} iCloud): {}",
                loc.pick(
                    "同步目录已连接，等待云端副本下载",
                    "Sync folder linked; waiting for iCloud stubs"
                ),
                report.pending_icloud_files,
                dir.display()
            )
        } else if skipped_schema_domains > 0 {
            format!(
                "{} ({}): {}",
                loc.pick(
                    "同步目录已启用，已跳过更高版本副本",
                    "Sync folder ready; preserved newer-schema files"
                ),
                skipped_schema_domains,
                dir.display()
            )
        } else {
            format!(
                "{}: {}",
                loc.pick("已启用同步目录", "Sync library folder ready"),
                dir.display()
            )
        };
        self.status_message = self.sync_library_status.clone();
    }

    /// Checks the active sync library folder (or local mirror) for external replica updates and
    /// merges them deterministically, returning `true` when in-memory assets changed.
    pub fn refresh_sync_library_if_changed(&mut self, force: bool) -> bool {
        let target_dir = if let Some(ref dir) = self.sync_library_dir {
            dir.clone()
        } else if self.prefs_loaded && std::env::var_os("SAIER_DISABLE_PREFS").is_none() {
            default_local_library_dir()
        } else {
            return false;
        };

        let has_pending = self.sync_library_dir.as_ref() == Some(&target_dir)
            && self.pending_sync_domains.iter().any(|&p| p);
        let fast_fp = library_dir_fast_fingerprint(&target_dir);
        if !force && !has_pending && self.last_library_dir_fingerprint == Some(fast_fp) {
            return false;
        }

        let report = load_and_merge_library_dir(
            &target_dir,
            &mut self.library_state,
            Some(&mut self.lww_clock),
        );
        self.last_library_dir_fingerprint = if report.pending_icloud_files == 0 {
            Some(report.directory_fingerprint)
        } else {
            None
        };

        let mut flushed_pending = false;
        let should_flush_sync =
            self.sync_library_dir.as_ref() == Some(&target_dir) && (has_pending || force);
        if should_flush_sync {
            for d in SyncDomain::ALL {
                let domain_has_data = match d {
                    SyncDomain::Brushes => !self.library_state.brushes.is_empty(),
                    SyncDomain::Swatches => !self.library_state.swatches.is_empty(),
                    SyncDomain::Keymap => self.library_state.keymap.is_some(),
                    SyncDomain::Stylus => self.library_state.stylus.is_some(),
                };
                if (self.pending_sync_domains[d as usize] || (force && domain_has_data))
                    && Self::publish_domain_on_state(
                        &self.device_id,
                        &target_dir,
                        &mut self.library_state,
                        &mut self.lww_clock,
                        d,
                        None,
                        false,
                    )
                    .is_ok()
                {
                    let was_pending = self.pending_sync_domains[d as usize];
                    self.pending_sync_domains[d as usize] = false;
                    if was_pending {
                        flushed_pending = true;
                    }
                }
            }
            if flushed_pending {
                self.last_library_dir_fingerprint = if report.pending_icloud_files == 0 {
                    Some(library_dir_fast_fingerprint(&target_dir))
                } else {
                    None
                };
            }
        }

        if report.changed {
            self.apply_library_state_to_controller();
            if self.prefs_loaded && std::env::var_os("SAIER_DISABLE_PREFS").is_none() {
                let local_dir = default_local_library_dir();
                if local_dir != target_dir {
                    for d in SyncDomain::ALL {
                        let _ = Self::publish_domain_on_state(
                            &self.device_id,
                            &local_dir,
                            &mut self.library_state,
                            &mut self.lww_clock,
                            d,
                            None,
                            false,
                        );
                    }
                }
            }
            self.sync_library_status = self
                .locale
                .pick(
                    "已从同步目录刷新资源库",
                    "Library refreshed from sync folder",
                )
                .to_owned();
            if force {
                self.status_message = self.sync_library_status.clone();
            }
            true
        } else if flushed_pending {
            self.sync_library_status = self
                .locale
                .pick(
                    "已将待同步变更上传至同步目录",
                    "Pending local library changes saved to sync folder",
                )
                .to_owned();
            if force {
                self.status_message = self.sync_library_status.clone();
            }
            true
        } else {
            if force {
                self.sync_library_status = if self.pending_sync_domains.iter().any(|&p| p) {
                    self.locale
                        .pick(
                            "存在待写入同步目录的本地变更，将继续重试",
                            "Pending local library writes remain queued for sync folder",
                        )
                        .to_owned()
                } else if !report.warnings.is_empty() || report.pending_icloud_files > 0 {
                    self.locale
                        .pick(
                            "部分远端文件暂不可读或仍在下载，已保留本地状态",
                            "Some remote files pending/skipped; local library kept",
                        )
                        .to_owned()
                } else {
                    self.locale
                        .pick("资源库已是最新状态", "Library is up to date")
                        .to_owned()
                };
                self.status_message = self.sync_library_status.clone();
            }
            false
        }
    }

    #[must_use]
    pub fn window_geometry_pref(&self) -> Option<WindowGeometryPrefs> {
        self.window_geometry.clone()
    }

    pub fn set_window_geometry_pref(&mut self, geom: WindowGeometryPrefs) {
        self.window_geometry = Some(geom);
    }

    #[must_use]
    pub const fn left_dock_width_pref(&self) -> Option<f32> {
        self.left_dock_width
    }

    #[must_use]
    pub const fn right_dock_width_pref(&self) -> Option<f32> {
        self.right_dock_width
    }

    pub fn update_dock_widths(&mut self, left: Option<f32>, right: Option<f32>) -> bool {
        let mut changed = false;
        if let Some(w) = left.filter(|v| v.is_finite()) {
            let clamped = w.clamp(224.0, 340.0);
            if self
                .left_dock_width
                .is_none_or(|prev| (prev - clamped).abs() >= 1.0)
            {
                self.left_dock_width = Some(clamped);
                changed = true;
            }
        }
        if let Some(w) = right.filter(|v| v.is_finite()) {
            let clamped = w.clamp(248.0, 360.0);
            if self
                .right_dock_width
                .is_none_or(|prev| (prev - clamped).abs() >= 1.0)
            {
                self.right_dock_width = Some(clamped);
                changed = true;
            }
        }
        changed
    }

    /// Returns `true` if the user pinned an explicit theme instead of following the OS appearance.
    #[must_use]
    pub const fn is_theme_pinned(&self) -> bool {
        self.theme_pinned
    }

    /// Switches to automatic OS appearance tracking and applies the current OS light/dark state.
    pub fn set_theme_follow_system(&mut self, prefers_light: bool) -> bool {
        self.theme_pinned = false;
        let target_id = if prefers_light {
            "saier_light"
        } else {
            "saier_dark"
        };
        let mut changed = true;
        if self.themes.active().id != target_id && self.themes.select(target_id) {
            self.dark_theme = self.themes.active().is_dark;
            changed = true;
        }
        self.status_message = self
            .locale
            .pick("外观: 跟随系统", "Appearance: Follow System")
            .to_owned();
        self.save_user_preferences_if_loaded();
        changed
    }

    /// Applies the OS light/dark theme automatically when the user has not explicitly pinned a theme.
    pub fn apply_system_theme_if_auto(&mut self, prefers_light: bool) -> bool {
        if self.theme_pinned {
            return false;
        }
        let target_id = if prefers_light {
            "saier_light"
        } else {
            "saier_dark"
        };
        if self.themes.active().id == target_id {
            return false;
        }
        if self.themes.select(target_id) {
            self.dark_theme = self.themes.active().is_dark;
            true
        } else {
            false
        }
    }

    fn save_user_preferences_if_loaded(&mut self) {
        if self.prefs_loaded {
            if let Err(err) = self.build_studio_preferences().save_checked() {
                self.status_message = format!(
                    "{}: {err}",
                    self.locale
                        .pick("保存偏好设置失败", "Failed saving preferences")
                );
            }
        }
    }

    /// Returns `true` if the active document has commits beyond the last saved state.
    #[must_use]
    pub fn has_unsaved_changes(&self) -> bool {
        self.router.store().head_commit_id("main").ok() != self.last_saved_commit_id
    }

    /// Returns `true` if the active document or any inactive tab has unsaved commits.
    #[must_use]
    pub fn has_any_unsaved_changes(&self) -> bool {
        if self.has_unsaved_changes() {
            return true;
        }
        self.tabs.iter().enumerate().any(|(idx, tab)| {
            idx != self.active_tab_index
                && tab.store.head_commit_id("main").ok() != tab.last_saved_commit_id
        })
    }

    #[doc(hidden)]
    #[must_use]
    pub fn autosave_session_path_for_test(&self) -> &Path {
        &self.autosave_session_path
    }

    #[doc(hidden)]
    #[must_use]
    pub fn restored_recovery_path_for_test(&self) -> Option<&Path> {
        self.restored_recovery_path.as_deref()
    }

    #[doc(hidden)]
    pub fn set_autosave_available_path_for_test(&mut self, path: Option<PathBuf>) {
        self.autosave_available_path = path;
    }

    #[doc(hidden)]
    pub fn set_ready_update_for_test(&mut self, installer_path: PathBuf) {
        self.update_state = UpdateState::ReadyToInstall {
            info: crate::updater::UpdateInfo {
                current_version: "0.1.0".to_owned(),
                latest_version: "0.2.0".to_owned(),
                tag: "studio-v0.2.0".to_owned(),
                published_at: "2026-12-10T00:00:00Z".to_owned(),
                release_url: "https://github.com/YunYouJun/saier/releases".to_owned(),
                homepage: "https://www.yunle.fun/apps/saier".to_owned(),
                asset: None,
            },
            installer_path,
        };
    }

    #[doc(hidden)]
    pub fn set_autosave_dir_for_test(&mut self, dir: PathBuf) {
        self.custom_autosave_dir = Some(dir.clone());
        self.autosave_session_path = next_autosave_session_path_in_dir(&dir);
        for tab in &mut self.tabs {
            tab.autosave_session_path = next_autosave_session_path_in_dir(&dir);
        }
    }

    fn effective_autosave_dir(&self) -> PathBuf {
        self.custom_autosave_dir
            .clone()
            .unwrap_or_else(autosave_dir)
    }

    /// Returns `true` once a quit request has been approved by the user (or no unsaved edits).
    #[must_use]
    pub const fn should_quit(&self) -> bool {
        self.quit_approved
    }

    /// Writes background recovery snapshots for all tabs (active + inactive) that have
    /// uncommitted edits since their last autosave.
    pub fn autosave_if_dirty(&mut self) {
        if !self.drawing_active {
            let head = self.router.store().head_commit_id("main").ok();
            if head != self.last_saved_commit_id
                && head != self.last_autosave_commit_id
                && write_autosave_snapshot(
                    &self.autosave_session_path,
                    self.router.store(),
                    &self.timelapse,
                    &self.trajectory,
                )
            {
                self.last_autosave_commit_id = head;
            }
        }
        let active_idx = self.active_tab_index;
        for (idx, tab) in self.tabs.iter_mut().enumerate() {
            if idx == active_idx {
                continue;
            }
            let head = tab.store.head_commit_id("main").ok();
            if head == tab.last_saved_commit_id || head == tab.last_autosave_commit_id {
                continue;
            }
            if write_autosave_snapshot(
                &tab.autosave_session_path,
                &tab.store,
                &tab.timelapse,
                &tab.trajectory,
            ) {
                tab.last_autosave_commit_id = head;
            }
        }
    }

    fn remove_owned_autosave_files(&mut self) {
        remove_tab_autosave_files(
            &self.autosave_session_path,
            &mut self.restored_recovery_path,
        );
        let active_idx = self.active_tab_index;
        for (idx, tab) in self.tabs.iter_mut().enumerate() {
            if idx != active_idx {
                remove_tab_autosave_files(
                    &tab.autosave_session_path,
                    &mut tab.restored_recovery_path,
                );
            }
        }
        // Preserve offered un-restored recovery snapshots from other crashed sessions; only
        // release our claim unless the user explicitly clicked DiscardAutosave.
        if let Some(p) = self.autosave_available_path.take() {
            release_claimed_recovery_path(&p);
        }
    }

    fn restore_autosave_session(&mut self, viewport_w: f32, viewport_h: f32) {
        self.clear_filter_preview();
        let loc = self.locale;
        let path = self
            .autosave_available_path
            .clone()
            .unwrap_or_else(|| self.autosave_session_path.clone());
        let Ok(db) = SaierProjectDb::open_readonly(&path) else {
            self.status_message = loc
                .pick("无法读取自动恢复文件", "Failed to read autosave recovery")
                .to_owned();
            return;
        };
        if let Ok(loaded) = db.load_store() {
            let Ok(snap) = loaded.snapshot("main") else {
                self.status_message = loc
                    .pick("无法读取自动恢复文件", "Failed to read autosave recovery")
                    .to_owned();
                return;
            };
            if !self.validate_canvas_dimensions_for_gpu(snap.canvas_size.0, snap.canvas_size.1) {
                return;
            }
            if self.has_unsaved_changes() || self.current_project_path.is_some() {
                self.new_document_tab(self.canvas_w, self.canvas_h, viewport_w, viewport_h);
            }
            let top_id = snap
                .node(snap.root_id)
                .and_then(|r| r.children.last().copied())
                .unwrap_or(NodeId(1));
            self.clear_fill_spread();
            *self.router.store_mut() = loaded;
            self.router.store_mut().add_observer(self.timelapse.clone());
            self.active_layer = top_id;
            self.selected_layers.clear();
            self.selected_layers.insert(top_id);
            self.restore_timelapse_and_trajectory(&db);
            drop(db);
            self.current_project_path = None;
            self.last_loaded_file_fingerprint = None;
            self.last_loaded_file_meta = None;
            self.external_conflict_path = None;
            self.reset_document_bridge_state();
            self.bump_document_generation();
            // Mark restored document as unsaved so quit/save prompts remind the user to save it.
            self.last_saved_commit_id = None;
            self.last_autosave_commit_id = self.router.store().head_commit_id("main").ok();
            self.sync_canvas_dimensions_from_store();
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
            self.refresh_navigator_thumbnail();
            self.autosave_available_path = None;
            if path != self.autosave_session_path {
                // Retain the recovered snapshot on disk until saved, closed, or explicitly discarded.
                self.restored_recovery_path = Some(path);
            }
            self.status_message = loc
                .pick("已恢复上次自动保存的工程", "Restored autosaved session")
                .to_owned();
        }
    }

    fn record_recent_artwork_with_preview(
        &mut self,
        path: &Path,
        preview: Option<(u32, u32, Vec<u8>, Vec<u8>)>,
    ) {
        if path == autosave_project_path()
            || path == self.autosave_session_path
            || path.starts_with(self.effective_autosave_dir().as_path())
        {
            return;
        }
        let path_str = path.display().to_string();
        let existing_pinned = self
            .recent_artworks
            .iter()
            .find(|e| recent_paths_equal(&e.path, &path_str))
            .is_some_and(|e| e.pinned);
        self.recent_artworks
            .retain(|e| !recent_paths_equal(&e.path, &path_str));

        let thumb_key = recent_thumbnail_key(&path_str);
        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let entry = RecentArtworkEntry {
            path: path_str.clone(),
            title: crate::prefs::fallback_title_from_path(&path_str),
            width: self.canvas_w,
            height: self.canvas_h,
            last_opened_unix_secs: now_secs,
            pinned: existing_pinned,
            thumbnail_key: Some(thumb_key.clone()),
        };
        self.recent_artworks.insert(0, entry);
        self.sort_and_trim_recent_artworks();
        self.sync_recent_files_from_artworks();

        if let Some((tw, th, rgba, png_bytes)) = preview {
            self.recent_thumbnails
                .insert(thumb_key.clone(), (tw, th, rgba));
            self.recent_thumbs_revision = self.recent_thumbs_revision.wrapping_add(1);
            if self.prefs_loaded && std::env::var_os("SAIER_DISABLE_PREFS").is_none() {
                let dir = recent_thumbnails_dir();
                if std::fs::create_dir_all(&dir).is_ok() {
                    let _ = std::fs::write(dir.join(format!("{thumb_key}.png")), png_bytes);
                }
            }
        }

        self.save_user_preferences_if_loaded();
    }

    fn sort_and_trim_recent_artworks(&mut self) {
        const MAX_RECENT_ARTWORKS: usize = 16;
        let mut pinned = Vec::new();
        let mut unpinned = Vec::new();
        for entry in self.recent_artworks.drain(..) {
            if entry.pinned {
                pinned.push(entry);
            } else {
                unpinned.push(entry);
            }
        }
        let max_unpinned = MAX_RECENT_ARTWORKS.saturating_sub(pinned.len());
        unpinned.truncate(max_unpinned);
        self.recent_artworks = pinned;
        self.recent_artworks.extend(unpinned);
    }

    fn sync_recent_files_from_artworks(&mut self) {
        self.recent_files = self
            .recent_artworks
            .iter()
            .take(10)
            .map(|e| e.path.clone())
            .collect();
    }

    fn delete_cached_thumbnail(&mut self, key: &str) {
        if self.recent_thumbnails.remove(key).is_some() {
            self.recent_thumbs_revision = self.recent_thumbs_revision.wrapping_add(1);
        }
        if self.prefs_loaded && std::env::var_os("SAIER_DISABLE_PREFS").is_none() {
            let cache_path = recent_thumbnails_dir().join(format!("{key}.png"));
            let _ = std::fs::remove_file(cache_path);
        }
    }

    #[doc(hidden)]
    pub fn hydrate_recent_thumbnails_for_test(&mut self) {
        self.hydrate_recent_thumbnails();
    }

    fn hydrate_recent_thumbnails(&mut self) {
        let thumb_dir = recent_thumbnails_dir();
        let prefs_enabled = self.prefs_loaded && std::env::var_os("SAIER_DISABLE_PREFS").is_none();
        let mut changed = false;

        for entry in &self.recent_artworks {
            let key = entry
                .thumbnail_key
                .clone()
                .filter(|k| !k.trim().is_empty())
                .unwrap_or_else(|| recent_thumbnail_key(&entry.path));
            if self.recent_thumbnails.contains_key(&key) {
                continue;
            }
            let cached_file = thumb_dir.join(format!("{key}.png"));
            if let Ok(bytes) = std::fs::read(&cached_file) {
                if let Some((w, h, rgba)) = crate::decode_png_rgba_bytes(&bytes) {
                    self.recent_thumbnails.insert(key, (w, h, rgba));
                    changed = true;
                    continue;
                }
            }
            let src_path = Path::new(&entry.path);
            let is_icloud_stub = src_path
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|name| name.starts_with('.') && name.ends_with(".icloud"));
            if is_icloud_stub {
                continue;
            }
            let is_saier = src_path
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("saier"));
            if is_saier && src_path.exists() {
                let Ok(canonical) = resolve_canonical_project_path(src_path) else {
                    continue;
                };
                let Ok(_read_lock) = ProjectWriteLock::try_acquire_lock_only(&canonical) else {
                    continue;
                };
                if let Ok(db) = SaierProjectDb::open_readonly_for_preview(&canonical) {
                    if let Ok(Some((_, _, png_bytes))) = db.load_preview_png() {
                        if let Some((w, h, rgba)) = crate::decode_png_rgba_bytes(&png_bytes) {
                            if prefs_enabled && std::fs::create_dir_all(&thumb_dir).is_ok() {
                                let _ = std::fs::write(&cached_file, &png_bytes);
                            }
                            self.recent_thumbnails.insert(key, (w, h, rgba));
                            changed = true;
                        }
                    }
                }
            }
        }
        if changed {
            self.recent_thumbs_revision = self.recent_thumbs_revision.wrapping_add(1);
        }
    }

    fn capture_current_canvas_thumbnail(&mut self) -> Option<(u32, u32, Vec<u8>, Vec<u8>)> {
        if self.is_tiled_canvas() {
            let max_edge = self.canvas_w.max(self.canvas_h).max(1);
            let scale = (256.0_f64 / f64::from(max_edge)).min(1.0);
            let tw = ((f64::from(self.canvas_w) * scale).round() as u32).clamp(1, 256);
            let th = ((f64::from(self.canvas_h) * scale).round() as u32).clamp(1, 256);
            let rgba = self.composite_sampled_grid_rgba(tw, th)?;
            let png_bytes = encode_rgba_to_png_bytes(tw, th, &rgba)?;
            return Some((tw, th, rgba, png_bytes));
        }
        let expected_len = (self.canvas_w as usize) * (self.canvas_h as usize) * 4;
        let fallback;
        let full: &[u8] =
            if self.committed_rgba_cache.len() == expected_len && !self.committed_dirty {
                &self.committed_rgba_cache
            } else {
                fallback = self.composite_committed_rgba()?;
                &fallback
            };
        let (tw, th, rgba) = build_aspect_thumbnail_rgba(self.canvas_w, self.canvas_h, full, 256)?;
        let png_bytes = encode_rgba_to_png_bytes(tw, th, &rgba)?;
        Some((tw, th, rgba, png_bytes))
    }

    fn open_recent_artwork_path(&mut self, path: &Path, viewport_w: f32, viewport_h: f32) {
        let loc = self.locale;
        if !path.exists() {
            self.status_message = format!(
                "{}: {}",
                loc.pick("文件不存在或已移动", "File not found or moved"),
                path.display()
            );
            return;
        }
        let target_str = path.display().to_string();

        if self
            .current_project_path
            .as_ref()
            .is_some_and(|p| recent_paths_equal(&p.display().to_string(), &target_str))
        {
            if self.active_popover == ActivePopover::Onboarding {
                self.onboarding_completed = true;
                self.save_user_preferences_if_loaded();
            }
            self.active_popover = ActivePopover::None;
            return;
        }

        if let Some(tab_idx) = self.tabs.iter().enumerate().find_map(|(idx, tab)| {
            (idx != self.active_tab_index
                && tab
                    .current_project_path
                    .as_ref()
                    .is_some_and(|p| recent_paths_equal(&p.display().to_string(), &target_str)))
            .then_some(idx)
        }) {
            self.switch_document_tab(tab_idx);
            if self.active_popover == ActivePopover::Onboarding {
                self.onboarding_completed = true;
                self.save_user_preferences_if_loaded();
            }
            self.active_popover = ActivePopover::None;
            return;
        }

        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        match ext.as_str() {
            "psd" => self.import_psd_from_paths_action(path, path, true, viewport_w, viewport_h),
            "sai2" => self.import_sai2_from_paths_action(path, path, true, viewport_w, viewport_h),
            _ => {
                if self.has_unsaved_changes() || self.current_project_path.is_some() {
                    self.new_document_tab(self.canvas_w, self.canvas_h, viewport_w, viewport_h);
                }
                self.load_project_from_path(path);
            }
        }

        if self.active_popover == ActivePopover::Onboarding {
            self.onboarding_completed = true;
            self.save_user_preferences_if_loaded();
        }
        self.active_popover = ActivePopover::None;
    }

    fn import_brush_package_from_path(&mut self, path: &Path) {
        let loc = self.locale;
        match std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|json| parse_brush_package_json(&json).map_err(|e| e.to_string()))
        {
            Ok(decoded) => {
                for tip in decoded.tips {
                    self.custom_tips.insert(tip.id.clone(), tip);
                }
                if let Some(first) = decoded.presets.first().cloned() {
                    self.brush_radius = first.base_radius.clamp(1.0, 256.0);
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
                    self.brush_min_size = first.pressure_size.min.clamp(0.0, 1.0);
                    self.brush_min_density = first.pressure_opacity.min.clamp(0.0, 1.0);
                    self.brush_blending = first.blending.clamp(0.0, 1.0);
                    self.brush_color_amount = first.color_amount.clamp(0.0, 1.0);
                    self.brush_keep_opacity = first.keep_opacity;
                    self.brush_pigment_mix = first.pigment_mix.clamp(0.0, 1.0);
                    self.brush_pigment_luminance_preserve =
                        first.pigment_luminance_preserve.clamp(0.0, 1.0);
                    self.brush_tilt_size = first.tilt_size.clamp(0.0, 2.0);
                    self.brush_tilt_roundness = first.tilt_roundness.clamp(0.0, 1.0);
                    self.brush_tilt_angle_follow = first.tilt_angle_follow.clamp(0.0, 1.0);
                    self.brush_tilt_scatter = first.tilt_scatter.clamp(0.0, 2.0);
                    self.brush_tilt_texture_density = first.tilt_texture_density.clamp(0.0, 1.0);
                    self.brush_tilt_overridden = true;
                    self.active_tip_id = first.tip_id.clone();
                    self.active_custom_preset_id = Some(first.id.clone());
                    self.custom_presets.retain(|p| p.id != first.id);
                    self.custom_presets.push(first.clone());
                    let stamp = self.lww_clock.tick();
                    let brush_id = first.id.clone();
                    self.record_brush_preset_in_library(&first, stamp);
                    self.persist_sync_domain(SyncDomain::Brushes, Some(&brush_id));
                    self.save_active_tool_profile();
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

    fn handle_open_external_file(&mut self, path: &Path, viewport_w: f32, viewport_h: f32) {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        match ext.as_str() {
            "saier" | "sqlite" | "db" | "psd" | "sai2" => {
                self.open_recent_artwork_path(path, viewport_w, viewport_h);
            }
            "saierbrush" => self.import_brush_package_from_path(path),
            "png" | "jpg" | "jpeg" | "webp" | "bmp" => {
                self.open_image_as_new_tab(path, viewport_w, viewport_h);
            }
            _ => {
                self.status_message = format!(
                    "{}: .{}",
                    self.locale
                        .pick("不支持打开文件类型", "Unsupported file type"),
                    ext
                );
            }
        }
    }

    fn handle_drop_file(&mut self, path: &Path, viewport_w: f32, viewport_h: f32) {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        match ext.as_str() {
            "saier" | "sqlite" | "db" | "psd" | "sai2" => {
                self.open_recent_artwork_path(path, viewport_w, viewport_h);
            }
            "saierbrush" => self.import_brush_package_from_path(path),
            "png" | "jpg" | "jpeg" | "webp" | "bmp" => self.import_image_as_layer(path),
            _ => {
                self.status_message = format!(
                    "{}: .{}",
                    self.locale
                        .pick("不支持拖放文件类型", "Unsupported dropped file"),
                    ext
                );
            }
        }
    }

    fn selection_or_layer_bounds(&self, tiles: &BTreeMap<TileCoord, TileId>) -> Option<RectU32> {
        if let Some(b) = self.selection.bounds() {
            return Some(b);
        }
        let mut min_x = u32::MAX;
        let mut min_y = u32::MAX;
        let mut max_x = 0u32;
        let mut max_y = 0u32;
        let mut any = false;
        let pool = self.router.store().pool();
        for (coord, tid) in tiles {
            let Some(buf) = pool.get(*tid) else {
                continue;
            };
            if buf.is_empty() {
                continue;
            }
            for ly in 0..TILE_SIZE {
                let py = coord.y * TILE_SIZE as i32 + ly as i32;
                if py < 0 || py >= self.canvas_h as i32 {
                    continue;
                }
                for lx in 0..TILE_SIZE {
                    let px = coord.x * TILE_SIZE as i32 + lx as i32;
                    if px < 0 || px >= self.canvas_w as i32 {
                        continue;
                    }
                    let px_u = buf.get_pixel(lx, ly);
                    if px_u[3] > 0 {
                        any = true;
                        min_x = min_x.min(px as u32);
                        min_y = min_y.min(py as u32);
                        max_x = max_x.max(px as u32);
                        max_y = max_y.max(py as u32);
                    }
                }
            }
        }
        any.then(|| RectU32 {
            x: min_x,
            y: min_y,
            width: max_x - min_x + 1,
            height: max_y - min_y + 1,
        })
    }

    fn copy_selection(&mut self) {
        let loc = self.locale;
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return;
        };
        let Some(tiles) = node.tiles() else {
            self.status_message = loc
                .pick("当前图层不支持复制像素", "Copy requires a raster layer")
                .to_owned();
            return;
        };
        let Some(bounds) = self.selection_or_layer_bounds(tiles) else {
            self.status_message = loc.pick("当前选区或图层为空", "Nothing to copy").to_owned();
            return;
        };
        let pool = self.router.store().pool();
        let has_sel = !self.selection.is_empty();
        let mut pixels = vec![[0u16; 4]; (bounds.width * bounds.height) as usize];
        let mut non_empty = false;
        for row in 0..bounds.height {
            let py = bounds.y + row;
            let ty = (py / TILE_SIZE) as i32;
            let ly = py % TILE_SIZE;
            for col in 0..bounds.width {
                let px = bounds.x + col;
                let tx = (px / TILE_SIZE) as i32;
                let lx = px % TILE_SIZE;
                let sel_a = if has_sel {
                    self.selection.alpha_at(px as i32, py as i32)
                } else {
                    1.0
                };
                if sel_a <= 0.0 {
                    continue;
                }
                let Some(buf) = tiles
                    .get(&TileCoord { x: tx, y: ty })
                    .and_then(|id| pool.get(*id))
                else {
                    continue;
                };
                let mut src = buf.get_pixel(lx, ly);
                if src[3] == 0 {
                    continue;
                }
                if has_sel && sel_a < 1.0 {
                    for ch in &mut src {
                        *ch = f32_to_u16(u16_to_f32(*ch) * sel_a);
                    }
                }
                pixels[(row * bounds.width + col) as usize] = src;
                non_empty = true;
            }
        }
        if !non_empty {
            self.status_message = loc
                .pick("选区内没有像素", "No pixels inside selection")
                .to_owned();
            return;
        }
        self.clipboard = Some(ClipboardBuffer {
            width: bounds.width,
            height: bounds.height,
            origin_x: bounds.x,
            origin_y: bounds.y,
            pixels,
        });
        if self.sync_os_clipboard {
            if let Some(ref clip) = self.clipboard {
                let os_img = crate::os_clipboard::OsClipboardImage {
                    width: clip.width,
                    height: clip.height,
                    rgba8: crate::os_clipboard::premul_linear_u16_to_straight_srgb_rgba8(
                        &clip.pixels,
                    ),
                };
                match crate::os_clipboard::write_clipboard_image(&os_img) {
                    Ok(seq) => self.clipboard_os_seq = seq,
                    Err(_) => {
                        self.clipboard_os_seq = crate::os_clipboard::clipboard_sequence_number();
                    }
                }
            }
        }
        self.status_message = format!(
            "{} ({}×{})",
            loc.pick("已复制像素", "Copied pixels"),
            bounds.width,
            bounds.height
        );
    }

    fn cut_selection(&mut self) {
        self.copy_selection();
        let Some(clip) = self.clipboard.clone() else {
            return;
        };
        let loc = self.locale;
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return;
        };
        let Some(tiles) = node.tiles() else {
            return;
        };
        let has_sel = !self.selection.is_empty();
        let tx0 = (clip.origin_x / TILE_SIZE) as i32;
        let ty0 = (clip.origin_y / TILE_SIZE) as i32;
        let tx1 = ((clip.origin_x + clip.width.saturating_sub(1)) / TILE_SIZE) as i32;
        let ty1 = ((clip.origin_y + clip.height.saturating_sub(1)) / TILE_SIZE) as i32;

        let mut new_tile_bufs: Vec<(TileCoord, Option<TileId>, TileBuffer)> = Vec::new();
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                let coord = TileCoord { x: tx, y: ty };
                let Some(&before_tid) = tiles.get(&coord) else {
                    continue;
                };
                let Some(orig_buf) = self.router.store().pool().get(before_tid) else {
                    continue;
                };
                let mut edited = (*orig_buf).clone();
                let mut touched = false;
                for ly in 0..TILE_SIZE {
                    let py = ty * TILE_SIZE as i32 + ly as i32;
                    if py < clip.origin_y as i32 || py >= (clip.origin_y + clip.height) as i32 {
                        continue;
                    }
                    for lx in 0..TILE_SIZE {
                        let px = tx * TILE_SIZE as i32 + lx as i32;
                        if px < clip.origin_x as i32 || px >= (clip.origin_x + clip.width) as i32 {
                            continue;
                        }
                        let sel_a = if has_sel {
                            self.selection.alpha_at(px, py)
                        } else {
                            1.0
                        };
                        if sel_a > 0.0 {
                            edited.erase_pixel(lx, ly, sel_a);
                            touched = true;
                        }
                    }
                }
                if touched {
                    new_tile_bufs.push((coord, Some(before_tid), edited));
                }
            }
        }
        if new_tile_bufs.is_empty() {
            return;
        }
        let mut deltas = Vec::with_capacity(new_tile_bufs.len());
        for (coord, before, buf) in new_tile_bufs {
            let after = if buf.is_empty() {
                None
            } else {
                self.router.store_mut().pool_mut().insert(buf)
            };
            deltas.push(TileDelta {
                coord,
                before,
                after,
            });
        }
        if self
            .router
            .store_mut()
            .commit(
                "main",
                loc.pick("剪切", "Cut"),
                AuthorKind::Human,
                KernelCommand::PatchRasterTiles {
                    layer_id: self.active_layer,
                    deltas,
                    source_meta: None,
                },
            )
            .is_ok()
        {
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
            self.refresh_navigator_thumbnail();
            self.status_message = loc.pick("已剪切到剪贴板", "Cut to clipboard").to_owned();
        }
    }

    fn paste_clipboard(&mut self) {
        let loc = self.locale;
        if self.sync_os_clipboard {
            let os_seq = crate::os_clipboard::clipboard_sequence_number();
            let use_os =
                self.clipboard.is_none() || (os_seq.is_some() && os_seq != self.clipboard_os_seq);
            if use_os {
                if let Some(img) = crate::os_clipboard::read_clipboard_image() {
                    let pixels =
                        crate::os_clipboard::straight_srgb_rgba8_to_premul_linear_u16(&img.rgba8);
                    let clip = ClipboardBuffer {
                        width: img.width,
                        height: img.height,
                        origin_x: self.canvas_w.saturating_sub(img.width) / 2,
                        origin_y: self.canvas_h.saturating_sub(img.height) / 2,
                        pixels,
                    };
                    self.paste_clipboard_buffer(&clip);
                    return;
                }
            }
        }
        let Some(clip) = self.clipboard.clone() else {
            self.status_message = loc.pick("剪贴板为空", "Clipboard is empty").to_owned();
            return;
        };
        self.paste_clipboard_buffer(&clip);
    }

    fn paste_clipboard_buffer(&mut self, clip: &ClipboardBuffer) {
        let loc = self.locale;
        let mut tile_map: HashMap<TileCoord, TileBuffer> = HashMap::new();
        for row in 0..clip.height {
            let py = clip.origin_y + row;
            if py >= self.canvas_h {
                continue;
            }
            let ty = (py / TILE_SIZE) as i32;
            let ly = py % TILE_SIZE;
            for col in 0..clip.width {
                let px = clip.origin_x + col;
                if px >= self.canvas_w {
                    continue;
                }
                let rgba = clip.pixels[(row * clip.width + col) as usize];
                if rgba[3] == 0 {
                    continue;
                }
                let tx = (px / TILE_SIZE) as i32;
                let lx = px % TILE_SIZE;
                let buf = tile_map
                    .entry(TileCoord { x: tx, y: ty })
                    .or_insert_with(TileBuffer::new_empty);
                buf.set_pixel(lx, ly, rgba);
            }
        }
        let lid = self.router.store_mut().alloc_node_id();
        let mut deltas = Vec::new();
        for (coord, buf) in tile_map {
            if buf.is_empty() {
                continue;
            }
            if let Some(after) = self.router.store_mut().pool_mut().insert(buf) {
                deltas.push(TileDelta {
                    coord,
                    before: None,
                    after: Some(after),
                });
            }
        }
        let label = loc.pick("粘贴图层", "Pasted Layer").to_owned();
        let mut cmds = vec![KernelCommand::MutateSceneTree(TreeOp::CreateNode {
            id: lid,
            parent: NodeId(0),
            index: None,
            name: label.clone(),
            kind: NodeKind::Raster,
            semantic: SemanticMeta::default(),
        })];
        if !deltas.is_empty() {
            cmds.push(KernelCommand::PatchRasterTiles {
                layer_id: lid,
                deltas,
                source_meta: None,
            });
        }
        if self
            .router
            .store_mut()
            .commit(
                "main",
                label,
                AuthorKind::Human,
                KernelCommand::Transaction {
                    label: loc.pick("粘贴", "Paste").to_owned(),
                    author: AuthorKind::Human,
                    commands: cmds,
                },
            )
            .is_ok()
        {
            self.active_layer = lid;
            self.selected_layers.clear();
            self.selected_layers.insert(lid);
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
            self.refresh_navigator_thumbnail();
            self.status_message = loc.pick("已粘贴为新图层", "Pasted as new layer").to_owned();
        }
    }

    fn duplicate_layer(&mut self, id: NodeId) {
        let loc = self.locale;
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(id) else {
            return;
        };
        let parent_id = node.parent.unwrap_or(snap.root_id);
        let insert_idx = snap
            .node(parent_id)
            .and_then(|p| p.children.iter().position(|&c| c == id))
            .map(|i| i + 1);
        let new_id = self.router.store_mut().alloc_node_id();
        let new_name = format!("{} {}", node.name, loc.pick("副本", "Copy"));
        let kind = match &node.content {
            NodeContent::Group => NodeKind::Group,
            NodeContent::Raster { .. } => NodeKind::Raster,
            NodeContent::Vector { .. } => NodeKind::Vector,
            NodeContent::Adjustment(spec) => NodeKind::Adjustment(spec.clone()),
            NodeContent::Text { spec, .. } => NodeKind::Text(spec.clone()),
            NodeContent::Ruler(spec) => NodeKind::Ruler(spec.clone()),
        };
        let mut cmds = vec![
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: new_id,
                parent: parent_id,
                index: insert_idx,
                name: new_name.clone(),
                kind,
                semantic: node.semantic.clone(),
            }),
            KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                node_id: new_id,
                patch: NodePropsPatch {
                    name: None,
                    visible: Some(node.visible),
                    opacity: Some(node.opacity),
                    blend_mode: Some(node.blend_mode),
                    clipping_mask: Some(node.clipping_mask),
                    lock_alpha: Some(node.lock_alpha),
                    transform: Some(node.transform),
                    watercolor_fringe: Some(node.watercolor_fringe),
                    paper_texture: Some(node.paper_texture.clone()),
                    ..Default::default()
                },
            }),
        ];
        if let NodeContent::Raster { tiles } = &node.content {
            let deltas: Vec<TileDelta> = tiles
                .iter()
                .map(|(&coord, &tid)| TileDelta {
                    coord,
                    before: None,
                    after: Some(tid),
                })
                .collect();
            if !deltas.is_empty() {
                cmds.push(KernelCommand::PatchRasterTiles {
                    layer_id: new_id,
                    deltas,
                    source_meta: None,
                });
            }
        } else if let NodeContent::Vector { strokes, .. } = &node.content {
            let ops: Vec<VectorOp> = strokes
                .iter()
                .map(|st| {
                    let mut cloned = st.clone();
                    cloned.id = self.router.store_mut().alloc_stroke_id();
                    VectorOp::AddStroke(cloned)
                })
                .collect();
            if !ops.is_empty() {
                cmds.push(KernelCommand::MutateVectorStrokes {
                    layer_id: new_id,
                    ops,
                    tile_deltas: Vec::new(),
                });
            }
        } else if let NodeContent::Text { spec, cached_tiles } = &node.content {
            let deltas: Vec<TileDelta> = cached_tiles
                .iter()
                .map(|(&coord, &tid)| TileDelta {
                    coord,
                    before: None,
                    after: Some(tid),
                })
                .collect();
            if !deltas.is_empty() {
                cmds.push(KernelCommand::MutateSceneTree(TreeOp::SetTextSpec {
                    node_id: new_id,
                    spec: spec.clone(),
                    tile_deltas: deltas,
                }));
            }
        }
        if let Some(mask_tiles) = &node.mask_tiles {
            let init_fill: Vec<(TileCoord, TileId)> = mask_tiles
                .iter()
                .map(|(&coord, &tid)| (coord, tid))
                .collect();
            cmds.push(KernelCommand::MutateSceneTree(TreeOp::SetLayerMask {
                node_id: new_id,
                enabled: node.mask_enabled,
                clear_mask: false,
                init_fill_tiles: Some(init_fill),
            }));
        }
        if self
            .router
            .store_mut()
            .commit(
                "main",
                loc.pick("复制图层", "Duplicate Layer"),
                AuthorKind::Human,
                KernelCommand::Transaction {
                    label: new_name,
                    author: AuthorKind::Human,
                    commands: cmds,
                },
            )
            .is_ok()
        {
            self.active_layer = new_id;
            self.selected_layers.clear();
            self.selected_layers.insert(new_id);
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
            self.refresh_navigator_thumbnail();
            self.status_message = loc.pick("已复制图层", "Layer duplicated").to_owned();
        }
    }

    fn rename_layer(&mut self, id: NodeId, name: String) {
        let trimmed = name.trim().to_owned();
        if trimmed.is_empty() {
            return;
        }
        if self
            .router
            .store_mut()
            .commit(
                "main",
                self.locale.pick("重命名图层", "Rename Layer"),
                AuthorKind::Human,
                KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                    node_id: id,
                    patch: NodePropsPatch {
                        name: Some(trimmed.clone()),
                        ..Default::default()
                    },
                }),
            )
            .is_ok()
        {
            self.status_message = format!(
                "{}: {trimmed}",
                self.locale.pick("图层已重命名", "Renamed layer")
            );
        }
    }

    /// Returns and clears any Windows update installer queued to launch after window exit.
    pub fn take_pending_update_installer(&mut self) -> Option<PathBuf> {
        self.pending_update_installer_on_quit.take()
    }

    /// Enables or disables synchronizing `Copy`/`Cut`/`Paste` with the OS image clipboard.
    pub fn set_os_clipboard_enabled(&mut self, enabled: bool) {
        self.sync_os_clipboard = enabled;
    }

    /// Attaches the desktop `wgpu` engine so large round brush strokes can use compute acceleration.
    pub fn set_gpu_engine(&mut self, gpu: Arc<GpuEngine>) {
        self.set_max_gpu_canvas_dim(MAX_TILED_CANVAS_DIM.max(gpu.max_texture_dimension_2d()));
        self.gpu_engine = Some(gpu);
    }

    /// Enables or disables the zero-readback GPU live-stroke overlay path for desktop sessions.
    pub fn set_gpu_live_stroke_enabled(&mut self, enabled: bool) {
        self.gpu_live_stroke_enabled = enabled;
        if !enabled {
            self.reset_gpu_live_stroke();
        }
    }

    #[must_use]
    pub const fn is_gpu_live_stroke_active(&self) -> bool {
        self.gpu_live_stroke_active
    }

    #[must_use]
    pub const fn is_gpu_wet_mix_active(&self) -> bool {
        self.gpu_wet_mix_session.is_some()
    }

    #[must_use]
    pub fn has_pending_gpu_wet_mix_dabs(&self) -> bool {
        !self.gpu_wet_mix_pending_dabs.is_empty()
    }

    /// Returns the active custom bitmap brush tip when GPU live-stroke overlay needs asset binding.
    #[must_use]
    pub fn gpu_live_brush_tip(&self) -> Option<CustomBrushTip> {
        if self.gpu_live_stroke_active
            || !self.gpu_live_pending_dabs.is_empty()
            || self.gpu_live_stroke_clear_pending
        {
            self.resolve_active_tip()
        } else {
            None
        }
    }

    #[must_use]
    pub fn has_pending_gpu_live_dabs(&self) -> bool {
        !self.gpu_live_pending_dabs.is_empty()
    }

    #[must_use]
    pub const fn needs_gpu_live_clear(&self) -> bool {
        self.gpu_live_stroke_clear_pending
    }

    /// Consumes pending GPU live-stroke clear and dab stamping operations for the current frame.
    pub fn take_gpu_live_frame_ops(&mut self) -> (bool, Vec<GpuLiveDab>) {
        let clear = std::mem::take(&mut self.gpu_live_stroke_clear_pending);
        let dabs = std::mem::take(&mut self.gpu_live_pending_dabs);
        (clear, dabs)
    }

    /// Uploads any newly touched GPU wet-mix tiles and records compute mixing + blit into `encoder`.
    ///
    /// Callers MUST invoke this only after a frame is acquired via [`saier_gpu::PresentRenderer::begin_frame`].
    pub fn record_gpu_wet_mix_frame(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        frame: &mut PresentFrame<'_>,
    ) -> bool {
        if self.gpu_wet_mix_pending_dabs.is_empty() {
            return false;
        }
        let dabs = std::mem::take(&mut self.gpu_wet_mix_pending_dabs);
        let pending_tiles = self.collect_pending_gpu_wet_mix_tiles(&dabs);
        if let Some(session) = &mut self.gpu_wet_mix_session {
            for tile in pending_tiles {
                if session.ensure_tile_uploaded_with_encoder(
                    Some(encoder),
                    tile.coord,
                    tile.active_tile.as_ref(),
                    tile.sample_tile.as_ref(),
                    tile.below_rgba8.as_deref(),
                ) {
                    self.gpu_wet_mix_touched.insert(tile.coord);
                }
            }
            frame.apply_gpu_wet_mix(encoder, session, &dabs);
            true
        } else {
            false
        }
    }

    /// Headless test helper driving GPU wet-mix tile upload + blit without a swapchain surface.
    #[doc(hidden)]
    pub fn record_gpu_wet_mix_offscreen_for_test(
        &mut self,
        renderer: &mut PresentRenderer,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> bool {
        if self.gpu_wet_mix_pending_dabs.is_empty() {
            return false;
        }
        let dabs = std::mem::take(&mut self.gpu_wet_mix_pending_dabs);
        let pending_tiles = self.collect_pending_gpu_wet_mix_tiles(&dabs);
        if let Some(session) = &mut self.gpu_wet_mix_session {
            for tile in pending_tiles {
                if session.ensure_tile_uploaded(
                    tile.coord,
                    tile.active_tile.as_ref(),
                    tile.sample_tile.as_ref(),
                    tile.below_rgba8.as_deref(),
                ) {
                    self.gpu_wet_mix_touched.insert(tile.coord);
                }
            }
            renderer.apply_wet_mix_for_test(device, queue, session, &dabs);
            true
        } else {
            false
        }
    }

    #[doc(hidden)]
    pub fn register_custom_tip_for_test(&mut self, tip: CustomBrushTip) {
        self.active_tip_id = tip.id.clone();
        self.custom_tips.insert(tip.id.clone(), tip);
        self.save_active_tool_profile();
    }

    #[doc(hidden)]
    pub fn set_brush_package_path_for_test(&mut self, path: PathBuf) {
        self.brush_package_path = path;
    }

    #[doc(hidden)]
    #[must_use]
    pub fn current_preset_for_test(&self) -> BrushPreset {
        self.current_preset()
    }

    #[doc(hidden)]
    #[must_use]
    pub fn active_smudge_config_for_test(&self) -> SmudgeConfig {
        self.active_smudge_config()
    }

    #[doc(hidden)]
    #[must_use]
    pub fn can_start_gpu_live_stroke_for_test(&self, erase: bool) -> bool {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return false;
        };
        self.can_start_gpu_live_stroke(&snap, erase)
    }

    #[doc(hidden)]
    #[must_use]
    pub fn trajectory_strokes_for_test(&self) -> &[saier_timelapse::RecordedStroke] {
        self.trajectory.strokes()
    }

    fn reset_gpu_live_stroke(&mut self) {
        self.gpu_live_stroke_active = false;
        self.gpu_live_stroke_dabs.clear();
        self.gpu_live_pending_dabs.clear();
        self.gpu_live_stroke_clear_pending = true;
        self.gpu_wet_mix_session = None;
        self.gpu_wet_mix_pending_dabs.clear();
        self.gpu_wet_mix_touched.clear();
        self.gpu_wet_mix_layer = None;
        self.gpu_wet_mix_seed_snapshot = None;
        self.gpu_wet_mix_baseline.clear();
        self.gpu_filter_preview_spec = None;
        self.gpu_filter_preview_session = None;
        self.gpu_filter_preview_dirty = false;
        self.gpu_liquify_session = None;
        self.gpu_liquify_layer = None;
        self.gpu_liquify_seed_snapshot = None;
        self.gpu_liquify_pending_dabs.clear();
        self.gpu_liquify_reblit_coords.clear();
        if let Some(old) = self.gpu_transform_preview_session.take() {
            if self.free_transform.is_some() {
                drop(old);
                self.overlay_prev_bounds = None;
                self.overlay_dirty_rect = None;
                self.sync_free_transform_overlay();
                self.committed_dirty = true;
            } else {
                self.gpu_transform_clear_overlay_pending = Some(old);
            }
        }
        self.gpu_transform_preview_dirty = false;
    }

    /// Returns `true` if a GPU filter preview, liquify warp, or transform preview/clear awaits dispatch.
    #[must_use]
    pub fn has_pending_gpu_preview(&self) -> bool {
        self.gpu_filter_preview_dirty
            || !self.gpu_liquify_pending_dabs.is_empty()
            || !self.gpu_liquify_reblit_coords.is_empty()
            || self.gpu_transform_preview_dirty
            || self.gpu_transform_clear_overlay_pending.is_some()
    }

    fn can_use_gpu_layer_preview(&self, snap: &DocumentSnapshot) -> bool {
        if self.gpu_engine.is_none() || self.editing_mask_layer.is_some() {
            return false;
        }
        let Some(root) = snap.node(snap.root_id) else {
            return false;
        };
        let Some(active_idx) = root.children.iter().position(|&id| id == self.active_layer) else {
            return false;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return false;
        };
        if !node.visible
            || node.locked
            || node.clipping_mask
            || node.mask_tiles.is_some()
            || node.watercolor_fringe > 0.001
            || node.paper_texture.as_ref().is_some_and(|t| t.is_active())
            || !node.transform.is_identity()
            || !matches!(node.content, NodeContent::Raster { .. })
            || gpu_blend_mode_id(node.blend_mode).is_none()
        {
            return false;
        }
        // Only offload when layers above active_layer can be represented cleanly as a single
        // premultiplied Over pass without clipping or adjustment semantics.
        !root.children[(active_idx + 1)..]
            .iter()
            .filter_map(|id| snap.node(*id))
            .any(|n| {
                n.visible
                    && n.opacity > 0.0
                    && (n.clipping_mask
                        || n.blend_mode != BlendMode::Normal
                        || matches!(n.content, NodeContent::Adjustment(_)))
            })
    }

    fn try_queue_gpu_filter_preview(&mut self, spec: GpuFilterSpec) -> bool {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return false;
        };
        if !self.can_use_gpu_layer_preview(&snap) {
            return false;
        }
        let base_commit_id = self.router.store().head_commit_id("main").ok();
        self.gpu_filter_preview_spec = Some((self.active_layer, base_commit_id, spec));
        self.gpu_filter_preview_dirty = true;
        self.filter_preview = None;
        true
    }

    fn can_use_gpu_liquify(&self, snap: &DocumentSnapshot) -> bool {
        self.tool == ActiveTool::Liquify && self.can_use_gpu_layer_preview(snap)
    }

    fn compute_filter_preview_roi_and_buf(
        &self,
        uniforms: &PresentUniforms,
    ) -> (RectU32, (u32, u32)) {
        let cw = self.canvas_w.max(1);
        let ch = self.canvas_h.max(1);
        let roi_doc = if cw <= MAX_FILTER_PREVIEW_DIM && ch <= MAX_FILTER_PREVIEW_DIM {
            RectU32::new(0, 0, cw, ch)
        } else if let Some((min_tx, min_ty, max_tx, max_ty)) =
            visible_tile_range(uniforms, cw, ch, 1)
        {
            let x0 = (min_tx * TILE_SIZE).min(cw.saturating_sub(1));
            let y0 = (min_ty * TILE_SIZE).min(ch.saturating_sub(1));
            let x1 = ((max_tx + 1) * TILE_SIZE).min(cw);
            let y1 = ((max_ty + 1) * TILE_SIZE).min(ch);
            RectU32::new(
                x0,
                y0,
                x1.saturating_sub(x0).max(1),
                y1.saturating_sub(y0).max(1),
            )
        } else {
            RectU32::new(0, 0, cw, ch)
        };
        let max_side = roi_doc.width.max(roi_doc.height);
        let buf_size = if max_side <= MAX_FILTER_PREVIEW_DIM {
            (roi_doc.width, roi_doc.height)
        } else {
            let scale = (MAX_FILTER_PREVIEW_DIM as f64) / (max_side as f64);
            (
                ((roi_doc.width as f64 * scale).round() as u32).clamp(1, MAX_FILTER_PREVIEW_DIM),
                ((roi_doc.height as f64 * scale).round() as u32).clamp(1, MAX_FILTER_PREVIEW_DIM),
            )
        };
        (roi_doc, buf_size)
    }

    fn sample_filter_preview_buffers(
        &self,
        snap: &DocumentSnapshot,
        layer_id: NodeId,
        roi_doc: RectU32,
        buf_size: (u32, u32),
    ) -> Option<FilterPreviewSampledBuffers> {
        let node = snap.node(layer_id)?;
        let active_tiles = node.tiles()?;
        let blend_mode_id = gpu_blend_mode_id(node.blend_mode)?;
        let layer_opacity = node.opacity;
        let pool = self.router.store().pool();
        let (bw, bh) = buf_size;
        let px_count = (bw as usize) * (bh as usize);

        if bw == roi_doc.width && bh == roi_doc.height {
            let (below_rgba8, above_rgba8) =
                composite_roi_split_around_layer(snap, pool, roi_doc, layer_id)?;
            let mut src_u16 = vec![0u16; px_count * 4];
            let min_tx = (roi_doc.x / TILE_SIZE) as i32;
            let min_ty = (roi_doc.y / TILE_SIZE) as i32;
            let max_tx = (roi_doc.x + roi_doc.width.saturating_sub(1)) as i32 / TILE_SIZE as i32;
            let max_ty = (roi_doc.y + roi_doc.height.saturating_sub(1)) as i32 / TILE_SIZE as i32;
            for ty in min_ty..=max_ty {
                for tx in min_tx..=max_tx {
                    let coord = TileCoord { x: tx, y: ty };
                    let Some(tid) = active_tiles.get(&coord) else {
                        continue;
                    };
                    let Some(tile) = pool.get(*tid) else {
                        continue;
                    };
                    let (ox, oy) = coord.pixel_origin();
                    let x0 = (ox.max(roi_doc.x as i32) - ox) as u32;
                    let y0 = (oy.max(roi_doc.y as i32) - oy) as u32;
                    let x1 = ((ox + TILE_SIZE as i32).min((roi_doc.x + roi_doc.width) as i32) - ox)
                        as u32;
                    let y1 = ((oy + TILE_SIZE as i32).min((roi_doc.y + roi_doc.height) as i32) - oy)
                        as u32;
                    let src_pixels = tile.as_pixels();
                    for ly in y0..y1 {
                        let dst_y = (oy + ly as i32 - roi_doc.y as i32) as usize;
                        let dst_row = dst_y * (bw as usize) * 4;
                        let src_row = (ly as usize) * (TILE_SIZE as usize);
                        let lx0 = (ox + x0 as i32 - roi_doc.x as i32) as usize;
                        let span = (x1 - x0) as usize;
                        for dx in 0..span {
                            let p = src_pixels[src_row + x0 as usize + dx];
                            let di = dst_row + (lx0 + dx) * 4;
                            src_u16[di..di + 4].copy_from_slice(&p);
                        }
                    }
                }
            }
            let sel_alpha = (!self.selection.is_empty()).then(|| {
                let mut sel = vec![0u8; px_count];
                for by in 0..bh {
                    let py = (roi_doc.y + by) as i32;
                    let row = (by as usize) * (bw as usize);
                    for bx in 0..bw {
                        let px = (roi_doc.x + bx) as i32;
                        sel[row + bx as usize] =
                            (self.selection.alpha_at(px, py) * 255.0).round() as u8;
                    }
                }
                sel
            });
            Some(FilterPreviewSampledBuffers {
                src_u16,
                below_rgba8,
                above_rgba8,
                sel_alpha,
                blend_mode_id,
                layer_opacity,
            })
        } else {
            let root = snap.node(snap.root_id)?;
            let active_idx = root.children.iter().position(|&id| id == layer_id)?;
            let below_ids = &root.children[..active_idx];
            let above_ids = &root.children[(active_idx + 1)..];
            let is_simple_slice = |ids: &[NodeId]| -> Option<Vec<SimpleRasterLayerRef<'_>>> {
                let mut out = Vec::new();
                for &id in ids {
                    let node = snap.node(id)?;
                    if !node.visible
                        || node.opacity <= 0.0
                        || matches!(node.content, NodeContent::Ruler(_))
                    {
                        continue;
                    }
                    if node.clipping_mask
                        || node.mask_tiles.is_some()
                        || node.watercolor_fringe > 0.001
                        || node.paper_texture.as_ref().is_some_and(|t| t.is_active())
                        || !node.transform.is_identity()
                    {
                        return None;
                    }
                    let NodeContent::Raster { tiles } = &node.content else {
                        return None;
                    };
                    out.push((tiles.as_ref(), node.blend_mode, node.opacity));
                }
                Some(out)
            };
            let below_simple = is_simple_slice(below_ids);
            let above_simple = is_simple_slice(above_ids);
            let has_above = above_ids.iter().filter_map(|id| snap.node(*id)).any(|n| {
                n.visible && n.opacity > 0.0 && !matches!(n.content, NodeContent::Ruler(_))
            });
            let mut src_u16 = vec![0u16; px_count * 4];
            let mut below_rgba8 = vec![0u8; px_count * 4];
            let mut above_rgba8 = has_above.then(|| vec![0u8; px_count * 4]);
            let mut sel_alpha = (!self.selection.is_empty()).then(|| vec![0u8; px_count]);

            let sample_simple_stack_linear =
                |layers: &[(&BTreeMap<TileCoord, TileId>, BlendMode, f32)],
                 coord: TileCoord,
                 lx: u32,
                 ly: u32|
                 -> [f32; 4] {
                    let mut dst = [0.0_f32; 4];
                    for &(tiles, mode, opacity) in layers {
                        let Some(tid) = tiles.get(&coord) else {
                            continue;
                        };
                        let Some(tile) = pool.get(*tid) else {
                            continue;
                        };
                        let raw = tile.get_pixel(lx, ly);
                        if raw[3] == 0 {
                            continue;
                        }
                        let src = [
                            u16_to_f32(raw[0]) * opacity,
                            u16_to_f32(raw[1]) * opacity,
                            u16_to_f32(raw[2]) * opacity,
                            u16_to_f32(raw[3]) * opacity,
                        ];
                        dst = blend_premul_pixel(dst, src, mode);
                    }
                    dst
                };
            let finish_premul_to_srgb_u8 = |dst: [f32; 4]| -> [u8; 4] {
                let da = dst[3].clamp(0.0, 1.0);
                if da <= 1e-6 {
                    return [0; 4];
                }
                let inv_da = 1.0 / da;
                [
                    linear_to_srgb_u8(dst[0] * inv_da),
                    linear_to_srgb_u8(dst[1] * inv_da),
                    linear_to_srgb_u8(dst[2] * inv_da),
                    (da * 255.0).round() as u8,
                ]
            };
            let cell_bounds = |bi: u32, out_len: u32, roi_origin: u32, roi_len: u32, limit: u32| {
                let s0 =
                    roi_origin + ((u64::from(bi) * u64::from(roi_len)) / u64::from(out_len)) as u32;
                let s1 = (roi_origin
                    + (((u64::from(bi) + 1) * u64::from(roi_len)) / u64::from(out_len)) as u32)
                    .max(s0 + 1)
                    .min(limit);
                (s0, s1)
            };
            let roi_min_tx = (roi_doc.x / TILE_SIZE) as i32;
            let roi_min_ty = (roi_doc.y / TILE_SIZE) as i32;
            let roi_max_tx = ((roi_doc.x + roi_doc.width.saturating_sub(1)) / TILE_SIZE) as i32;
            let roi_max_ty = ((roi_doc.y + roi_doc.height.saturating_sub(1)) / TILE_SIZE) as i32;
            let coord_in_roi = |c: TileCoord| -> bool {
                c.x >= roi_min_tx && c.x <= roi_max_tx && c.y >= roi_min_ty && c.y <= roi_max_ty
            };

            if let (Some(b_layers), Some(a_layers)) = (&below_simple, &above_simple) {
                let mut populated: HashSet<TileCoord> = HashSet::new();
                for &c in active_tiles.keys() {
                    if coord_in_roi(c) {
                        populated.insert(c);
                    }
                }
                for &(tiles, _, _) in b_layers.iter().chain(a_layers.iter()) {
                    for &c in tiles.keys() {
                        if coord_in_roi(c) {
                            populated.insert(c);
                        }
                    }
                }
                for by in 0..bh {
                    let (y0, y1) = cell_bounds(by, bh, roi_doc.y, roi_doc.height, self.canvas_h);
                    let step_y = ((y1 - y0).div_ceil(8)).max(1) as usize;
                    let row = (by as usize) * (bw as usize);
                    for bx in 0..bw {
                        let (x0, x1) = cell_bounds(bx, bw, roi_doc.x, roi_doc.width, self.canvas_w);
                        let step_x = ((x1 - x0).div_ceil(8)).max(1) as usize;
                        let p_idx = row + bx as usize;

                        let tx0 = (x0 / TILE_SIZE) as i32;
                        let tx1 = ((x1 - 1) / TILE_SIZE) as i32;
                        let ty0 = (y0 / TILE_SIZE) as i32;
                        let ty1 = ((y1 - 1) / TILE_SIZE) as i32;
                        let mut any_pop = false;
                        'check_pop: for ty in ty0..=ty1 {
                            for tx in tx0..=tx1 {
                                if populated.contains(&TileCoord { x: tx, y: ty }) {
                                    any_pop = true;
                                    break 'check_pop;
                                }
                            }
                        }

                        if any_pop {
                            let mut src_acc = [0u64; 4];
                            let mut src_max_a = 0u16;
                            let mut b_acc = [0.0_f64; 4];
                            let mut a_acc = [0.0_f64; 4];
                            let mut cnt = 0u32;
                            for py in (y0..y1).step_by(step_y) {
                                for px in (x0..x1).step_by(step_x) {
                                    let coord = TileCoord::from_pixel(px as i32, py as i32);
                                    let (ox, oy) = coord.pixel_origin();
                                    let lx = (px as i32 - ox) as u32;
                                    let ly = (py as i32 - oy) as u32;
                                    if let Some(tid) = active_tiles.get(&coord) {
                                        if let Some(tile) = pool.get(*tid) {
                                            let p = tile.get_pixel(lx, ly);
                                            src_acc[0] += u64::from(p[0]);
                                            src_acc[1] += u64::from(p[1]);
                                            src_acc[2] += u64::from(p[2]);
                                            src_acc[3] += u64::from(p[3]);
                                            src_max_a = src_max_a.max(p[3]);
                                        }
                                    }
                                    let bp = sample_simple_stack_linear(b_layers, coord, lx, ly);
                                    b_acc[0] += f64::from(bp[0]);
                                    b_acc[1] += f64::from(bp[1]);
                                    b_acc[2] += f64::from(bp[2]);
                                    b_acc[3] += f64::from(bp[3]);
                                    if above_rgba8.is_some() {
                                        let ap =
                                            sample_simple_stack_linear(a_layers, coord, lx, ly);
                                        a_acc[0] += f64::from(ap[0]);
                                        a_acc[1] += f64::from(ap[1]);
                                        a_acc[2] += f64::from(ap[2]);
                                        a_acc[3] += f64::from(ap[3]);
                                    }
                                    cnt += 1;
                                }
                            }
                            if cnt > 0 {
                                let cnt_u64 = u64::from(cnt);
                                let mut avg_src = [
                                    (src_acc[0] / cnt_u64) as u16,
                                    (src_acc[1] / cnt_u64) as u16,
                                    (src_acc[2] / cnt_u64) as u16,
                                    (src_acc[3] / cnt_u64) as u16,
                                ];
                                if src_max_a > 0 && avg_src[3] == 0 {
                                    avg_src[3] = 1;
                                }
                                src_u16[p_idx * 4..p_idx * 4 + 4].copy_from_slice(&avg_src);
                                let inv = 1.0 / f64::from(cnt);
                                let b_px = finish_premul_to_srgb_u8([
                                    (b_acc[0] * inv) as f32,
                                    (b_acc[1] * inv) as f32,
                                    (b_acc[2] * inv) as f32,
                                    (b_acc[3] * inv) as f32,
                                ]);
                                below_rgba8[p_idx * 4..p_idx * 4 + 4].copy_from_slice(&b_px);
                                if let Some(dst_a) = above_rgba8.as_mut() {
                                    let a_px = finish_premul_to_srgb_u8([
                                        (a_acc[0] * inv) as f32,
                                        (a_acc[1] * inv) as f32,
                                        (a_acc[2] * inv) as f32,
                                        (a_acc[3] * inv) as f32,
                                    ]);
                                    dst_a[p_idx * 4..p_idx * 4 + 4].copy_from_slice(&a_px);
                                }
                            }
                        }

                        if let Some(dst_sel) = sel_alpha.as_mut() {
                            let mut max_sel = 0u8;
                            for py in (y0..y1).step_by(step_y) {
                                for px in (x0..x1).step_by(step_x) {
                                    let s = (self.selection.alpha_at(px as i32, py as i32) * 255.0)
                                        .round() as u8;
                                    max_sel = max_sel.max(s);
                                    if max_sel == 255 {
                                        break;
                                    }
                                }
                                if max_sel == 255 {
                                    break;
                                }
                            }
                            dst_sel[p_idx] = max_sel;
                        }
                    }
                }
            } else {
                // Complex stack (folders, adjustments, masks): composite once per populated
                // 256x256 tile intersecting ROI, then coverage-average across each preview cell.
                let mut populated: HashSet<TileCoord> = HashSet::new();
                for node in snap.nodes.values() {
                    if let Some(tiles) = node.tiles() {
                        for &c in tiles.keys() {
                            if coord_in_roi(c) {
                                populated.insert(c);
                            }
                        }
                    }
                    if let Some(mask) = &node.mask_tiles {
                        for &c in mask.keys() {
                            if coord_in_roi(c) {
                                populated.insert(c);
                            }
                        }
                    }
                }
                type SplitCompositedTile = (u32, Vec<u8>, Option<Vec<u8>>);
                let mut composited_tiles: HashMap<TileCoord, SplitCompositedTile> = HashMap::new();
                for &coord in &populated {
                    let (ox, oy) = coord.pixel_origin();
                    let ox_u = ox as u32;
                    let oy_u = oy as u32;
                    let tw = self.canvas_w.saturating_sub(ox_u).min(TILE_SIZE);
                    let th = self.canvas_h.saturating_sub(oy_u).min(TILE_SIZE);
                    if tw == 0 || th == 0 {
                        continue;
                    }
                    if let Some((b_tile, a_opt)) = composite_roi_split_around_layer(
                        snap,
                        pool,
                        RectU32::new(ox_u, oy_u, tw, th),
                        layer_id,
                    ) {
                        composited_tiles.insert(coord, (tw, b_tile, a_opt));
                    }
                }
                for by in 0..bh {
                    let (y0, y1) = cell_bounds(by, bh, roi_doc.y, roi_doc.height, self.canvas_h);
                    let step_y = ((y1 - y0).div_ceil(8)).max(1) as usize;
                    let row = (by as usize) * (bw as usize);
                    for bx in 0..bw {
                        let (x0, x1) = cell_bounds(bx, bw, roi_doc.x, roi_doc.width, self.canvas_w);
                        let step_x = ((x1 - x0).div_ceil(8)).max(1) as usize;
                        let p_idx = row + bx as usize;

                        let tx0 = (x0 / TILE_SIZE) as i32;
                        let tx1 = ((x1 - 1) / TILE_SIZE) as i32;
                        let ty0 = (y0 / TILE_SIZE) as i32;
                        let ty1 = ((y1 - 1) / TILE_SIZE) as i32;
                        let mut any_pop = false;
                        'check_pop_c: for ty in ty0..=ty1 {
                            for tx in tx0..=tx1 {
                                if populated.contains(&TileCoord { x: tx, y: ty }) {
                                    any_pop = true;
                                    break 'check_pop_c;
                                }
                            }
                        }

                        if any_pop {
                            let mut src_acc = [0u64; 4];
                            let mut src_max_a = 0u16;
                            let mut b_acc = [0.0_f64; 4];
                            let mut a_acc = [0.0_f64; 4];
                            let mut cnt = 0u32;
                            for py in (y0..y1).step_by(step_y) {
                                for px in (x0..x1).step_by(step_x) {
                                    let coord = TileCoord::from_pixel(px as i32, py as i32);
                                    let (ox, oy) = coord.pixel_origin();
                                    let lx = (px as i32 - ox) as u32;
                                    let ly = (py as i32 - oy) as u32;
                                    if let Some(tid) = active_tiles.get(&coord) {
                                        if let Some(tile) = pool.get(*tid) {
                                            let p = tile.get_pixel(lx, ly);
                                            src_acc[0] += u64::from(p[0]);
                                            src_acc[1] += u64::from(p[1]);
                                            src_acc[2] += u64::from(p[2]);
                                            src_acc[3] += u64::from(p[3]);
                                            src_max_a = src_max_a.max(p[3]);
                                        }
                                    }
                                    if let Some((tw, b_tile, a_opt)) = composited_tiles.get(&coord)
                                    {
                                        let si =
                                            ((ly as usize) * (*tw as usize) + (lx as usize)) * 4;
                                        if si + 4 <= b_tile.len() {
                                            let a = f32::from(b_tile[si + 3]) / 255.0;
                                            if a > 0.0 {
                                                b_acc[0] +=
                                                    f64::from(srgb_u8_to_linear(b_tile[si]) * a);
                                                b_acc[1] += f64::from(
                                                    srgb_u8_to_linear(b_tile[si + 1]) * a,
                                                );
                                                b_acc[2] += f64::from(
                                                    srgb_u8_to_linear(b_tile[si + 2]) * a,
                                                );
                                                b_acc[3] += f64::from(a);
                                            }
                                        }
                                        if let Some(a_tile) = a_opt {
                                            if si + 4 <= a_tile.len() {
                                                let a = f32::from(a_tile[si + 3]) / 255.0;
                                                if a > 0.0 {
                                                    a_acc[0] += f64::from(
                                                        srgb_u8_to_linear(a_tile[si]) * a,
                                                    );
                                                    a_acc[1] += f64::from(
                                                        srgb_u8_to_linear(a_tile[si + 1]) * a,
                                                    );
                                                    a_acc[2] += f64::from(
                                                        srgb_u8_to_linear(a_tile[si + 2]) * a,
                                                    );
                                                    a_acc[3] += f64::from(a);
                                                }
                                            }
                                        }
                                    }
                                    cnt += 1;
                                }
                            }
                            if cnt > 0 {
                                let cnt_u64 = u64::from(cnt);
                                let mut avg_src = [
                                    (src_acc[0] / cnt_u64) as u16,
                                    (src_acc[1] / cnt_u64) as u16,
                                    (src_acc[2] / cnt_u64) as u16,
                                    (src_acc[3] / cnt_u64) as u16,
                                ];
                                if src_max_a > 0 && avg_src[3] == 0 {
                                    avg_src[3] = 1;
                                }
                                src_u16[p_idx * 4..p_idx * 4 + 4].copy_from_slice(&avg_src);
                                let inv = 1.0 / f64::from(cnt);
                                let b_px = finish_premul_to_srgb_u8([
                                    (b_acc[0] * inv) as f32,
                                    (b_acc[1] * inv) as f32,
                                    (b_acc[2] * inv) as f32,
                                    (b_acc[3] * inv) as f32,
                                ]);
                                below_rgba8[p_idx * 4..p_idx * 4 + 4].copy_from_slice(&b_px);
                                if let Some(dst_a) = above_rgba8.as_mut() {
                                    let a_px = finish_premul_to_srgb_u8([
                                        (a_acc[0] * inv) as f32,
                                        (a_acc[1] * inv) as f32,
                                        (a_acc[2] * inv) as f32,
                                        (a_acc[3] * inv) as f32,
                                    ]);
                                    dst_a[p_idx * 4..p_idx * 4 + 4].copy_from_slice(&a_px);
                                }
                            }
                        }

                        if let Some(dst_sel) = sel_alpha.as_mut() {
                            let mut max_sel = 0u8;
                            for py in (y0..y1).step_by(step_y) {
                                for px in (x0..x1).step_by(step_x) {
                                    let s = (self.selection.alpha_at(px as i32, py as i32) * 255.0)
                                        .round() as u8;
                                    max_sel = max_sel.max(s);
                                    if max_sel == 255 {
                                        break;
                                    }
                                }
                                if max_sel == 255 {
                                    break;
                                }
                            }
                            dst_sel[p_idx] = max_sel;
                        }
                    }
                }
            }
            Some(FilterPreviewSampledBuffers {
                src_u16,
                below_rgba8,
                above_rgba8,
                sel_alpha,
                blend_mode_id,
                layer_opacity,
            })
        }
    }

    fn collect_pending_gpu_liquify_tiles(
        &self,
        session: &GpuLiquifySession,
        dabs: &[GpuLiquifyDab],
        target_layer: NodeId,
        seed_snap: Option<&DocumentSnapshot>,
    ) -> Option<Vec<PendingLiquifyTile>> {
        let grid_w = self.canvas_w.div_ceil(TILE_SIZE) as i32;
        let grid_h = self.canvas_h.div_ceil(TILE_SIZE) as i32;
        let remaining_cap = session.remaining_slot_capacity();
        let mut missing = Vec::new();
        let mut seen = HashSet::new();
        for dab in dabs {
            // Shader Push clamps delta to `radius * 0.65`, Pinch scales up to `radius * 1.45`.
            // Derive tile halo strictly from those shader sampling bounds.
            let pad_r = dab.params.radius.max(2.0) * 1.65 + 4.0;
            let (min_tx, max_tx, min_ty, max_ty) =
                touched_tile_range_for_disk(dab.center[0], dab.center[1], pad_r);
            for ty in min_ty.max(0)..=max_ty.min(grid_h - 1) {
                for tx in min_tx.max(0)..=max_tx.min(grid_w - 1) {
                    let coord = TileCoord { x: tx, y: ty };
                    if seen.insert(coord) && !session.has_tile(coord) {
                        if missing.len() >= remaining_cap {
                            return None;
                        }
                        missing.push(coord);
                    }
                }
            }
        }
        if missing.is_empty() {
            return Some(Vec::new());
        }
        let Some(snap) = seed_snap
            .cloned()
            .or_else(|| self.gpu_liquify_seed_snapshot.as_ref().cloned())
            .or_else(|| self.router.store().snapshot("main").ok())
        else {
            return Some(Vec::new());
        };
        let active_tiles = snap
            .node(target_layer)
            .and_then(|n| n.tiles())
            .cloned()
            .unwrap_or_default();
        let pool = self.router.store().pool();
        let has_selection = !self.selection.is_empty();

        Some(
            missing
                .into_iter()
                .map(|coord| {
                    let active_tile = active_tiles
                        .get(&coord)
                        .and_then(|tid| pool.get(*tid))
                        .map(|arc| (*arc).clone());
                    let (ox, oy) = coord.pixel_origin();
                    let ox_u = ox as u32;
                    let oy_u = oy as u32;
                    let tw = self.canvas_w.saturating_sub(ox_u).min(TILE_SIZE);
                    let th = self.canvas_h.saturating_sub(oy_u).min(TILE_SIZE);
                    let (below_rgba8, above_rgba8) = if tw > 0 && th > 0 {
                        composite_roi_split_around_layer(
                            &snap,
                            pool,
                            RectU32::new(ox_u, oy_u, tw, th),
                            target_layer,
                        )
                        .map(|(b, a)| (Some(b), a))
                        .unwrap_or((None, None))
                    } else {
                        (None, None)
                    };
                    let selection_tile = has_selection.then(|| {
                        let mut st = vec![0u8; (TILE_SIZE as usize) * (TILE_SIZE as usize)];
                        for ly in 0..th {
                            let py = (oy_u + ly) as i32;
                            for lx in 0..tw {
                                let px = (ox_u + lx) as i32;
                                st[(ly as usize) * (TILE_SIZE as usize) + (lx as usize)] =
                                    (self.selection.alpha_at(px, py) * 255.0).round() as u8;
                            }
                        }
                        st
                    });
                    PendingLiquifyTile {
                        coord,
                        active_tile,
                        below_rgba8,
                        above_rgba8,
                        selection_tile,
                    }
                })
                .collect(),
        )
    }

    fn build_gpu_transform_uniforms(&self, ft: &FreeTransformSession) -> GpuTransformUniformData {
        let (ow, oh) = self.overlay_dimensions();
        let (x0, y0, x1, y1) = ft.transformed_bounds_doc();
        let sx = (self.canvas_w.max(1) as f32) / (ow.max(1) as f32);
        let sy = (self.canvas_h.max(1) as f32) / (oh.max(1) as f32);
        let ox0 = ((x0 as f32 / sx).floor() as i32).clamp(0, ow as i32 - 1) as u32;
        let oy0 = ((y0 as f32 / sy).floor() as i32).clamp(0, oh as i32 - 1) as u32;
        let ox1 = ((x1 as f32 / sx).ceil() as i32).clamp(0, ow as i32 - 1) as u32;
        let oy1 = ((y1 as f32 / sy).ceil() as i32).clamp(0, oh as i32 - 1) as u32;
        let (rot_s, rot_c) = ft.rotation_rad.sin_cos();
        let inv_h = ft.inv_homography;
        let mut mesh_points = [[0.0_f32; 4]; 64];
        for (i, pt) in ft.mesh_points.iter().enumerate().take(64) {
            mesh_points[i] = [pt[0], pt[1], 0.0, 0.0];
        }
        let mut mesh_inv_h = [[0.0_f32; 4]; 147];
        for (cell_idx, maybe_h) in ft.mesh_inv_homographies.iter().enumerate().take(49) {
            if let Some(h) = maybe_h {
                let base = cell_idx * 3;
                mesh_inv_h[base] = [h[0], h[1], h[2], 0.0];
                mesh_inv_h[base + 1] = [h[3], h[4], h[5], 0.0];
                mesh_inv_h[base + 2] = [h[6], h[7], h[8], 1.0];
            }
        }
        GpuTransformUniformData {
            mode: match ft.mode {
                TransformMode::ScaleRotate => 0,
                TransformMode::PerspectiveDeform => 1,
                TransformMode::MeshWarp => 2,
            },
            mesh_cols: ft.mesh_cols.clamp(2, 8) as u32,
            mesh_rows: ft.mesh_rows.clamp(2, 8) as u32,
            _pad0: 0,
            orig_bounds: [
                ft.orig_bounds.x,
                ft.orig_bounds.y,
                ft.orig_bounds.width,
                ft.orig_bounds.height,
            ],
            canvas_size: [self.canvas_w.max(1), self.canvas_h.max(1)],
            overlay_size: [ow.max(1), oh.max(1)],
            dirty_rect: [
                ox0,
                oy0,
                ox1.saturating_sub(ox0) + 1,
                oy1.saturating_sub(oy0) + 1,
            ],
            center: ft.current_center(),
            scale: [ft.scale_x, ft.scale_y],
            rot_sin_cos: [rot_s, rot_c],
            _pad1: [0.0, 0.0],
            inv_h0: inv_h.map_or([0.0; 4], |h| [h[0], h[1], h[2], 0.0]),
            inv_h1: inv_h.map_or([0.0; 4], |h| [h[3], h[4], h[5], 0.0]),
            inv_h2: inv_h.map_or([0.0; 4], |h| [h[6], h[7], h[8], 0.0]),
            has_inv_h: u32::from(inv_h.is_some()),
            _pad2a: 0,
            _pad2b: 0,
            _pad2c: 0,
            mesh_points,
            mesh_inv_h,
        }
    }

    fn spill_gpu_liquify_session_to_cpu(
        &mut self,
        session: GpuLiquifySession,
        target_layer: NodeId,
        remaining_dabs: &[GpuLiquifyDab],
    ) {
        self.gpu_liquify_session = None;
        self.gpu_liquify_layer = None;
        self.gpu_liquify_seed_snapshot = None;
        self.gpu_liquify_pending_dabs.clear();
        self.gpu_liquify_reblit_coords.clear();
        self.smudge_tiles.clear();
        self.smudge_touched.clear();
        if let Ok(tiles) = session.finish_and_readback_tiles() {
            for (coord, buf) in tiles {
                self.smudge_tiles.insert(coord, buf);
                self.smudge_touched.insert(coord);
            }
        }
        self.smudge_dirty = true;
        let saved_layer = self.active_layer;
        self.active_layer = target_layer;
        for dab in remaining_dabs {
            self.apply_liquify_step(dab.center, dab.delta);
        }
        self.active_layer = saved_layer;
        self.committed_dirty = true;
    }

    fn prepare_gpu_filter_preview_session(&mut self, uniforms: &PresentUniforms) -> (bool, bool) {
        let Some((layer_id, base_commit, _)) = &self.gpu_filter_preview_spec else {
            return (false, false);
        };
        let layer_id = *layer_id;
        let base_commit = *base_commit;
        let current_head = self.router.store().head_commit_id("main").ok();
        if current_head != base_commit {
            self.gpu_filter_preview_spec = None;
            self.gpu_filter_preview_session = None;
            self.gpu_filter_preview_dirty = false;
            return (false, false);
        }
        let (vis_roi, buf_size) = self.compute_filter_preview_roi_and_buf(uniforms);
        let sel_rev = self.selection_revision;
        let reuse = self.gpu_filter_preview_session.as_ref().is_some_and(
            |(s_layer, s_commit, s_sel_rev, s_roi, s_buf, _)| {
                let density_ok = u64::from(buf_size.0) * u64::from(s_roi.width)
                    <= u64::from(s_buf.0) * u64::from(vis_roi.width)
                    && u64::from(buf_size.1) * u64::from(s_roi.height)
                        <= u64::from(s_buf.1) * u64::from(vis_roi.height);
                *s_layer == layer_id
                    && *s_commit == base_commit
                    && *s_sel_rev == sel_rev
                    && density_ok
                    && vis_roi.x >= s_roi.x
                    && vis_roi.y >= s_roi.y
                    && vis_roi.x + vis_roi.width <= s_roi.x + s_roi.width
                    && vis_roi.y + vis_roi.height <= s_roi.y + s_roi.height
            },
        );
        if reuse {
            return (true, false);
        }
        let Ok(snap) = self.router.store().snapshot("main") else {
            return (false, false);
        };
        let Some(sampled) = self.sample_filter_preview_buffers(&snap, layer_id, vis_roi, buf_size)
        else {
            return (false, false);
        };
        let Some(gpu) = &self.gpu_engine else {
            return (false, false);
        };
        let session = gpu.begin_filter_preview_session(
            vis_roi,
            buf_size,
            (self.canvas_w, self.canvas_h),
            &sampled.src_u16,
            &sampled.below_rgba8,
            sampled.above_rgba8.as_deref(),
            sampled.sel_alpha.as_deref(),
            sampled.blend_mode_id,
            sampled.layer_opacity,
        );
        self.gpu_filter_preview_session =
            Some((layer_id, base_commit, sel_rev, vis_roi, buf_size, session));
        (true, true)
    }

    /// Dispatches pending GPU filter preview, Liquify warps, and Transform / Mesh Warp previews
    /// directly inside an acquired present frame.
    pub fn record_gpu_preview_frame(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        frame: &mut PresentFrame<'_>,
        uniforms: &PresentUniforms,
    ) -> bool {
        let Some(gpu) = self.gpu_engine.clone() else {
            return false;
        };
        let mut did_work = false;

        if self.gpu_filter_preview_spec.is_some() {
            let (ready, rebuilt) = self.prepare_gpu_filter_preview_session(uniforms);
            if ready && (self.gpu_filter_preview_dirty || rebuilt) {
                if let (Some((_, _, spec)), Some((_, _, _, _, _, session))) = (
                    &self.gpu_filter_preview_spec,
                    &self.gpu_filter_preview_session,
                ) {
                    frame.apply_gpu_filter_preview(encoder, &gpu.queue, session, spec);
                    self.gpu_filter_preview_dirty = false;
                    did_work = true;
                }
            }
        }

        if self.gpu_liquify_session.is_some() && !self.gpu_liquify_pending_dabs.is_empty() {
            let dabs = std::mem::take(&mut self.gpu_liquify_pending_dabs);
            let target_layer = self.gpu_liquify_layer.unwrap_or(self.active_layer);
            let pending_tiles = if let Some(session) = &self.gpu_liquify_session {
                self.collect_pending_gpu_liquify_tiles(
                    session,
                    &dabs,
                    target_layer,
                    self.gpu_liquify_seed_snapshot.as_ref(),
                )
            } else {
                None
            };
            let mut overflowed = pending_tiles.is_none();
            if let (Some(session), Some(pending_tiles)) =
                (&mut self.gpu_liquify_session, pending_tiles)
            {
                for tile in pending_tiles {
                    if !session.ensure_tile_uploaded_with_encoder(Some(encoder), tile) {
                        overflowed = true;
                        break;
                    }
                }
                if !overflowed && !session.is_capacity_exceeded() {
                    session.reset_step_cursor();
                    frame.apply_gpu_liquify(encoder, session, &dabs);
                    did_work = true;
                } else {
                    overflowed = true;
                }
            }
            if overflowed {
                if let Some(session) = self.gpu_liquify_session.take() {
                    self.spill_gpu_liquify_session_to_cpu(session, target_layer, &dabs);
                }
            }
        }
        if !self.gpu_liquify_reblit_coords.is_empty() {
            let reblit_coords = std::mem::take(&mut self.gpu_liquify_reblit_coords);
            if let Some(session) = &mut self.gpu_liquify_session {
                frame.reblit_gpu_liquify_tiles(encoder, session, &reblit_coords);
                did_work = true;
            }
        }

        if let Some(mut old_session) = self.gpu_transform_clear_overlay_pending.take() {
            frame.clear_gpu_transform_preview(encoder, &mut old_session);
            did_work = true;
        }
        if self.gpu_transform_preview_dirty {
            if let (Some(ft), Some(_)) = (&self.free_transform, &self.gpu_transform_preview_session)
            {
                let xfm_uniforms = self.build_gpu_transform_uniforms(ft);
                if let Some(session) = &mut self.gpu_transform_preview_session {
                    frame.apply_gpu_transform_preview(encoder, session, xfm_uniforms);
                    self.gpu_transform_preview_dirty = false;
                    did_work = true;
                }
            } else {
                self.gpu_transform_preview_dirty = false;
            }
        }

        did_work
    }

    /// Headless helper executing pending GPU preview passes onto `renderer` without a swapchain surface.
    #[doc(hidden)]
    pub fn record_gpu_preview_offscreen_for_test(
        &mut self,
        renderer: &mut PresentRenderer,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        uniforms: &PresentUniforms,
    ) -> bool {
        let mut did_work = false;

        if self.gpu_filter_preview_spec.is_some() {
            let (ready, rebuilt) = self.prepare_gpu_filter_preview_session(uniforms);
            if ready && (self.gpu_filter_preview_dirty || rebuilt) {
                if let (Some((_, _, spec)), Some((_, _, _, _, _, session))) = (
                    &self.gpu_filter_preview_spec,
                    &self.gpu_filter_preview_session,
                ) {
                    renderer.apply_filter_preview_for_test(device, queue, session, spec);
                    self.gpu_filter_preview_dirty = false;
                    did_work = true;
                }
            }
        }

        if self.gpu_liquify_session.is_some() && !self.gpu_liquify_pending_dabs.is_empty() {
            let dabs = std::mem::take(&mut self.gpu_liquify_pending_dabs);
            let target_layer = self.gpu_liquify_layer.unwrap_or(self.active_layer);
            let pending_tiles = if let Some(session) = &self.gpu_liquify_session {
                self.collect_pending_gpu_liquify_tiles(
                    session,
                    &dabs,
                    target_layer,
                    self.gpu_liquify_seed_snapshot.as_ref(),
                )
            } else {
                None
            };
            let mut overflowed = pending_tiles.is_none();
            if let (Some(session), Some(pending_tiles)) =
                (&mut self.gpu_liquify_session, pending_tiles)
            {
                for tile in pending_tiles {
                    if !session.ensure_tile_uploaded_with_encoder(None, tile) {
                        overflowed = true;
                        break;
                    }
                }
                if !overflowed && !session.is_capacity_exceeded() {
                    session.reset_step_cursor();
                    renderer.apply_liquify_for_test(device, queue, session, &dabs);
                    did_work = true;
                } else {
                    overflowed = true;
                }
            }
            if overflowed {
                if let Some(session) = self.gpu_liquify_session.take() {
                    self.spill_gpu_liquify_session_to_cpu(session, target_layer, &dabs);
                }
            }
        }
        if !self.gpu_liquify_reblit_coords.is_empty() {
            let reblit_coords = std::mem::take(&mut self.gpu_liquify_reblit_coords);
            if let Some(session) = &mut self.gpu_liquify_session {
                renderer.reblit_liquify_for_test(device, queue, session, &reblit_coords);
                did_work = true;
            }
        }

        if let Some(mut old_session) = self.gpu_transform_clear_overlay_pending.take() {
            renderer.clear_transform_preview_for_test(device, queue, &mut old_session);
            did_work = true;
        }
        if self.gpu_transform_preview_dirty {
            if let (Some(ft), Some(_)) = (&self.free_transform, &self.gpu_transform_preview_session)
            {
                let xfm_uniforms = self.build_gpu_transform_uniforms(ft);
                if let Some(session) = &mut self.gpu_transform_preview_session {
                    renderer.apply_transform_preview_for_test(device, queue, session, xfm_uniforms);
                    self.gpu_transform_preview_dirty = false;
                    did_work = true;
                }
            } else {
                self.gpu_transform_preview_dirty = false;
            }
        }

        did_work
    }

    fn is_top_normal_raster_layer(&self, snap: &DocumentSnapshot, allow_lock_alpha: bool) -> bool {
        let Some(root) = snap.node(snap.root_id) else {
            return false;
        };
        let Some(active_idx) = root.children.iter().position(|&id| id == self.active_layer) else {
            return false;
        };
        let Some(active_node) = snap.node(self.active_layer) else {
            return false;
        };
        if !active_node.visible
            || active_node.opacity < 0.999
            || active_node.blend_mode != BlendMode::Normal
            || active_node.clipping_mask
            || (!allow_lock_alpha && active_node.lock_alpha)
            || active_node.locked
            || active_node.mask_tiles.is_some()
            || active_node.watercolor_fringe > 0.001
            || active_node
                .paper_texture
                .as_ref()
                .is_some_and(|t| t.is_active())
            || !active_node.transform.is_identity()
            || !matches!(active_node.content, NodeContent::Raster { .. })
        {
            return false;
        }
        !root.children[(active_idx + 1)..]
            .iter()
            .filter_map(|id| snap.node(*id))
            .any(|n| n.visible && n.opacity > 0.0)
    }

    fn can_start_gpu_live_stroke(&self, snap: &DocumentSnapshot, erase: bool) -> bool {
        if !self.gpu_live_stroke_enabled
            || erase
            || !self.selection.is_empty()
            || self.editing_mask_layer.is_some()
            || !matches!(
                self.tool,
                ActiveTool::Pen
                    | ActiveTool::BinaryPen
                    | ActiveTool::Pencil
                    | ActiveTool::Marker
                    | ActiveTool::Airbrush
            )
            || self.brush_blending > 0.001
            || self.brush_pigment_mix > 1e-4
            || self.brush_radius < 16.0
        {
            return false;
        }
        self.is_top_normal_raster_layer(snap, false)
    }

    fn can_start_gpu_wet_mix(&self, snap: &DocumentSnapshot) -> bool {
        if !self.gpu_live_stroke_enabled
            || self.gpu_engine.is_none()
            || self.is_tiled_canvas()
            || matches!(self.tool, ActiveTool::Blur | ActiveTool::Liquify)
            || !self.selection.is_empty()
            || self.editing_mask_layer.is_some()
        {
            return false;
        }
        self.is_top_normal_raster_layer(snap, true)
    }

    #[allow(clippy::too_many_arguments)]
    fn start_wet_mix_or_smudge_stroke(
        &mut self,
        snap: &DocumentSnapshot,
        dx: f32,
        dy: f32,
        sx: f32,
        sy: f32,
        pressure: f32,
        timestamp_ms: f64,
        trigger_move: bool,
    ) {
        self.smudge_tiles.clear();
        self.smudge_sample_tiles.clear();
        self.smudge_touched.clear();
        self.smudge_state = SmudgeState::new();
        self.gpu_wet_mix_pending_dabs.clear();
        self.gpu_wet_mix_touched.clear();
        self.gpu_wet_mix_layer = None;
        self.gpu_wet_mix_seed_snapshot = None;
        self.gpu_wet_mix_sample_all = false;
        self.gpu_wet_mix_config = SmudgeConfig::default();
        self.gpu_liquify_session = None;
        self.gpu_liquify_layer = None;
        self.gpu_liquify_seed_snapshot = None;
        self.gpu_liquify_pending_dabs.clear();
        self.gpu_liquify_reblit_coords.clear();

        if self.tool == ActiveTool::Liquify && self.can_use_gpu_liquify(snap) {
            if let Some(gpu) = &self.gpu_engine {
                if let (Some(root), Some(node)) =
                    (snap.node(snap.root_id), snap.node(self.active_layer))
                {
                    if let (Some(active_idx), Some(blend_mode_id)) = (
                        root.children.iter().position(|&id| id == self.active_layer),
                        gpu_blend_mode_id(node.blend_mode),
                    ) {
                        let has_above = root.children[(active_idx + 1)..]
                            .iter()
                            .filter_map(|id| snap.node(*id))
                            .any(|n| {
                                n.visible
                                    && n.opacity > 0.0
                                    && !matches!(n.content, NodeContent::Ruler(_))
                            });
                        let session = gpu.begin_liquify_session(
                            (self.canvas_w, self.canvas_h),
                            self.overlay_dimensions(),
                            !self.selection.is_empty(),
                            node.lock_alpha,
                            has_above,
                            blend_mode_id,
                            node.opacity,
                        );
                        self.gpu_liquify_layer = Some(self.active_layer);
                        self.gpu_liquify_seed_snapshot = Some(snap.clone());
                        self.gpu_liquify_session = Some(session);
                        self.smudge_dirty = false;
                        self.drawing_active = true;
                        self.stabilizer = Stabilizer::from_sai2_level(self.stabilizer_level);
                        self.dab_gen.begin_stroke();
                        self.stroke_points_count = 0;
                        self.active_stroke_points.clear();
                        self.last_doc_pos = Some([dx, dy]);
                        return;
                    }
                }
            }
        }

        if self.can_start_gpu_wet_mix(snap) {
            if let Some(gpu) = &self.gpu_engine {
                let lock_alpha = snap.node(self.active_layer).is_some_and(|n| n.lock_alpha);
                let cfg = self.active_smudge_config();
                let sample_all = self.smudge_sample_all_layers;
                let tip = self.resolve_active_tip();
                let session = gpu.begin_wet_mix_session(
                    self.canvas_w,
                    self.canvas_h,
                    cfg,
                    lock_alpha,
                    sample_all,
                    None,
                    tip.as_ref(),
                );
                self.gpu_wet_mix_config = cfg;
                self.gpu_wet_mix_sample_all = sample_all;
                self.gpu_wet_mix_layer = Some(self.active_layer);
                self.gpu_wet_mix_seed_snapshot = Some(snap.clone());
                self.gpu_wet_mix_session = Some(session);
                self.smudge_dirty = false;
                self.drawing_active = true;
                self.stabilizer = Stabilizer::from_sai2_level(self.stabilizer_level);
                self.dab_gen.begin_stroke();
                self.stroke_points_count = 0;
                self.active_stroke_points.clear();
                self.last_doc_pos = Some([dx, dy]);
                if trigger_move {
                    self.move_pointer(sx, sy, pressure, timestamp_ms);
                }
                return;
            }
        }

        self.gpu_wet_mix_session = None;
        self.smudge_dirty = true;
        self.drawing_active = true;
        self.stabilizer = Stabilizer::from_sai2_level(self.stabilizer_level);
        self.dab_gen.begin_stroke();
        self.stroke_points_count = 0;
        self.active_stroke_points.clear();
        self.last_doc_pos = Some([dx, dy]);
        if trigger_move {
            self.move_pointer(sx, sy, pressure, timestamp_ms);
        }
    }

    fn collect_pending_gpu_wet_mix_tiles(&mut self, dabs: &[BrushDab]) -> Vec<PendingWetMixTile> {
        let Some(session) = &self.gpu_wet_mix_session else {
            return Vec::new();
        };
        let target_layer = self.gpu_wet_mix_layer.unwrap_or(self.active_layer);
        let grid_w = self.canvas_w.div_ceil(TILE_SIZE) as i32;
        let grid_h = self.canvas_h.div_ceil(TILE_SIZE) as i32;
        let mut missing = Vec::new();
        let mut seen = HashSet::new();
        for dab in dabs {
            let (min_tx, max_tx, min_ty, max_ty) = touched_tile_range_for_dab(dab);
            for ty in min_ty.max(0)..=max_ty.min(grid_h - 1) {
                for tx in min_tx.max(0)..=max_tx.min(grid_w - 1) {
                    let coord = TileCoord { x: tx, y: ty };
                    if seen.insert(coord) && !session.has_tile(coord) {
                        missing.push(coord);
                    }
                }
            }
        }
        if missing.is_empty() {
            return Vec::new();
        }
        let Some(snap) = self
            .gpu_wet_mix_seed_snapshot
            .clone()
            .or_else(|| self.router.store().snapshot("main").ok())
        else {
            return Vec::new();
        };
        let active_tiles = snap
            .node(target_layer)
            .and_then(|n| n.tiles())
            .cloned()
            .unwrap_or_default();
        let has_layers_below = snap
            .node(snap.root_id)
            .map(|root| {
                root.children
                    .iter()
                    .take_while(|&&id| id != target_layer)
                    .filter_map(|id| snap.node(*id))
                    .any(|n| n.visible && n.opacity > 0.0)
            })
            .unwrap_or(false);
        let pool = self.router.store().pool();
        let sample_all = self.gpu_wet_mix_sample_all;

        let mut out = Vec::with_capacity(missing.len());
        for coord in missing {
            let (ox, oy) = coord.pixel_origin();
            let rx0 = ox.max(0) as u32;
            let ry0 = oy.max(0) as u32;
            let rx1 = (ox + TILE_SIZE as i32).min(self.canvas_w as i32) as u32;
            let ry1 = (oy + TILE_SIZE as i32).min(self.canvas_h as i32) as u32;
            let roi = if rx1 > rx0 && ry1 > ry0 {
                Some(RectU32::new(rx0, ry0, rx1 - rx0, ry1 - ry0))
            } else {
                None
            };

            let before_tid = active_tiles.get(&coord).copied();
            self.gpu_wet_mix_baseline.entry(coord).or_insert(before_tid);
            let active_tile = before_tid
                .and_then(|tid| pool.get(tid))
                .map(|arc_buf| (*arc_buf).clone());

            let sample_tile = if sample_all {
                let mut buf = TileBuffer::new_empty();
                if let Some(roi) = roi {
                    let flat = composite_roi(&snap, pool, roi);
                    for py in 0..roi.height {
                        let ly = (roi.y + py) as i32 - oy;
                        for px in 0..roi.width {
                            let lx = (roi.x + px) as i32 - ox;
                            let i = ((py * roi.width + px) as usize) * 4;
                            let a = f32::from(flat[i + 3]) / 255.0;
                            if a > 1e-4 {
                                buf.set_pixel(
                                    lx as u32,
                                    ly as u32,
                                    [
                                        f32_to_u16(srgb_u8_to_linear(flat[i]) * a),
                                        f32_to_u16(srgb_u8_to_linear(flat[i + 1]) * a),
                                        f32_to_u16(srgb_u8_to_linear(flat[i + 2]) * a),
                                        f32_to_u16(a),
                                    ],
                                );
                            }
                        }
                    }
                }
                Some(buf)
            } else {
                None
            };

            // Explicitly mask target_layer's own tile to empty so compositor does NOT fall back to
            // the active layer and double-composite translucent strokes during GPU preview.
            let below_rgba8 = if has_layers_below {
                roi.map(|roi| {
                    let mut mask_override = HashMap::with_capacity(1);
                    mask_override.insert(coord, TileBuffer::new_empty());
                    composite_roi_with_layer_override(
                        &snap,
                        pool,
                        roi,
                        Some((target_layer, &mask_override)),
                    )
                })
            } else {
                None
            };

            self.gpu_wet_mix_touched.insert(coord);
            out.push(PendingWetMixTile {
                coord,
                active_tile,
                sample_tile,
                below_rgba8,
            });
        }
        out
    }

    fn can_use_gpu_brush(
        &self,
        _custom_tip: Option<&CustomBrushTip>,
        _selection: Option<&SelectionMask>,
        _dabs: &[saier_brush::BrushDab],
    ) -> bool {
        // `GpuEngine::dispatch_brush_dabs_on_tile` performs a synchronous `map_async` +
        // `device.poll(Wait)` round-trip per tile per pointer event, stalling the render thread
        // on brushes with radius >= 24px. Lock-free multithreaded CPU tile rasterization in
        // `paint_dabs_masked_with_assets` avoids CPU-GPU sync stalls until persistent GPU
        // scratch tile residency is wired in.
        false
    }

    fn swap_active_with_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        self.clear_fill_spread();
        let tab = &mut self.tabs[idx];
        std::mem::swap(&mut self.canvas_w, &mut tab.canvas_w);
        std::mem::swap(&mut self.canvas_h, &mut tab.canvas_h);
        std::mem::swap(&mut self.document_generation, &mut tab.document_generation);
        std::mem::swap(
            &mut self.current_project_path,
            &mut tab.current_project_path,
        );
        std::mem::swap(
            &mut self.last_loaded_file_fingerprint,
            &mut tab.last_loaded_file_fingerprint,
        );
        std::mem::swap(
            &mut self.last_loaded_file_meta,
            &mut tab.last_loaded_file_meta,
        );
        std::mem::swap(
            &mut self.external_conflict_path,
            &mut tab.external_conflict_path,
        );
        std::mem::swap(
            &mut self.autosave_session_path,
            &mut tab.autosave_session_path,
        );
        std::mem::swap(
            &mut self.restored_recovery_path,
            &mut tab.restored_recovery_path,
        );
        std::mem::swap(self.router.store_mut(), &mut tab.store);
        std::mem::swap(&mut self.active_layer, &mut tab.active_layer);
        std::mem::swap(&mut self.selected_layers, &mut tab.selected_layers);
        std::mem::swap(&mut self.zoom, &mut tab.zoom);
        std::mem::swap(&mut self.pan, &mut tab.pan);
        std::mem::swap(&mut self.rotation_rad, &mut tab.rotation_rad);
        std::mem::swap(&mut self.flip_h, &mut tab.flip_h);
        std::mem::swap(&mut self.selection, &mut tab.selection);
        std::mem::swap(&mut self.timelapse, &mut tab.timelapse);
        std::mem::swap(&mut self.trajectory, &mut tab.trajectory);
        std::mem::swap(
            &mut self.last_saved_commit_id,
            &mut tab.last_saved_commit_id,
        );
        std::mem::swap(
            &mut self.last_autosave_commit_id,
            &mut tab.last_autosave_commit_id,
        );
        std::mem::swap(&mut self.bridge_slot_layers, &mut tab.bridge_slot_layers);
        std::mem::swap(
            &mut self.bridge_depth_split_t,
            &mut tab.bridge_depth_split_t,
        );
        std::mem::swap(&mut self.bridge_last_shaded, &mut tab.bridge_last_shaded);
        std::mem::swap(&mut self.bridge_last_depth, &mut tab.bridge_last_depth);
        std::mem::swap(&mut self.perspective_enabled, &mut tab.perspective_enabled);
        std::mem::swap(
            &mut self.perspective_source_label,
            &mut tab.perspective_source_label,
        );
        std::mem::swap(&mut self.perspective_guide, &mut tab.perspective_guide);
        std::mem::swap(&mut self.focused_ruler_layer, &mut tab.focused_ruler_layer);
        std::mem::swap(&mut self.focus_transitions, &mut tab.focus_transitions);
        std::mem::swap(
            &mut self.last_sai2_import_report,
            &mut tab.last_sai2_import_report,
        );
    }

    fn refresh_after_tab_switch(&mut self) {
        self.active_ruler_drag = None;
        self.ruler_preview = None;
        self.drawing_active = false;
        self.stroke_start_doc = None;
        self.hovered_ruler_handle = None;
        let (ow, oh) = self.overlay_dimensions();
        let len = (ow as usize) * (oh as usize) * 4;
        if self.overlay_rgba.len() != len {
            self.overlay_rgba = vec![0u8; len];
        } else {
            self.overlay_rgba.fill(0);
        }
        self.overlay_prev_bounds = None;
        self.overlay_dirty_rect = None;
        self.committed_rgba_cache.clear();
        self.navigator_dirty_rects.clear();
        self.navigator_needs_full_rebuild = true;
        self.layer_thumb_keys.clear();
        self.free_transform = None;
        self.live_session = None;
        self.active_vector_freehand = None;
        self.active_vector_curve.clear();
        self.selected_vector_anchor = None;
        self.selected_vector_strokes.clear();
        self.active_proposal_id = None;
        self.filter_preview = None;
        self.clear_fill_spread();
        self.active_layer_cache.invalidate();
        self.live_dirty_tiles.clear();
        self.tiled_dirty_coords.clear();
        self.tiled_all_dirty = true;
        self.tiled_streaming_pending = false;
        self.pending_hover_points.clear();
        self.last_hover_doc_pos = None;
        self.reset_gpu_live_stroke();
        self.rebuild_selection_contours();
        self.overlay_dirty = true;
        self.committed_dirty = true;
        self.refresh_layer_thumbnails();
        self.refresh_navigator_thumbnail();
        self.refresh_bridge_export_cache();
    }

    fn new_document_tab(&mut self, width: u32, height: u32, viewport_w: f32, viewport_h: f32) {
        self.swap_active_with_tab(self.active_tab_index);
        let tab_num = self.next_tab_id;
        self.next_tab_id += 1;
        let placeholder_gen = self.next_document_generation;
        self.next_document_generation = self.next_document_generation.saturating_add(1);
        let title = format!("{} {}", self.locale.pick("未命名", "Untitled"), tab_num);
        self.tabs.push(DocumentTabSnapshot::placeholder(
            tab_num,
            placeholder_gen,
            title,
            self.timelapse_enabled,
        ));
        self.active_tab_index = self.tabs.len() - 1;
        let autosave_root = self.effective_autosave_dir();
        self.autosave_session_path = next_autosave_session_path_in_dir(&autosave_root);
        self.restored_recovery_path = None;
        self.reset_to_new_canvas(width, height, viewport_w, viewport_h);
        self.status_message = format!(
            "{} ({}×{})",
            self.locale.pick("已新建文档标签页", "New document tab"),
            self.canvas_w,
            self.canvas_h
        );
    }

    fn switch_document_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() || idx == self.active_tab_index {
            return;
        }
        self.commit_text_edit();
        self.swap_active_with_tab(self.active_tab_index);
        self.swap_active_with_tab(idx);
        self.active_tab_index = idx;
        self.refresh_after_tab_switch();
        if let Some(tab) = self.tabs.get(idx) {
            self.status_message = format!(
                "{}: {}",
                self.locale.pick("切换文档", "Switched document"),
                tab.title
            );
        }
    }

    fn close_document_tab(&mut self, idx: usize) {
        if self.tabs.len() <= 1 || idx >= self.tabs.len() {
            return;
        }
        if self.tabs.get(idx).map(|t| t.id) == self.pending_close_tab_id {
            self.pending_close_tab_id = None;
        }
        if idx == self.active_tab_index {
            remove_tab_autosave_files(
                &self.autosave_session_path,
                &mut self.restored_recovery_path,
            );
            let next_idx = if idx + 1 < self.tabs.len() {
                idx + 1
            } else {
                idx - 1
            };
            self.swap_active_with_tab(next_idx);
            self.tabs.remove(idx);
            self.active_tab_index = if next_idx > idx {
                next_idx - 1
            } else {
                next_idx
            };
            self.refresh_after_tab_switch();
        } else {
            if let Some(tab) = self.tabs.get_mut(idx) {
                remove_tab_autosave_files(
                    &tab.autosave_session_path,
                    &mut tab.restored_recovery_path,
                );
            }
            self.tabs.remove(idx);
            if idx < self.active_tab_index {
                self.active_tab_index -= 1;
            }
        }
    }

    /// Returns `(width, height, rgba_bytes, revision)` for the floating reference image window.
    #[must_use]
    pub fn reference_image_pixels(&self) -> (u32, u32, &[u8], u64) {
        (
            self.ref_image.width,
            self.ref_image.height,
            &self.ref_image.rgba,
            self.ref_image.revision,
        )
    }

    /// Advances frame animation playback when enabled and playing. Returns `true` if frame changed.
    pub fn tick_animation(&mut self, dt_secs: f32) -> bool {
        if !self.animation.enabled || !self.animation.playing {
            return false;
        }
        let frame_count = self.collect_animation_frame_ids().len();
        if frame_count <= 1 {
            return false;
        }
        let interval = 1.0 / self.animation.fps.max(1.0);
        self.animation.accumulator_sec += dt_secs.max(0.0);
        if self.animation.accumulator_sec < interval {
            return false;
        }
        self.animation.accumulator_sec %= interval;
        let next = (self.animation.current_frame + 1) % frame_count;
        self.select_animation_frame(next);
        true
    }

    fn apply_liquify_step(&mut self, center: [f32; 2], delta: [f32; 2]) {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return;
        };
        let Some(node) = snap.node(self.active_layer) else {
            return;
        };
        let lock_alpha = node.lock_alpha;
        let Some(base_tiles) = node.tiles() else {
            return;
        };
        let radius = self.brush_radius.max(4.0);
        let pad_r = radius * 1.85 + 8.0;
        let (min_tx, max_tx, min_ty, max_ty) =
            touched_tile_range_for_disk(center[0], center[1], pad_r);
        let pool = self.router.store().pool();
        for ty in min_ty..=max_ty {
            for tx in min_tx..=max_tx {
                let coord = TileCoord { x: tx, y: ty };
                self.smudge_tiles.entry(coord).or_insert_with(|| {
                    base_tiles
                        .get(&coord)
                        .and_then(|id| pool.get(*id))
                        .map(|arc| (*arc).clone())
                        .unwrap_or_default()
                });
            }
        }
        let sel_ref = (!self.selection.is_empty()).then_some(&self.selection);
        let touched = apply_liquify_dab(
            &mut self.smudge_tiles,
            center,
            delta,
            LiquifyParams {
                mode: self.liquify_mode,
                radius,
                strength: self.liquify_strength,
            },
            sel_ref,
            lock_alpha,
            (self.canvas_w, self.canvas_h),
        );
        for coord in touched {
            self.smudge_touched.insert(coord);
        }
        self.accumulate_dab_dirty(center[0], center[1], radius + 3.0);
    }

    fn load_reference_image(&mut self, path: &Path) {
        let loc = self.locale;
        match decode_image_file_to_rgba8(path) {
            Ok((w, h, rgba)) => {
                self.ref_image.width = w;
                self.ref_image.height = h;
                self.ref_image.rgba = rgba;
                self.ref_image.path = Some(path.display().to_string());
                self.ref_image.visible = true;
                self.ref_image.revision = self.ref_image.revision.wrapping_add(1);
                self.status_message = format!(
                    "{}: {} ({}×{})",
                    loc.pick("已载入参考图", "Loaded reference image"),
                    path.display(),
                    w,
                    h
                );
            }
            Err(e) => {
                self.status_message = format!(
                    "{}: {e}",
                    loc.pick("读取参考图失败", "Reference load failed")
                );
            }
        }
    }

    fn pick_reference_color(&mut self, x: u32, y: u32) {
        if self.ref_image.rgba.is_empty() || x >= self.ref_image.width || y >= self.ref_image.height
        {
            return;
        }
        let sx = if self.ref_image.flip_h {
            self.ref_image.width - 1 - x
        } else {
            x
        };
        let i = ((y * self.ref_image.width + sx) as usize) * 4;
        let mut r = srgb_u8_to_linear(self.ref_image.rgba[i]);
        let mut g = srgb_u8_to_linear(self.ref_image.rgba[i + 1]);
        let mut b = srgb_u8_to_linear(self.ref_image.rgba[i + 2]);
        if self.ref_image.grayscale {
            let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            r = lum;
            g = lum;
            b = lum;
        }
        let c = [r, g, b, 1.0];
        self.color = c;
        self.transparent_erase_mode = false;
        self.push_recent_color(c);
    }

    fn collect_animation_frame_ids(&self) -> Vec<NodeId> {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return Vec::new();
        };
        let Some(root) = snap.node(snap.root_id) else {
            return Vec::new();
        };
        root.children
            .iter()
            .copied()
            .filter(|&cid| {
                snap.node(cid)
                    .is_some_and(|n| n.semantic.role != SemanticRole::Background)
            })
            .collect()
    }

    fn build_animation_view_model(&self) -> AnimationViewModel {
        let Ok(snap) = self.router.store().snapshot("main") else {
            return AnimationViewModel {
                enabled: self.animation.enabled,
                playing: false,
                fps: self.animation.fps,
                current_frame: 0,
                frame_count: 0,
                frame_ids: Vec::new(),
                frame_names: Vec::new(),
                onion_skin_enabled: self.animation.onion_skin_enabled,
                onion_skin_opacity: self.animation.onion_skin_opacity,
            };
        };
        let frame_ids = self.collect_animation_frame_ids();
        let frame_names = frame_ids
            .iter()
            .filter_map(|id| snap.node(*id).map(|n| n.name.clone()))
            .collect();
        let count = frame_ids.len();
        AnimationViewModel {
            enabled: self.animation.enabled,
            playing: self.animation.playing,
            fps: self.animation.fps,
            current_frame: self.animation.current_frame.min(count.saturating_sub(1)),
            frame_count: count,
            frame_ids,
            frame_names,
            onion_skin_enabled: self.animation.onion_skin_enabled,
            onion_skin_opacity: self.animation.onion_skin_opacity,
        }
    }

    fn select_animation_frame(&mut self, idx: usize) {
        let frame_ids = self.collect_animation_frame_ids();
        if frame_ids.is_empty() {
            self.animation.current_frame = 0;
            return;
        }
        let clamped = idx.min(frame_ids.len() - 1);
        self.animation.current_frame = clamped;
        let active_fid = frame_ids[clamped];
        let cmds: Vec<KernelCommand> = frame_ids
            .iter()
            .map(|&fid| {
                KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                    node_id: fid,
                    patch: NodePropsPatch {
                        visible: Some(fid == active_fid),
                        ..Default::default()
                    },
                })
            })
            .collect();
        let _ = self.router.store_mut().commit(
            "main",
            "切换动画帧",
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: "Switch Frame".to_owned(),
                author: AuthorKind::Human,
                commands: cmds,
            },
        );
        self.active_layer = active_fid;
        self.committed_dirty = true;
    }

    fn add_animation_frame(&mut self, duplicate_current: bool) {
        self.animation.enabled = true;
        let frame_ids = self.collect_animation_frame_ids();
        if duplicate_current {
            if let Some(&fid) = frame_ids.get(self.animation.current_frame) {
                self.duplicate_layer(fid);
            } else {
                self.add_layer_by_kind(NodeKind::Raster, "Frame");
            }
        } else {
            let n = frame_ids.len() + 1;
            let name = format!("{} {n}", self.locale.pick("帧", "Frame"));
            self.add_layer_by_kind(NodeKind::Raster, &name);
        }
        let next_frames = self.collect_animation_frame_ids();
        if let Some(pos) = next_frames.iter().position(|&id| id == self.active_layer) {
            self.select_animation_frame(pos);
        }
    }

    fn delete_animation_frame(&mut self) {
        let frame_ids = self.collect_animation_frame_ids();
        if frame_ids.len() <= 1 {
            return;
        }
        let cur = self.animation.current_frame.min(frame_ids.len() - 1);
        let target = frame_ids[cur];
        self.delete_layer(target);
        let next_idx = cur.min(frame_ids.len() - 2);
        self.select_animation_frame(next_idx);
    }

    fn add_layer_by_kind(&mut self, kind: NodeKind, name: &str) {
        let nid = self.router.store_mut().alloc_node_id();
        if self
            .router
            .store_mut()
            .commit(
                "main",
                name,
                AuthorKind::Human,
                KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                    id: nid,
                    parent: NodeId(0),
                    index: None,
                    name: name.to_owned(),
                    kind,
                    semantic: SemanticMeta::default(),
                }),
            )
            .is_ok()
        {
            self.active_layer = nid;
            self.committed_dirty = true;
            self.refresh_layer_thumbnails();
        }
    }

    fn blend_onion_skin_overlay(&self, snap: &DocumentSnapshot, rgba: &mut [u8]) {
        self.blend_onion_skin_overlay_roi(
            snap,
            RectU32::new(0, 0, self.canvas_w, self.canvas_h),
            rgba,
        );
    }

    fn blend_onion_skin_overlay_roi(
        &self,
        snap: &DocumentSnapshot,
        rect: RectU32,
        rgba: &mut [u8],
    ) {
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let frame_ids = self.collect_animation_frame_ids();
        if frame_ids.len() <= 1 {
            return;
        }
        let cur = self.animation.current_frame.min(frame_ids.len() - 1);
        let tint_alpha = (self.animation.onion_skin_opacity * 0.45).clamp(0.02, 0.45);
        let pool = self.router.store().pool();
        let rx0 = rect.x as i32;
        let ry0 = rect.y as i32;
        let rx1 = rect.x.saturating_add(rect.width).min(self.canvas_w) as i32;
        let ry1 = rect.y.saturating_add(rect.height).min(self.canvas_h) as i32;

        let neighbors = [
            (cur.checked_sub(1).map(|i| frame_ids[i]), [235u8, 72, 72]),
            (frame_ids.get(cur + 1).copied(), [64u8, 145, 245]),
        ];

        for (fid_opt, tint) in neighbors {
            let Some(fid) = fid_opt else {
                continue;
            };
            let Some(node) = snap.node(fid) else {
                continue;
            };
            let Some(tiles) = node.tiles() else {
                continue;
            };
            for (&coord, &tid) in tiles.iter() {
                let (ox, oy) = coord.pixel_origin();
                let x0 = ox.max(rx0);
                let y0 = oy.max(ry0);
                let x1 = (ox + TILE_SIZE as i32).min(rx1);
                let y1 = (oy + TILE_SIZE as i32).min(ry1);
                if x0 >= x1 || y0 >= y1 {
                    continue;
                }
                let Some(tile) = pool.get(tid) else {
                    continue;
                };
                if tile.is_empty() {
                    continue;
                }
                for py in y0..y1 {
                    let ly = (py - oy) as u32;
                    let row = ((py - ry0) as usize) * (rect.width as usize);
                    for px in x0..x1 {
                        let lx = (px - ox) as u32;
                        let a = u16_to_f32(tile.get_pixel(lx, ly)[3]);
                        if a <= 0.05 {
                            continue;
                        }
                        let w = (a * tint_alpha).clamp(0.0, 0.45);
                        let i = (row + ((px - rx0) as usize)) * 4;
                        rgba[i] = ((f32::from(rgba[i]) * (1.0 - w)) + f32::from(tint[0]) * w)
                            .round() as u8;
                        rgba[i + 1] = ((f32::from(rgba[i + 1]) * (1.0 - w))
                            + f32::from(tint[1]) * w)
                            .round() as u8;
                        rgba[i + 2] = ((f32::from(rgba[i + 2]) * (1.0 - w))
                            + f32::from(tint[2]) * w)
                            .round() as u8;
                    }
                }
            }
        }
    }
}

fn patch_fill_rect_into_tile(
    tx: u32,
    ty: u32,
    valid_w: u32,
    valid_h: u32,
    tile_rgba: &mut [u8],
    fill_rect: RectU32,
    fill_rgba: &[u8],
) {
    if fill_rect.width == 0
        || fill_rect.height == 0
        || fill_rgba.len() != (fill_rect.width as usize) * (fill_rect.height as usize) * 4
    {
        return;
    }
    let tile_x0 = tx * TILE_SIZE;
    let tile_y0 = ty * TILE_SIZE;
    let ix0 = tile_x0.max(fill_rect.x);
    let iy0 = tile_y0.max(fill_rect.y);
    let ix1 = (tile_x0 + valid_w).min(fill_rect.x.saturating_add(fill_rect.width));
    let iy1 = (tile_y0 + valid_h).min(fill_rect.y.saturating_add(fill_rect.height));
    if ix0 >= ix1 || iy0 >= iy1 {
        return;
    }
    let span_bytes = ((ix1 - ix0) as usize) * 4;
    for y in iy0..iy1 {
        let src_start = (((y - fill_rect.y) as usize) * (fill_rect.width as usize)
            + ((ix0 - fill_rect.x) as usize))
            * 4;
        let dst_start =
            (((y - tile_y0) as usize) * (valid_w as usize) + ((ix0 - tile_x0) as usize)) * 4;
        tile_rgba[dst_start..dst_start + span_bytes]
            .copy_from_slice(&fill_rgba[src_start..src_start + span_bytes]);
    }
}

fn point_to_segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> (f32, [f32; 2]) {
    let abx = b[0] - a[0];
    let aby = b[1] - a[1];
    let len_sq = abx * abx + aby * aby;
    if len_sq <= 1e-6 {
        return ((p[0] - a[0]).hypot(p[1] - a[1]), a);
    }
    let t = (((p[0] - a[0]) * abx + (p[1] - a[1]) * aby) / len_sq).clamp(0.0, 1.0);
    let proj = [a[0] + abx * t, a[1] + aby * t];
    ((p[0] - proj[0]).hypot(p[1] - proj[1]), proj)
}

fn rect_u32_union(a: RectU32, b: RectU32) -> RectU32 {
    let x0 = a.x.min(b.x);
    let y0 = a.y.min(b.y);
    let x1 = a.x.saturating_add(a.width).max(b.x.saturating_add(b.width));
    let y1 =
        a.y.saturating_add(a.height)
            .max(b.y.saturating_add(b.height));
    RectU32::new(x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0))
}

fn split_preview_dimensions(canvas_w: u32, canvas_h: u32) -> (u32, u32) {
    let max_dim = canvas_w.max(canvas_h).max(1);
    if max_dim <= 512 {
        (canvas_w, canvas_h)
    } else if canvas_w >= canvas_h {
        (512, ((canvas_h * 512) / canvas_w).max(1))
    } else {
        (((canvas_w * 512) / canvas_h).max(1), 512)
    }
}

fn convert_rgba_rect_grayscale(buf: &mut [u8], stride_w: u32, x0: u32, y0: u32, x1: u32, y1: u32) {
    for y in y0..y1 {
        let row = (y as usize) * (stride_w as usize);
        for x in x0..x1 {
            let idx = (row + (x as usize)) * 4;
            let lum = (0.2126 * f32::from(buf[idx])
                + 0.7152 * f32::from(buf[idx + 1])
                + 0.0722 * f32::from(buf[idx + 2]))
            .round()
            .clamp(0.0, 255.0) as u8;
            buf[idx] = lum;
            buf[idx + 1] = lum;
            buf[idx + 2] = lum;
        }
    }
}

fn build_split_preview_rgba(
    canvas_w: u32,
    canvas_h: u32,
    gray: bool,
    full: &[u8],
) -> Option<(u32, u32, Vec<u8>)> {
    if canvas_w == 0 || canvas_h == 0 || full.len() < (canvas_w as usize) * (canvas_h as usize) * 4
    {
        return None;
    }
    let (sw, sh) = split_preview_dimensions(canvas_w, canvas_h);
    let mut buf = saier_scene::downsample_rgba8_area(full, canvas_w, canvas_h, sw, sh);
    if gray {
        convert_rgba_rect_grayscale(&mut buf, sw, 0, 0, sw, sh);
    }
    Some((sw, sh, buf))
}

fn collect_layer_ids_recursive(snap: &DocumentSnapshot, parent_id: NodeId, out: &mut Vec<NodeId>) {
    let Some(parent) = snap.node(parent_id) else {
        return;
    };
    for &cid in parent.children.iter().rev() {
        out.push(cid);
        collect_layer_ids_recursive(snap, cid, out);
    }
}

fn is_node_ancestor(snap: &DocumentSnapshot, candidate_ancestor: NodeId, target: NodeId) -> bool {
    let mut cur = snap.node(target).and_then(|n| n.parent);
    while let Some(pid) = cur {
        if pid == candidate_ancestor {
            return true;
        }
        cur = snap.node(pid).and_then(|n| n.parent);
    }
    false
}

fn build_aspect_thumbnail_rgba(
    canvas_w: u32,
    canvas_h: u32,
    full: &[u8],
    max_dim: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    if canvas_w == 0 || canvas_h == 0 || max_dim == 0 {
        return None;
    }
    let expected = (canvas_w as usize)
        .checked_mul(canvas_h as usize)?
        .checked_mul(4)?;
    if full.len() != expected {
        return None;
    }
    let (tw, th) = if canvas_w >= canvas_h {
        (
            max_dim.min(canvas_w).max(1),
            ((u64::from(canvas_h) * u64::from(max_dim.min(canvas_w))) / u64::from(canvas_w)).max(1)
                as u32,
        )
    } else {
        (
            ((u64::from(canvas_w) * u64::from(max_dim.min(canvas_h))) / u64::from(canvas_h)).max(1)
                as u32,
            max_dim.min(canvas_h).max(1),
        )
    };
    let mut buf = vec![0u8; (tw as usize) * (th as usize) * 4];
    for ty in 0..th {
        let sy0 = ((u64::from(ty) * u64::from(canvas_h)) / u64::from(th)) as u32;
        let sy1 = (((u64::from(ty + 1) * u64::from(canvas_h)) / u64::from(th)) as u32)
            .max(sy0 + 1)
            .min(canvas_h);
        for tx in 0..tw {
            let sx0 = ((u64::from(tx) * u64::from(canvas_w)) / u64::from(tw)) as u32;
            let sx1 = (((u64::from(tx + 1) * u64::from(canvas_w)) / u64::from(tw)) as u32)
                .max(sx0 + 1)
                .min(canvas_w);
            let mut sum_r = 0f32;
            let mut sum_g = 0f32;
            let mut sum_b = 0f32;
            let mut count = 0u32;
            let step_y = ((sy1 - sy0) / 4).max(1);
            let step_x = ((sx1 - sx0) / 4).max(1);
            let mut sy = sy0;
            while sy < sy1 {
                let mut sx = sx0;
                while sx < sx1 {
                    let i = ((sy * canvas_w + sx) as usize) * 4;
                    let a = f32::from(full[i + 3]) / 255.0;
                    let inv = 1.0 - a;
                    sum_r += f32::from(full[i]) * a + 250.0 * inv;
                    sum_g += f32::from(full[i + 1]) * a + 250.0 * inv;
                    sum_b += f32::from(full[i + 2]) * a + 252.0 * inv;
                    count += 1;
                    sx += step_x;
                }
                sy += step_y;
            }
            let denom = count.max(1) as f32;
            let dst = ((ty * tw + tx) as usize) * 4;
            buf[dst] = (sum_r / denom).round().clamp(0.0, 255.0) as u8;
            buf[dst + 1] = (sum_g / denom).round().clamp(0.0, 255.0) as u8;
            buf[dst + 2] = (sum_b / denom).round().clamp(0.0, 255.0) as u8;
            buf[dst + 3] = 255;
        }
    }
    Some((tw, th, buf))
}

fn encode_rgba_to_png_bytes(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    saier_storage::encode_rgba8_to_compact_png(rgba, width, height).ok()
}

impl Drop for StudioController {
    fn drop(&mut self) {
        if !self.has_unsaved_changes() {
            remove_tab_autosave_files(
                &self.autosave_session_path,
                &mut self.restored_recovery_path,
            );
        } else {
            release_claimed_recovery_path(&self.autosave_session_path);
            if let Some(p) = self.restored_recovery_path.take() {
                release_claimed_recovery_path(&p);
            }
        }
        let active_idx = self.active_tab_index;
        for (idx, tab) in self.tabs.iter_mut().enumerate() {
            if idx == active_idx {
                continue;
            }
            let tab_dirty = tab.store.head_commit_id("main").ok() != tab.last_saved_commit_id;
            if !tab_dirty {
                remove_tab_autosave_files(
                    &tab.autosave_session_path,
                    &mut tab.restored_recovery_path,
                );
            } else {
                release_claimed_recovery_path(&tab.autosave_session_path);
                if let Some(p) = tab.restored_recovery_path.take() {
                    release_claimed_recovery_path(&p);
                }
            }
        }
        if let Some(p) = self.autosave_available_path.take() {
            release_claimed_recovery_path(&p);
        }
    }
}

fn remove_tab_autosave_files(session_path: &Path, restored_path: &mut Option<PathBuf>) {
    remove_autosave_bundle(session_path);
    release_claimed_recovery_path(session_path);
    if let Some(p) = restored_path.take() {
        remove_autosave_bundle(&p);
        release_claimed_recovery_path(&p);
    }
}

fn persist_tab_timelapse_and_trajectory(
    db: &mut SaierProjectDb,
    timelapse: &TimelapseRecorder,
    trajectory: &TrajectoryRecorder,
) -> Result<(usize, usize), String> {
    let frames = timelapse.flush_and_collect();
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
    db.replace_timelapse_frames(&stored)
        .map_err(|e| e.to_string())?;
    let blob = trajectory.encode_zstd().map_err(|e| e.to_string())?;
    let traj_bytes = blob.len();
    db.save_trajectory_blob(&blob).map_err(|e| e.to_string())?;
    Ok((stored.len(), traj_bytes))
}

fn write_autosave_snapshot(
    path: &Path,
    store: &DocumentStore,
    timelapse: &TimelapseRecorder,
    trajectory: &TrajectoryRecorder,
) -> bool {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() && std::fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    let staging = temp_staging_project_path(path);
    remove_autosave_bundle(&staging);
    let ok = (|| -> Result<(), String> {
        let mut db = SaierProjectDb::open(&staging).map_err(|e| e.to_string())?;
        db.save_store(store).map_err(|e| e.to_string())?;
        persist_tab_timelapse_and_trajectory(&mut db, timelapse, trajectory)?;
        db.checkpoint_and_close().map_err(|e| e.to_string())?;
        remove_sqlite_sidecars_only(&staging);
        std::fs::rename(&staging, path).map_err(|e| e.to_string())?;
        Ok(())
    })()
    .is_ok();
    if !ok {
        remove_autosave_bundle(&staging);
    }
    ok
}

fn try_reserve_new_project_file(
    candidate: &Path,
) -> Result<Option<ProjectFileIdentity>, std::io::Error> {
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(candidate)
    {
        Ok(file) => {
            let ident = saier_storage::file_identity_from_handle(&file)
                .map_err(|e| std::io::Error::other(e.to_string()))?;
            Ok(Some(ident))
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(None),
        Err(err) => Err(err),
    }
}

fn reserve_non_colliding_project_path_in_dir(
    dir: &Path,
    tab_id: u64,
    single_tab: bool,
) -> Result<(PathBuf, ProjectFileIdentity), std::io::Error> {
    if single_tab && tab_id == 1 {
        let default_path = dir.join(DEFAULT_PROJECT_PATH);
        if let Some(ident) = try_reserve_new_project_file(&default_path)? {
            return Ok((default_path, ident));
        }
        for suffix in 1u64..=10_000 {
            let candidate = dir.join(format!("saier-studio-project-{suffix}.saier"));
            if let Some(ident) = try_reserve_new_project_file(&candidate)? {
                return Ok((candidate, ident));
            }
        }
    } else {
        for suffix in 1u64..=10_000 {
            let candidate = if suffix == 1 {
                dir.join(format!("saier-studio-project-tab-{tab_id}.saier"))
            } else {
                dir.join(format!("saier-studio-project-tab-{tab_id}-{suffix}.saier"))
            };
            if let Some(ident) = try_reserve_new_project_file(&candidate)? {
                return Ok((candidate, ident));
            }
        }
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    for attempt in 0u64..=10_000 {
        let fallback = dir.join(format!(
            "saier-studio-project-tab-{tab_id}-{nanos}-{attempt}.saier"
        ));
        if let Some(ident) = try_reserve_new_project_file(&fallback)? {
            return Ok((fallback, ident));
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "exhausted non-colliding project path reservation candidates",
    ))
}

fn reserve_non_colliding_project_path(
    tab_id: u64,
    single_tab: bool,
) -> Result<(PathBuf, ProjectFileIdentity), std::io::Error> {
    reserve_non_colliding_project_path_in_dir(Path::new("."), tab_id, single_tab)
}

#[doc(hidden)]
pub fn next_non_colliding_project_path_in_dir(
    dir: &Path,
    tab_id: u64,
    single_tab: bool,
) -> Result<PathBuf, std::io::Error> {
    reserve_non_colliding_project_path_in_dir(dir, tab_id, single_tab).map(|(p, _)| p)
}

fn next_autosave_session_path_in_dir(dir: &Path) -> PathBuf {
    static NEXT_SESSION_SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = NEXT_SESSION_SEQ.fetch_add(1, Ordering::Relaxed);
    dir.join(format!("session-{}-{seq}.saier", std::process::id()))
}

fn next_autosave_session_path() -> PathBuf {
    next_autosave_session_path_in_dir(&autosave_dir())
}

fn parse_session_pid(file_name: &str) -> Option<u32> {
    let rest = file_name.strip_prefix("session-")?.strip_suffix(".saier")?;
    let (pid_str, _seq) = rest.split_once('-')?;
    pid_str.parse::<u32>().ok()
}

#[cfg(unix)]
fn is_process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    let Ok(pid_i32) = i32::try_from(pid) else {
        return false;
    };
    // SAFETY: `kill(pid, 0)` performs a signal-0 existence check without delivering any signal.
    let rc = unsafe { kill(pid_i32, 0) };
    if rc == 0 {
        return true;
    }
    // POSIX EPERM (= 1): process exists under another UID.
    std::io::Error::last_os_error().raw_os_error() == Some(1)
}

#[cfg(windows)]
fn is_process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const STILL_ACTIVE: u32 = 259;
    const ERROR_ACCESS_DENIED: u32 = 5;
    extern "system" {
        fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> isize;
        fn GetExitCodeProcess(process: isize, exit_code: *mut u32) -> i32;
        fn CloseHandle(object: isize) -> i32;
        fn GetLastError() -> u32;
    }
    // SAFETY: Win32 query handle opened and closed deterministically when non-null.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle == 0 {
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        let mut exit_code: u32 = 0;
        let ok = GetExitCodeProcess(handle, &mut exit_code);
        CloseHandle(handle);
        ok != 0 && exit_code == STILL_ACTIVE
    }
}

#[cfg(all(not(unix), not(windows)))]
fn is_process_alive(_pid: u32) -> bool {
    true
}

fn claimed_recovery_paths() -> &'static Mutex<HashSet<PathBuf>> {
    static CLAIMED: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    CLAIMED.get_or_init(|| Mutex::new(HashSet::new()))
}

fn claim_orphaned_recovery_path(own_session_path: &Path) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    let dir = autosave_dir();
    let own_pid = std::process::id();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p == own_session_path {
                continue;
            }
            let Some(name) = p.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if let Some(pid) = parse_session_pid(name) {
                if pid != own_pid && !is_process_alive(pid) && p.is_file() {
                    candidates.push(p);
                }
            }
        }
    }
    candidates.sort();
    let legacy = autosave_project_path();
    if legacy.is_file() {
        candidates.push(legacy);
    }

    let mut guard = claimed_recovery_paths().lock().ok()?;
    for candidate in candidates {
        if !guard.contains(&candidate) {
            guard.insert(candidate.clone());
            return Some(candidate);
        }
    }
    None
}

fn release_claimed_recovery_path(path: &Path) {
    if let Ok(mut guard) = claimed_recovery_paths().lock() {
        guard.remove(path);
    }
}

fn cleanup_reserved_empty_file(path: &Path, expected_identity: Option<&ProjectFileIdentity>) {
    let Some(expected) = expected_identity else {
        return;
    };
    if std::fs::metadata(path).is_ok_and(|m| m.len() == 0)
        && canonical_file_identity(path).ok().as_ref() == Some(expected)
    {
        let _ = std::fs::remove_file(path);
    }
}

fn desktop_node_effective_visible(snap: &DocumentSnapshot, node_id: NodeId) -> bool {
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

fn desktop_collect_subtree_ids(snap: &DocumentSnapshot, root: NodeId) -> Vec<NodeId> {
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

fn desktop_layer_z_index(snap: &DocumentSnapshot, target: NodeId) -> Option<i32> {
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

fn temp_staging_project_path(path: &Path) -> PathBuf {
    static NEXT_STAGE_SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = NEXT_STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("project.saier");
    let staging_name = format!(
        ".{file_name}.staging-{}-{nanos}-{seq}.tmp",
        std::process::id()
    );
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(staging_name),
        _ => PathBuf::from(staging_name),
    }
}

fn remove_sqlite_sidecars_only(path: &Path) {
    let mut wal = path.as_os_str().to_os_string();
    wal.push("-wal");
    let _ = std::fs::remove_file(PathBuf::from(wal));
    let mut shm = path.as_os_str().to_os_string();
    shm.push("-shm");
    let _ = std::fs::remove_file(PathBuf::from(shm));
}

fn remove_autosave_bundle(path: &Path) {
    let _ = std::fs::remove_file(path);
    remove_sqlite_sidecars_only(path);
}

/// Returns `true` if `path` exists locally or has an evicted sibling `.<name>.icloud` stub.
fn path_or_icloud_stub_exists(path: &Path) -> bool {
    if path.exists() {
        return true;
    }
    let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    if file_name.is_empty() || (file_name.starts_with('.') && file_name.ends_with(".icloud")) {
        return false;
    }
    let Some(parent) = path.parent() else {
        return false;
    };
    parent.join(format!(".{file_name}.icloud")).exists()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SyncDomain {
    Brushes,
    Swatches,
    Keymap,
    Stylus,
}

impl SyncDomain {
    const ALL: [Self; 4] = [Self::Brushes, Self::Swatches, Self::Keymap, Self::Stylus];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveConflictPolicy {
    Checked,
    NoClobber,
    ForceOverwrite,
}

/// Metadata fingerprint of a project file and any legacy WAL sidecar on disk.
type ProjectDiskMeta = (
    Option<ProjectFileIdentity>,
    u64,
    Option<std::time::SystemTime>,
    bool,
    u64,
    Option<std::time::SystemTime>,
);

/// Staged project bundle prepared off the destination volume for coordinated cloud publishing.
pub struct PendingCoordinatedSave {
    pub save_id: u64,
    pub tab_id: u64,
    pub target_doc_gen: u64,
    pub display_path: PathBuf,
    pub io_path: PathBuf,
    pub staging_dir: StagedProjectDir,
    pub staging_path: PathBuf,
    pub expected_fp: Option<Option<(u64, u64)>>,
    pub owned_empty_reservation: Option<ProjectFileIdentity>,
    pub saved_commit_id: Option<CommitId>,
    pub written_tiles: usize,
    pub tl_frames: usize,
    pub traj_bytes: usize,
    pub captured: Option<(u32, u32, Vec<u8>, Vec<u8>)>,
}

/// Serializable descriptor returned by [`StudioController::prepare_coordinated_save`] so an external
/// file coordinator (`NSFileCoordinator`) can publish `staging_path` onto `dest_path`.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct CoordinatedSavePrep {
    pub ok: bool,
    pub conflict: bool,
    pub error: Option<String>,
    pub save_id: u64,
    pub staging_path: String,
    pub dest_path: String,
    pub expected_fp_mode: String,
    pub expected_fp_len: Option<u64>,
    pub expected_fp_hash: Option<u64>,
}

/// Stateless outcome produced by [`publish_staged_project_checked`] inside an external file
/// coordinator (`NSFileCoordinator`) callback.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct CoordinatedPublishResult {
    pub outcome: String,
    pub new_fp_len: Option<u64>,
    pub new_fp_hash: Option<u64>,
    pub message: Option<String>,
}

/// Atomically publishes a staged `.saier` bundle to `dest_path` using lock + fingerprint checks.
///
/// Safe to execute on a background coordination thread while `MainActor` owns `StudioController`.
#[must_use]
pub fn publish_staged_project_checked(
    staging_path: &Path,
    dest_path: &Path,
    expected_fp_mode: &str,
    expected_fp_len: Option<u64>,
    expected_fp_hash: Option<u64>,
) -> CoordinatedPublishResult {
    let expected_fp = match expected_fp_mode {
        "none" => None,
        "absent" => Some(None),
        "present" => match (expected_fp_len, expected_fp_hash) {
            (Some(len), Some(hash)) => Some(Some((len, hash))),
            _ => {
                return CoordinatedPublishResult {
                    outcome: "error".to_owned(),
                    new_fp_len: None,
                    new_fp_hash: None,
                    message: Some("incomplete 'present' fingerprint guard".to_owned()),
                };
            }
        },
        other => {
            return CoordinatedPublishResult {
                outcome: "error".to_owned(),
                new_fp_len: None,
                new_fp_hash: None,
                message: Some(format!("invalid expected_fp_mode '{other}'")),
            };
        }
    };
    match SaierProjectDb::replace_project_file_atomically_checked(
        staging_path,
        dest_path,
        expected_fp,
    ) {
        Ok((len, hash)) => CoordinatedPublishResult {
            outcome: "ok".to_owned(),
            new_fp_len: Some(len),
            new_fp_hash: Some(hash),
            message: None,
        },
        Err(StorageError::ExternalConflict { .. }) => CoordinatedPublishResult {
            outcome: "conflict".to_owned(),
            new_fp_len: None,
            new_fp_hash: None,
            message: Some("external conflict detected during coordinated save".to_owned()),
        },
        Err(err) => CoordinatedPublishResult {
            outcome: "error".to_owned(),
            new_fp_len: None,
            new_fp_hash: None,
            message: Some(err.to_string()),
        },
    }
}

fn file_meta_tuple(path: &Path) -> Option<ProjectDiskMeta> {
    std::fs::metadata(path).ok().map(|m| {
        let mut wal_os = path.as_os_str().to_os_string();
        wal_os.push("-wal");
        let wal_meta = std::fs::metadata(PathBuf::from(wal_os)).ok();
        (
            canonical_file_identity(path).ok(),
            m.len(),
            m.modified().ok(),
            wal_meta.is_some(),
            wal_meta.as_ref().map_or(0, std::fs::Metadata::len),
            wal_meta.and_then(|wm| wm.modified().ok()),
        )
    })
}

/// Converts days since Unix epoch (1970-01-01) to `(year, month, day)` in UTC using
/// Howard Hinnant's civil calendar algorithm.
const fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m as u32, d as u32)
}

fn build_conflict_copy_path(original_path: &Path) -> PathBuf {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let days = secs.div_euclid(86_400);
    let day_secs = secs.rem_euclid(86_400);
    let hour = day_secs / 3600;
    let min = (day_secs % 3600) / 60;
    let sec = day_secs % 60;
    let (year, month, day) = civil_from_days(days);

    let stem = original_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("project");
    let ext = original_path
        .extension()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("saier");
    let stamp = format!("{year:04}-{month:02}-{day:02} {hour:02}-{min:02}-{sec:02}");
    let parent = original_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    let first = parent.join(format!("{stem} (conflict {stamp}).{ext}"));
    if !first.exists() {
        return first;
    }
    for n in 2..=999u32 {
        let candidate = parent.join(format!("{stem} (conflict {stamp}-{n}).{ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!(
        "{stem} (conflict {stamp}-{}).{ext}",
        std::process::id()
    ))
}

fn format_read_lock_error_message(loc: Locale, path: &Path, err: &StorageError) -> String {
    match err {
        StorageError::Io(ref io) if io.kind() == std::io::ErrorKind::WouldBlock => {
            format!(
                "{}: {}",
                loc.pick(
                    "工程正在写入，无法读取",
                    "Project is locked by another writer"
                ),
                path.display()
            )
        }
        other => format!(
            "{}: {} ({other})",
            loc.pick("无法打开工程", "Cannot open project"),
            path.display()
        ),
    }
}

#[cfg(test)]
mod conflict_and_lock_tests {
    use super::*;

    #[test]
    fn read_lock_error_message_distinguishes_would_block_from_io_errors() {
        let p = Path::new("/tmp/art.saier");
        let busy = StorageError::Io(std::io::Error::from(std::io::ErrorKind::WouldBlock));
        assert!(format_read_lock_error_message(Locale::En, p, &busy)
            .contains("Project is locked by another writer"));

        let perm = StorageError::Io(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        let msg = format_read_lock_error_message(Locale::En, p, &perm);
        assert!(msg.contains("Cannot open project"));
        assert!(!msg.contains("locked by another writer"));
    }
}
