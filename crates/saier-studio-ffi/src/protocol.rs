use std::collections::BTreeMap;
use std::path::PathBuf;

use saier_brush::{
    BrushTextureKind, DualBrushBlendMode, GlobalPressureCurve, LiquifyMode, PressureCurvePreset,
    VectorEraseMode,
};
use saier_scene::{
    AdjustmentSpec, BlendMode, ColorGamut, ImpastoLighting, LayerPaperTexture, NodeContent, NodeId,
    PrintGuideRole, PrintTemplateSpec, RenderingIntent, RulerLayerKind, SelectionOp,
    SoftProofProfile, TextAlign, TextLayerSpec, TextOrientation,
};
use saier_studio::ai_cleanup::{
    AiCleanupProviderKind, CleanupLineStyle, CleanupStage, CredentialSource, GeminiImageSize,
    ProposalCompareMode,
};
use saier_studio::controller::{
    ActiveTool, BrushPressureMix, ReplaySource, SampleSourceMode, StudioAction, StudioController,
    StudioViewModel, TransformMode,
};
use saier_studio::filters::{poster_gradient_map_spec, GRADIENT_MAP_PRESETS};
use saier_studio::i18n::Locale;
use saier_studio::keymap::{KeyChord, KeyCodeName, KeyCommand, KeymapPreset};
use saier_studio::plugin::{PluginCapability, PluginParamKind};
use saier_studio::prefs::{
    DockSide, FloatingPanelRect, SplitViewMode, StudioPanelId, StylusBackendPref, WorkspacePreset,
};
use saier_studio::rulers::{RulerMode, SymmetryMode};
use saier_studio::text_edit::TextEditKeyAction;
use saier_studio::updater::{format_byte_size, DownloadProgress, UpdateState};
use serde::{Deserialize, Serialize};

const fn default_true() -> bool {
    true
}

/// One position and encoded RGBA color in a desktop Gradient Map.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct MacGradientStop {
    pub position: f32,
    pub color: [f32; 4],
}

#[derive(Clone, Debug, Serialize)]
pub struct MacGradientPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub stops: Vec<MacGradientStop>,
}

fn mac_gradient_stops(stops: &[(f32, [f32; 4])]) -> Vec<MacGradientStop> {
    stops
        .iter()
        .map(|&(position, color)| MacGradientStop { position, color })
        .collect()
}

fn gradient_stops(stops: Vec<MacGradientStop>) -> Vec<(f32, [f32; 4])> {
    stops
        .into_iter()
        .map(|stop| (stop.position, stop.color))
        .collect()
}

/// Flattened, UI-ready projection of a single layer row for native frontends.
#[derive(Clone, Debug, Serialize)]
pub struct MacLayerItem {
    pub id: u64,
    pub parent_id: Option<u64>,
    pub name: String,
    pub kind_id: String,
    pub kind: String,
    pub visible: bool,
    pub opacity: f32,
    pub blend_mode: String,
    pub clipping_mask: bool,
    pub lock_alpha: bool,
    pub locked: bool,
    pub selection_source: bool,
    pub watercolor_fringe: f32,
    pub watercolor_fringe_radius: f32,
    pub paper_texture_kind: Option<String>,
    pub paper_texture_strength: f32,
    pub paper_texture_scale: f32,
    pub is_active: bool,
    pub is_selected: bool,
    pub is_group: bool,
    pub is_adjustment: bool,
    pub depth: usize,
    pub has_mask: bool,
    pub mask_enabled: bool,
    pub editing_mask: bool,
    pub collapsed: bool,
    pub text_content: Option<String>,
    pub text_font_family: Option<String>,
    pub text_font_size: Option<f32>,
    pub text_vertical: bool,
    pub text_outline_width: f32,
    pub ruler_kind: Option<String>,
    pub ruler_snap_enabled: bool,
    pub ruler_snap_vertical: bool,
    pub ruler_grid_density: u8,
    pub ruler_angle_deg: f32,
    pub ruler_is_focused: bool,
    pub has_wet_media: bool,
    pub has_impasto_media: bool,
    pub gradient_map_stops: Option<Vec<MacGradientStop>>,
    pub thumbnail_rev: u64,
}

/// Interactive canvas handle projected from a [`NodeContent::Ruler`] layer.
#[derive(Clone, Debug, Serialize)]
pub struct MacRulerHandleOverlay {
    pub kind: String,
    pub pos_screen: [f32; 2],
    pub label: String,
    pub hovered: bool,
    pub active: bool,
}

/// Screen-space geometry of an independent [`NodeContent::Ruler`] layer overlay.
#[derive(Clone, Debug, Serialize)]
pub struct MacRulerLayerOverlay {
    pub id: u64,
    pub visible: bool,
    pub is_active: bool,
    pub is_focused: bool,
    pub locked: bool,
    pub kind: String,
    pub angle_rad: f32,
    pub grid_density: u8,
    pub origin_screen: [f32; 2],
    pub radii_screen: [f32; 2],
    pub vp_a_screen: [f32; 2],
    pub vp_b_screen: [f32; 2],
    pub vp_c_screen: [f32; 2],
    pub horizon_screen: Option<[[f32; 2]; 2]>,
    pub rays_screen: Vec<[f32; 5]>,
    pub handles: Vec<MacRulerHandleOverlay>,
    pub guide_color: [f32; 4],
    pub guide_opacity: f32,
}

/// Recent artwork entry projected for macOS Open Recent menus.
#[derive(Clone, Debug, Serialize)]
pub struct MacRecentArtwork {
    pub path: String,
    pub title: String,
    pub parent_dir: String,
    pub parent_exists: bool,
    pub format_badge: String,
    pub exists: bool,
    pub pinned: bool,
}

/// Platform-neutral aliases shared by native shells (`apps/macos`, `apps/windows`).
pub type NativeLayerItem = MacLayerItem;
pub type NativeRecentArtwork = MacRecentArtwork;
pub type NativeStudioSnapshot = MacStudioSnapshot;
pub type NativeStudioCommand = MacStudioCommand;

/// Live tile memory statistics projected for native shells.
#[derive(Copy, Clone, Debug, Default, Serialize)]
pub struct MacMemoryStats {
    pub active_canvas_cpu_bytes: u64,
    pub active_canvas_compressed_bytes: u64,
    pub active_canvas_disk_bytes: u64,
    pub active_canvas_tiles: u64,
    pub all_canvases_cpu_bytes: u64,
    pub all_canvases_compressed_bytes: u64,
    pub all_canvases_disk_bytes: u64,
    pub all_canvases_tiles: u64,
}

/// Document tab summary for multi-tab workspace bar.
#[derive(Clone, Debug, Serialize)]
pub struct MacDocumentTab {
    pub head_commit_id: Option<u64>,
    pub id: u64,
    pub index: usize,
    pub title: String,
    pub dirty: bool,
    pub active: bool,
    pub document_generation: u64,
}

/// Reference image window state.
#[derive(Clone, Debug, Serialize)]
pub struct MacReferenceImageView {
    pub visible: bool,
    pub loaded: bool,
    pub width: u32,
    pub height: u32,
    pub zoom: f32,
    pub flip_h: bool,
    pub grayscale: bool,
    pub rev: u64,
}

/// Screen-space polyline guide projected from a document's print template.
#[derive(Clone, Debug, Serialize)]
pub struct MacPrintGuideOverlayPath {
    pub role: String,
    pub closed: bool,
    pub points_screen: Vec<[f32; 2]>,
}

/// Screen-space overlay payload for non-destructive print template guides & trim mask.
#[derive(Clone, Debug, Serialize)]
pub struct MacPrintTemplateOverlay {
    pub visible: bool,
    pub show_trim_mask: bool,
    pub mask_opacity: f32,
    pub canvas_quad_screen: [[f32; 2]; 4],
    pub trim_mask_screen: Vec<[f32; 2]>,
    pub guides: Vec<MacPrintGuideOverlayPath>,
}

/// Live Blender loopback bridge & runtime state.
#[derive(Clone, Debug, Serialize)]
pub struct MacBlenderBridgeView {
    pub running: bool,
    pub port: u16,
    pub sync_count: u64,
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

/// Serialized shortcut chord projected for the macOS menu and canvas shells.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacKeyChord {
    pub code: String,
    pub cmd: bool,
    pub shift: bool,
    pub alt: bool,
}

/// Imported custom paper/canvas texture item.
#[derive(Clone, Debug, Serialize)]
pub struct MacCustomTextureItem {
    pub id: String,
    pub name: String,
}

/// Customizable brush shelf tab entry.
#[derive(Clone, Debug, Serialize)]
pub struct MacBrushShelfTab {
    pub id: String,
    pub name: String,
}

/// Saved custom brush preset summary.
#[derive(Clone, Debug, Serialize)]
pub struct MacCustomBrushPreset {
    pub id: String,
    pub name: String,
    pub radius: f32,
    pub opacity: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default)]
    pub sort_order: i32,
    #[serde(default)]
    pub binary_mode: bool,
}

/// Frame-by-frame animation timeline state.
#[derive(Clone, Debug, Serialize)]
pub struct MacAnimationView {
    pub enabled: bool,
    pub playing: bool,
    pub fps: f32,
    pub current_frame: usize,
    pub frame_count: usize,
    pub frame_names: Vec<String>,
    pub onion_skin_enabled: bool,
    pub onion_skin_opacity: f32,
}

/// Split-view preview / value-check state.
#[derive(Clone, Debug, Serialize)]
pub struct MacSplitPreviewView {
    pub mode: String,
    pub grayscale: bool,
    pub width: u32,
    pub height: u32,
    pub rev: u64,
}

/// Interactive on-canvas text editor overlay and typography state projected for macOS.
#[derive(Clone, Debug, Serialize)]
pub struct MacTextEditOverlay {
    pub layer_id: u64,
    pub box_corners_screen: [[f32; 2]; 4],
    pub rotate_knob_screen: [f32; 2],
    pub caret_screen: [[f32; 2]; 2],
    pub selection_quads_screen: Vec<[[f32; 2]; 4]>,
    pub preedit_quads_screen: Vec<[[f32; 2]; 4]>,
    pub ime_rect_screen: [f32; 4],
    pub has_preedit: bool,
    pub has_selection: bool,
    pub selected_text: Option<String>,
    pub text: String,
    pub font_family: String,
    pub font_size: f32,
    pub font_weight: u16,
    pub italic: bool,
    pub align: String,
    pub vertical: bool,
    pub letter_spacing: f32,
    pub line_height: f32,
    pub outline_width: f32,
    pub rotation_deg: f32,
    pub flip_x: bool,
    pub flip_y: bool,
}

/// Ultra-lightweight screen-space selection overlay payload serialized at 120Hz during
/// marquee/ellipse/lasso drags and viewport pans without rebuilding full [`MacStudioSnapshot`].
#[derive(Clone, Debug, Serialize)]
pub struct MacSelectionOverlay {
    pub overlay_revision: u64,
    pub has_selection: bool,
    pub selection_drag_active: bool,
    pub selection_loops_screen: Vec<Vec<[f32; 2]>>,
    pub active_rect_preview_screen: Option<[[f32; 2]; 4]>,
    pub active_lasso_preview_screen: Vec<[f32; 2]>,
    pub active_selection_preview_closed: bool,
    pub active_lasso_fill_mode: bool,
    pub active_selection_drag_op: Option<String>,
    pub active_selection_size_doc: Option<[u32; 2]>,
    pub stabilizer_guide_screen: Option<[[f32; 2]; 2]>,
}

/// Projects ONLY the selection contours and active drag preview from [`StudioController`].
#[must_use]
pub fn build_selection_overlay(
    ctrl: &StudioController,
    overlay_revision: u64,
) -> MacSelectionOverlay {
    let ov = ctrl.selection_overlay_view();
    MacSelectionOverlay {
        overlay_revision,
        has_selection: ov.has_selection,
        selection_drag_active: ov.selection_drag_active,
        selection_loops_screen: ov.selection_loops_screen,
        active_rect_preview_screen: ov.active_rect_preview_screen,
        active_lasso_preview_screen: ov.active_lasso_preview_screen,
        active_selection_preview_closed: ov.active_selection_preview_closed,
        active_lasso_fill_mode: ov.active_lasso_fill_mode,
        active_selection_drag_op: ov
            .active_selection_drag_op
            .map(|op| selection_op_to_str(op).to_owned()),
        active_selection_size_doc: ov.active_selection_size_doc,
        stabilizer_guide_screen: ov.stabilizer_guide_screen.map(|(a, b)| [a, b]),
    }
}

/// Lightweight custom brush tip item exposed to the macOS inspector picker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MacCustomTipItem {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct MacFloatingPanelRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, Serialize)]
pub struct MacPanelState {
    pub id: String,
    pub side: String,
    pub collapsed: bool,
    pub floating: bool,
    pub hidden: bool,
    pub floating_rect: Option<MacFloatingPanelRect>,
}

#[derive(Clone, Debug, Serialize)]
pub struct MacWorkspaceLayout {
    pub preset: String,
    pub active_custom_workspace: Option<String>,
    pub custom_workspaces: Vec<String>,
    pub tool_strip_side: String,
    pub show_tool_strip: bool,
    pub show_left_dock: bool,
    pub show_right_dock: bool,
    pub left_dock_width: f32,
    pub left_outer_dock_width: f32,
    pub left_dual_columns: bool,
    pub left_outer_panels: Vec<String>,
    pub right_dock_width: f32,
    pub left_split_ratio: f32,
    pub right_split_ratio: f32,
    pub brush_shelf_height: f32,
    pub panels: Vec<MacPanelState>,
}

#[derive(Clone, Debug, Serialize)]
pub struct MacPluginParamOptionView {
    pub value: String,
    pub label: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct MacPluginParamView {
    pub id: String,
    pub label: String,
    pub description: String,
    pub kind: String,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub unit: Option<String>,
    pub options: Vec<MacPluginParamOptionView>,
    pub default_value: serde_json::Value,
}

#[derive(Clone, Debug, Serialize)]
pub struct MacPluginActionView {
    pub id: String,
    pub label: String,
    pub description: String,
    pub category: Option<String>,
    pub params: Vec<MacPluginParamView>,
}

#[derive(Clone, Debug, Serialize)]
pub struct MacPluginView {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub capabilities: Vec<String>,
    pub enabled: bool,
    pub source: String,
    pub install_path: Option<String>,
    pub sha256: Option<String>,
    pub theme_ids: Vec<String>,
    pub brush_count: usize,
    pub texture_count: usize,
    pub actions: Vec<MacPluginActionView>,
}

#[derive(Clone, Debug, Serialize)]
pub struct MacPluginLoadErrorView {
    pub path: String,
    pub message: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct MacComponentView {
    pub id: String,
    pub name: String,
    pub description: String,
    pub state: String,
    pub version: Option<String>,
    pub previous_version: Option<String>,
    pub can_rollback: bool,
    pub resolved_path: Option<String>,
    pub managed: bool,
    pub sha256: Option<String>,
    pub progress_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct MacThemeItemView {
    pub id: String,
    pub name: String,
    pub is_dark: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct MacUpdateView {
    pub current_version: String,
    pub auto_check_updates: bool,
    pub status: String,
    pub latest_version: Option<String>,
    pub tag: Option<String>,
    pub published_at: Option<String>,
    pub release_url: Option<String>,
    pub asset_name: Option<String>,
    pub asset_size_label: Option<String>,
    pub downloaded_bytes: Option<u64>,
    pub download_total_bytes: Option<u64>,
    pub installer_path: Option<String>,
    pub error: Option<String>,
    pub show_banner: bool,
}

/// Present only for tools that can respond to pressure mixing.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MacBrushPressureMix {
    pub color_load: f32,
    pub blending: f32,
    pub dilution: f32,
    pub strength: f32,
    pub custom: bool,
}

/// Session recovery details shared with SwiftUI.
#[derive(Clone, Debug, Serialize)]
pub struct MacRecoveryItemView {
    pub id: String,
    pub title: String,
    pub original_path: Option<String>,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub saved_at_unix_secs: u64,
}

/// JSON-serializable state snapshot consumed by the macOS SwiftUI thin shell.
#[derive(Clone, Debug, Serialize)]
pub struct MacStudioSnapshot {
    pub revision: u64,
    pub locale: String,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub canvas_dpi: f32,
    pub has_unsaved_changes: bool,
    pub current_project_path: Option<String>,
    pub external_conflict_path: Option<String>,
    pub sync_library_dir: Option<String>,
    pub suggested_cloud_provider: Option<String>,
    pub suggested_cloud_library_dir: Option<String>,
    pub sync_library_status: String,
    pub autosave_available: bool,
    pub recovery_items: Vec<MacRecoveryItemView>,
    pub autosave_in_flight: bool,
    pub pending_crash_summary: Option<String>,
    pub tool: String,
    pub brush_radius: f32,
    pub brush_opacity: f32,
    pub brush_hardness: f32,
    pub brush_roundness: f32,
    pub brush_texture: String,
    pub brush_texture_strength: f32,
    pub brush_rotation: f32,
    pub brush_angle_follow: bool,
    pub brush_scatter: f32,
    pub brush_size_jitter: f32,
    pub brush_angle_jitter: f32,
    pub brush_min_size: f32,
    pub brush_min_density: f32,
    pub brush_blending: f32,
    pub brush_pressure_mix: Option<MacBrushPressureMix>,
    pub brush_keep_opacity: bool,
    pub brush_pigment_mix: f32,
    pub brush_color_mix_space: String,
    pub brush_pigment_luminance_preserve: f32,
    pub brush_water_amount: f32,
    pub brush_water_diffusion: f32,
    pub brush_granulation: f32,
    pub brush_backrun_strength: f32,
    pub brush_impasto_depth: f32,
    pub brush_impasto_gloss: f32,
    pub brush_hue_jitter: f32,
    pub brush_saturation_jitter: f32,
    pub brush_lightness_jitter: f32,
    pub brush_fg_bg_jitter: f32,
    pub brush_color_pressure_shift: f32,
    pub brush_color_velocity_shift: f32,
    pub brush_dual_tip_id: Option<String>,
    pub brush_dual_tip_scale: f32,
    pub brush_dual_tip_scatter: f32,
    pub brush_dual_tip_rotation: f32,
    pub brush_dual_tip_strength: f32,
    pub brush_dual_tip_blend: String,
    pub brush_tilt_size: f32,
    pub brush_tilt_roundness: f32,
    pub brush_tilt_angle_follow: f32,
    pub brush_tilt_scatter: f32,
    pub brush_tilt_texture_density: f32,
    pub active_tip_id: String,
    #[serde(default)]
    pub custom_tips: Vec<MacCustomTipItem>,
    #[serde(default)]
    pub custom_textures: Vec<MacCustomTextureItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_custom_texture_id: Option<String>,
    pub watercolor_dilution: f32,
    pub watercolor_persistence: f32,
    pub watercolor_wet_edge: f32,
    pub smudge_sample_all_layers: bool,
    pub custom_presets: Vec<MacCustomBrushPreset>,
    pub active_builtin_preset_id: Option<String>,
    pub active_custom_preset_id: Option<String>,
    #[serde(default)]
    pub sai2_compact_brush_panel: bool,
    #[serde(default)]
    pub brush_shelf_tabs: Vec<MacBrushShelfTab>,
    #[serde(default)]
    pub brush_shelf_slots: BTreeMap<String, Vec<Option<String>>>,
    pub color_wheel_style: String,
    pub pressure_curve_points: [[f32; 2]; 4],
    pub keymap_preset: String,
    pub stabilizer_level: u8,
    pub stabilizer_label: String,
    pub spring_loaded_active: bool,
    pub spring_loaded_label: Option<String>,
    pub pressure_affects_size: bool,
    pub pressure_affects_opacity: bool,
    pub color: [f32; 4],
    pub secondary_color: [f32; 4],
    pub transparent_erase_mode: bool,
    pub recent_colors: Vec<[f32; 4]>,
    pub user_swatches: Vec<[f32; 4]>,
    pub zoom: f32,
    pub rotation_deg: f32,
    pub flip_h: bool,
    pub show_grid: bool,
    pub dark_theme: bool,
    pub theme_mode: String,
    pub active_theme_id: String,
    pub status_message: String,
    pub last_sai2_import_diagnostics: Vec<String>,
    #[serde(default)]
    pub psd_export_warnings: Vec<String>,
    #[serde(default)]
    pub pending_export_psd_panel: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub export_psd_shortcut: Option<MacKeyChord>,
    pub cursor_doc_pos: Option<[f32; 2]>,
    pub fps: f64,
    pub is_drawing: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub has_clipboard: bool,
    pub active_layer_id: Option<u64>,
    pub layers: Vec<MacLayerItem>,
    pub recent_artworks: Vec<MacRecentArtwork>,
    pub tool_shortcuts: BTreeMap<String, String>,
    pub thumbnails_rev: u64,
    pub navigator_rev: u64,
    pub tabs: Vec<MacDocumentTab>,
    pub active_tab_index: usize,
    pub active_proposal_id: Option<String>,
    pub proposal_opacity: f32,
    pub proposal_split_mode: bool,
    pub proposal_split_x: f32,
    pub ai_assist_enabled: bool,
    pub ai_provider: String,
    pub ai_gemini_model: String,
    pub ai_gemini_base_url: String,
    pub ai_gemini_image_size: String,
    pub ai_gemini_thinking: bool,
    pub ai_gemini_key_source: String,
    pub ai_codex_model: String,
    pub ai_codex_executable: String,
    pub ai_line_style: String,
    pub ai_auto_align: bool,
    pub ai_privacy_acknowledged: bool,
    pub ai_show_inking_animation: bool,
    pub ai_timelapse_record_strokes: bool,
    pub ai_cleanup_running: bool,
    pub ai_cleanup_stage: Option<String>,
    pub ai_cleanup_status_text: Option<String>,
    pub ai_cleanup_roi: Option<[u32; 4]>,
    pub ai_cleanup_roi_screen: Option<[[f32; 2]; 4]>,
    pub ai_cleanup_error: Option<String>,
    pub proposal_compare_mode: String,
    pub proposal_is_ai_cleanup: bool,
    pub proposal_is_vector: bool,
    pub proposal_had_native_alpha: bool,
    pub proposal_force_luma_alpha: bool,
    pub proposal_nudge_x: i32,
    pub proposal_nudge_y: i32,
    pub proposal_auto_offset: [i32; 2],
    pub proposal_notes: Option<String>,
    pub proposal_inking_anim_progress: Option<f32>,
    pub proposal_vector_stroke_count: usize,
    pub timelapse_recording: bool,
    pub hover_trajectory_enabled: bool,
    pub timelapse_frames: usize,
    pub timelapse_bytes: usize,
    pub trajectory_strokes: usize,
    pub replay_mode: bool,
    pub replay_playing: bool,
    pub replay_progress: f32,
    pub replay_source: String,
    pub replay_show_cursor: bool,
    pub background_job_label: Option<String>,
    pub ref_image: MacReferenceImageView,
    pub blender_bridge: MacBlenderBridgeView,
    pub symmetry_mode: String,
    pub symmetry_radial_count: u8,
    pub symmetry_axis_screen: [f32; 2],
    pub ruler_mode: String,
    pub has_selection: bool,
    pub selection_op: String,
    pub selection_drag_active: bool,
    pub selection_loops_screen: Vec<Vec<[f32; 2]>>,
    pub selection_segments_screen: Vec<[f32; 4]>,
    pub active_rect_preview_screen: Option<[[f32; 2]; 4]>,
    pub active_lasso_preview_screen: Vec<[f32; 2]>,
    pub active_selection_preview_closed: bool,
    pub active_lasso_fill_mode: bool,
    pub lasso_fill_feather_px: f32,
    pub gradient_map_presets: Vec<MacGradientPreset>,
    pub active_selection_drag_op: Option<String>,
    pub active_selection_size_doc: Option<[u32; 2]>,
    pub free_transform_active: bool,
    pub transform_mode: String,
    pub transform_corners_screen: Option<[[f32; 2]; 4]>,
    pub transform_rotate_knob_screen: Option<[f32; 2]>,
    pub transform_mesh_points_screen: Vec<[f32; 2]>,
    pub transform_summary: Option<String>,
    pub straight_line_preview_screen: Option<[[f32; 2]; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gradient_preview_screen: Option<[[f32; 2]; 2]>,
    pub stabilizer_guide_screen: Option<[[f32; 2]; 2]>,
    pub eyedropper_loupe_pos: Option<[f32; 2]>,
    pub eyedropper_loupe_color: Option<[f32; 4]>,
    pub eyedropper_compare_color: Option<[f32; 4]>,
    pub vector_control_points_screen: Vec<[f32; 4]>,
    pub vector_curve_preview_screen: Vec<[f32; 2]>,
    #[serde(default)]
    pub has_active_vector_curve: bool,
    pub selected_vector_stroke_ids: Vec<u64>,
    pub selected_vector_anchor: Option<[u64; 2]>,
    pub selected_vector_anchor_corner: Option<bool>,
    pub selected_vector_stroke_width: Option<f32>,
    pub selected_vector_stroke_preset: Option<String>,
    pub vector_erase_mode: String,
    pub fill_tolerance: f32,
    pub fill_close_gap_px: u32,
    pub fill_expand_px: i32,
    pub fill_sample_mode: String,
    pub wand_tolerance: f32,
    pub wand_close_gap_px: u32,
    pub wand_contiguous: bool,
    pub wand_sample_mode: String,
    pub liquify_mode: String,
    pub liquify_strength: f32,
    pub gradient_radial: bool,
    pub gradient_to_transparent: bool,
    pub transform_mesh_cols: usize,
    pub transform_mesh_rows: usize,
    pub selected_layer_ids: Vec<u64>,
    pub animation: MacAnimationView,
    pub split_preview: MacSplitPreviewView,
    pub stylus_backend: String,
    pub system_fonts: Vec<String>,
    pub ruler_layers: Vec<MacRulerLayerOverlay>,
    pub ruler_drag_active: bool,
    pub ruler_handle_hovered: bool,
    pub focused_ruler_layer_id: Option<u64>,
    pub text_edit_overlay: Option<MacTextEditOverlay>,
    pub document_gamut: String,
    pub soft_proof_profile: String,
    pub soft_proof_gamut_warning: bool,
    pub soft_proof_simulate_paper_white: bool,
    pub soft_proof_rendering_intent: String,
    pub impasto_lighting_enabled: bool,
    pub impasto_lighting_azimuth_deg: f32,
    pub impasto_lighting_elevation_deg: f32,
    pub impasto_lighting_strength: f32,
    pub impasto_lighting_specular: f32,
    pub has_dryable_wet_media: bool,
    pub print_template: Option<PrintTemplateSpec>,
    pub print_template_overlay: Option<MacPrintTemplateOverlay>,
    pub onboarding_completed: bool,
    pub show_welcome_on_startup: bool,
    pub workspace_layout: MacWorkspaceLayout,
    pub plugins: Vec<MacPluginView>,
    pub plugin_errors: Vec<MacPluginLoadErrorView>,
    pub plugins_dir: String,
    pub components: Vec<MacComponentView>,
    pub components_dir: String,
    pub available_themes: Vec<MacThemeItemView>,
    pub active_theme_canvas_backdrop: [u8; 4],
    pub memory_stats: MacMemoryStats,
    pub update: MacUpdateView,
}

/// JSON-deserializable commands dispatched from the macOS SwiftUI thin shell.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MacStudioCommand {
    SelectTool {
        tool: String,
    },
    SetBrushRadius {
        value: f32,
    },
    SetBrushOpacity {
        value: f32,
    },
    SetBrushHardness {
        value: f32,
    },
    SetBrushTexture {
        texture: String,
    },
    SetBrushTextureStrength {
        value: f32,
    },
    SetBrushRoundness {
        value: f32,
    },
    SetBrushRotation {
        value: f32,
    },
    SetBrushAngleFollow {
        enabled: bool,
    },
    SetBrushScatter {
        value: f32,
    },
    SetBrushSizeJitter {
        value: f32,
    },
    SetBrushAngleJitter {
        value: f32,
    },
    SetBrushMinSize {
        value: f32,
    },
    SetBrushMinDensity {
        value: f32,
    },
    SetBrushBlending {
        value: f32,
    },
    SetBrushPressureMixSimple {
        value: f32,
    },
    SetBrushPressureMix {
        color_load: f32,
        blending: f32,
        dilution: f32,
    },
    SetBrushKeepOpacity {
        enabled: bool,
    },
    SetBrushPigmentMix {
        value: f32,
    },
    SetBrushColorMixSpace {
        value: String,
    },
    SetBrushPigmentLuminancePreserve {
        value: f32,
    },
    SetBrushWaterAmount {
        value: f32,
    },
    SetBrushWaterDiffusion {
        value: f32,
    },
    SetBrushGranulation {
        value: f32,
    },
    SetBrushBackrunStrength {
        value: f32,
    },
    SetBrushImpastoDepth {
        value: f32,
    },
    SetBrushImpastoGloss {
        value: f32,
    },
    SetBrushHueJitter {
        value: f32,
    },
    SetBrushSaturationJitter {
        value: f32,
    },
    SetBrushLightnessJitter {
        value: f32,
    },
    SetBrushFgBgJitter {
        value: f32,
    },
    SetBrushColorPressureShift {
        value: f32,
    },
    SetBrushColorVelocityShift {
        value: f32,
    },
    SetBrushDualTipId {
        id: Option<String>,
    },
    SetBrushDualTipScale {
        value: f32,
    },
    SetBrushDualTipScatter {
        value: f32,
    },
    SetBrushDualTipRotation {
        value: f32,
    },
    SetBrushDualTipStrength {
        value: f32,
    },
    SetBrushDualTipBlend {
        blend: String,
    },
    SetBrushTiltSize {
        value: f32,
    },
    SetBrushTiltRoundness {
        value: f32,
    },
    SetBrushTiltAngleFollow {
        value: f32,
    },
    SetBrushTiltScatter {
        value: f32,
    },
    SetBrushTiltTextureDensity {
        value: f32,
    },
    SelectBuiltinBrushTip {
        tip_id: String,
    },
    SelectBuiltinBrushPreset {
        id: String,
    },
    DryActiveLayer,
    DryAllLayers,
    PreviewImpastoLighting {
        enabled: bool,
        azimuth_deg: f32,
        elevation_deg: f32,
        strength: f32,
        specular: f32,
    },
    SetImpastoLighting {
        enabled: bool,
        azimuth_deg: f32,
        elevation_deg: f32,
        strength: f32,
        specular: f32,
    },
    SetWatercolorDilution {
        value: f32,
    },
    SetWatercolorPersistence {
        value: f32,
    },
    SetWatercolorWetEdge {
        value: f32,
    },
    SetSmudgeSampleAllLayers {
        enabled: bool,
    },
    SaveCustomBrushPreset,
    SaveCustomBrushPresetAtSlot {
        slot: usize,
        #[serde(default)]
        tab: Option<String>,
    },
    CreateBrushShelfTab {
        name: String,
    },
    RenameBrushShelfTab {
        tab: String,
        name: String,
    },
    DeleteBrushShelfTab {
        tab: String,
    },
    ReorderBrushShelfTab {
        tab: String,
        delta: i32,
    },
    ResetAllBrushShelfTabs,
    AddBrushToShelfTab {
        tab: String,
        brush_ref: String,
        #[serde(default)]
        slot: Option<usize>,
    },
    RemoveBrushFromShelfTab {
        tab: String,
        slot: usize,
    },
    SetBrushShelfHeight {
        height: f32,
    },
    MoveBrushShelfSlot {
        tab: String,
        from_slot: usize,
        to_slot: usize,
    },
    InsertBrushShelfBlankSlot {
        tab: String,
        slot: usize,
    },
    RemoveBrushShelfBlankSlot {
        tab: String,
        slot: usize,
    },
    CompactBrushShelfTab {
        tab: String,
    },
    ResetBrushShelfTab {
        tab: String,
    },
    SelectCustomBrushPreset {
        id: String,
    },
    DeleteCustomBrushPreset {
        id: String,
    },
    DuplicateCustomBrushPreset {
        id: String,
    },
    RenameCustomBrushPreset {
        id: String,
        name: String,
    },
    SetCustomBrushPresetGroup {
        id: String,
        group: Option<String>,
    },
    ReorderCustomBrushPreset {
        id: String,
        delta: i32,
    },
    ResetActiveBrushToDefault,
    SelectCustomBrushTexture {
        id: Option<String>,
    },
    SetSai2CompactBrushPanel {
        enabled: bool,
    },
    SetColorWheelStyle {
        style: String,
    },
    ExportBrushPackage,
    ImportBrushPackage,
    ExportBrushPackageToPath {
        path: String,
    },
    ImportBrushPackageFromPath {
        path: String,
    },
    ImportBrushPackageJson {
        json: String,
    },
    TryBrushPackageJson {
        json: String,
    },
    ApplyPressureCurvePreset {
        preset: String,
    },
    SetGlobalPressureCurve {
        points: [[f32; 2]; 4],
    },
    SetKeymapPreset {
        preset: String,
    },
    SetStabilizerLevel {
        level: u8,
    },
    SetPressureAffectsSize {
        enabled: bool,
    },
    SetPressureAffectsOpacity {
        enabled: bool,
    },
    SetColor {
        rgba: [f32; 4],
    },
    SetSecondaryColor {
        rgba: [f32; 4],
    },
    SwapColors,
    ToggleTransparentColor,
    AddUserSwatch {
        rgba: [f32; 4],
    },
    RemoveUserSwatch {
        index: usize,
    },
    Undo,
    Redo,
    ResetView,
    ZoomBy {
        factor: f32,
    },
    ZoomActualPixels,
    ToggleFlipHorizontal,
    RotateByDeg {
        deg: f32,
    },
    ResetRotation,
    ToggleGrid,
    ToggleTheme,
    SetDarkTheme {
        dark: bool,
    },
    SetSystemAppearance {
        prefers_light: bool,
    },
    AddRasterLayer,
    AddVectorLayer,
    AddGroupLayer,
    SelectLayer {
        id: u64,
    },
    DeleteLayer {
        id: u64,
    },
    DuplicateLayer {
        id: u64,
    },
    ClearLayer {
        id: u64,
    },
    ClearActiveLayerOrSelection,
    MergeLayerDown {
        id: u64,
    },
    MoveLayerUp {
        id: u64,
    },
    MoveLayerDown {
        id: u64,
    },
    SetLayerVisible {
        id: u64,
        visible: bool,
    },
    SetLayerWatercolorFringe {
        id: u64,
        fringe: f32,
    },
    SetLayerWatercolorFringeRadius {
        id: u64,
        radius: f32,
    },
    SetLayerOpacity {
        id: u64,
        opacity: f32,
    },
    SetLayerBlendMode {
        id: u64,
        blend_mode: String,
    },
    SetLayerLockAlpha {
        id: u64,
        locked: bool,
    },
    SetLayerClipping {
        id: u64,
        clipping: bool,
    },
    RenameLayer {
        id: u64,
        name: String,
    },
    NewCanvas {
        width: u32,
        height: u32,
    },
    NewCanvasWithTemplate {
        width: u32,
        height: u32,
        #[serde(default)]
        dpi: Option<f32>,
        #[serde(default)]
        transparent_bg: bool,
        #[serde(default)]
        print_template: Option<PrintTemplateSpec>,
        #[serde(default)]
        enable_soft_proof: bool,
    },
    SetPrintTemplate {
        #[serde(default)]
        template: Option<PrintTemplateSpec>,
    },
    TogglePrintTemplateGuides,
    TogglePrintTemplateMask,
    SetPrintTemplateMaskOpacity {
        opacity: f32,
    },
    SaveProject {
        #[serde(default)]
        tab_id: Option<u64>,
        #[serde(default)]
        expected_generation: Option<u64>,
    },
    SaveProjectAs {
        path: String,
        #[serde(default)]
        tab_id: Option<u64>,
        #[serde(default)]
        expected_generation: Option<u64>,
    },
    LoadProjectFrom {
        path: String,
    },
    OpenExternalFile {
        path: String,
    },
    LoadProjectFromStaged {
        display_path: String,
        staged_path: String,
    },
    OpenCloudProjectSnapshot {
        path: String,
        title: String,
        #[serde(default = "default_true")]
        open_in_new_tab: bool,
    },
    ExportPngTo {
        path: String,
    },
    ExportPsdTo {
        path: String,
    },
    ImportImageAsLayer {
        path: String,
    },
    SetLocale {
        locale: String,
    },
    // P0: Autosave, Crash Recovery & Drag-and-Drop
    RestoreAutosave,
    RestoreRecoveryItem {
        id: String,
    },
    DiscardRecoveryItem {
        id: String,
    },
    RestoreAllRecoveryItems,
    DiscardAutosave,
    DiscardOwnedAutosaves,
    DismissCrashNotice,
    CheckExternalFileChanges,
    ResolveConflictSaveCopy,
    ResolveConflictReload,
    ResolveConflictOverwrite,
    DismissExternalConflict,
    SetSyncLibraryDir {
        path: Option<String>,
        #[serde(default = "default_true")]
        persist_prefs: bool,
    },
    SyncLibraryNow,
    RevealSyncLibraryDir,
    DropFile {
        path: String,
    },
    // P0: Free Transform
    BeginFreeTransform,
    CommitFreeTransform,
    CancelFreeTransform,
    SetTransformMode {
        mode: String,
    },
    FlipTransformHorizontal,
    FlipTransformVertical,
    TransformRotateByDeg {
        deg: f32,
    },
    TransformScaleBy {
        factor: f32,
    },
    // M3: Document Tabs
    NewDocumentTab {
        width: u32,
        height: u32,
    },
    NewDocumentTabWithTemplate {
        width: u32,
        height: u32,
        #[serde(default)]
        dpi: Option<f32>,
        #[serde(default)]
        transparent_bg: bool,
        #[serde(default)]
        print_template: Option<PrintTemplateSpec>,
        #[serde(default)]
        enable_soft_proof: bool,
        #[serde(default)]
        title: Option<String>,
    },
    SwitchDocumentTab {
        index: usize,
    },
    CloseDocumentTab {
        index: usize,
    },
    // M3: AI Proposal
    TriggerDemoAiProposal,
    ProposalSetOpacity {
        value: f32,
    },
    ProposalSetSplitMode {
        enabled: bool,
    },
    ProposalSetSplitX {
        value: f32,
    },
    ProposalAccept,
    ProposalFork,
    ProposalReject,
    // M10: AI Lineart Cleanup & Vectorization
    SetAiAssistEnabled {
        enabled: bool,
    },
    SetAiCleanupProvider {
        provider: String,
    },
    SetAiGeminiModel {
        model: String,
    },
    SetAiGeminiBaseUrl {
        base_url: String,
    },
    SetAiGeminiImageSize {
        size: String,
    },
    SetAiGeminiThinking {
        enabled: bool,
    },
    SetAiCodexModel {
        model: String,
    },
    SetAiCodexExecutable {
        path: String,
    },
    SetAiLineStyle {
        style: String,
    },
    SetAiAutoAlign {
        enabled: bool,
    },
    SetAiShowInkingAnimation {
        enabled: bool,
    },
    SetAiTimelapseRecordStrokes {
        enabled: bool,
    },
    AcknowledgeAiPrivacy,
    SaveGeminiApiKey {
        api_key: String,
    },
    DeleteGeminiApiKey,
    RefreshAiCredentialStatus,
    StartAiLineartCleanup {
        prompt: String,
        #[serde(default)]
        style: Option<String>,
        #[serde(default)]
        provider: Option<String>,
    },
    CancelAiLineartCleanup,
    ProposalSetCompareMode {
        mode: String,
    },
    ProposalNudgeOffset {
        dx: i32,
        dy: i32,
    },
    ProposalResetOffset,
    ProposalSetForceLumaAlpha {
        enabled: bool,
    },
    ProposalVectorizeWithCurrentBrush,
    ProposalReplayInkingAnimation,
    ProposalSkipInkingAnimation,
    VectorizeActiveLayer,
    // M3: Timelapse & Replay
    ToggleTimelapseRecording,
    ToggleHoverTrajectory,
    ClearTimelapseRecording,
    ToggleReplayMode,
    SetReplaySource {
        source: String,
    },
    ToggleReplayShowCursor,
    ToggleReplayPlaying,
    SetReplayProgress {
        progress: f32,
    },
    ExportTimelapseMp4To {
        path: String,
        target_secs: Option<u32>,
    },
    ExportTrajectoryMp4To {
        path: String,
    },
    ExportTrajectoryJsonTo {
        path: String,
    },
    ImportTrajectoryJsonForReplay {
        path: String,
    },
    ImportTrajectoryJsonRedraw {
        path: String,
    },
    // M3: Reference Image
    ToggleReferenceWindow,
    LoadReferenceImage {
        path: String,
    },
    ClearReferenceImage,
    ToggleReferenceFlipH,
    ToggleReferenceGrayscale,
    SetReferenceZoom {
        zoom: f32,
    },
    PickReferenceColor {
        x: u32,
        y: u32,
    },
    // M3: Blender 3D Bridge & Runtime
    ToggleBridgeServer,
    FreezeBlenderLayers,
    ClearBlenderLayers,
    SplitBlenderByDepth {
        threshold: f32,
    },
    ApplyPosterGradientMapPreset {
        preset: String,
    },
    RefreshBlenderDetection,
    InstallBlenderOnDemand,
    InstallBlenderBridgeExtension,
    SetCustomBlenderPath {
        path: Option<String>,
    },
    LaunchBlenderWithBridge {
        blend_path: Option<String>,
    },
    // M3: Guides, Symmetry, Selection, Masks, Filters & Document Transforms
    SetSymmetryMode {
        mode: String,
    },
    SetSymmetryRadialCount {
        count: u8,
    },
    SetRulerMode {
        mode: String,
    },
    SetSelectionOp {
        op: String,
    },
    SelectAll,
    Deselect,
    CancelSelectionDrag,
    InvertSelection,
    AddLayerMask {
        id: u64,
    },
    DeleteLayerMask {
        id: u64,
    },
    ToggleLayerMaskEnabled {
        id: u64,
    },
    ToggleEditLayerMask {
        id: u64,
    },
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
    ApplyGaussianBlur {
        radius: f32,
    },
    PreviewGaussianBlur {
        radius: f32,
    },
    ApplyInvertColors,
    PreviewInvertColors,
    SetLassoFillFeather {
        px: f32,
    },
    ApplyGradientMap {
        stops: Vec<MacGradientStop>,
    },
    PreviewGradientMap {
        stops: Vec<MacGradientStop>,
    },
    PreviewGradientMapLayer {
        id: u64,
        stops: Vec<MacGradientStop>,
    },
    AddGradientMapLayer {
        stops: Vec<MacGradientStop>,
    },
    UpdateGradientMapLayer {
        id: u64,
        stops: Vec<MacGradientStop>,
    },
    ApplyToneCurves {
        rgb: Vec<[f32; 2]>,
    },
    PreviewToneCurves {
        rgb: Vec<[f32; 2]>,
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
    ApplyOutlineStroke {
        width_px: f32,
        color: [f32; 4],
    },
    PreviewOutlineStroke {
        width_px: f32,
        color: [f32; 4],
    },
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
    FlipCanvasDocumentHorizontal,
    FlipCanvasDocumentVertical,
    #[serde(rename = "rotate_canvas_document_90_cw")]
    RotateCanvasDocument90Cw,
    ResizeCanvas {
        width: u32,
        height: u32,
        anchor_center: bool,
    },
    // P1: Animation & Split Preview
    ToggleAnimationTimeline,
    AddAnimationFrame,
    DuplicateAnimationFrame,
    DeleteAnimationFrame,
    SelectAnimationFrame {
        index: usize,
    },
    ToggleAnimationPlayback,
    SetAnimationFps {
        fps: f32,
    },
    ToggleOnionSkin,
    SetOnionSkinOpacity {
        value: f32,
    },
    SetSplitViewMode {
        mode: String,
    },
    ToggleSplitGrayscale,
    // P2: Native macOS HIG & Pro App parity
    SetThemeMode {
        mode: String,
        #[serde(default)]
        prefers_light: bool,
    },
    ReorderLayer {
        dragged_id: u64,
        target_id: u64,
        place_above: bool,
    },
    MoveLayerIntoGroup {
        layer_id: u64,
        group_id: u64,
    },
    MoveLayerOutOfGroup {
        id: u64,
    },
    ToggleGroupCollapsed {
        id: u64,
    },
    CutSelection,
    CopySelection,
    PasteClipboard,
    ExpandSelection {
        px: u32,
    },
    ContractSelection {
        px: u32,
    },
    FeatherSelection {
        px: u32,
    },
    SelectLayerOpacity {
        id: u64,
    },
    CropToSelection,
    AddAdjustmentLayer {
        kind: String,
    },
    ClearRecentArtworks,
    PruneMissingRecentArtworks,
    RelocateRecentArtwork {
        old_path: String,
        new_path: String,
    },
    TriggerKeyChord {
        code: String,
        #[serde(default)]
        cmd: bool,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        timestamp_ms: Option<u64>,
    },
    KeyUpCode {
        code: String,
        timestamp_ms: u64,
    },
    ReleaseSpringTool {},
    ClearPendingExportPsdPanel,
    CommitActiveVectorCurve,
    CancelActiveVectorCurve,
    RasterizeVectorLayer {
        id: u64,
    },
    RecolorActiveVectorLayer {
        color: [f32; 4],
    },
    SelectVectorStroke {
        stroke_id: u64,
        #[serde(default)]
        additive: bool,
    },
    ClearVectorStrokeSelection,
    SetSelectedVectorStrokesWidth {
        width: f32,
    },
    SetSelectedVectorStrokesColor {
        color: [f32; 4],
    },
    SetSelectedVectorStrokesBrushPreset {
        preset_id: String,
    },
    DeleteSelectedVectorStrokes,
    SetVectorEraseMode {
        mode: String,
    },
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
    SetFillTolerance {
        tolerance: f32,
    },
    SetFillCloseGap {
        px: u32,
    },
    SetFillExpand {
        px: i32,
    },
    SetFillSampleMode {
        mode: String,
    },
    SetWandTolerance {
        tolerance: f32,
    },
    SetWandCloseGap {
        px: u32,
    },
    SetWandContiguous {
        contiguous: bool,
    },
    SetWandSampleMode {
        mode: String,
    },
    SetLiquifyMode {
        mode: String,
    },
    SetLiquifyStrength {
        strength: f32,
    },
    SetGradientRadial {
        radial: bool,
    },
    SetGradientToTransparent {
        to_transparent: bool,
    },
    FillSelection,
    StrokeSelection {
        width_px: f32,
    },
    SetCanvasDpi {
        dpi: f32,
    },
    SetTransformMeshGrid {
        cols: usize,
        rows: usize,
    },
    SelectLayerMulti {
        id: u64,
        #[serde(default)]
        additive: bool,
        #[serde(default)]
        range: bool,
    },
    SetSelectedLayersVisible {
        visible: bool,
    },
    SetSelectedLayersLocked {
        locked: bool,
    },
    DeleteSelectedLayers,
    GroupSelectedLayers,
    SetLayerLocked {
        id: u64,
        locked: bool,
    },
    SetLayerSelectionSource {
        id: u64,
        selection_source: bool,
    },
    SetLayerPaperTexture {
        id: u64,
        kind: Option<String>,
        #[serde(default)]
        scale: Option<f32>,
        #[serde(default)]
        strength: Option<f32>,
    },
    AddTextLayer {
        text: String,
        #[serde(default)]
        font_size: Option<f32>,
    },
    UpdateTextLayer {
        id: u64,
        text: String,
        font_family: String,
        font_size: f32,
        vertical: bool,
        outline_width: f32,
    },
    RasterizeTextLayer {
        id: u64,
    },
    BeginTextEdit {
        id: u64,
    },
    CommitTextEdit,
    CancelTextEdit,
    TextEditInsert {
        text: String,
    },
    TextEditPreedit {
        text: String,
        #[serde(default)]
        start: i32,
        #[serde(default)]
        length: i32,
    },
    TextEditKey {
        key: String,
        #[serde(default)]
        extend: bool,
    },
    UpdateActiveTextEditSpec {
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        font_family: Option<String>,
        #[serde(default)]
        font_size: Option<f32>,
        #[serde(default)]
        font_weight: Option<u16>,
        #[serde(default)]
        italic: Option<bool>,
        #[serde(default)]
        align: Option<String>,
        #[serde(default)]
        vertical: Option<bool>,
        #[serde(default)]
        letter_spacing: Option<f32>,
        #[serde(default)]
        line_height: Option<f32>,
        #[serde(default)]
        outline_width: Option<f32>,
        #[serde(default)]
        rotation_deg: Option<f32>,
        #[serde(default)]
        flip_x: Option<bool>,
        #[serde(default)]
        flip_y: Option<bool>,
    },
    AddRulerLayer {
        kind: String,
    },
    FocusRulerLayer {
        id: u64,
    },
    UpdateRulerLayer {
        id: u64,
        kind: String,
        snap_enabled: bool,
        snap_vertical: bool,
        #[serde(default)]
        grid_density: Option<u8>,
        #[serde(default)]
        angle_deg: Option<f32>,
        #[serde(default)]
        level_horizon: bool,
        #[serde(default)]
        preview_only: bool,
    },
    SetStylusBackend {
        backend: String,
    },
    SetDocumentColorGamut {
        gamut: String,
        convert_pixels: bool,
    },
    SetSoftProofProfile {
        profile: String,
    },
    ToggleSoftProof,
    ToggleGamutWarning,
    ToggleSimulatePaperWhite,
    SetProofRenderingIntent {
        intent: String,
    },
    SetWorkspacePreset {
        preset: String,
    },
    ToggleLeftDock,
    ToggleRightDock,
    SetDockVisibility {
        left: Option<bool>,
        right: Option<bool>,
    },
    SetToolStripSide {
        side: String,
    },
    SetShowToolStrip {
        enabled: bool,
    },
    PanToDocPoint {
        x: f32,
        y: f32,
    },
    TogglePanelSide {
        panel: String,
    },
    DockPanelToSide {
        panel: String,
        side: String,
    },
    DockPanelToLeftOuter {
        panel: String,
    },
    SetLeftOuterDockWidth {
        width: f32,
    },
    CompleteOnboarding,
    ReopenOnboarding,
    SetShowWelcomeOnStartup {
        enabled: bool,
    },
    TogglePanelCollapsed {
        panel: String,
    },
    SetPanelFloating {
        panel: String,
        floating: bool,
    },
    TogglePanelFloating {
        panel: String,
    },
    SetPanelHidden {
        panel: String,
        hidden: bool,
    },
    TogglePanelHidden {
        panel: String,
    },
    SetDockMetrics {
        left_width: Option<f32>,
        right_width: Option<f32>,
        left_split_ratio: Option<f32>,
        right_split_ratio: Option<f32>,
    },
    SetFloatingPanelRect {
        panel: String,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    },
    SaveCustomWorkspace {
        name: String,
    },
    ApplyCustomWorkspace {
        name: String,
    },
    DeleteCustomWorkspace {
        name: String,
    },
    ResetWorkspaceLayout,
    MaybeStartStartupUpdateCheck,
    SetAutoCheckUpdates {
        enabled: bool,
        #[serde(default = "default_true")]
        persist: bool,
    },
    CheckForUpdates,
    DownloadUpdate,
    ReleaseUntitledCanvasNumbers,
    LaunchDownloadedUpdate,
    DismissUpdateBanner,
    SkipUpdateVersion {
        version: String,
        #[serde(default = "default_true")]
        persist: bool,
    },
    RunPluginAction {
        plugin_id: String,
        action_id: String,
        #[serde(default)]
        params: serde_json::Value,
    },
    TogglePluginEnabled {
        plugin_id: String,
    },
    InstallPlugin {
        path: String,
    },
    UninstallPlugin {
        plugin_id: String,
    },
    ReloadPlugins,
    ExportStarterPlugin {
        path: String,
    },
    RevealPluginsDir,
    SelectTheme {
        theme_id: String,
    },
    RefreshComponents,
    InstallComponentFromPath {
        component_id: String,
        path: String,
        version: String,
        #[serde(default)]
        sha256: Option<String>,
    },
    RollbackComponent {
        component_id: String,
    },
    UninstallComponent {
        component_id: String,
    },
    CancelComponentJob,
    RevealComponentsDir,
}

/// Projects [`StudioViewModel`] and controller state into a [`MacStudioSnapshot`].
#[must_use]
pub fn build_snapshot(ctrl: &StudioController, revision: u64) -> MacStudioSnapshot {
    let vm: StudioViewModel = ctrl.view_model_for_frame(false);
    let store = ctrl.store();
    let can_undo = store
        .head_commit_id("main")
        .ok()
        .and_then(|head| store.commit_node(head))
        .is_some_and(|node| node.parent.is_some());
    let can_redo = store.can_redo("main");
    let theme_mode = if !ctrl.is_theme_pinned() {
        "system".to_owned()
    } else if vm.dark_theme {
        "dark".to_owned()
    } else {
        "light".to_owned()
    };

    let layers: Vec<MacLayerItem> = vm
        .layers
        .iter()
        .map(|l| MacLayerItem {
            id: l.id.0,
            parent_id: l.parent_id.map(|p| p.0),
            name: l.name.clone(),
            kind_id: l.kind_id.to_owned(),
            kind: l.kind_label.to_owned(),
            visible: l.visible,
            opacity: l.opacity,
            blend_mode: blend_mode_to_str(l.blend_mode).to_owned(),
            clipping_mask: l.clipping_mask,
            lock_alpha: l.lock_alpha,
            locked: l.locked,
            selection_source: l.selection_source,
            watercolor_fringe: l.watercolor_fringe,
            watercolor_fringe_radius: l.watercolor_fringe_radius,
            paper_texture_kind: l.paper_texture.as_ref().map(|t| t.kind.clone()),
            paper_texture_strength: l.paper_texture.as_ref().map_or(0.0, |t| t.strength),
            paper_texture_scale: l.paper_texture.as_ref().map_or(1.0, |t| t.scale),
            is_active: l.is_active,
            is_selected: l.is_selected,
            is_group: l.is_group,
            is_adjustment: l.is_adjustment,
            depth: l.depth,
            has_mask: l.has_mask,
            mask_enabled: l.mask_enabled,
            editing_mask: l.editing_mask,
            collapsed: l.collapsed,
            text_content: l.text_spec.as_ref().map(|t| t.text.clone()),
            text_font_family: l.text_spec.as_ref().map(|t| t.font_family.clone()),
            text_font_size: l.text_spec.as_ref().map(|t| t.font_size),
            text_vertical: l
                .text_spec
                .as_ref()
                .is_some_and(|t| t.orientation == TextOrientation::Vertical),
            text_outline_width: l.text_spec.as_ref().map_or(0.0, |t| t.outline_width),
            ruler_kind: l
                .ruler_spec
                .as_ref()
                .map(|r| ruler_layer_kind_to_str(r.kind).to_owned()),
            ruler_snap_enabled: l.ruler_spec.as_ref().is_some_and(|r| r.snap_enabled),
            ruler_snap_vertical: l.ruler_spec.as_ref().is_some_and(|r| r.snap_vertical),
            ruler_grid_density: l.ruler_spec.as_ref().map_or(8, |r| r.grid_density),
            ruler_angle_deg: l
                .ruler_spec
                .as_ref()
                .map_or(0.0, |r| r.angle_rad.to_degrees()),
            ruler_is_focused: vm.focused_ruler_layer == Some(l.id),
            has_wet_media: l.has_wet_media,
            has_impasto_media: l.has_impasto_media,
            gradient_map_stops: match &l.adjustment_spec {
                Some(AdjustmentSpec::GradientMap { stops }) => Some(mac_gradient_stops(stops)),
                _ => None,
            },
            thumbnail_rev: ctrl.layer_thumbnail_revision(l.id),
        })
        .collect();

    let recent_artworks: Vec<MacRecentArtwork> = vm
        .recent_artworks
        .iter()
        .take(10)
        .map(|r| MacRecentArtwork {
            path: r.path.clone(),
            title: r.title.clone(),
            parent_dir: r.parent_dir.clone(),
            parent_exists: r.parent_exists,
            format_badge: r.format_badge.clone(),
            exists: r.exists,
            pinned: r.pinned,
        })
        .collect();

    let mut tool_shortcuts: BTreeMap<String, String> = BTreeMap::new();
    for (tool, fallback) in &vm.tool_shortcuts {
        let label = vm
            .keymap_snapshot
            .chord_for(tool.key_command())
            .map(|c| c.display_label_for_os(true))
            .unwrap_or_else(|| fallback.clone());
        tool_shortcuts.insert(tool_to_str(*tool).to_owned(), label);
    }
    let export_psd_shortcut = vm
        .keymap_snapshot
        .chord_for(KeyCommand::ExportPsd)
        .map(|chord| MacKeyChord {
            code: key_code_name_to_str(chord.code).to_owned(),
            cmd: chord.cmd_or_ctrl,
            shift: chord.shift,
            alt: chord.alt,
        });

    let tabs: Vec<MacDocumentTab> = vm
        .tabs
        .iter()
        .map(|t| MacDocumentTab {
            head_commit_id: t.head_commit_id,
            id: t.id,
            index: t.index,
            title: t.title.clone(),
            dirty: t.dirty,
            active: t.active,
            document_generation: t.document_generation,
        })
        .collect();

    let custom_presets: Vec<MacCustomBrushPreset> = vm
        .custom_presets
        .iter()
        .map(|p| MacCustomBrushPreset {
            id: p.id.clone(),
            name: p.name.clone(),
            radius: p.radius,
            opacity: p.opacity,
            group: p.group.clone(),
            sort_order: p.sort_order,
            binary_mode: p.binary_mode,
        })
        .collect();

    let (_, _, _, ref_img_rev) = ctrl.reference_image_pixels();
    let ref_image = MacReferenceImageView {
        visible: vm.ref_image.visible,
        loaded: vm.ref_image.loaded,
        width: vm.ref_image.width,
        height: vm.ref_image.height,
        zoom: vm.ref_image.zoom,
        flip_h: vm.ref_image.flip_h,
        grayscale: vm.ref_image.grayscale,
        rev: ref_img_rev,
    };

    let blender_bridge = MacBlenderBridgeView {
        running: vm.blender_bridge.running,
        port: vm.blender_bridge.port,
        sync_count: vm.blender_bridge.sync_count,
        has_depth_pass: vm.blender_bridge.has_depth_pass,
        depth_split_t: vm.blender_bridge.depth_split_t,
        status_note: vm.blender_bridge.status_note,
        blender_detected: vm.blender_bridge.blender_detected,
        blender_path: vm.blender_bridge.blender_path,
        blender_version: vm.blender_bridge.blender_version,
        blender_source: vm.blender_bridge.blender_source,
        extension_installed: vm.blender_bridge.extension_installed,
        install_in_progress: vm.blender_bridge.install_in_progress,
    };

    let selection_segments_screen: Vec<[f32; 4]> = vm
        .selection_segments_screen
        .iter()
        .take(4096)
        .map(|&(a, b)| [a[0], a[1], b[0], b[1]])
        .collect();

    let (sp_w, sp_h, _, sp_rev) = ctrl.split_preview_pixels();
    let split_preview = MacSplitPreviewView {
        mode: split_view_mode_to_str(vm.workspace_layout.split_view).to_owned(),
        grayscale: vm.workspace_layout.split_grayscale,
        width: sp_w,
        height: sp_h,
        rev: sp_rev,
    };

    let animation = MacAnimationView {
        enabled: vm.animation.enabled,
        playing: vm.animation.playing,
        fps: vm.animation.fps,
        current_frame: vm.animation.current_frame,
        frame_count: vm.animation.frame_count,
        frame_names: vm.animation.frame_names,
        onion_skin_enabled: vm.animation.onion_skin_enabled,
        onion_skin_opacity: vm.animation.onion_skin_opacity,
    };

    let (eyedropper_loupe_pos, eyedropper_loupe_color) = match vm.eyedropper_loupe {
        Some((pos, col)) => (Some(pos), Some(col)),
        None => (None, None),
    };

    let vector_control_points_screen: Vec<[f32; 4]> = vm
        .vector_control_points_screen
        .iter()
        .take(256)
        .map(|&(pt, r, sel)| [pt[0], pt[1], r, if sel { 1.0 } else { 0.0 }])
        .collect();

    let ruler_layers: Vec<MacRulerLayerOverlay> = vm
        .ruler_layers
        .into_iter()
        .map(|r| MacRulerLayerOverlay {
            id: r.id.0,
            visible: r.visible,
            is_active: r.is_active,
            is_focused: r.is_focused,
            locked: r.locked,
            kind: ruler_layer_kind_to_str(r.spec.kind).to_owned(),
            angle_rad: r.spec.angle_rad,
            grid_density: r.spec.grid_density,
            origin_screen: r.origin_screen,
            radii_screen: r.radii_screen,
            vp_a_screen: r.vp_a_screen,
            vp_b_screen: r.vp_b_screen,
            vp_c_screen: r.vp_c_screen,
            horizon_screen: r.horizon_screen.map(|(a, b)| [a, b]),
            rays_screen: r
                .rays_screen
                .into_iter()
                .map(|(axis, a, b)| [f32::from(axis), a[0], a[1], b[0], b[1]])
                .collect(),
            handles: r
                .handles
                .into_iter()
                .map(|h| MacRulerHandleOverlay {
                    kind: h.kind.as_str().to_owned(),
                    pos_screen: h.pos_screen,
                    label: h.label,
                    hovered: h.hovered,
                    active: h.active,
                })
                .collect(),
            guide_color: r.spec.guide_color,
            guide_opacity: r.spec.guide_opacity,
        })
        .collect();

    MacStudioSnapshot {
        revision,
        locale: vm.locale.code().to_owned(),
        canvas_width: vm.canvas_width,
        canvas_height: vm.canvas_height,
        canvas_dpi: vm.canvas_dpi,
        has_unsaved_changes: vm.has_unsaved_changes,
        current_project_path: vm.current_project_path,
        external_conflict_path: vm.external_conflict_path,
        sync_library_dir: vm.sync_library_dir,
        suggested_cloud_provider: vm.suggested_cloud_provider,
        suggested_cloud_library_dir: vm.suggested_cloud_library_dir,
        sync_library_status: vm.sync_library_status,
        autosave_available: vm.autosave_available,
        autosave_in_flight: vm.autosave_in_flight,
        recovery_items: vm
            .recovery_items
            .into_iter()
            .map(|item| MacRecoveryItemView {
                id: item.id,
                title: item.title,
                original_path: item.original_path,
                canvas_width: item.canvas_width,
                canvas_height: item.canvas_height,
                saved_at_unix_secs: item.saved_at_unix_secs,
            })
            .collect(),
        pending_crash_summary: vm.pending_crash_summary,
        tool: tool_to_str(vm.tool).to_owned(),
        brush_radius: vm.brush_radius,
        brush_opacity: vm.brush_opacity,
        brush_hardness: vm.brush_hardness,
        brush_roundness: vm.brush_roundness,
        brush_texture: vm.brush_texture.id().to_owned(),
        brush_texture_strength: vm.brush_texture_strength,
        brush_rotation: vm.brush_rotation,
        brush_angle_follow: vm.brush_angle_follow,
        brush_scatter: vm.brush_scatter,
        brush_size_jitter: vm.brush_size_jitter,
        brush_angle_jitter: vm.brush_angle_jitter,
        brush_min_size: vm.brush_min_size,
        brush_min_density: vm.brush_min_density,
        brush_blending: vm.brush_blending,
        brush_pressure_mix: vm.can_adjust_pressure_mix.then(|| {
            let weights = vm.brush_pressure_mix;
            let (strength, custom) = weights.summary();
            MacBrushPressureMix {
                color_load: weights.color_load,
                blending: weights.blending,
                dilution: weights.dilution,
                strength,
                custom,
            }
        }),
        brush_keep_opacity: vm.brush_keep_opacity,
        brush_pigment_mix: vm.brush_pigment_mix,
        brush_color_mix_space: match vm.brush_color_mix_space {
            saier_brush::ColorMixSpace::Srgb => "srgb",
            saier_brush::ColorMixSpace::Linear => "linear",
        }
        .to_owned(),
        brush_pigment_luminance_preserve: vm.brush_pigment_luminance_preserve,
        brush_water_amount: vm.brush_water_amount,
        brush_water_diffusion: vm.brush_water_diffusion,
        brush_granulation: vm.brush_granulation,
        brush_backrun_strength: vm.brush_backrun_strength,
        brush_impasto_depth: vm.brush_impasto_depth,
        brush_impasto_gloss: vm.brush_impasto_gloss,
        brush_hue_jitter: vm.brush_hue_jitter,
        brush_saturation_jitter: vm.brush_saturation_jitter,
        brush_lightness_jitter: vm.brush_lightness_jitter,
        brush_fg_bg_jitter: vm.brush_fg_bg_jitter,
        brush_color_pressure_shift: vm.brush_color_pressure_shift,
        brush_color_velocity_shift: vm.brush_color_velocity_shift,
        brush_dual_tip_id: vm.brush_dual_tip_id,
        brush_dual_tip_scale: vm.brush_dual_tip_scale,
        brush_dual_tip_scatter: vm.brush_dual_tip_scatter,
        brush_dual_tip_rotation: vm.brush_dual_tip_rotation,
        brush_dual_tip_strength: vm.brush_dual_tip_strength,
        brush_dual_tip_blend: dual_brush_blend_to_str(vm.brush_dual_tip_blend).to_owned(),
        brush_tilt_size: vm.brush_tilt_size,
        brush_tilt_roundness: vm.brush_tilt_roundness,
        brush_tilt_angle_follow: vm.brush_tilt_angle_follow,
        brush_tilt_scatter: vm.brush_tilt_scatter,
        brush_tilt_texture_density: vm.brush_tilt_texture_density,
        active_tip_id: vm.active_tip_id,
        custom_tips: vm
            .custom_tips
            .into_iter()
            .map(|t| MacCustomTipItem {
                id: t.id,
                name: t.name,
            })
            .collect(),
        custom_textures: vm
            .custom_textures
            .into_iter()
            .map(|t| MacCustomTextureItem {
                id: t.id,
                name: t.name,
            })
            .collect(),
        active_custom_texture_id: vm.active_custom_texture_id,
        watercolor_dilution: vm.watercolor_dilution,
        watercolor_persistence: vm.watercolor_persistence,
        watercolor_wet_edge: vm.watercolor_wet_edge,
        smudge_sample_all_layers: vm.smudge_sample_all_layers,
        custom_presets,
        active_builtin_preset_id: vm.active_builtin_preset_id,
        active_custom_preset_id: vm.active_custom_preset_id,
        sai2_compact_brush_panel: vm.sai2_compact_brush_panel,
        brush_shelf_tabs: vm
            .brush_shelf_tabs
            .into_iter()
            .map(|t| MacBrushShelfTab {
                id: t.id,
                name: t.name,
            })
            .collect(),
        brush_shelf_slots: vm.brush_shelf_slots,
        color_wheel_style: vm.color_wheel_style.as_str().to_owned(),
        pressure_curve_points: vm.global_pressure_curve.points,
        keymap_preset: keymap_preset_to_str(vm.keymap_preset).to_owned(),
        stabilizer_level: vm.stabilizer_level,
        stabilizer_label: vm.stabilizer_label,
        spring_loaded_active: vm.spring_loaded_active,
        spring_loaded_label: vm.spring_loaded_label,
        pressure_affects_size: vm.pressure_affects_size,
        pressure_affects_opacity: vm.pressure_affects_opacity,
        color: vm.color,
        secondary_color: vm.secondary_color,
        transparent_erase_mode: vm.transparent_erase_mode,
        recent_colors: vm.recent_colors,
        user_swatches: vm.user_swatches,
        zoom: vm.zoom,
        rotation_deg: vm.rotation_rad.to_degrees(),
        flip_h: vm.flip_h,
        show_grid: vm.show_grid,
        dark_theme: vm.dark_theme,
        theme_mode,
        active_theme_id: vm.active_theme.id,
        status_message: vm.status_message,
        last_sai2_import_diagnostics: vm.last_sai2_import_diagnostics,
        psd_export_warnings: vm.psd_export_warnings,
        pending_export_psd_panel: vm.pending_export_psd_panel,
        export_psd_shortcut,
        cursor_doc_pos: vm.cursor_doc_pos,
        fps: vm.fps,
        is_drawing: ctrl.is_drawing(),
        can_undo,
        can_redo,
        has_clipboard: vm.has_clipboard,
        active_layer_id: vm.active_layer.map(|l| l.id.0),
        layers,
        recent_artworks,
        tool_shortcuts,
        thumbnails_rev: ctrl.thumbnails_revision(),
        navigator_rev: ctrl.navigator_revision(),
        tabs,
        active_tab_index: vm.active_tab_index,
        active_proposal_id: vm.active_proposal_id,
        proposal_opacity: vm.proposal_opacity,
        proposal_split_mode: vm.proposal_split_mode,
        proposal_split_x: vm.proposal_split_x,
        ai_assist_enabled: vm.ai_assist.enabled,
        ai_provider: ai_provider_to_str(vm.ai_assist.provider).to_owned(),
        ai_gemini_model: vm.ai_assist.gemini_model,
        ai_gemini_base_url: vm.ai_assist.gemini_base_url,
        ai_gemini_image_size: vm.ai_assist.gemini_image_size.as_api_str().to_owned(),
        ai_gemini_thinking: vm.ai_assist.gemini_thinking,
        ai_gemini_key_source: credential_source_to_str(vm.ai_gemini_key_source).to_owned(),
        ai_codex_model: vm.ai_assist.codex_model,
        ai_codex_executable: vm.ai_assist.codex_executable,
        ai_line_style: cleanup_line_style_to_str(vm.ai_assist.line_style).to_owned(),
        ai_auto_align: vm.ai_assist.auto_align,
        ai_privacy_acknowledged: vm.ai_assist.privacy_acknowledged,
        ai_show_inking_animation: vm.ai_assist.show_inking_animation,
        ai_timelapse_record_strokes: vm.ai_assist.timelapse_record_strokes,
        ai_cleanup_running: vm.ai_cleanup_running,
        ai_cleanup_stage: vm
            .ai_cleanup_stage
            .map(|s| cleanup_stage_to_str(s).to_owned()),
        ai_cleanup_status_text: vm.ai_cleanup_status_text,
        ai_cleanup_roi: vm.ai_cleanup_roi.map(|r| [r.x, r.y, r.width, r.height]),
        ai_cleanup_roi_screen: vm.ai_cleanup_roi.map(|r| {
            let x0 = r.x as f32;
            let y0 = r.y as f32;
            let x1 = (r.x + r.width) as f32;
            let y1 = (r.y + r.height) as f32;
            [
                ctrl.doc_to_screen(x0, y0),
                ctrl.doc_to_screen(x1, y0),
                ctrl.doc_to_screen(x1, y1),
                ctrl.doc_to_screen(x0, y1),
            ]
        }),
        ai_cleanup_error: vm.ai_cleanup_error,
        proposal_compare_mode: proposal_compare_mode_to_str(vm.proposal_compare_mode).to_owned(),
        proposal_is_ai_cleanup: vm.proposal_is_ai_cleanup,
        proposal_is_vector: vm.proposal_is_vector,
        proposal_had_native_alpha: vm.proposal_had_native_alpha,
        proposal_force_luma_alpha: vm.proposal_force_luma_alpha,
        proposal_nudge_x: vm.proposal_nudge_x,
        proposal_nudge_y: vm.proposal_nudge_y,
        proposal_auto_offset: [vm.proposal_auto_offset.0, vm.proposal_auto_offset.1],
        proposal_notes: vm.proposal_notes,
        proposal_inking_anim_progress: vm.proposal_inking_anim_progress,
        proposal_vector_stroke_count: vm.proposal_vector_stroke_count,
        timelapse_recording: vm.timelapse_recording,
        hover_trajectory_enabled: vm.hover_trajectory_enabled,
        timelapse_frames: vm.timelapse_frames,
        timelapse_bytes: vm.timelapse_bytes,
        trajectory_strokes: vm.trajectory_strokes,
        replay_mode: vm.replay_mode,
        replay_playing: vm.replay_playing,
        replay_progress: vm.replay_progress,
        replay_source: match vm.replay_source {
            ReplaySource::TimelapseFrames => "timelapse",
            ReplaySource::StrokeTrajectory => "trajectory",
        }
        .to_owned(),
        replay_show_cursor: vm.replay_show_cursor,
        background_job_label: vm.background_job_label,
        ref_image,
        blender_bridge,
        symmetry_mode: symmetry_mode_to_str(vm.symmetry_mode).to_owned(),
        symmetry_radial_count: vm.symmetry_radial_count,
        symmetry_axis_screen: vm.symmetry_axis_screen,
        ruler_mode: ruler_mode_to_str(vm.ruler_mode).to_owned(),
        has_selection: vm.has_selection,
        selection_op: selection_op_to_str(vm.selection_op).to_owned(),
        selection_drag_active: vm.selection_drag_active,
        selection_loops_screen: vm.selection_loops_screen,
        selection_segments_screen,
        active_rect_preview_screen: vm.active_rect_preview_screen,
        active_lasso_preview_screen: vm.active_lasso_preview_screen,
        active_selection_preview_closed: vm.active_selection_preview_closed,
        active_lasso_fill_mode: vm.active_lasso_fill_mode,
        lasso_fill_feather_px: vm.lasso_fill_feather_px,
        gradient_map_presets: GRADIENT_MAP_PRESETS
            .iter()
            .filter_map(|&(id, zh, en)| {
                let AdjustmentSpec::GradientMap { stops } = poster_gradient_map_spec(id)? else {
                    return None;
                };
                Some(MacGradientPreset {
                    id,
                    label: vm.locale.pick(zh, en),
                    stops: mac_gradient_stops(&stops),
                })
            })
            .collect(),
        active_selection_drag_op: vm
            .active_selection_drag_op
            .map(|op| selection_op_to_str(op).to_owned()),
        active_selection_size_doc: vm.active_selection_size_doc,
        free_transform_active: vm.free_transform_active,
        transform_mode: transform_mode_to_str(vm.transform_mode).to_owned(),
        transform_corners_screen: vm.transform_corners_screen,
        transform_rotate_knob_screen: vm.transform_rotate_knob_screen,
        transform_mesh_points_screen: vm.transform_mesh_points_screen,
        transform_summary: vm.transform_summary,
        straight_line_preview_screen: vm.straight_line_preview_screen.map(|(a, b)| [a, b]),
        gradient_preview_screen: vm.gradient_preview_screen.map(|(a, b)| [a, b]),
        stabilizer_guide_screen: vm.stabilizer_guide_screen.map(|(a, b)| [a, b]),
        eyedropper_loupe_pos,
        eyedropper_loupe_color,
        eyedropper_compare_color: vm.eyedropper_compare_color,
        vector_control_points_screen,
        vector_curve_preview_screen: vm.vector_curve_preview_screen,
        has_active_vector_curve: vm.has_active_vector_curve,
        selected_vector_stroke_ids: vm.selected_vector_stroke_ids,
        selected_vector_anchor: vm
            .selected_vector_anchor
            .map(|(sid, idx)| [sid, idx as u64]),
        selected_vector_anchor_corner: vm.selected_vector_anchor_corner,
        selected_vector_stroke_width: vm.selected_vector_stroke_width,
        selected_vector_stroke_preset: vm.selected_vector_stroke_preset,
        vector_erase_mode: vector_erase_mode_to_str(vm.vector_erase_mode).to_owned(),
        fill_tolerance: vm.fill_tolerance,
        fill_close_gap_px: vm.fill_close_gap_px,
        fill_expand_px: vm.fill_expand_px,
        fill_sample_mode: sample_source_mode_to_str(vm.fill_sample_mode).to_owned(),
        wand_tolerance: vm.wand_tolerance,
        wand_close_gap_px: vm.wand_close_gap_px,
        wand_contiguous: vm.wand_contiguous,
        wand_sample_mode: sample_source_mode_to_str(vm.wand_sample_mode).to_owned(),
        liquify_mode: liquify_mode_to_str(vm.liquify_mode).to_owned(),
        liquify_strength: vm.liquify_strength,
        gradient_radial: vm.gradient_radial,
        gradient_to_transparent: vm.gradient_to_transparent,
        transform_mesh_cols: vm.transform_mesh_cols,
        transform_mesh_rows: vm.transform_mesh_rows,
        selected_layer_ids: vm.selected_layer_ids.into_iter().map(|n| n.0).collect(),
        animation,
        split_preview,
        stylus_backend: stylus_backend_to_str(vm.stylus_backend).to_owned(),
        system_fonts: if vm.text_edit_overlay.is_some()
            || vm
                .layers
                .iter()
                .any(|l| l.is_active && l.text_spec.is_some())
        {
            vm.system_fonts
        } else {
            Vec::new()
        },
        ruler_layers,
        ruler_drag_active: vm.ruler_drag_active,
        ruler_handle_hovered: vm.hovered_ruler_handle.is_some(),
        focused_ruler_layer_id: vm.focused_ruler_layer.map(|id| id.0),
        text_edit_overlay: vm.text_edit_overlay.map(|ov| MacTextEditOverlay {
            layer_id: ov.layer_id.0,
            box_corners_screen: ov.box_corners_screen,
            rotate_knob_screen: ov.rotate_knob_screen,
            caret_screen: [ov.caret_screen.0, ov.caret_screen.1],
            selection_quads_screen: ov.selection_quads_screen,
            preedit_quads_screen: ov.preedit_quads_screen,
            ime_rect_screen: ov.ime_rect_screen,
            has_preedit: ov.has_preedit,
            has_selection: ov.has_selection,
            selected_text: ctrl.text_edit_selected_text(),
            text: ov.spec.text,
            font_family: ov.spec.font_family,
            font_size: ov.spec.font_size,
            font_weight: ov.spec.font_weight,
            italic: ov.spec.italic,
            align: match ov.spec.align {
                TextAlign::Left => "left",
                TextAlign::Center => "center",
                TextAlign::Right => "right",
            }
            .to_owned(),
            vertical: ov.spec.orientation == TextOrientation::Vertical,
            letter_spacing: ov.spec.letter_spacing,
            line_height: ov.spec.line_height,
            outline_width: ov.spec.outline_width,
            rotation_deg: ov.spec.rotation_deg,
            flip_x: ov.spec.flip_x,
            flip_y: ov.spec.flip_y,
        }),
        document_gamut: color_gamut_to_str(vm.document_gamut).to_owned(),
        soft_proof_profile: soft_proof_profile_to_str(vm.soft_proof.profile).to_owned(),
        soft_proof_gamut_warning: vm.soft_proof.gamut_warning,
        soft_proof_simulate_paper_white: vm.soft_proof.simulate_paper_white,
        soft_proof_rendering_intent: rendering_intent_to_str(vm.soft_proof.rendering_intent)
            .to_owned(),
        impasto_lighting_enabled: vm.impasto_lighting.enabled,
        impasto_lighting_azimuth_deg: vm.impasto_lighting.azimuth_deg,
        impasto_lighting_elevation_deg: vm.impasto_lighting.elevation_deg,
        impasto_lighting_strength: vm.impasto_lighting.strength,
        impasto_lighting_specular: vm.impasto_lighting.specular,
        has_dryable_wet_media: vm.has_dryable_wet_media,
        print_template: vm.print_template,
        print_template_overlay: vm.print_template_overlay.map(|ov| MacPrintTemplateOverlay {
            visible: ov.visible,
            show_trim_mask: ov.show_trim_mask,
            mask_opacity: ov.mask_opacity,
            canvas_quad_screen: ov.canvas_quad_screen,
            trim_mask_screen: ov.trim_mask_screen,
            guides: ov
                .guides
                .into_iter()
                .map(|g| MacPrintGuideOverlayPath {
                    role: match g.role {
                        PrintGuideRole::Bleed => "bleed",
                        PrintGuideRole::Trim => "trim",
                        PrintGuideRole::Safe => "safe",
                        PrintGuideRole::Fold => "fold",
                        PrintGuideRole::Punch => "punch",
                        PrintGuideRole::Slot => "slot",
                    }
                    .to_owned(),
                    closed: g.closed,
                    points_screen: g.points_screen,
                })
                .collect(),
        }),
        onboarding_completed: vm.onboarding_completed,
        show_welcome_on_startup: vm.show_welcome_on_startup,
        workspace_layout: MacWorkspaceLayout {
            preset: vm.workspace_layout.preset.as_str().to_owned(),
            active_custom_workspace: vm.active_custom_workspace.clone(),
            custom_workspaces: vm.custom_workspaces.clone(),
            tool_strip_side: vm.workspace_layout.tool_strip_side.as_str().to_owned(),
            show_tool_strip: vm.workspace_layout.show_tool_strip,
            show_left_dock: vm.show_left_dock,
            show_right_dock: vm.show_right_dock,
            left_dock_width: vm.workspace_layout.left_dock_width,
            left_outer_dock_width: vm.workspace_layout.left_outer_dock_width,
            left_dual_columns: vm.workspace_layout.left_dual_columns,
            left_outer_panels: vm
                .workspace_layout
                .left_outer_panels
                .iter()
                .map(|p| p.as_str().to_owned())
                .collect(),
            right_dock_width: vm.workspace_layout.right_dock_width,
            left_split_ratio: vm.workspace_layout.left_split_ratio,
            right_split_ratio: vm.workspace_layout.right_split_ratio,
            brush_shelf_height: vm.workspace_layout.brush_shelf_height,
            panels: StudioPanelId::ALL
                .into_iter()
                .map(|panel| MacPanelState {
                    id: panel.as_str().to_owned(),
                    side: vm.workspace_layout.panel_side(panel).as_str().to_owned(),
                    collapsed: vm.workspace_layout.is_collapsed(panel),
                    floating: vm.workspace_layout.is_floating(panel),
                    hidden: vm.workspace_layout.is_hidden(panel),
                    floating_rect: vm.workspace_layout.floating_rect(panel).map(|r| {
                        MacFloatingPanelRect {
                            x: r.x,
                            y: r.y,
                            width: r.width,
                            height: r.height,
                        }
                    }),
                })
                .collect(),
        },
        plugins: vm
            .plugin_records
            .into_iter()
            .map(|rec| {
                let manifest = rec.manifest;
                MacPluginView {
                    id: manifest.id,
                    name: manifest.name,
                    version: manifest.version,
                    author: manifest.author,
                    description: manifest.description,
                    capabilities: manifest
                        .capabilities
                        .into_iter()
                        .map(|cap| {
                            match cap {
                                PluginCapability::RasterFilter => "raster_filter",
                                PluginCapability::BrushPack => "brush_pack",
                                PluginCapability::ThemePack => "theme_pack",
                                PluginCapability::CommandMacro => "command_macro",
                                PluginCapability::TexturePack => "texture_pack",
                            }
                            .to_owned()
                        })
                        .collect(),
                    enabled: rec.enabled,
                    source: rec.source.as_str().to_owned(),
                    install_path: rec.install_path,
                    sha256: rec.sha256,
                    theme_ids: rec.theme_ids,
                    brush_count: rec.brush_count,
                    texture_count: rec.texture_count,
                    actions: manifest
                        .actions
                        .into_iter()
                        .map(|act| MacPluginActionView {
                            id: act.id,
                            label: act.label,
                            description: act.description,
                            category: act.category,
                            params: act
                                .params
                                .into_iter()
                                .map(|ps| MacPluginParamView {
                                    id: ps.id,
                                    label: ps.label,
                                    description: ps.description,
                                    kind: match ps.kind {
                                        PluginParamKind::Number => "number",
                                        PluginParamKind::Int => "int",
                                        PluginParamKind::Bool => "bool",
                                        PluginParamKind::Enum => "enum",
                                        PluginParamKind::Color => "color",
                                        PluginParamKind::Text => "text",
                                    }
                                    .to_owned(),
                                    min: ps.min,
                                    max: ps.max,
                                    step: ps.step,
                                    unit: ps.unit,
                                    options: ps
                                        .options
                                        .into_iter()
                                        .map(|o| MacPluginParamOptionView {
                                            value: o.value,
                                            label: o.label,
                                        })
                                        .collect(),
                                    default_value: ps.default_value,
                                })
                                .collect(),
                        })
                        .collect(),
                }
            })
            .collect(),
        plugin_errors: vm
            .plugin_errors
            .into_iter()
            .map(|e| MacPluginLoadErrorView {
                path: e.path,
                message: e.message,
            })
            .collect(),
        plugins_dir: vm.plugins_dir,
        components: vm
            .components
            .into_iter()
            .map(|c| MacComponentView {
                id: c.id,
                name: c.name,
                description: c.description,
                state: c.state.as_str().to_owned(),
                version: c.version,
                previous_version: c.previous_version,
                can_rollback: c.can_rollback,
                resolved_path: c.resolved_path,
                managed: c.managed,
                sha256: c.sha256,
                progress_bytes: c.progress_bytes,
                total_bytes: c.total_bytes,
                error: c.error,
            })
            .collect(),
        components_dir: vm.components_dir,
        available_themes: vm
            .available_themes
            .into_iter()
            .map(|(id, name, is_dark)| MacThemeItemView { id, name, is_dark })
            .collect(),
        active_theme_canvas_backdrop: vm.active_theme.canvas_backdrop,
        memory_stats: {
            let m = ctrl.memory_stats();
            MacMemoryStats {
                active_canvas_cpu_bytes: m.active_canvas_cpu_bytes,
                active_canvas_compressed_bytes: m.active_canvas_compressed_bytes,
                active_canvas_disk_bytes: m.active_canvas_disk_bytes,
                active_canvas_tiles: m.active_canvas_tiles,
                all_canvases_cpu_bytes: m.all_canvases_cpu_bytes,
                all_canvases_compressed_bytes: m.all_canvases_compressed_bytes,
                all_canvases_disk_bytes: m.all_canvases_disk_bytes,
                all_canvases_tiles: m.all_canvases_tiles,
            }
        },
        update: {
            let u = vm.update;
            let (status, info, version, installer_path, error, downloaded_bytes) = match &u.state {
                UpdateState::Idle => ("idle", None, None, None, None, None),
                UpdateState::Checking { .. } => ("checking", None, None, None, None, None),
                UpdateState::UpToDate { checked_version } => {
                    ("up_to_date", None, Some(checked_version), None, None, None)
                }
                UpdateState::Available(info) => ("available", Some(info), None, None, None, None),
                UpdateState::Downloading { info, progress } => match progress {
                    DownloadProgress::Transferring(bytes) => {
                        ("downloading", Some(info), None, None, None, Some(*bytes))
                    }
                    DownloadProgress::Verifying => {
                        ("verifying", Some(info), None, None, None, None)
                    }
                },
                UpdateState::ReadyToInstall {
                    info,
                    installer_path,
                } => (
                    "ready_to_install",
                    Some(info),
                    None,
                    Some(installer_path.display().to_string()),
                    None,
                    None,
                ),
                UpdateState::Failed(err) => ("failed", None, None, None, Some(err), None),
                UpdateState::DownloadFailed { info, error } => {
                    ("download_failed", Some(info), None, None, Some(error), None)
                }
            };
            let asset = info.and_then(|info| info.asset.as_ref());
            let asset_size = asset.map(|asset| asset.size).filter(|size| *size > 0);
            MacUpdateView {
                current_version: u.current_version,
                auto_check_updates: u.auto_check_updates,
                status: status.to_owned(),
                latest_version: version
                    .or_else(|| info.map(|info| &info.latest_version))
                    .cloned(),
                tag: info.map(|info| info.tag.clone()),
                published_at: info.map(|info| info.published_at.clone()),
                release_url: info.map(|info| info.release_url.clone()),
                asset_name: asset.map(|asset| asset.name.clone()),
                asset_size_label: asset_size.map(format_byte_size),
                downloaded_bytes,
                download_total_bytes: asset_size,
                installer_path,
                error: error.cloned(),
                show_banner: u.show_banner,
            }
        },
    }
}

/// Converts a [`MacStudioCommand`] into a [`StudioAction`] (or special controller call)
/// and applies it onto `ctrl`.
pub fn apply_mac_command(
    ctrl: &mut StudioController,
    cmd: MacStudioCommand,
    logical_w: f32,
    logical_h: f32,
) -> bool {
    let vw = logical_w.max(1.0);
    let vh = logical_h.max(1.0);
    let action = match cmd {
        MacStudioCommand::SelectTool { tool } => {
            let Some(t) = str_to_tool(&tool) else {
                return false;
            };
            StudioAction::SelectTool(t)
        }
        MacStudioCommand::SetBrushRadius { value } => StudioAction::SetRadius(value),
        MacStudioCommand::SetBrushOpacity { value } => StudioAction::SetOpacity(value),
        MacStudioCommand::SetBrushHardness { value } => StudioAction::SetHardness(value),
        MacStudioCommand::SetBrushTexture { texture } => {
            let Some(tex) = str_to_brush_texture(&texture) else {
                return false;
            };
            StudioAction::SetBrushTexture(tex)
        }
        MacStudioCommand::SetBrushTextureStrength { value } => {
            StudioAction::SetBrushTextureStrength(value)
        }
        MacStudioCommand::SetBrushRoundness { value } => StudioAction::SetBrushRoundness(value),
        MacStudioCommand::SetBrushRotation { value } => StudioAction::SetBrushRotation(value),
        MacStudioCommand::SetBrushAngleFollow { enabled } => {
            StudioAction::SetBrushAngleFollow(enabled)
        }
        MacStudioCommand::SetBrushScatter { value } => StudioAction::SetBrushScatter(value),
        MacStudioCommand::SetBrushSizeJitter { value } => StudioAction::SetBrushSizeJitter(value),
        MacStudioCommand::SetBrushAngleJitter { value } => StudioAction::SetBrushAngleJitter(value),
        MacStudioCommand::SetBrushMinSize { value } => StudioAction::SetBrushMinSize(value),
        MacStudioCommand::SetBrushMinDensity { value } => StudioAction::SetBrushMinDensity(value),
        MacStudioCommand::SetBrushBlending { value } => StudioAction::SetBrushBlending(value),
        MacStudioCommand::SetBrushPressureMixSimple { value } => {
            StudioAction::SetBrushPressureMix(BrushPressureMix::simple(value))
        }
        MacStudioCommand::SetBrushPressureMix {
            color_load,
            blending,
            dilution,
        } => StudioAction::SetBrushPressureMix(BrushPressureMix {
            color_load,
            blending,
            dilution,
        }),
        MacStudioCommand::SetBrushKeepOpacity { enabled } => {
            StudioAction::SetBrushKeepOpacity(enabled)
        }
        MacStudioCommand::SetBrushPigmentMix { value } => StudioAction::SetBrushPigmentMix(value),
        MacStudioCommand::SetBrushColorMixSpace { value } => {
            let space = match value.trim().to_ascii_lowercase().as_str() {
                "srgb" | "sai2" => saier_brush::ColorMixSpace::Srgb,
                _ => saier_brush::ColorMixSpace::Linear,
            };
            StudioAction::SetBrushColorMixSpace(space)
        }
        MacStudioCommand::SetBrushPigmentLuminancePreserve { value } => {
            StudioAction::SetBrushPigmentLuminancePreserve(value)
        }
        MacStudioCommand::SetBrushWaterAmount { value } => StudioAction::SetBrushWaterAmount(value),
        MacStudioCommand::SetBrushWaterDiffusion { value } => {
            StudioAction::SetBrushWaterDiffusion(value)
        }
        MacStudioCommand::SetBrushGranulation { value } => StudioAction::SetBrushGranulation(value),
        MacStudioCommand::SetBrushBackrunStrength { value } => {
            StudioAction::SetBrushBackrunStrength(value)
        }
        MacStudioCommand::SetBrushImpastoDepth { value } => {
            StudioAction::SetBrushImpastoDepth(value)
        }
        MacStudioCommand::SetBrushImpastoGloss { value } => {
            StudioAction::SetBrushImpastoGloss(value)
        }
        MacStudioCommand::SetBrushHueJitter { value } => StudioAction::SetBrushHueJitter(value),
        MacStudioCommand::SetBrushSaturationJitter { value } => {
            StudioAction::SetBrushSaturationJitter(value)
        }
        MacStudioCommand::SetBrushLightnessJitter { value } => {
            StudioAction::SetBrushLightnessJitter(value)
        }
        MacStudioCommand::SetBrushFgBgJitter { value } => StudioAction::SetBrushFgBgJitter(value),
        MacStudioCommand::SetBrushColorPressureShift { value } => {
            StudioAction::SetBrushColorPressureShift(value)
        }
        MacStudioCommand::SetBrushColorVelocityShift { value } => {
            StudioAction::SetBrushColorVelocityShift(value)
        }
        MacStudioCommand::SetBrushDualTipId { id } => StudioAction::SetBrushDualTipId(id),
        MacStudioCommand::SetBrushDualTipScale { value } => {
            StudioAction::SetBrushDualTipScale(value)
        }
        MacStudioCommand::SetBrushDualTipScatter { value } => {
            StudioAction::SetBrushDualTipScatter(value)
        }
        MacStudioCommand::SetBrushDualTipRotation { value } => {
            StudioAction::SetBrushDualTipRotation(value)
        }
        MacStudioCommand::SetBrushDualTipStrength { value } => {
            StudioAction::SetBrushDualTipStrength(value)
        }
        MacStudioCommand::SetBrushDualTipBlend { blend } => {
            let Some(mode) = parse_dual_brush_blend(&blend) else {
                return false;
            };
            StudioAction::SetBrushDualTipBlend(mode)
        }
        MacStudioCommand::SetBrushTiltSize { value } => StudioAction::SetBrushTiltSize(value),
        MacStudioCommand::SetBrushTiltRoundness { value } => {
            StudioAction::SetBrushTiltRoundness(value)
        }
        MacStudioCommand::SetBrushTiltAngleFollow { value } => {
            StudioAction::SetBrushTiltAngleFollow(value)
        }
        MacStudioCommand::SetBrushTiltScatter { value } => StudioAction::SetBrushTiltScatter(value),
        MacStudioCommand::SetBrushTiltTextureDensity { value } => {
            StudioAction::SetBrushTiltTextureDensity(value)
        }
        MacStudioCommand::SelectBuiltinBrushTip { tip_id } => {
            StudioAction::SelectBuiltinBrushTip(tip_id)
        }
        MacStudioCommand::SelectBuiltinBrushPreset { id } => {
            StudioAction::SelectBuiltinBrushPreset(id)
        }
        MacStudioCommand::DryActiveLayer => StudioAction::DryActiveLayer,
        MacStudioCommand::DryAllLayers => StudioAction::DryAllLayers,
        MacStudioCommand::PreviewImpastoLighting {
            enabled,
            azimuth_deg,
            elevation_deg,
            strength,
            specular,
        } => StudioAction::PreviewImpastoLighting(ImpastoLighting {
            enabled,
            azimuth_deg,
            elevation_deg,
            strength,
            specular,
        }),
        MacStudioCommand::SetImpastoLighting {
            enabled,
            azimuth_deg,
            elevation_deg,
            strength,
            specular,
        } => StudioAction::SetImpastoLighting(ImpastoLighting {
            enabled,
            azimuth_deg,
            elevation_deg,
            strength,
            specular,
        }),
        MacStudioCommand::SetWatercolorDilution { value } => {
            StudioAction::SetWatercolorDilution(value)
        }
        MacStudioCommand::SetWatercolorPersistence { value } => {
            StudioAction::SetWatercolorPersistence(value)
        }
        MacStudioCommand::SetWatercolorWetEdge { value } => {
            StudioAction::SetWatercolorWetEdge(value)
        }
        MacStudioCommand::SetSmudgeSampleAllLayers { enabled } => {
            StudioAction::SetSmudgeSampleAllLayers(enabled)
        }
        MacStudioCommand::SaveCustomBrushPreset => StudioAction::SaveCustomBrushPreset,
        MacStudioCommand::SaveCustomBrushPresetAtSlot { slot, tab } => {
            StudioAction::SaveCustomBrushPresetAtSlot { slot, tab }
        }
        MacStudioCommand::CreateBrushShelfTab { name } => {
            StudioAction::CreateBrushShelfTab { name }
        }
        MacStudioCommand::RenameBrushShelfTab { tab, name } => {
            StudioAction::RenameBrushShelfTab { tab, name }
        }
        MacStudioCommand::DeleteBrushShelfTab { tab } => StudioAction::DeleteBrushShelfTab { tab },
        MacStudioCommand::ReorderBrushShelfTab { tab, delta } => {
            StudioAction::ReorderBrushShelfTab { tab, delta }
        }
        MacStudioCommand::ResetAllBrushShelfTabs => StudioAction::ResetAllBrushShelfTabs,
        MacStudioCommand::AddBrushToShelfTab {
            tab,
            brush_ref,
            slot,
        } => StudioAction::AddBrushToShelfTab {
            tab,
            brush_ref,
            slot,
        },
        MacStudioCommand::RemoveBrushFromShelfTab { tab, slot } => {
            StudioAction::RemoveBrushFromShelfTab { tab, slot }
        }
        MacStudioCommand::SetBrushShelfHeight { height } => {
            StudioAction::SetBrushShelfHeight(height)
        }
        MacStudioCommand::MoveBrushShelfSlot {
            tab,
            from_slot,
            to_slot,
        } => StudioAction::MoveBrushShelfSlot {
            tab,
            from_slot,
            to_slot,
        },
        MacStudioCommand::InsertBrushShelfBlankSlot { tab, slot } => {
            StudioAction::InsertBrushShelfBlankSlot { tab, slot }
        }
        MacStudioCommand::RemoveBrushShelfBlankSlot { tab, slot } => {
            StudioAction::RemoveBrushShelfBlankSlot { tab, slot }
        }
        MacStudioCommand::CompactBrushShelfTab { tab } => StudioAction::CompactBrushShelfTab(tab),
        MacStudioCommand::ResetBrushShelfTab { tab } => StudioAction::ResetBrushShelfTab(tab),
        MacStudioCommand::SelectCustomBrushPreset { id } => {
            StudioAction::SelectCustomBrushPreset(id)
        }
        MacStudioCommand::DeleteCustomBrushPreset { id } => {
            StudioAction::DeleteCustomBrushPreset(id)
        }
        MacStudioCommand::DuplicateCustomBrushPreset { id } => {
            StudioAction::DuplicateCustomBrushPreset(id)
        }
        MacStudioCommand::RenameCustomBrushPreset { id, name } => {
            StudioAction::RenameCustomBrushPreset { id, name }
        }
        MacStudioCommand::SetCustomBrushPresetGroup { id, group } => {
            StudioAction::SetCustomBrushPresetGroup { id, group }
        }
        MacStudioCommand::ReorderCustomBrushPreset { id, delta } => {
            StudioAction::ReorderCustomBrushPreset { id, delta }
        }
        MacStudioCommand::ResetActiveBrushToDefault => StudioAction::ResetActiveBrushToDefault,
        MacStudioCommand::SelectCustomBrushTexture { id } => {
            StudioAction::SelectCustomBrushTexture(id)
        }
        MacStudioCommand::SetSai2CompactBrushPanel { enabled } => {
            StudioAction::SetSai2CompactBrushPanel(enabled)
        }
        MacStudioCommand::SetColorWheelStyle { style } => StudioAction::SetColorWheelStyle(
            saier_studio::prefs::ColorWheelStyle::from_str(&style).unwrap_or_default(),
        ),
        MacStudioCommand::ExportBrushPackage => StudioAction::ExportBrushPackage,
        MacStudioCommand::ImportBrushPackage => StudioAction::ImportBrushPackage,
        MacStudioCommand::ExportBrushPackageToPath { path } => {
            StudioAction::ExportBrushPackageToPath(path)
        }
        MacStudioCommand::ImportBrushPackageFromPath { path } => {
            StudioAction::ImportBrushPackageFromPath(path)
        }
        MacStudioCommand::ImportBrushPackageJson { json } => {
            StudioAction::ImportBrushPackageJson(json)
        }
        MacStudioCommand::TryBrushPackageJson { json } => StudioAction::TryBrushPackageJson(json),
        MacStudioCommand::ApplyPressureCurvePreset { preset } => {
            let Some(p) = str_to_pressure_curve_preset(&preset) else {
                return false;
            };
            StudioAction::ApplyPressureCurvePreset(p)
        }
        MacStudioCommand::SetGlobalPressureCurve { points } => {
            StudioAction::SetGlobalPressureCurve(GlobalPressureCurve { points })
        }
        MacStudioCommand::SetKeymapPreset { preset } => {
            let Some(p) = str_to_keymap_preset(&preset) else {
                return false;
            };
            StudioAction::SetKeymapPreset(p)
        }
        MacStudioCommand::SetStabilizerLevel { level } => StudioAction::SetStabilizerLevel(level),
        MacStudioCommand::SetPressureAffectsSize { enabled } => {
            StudioAction::SetPressureAffectsSize(enabled)
        }
        MacStudioCommand::SetPressureAffectsOpacity { enabled } => {
            StudioAction::SetPressureAffectsOpacity(enabled)
        }
        MacStudioCommand::SetColor { rgba } => StudioAction::SetColor(rgba),
        MacStudioCommand::SetSecondaryColor { rgba } => StudioAction::SetSecondaryColor(rgba),
        MacStudioCommand::SwapColors => StudioAction::SwapColors,
        MacStudioCommand::ToggleTransparentColor => StudioAction::ToggleTransparentColor,
        MacStudioCommand::AddUserSwatch { rgba } => StudioAction::AddUserSwatch(rgba),
        MacStudioCommand::RemoveUserSwatch { index } => StudioAction::RemoveUserSwatch(index),
        MacStudioCommand::Undo => StudioAction::Undo,
        MacStudioCommand::Redo => StudioAction::Redo,
        MacStudioCommand::ResetView => StudioAction::ResetView,
        MacStudioCommand::ZoomBy { factor } => StudioAction::ZoomBy(factor),
        MacStudioCommand::ZoomActualPixels => StudioAction::ZoomActualPixels,
        MacStudioCommand::ToggleFlipHorizontal => StudioAction::ToggleFlipHorizontal,
        MacStudioCommand::RotateByDeg { deg } => StudioAction::RotateBy(deg.to_radians()),
        MacStudioCommand::ResetRotation => StudioAction::ResetRotation,
        MacStudioCommand::ToggleGrid => StudioAction::ToggleGrid,
        MacStudioCommand::ToggleTheme => StudioAction::ToggleTheme,
        MacStudioCommand::SetDarkTheme { dark } => {
            StudioAction::SelectTheme(if dark { "saier_dark" } else { "saier_light" }.to_owned())
        }
        MacStudioCommand::SetSystemAppearance { prefers_light } => {
            return ctrl.apply_system_theme_if_auto(prefers_light);
        }
        MacStudioCommand::AddRasterLayer => StudioAction::AddRasterLayer,
        MacStudioCommand::AddVectorLayer => StudioAction::AddVectorLayer,
        MacStudioCommand::AddGroupLayer => StudioAction::AddGroupLayer,
        MacStudioCommand::SelectLayer { id } => StudioAction::SelectLayer(NodeId(id)),
        MacStudioCommand::DeleteLayer { id } => StudioAction::DeleteLayer(NodeId(id)),
        MacStudioCommand::DuplicateLayer { id } => StudioAction::DuplicateLayer(NodeId(id)),
        MacStudioCommand::ClearLayer { id } => StudioAction::ClearLayer(NodeId(id)),
        MacStudioCommand::ClearActiveLayerOrSelection => StudioAction::ClearActiveLayerOrSelection,
        MacStudioCommand::MergeLayerDown { id } => StudioAction::MergeLayerDown(NodeId(id)),
        MacStudioCommand::MoveLayerUp { id } => StudioAction::MoveLayerUp(NodeId(id)),
        MacStudioCommand::MoveLayerDown { id } => StudioAction::MoveLayerDown(NodeId(id)),
        MacStudioCommand::SetLayerVisible { id, visible } => {
            StudioAction::SetLayerVisible(NodeId(id), visible)
        }
        MacStudioCommand::SetLayerWatercolorFringe { id, fringe } => {
            StudioAction::SetLayerWatercolorFringe {
                id: NodeId(id),
                fringe,
            }
        }
        MacStudioCommand::SetLayerWatercolorFringeRadius { id, radius } => {
            StudioAction::SetLayerWatercolorFringeRadius {
                id: NodeId(id),
                radius,
            }
        }
        MacStudioCommand::SetLayerOpacity { id, opacity } => {
            StudioAction::SetLayerOpacity(NodeId(id), opacity)
        }
        MacStudioCommand::SetLayerBlendMode { id, blend_mode } => {
            let Some(mode) = str_to_blend_mode(&blend_mode) else {
                return false;
            };
            StudioAction::SetLayerBlendMode(NodeId(id), mode)
        }
        MacStudioCommand::SetLayerLockAlpha { id, locked } => {
            StudioAction::SetLayerLockAlpha(NodeId(id), locked)
        }
        MacStudioCommand::SetLayerClipping { id, clipping } => {
            StudioAction::SetLayerClipping(NodeId(id), clipping)
        }
        MacStudioCommand::RenameLayer { id, name } => StudioAction::RenameLayer {
            id: NodeId(id),
            name,
        },
        MacStudioCommand::NewCanvas { width, height } => StudioAction::NewCanvas { width, height },
        MacStudioCommand::NewCanvasWithTemplate {
            width,
            height,
            dpi,
            transparent_bg,
            print_template,
            enable_soft_proof,
        } => StudioAction::NewCanvasWithTemplate {
            width,
            height,
            dpi,
            transparent_bg,
            print_template,
            enable_soft_proof,
        },
        MacStudioCommand::SetPrintTemplate { template } => StudioAction::SetPrintTemplate(template),
        MacStudioCommand::TogglePrintTemplateGuides => StudioAction::TogglePrintTemplateGuides,
        MacStudioCommand::TogglePrintTemplateMask => StudioAction::TogglePrintTemplateMask,
        MacStudioCommand::SetPrintTemplateMaskOpacity { opacity } => {
            StudioAction::SetPrintTemplateMaskOpacity(opacity)
        }
        MacStudioCommand::SaveProject {
            tab_id,
            expected_generation,
        } => {
            match tab_id {
                Some(id) => ctrl.apply_action(
                    StudioAction::SaveTabProject {
                        tab_id: id,
                        expected_generation,
                    },
                    vw,
                    vh,
                ),
                None => ctrl.apply_action(StudioAction::SaveProject, vw, vh),
            }
            return ctrl.last_save_succeeded();
        }
        MacStudioCommand::SaveProjectAs {
            path,
            tab_id,
            expected_generation,
        } => {
            match tab_id {
                Some(id) => ctrl.apply_action(
                    StudioAction::SaveTabProjectAs {
                        tab_id: id,
                        expected_generation,
                        path: PathBuf::from(path),
                    },
                    vw,
                    vh,
                ),
                None => ctrl.apply_action(StudioAction::SaveProjectAs(PathBuf::from(path)), vw, vh),
            }
            return ctrl.last_save_succeeded();
        }
        MacStudioCommand::LoadProjectFrom { path } => {
            StudioAction::LoadProjectFrom(PathBuf::from(path))
        }
        MacStudioCommand::OpenExternalFile { path } => {
            StudioAction::OpenExternalFile(PathBuf::from(path))
        }
        MacStudioCommand::LoadProjectFromStaged {
            display_path,
            staged_path,
        } => StudioAction::LoadProjectFromStaged {
            display_path: PathBuf::from(display_path),
            staged_path: PathBuf::from(staged_path),
        },
        MacStudioCommand::OpenCloudProjectSnapshot {
            path,
            title,
            open_in_new_tab,
        } => {
            ctrl.apply_action(
                StudioAction::OpenCloudProjectSnapshot {
                    path: PathBuf::from(path),
                    title,
                    open_in_new_tab,
                },
                vw,
                vh,
            );
            return ctrl.last_cloud_open_succeeded();
        }
        MacStudioCommand::ExportPngTo { path } => StudioAction::ExportPngTo(PathBuf::from(path)),
        MacStudioCommand::ExportPsdTo { path } => StudioAction::ExportPsdTo(PathBuf::from(path)),
        MacStudioCommand::ImportImageAsLayer { path } => {
            StudioAction::ImportImageAsLayer(PathBuf::from(path))
        }
        MacStudioCommand::SetLocale { locale } => {
            let Some(loc) = Locale::from_tag(&locale) else {
                return false;
            };
            StudioAction::SetLocale(loc)
        }
        // P0: Autosave, Crash Recovery & Drag-and-Drop
        MacStudioCommand::RestoreRecoveryItem { id } => StudioAction::RestoreRecoveryItem(id),
        MacStudioCommand::DiscardRecoveryItem { id } => StudioAction::DiscardRecoveryItem(id),
        MacStudioCommand::RestoreAllRecoveryItems => StudioAction::RestoreAllRecoveryItems,
        MacStudioCommand::RestoreAutosave => StudioAction::RestoreAutosave,
        MacStudioCommand::DiscardAutosave => StudioAction::DiscardAutosave,
        MacStudioCommand::DiscardOwnedAutosaves => StudioAction::DiscardOwnedAutosaves,
        MacStudioCommand::DismissCrashNotice => StudioAction::DismissCrashNotice,
        MacStudioCommand::CheckExternalFileChanges => StudioAction::CheckExternalFileChanges,
        MacStudioCommand::ResolveConflictSaveCopy => StudioAction::ResolveConflictSaveCopy,
        MacStudioCommand::ResolveConflictReload => StudioAction::ResolveConflictReload,
        MacStudioCommand::ResolveConflictOverwrite => StudioAction::ResolveConflictOverwrite,
        MacStudioCommand::DismissExternalConflict => StudioAction::DismissExternalConflict,
        MacStudioCommand::SetSyncLibraryDir {
            path,
            persist_prefs,
        } => {
            if persist_prefs {
                StudioAction::SetSyncLibraryDir(path.map(PathBuf::from))
            } else {
                StudioAction::SetSyncLibraryDirWithoutPersist(path.map(PathBuf::from))
            }
        }
        MacStudioCommand::SyncLibraryNow => StudioAction::SyncLibraryNow,
        MacStudioCommand::RevealSyncLibraryDir => StudioAction::RevealSyncLibraryDir,
        MacStudioCommand::DropFile { path } => StudioAction::DropFile(PathBuf::from(path)),
        // P0: Free Transform
        MacStudioCommand::BeginFreeTransform => StudioAction::BeginFreeTransform,
        MacStudioCommand::CommitFreeTransform => StudioAction::CommitFreeTransform,
        MacStudioCommand::CancelFreeTransform => StudioAction::CancelFreeTransform,
        MacStudioCommand::SetTransformMode { mode } => {
            let Some(m) = str_to_transform_mode(&mode) else {
                return false;
            };
            StudioAction::SetTransformMode(m)
        }
        MacStudioCommand::FlipTransformHorizontal => StudioAction::FlipTransformHorizontal,
        MacStudioCommand::FlipTransformVertical => StudioAction::FlipTransformVertical,
        MacStudioCommand::TransformRotateByDeg { deg } => {
            StudioAction::TransformRotateBy(deg.to_radians())
        }
        MacStudioCommand::TransformScaleBy { factor } => StudioAction::TransformScaleBy(factor),
        // M3: Document Tabs
        MacStudioCommand::NewDocumentTab { width, height } => {
            StudioAction::NewDocumentTab { width, height }
        }
        MacStudioCommand::NewDocumentTabWithTemplate {
            width,
            height,
            dpi,
            transparent_bg,
            print_template,
            enable_soft_proof,
            title,
        } => StudioAction::NewDocumentTabWithTemplate {
            width,
            height,
            dpi,
            transparent_bg,
            print_template,
            enable_soft_proof,
            title,
        },
        MacStudioCommand::SwitchDocumentTab { index } => StudioAction::SwitchDocumentTab(index),
        MacStudioCommand::CloseDocumentTab { index } => StudioAction::CloseDocumentTab(index),
        // M3: AI Proposal
        MacStudioCommand::TriggerDemoAiProposal => StudioAction::TriggerDemoAiProposal,
        MacStudioCommand::ProposalSetOpacity { value } => StudioAction::ProposalSetOpacity(value),
        MacStudioCommand::ProposalSetSplitMode { enabled } => {
            StudioAction::ProposalSetSplitMode(enabled)
        }
        MacStudioCommand::ProposalSetSplitX { value } => StudioAction::ProposalSetSplitX(value),
        MacStudioCommand::ProposalAccept => StudioAction::ProposalAccept,
        MacStudioCommand::ProposalFork => StudioAction::ProposalFork,
        MacStudioCommand::ProposalReject => StudioAction::ProposalReject,
        MacStudioCommand::SetAiAssistEnabled { enabled } => {
            StudioAction::SetAiAssistEnabled(enabled)
        }
        MacStudioCommand::SetAiCleanupProvider { provider } => {
            let Some(p) = str_to_ai_provider(&provider) else {
                return false;
            };
            StudioAction::SetAiCleanupProvider(p)
        }
        MacStudioCommand::SetAiGeminiModel { model } => StudioAction::SetAiGeminiModel(model),
        MacStudioCommand::SetAiGeminiBaseUrl { base_url } => {
            StudioAction::SetAiGeminiBaseUrl(base_url)
        }
        MacStudioCommand::SetAiGeminiImageSize { size } => {
            let Some(sz) = str_to_gemini_image_size(&size) else {
                return false;
            };
            StudioAction::SetAiGeminiImageSize(sz)
        }
        MacStudioCommand::SetAiGeminiThinking { enabled } => {
            StudioAction::SetAiGeminiThinking(enabled)
        }
        MacStudioCommand::SetAiCodexModel { model } => StudioAction::SetAiCodexModel(model),
        MacStudioCommand::SetAiCodexExecutable { path } => StudioAction::SetAiCodexExecutable(path),
        MacStudioCommand::SetAiLineStyle { style } => {
            let Some(s) = str_to_cleanup_line_style(&style) else {
                return false;
            };
            StudioAction::SetAiLineStyle(s)
        }
        MacStudioCommand::SetAiAutoAlign { enabled } => StudioAction::SetAiAutoAlign(enabled),
        MacStudioCommand::SetAiShowInkingAnimation { enabled } => {
            StudioAction::SetAiShowInkingAnimation(enabled)
        }
        MacStudioCommand::SetAiTimelapseRecordStrokes { enabled } => {
            StudioAction::SetAiTimelapseRecordStrokes(enabled)
        }
        MacStudioCommand::AcknowledgeAiPrivacy => StudioAction::AcknowledgeAiPrivacy,
        MacStudioCommand::SaveGeminiApiKey { api_key } => StudioAction::SaveGeminiApiKey(api_key),
        MacStudioCommand::DeleteGeminiApiKey => StudioAction::DeleteGeminiApiKey,
        MacStudioCommand::RefreshAiCredentialStatus => StudioAction::RefreshAiCredentialStatus,
        MacStudioCommand::StartAiLineartCleanup {
            prompt,
            style,
            provider,
        } => {
            let parsed_style = match style {
                Some(s) => match str_to_cleanup_line_style(&s) {
                    Some(v) => Some(v),
                    None => return false,
                },
                None => None,
            };
            let parsed_provider = match provider {
                Some(p) => match str_to_ai_provider(&p) {
                    Some(v) => Some(v),
                    None => return false,
                },
                None => None,
            };
            StudioAction::StartAiLineartCleanup {
                prompt,
                style: parsed_style,
                provider: parsed_provider,
            }
        }
        MacStudioCommand::CancelAiLineartCleanup => StudioAction::CancelAiLineartCleanup,
        MacStudioCommand::ProposalSetCompareMode { mode } => {
            let Some(m) = str_to_proposal_compare_mode(&mode) else {
                return false;
            };
            StudioAction::ProposalSetCompareMode(m)
        }
        MacStudioCommand::ProposalNudgeOffset { dx, dy } => {
            StudioAction::ProposalNudgeOffset { dx, dy }
        }
        MacStudioCommand::ProposalResetOffset => StudioAction::ProposalResetOffset,
        MacStudioCommand::ProposalSetForceLumaAlpha { enabled } => {
            StudioAction::ProposalSetForceLumaAlpha(enabled)
        }
        MacStudioCommand::ProposalVectorizeWithCurrentBrush => {
            StudioAction::ProposalVectorizeWithCurrentBrush
        }
        MacStudioCommand::ProposalReplayInkingAnimation => {
            StudioAction::ProposalReplayInkingAnimation
        }
        MacStudioCommand::ProposalSkipInkingAnimation => StudioAction::ProposalSkipInkingAnimation,
        MacStudioCommand::VectorizeActiveLayer => StudioAction::VectorizeActiveLayer,
        // M3: Timelapse & Replay
        MacStudioCommand::ToggleTimelapseRecording => StudioAction::ToggleTimelapseRecording,
        MacStudioCommand::ToggleHoverTrajectory => StudioAction::ToggleHoverTrajectory,
        MacStudioCommand::ClearTimelapseRecording => StudioAction::ClearTimelapseRecording,
        MacStudioCommand::ToggleReplayMode => StudioAction::ToggleReplayMode,
        MacStudioCommand::SetReplaySource { source } => {
            let src = match source.as_str() {
                "trajectory" => ReplaySource::StrokeTrajectory,
                _ => ReplaySource::TimelapseFrames,
            };
            StudioAction::SetReplaySource(src)
        }
        MacStudioCommand::ToggleReplayShowCursor => StudioAction::ToggleReplayShowCursor,
        MacStudioCommand::ToggleReplayPlaying => StudioAction::ToggleReplayPlaying,
        MacStudioCommand::SetReplayProgress { progress } => {
            StudioAction::SetReplayProgress(progress)
        }
        MacStudioCommand::ExportTimelapseMp4To { path, target_secs } => {
            StudioAction::ExportTimelapseMp4To {
                path: PathBuf::from(path),
                target_secs,
            }
        }
        MacStudioCommand::ExportTrajectoryMp4To { path } => {
            StudioAction::ExportTrajectoryMp4To(PathBuf::from(path))
        }
        MacStudioCommand::ExportTrajectoryJsonTo { path } => {
            StudioAction::ExportTrajectoryJsonTo(PathBuf::from(path))
        }
        MacStudioCommand::ImportTrajectoryJsonForReplay { path } => {
            StudioAction::ImportTrajectoryJsonForReplay(PathBuf::from(path))
        }
        MacStudioCommand::ImportTrajectoryJsonRedraw { path } => {
            StudioAction::ImportTrajectoryJsonRedrawToCanvas(PathBuf::from(path))
        }
        // M3: Reference Image
        MacStudioCommand::ToggleReferenceWindow => StudioAction::ToggleReferenceWindow,
        MacStudioCommand::LoadReferenceImage { path } => {
            StudioAction::LoadReferenceImage(PathBuf::from(path))
        }
        MacStudioCommand::ClearReferenceImage => StudioAction::ClearReferenceImage,
        MacStudioCommand::ToggleReferenceFlipH => StudioAction::ToggleReferenceFlipH,
        MacStudioCommand::ToggleReferenceGrayscale => StudioAction::ToggleReferenceGrayscale,
        MacStudioCommand::SetReferenceZoom { zoom } => StudioAction::SetReferenceZoom(zoom),
        MacStudioCommand::PickReferenceColor { x, y } => StudioAction::PickReferenceColor { x, y },
        // M3: Blender 3D Bridge & Runtime
        MacStudioCommand::ToggleBridgeServer => StudioAction::ToggleBridgeServer,
        MacStudioCommand::FreezeBlenderLayers => StudioAction::FreezeBlenderLayers,
        MacStudioCommand::ClearBlenderLayers => StudioAction::ClearBlenderLayers,
        MacStudioCommand::SplitBlenderByDepth { threshold } => {
            StudioAction::SplitBlenderByDepth(threshold)
        }
        MacStudioCommand::ApplyPosterGradientMapPreset { preset } => {
            StudioAction::ApplyPosterGradientMapPreset(preset)
        }
        MacStudioCommand::RefreshBlenderDetection => StudioAction::RefreshBlenderDetection,
        MacStudioCommand::InstallBlenderOnDemand => StudioAction::InstallBlenderOnDemand,
        MacStudioCommand::InstallBlenderBridgeExtension => {
            StudioAction::InstallBlenderBridgeExtension
        }
        MacStudioCommand::SetCustomBlenderPath { path } => StudioAction::SetCustomBlenderPath(path),
        MacStudioCommand::LaunchBlenderWithBridge { blend_path } => {
            StudioAction::LaunchBlenderWithBridge { blend_path }
        }
        // M3: Guides, Symmetry, Selection, Masks, Filters & Document Transforms
        MacStudioCommand::SetSymmetryMode { mode } => {
            let Some(m) = str_to_symmetry_mode(&mode) else {
                return false;
            };
            StudioAction::SetSymmetryMode(m)
        }
        MacStudioCommand::SetSymmetryRadialCount { count } => {
            StudioAction::SetSymmetryRadialCount(count)
        }
        MacStudioCommand::SetRulerMode { mode } => {
            let Some(m) = str_to_ruler_mode(&mode) else {
                return false;
            };
            StudioAction::SetRulerMode(m)
        }
        MacStudioCommand::SetSelectionOp { op } => {
            let Some(parsed) = str_to_selection_op(&op) else {
                return false;
            };
            StudioAction::SetSelectionOp(parsed)
        }
        MacStudioCommand::SelectAll => StudioAction::SelectAll,
        MacStudioCommand::Deselect => StudioAction::Deselect,
        MacStudioCommand::CancelSelectionDrag => StudioAction::CancelSelectionDrag,
        MacStudioCommand::InvertSelection => StudioAction::InvertSelection,
        MacStudioCommand::AddLayerMask { id } => StudioAction::AddLayerMask(NodeId(id)),
        MacStudioCommand::DeleteLayerMask { id } => StudioAction::DeleteLayerMask(NodeId(id)),
        MacStudioCommand::ToggleLayerMaskEnabled { id } => {
            StudioAction::ToggleLayerMaskEnabled(NodeId(id))
        }
        MacStudioCommand::ToggleEditLayerMask { id } => {
            StudioAction::ToggleEditLayerMask(NodeId(id))
        }
        MacStudioCommand::ApplyHueSaturation {
            hue_deg,
            sat_delta,
            light_delta,
        } => StudioAction::ApplyHueSaturation {
            hue_deg,
            sat_delta,
            light_delta,
        },
        MacStudioCommand::PreviewHueSaturation {
            hue_deg,
            sat_delta,
            light_delta,
        } => StudioAction::PreviewHueSaturation {
            hue_deg,
            sat_delta,
            light_delta,
        },
        MacStudioCommand::ApplyBrightnessContrast {
            brightness,
            contrast,
        } => StudioAction::ApplyBrightnessContrast {
            brightness,
            contrast,
        },
        MacStudioCommand::PreviewBrightnessContrast {
            brightness,
            contrast,
        } => StudioAction::PreviewBrightnessContrast {
            brightness,
            contrast,
        },
        MacStudioCommand::ApplyGaussianBlur { radius } => StudioAction::ApplyGaussianBlur(radius),
        MacStudioCommand::PreviewGaussianBlur { radius } => {
            StudioAction::PreviewGaussianBlur(radius)
        }
        MacStudioCommand::ApplyInvertColors => StudioAction::ApplyInvertColors,
        MacStudioCommand::PreviewInvertColors => StudioAction::PreviewInvertColors,
        MacStudioCommand::SetLassoFillFeather { px } => StudioAction::SetLassoFillFeather(px),
        MacStudioCommand::ApplyGradientMap { stops } => {
            StudioAction::ApplyGradientMap(gradient_stops(stops))
        }
        MacStudioCommand::PreviewGradientMap { stops } => {
            StudioAction::PreviewGradientMap(gradient_stops(stops))
        }
        MacStudioCommand::PreviewGradientMapLayer { id, stops } => {
            StudioAction::PreviewGradientMapLayer {
                id: NodeId(id),
                stops: gradient_stops(stops),
            }
        }
        MacStudioCommand::AddGradientMapLayer { stops } => {
            StudioAction::AddAdjustmentLayer(AdjustmentSpec::GradientMap {
                stops: gradient_stops(stops),
            })
        }
        MacStudioCommand::UpdateGradientMapLayer { id, stops } => {
            StudioAction::UpdateAdjustmentLayer {
                id: NodeId(id),
                spec: AdjustmentSpec::GradientMap {
                    stops: gradient_stops(stops),
                },
            }
        }
        MacStudioCommand::ApplyToneCurves { rgb } => StudioAction::ApplyToneCurves {
            rgb,
            r: vec![[0.0, 0.0], [1.0, 1.0]],
            g: vec![[0.0, 0.0], [1.0, 1.0]],
            b: vec![[0.0, 0.0], [1.0, 1.0]],
        },
        MacStudioCommand::PreviewToneCurves { rgb } => StudioAction::PreviewToneCurves {
            rgb,
            r: vec![[0.0, 0.0], [1.0, 1.0]],
            g: vec![[0.0, 0.0], [1.0, 1.0]],
            b: vec![[0.0, 0.0], [1.0, 1.0]],
        },
        MacStudioCommand::ApplyLevels {
            black,
            gamma,
            white,
        } => StudioAction::ApplyLevels {
            black,
            gamma,
            white,
        },
        MacStudioCommand::PreviewLevels {
            black,
            gamma,
            white,
        } => StudioAction::PreviewLevels {
            black,
            gamma,
            white,
        },
        MacStudioCommand::ApplyOutlineStroke { width_px, color } => {
            StudioAction::ApplyOutlineStroke { width_px, color }
        }
        MacStudioCommand::PreviewOutlineStroke { width_px, color } => {
            StudioAction::PreviewOutlineStroke { width_px, color }
        }
        MacStudioCommand::ApplyDropShadow {
            offset_x,
            offset_y,
            blur_radius,
            color,
        } => StudioAction::ApplyDropShadow {
            offset_x,
            offset_y,
            blur_radius,
            color,
        },
        MacStudioCommand::PreviewDropShadow {
            offset_x,
            offset_y,
            blur_radius,
            color,
        } => StudioAction::PreviewDropShadow {
            offset_x,
            offset_y,
            blur_radius,
            color,
        },
        MacStudioCommand::ApplyFilmGrain {
            amount,
            monochrome,
            seed,
        } => StudioAction::ApplyFilmGrain {
            amount,
            monochrome,
            seed,
        },
        MacStudioCommand::PreviewFilmGrain {
            amount,
            monochrome,
            seed,
        } => StudioAction::PreviewFilmGrain {
            amount,
            monochrome,
            seed,
        },
        MacStudioCommand::ApplyChromaticAberration { shift_px, radial } => {
            StudioAction::ApplyChromaticAberration { shift_px, radial }
        }
        MacStudioCommand::PreviewChromaticAberration { shift_px, radial } => {
            StudioAction::PreviewChromaticAberration { shift_px, radial }
        }
        MacStudioCommand::ApplyHalftoneDots {
            cell_size,
            contrast,
            angle_deg,
        } => StudioAction::ApplyHalftoneDots {
            cell_size,
            contrast,
            angle_deg,
        },
        MacStudioCommand::PreviewHalftoneDots {
            cell_size,
            contrast,
            angle_deg,
        } => StudioAction::PreviewHalftoneDots {
            cell_size,
            contrast,
            angle_deg,
        },
        MacStudioCommand::ClearFilterPreview => StudioAction::ClearFilterPreview,
        MacStudioCommand::FlipCanvasDocumentHorizontal => {
            StudioAction::FlipCanvasDocumentHorizontal
        }
        MacStudioCommand::FlipCanvasDocumentVertical => StudioAction::FlipCanvasDocumentVertical,
        MacStudioCommand::RotateCanvasDocument90Cw => StudioAction::RotateCanvasDocument90Cw,
        MacStudioCommand::ResizeCanvas {
            width,
            height,
            anchor_center,
        } => StudioAction::ResizeCanvas {
            width,
            height,
            anchor_center,
        },
        // P1: Animation & Split Preview
        MacStudioCommand::ToggleAnimationTimeline => StudioAction::ToggleAnimationTimeline,
        MacStudioCommand::AddAnimationFrame => StudioAction::AddAnimationFrame,
        MacStudioCommand::DuplicateAnimationFrame => StudioAction::DuplicateAnimationFrame,
        MacStudioCommand::DeleteAnimationFrame => StudioAction::DeleteAnimationFrame,
        MacStudioCommand::SelectAnimationFrame { index } => {
            StudioAction::SelectAnimationFrame(index)
        }
        MacStudioCommand::ToggleAnimationPlayback => StudioAction::ToggleAnimationPlayback,
        MacStudioCommand::SetAnimationFps { fps } => StudioAction::SetAnimationFps(fps),
        MacStudioCommand::ToggleOnionSkin => StudioAction::ToggleOnionSkin,
        MacStudioCommand::SetOnionSkinOpacity { value } => StudioAction::SetOnionSkinOpacity(value),
        MacStudioCommand::SetSplitViewMode { mode } => {
            let Some(m) = str_to_split_view_mode(&mode) else {
                return false;
            };
            StudioAction::SetSplitViewMode(m)
        }
        MacStudioCommand::ToggleSplitGrayscale => StudioAction::ToggleSplitGrayscale,
        // P2: Native macOS HIG & Pro App parity
        MacStudioCommand::SetThemeMode {
            mode,
            prefers_light,
        } => match mode.as_str() {
            "system" => {
                ctrl.set_theme_follow_system(prefers_light);
                return true;
            }
            "light" => StudioAction::SelectTheme("saier_light".to_owned()),
            "dark" => StudioAction::SelectTheme("saier_dark".to_owned()),
            _ => return false,
        },
        MacStudioCommand::ReorderLayer {
            dragged_id,
            target_id,
            place_above,
        } => {
            return ctrl.reorder_layer_relative(NodeId(dragged_id), NodeId(target_id), place_above);
        }
        MacStudioCommand::MoveLayerIntoGroup { layer_id, group_id } => {
            return ctrl.move_layer_into_group(NodeId(layer_id), NodeId(group_id));
        }
        MacStudioCommand::MoveLayerOutOfGroup { id } => {
            return ctrl.move_layer_out_of_group(NodeId(id));
        }
        MacStudioCommand::ToggleGroupCollapsed { id } => {
            StudioAction::ToggleGroupCollapsed(NodeId(id))
        }
        MacStudioCommand::CutSelection => StudioAction::CutSelection,
        MacStudioCommand::CopySelection => StudioAction::CopySelection,
        MacStudioCommand::PasteClipboard => StudioAction::PasteClipboard,
        MacStudioCommand::ExpandSelection { px } => StudioAction::ExpandSelection(px),
        MacStudioCommand::ContractSelection { px } => StudioAction::ContractSelection(px),
        MacStudioCommand::FeatherSelection { px } => StudioAction::FeatherSelection(px),
        MacStudioCommand::SelectLayerOpacity { id } => StudioAction::SelectLayerOpacity(NodeId(id)),
        MacStudioCommand::CropToSelection => StudioAction::CropToSelection,
        MacStudioCommand::AddAdjustmentLayer { kind } => {
            let Some(spec) = str_to_adjustment_spec(&kind) else {
                return false;
            };
            StudioAction::AddAdjustmentLayer(spec)
        }
        MacStudioCommand::ClearRecentArtworks => StudioAction::ClearRecentArtworks,
        MacStudioCommand::PruneMissingRecentArtworks => StudioAction::PruneMissingRecentArtworks,
        MacStudioCommand::RelocateRecentArtwork { old_path, new_path } => {
            StudioAction::RelocateRecentArtwork {
                old_path,
                new_path: PathBuf::from(new_path),
            }
        }
        MacStudioCommand::TriggerKeyChord {
            code,
            cmd,
            shift,
            alt,
            timestamp_ms,
        } => {
            let Some(key_code) = str_to_key_code_name(&code) else {
                return false;
            };
            let chord = KeyChord {
                code: key_code,
                cmd_or_ctrl: cmd,
                shift,
                alt,
            };
            if ctrl.keymap().resolve(chord) == Some(KeyCommand::ExportPsd) {
                ctrl.request_export_psd_panel();
                return true;
            }
            return match timestamp_ms {
                Some(ms) => ctrl.handle_key_down_chord(chord, ms, vw, vh),
                None => ctrl.handle_key_chord(chord, vw, vh),
            };
        }
        MacStudioCommand::KeyUpCode { code, timestamp_ms } => {
            return str_to_key_code_name(&code)
                .is_some_and(|code| ctrl.handle_key_up_code(code, timestamp_ms));
        }
        MacStudioCommand::ReleaseSpringTool {} => return ctrl.release_spring_tool(),
        MacStudioCommand::ClearPendingExportPsdPanel => {
            ctrl.clear_pending_export_psd_panel();
            return true;
        }
        MacStudioCommand::CommitActiveVectorCurve => StudioAction::CommitActiveVectorCurve,
        MacStudioCommand::CancelActiveVectorCurve => StudioAction::CancelActiveVectorCurve,
        MacStudioCommand::RasterizeVectorLayer { id } => {
            StudioAction::RasterizeVectorLayer(NodeId(id))
        }
        MacStudioCommand::RecolorActiveVectorLayer { color } => {
            StudioAction::RecolorActiveVectorLayer(color)
        }
        MacStudioCommand::SelectVectorStroke {
            stroke_id,
            additive,
        } => StudioAction::SelectVectorStroke {
            stroke_id,
            additive,
        },
        MacStudioCommand::ClearVectorStrokeSelection => StudioAction::ClearVectorStrokeSelection,
        MacStudioCommand::SetSelectedVectorStrokesWidth { width } => {
            StudioAction::SetSelectedVectorStrokesWidth(width)
        }
        MacStudioCommand::SetSelectedVectorStrokesColor { color } => {
            StudioAction::SetSelectedVectorStrokesColor(color)
        }
        MacStudioCommand::SetSelectedVectorStrokesBrushPreset { preset_id } => {
            StudioAction::SetSelectedVectorStrokesBrushPreset(preset_id)
        }
        MacStudioCommand::DeleteSelectedVectorStrokes => StudioAction::DeleteSelectedVectorStrokes,
        MacStudioCommand::SetVectorEraseMode { mode } => {
            let Some(m) = str_to_vector_erase_mode(&mode) else {
                return false;
            };
            StudioAction::SetVectorEraseMode(m)
        }
        MacStudioCommand::ToggleSelectedVectorAnchorCorner => {
            StudioAction::ToggleSelectedVectorAnchorCorner
        }
        MacStudioCommand::SplitSelectedVectorStroke => StudioAction::SplitSelectedVectorStroke,
        MacStudioCommand::JoinSelectedVectorStrokes => StudioAction::JoinSelectedVectorStrokes,
        MacStudioCommand::TransformSelectedVectorStrokes {
            dx,
            dy,
            scale_x,
            scale_y,
            rotation_rad,
        } => StudioAction::TransformSelectedVectorStrokes {
            dx,
            dy,
            scale_x,
            scale_y,
            rotation_rad,
        },
        MacStudioCommand::SetFillTolerance { tolerance } => {
            StudioAction::SetFillTolerance(tolerance)
        }
        MacStudioCommand::SetFillCloseGap { px } => StudioAction::SetFillCloseGap(px),
        MacStudioCommand::SetFillExpand { px } => StudioAction::SetFillExpand(px),
        MacStudioCommand::SetFillSampleMode { mode } => {
            let Some(m) = str_to_sample_source_mode(&mode) else {
                return false;
            };
            StudioAction::SetFillSampleMode(m)
        }
        MacStudioCommand::SetWandTolerance { tolerance } => {
            StudioAction::SetWandTolerance(tolerance)
        }
        MacStudioCommand::SetWandCloseGap { px } => StudioAction::SetWandCloseGap(px),
        MacStudioCommand::SetWandContiguous { contiguous } => {
            StudioAction::SetWandContiguous(contiguous)
        }
        MacStudioCommand::SetWandSampleMode { mode } => {
            let Some(m) = str_to_sample_source_mode(&mode) else {
                return false;
            };
            StudioAction::SetWandSampleMode(m)
        }
        MacStudioCommand::SetLiquifyMode { mode } => {
            let Some(m) = str_to_liquify_mode(&mode) else {
                return false;
            };
            StudioAction::SetLiquifyMode(m)
        }
        MacStudioCommand::SetLiquifyStrength { strength } => {
            StudioAction::SetLiquifyStrength(strength)
        }
        MacStudioCommand::SetGradientRadial { radial } => StudioAction::SetGradientRadial(radial),
        MacStudioCommand::SetGradientToTransparent { to_transparent } => {
            StudioAction::SetGradientToTransparent(to_transparent)
        }
        MacStudioCommand::FillSelection => StudioAction::FillSelection,
        MacStudioCommand::StrokeSelection { width_px } => {
            StudioAction::StrokeSelection { width_px }
        }
        MacStudioCommand::SetCanvasDpi { dpi } => StudioAction::SetCanvasDpi(dpi),
        MacStudioCommand::SetTransformMeshGrid { cols, rows } => {
            StudioAction::SetTransformMeshGrid { cols, rows }
        }
        MacStudioCommand::SelectLayerMulti {
            id,
            additive,
            range,
        } => StudioAction::SelectLayerMulti {
            id: NodeId(id),
            additive,
            range,
        },
        MacStudioCommand::SetSelectedLayersVisible { visible } => {
            StudioAction::SetSelectedLayersVisible(visible)
        }
        MacStudioCommand::SetSelectedLayersLocked { locked } => {
            StudioAction::SetSelectedLayersLocked(locked)
        }
        MacStudioCommand::DeleteSelectedLayers => StudioAction::DeleteSelectedLayers,
        MacStudioCommand::GroupSelectedLayers => StudioAction::GroupSelectedLayers,
        MacStudioCommand::SetLayerLocked { id, locked } => {
            StudioAction::SetLayerLocked(NodeId(id), locked)
        }
        MacStudioCommand::SetLayerSelectionSource {
            id,
            selection_source,
        } => StudioAction::SetLayerSelectionSource(NodeId(id), selection_source),
        MacStudioCommand::SetLayerPaperTexture {
            id,
            kind,
            scale,
            strength,
        } => {
            let existing = ctrl
                .store()
                .snapshot("main")
                .ok()
                .and_then(|s| s.node(NodeId(id)).and_then(|n| n.paper_texture.clone()));
            let tex = kind.and_then(|k| {
                if k == "none" || k.is_empty() {
                    None
                } else {
                    Some(LayerPaperTexture {
                        kind: k,
                        scale: scale
                            .unwrap_or_else(|| existing.as_ref().map_or(1.0, |t| t.scale))
                            .clamp(0.1, 16.0),
                        strength: strength
                            .unwrap_or_else(|| existing.as_ref().map_or(0.35, |t| t.strength))
                            .clamp(0.0, 1.0),
                    })
                }
            });
            StudioAction::SetLayerPaperTexture {
                id: NodeId(id),
                texture: tex,
            }
        }
        MacStudioCommand::AddTextLayer { text, font_size } => {
            let (cw_u, ch_u) = ctrl
                .store()
                .snapshot("main")
                .map(|s| s.canvas_size)
                .unwrap_or((1024, 1024));
            let cw = cw_u as f32;
            let ch = ch_u as f32;
            let font_family = saier_studio::text_render::list_system_fonts()
                .first()
                .cloned()
                .unwrap_or_else(|| "Default".to_owned());
            StudioAction::AddTextLayer(TextLayerSpec {
                text: if text.is_empty() {
                    "Saier".to_owned()
                } else {
                    text
                },
                font_family,
                font_size: font_size.unwrap_or(42.0).clamp(8.0, 240.0),
                x: (cw * 0.25).max(32.0),
                y: (ch * 0.25).max(32.0),
                ..TextLayerSpec::default()
            })
        }
        MacStudioCommand::UpdateTextLayer {
            id,
            text,
            font_family,
            font_size,
            vertical,
            outline_width,
        } => {
            let mut spec = ctrl
                .store()
                .snapshot("main")
                .ok()
                .and_then(|s| match s.node(NodeId(id)).map(|n| &n.content) {
                    Some(NodeContent::Text { spec, .. }) => Some(spec.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            spec.text = text;
            spec.font_family = font_family;
            spec.font_size = font_size.clamp(8.0, 240.0);
            spec.orientation = if vertical {
                TextOrientation::Vertical
            } else {
                TextOrientation::Horizontal
            };
            spec.outline_width = outline_width.clamp(0.0, 24.0);
            StudioAction::UpdateTextLayer {
                id: NodeId(id),
                spec,
            }
        }
        MacStudioCommand::RasterizeTextLayer { id } => StudioAction::RasterizeTextLayer(NodeId(id)),
        MacStudioCommand::BeginTextEdit { id } => StudioAction::BeginTextEdit(NodeId(id)),
        MacStudioCommand::CommitTextEdit => StudioAction::CommitTextEdit,
        MacStudioCommand::CancelTextEdit => StudioAction::CancelTextEdit,
        MacStudioCommand::TextEditInsert { text } => StudioAction::TextEditInsert(text),
        MacStudioCommand::TextEditPreedit {
            text,
            start,
            length,
        } => StudioAction::TextEditPreedit {
            text,
            start,
            length,
        },
        MacStudioCommand::TextEditKey { key, extend } => {
            let key_action = match key.to_ascii_lowercase().as_str() {
                "backspace" => TextEditKeyAction::Backspace,
                "delete" => TextEditKeyAction::Delete,
                "enter" | "return" | "new_line" => TextEditKeyAction::Enter,
                "left" => TextEditKeyAction::Left { extend },
                "right" => TextEditKeyAction::Right { extend },
                "up" => TextEditKeyAction::Up { extend },
                "down" => TextEditKeyAction::Down { extend },
                "home" => TextEditKeyAction::Home { extend },
                "end" => TextEditKeyAction::End { extend },
                "select_all" => TextEditKeyAction::SelectAll,
                _ => return false,
            };
            StudioAction::TextEditKey(key_action)
        }
        MacStudioCommand::UpdateActiveTextEditSpec {
            text,
            font_family,
            font_size,
            font_weight,
            italic,
            align,
            vertical,
            letter_spacing,
            line_height,
            outline_width,
            rotation_deg,
            flip_x,
            flip_y,
        } => {
            let Some(ov) = ctrl.view_model_for_frame(false).text_edit_overlay else {
                return false;
            };
            let mut spec = ov.spec;
            if let Some(v) = text {
                spec.text = v;
            }
            if let Some(v) = font_family {
                spec.font_family = v;
            }
            if let Some(v) = font_size {
                spec.font_size = v.clamp(8.0, 480.0);
            }
            if let Some(v) = font_weight {
                spec.font_weight = v.clamp(100, 900);
            }
            if let Some(v) = italic {
                spec.italic = v;
            }
            if let Some(a) = align {
                spec.align = match a.as_str() {
                    "center" => TextAlign::Center,
                    "right" => TextAlign::Right,
                    _ => TextAlign::Left,
                };
            }
            if let Some(v) = vertical {
                spec.orientation = if v {
                    TextOrientation::Vertical
                } else {
                    TextOrientation::Horizontal
                };
            }
            if let Some(v) = letter_spacing {
                spec.letter_spacing = v.clamp(-20.0, 200.0);
            }
            if let Some(v) = line_height {
                spec.line_height = v.clamp(0.5, 4.0);
            }
            if let Some(v) = outline_width {
                spec.outline_width = v.clamp(0.0, 32.0);
            }
            if let Some(v) = rotation_deg {
                spec.rotation_deg = v;
            }
            if let Some(v) = flip_x {
                spec.flip_x = v;
            }
            if let Some(v) = flip_y {
                spec.flip_y = v;
            }
            StudioAction::UpdateActiveTextEditSpec(spec)
        }
        MacStudioCommand::AddRulerLayer { kind } => {
            StudioAction::AddRulerLayer(str_to_ruler_layer_kind(&kind))
        }
        MacStudioCommand::FocusRulerLayer { id } => StudioAction::FocusRulerLayer(NodeId(id)),
        MacStudioCommand::UpdateRulerLayer {
            id,
            kind,
            snap_enabled,
            snap_vertical,
            grid_density,
            angle_deg,
            level_horizon,
            preview_only,
        } => {
            let mut spec = ctrl
                .store()
                .snapshot("main")
                .ok()
                .and_then(|s| match s.node(NodeId(id)).map(|n| &n.content) {
                    Some(NodeContent::Ruler(spec)) => Some(spec.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            spec.kind = str_to_ruler_layer_kind(&kind);
            spec.snap_enabled = snap_enabled;
            spec.snap_vertical = snap_vertical;
            if let Some(d) = grid_density {
                spec.grid_density = d.clamp(2, 32);
            }
            if let Some(deg) = angle_deg {
                spec.angle_rad = deg.to_radians();
            }
            if level_horizon {
                saier_studio::rulers::level_ruler_horizon(&mut spec);
            }
            if preview_only {
                StudioAction::PreviewRulerLayer {
                    id: NodeId(id),
                    spec,
                }
            } else {
                StudioAction::UpdateRulerLayer {
                    id: NodeId(id),
                    spec,
                }
            }
        }
        MacStudioCommand::SetStylusBackend { backend } => {
            StudioAction::SetStylusBackend(str_to_stylus_backend(&backend))
        }
        MacStudioCommand::SetDocumentColorGamut {
            gamut,
            convert_pixels,
        } => {
            let Some(g) = str_to_color_gamut(&gamut) else {
                return false;
            };
            StudioAction::SetDocumentColorGamut {
                gamut: g,
                convert_pixels,
            }
        }
        MacStudioCommand::SetSoftProofProfile { profile } => {
            let Some(p) = str_to_soft_proof_profile(&profile) else {
                return false;
            };
            StudioAction::SetSoftProofProfile(p)
        }
        MacStudioCommand::ToggleSoftProof => StudioAction::ToggleSoftProof,
        MacStudioCommand::ToggleGamutWarning => StudioAction::ToggleGamutWarning,
        MacStudioCommand::ToggleSimulatePaperWhite => StudioAction::ToggleSimulatePaperWhite,
        MacStudioCommand::SetProofRenderingIntent { intent } => {
            let Some(i) = str_to_rendering_intent(&intent) else {
                return false;
            };
            StudioAction::SetProofRenderingIntent(i)
        }
        MacStudioCommand::SetWorkspacePreset { preset } => {
            let Some(p) = WorkspacePreset::from_str(&preset) else {
                return false;
            };
            StudioAction::SetWorkspacePreset(p)
        }
        MacStudioCommand::ToggleLeftDock => StudioAction::ToggleLeftDock,
        MacStudioCommand::ToggleRightDock => StudioAction::ToggleRightDock,
        MacStudioCommand::SetDockVisibility { left, right } => {
            StudioAction::SetDockVisibility { left, right }
        }
        MacStudioCommand::SetToolStripSide { side } => {
            let Some(s) = DockSide::from_str(&side) else {
                return false;
            };
            StudioAction::SetToolStripSide(s)
        }
        MacStudioCommand::SetShowToolStrip { enabled } => StudioAction::SetShowToolStrip(enabled),
        MacStudioCommand::PanToDocPoint { x, y } => StudioAction::PanToDocPoint(x, y),
        MacStudioCommand::TogglePanelSide { panel } => {
            let Some(p) = StudioPanelId::from_str(&panel) else {
                return false;
            };
            StudioAction::TogglePanelSide(p)
        }
        MacStudioCommand::DockPanelToSide { panel, side } => {
            let (Some(p), Some(s)) = (StudioPanelId::from_str(&panel), DockSide::from_str(&side))
            else {
                return false;
            };
            StudioAction::DockPanelToSide { panel: p, side: s }
        }
        MacStudioCommand::DockPanelToLeftOuter { panel } => {
            let Some(p) = StudioPanelId::from_str(&panel) else {
                return false;
            };
            StudioAction::DockPanelToLeftOuter(p)
        }
        MacStudioCommand::SetLeftOuterDockWidth { width } => {
            StudioAction::SetLeftOuterDockWidth(width)
        }
        MacStudioCommand::CompleteOnboarding => StudioAction::CompleteOnboarding,
        MacStudioCommand::ReopenOnboarding => StudioAction::ReopenOnboarding,
        MacStudioCommand::SetShowWelcomeOnStartup { enabled } => {
            StudioAction::SetShowWelcomeOnStartup(enabled)
        }
        MacStudioCommand::TogglePanelCollapsed { panel } => {
            let Some(p) = StudioPanelId::from_str(&panel) else {
                return false;
            };
            StudioAction::TogglePanelCollapsed(p)
        }
        MacStudioCommand::SetPanelFloating { panel, floating } => {
            let Some(p) = StudioPanelId::from_str(&panel) else {
                return false;
            };
            StudioAction::SetPanelFloating { panel: p, floating }
        }
        MacStudioCommand::TogglePanelFloating { panel } => {
            let Some(p) = StudioPanelId::from_str(&panel) else {
                return false;
            };
            StudioAction::TogglePanelFloating(p)
        }
        MacStudioCommand::SetPanelHidden { panel, hidden } => {
            let Some(p) = StudioPanelId::from_str(&panel) else {
                return false;
            };
            StudioAction::SetPanelHidden { panel: p, hidden }
        }
        MacStudioCommand::TogglePanelHidden { panel } => {
            let Some(p) = StudioPanelId::from_str(&panel) else {
                return false;
            };
            StudioAction::TogglePanelHidden(p)
        }
        MacStudioCommand::SetDockMetrics {
            left_width,
            right_width,
            left_split_ratio,
            right_split_ratio,
        } => StudioAction::SetDockMetrics {
            left_width,
            right_width,
            left_split_ratio,
            right_split_ratio,
        },
        MacStudioCommand::SetFloatingPanelRect {
            panel,
            x,
            y,
            width,
            height,
        } => {
            let Some(p) = StudioPanelId::from_str(&panel) else {
                return false;
            };
            StudioAction::SetFloatingPanelRect {
                panel: p,
                rect: FloatingPanelRect {
                    x,
                    y,
                    width,
                    height,
                },
            }
        }
        MacStudioCommand::SaveCustomWorkspace { name } => StudioAction::SaveCustomWorkspace(name),
        MacStudioCommand::ApplyCustomWorkspace { name } => StudioAction::ApplyCustomWorkspace(name),
        MacStudioCommand::DeleteCustomWorkspace { name } => {
            StudioAction::DeleteCustomWorkspace(name)
        }
        MacStudioCommand::ResetWorkspaceLayout => StudioAction::ResetWorkspaceLayout,
        MacStudioCommand::MaybeStartStartupUpdateCheck => {
            ctrl.maybe_start_startup_update_check();
            return true;
        }
        MacStudioCommand::SetAutoCheckUpdates { enabled, persist } => {
            if !persist {
                ctrl.sync_auto_check_updates_in_memory(enabled);
                return true;
            }
            StudioAction::SetAutoCheckUpdates(enabled)
        }
        MacStudioCommand::CheckForUpdates => StudioAction::CheckForUpdates,
        MacStudioCommand::DownloadUpdate => StudioAction::DownloadUpdate,
        MacStudioCommand::ReleaseUntitledCanvasNumbers => {
            ctrl.release_untitled_canvas_numbers();
            return true;
        }
        MacStudioCommand::LaunchDownloadedUpdate => StudioAction::LaunchDownloadedUpdate,
        MacStudioCommand::DismissUpdateBanner => StudioAction::DismissUpdateBanner,
        MacStudioCommand::SkipUpdateVersion { version, persist } => {
            if !persist {
                ctrl.sync_skipped_update_version_in_memory(version);
                return true;
            }
            StudioAction::SkipUpdateVersion(version)
        }
        MacStudioCommand::RunPluginAction {
            plugin_id,
            action_id,
            params,
        } => StudioAction::RunPluginAction {
            plugin_id,
            action_id,
            params,
        },
        MacStudioCommand::TogglePluginEnabled { plugin_id } => {
            StudioAction::TogglePluginEnabled(plugin_id)
        }
        MacStudioCommand::InstallPlugin { path } => {
            StudioAction::InstallPluginFromPath(PathBuf::from(path))
        }
        MacStudioCommand::UninstallPlugin { plugin_id } => StudioAction::UninstallPlugin(plugin_id),
        MacStudioCommand::ReloadPlugins => StudioAction::ReloadPlugins,
        MacStudioCommand::ExportStarterPlugin { path } => {
            StudioAction::ExportStarterPluginTemplate(PathBuf::from(path))
        }
        MacStudioCommand::RevealPluginsDir => StudioAction::RevealPluginsDir,
        MacStudioCommand::SelectTheme { theme_id } => StudioAction::SelectTheme(theme_id),
        MacStudioCommand::RefreshComponents => StudioAction::RefreshComponents,
        MacStudioCommand::InstallComponentFromPath {
            component_id,
            path,
            version,
            sha256,
        } => StudioAction::InstallComponentFromPath {
            component_id,
            path: PathBuf::from(path),
            version,
            sha256,
        },
        MacStudioCommand::RollbackComponent { component_id } => {
            StudioAction::RollbackComponent(component_id)
        }
        MacStudioCommand::UninstallComponent { component_id } => {
            StudioAction::UninstallComponent(component_id)
        }
        MacStudioCommand::CancelComponentJob => StudioAction::CancelComponentJob,
        MacStudioCommand::RevealComponentsDir => StudioAction::RevealComponentsDir,
    };
    ctrl.apply_action(action, vw, vh);
    true
}

#[must_use]
pub const fn tool_to_str(tool: ActiveTool) -> &'static str {
    match tool {
        ActiveTool::Pen => "pen",
        ActiveTool::BinaryPen => "binary_pen",
        ActiveTool::Pencil => "pencil",
        ActiveTool::Marker => "marker",
        ActiveTool::Watercolor => "watercolor",
        ActiveTool::Airbrush => "airbrush",
        ActiveTool::Smudge => "smudge",
        ActiveTool::Blur => "blur",
        ActiveTool::Liquify => "liquify",
        ActiveTool::Eraser => "eraser",
        ActiveTool::FloodFill => "flood_fill",
        ActiveTool::LassoFill => "lasso_fill",
        ActiveTool::VectorIntersectionEraser => "vector_eraser",
        ActiveTool::VectorCurve => "vector_curve",
        ActiveTool::VectorLine => "vector_line",
        ActiveTool::VectorEdit => "vector_edit",
        ActiveTool::VectorPressure => "vector_pressure",
        ActiveTool::Gradient => "gradient",
        ActiveTool::Text => "text",
        ActiveTool::Eyedropper => "eyedropper",
        ActiveTool::SelectRect => "select_rect",
        ActiveTool::SelectEllipse => "select_ellipse",
        ActiveTool::SelectLasso => "select_lasso",
        ActiveTool::MagicWand => "magic_wand",
        ActiveTool::SelectionPen => "selection_pen",
        ActiveTool::SelectionEraser => "selection_eraser",
    }
}

#[must_use]
pub fn str_to_tool(name: &str) -> Option<ActiveTool> {
    match name {
        "pen" => Some(ActiveTool::Pen),
        "binary_pen" => Some(ActiveTool::BinaryPen),
        "pencil" => Some(ActiveTool::Pencil),
        "marker" => Some(ActiveTool::Marker),
        "watercolor" => Some(ActiveTool::Watercolor),
        "airbrush" => Some(ActiveTool::Airbrush),
        "smudge" => Some(ActiveTool::Smudge),
        "blur" => Some(ActiveTool::Blur),
        "liquify" => Some(ActiveTool::Liquify),
        "eraser" => Some(ActiveTool::Eraser),
        "flood_fill" => Some(ActiveTool::FloodFill),
        "lasso_fill" => Some(ActiveTool::LassoFill),
        "vector_eraser" => Some(ActiveTool::VectorIntersectionEraser),
        "vector_curve" => Some(ActiveTool::VectorCurve),
        "vector_line" => Some(ActiveTool::VectorLine),
        "vector_edit" => Some(ActiveTool::VectorEdit),
        "vector_pressure" => Some(ActiveTool::VectorPressure),
        "gradient" => Some(ActiveTool::Gradient),
        "text" => Some(ActiveTool::Text),
        "eyedropper" => Some(ActiveTool::Eyedropper),
        "select_rect" => Some(ActiveTool::SelectRect),
        "select_ellipse" => Some(ActiveTool::SelectEllipse),
        "select_lasso" => Some(ActiveTool::SelectLasso),
        "magic_wand" => Some(ActiveTool::MagicWand),
        "selection_pen" => Some(ActiveTool::SelectionPen),
        "selection_eraser" => Some(ActiveTool::SelectionEraser),
        _ => None,
    }
}

#[must_use]
pub const fn blend_mode_to_str(mode: BlendMode) -> &'static str {
    match mode {
        BlendMode::Normal => "normal",
        BlendMode::Multiply => "multiply",
        BlendMode::Screen => "screen",
        BlendMode::Overlay => "overlay",
        BlendMode::AddGlow => "add_glow",
        BlendMode::Erase => "erase",
        BlendMode::Darken => "darken",
        BlendMode::Lighten => "lighten",
        BlendMode::ColorDodge => "color_dodge",
        BlendMode::ColorBurn => "color_burn",
        BlendMode::LinearBurn => "linear_burn",
        BlendMode::SoftLight => "soft_light",
        BlendMode::HardLight => "hard_light",
        BlendMode::ShadeShine => "shade_shine",
        BlendMode::Shade => "shade",
        BlendMode::Shine => "shine",
        BlendMode::BinaryColor => "binary_color",
        BlendMode::PassThrough => "pass_through",
        BlendMode::Hue => "hue",
        BlendMode::Saturation => "saturation",
        BlendMode::Color => "color",
        BlendMode::Luminosity => "luminosity",
    }
}

#[must_use]
pub const fn selection_op_to_str(op: SelectionOp) -> &'static str {
    match op {
        SelectionOp::Replace => "replace",
        SelectionOp::Add => "add",
        SelectionOp::Subtract => "subtract",
    }
}

#[must_use]
pub fn str_to_selection_op(name: &str) -> Option<SelectionOp> {
    match name {
        "replace" => Some(SelectionOp::Replace),
        "add" => Some(SelectionOp::Add),
        "subtract" => Some(SelectionOp::Subtract),
        _ => None,
    }
}

#[must_use]
pub fn str_to_blend_mode(name: &str) -> Option<BlendMode> {
    match name {
        "normal" => Some(BlendMode::Normal),
        "multiply" => Some(BlendMode::Multiply),
        "screen" => Some(BlendMode::Screen),
        "overlay" => Some(BlendMode::Overlay),
        "add_glow" => Some(BlendMode::AddGlow),
        "erase" => Some(BlendMode::Erase),
        "darken" => Some(BlendMode::Darken),
        "lighten" => Some(BlendMode::Lighten),
        "color_dodge" => Some(BlendMode::ColorDodge),
        "color_burn" => Some(BlendMode::ColorBurn),
        "linear_burn" => Some(BlendMode::LinearBurn),
        "soft_light" => Some(BlendMode::SoftLight),
        "hard_light" => Some(BlendMode::HardLight),
        "shade_shine" => Some(BlendMode::ShadeShine),
        "shade" => Some(BlendMode::Shade),
        "shine" => Some(BlendMode::Shine),
        "binary_color" => Some(BlendMode::BinaryColor),
        "pass_through" => Some(BlendMode::PassThrough),
        "hue" => Some(BlendMode::Hue),
        "saturation" => Some(BlendMode::Saturation),
        "color" => Some(BlendMode::Color),
        "luminosity" => Some(BlendMode::Luminosity),
        _ => None,
    }
}

#[must_use]
pub const fn symmetry_mode_to_str(mode: SymmetryMode) -> &'static str {
    match mode {
        SymmetryMode::None => "none",
        SymmetryMode::Vertical => "vertical",
        SymmetryMode::Horizontal => "horizontal",
        SymmetryMode::Quad => "quad",
        SymmetryMode::Radial => "radial",
    }
}

#[must_use]
pub fn str_to_symmetry_mode(name: &str) -> Option<SymmetryMode> {
    match name {
        "none" => Some(SymmetryMode::None),
        "vertical" => Some(SymmetryMode::Vertical),
        "horizontal" => Some(SymmetryMode::Horizontal),
        "quad" => Some(SymmetryMode::Quad),
        "radial" => Some(SymmetryMode::Radial),
        _ => None,
    }
}

#[must_use]
pub const fn ruler_mode_to_str(mode: RulerMode) -> &'static str {
    match mode {
        RulerMode::None => "none",
        RulerMode::Straight => "straight",
        RulerMode::Ellipse => "ellipse",
        RulerMode::PerspectiveSnap => "perspective",
    }
}

#[must_use]
pub fn str_to_ruler_mode(name: &str) -> Option<RulerMode> {
    match name {
        "none" => Some(RulerMode::None),
        "straight" => Some(RulerMode::Straight),
        "ellipse" => Some(RulerMode::Ellipse),
        "perspective" => Some(RulerMode::PerspectiveSnap),
        _ => None,
    }
}

#[must_use]
pub fn str_to_brush_texture(name: &str) -> Option<BrushTextureKind> {
    match name {
        "none" => Some(BrushTextureKind::None),
        "paper_grain" => Some(BrushTextureKind::PaperGrain),
        "watercolor_cold_press" => Some(BrushTextureKind::WatercolorColdPress),
        "canvas_weave" => Some(BrushTextureKind::CanvasWeave),
        "charcoal_grain" => Some(BrushTextureKind::CharcoalGrain),
        _ => None,
    }
}

#[must_use]
pub const fn transform_mode_to_str(mode: TransformMode) -> &'static str {
    match mode {
        TransformMode::ScaleRotate => "scale_rotate",
        TransformMode::PerspectiveDeform => "perspective",
        TransformMode::MeshWarp => "mesh_warp",
    }
}

#[must_use]
pub fn str_to_transform_mode(name: &str) -> Option<TransformMode> {
    match name {
        "scale_rotate" => Some(TransformMode::ScaleRotate),
        "perspective" => Some(TransformMode::PerspectiveDeform),
        "mesh_warp" => Some(TransformMode::MeshWarp),
        _ => None,
    }
}

#[must_use]
pub fn str_to_pressure_curve_preset(name: &str) -> Option<PressureCurvePreset> {
    match name {
        "linear" => Some(PressureCurvePreset::Linear),
        "soft" => Some(PressureCurvePreset::Soft),
        "firm" => Some(PressureCurvePreset::Firm),
        "fine_ink" => Some(PressureCurvePreset::FineInk),
        _ => None,
    }
}

#[must_use]
pub const fn dual_brush_blend_to_str(mode: DualBrushBlendMode) -> &'static str {
    match mode {
        DualBrushBlendMode::Multiply => "multiply",
        DualBrushBlendMode::Subtract => "subtract",
        DualBrushBlendMode::Min => "min",
        DualBrushBlendMode::Overlay => "overlay",
    }
}

pub fn parse_dual_brush_blend(raw: &str) -> Option<DualBrushBlendMode> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "multiply" => Some(DualBrushBlendMode::Multiply),
        "subtract" => Some(DualBrushBlendMode::Subtract),
        "min" => Some(DualBrushBlendMode::Min),
        "overlay" => Some(DualBrushBlendMode::Overlay),
        _ => None,
    }
}

pub const fn keymap_preset_to_str(preset: KeymapPreset) -> &'static str {
    match preset {
        KeymapPreset::SaierDefault => "saier",
        KeymapPreset::Sai2 => "sai2",
        KeymapPreset::Csp => "csp",
        KeymapPreset::Photoshop => "photoshop",
    }
}

#[must_use]
pub fn str_to_keymap_preset(name: &str) -> Option<KeymapPreset> {
    match name {
        "saier" => Some(KeymapPreset::SaierDefault),
        "sai2" => Some(KeymapPreset::Sai2),
        "csp" => Some(KeymapPreset::Csp),
        "photoshop" => Some(KeymapPreset::Photoshop),
        _ => None,
    }
}

#[must_use]
pub const fn split_view_mode_to_str(mode: SplitViewMode) -> &'static str {
    match mode {
        SplitViewMode::Off => "off",
        SplitViewMode::CanvasPreview => "canvas_preview",
        SplitViewMode::CanvasMirror => "canvas_mirror",
        SplitViewMode::ReferencePane => "reference_pane",
    }
}

#[must_use]
pub fn str_to_split_view_mode(name: &str) -> Option<SplitViewMode> {
    match name {
        "off" => Some(SplitViewMode::Off),
        "canvas_preview" => Some(SplitViewMode::CanvasPreview),
        "canvas_mirror" => Some(SplitViewMode::CanvasMirror),
        "reference_pane" => Some(SplitViewMode::ReferencePane),
        _ => None,
    }
}

#[must_use]
pub fn str_to_adjustment_spec(kind: &str) -> Option<AdjustmentSpec> {
    match kind {
        "hue_saturation" => Some(AdjustmentSpec::HueSaturation {
            hue: 0.0,
            saturation: 0.0,
            lightness: 0.0,
        }),
        "brightness_contrast" => Some(AdjustmentSpec::BrightnessContrast {
            brightness: 0.0,
            contrast: 0.0,
        }),
        "levels" => Some(AdjustmentSpec::Levels {
            black: 0.0,
            gamma: 1.0,
            white: 1.0,
        }),
        "curves" => Some(AdjustmentSpec::Curves {
            rgb: vec![[0.0, 0.0], [1.0, 1.0]],
            r: vec![[0.0, 0.0], [1.0, 1.0]],
            g: vec![[0.0, 0.0], [1.0, 1.0]],
            b: vec![[0.0, 0.0], [1.0, 1.0]],
        }),
        "color_balance" => Some(AdjustmentSpec::ColorBalance {
            shadows: [0.0, 0.0, 0.0],
            midtones: [0.0, 0.0, 0.0],
            highlights: [0.0, 0.0, 0.0],
        }),
        _ => poster_gradient_map_spec(kind),
    }
}

#[must_use]
pub fn str_to_key_code_name(code: &str) -> Option<KeyCodeName> {
    match code.to_ascii_lowercase().as_str() {
        "a" => Some(KeyCodeName::A),
        "b" => Some(KeyCodeName::B),
        "c" => Some(KeyCodeName::C),
        "d" => Some(KeyCodeName::D),
        "e" => Some(KeyCodeName::E),
        "f" => Some(KeyCodeName::F),
        "g" => Some(KeyCodeName::G),
        "h" => Some(KeyCodeName::H),
        "i" => Some(KeyCodeName::I),
        "j" => Some(KeyCodeName::J),
        "k" => Some(KeyCodeName::K),
        "l" => Some(KeyCodeName::L),
        "m" => Some(KeyCodeName::M),
        "n" => Some(KeyCodeName::N),
        "o" => Some(KeyCodeName::O),
        "p" => Some(KeyCodeName::P),
        "q" => Some(KeyCodeName::Q),
        "r" => Some(KeyCodeName::R),
        "s" => Some(KeyCodeName::S),
        "t" => Some(KeyCodeName::T),
        "u" => Some(KeyCodeName::U),
        "v" => Some(KeyCodeName::V),
        "w" => Some(KeyCodeName::W),
        "x" => Some(KeyCodeName::X),
        "y" => Some(KeyCodeName::Y),
        "z" => Some(KeyCodeName::Z),
        "0" => Some(KeyCodeName::Num0),
        "1" => Some(KeyCodeName::Num1),
        "2" => Some(KeyCodeName::Num2),
        "3" => Some(KeyCodeName::Num3),
        "4" => Some(KeyCodeName::Num4),
        "5" => Some(KeyCodeName::Num5),
        "6" => Some(KeyCodeName::Num6),
        "7" => Some(KeyCodeName::Num7),
        "8" => Some(KeyCodeName::Num8),
        "9" => Some(KeyCodeName::Num9),
        "f1" => Some(KeyCodeName::F1),
        "f2" => Some(KeyCodeName::F2),
        "f3" => Some(KeyCodeName::F3),
        "f4" => Some(KeyCodeName::F4),
        "f5" => Some(KeyCodeName::F5),
        "f6" => Some(KeyCodeName::F6),
        "f7" => Some(KeyCodeName::F7),
        "f8" => Some(KeyCodeName::F8),
        "f9" => Some(KeyCodeName::F9),
        "f10" => Some(KeyCodeName::F10),
        "f11" => Some(KeyCodeName::F11),
        "f12" => Some(KeyCodeName::F12),
        "left_bracket" | "[" => Some(KeyCodeName::LeftBracket),
        "right_bracket" | "]" => Some(KeyCodeName::RightBracket),
        "comma" | "," => Some(KeyCodeName::Comma),
        "equals" | "=" | "+" => Some(KeyCodeName::Equals),
        "minus" | "-" => Some(KeyCodeName::Minus),
        "tab" => Some(KeyCodeName::Tab),
        "enter" => Some(KeyCodeName::Enter),
        "escape" => Some(KeyCodeName::Escape),
        "backspace" => Some(KeyCodeName::Backspace),
        "delete" => Some(KeyCodeName::Delete),
        "space" => Some(KeyCodeName::Space),
        _ => None,
    }
}

#[must_use]
pub const fn key_code_name_to_str(code: KeyCodeName) -> &'static str {
    match code {
        KeyCodeName::A => "a",
        KeyCodeName::B => "b",
        KeyCodeName::C => "c",
        KeyCodeName::D => "d",
        KeyCodeName::E => "e",
        KeyCodeName::F => "f",
        KeyCodeName::G => "g",
        KeyCodeName::H => "h",
        KeyCodeName::I => "i",
        KeyCodeName::J => "j",
        KeyCodeName::K => "k",
        KeyCodeName::L => "l",
        KeyCodeName::M => "m",
        KeyCodeName::N => "n",
        KeyCodeName::O => "o",
        KeyCodeName::P => "p",
        KeyCodeName::Q => "q",
        KeyCodeName::R => "r",
        KeyCodeName::S => "s",
        KeyCodeName::T => "t",
        KeyCodeName::U => "u",
        KeyCodeName::V => "v",
        KeyCodeName::W => "w",
        KeyCodeName::X => "x",
        KeyCodeName::Y => "y",
        KeyCodeName::Z => "z",
        KeyCodeName::Num0 => "0",
        KeyCodeName::Num1 => "1",
        KeyCodeName::Num2 => "2",
        KeyCodeName::Num3 => "3",
        KeyCodeName::Num4 => "4",
        KeyCodeName::Num5 => "5",
        KeyCodeName::Num6 => "6",
        KeyCodeName::Num7 => "7",
        KeyCodeName::Num8 => "8",
        KeyCodeName::Num9 => "9",
        KeyCodeName::F1 => "f1",
        KeyCodeName::F2 => "f2",
        KeyCodeName::F3 => "f3",
        KeyCodeName::F4 => "f4",
        KeyCodeName::F5 => "f5",
        KeyCodeName::F6 => "f6",
        KeyCodeName::F7 => "f7",
        KeyCodeName::F8 => "f8",
        KeyCodeName::F9 => "f9",
        KeyCodeName::F10 => "f10",
        KeyCodeName::F11 => "f11",
        KeyCodeName::F12 => "f12",
        KeyCodeName::LeftBracket => "left_bracket",
        KeyCodeName::RightBracket => "right_bracket",
        KeyCodeName::Comma => "comma",
        KeyCodeName::Equals => "equals",
        KeyCodeName::Minus => "minus",
        KeyCodeName::Tab => "tab",
        KeyCodeName::Enter => "enter",
        KeyCodeName::Escape => "escape",
        KeyCodeName::Backspace => "backspace",
        KeyCodeName::Delete => "delete",
        KeyCodeName::Space => "space",
    }
}

#[must_use]
pub const fn ruler_layer_kind_to_str(kind: RulerLayerKind) -> &'static str {
    match kind {
        RulerLayerKind::Parallel => "parallel",
        RulerLayerKind::Ellipse => "ellipse",
        RulerLayerKind::Concentric => "concentric",
        RulerLayerKind::Radial => "radial",
        RulerLayerKind::Perspective1P => "perspective_1p",
        RulerLayerKind::Perspective2P => "perspective_2p",
        RulerLayerKind::Perspective3P => "perspective_3p",
    }
}

#[must_use]
pub fn str_to_ruler_layer_kind(name: &str) -> RulerLayerKind {
    match name {
        "parallel" => RulerLayerKind::Parallel,
        "ellipse" => RulerLayerKind::Ellipse,
        "concentric" => RulerLayerKind::Concentric,
        "radial" => RulerLayerKind::Radial,
        "perspective_1p" => RulerLayerKind::Perspective1P,
        "perspective_3p" => RulerLayerKind::Perspective3P,
        _ => RulerLayerKind::Perspective2P,
    }
}

#[must_use]
pub const fn stylus_backend_to_str(pref: StylusBackendPref) -> &'static str {
    match pref {
        StylusBackendPref::Auto => "auto",
        StylusBackendPref::WindowsInk => "windows_ink",
        StylusBackendPref::Wintab => "wintab",
    }
}

#[must_use]
pub fn str_to_stylus_backend(name: &str) -> StylusBackendPref {
    match name {
        "windows_ink" => StylusBackendPref::WindowsInk,
        "wintab" => StylusBackendPref::Wintab,
        _ => StylusBackendPref::Auto,
    }
}

#[must_use]
pub const fn color_gamut_to_str(gamut: ColorGamut) -> &'static str {
    match gamut {
        ColorGamut::Srgb => "srgb",
        ColorGamut::DisplayP3 => "display_p3",
        ColorGamut::AdobeRgb => "adobe_rgb",
        ColorGamut::Rec2020 => "rec2020",
    }
}

#[must_use]
pub fn str_to_color_gamut(name: &str) -> Option<ColorGamut> {
    match name {
        "srgb" => Some(ColorGamut::Srgb),
        "display_p3" => Some(ColorGamut::DisplayP3),
        "adobe_rgb" => Some(ColorGamut::AdobeRgb),
        "rec2020" => Some(ColorGamut::Rec2020),
        _ => None,
    }
}

#[must_use]
pub const fn soft_proof_profile_to_str(profile: SoftProofProfile) -> &'static str {
    match profile {
        SoftProofProfile::Off => "off",
        SoftProofProfile::JapanColor2001Coated => "japan_color_2001",
        SoftProofProfile::Fogra39Coated => "fogra39",
        SoftProofProfile::SwopV2Coated => "swop_v2",
        SoftProofProfile::UncoatedNewsprint => "uncoated_newsprint",
    }
}

#[must_use]
pub fn str_to_soft_proof_profile(name: &str) -> Option<SoftProofProfile> {
    match name {
        "off" => Some(SoftProofProfile::Off),
        "japan_color_2001" => Some(SoftProofProfile::JapanColor2001Coated),
        "fogra39" => Some(SoftProofProfile::Fogra39Coated),
        "swop_v2" => Some(SoftProofProfile::SwopV2Coated),
        "uncoated_newsprint" => Some(SoftProofProfile::UncoatedNewsprint),
        _ => None,
    }
}

#[must_use]
pub const fn rendering_intent_to_str(intent: RenderingIntent) -> &'static str {
    match intent {
        RenderingIntent::RelativeColorimetric => "relative_colorimetric",
        RenderingIntent::Perceptual => "perceptual",
    }
}

#[must_use]
pub fn str_to_rendering_intent(name: &str) -> Option<RenderingIntent> {
    match name {
        "relative_colorimetric" => Some(RenderingIntent::RelativeColorimetric),
        "perceptual" => Some(RenderingIntent::Perceptual),
        _ => None,
    }
}

#[must_use]
pub const fn ai_provider_to_str(provider: AiCleanupProviderKind) -> &'static str {
    match provider {
        AiCleanupProviderKind::Gemini => "gemini",
        AiCleanupProviderKind::Codex => "codex",
    }
}

#[must_use]
pub fn str_to_ai_provider(name: &str) -> Option<AiCleanupProviderKind> {
    match name.trim().to_ascii_lowercase().as_str() {
        "gemini" => Some(AiCleanupProviderKind::Gemini),
        "codex" => Some(AiCleanupProviderKind::Codex),
        _ => None,
    }
}

#[must_use]
pub fn str_to_gemini_image_size(name: &str) -> Option<GeminiImageSize> {
    match name.trim().to_ascii_lowercase().as_str() {
        "1k" | "size1k" | "size_1k" => Some(GeminiImageSize::Size1K),
        "2k" | "size2k" | "size_2k" => Some(GeminiImageSize::Size2K),
        "4k" | "size4k" | "size_4k" => Some(GeminiImageSize::Size4K),
        _ => None,
    }
}

#[must_use]
pub const fn cleanup_line_style_to_str(style: CleanupLineStyle) -> &'static str {
    match style {
        CleanupLineStyle::CelClosed => "cel_closed",
        CleanupLineStyle::MangaDynamic => "manga_dynamic",
        CleanupLineStyle::SketchPencil => "sketch_pencil",
        CleanupLineStyle::KeepHandDrawn => "keep_hand_drawn",
    }
}

#[must_use]
pub fn str_to_cleanup_line_style(name: &str) -> Option<CleanupLineStyle> {
    match name.trim().to_ascii_lowercase().as_str() {
        "cel_closed" => Some(CleanupLineStyle::CelClosed),
        "manga_dynamic" => Some(CleanupLineStyle::MangaDynamic),
        "sketch_pencil" => Some(CleanupLineStyle::SketchPencil),
        "keep_hand_drawn" => Some(CleanupLineStyle::KeepHandDrawn),
        _ => None,
    }
}

#[must_use]
pub const fn proposal_compare_mode_to_str(mode: ProposalCompareMode) -> &'static str {
    match mode {
        ProposalCompareMode::Overlay => "overlay",
        ProposalCompareMode::Split => "split",
        ProposalCompareMode::RedBlue => "red_blue",
    }
}

#[must_use]
pub fn str_to_proposal_compare_mode(name: &str) -> Option<ProposalCompareMode> {
    match name.trim().to_ascii_lowercase().as_str() {
        "overlay" => Some(ProposalCompareMode::Overlay),
        "split" => Some(ProposalCompareMode::Split),
        "red_blue" => Some(ProposalCompareMode::RedBlue),
        _ => None,
    }
}

#[must_use]
pub const fn cleanup_stage_to_str(stage: CleanupStage) -> &'static str {
    match stage {
        CleanupStage::PreparingRoi => "preparing_roi",
        CleanupStage::CallingProvider => "calling_provider",
        CleanupStage::AligningAndExtracting => "aligning_and_extracting",
        CleanupStage::Vectorizing => "vectorizing",
        CleanupStage::Done => "done",
    }
}

#[must_use]
pub const fn credential_source_to_str(source: CredentialSource) -> &'static str {
    match source {
        CredentialSource::Keychain => "keychain",
        CredentialSource::Environment => "environment",
        CredentialSource::None => "none",
    }
}

#[must_use]
pub const fn sample_source_mode_to_str(mode: SampleSourceMode) -> &'static str {
    match mode {
        SampleSourceMode::LineArt => "line_art",
        SampleSourceMode::AllVisible => "all_visible",
        SampleSourceMode::ActiveLayer => "active_layer",
    }
}

#[must_use]
pub fn str_to_sample_source_mode(name: &str) -> Option<SampleSourceMode> {
    match name {
        "line_art" => Some(SampleSourceMode::LineArt),
        "all_visible" => Some(SampleSourceMode::AllVisible),
        "active_layer" => Some(SampleSourceMode::ActiveLayer),
        _ => None,
    }
}

#[must_use]
pub const fn liquify_mode_to_str(mode: LiquifyMode) -> &'static str {
    match mode {
        LiquifyMode::Push => "push",
        LiquifyMode::Bloat => "bloat",
        LiquifyMode::Pinch => "pinch",
        LiquifyMode::TwirlCw => "twirl_cw",
        LiquifyMode::TwirlCcw => "twirl_ccw",
    }
}

#[must_use]
pub fn str_to_liquify_mode(name: &str) -> Option<LiquifyMode> {
    match name {
        "push" => Some(LiquifyMode::Push),
        "bloat" => Some(LiquifyMode::Bloat),
        "pinch" => Some(LiquifyMode::Pinch),
        "twirl_cw" => Some(LiquifyMode::TwirlCw),
        "twirl_ccw" => Some(LiquifyMode::TwirlCcw),
        _ => None,
    }
}

#[must_use]
pub const fn vector_erase_mode_to_str(mode: VectorEraseMode) -> &'static str {
    match mode {
        VectorEraseMode::UpToIntersection => "up_to_intersection",
        VectorEraseMode::Segment => "segment",
        VectorEraseMode::WholeStroke => "whole_stroke",
    }
}

#[must_use]
pub fn str_to_vector_erase_mode(name: &str) -> Option<VectorEraseMode> {
    match name {
        "up_to_intersection" | "intersection" => Some(VectorEraseMode::UpToIntersection),
        "segment" => Some(VectorEraseMode::Segment),
        "whole_stroke" | "whole" => Some(VectorEraseMode::WholeStroke),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct LockedTestController {
        // Declared before `_env_lock` so `StudioController::drop` runs while holding the lock.
        ctrl: StudioController,
        _env_lock: std::sync::MutexGuard<'static, ()>,
    }

    impl std::ops::Deref for LockedTestController {
        type Target = StudioController;

        fn deref(&self) -> &Self::Target {
            &self.ctrl
        }
    }

    impl std::ops::DerefMut for LockedTestController {
        fn deref_mut(&mut self) -> &mut Self::Target {
            &mut self.ctrl
        }
    }

    fn test_controller() -> LockedTestController {
        let env_lock = crate::tests::FFI_ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        LockedTestController {
            ctrl: StudioController::new_with_locale(Locale::En),
            _env_lock: env_lock,
        }
    }

    #[test]
    fn rebound_export_psd_shortcut_triggers_pending_panel_flag_without_writing_file() {
        let mut ctrl = test_controller();
        ctrl.apply_action(
            StudioAction::RebindKeyCommand {
                command: KeyCommand::ExportPsd,
                chord: KeyChord::shift(KeyCodeName::P),
            },
            800.0,
            600.0,
        );
        let psd_path = std::path::Path::new("saier-studio-export.psd");
        let existed_before = psd_path.exists();

        let cmd = serde_json::from_value::<MacStudioCommand>(serde_json::json!({
            "type": "trigger_key_chord",
            "code": "p",
            "shift": true,
            "timestamp_ms": 100
        }))
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, cmd, 800.0, 600.0));
        let snap = build_snapshot(&ctrl, 1);
        assert!(snap.pending_export_psd_panel);
        assert_eq!(psd_path.exists(), existed_before);

        assert!(apply_mac_command(
            &mut ctrl,
            MacStudioCommand::ClearPendingExportPsdPanel,
            800.0,
            600.0
        ));
        assert!(!build_snapshot(&ctrl, 2).pending_export_psd_panel);
    }

    #[test]
    fn native_lasso_spring_and_gradient_map_json_contract() {
        let mut ctrl = test_controller();
        let send = |ctrl: &mut StudioController, data| {
            let cmd = serde_json::from_value::<MacStudioCommand>(data).unwrap();
            apply_mac_command(ctrl, cmd, 800.0, 600.0)
        };
        use serde_json::json;
        assert!(send(
            &mut ctrl,
            json!({"type":"trigger_key_chord","code":"g","shift":true,"timestamp_ms":100})
        ));
        assert_eq!(build_snapshot(&ctrl, 1).tool, "lasso_fill");
        assert!(send(
            &mut ctrl,
            json!({"type":"set_lasso_fill_feather","px":90})
        ));
        assert_eq!(build_snapshot(&ctrl, 2).lasso_fill_feather_px, 32.0);
        assert!(send(
            &mut ctrl,
            json!({"type":"key_up_code","code":"g","timestamp_ms":400})
        ));
        assert_eq!(build_snapshot(&ctrl, 3).tool, "pen");

        let stops = json!([
            {"position":0.0,"color":[0.0,0.0,0.0,1.0]},
            {"position":1.0,"color":[1.0,0.5,0.0,1.0]},
        ]);
        assert!(send(
            &mut ctrl,
            json!({"type":"add_gradient_map_layer","stops":stops})
        ));
        let snap = build_snapshot(&ctrl, 4);
        assert_eq!(snap.gradient_map_presets.len(), 10);
        let layer = snap.layers.iter().find(|layer| layer.is_active).unwrap();
        let actual = serde_json::to_value(&layer.gradient_map_stops).unwrap();
        assert_eq!(actual, stops);
        let edits = json!([
            {"position":0.0,"color":[0.0,0.0,1.0,1.0]},
            {"position":1.0,"color":[1.0,1.0,0.0,1.0]},
        ]);
        assert!(send(
            &mut ctrl,
            json!({"type":"update_gradient_map_layer","id":layer.id,"stops":edits})
        ));
        let snap = build_snapshot(&ctrl, 5);
        let updated = snap.layers.iter().find(|item| item.id == layer.id).unwrap();
        assert_eq!(
            serde_json::to_value(&updated.gradient_map_stops).unwrap(),
            edits
        );
    }

    #[test]
    fn snapshot_projects_pigment_mix_and_color_management_defaults() {
        let ctrl = test_controller();
        let snap = build_snapshot(&ctrl, 1);
        assert_eq!(snap.brush_pigment_mix, 0.0);
        assert_eq!(snap.brush_color_mix_space, "linear");
        assert!(
            (snap.brush_pigment_luminance_preserve
                - saier_brush::DEFAULT_PIGMENT_LUMINANCE_PRESERVE)
                .abs()
                < 1e-4
        );
        assert_eq!(snap.document_gamut, "srgb");
        assert_eq!(snap.soft_proof_profile, "off");
        assert!(!snap.soft_proof_gamut_warning);
        assert!(!snap.soft_proof_simulate_paper_white);
        assert_eq!(snap.soft_proof_rendering_intent, "relative_colorimetric");

        let json = serde_json::to_value(&snap).unwrap();
        assert_eq!(json["brush_pigment_mix"], 0.0);
        assert_eq!(json["brush_color_mix_space"], "linear");
        assert_eq!(json["document_gamut"], "srgb");
        assert_eq!(json["soft_proof_profile"], "off");
        assert_eq!(json["soft_proof_gamut_warning"], false);
        assert_eq!(json["soft_proof_simulate_paper_white"], false);
        assert_eq!(json["soft_proof_rendering_intent"], "relative_colorimetric");
    }

    #[test]
    fn pressure_mix_commands_preserve_custom_weights_in_snapshot() {
        let mut ctrl = test_controller();
        let apply = |ctrl: &mut StudioController, json| {
            let cmd = serde_json::from_str(json).unwrap();
            assert!(apply_mac_command(ctrl, cmd, 800.0, 600.0));
            serde_json::to_value(build_snapshot(ctrl, 1)).unwrap()["brush_pressure_mix"].clone()
        };
        let preset = apply(
            &mut ctrl,
            r#"{"type":"select_builtin_brush_preset","id":"sai_watercolor_blend"}"#,
        );
        assert_eq!(preset["custom"], false);
        let pro = apply(
            &mut ctrl,
            r#"{"type":"set_brush_pressure_mix","color_load":0.5,"blending":2.0,"dilution":-0.5}"#,
        );
        assert_eq!(pro["colorLoad"], 0.5);
        assert_eq!(pro["blending"], 1.0);
        assert_eq!(pro["dilution"], 0.0);
        assert_eq!(pro["custom"], true);
        let simple = apply(
            &mut ctrl,
            r#"{"type":"set_brush_pressure_mix_simple","value":0.5}"#,
        );
        assert_eq!(simple["strength"], 0.5);
        assert_eq!(simple["blending"], 0.375);
        assert_eq!(simple["custom"], false);
        assert!(apply(&mut ctrl, r#"{"type":"select_tool","tool":"smudge"}"#).is_null());
    }

    #[test]
    fn command_dispatch_updates_pigment_mix_and_clamps() {
        let mut ctrl = test_controller();

        let cmd1: MacStudioCommand =
            serde_json::from_str(r#"{"type":"set_brush_pigment_mix","value":0.62}"#).unwrap();
        assert!(apply_mac_command(&mut ctrl, cmd1, 800.0, 600.0));

        let cmd2: MacStudioCommand =
            serde_json::from_str(r#"{"type":"set_brush_pigment_luminance_preserve","value":0.4}"#)
                .unwrap();
        assert!(apply_mac_command(&mut ctrl, cmd2, 800.0, 600.0));

        let snap = build_snapshot(&ctrl, 2);
        assert!((snap.brush_pigment_mix - 0.62).abs() < 1e-5);
        assert!((snap.brush_pigment_luminance_preserve - 0.4).abs() < 1e-5);

        let clamp_cmd: MacStudioCommand =
            serde_json::from_str(r#"{"type":"set_brush_pigment_mix","value":2.5}"#).unwrap();
        assert!(apply_mac_command(&mut ctrl, clamp_cmd, 800.0, 600.0));
        assert!((build_snapshot(&ctrl, 3).brush_pigment_mix - 1.0).abs() < 1e-5);

        let space_cmd: MacStudioCommand =
            serde_json::from_str(r#"{"type":"set_brush_color_mix_space","value":"srgb"}"#).unwrap();
        assert!(apply_mac_command(&mut ctrl, space_cmd, 800.0, 600.0));
        assert_eq!(build_snapshot(&ctrl, 4).brush_color_mix_space, "srgb");

        let lin_cmd: MacStudioCommand =
            serde_json::from_str(r#"{"type":"set_brush_color_mix_space","value":"linear"}"#)
                .unwrap();
        assert!(apply_mac_command(&mut ctrl, lin_cmd, 800.0, 600.0));
        assert_eq!(build_snapshot(&ctrl, 5).brush_color_mix_space, "linear");
    }

    #[test]
    fn command_dispatch_updates_color_management_and_soft_proofing() {
        let mut ctrl = test_controller();

        let gamut_cmd: MacStudioCommand = serde_json::from_str(
            r#"{"type":"set_document_color_gamut","gamut":"adobe_rgb","convert_pixels":true}"#,
        )
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, gamut_cmd, 800.0, 600.0));
        assert_eq!(build_snapshot(&ctrl, 2).document_gamut, "adobe_rgb");

        let assign_cmd: MacStudioCommand = serde_json::from_str(
            r#"{"type":"set_document_color_gamut","gamut":"rec2020","convert_pixels":false}"#,
        )
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, assign_cmd, 800.0, 600.0));
        assert_eq!(build_snapshot(&ctrl, 3).document_gamut, "rec2020");

        let proof_cmd: MacStudioCommand =
            serde_json::from_str(r#"{"type":"set_soft_proof_profile","profile":"fogra39"}"#)
                .unwrap();
        assert!(apply_mac_command(&mut ctrl, proof_cmd, 800.0, 600.0));
        assert_eq!(build_snapshot(&ctrl, 4).soft_proof_profile, "fogra39");

        // Toggle off, then back on remembers last active profile.
        let toggle_cmd: MacStudioCommand =
            serde_json::from_str(r#"{"type":"toggle_soft_proof"}"#).unwrap();
        assert!(apply_mac_command(
            &mut ctrl,
            toggle_cmd.clone(),
            800.0,
            600.0
        ));
        assert_eq!(build_snapshot(&ctrl, 5).soft_proof_profile, "off");
        assert!(apply_mac_command(&mut ctrl, toggle_cmd, 800.0, 600.0));
        assert_eq!(build_snapshot(&ctrl, 6).soft_proof_profile, "fogra39");

        let warn_cmd: MacStudioCommand =
            serde_json::from_str(r#"{"type":"toggle_gamut_warning"}"#).unwrap();
        assert!(apply_mac_command(&mut ctrl, warn_cmd, 800.0, 600.0));
        assert!(build_snapshot(&ctrl, 7).soft_proof_gamut_warning);

        let paper_cmd: MacStudioCommand =
            serde_json::from_str(r#"{"type":"toggle_simulate_paper_white"}"#).unwrap();
        assert!(apply_mac_command(&mut ctrl, paper_cmd, 800.0, 600.0));
        assert!(build_snapshot(&ctrl, 8).soft_proof_simulate_paper_white);

        let intent_cmd: MacStudioCommand =
            serde_json::from_str(r#"{"type":"set_proof_rendering_intent","intent":"perceptual"}"#)
                .unwrap();
        assert!(apply_mac_command(&mut ctrl, intent_cmd, 800.0, 600.0));
        assert_eq!(
            build_snapshot(&ctrl, 9).soft_proof_rendering_intent,
            "perceptual"
        );

        // Invalid enum strings return false cleanly.
        let bad_gamut: MacStudioCommand = serde_json::from_str(
            r#"{"type":"set_document_color_gamut","gamut":"unknown","convert_pixels":false}"#,
        )
        .unwrap();
        assert!(!apply_mac_command(&mut ctrl, bad_gamut, 800.0, 600.0));

        let bad_profile: MacStudioCommand =
            serde_json::from_str(r#"{"type":"set_soft_proof_profile","profile":"unknown"}"#)
                .unwrap();
        assert!(!apply_mac_command(&mut ctrl, bad_profile, 800.0, 600.0));

        let bad_intent: MacStudioCommand =
            serde_json::from_str(r#"{"type":"set_proof_rendering_intent","intent":"unknown"}"#)
                .unwrap();
        assert!(!apply_mac_command(&mut ctrl, bad_intent, 800.0, 600.0));
    }

    #[test]
    fn snapshot_and_commands_support_m9_02_media_physics_and_lighting() {
        let mut ctrl = test_controller();
        let snap0 = build_snapshot(&ctrl, 1);
        assert_eq!(snap0.brush_water_amount, 0.0);
        assert_eq!(snap0.brush_water_diffusion, 0.0);
        assert_eq!(snap0.brush_granulation, 0.0);
        assert_eq!(snap0.brush_backrun_strength, 0.0);
        assert_eq!(snap0.brush_impasto_depth, 0.0);
        assert_eq!(snap0.brush_impasto_gloss, 0.0);
        assert!(snap0.impasto_lighting_enabled);
        assert!((snap0.impasto_lighting_azimuth_deg - 315.0).abs() < 1e-4);
        assert!((snap0.impasto_lighting_elevation_deg - 42.0).abs() < 1e-4);
        assert!((snap0.impasto_lighting_strength - 1.0).abs() < 1e-4);
        assert!((snap0.impasto_lighting_specular - 0.65).abs() < 1e-4);
        assert!(snap0
            .layers
            .iter()
            .all(|l| !l.has_wet_media && !l.has_impasto_media));

        for (json_cmd, check_fn) in [
            (
                r#"{"type":"set_brush_water_amount","value":0.75}"#,
                Box::new(|s: &MacStudioSnapshot| (s.brush_water_amount - 0.75).abs() < 1e-5)
                    as Box<dyn Fn(&MacStudioSnapshot) -> bool>,
            ),
            (
                r#"{"type":"set_brush_water_diffusion","value":1.8}"#,
                Box::new(|s: &MacStudioSnapshot| (s.brush_water_diffusion - 1.0).abs() < 1e-5),
            ),
            (
                r#"{"type":"set_brush_granulation","value":0.42}"#,
                Box::new(|s: &MacStudioSnapshot| (s.brush_granulation - 0.42).abs() < 1e-5),
            ),
            (
                r#"{"type":"set_brush_backrun_strength","value":-0.3}"#,
                Box::new(|s: &MacStudioSnapshot| s.brush_backrun_strength.abs() < 1e-5),
            ),
            (
                r#"{"type":"set_brush_impasto_depth","value":0.88}"#,
                Box::new(|s: &MacStudioSnapshot| (s.brush_impasto_depth - 0.88).abs() < 1e-5),
            ),
            (
                r#"{"type":"set_brush_impasto_gloss","value":0.51}"#,
                Box::new(|s: &MacStudioSnapshot| (s.brush_impasto_gloss - 0.51).abs() < 1e-5),
            ),
        ] {
            let cmd: MacStudioCommand = serde_json::from_str(json_cmd).unwrap();
            assert!(apply_mac_command(&mut ctrl, cmd, 800.0, 600.0));
            let snap = build_snapshot(&ctrl, 2);
            assert!(check_fn(&snap), "failed check for {json_cmd}");
        }

        let preset_cmd: MacStudioCommand =
            serde_json::from_str(r#"{"type":"select_builtin_brush_preset","id":"impasto_oil"}"#)
                .unwrap();
        assert!(apply_mac_command(&mut ctrl, preset_cmd, 800.0, 600.0));
        let snap_oil = build_snapshot(&ctrl, 3);
        assert!(snap_oil.brush_impasto_depth > 0.7);
        assert!(snap_oil.brush_impasto_gloss > 0.4);

        let light_cmd: MacStudioCommand = serde_json::from_str(
            r#"{"type":"set_impasto_lighting","enabled":false,"azimuth_deg":135.0,"elevation_deg":60.0,"strength":2.2,"specular":1.5}"#,
        )
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, light_cmd, 800.0, 600.0));
        let snap_light = build_snapshot(&ctrl, 4);
        assert!(!snap_light.impasto_lighting_enabled);
        assert!((snap_light.impasto_lighting_azimuth_deg - 135.0).abs() < 1e-4);
        assert!((snap_light.impasto_lighting_elevation_deg - 60.0).abs() < 1e-4);
        assert!((snap_light.impasto_lighting_strength - 2.2).abs() < 1e-4);
        assert!((snap_light.impasto_lighting_specular - 1.5).abs() < 1e-4);

        assert!(!snap_light.has_dryable_wet_media);

        let preview_cmd: MacStudioCommand = serde_json::from_str(
            r#"{"type":"preview_impasto_lighting","enabled":true,"azimuth_deg":45.0,"elevation_deg":50.0,"strength":1.8,"specular":0.9}"#,
        )
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, preview_cmd, 800.0, 600.0));
        let snap_preview = build_snapshot(&ctrl, 5);
        assert!(snap_preview.impasto_lighting_enabled);
        assert!((snap_preview.impasto_lighting_azimuth_deg - 45.0).abs() < 1e-4);
        assert!((snap_preview.impasto_lighting_elevation_deg - 50.0).abs() < 1e-4);
        assert!((snap_preview.impasto_lighting_strength - 1.8).abs() < 1e-4);
        assert!((snap_preview.impasto_lighting_specular - 0.9).abs() < 1e-4);

        let undo_cmd: MacStudioCommand = serde_json::from_str(r#"{"type":"undo"}"#).unwrap();
        assert!(apply_mac_command(&mut ctrl, undo_cmd, 800.0, 600.0));
        let snap_undone = build_snapshot(&ctrl, 6);
        assert!(snap_undone.impasto_lighting_enabled);
        assert!((snap_undone.impasto_lighting_azimuth_deg - 315.0).abs() < 1e-4);

        let dry_cmd: MacStudioCommand =
            serde_json::from_str(r#"{"type":"dry_active_layer"}"#).unwrap();
        assert!(apply_mac_command(&mut ctrl, dry_cmd, 800.0, 600.0));
        let dry_all_cmd: MacStudioCommand =
            serde_json::from_str(r#"{"type":"dry_all_layers"}"#).unwrap();
        assert!(apply_mac_command(&mut ctrl, dry_all_cmd, 800.0, 600.0));
    }

    #[test]
    fn snapshot_and_commands_support_m9_03_color_dynamics_and_dual_brush() {
        let mut ctrl = test_controller();
        let snap0 = build_snapshot(&ctrl, 1);
        assert_eq!(snap0.brush_hue_jitter, 0.0);
        assert_eq!(snap0.brush_saturation_jitter, 0.0);
        assert_eq!(snap0.brush_lightness_jitter, 0.0);
        assert_eq!(snap0.brush_fg_bg_jitter, 0.0);
        assert_eq!(snap0.brush_color_pressure_shift, 0.0);
        assert_eq!(snap0.brush_color_velocity_shift, 0.0);
        assert!(snap0.brush_dual_tip_id.is_none());
        assert!((snap0.brush_dual_tip_scale - 1.0).abs() < 1e-5);
        assert_eq!(snap0.brush_dual_tip_scatter, 0.0);
        assert_eq!(snap0.brush_dual_tip_rotation, 0.0);
        assert_eq!(snap0.brush_dual_tip_strength, 0.0);
        assert_eq!(snap0.brush_dual_tip_blend, "multiply");

        for (json_cmd, check_fn) in [
            (
                r#"{"type":"set_brush_hue_jitter","value":0.35}"#,
                Box::new(|s: &MacStudioSnapshot| (s.brush_hue_jitter - 0.35).abs() < 1e-5)
                    as Box<dyn Fn(&MacStudioSnapshot) -> bool>,
            ),
            (
                r#"{"type":"set_brush_saturation_jitter","value":0.42}"#,
                Box::new(|s: &MacStudioSnapshot| (s.brush_saturation_jitter - 0.42).abs() < 1e-5),
            ),
            (
                r#"{"type":"set_brush_lightness_jitter","value":0.28}"#,
                Box::new(|s: &MacStudioSnapshot| (s.brush_lightness_jitter - 0.28).abs() < 1e-5),
            ),
            (
                r#"{"type":"set_brush_fg_bg_jitter","value":0.64}"#,
                Box::new(|s: &MacStudioSnapshot| (s.brush_fg_bg_jitter - 0.64).abs() < 1e-5),
            ),
            (
                r#"{"type":"set_brush_color_pressure_shift","value":-0.55}"#,
                Box::new(|s: &MacStudioSnapshot| {
                    (s.brush_color_pressure_shift - (-0.55)).abs() < 1e-5
                }),
            ),
            (
                r#"{"type":"set_brush_color_velocity_shift","value":0.75}"#,
                Box::new(|s: &MacStudioSnapshot| {
                    (s.brush_color_velocity_shift - 0.75).abs() < 1e-5
                }),
            ),
            (
                r#"{"type":"set_brush_dual_tip_id","id":"charcoal_rough"}"#,
                Box::new(|s: &MacStudioSnapshot| {
                    s.brush_dual_tip_id.as_deref() == Some("charcoal_rough")
                }),
            ),
            (
                r#"{"type":"set_brush_dual_tip_scale","value":1.85}"#,
                Box::new(|s: &MacStudioSnapshot| (s.brush_dual_tip_scale - 1.85).abs() < 1e-5),
            ),
            (
                r#"{"type":"set_brush_dual_tip_scatter","value":0.95}"#,
                Box::new(|s: &MacStudioSnapshot| (s.brush_dual_tip_scatter - 0.95).abs() < 1e-5),
            ),
            (
                r#"{"type":"set_brush_dual_tip_rotation","value":0.785398}"#,
                Box::new(|s: &MacStudioSnapshot| {
                    (s.brush_dual_tip_rotation - std::f32::consts::FRAC_PI_4).abs() < 1e-4
                }),
            ),
            (
                r#"{"type":"set_brush_dual_tip_strength","value":0.82}"#,
                Box::new(|s: &MacStudioSnapshot| (s.brush_dual_tip_strength - 0.82).abs() < 1e-5),
            ),
            (
                r#"{"type":"set_brush_dual_tip_blend","blend":"overlay"}"#,
                Box::new(|s: &MacStudioSnapshot| s.brush_dual_tip_blend == "overlay"),
            ),
        ] {
            let cmd: MacStudioCommand = serde_json::from_str(json_cmd).unwrap();
            assert!(apply_mac_command(&mut ctrl, cmd, 800.0, 600.0));
            let snap = build_snapshot(&ctrl, 2);
            assert!(check_fn(&snap), "failed check for {json_cmd}");
        }

        let foliage_cmd: MacStudioCommand = serde_json::from_str(
            r#"{"type":"select_builtin_brush_preset","id":"foliage_dynamics"}"#,
        )
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, foliage_cmd, 800.0, 600.0));
        let snap_foliage = build_snapshot(&ctrl, 3);
        assert!(snap_foliage.brush_hue_jitter > 0.05);
        assert!(snap_foliage.brush_fg_bg_jitter > 0.1);
        assert_eq!(snap_foliage.active_tip_id, "speckle");

        let chalk_cmd: MacStudioCommand =
            serde_json::from_str(r#"{"type":"select_builtin_brush_preset","id":"dual_chalk"}"#)
                .unwrap();
        assert!(apply_mac_command(&mut ctrl, chalk_cmd, 800.0, 600.0));
        let snap_chalk = build_snapshot(&ctrl, 4);
        assert_eq!(
            snap_chalk.brush_dual_tip_id.as_deref(),
            Some("charcoal_rough")
        );
        assert!(snap_chalk.brush_dual_tip_strength > 0.5);
        assert_eq!(snap_chalk.brush_dual_tip_blend, "multiply");
    }

    #[test]
    fn snapshot_tracks_per_layer_thumbnail_revisions_and_omits_idle_system_fonts() {
        let mut ctrl = test_controller();
        let add_cmd: MacStudioCommand =
            serde_json::from_str(r#"{"type":"add_raster_layer"}"#).unwrap();
        assert!(apply_mac_command(&mut ctrl, add_cmd, 800.0, 600.0));

        let snap_before = build_snapshot(&ctrl, 1);
        assert!(
            snap_before.system_fonts.is_empty(),
            "non-text raster snapshots should not serialize system_fonts"
        );
        let active_before = snap_before.layers.iter().find(|l| l.is_active).unwrap();
        let inactive_revs: Vec<(u64, u64)> = snap_before
            .layers
            .iter()
            .filter(|l| l.id != active_before.id)
            .map(|l| (l.id, l.thumbnail_rev))
            .collect();
        assert!(!inactive_revs.is_empty());

        let reset_cmd: MacStudioCommand = serde_json::from_str(r#"{"type":"reset_view"}"#).unwrap();
        assert!(apply_mac_command(&mut ctrl, reset_cmd, 800.0, 600.0));
        ctrl.begin_pointer(400.0, 300.0, 0.9, 10.0);
        ctrl.move_pointer(440.0, 320.0, 0.9, 26.0);
        ctrl.end_pointer();
        ctrl.refresh_active_layer_thumbnail();

        let snap_after = build_snapshot(&ctrl, 2);
        let active_after = snap_after
            .layers
            .iter()
            .find(|l| l.id == active_before.id)
            .unwrap();
        assert!(
            active_after.thumbnail_rev > active_before.thumbnail_rev,
            "active layer thumbnail_rev must increment after painting"
        );
        for (id, prev_rev) in inactive_revs {
            let cur = snap_after.layers.iter().find(|l| l.id == id).unwrap();
            assert_eq!(
                cur.thumbnail_rev, prev_rev,
                "untouched layer {id} thumbnail_rev must remain unchanged"
            );
        }
    }

    #[test]
    fn snapshot_and_commands_bridge_plugins_and_update_lifecycle() {
        let mut ctrl = test_controller();
        ctrl.set_prefer_macos_native_update_asset(true);

        let snap0 = build_snapshot(&ctrl, 1);
        assert!(
            snap0.plugins.iter().any(|p| p.id == "sai2_line_extract"
                && p.enabled
                && p.actions.iter().any(|a| a.id == "luminance_to_alpha")),
            "built-in sai2_line_extract plugin must be exposed to macOS shell"
        );
        assert_eq!(snap0.update.status, "idle");
        assert!(snap0.update.auto_check_updates);

        // Toggle plugin enabled state via FFI command
        let toggle_cmd: MacStudioCommand = serde_json::from_str(
            r#"{"type":"toggle_plugin_enabled","plugin_id":"sai2_line_extract"}"#,
        )
        .unwrap();
        assert!(apply_mac_command(
            &mut ctrl,
            toggle_cmd.clone(),
            800.0,
            600.0
        ));
        let snap1 = build_snapshot(&ctrl, 2);
        let plug1 = snap1
            .plugins
            .iter()
            .find(|p| p.id == "sai2_line_extract")
            .unwrap();
        assert!(!plug1.enabled);

        // Re-enable and paint a stroke, then run luminance_to_alpha via FFI
        assert!(apply_mac_command(&mut ctrl, toggle_cmd, 800.0, 600.0));
        let reset_cmd: MacStudioCommand = serde_json::from_str(r#"{"type":"reset_view"}"#).unwrap();
        assert!(apply_mac_command(&mut ctrl, reset_cmd, 800.0, 600.0));
        ctrl.begin_pointer(400.0, 300.0, 1.0, 10.0);
        ctrl.move_pointer(420.0, 310.0, 1.0, 20.0);
        ctrl.end_pointer();

        // Lock active layer -> plugin pixel transform must fail cleanly without committing
        let active_id = build_snapshot(&ctrl, 3).active_layer_id.unwrap();
        let lock_cmd: MacStudioCommand = serde_json::from_str(&format!(
            r#"{{"type":"set_layer_locked","id":{active_id},"locked":true}}"#
        ))
        .unwrap();
        let unlock_cmd: MacStudioCommand = serde_json::from_str(&format!(
            r#"{{"type":"set_layer_locked","id":{active_id},"locked":false}}"#
        ))
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, lock_cmd, 800.0, 600.0));
        let head_locked = ctrl.store().head_commit_id("main").unwrap();
        let run_cmd: MacStudioCommand = serde_json::from_str(
            r#"{"type":"run_plugin_action","plugin_id":"sai2_line_extract","action_id":"luminance_to_alpha"}"#,
        )
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, run_cmd.clone(), 800.0, 600.0));
        assert_eq!(ctrl.store().head_commit_id("main").unwrap(), head_locked);

        // Unlock -> plugin runs and commits an undoable step
        assert!(apply_mac_command(&mut ctrl, unlock_cmd, 800.0, 600.0));
        let head_unlocked = ctrl.store().head_commit_id("main").unwrap();
        assert!(apply_mac_command(&mut ctrl, run_cmd, 800.0, 600.0));
        assert_ne!(ctrl.store().head_commit_id("main").unwrap(), head_unlocked);

        // Update auto-check toggle & simulated release manifest preferring macosNativeArm64Dmg
        let disable_auto: MacStudioCommand =
            serde_json::from_str(r#"{"type":"set_auto_check_updates","enabled":false}"#).unwrap();
        assert!(apply_mac_command(&mut ctrl, disable_auto, 800.0, 600.0));
        assert!(!build_snapshot(&ctrl, 4).update.auto_check_updates);

        let manifest_json = format!(
            r#"{{
                "schemaVersion": 1,
                "product": "Saier Studio",
                "tag": "studio-v99.0.0",
                "version": "99.0.0",
                "prerelease": false,
                "publishedAt": "2026-12-11T00:00:00Z",
                "homepage": "https://www.yunle.fun/apps/saier",
                "releaseUrl": "https://github.com/YunYouJun/saier/releases/tag/studio-v99.0.0",
                "checksumsUrl": "https://dl.yunle.fun/saier/studio-v99.0.0/SHA256SUMS.txt",
                "assets": {{
                    "macosNativeArm64Dmg": {{
                        "name": "Saier-Native-macos-arm64.dmg",
                        "url": "https://dl.yunle.fun/saier/studio-v99.0.0/Saier-Native-macos-arm64.dmg",
                        "size": 11534336,
                        "sha256": "{0}"
                    }},
                    "macosArm64Dmg": {{
                        "name": "Saier-Studio-macos-arm64.dmg",
                        "url": "https://dl.yunle.fun/saier/studio-v99.0.0/Saier-Studio-macos-arm64.dmg",
                        "size": 10000000,
                        "sha256": "{1}"
                    }}
                }}
            }}"#,
            "a".repeat(64),
            "b".repeat(64)
        );
        let parsed = saier_studio::updater::parse_release_manifest(&manifest_json).unwrap();
        ctrl.handle_update_job_event(saier_studio::updater::UpdateJobEvent::CheckFinished {
            manual: true,
            result: Ok(parsed),
        });
        let snap_upd = build_snapshot(&ctrl, 5);
        assert_eq!(snap_upd.update.status, "available");
        assert_eq!(snap_upd.update.latest_version.as_deref(), Some("99.0.0"));
        assert!(snap_upd.update.show_banner);
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        assert_eq!(
            snap_upd.update.asset_name.as_deref(),
            Some("Saier-Native-macos-arm64.dmg")
        );

        let dismiss: MacStudioCommand =
            serde_json::from_str(r#"{"type":"dismiss_update_banner"}"#).unwrap();
        assert!(apply_mac_command(&mut ctrl, dismiss, 800.0, 600.0));
        assert!(!build_snapshot(&ctrl, 6).update.show_banner);
    }

    #[test]
    fn async_update_worker_polls_loopback_manifest_and_plugin_preserves_outgoing_tool() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::time::{Duration, Instant};

        let mut ctrl = test_controller();
        ctrl.set_prefer_macos_native_update_asset(true);

        // 1. Outgoing Pen tool has texture=None; running watercolor brush-pack must NOT overwrite Pen's profile
        assert_eq!(build_snapshot(&ctrl, 1).tool, "pen");
        assert_eq!(build_snapshot(&ctrl, 1).brush_texture, "none");
        let run_pack: MacStudioCommand = serde_json::from_str(
            r#"{"type":"run_plugin_action","plugin_id":"saier_studio_pack","action_id":"preset_cold_press_watercolor"}"#,
        )
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, run_pack, 800.0, 600.0));
        let snap_wc = build_snapshot(&ctrl, 2);
        assert_eq!(snap_wc.tool, "watercolor");
        assert_eq!(snap_wc.brush_texture, "watercolor_cold_press");
        let back_to_pen: MacStudioCommand =
            serde_json::from_str(r#"{"type":"select_tool","tool":"pen"}"#).unwrap();
        assert!(apply_mac_command(&mut ctrl, back_to_pen, 800.0, 600.0));
        assert_eq!(
            build_snapshot(&ctrl, 3).brush_texture,
            "none",
            "outgoing Pen profile must remain untouched after brush-pack plugin switches tool"
        );

        // 2. Real loopback HTTP server + async background worker + poll_background_jobs()
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        listener
            .set_nonblocking(true)
            .expect("set nonblocking loopback listener");
        let addr = listener.local_addr().unwrap();
        let body = format!(
            r#"{{
                "schemaVersion": 1,
                "product": "Saier Studio",
                "tag": "studio-v99.1.0",
                "version": "99.1.0",
                "prerelease": false,
                "publishedAt": "2026-12-11T00:00:00Z",
                "homepage": "https://www.yunle.fun/apps/saier",
                "releaseUrl": "https://github.com/YunYouJun/saier/releases/tag/studio-v99.1.0",
                "checksumsUrl": "https://dl.yunle.fun/saier/studio-v99.1.0/SHA256SUMS.txt",
                "assets": {{
                    "macosNativeArm64Dmg": {{
                        "name": "Saier-Native-macos-arm64.dmg",
                        "url": "https://dl.yunle.fun/saier/studio-v99.1.0/Saier-Native-macos-arm64.dmg",
                        "size": 11534336,
                        "sha256": "{}"
                    }}
                }}
            }}"#,
            "c".repeat(64)
        );
        let stop_server = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_server_bg = std::sync::Arc::clone(&stop_server);
        let server_thread = std::thread::spawn(move || {
            let server_deadline = Instant::now() + Duration::from_secs(5);
            while !stop_server_bg.load(std::sync::atomic::Ordering::Relaxed)
                && Instant::now() < server_deadline
            {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                        let mut req_buf = [0u8; 1024];
                        let _ = stream.read(&mut req_buf);
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.flush();
                        break;
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        let url = format!("http://{addr}/studio-latest.json");
        ctrl.start_update_check_with_urls(true, vec![url]);
        assert_eq!(build_snapshot(&ctrl, 4).update.status, "checking");

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut finished = false;
        while Instant::now() < deadline {
            if ctrl.poll_background_jobs() {
                finished = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        stop_server.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = server_thread.join();
        assert!(
            finished,
            "async update check worker should complete via poll_background_jobs"
        );

        let snap_done = build_snapshot(&ctrl, 5);
        assert_eq!(snap_done.update.status, "available");
        assert_eq!(snap_done.update.latest_version.as_deref(), Some("99.1.0"));
        assert!(snap_done.update.show_banner);
    }

    #[test]
    fn relocate_recent_artwork_command_and_parent_metadata_roundtrip() {
        let mut ctrl = test_controller();
        let temp_dir =
            std::env::temp_dir().join(format!("saier_ffi_relocate_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).unwrap();
        let old_path = temp_dir.join("missing.saier");
        let new_path = temp_dir.join("moved.saier");
        std::fs::write(&new_path, b"saier-placeholder").unwrap();

        ctrl.apply_action(StudioAction::SaveProjectAs(old_path.clone()), 1280.0, 720.0);
        std::fs::remove_file(&old_path).unwrap();
        let snap_before = build_snapshot(&ctrl, 1);
        let item = snap_before
            .recent_artworks
            .iter()
            .find(|r| r.path == old_path.to_string_lossy())
            .expect("missing entry projected");
        assert!(!item.exists);
        assert!(item.parent_exists);
        assert_eq!(item.parent_dir, temp_dir.to_string_lossy());

        let cmd_json = serde_json::json!({
            "type": "relocate_recent_artwork",
            "old_path": old_path.to_string_lossy(),
            "new_path": new_path.to_string_lossy(),
        });
        let cmd: NativeStudioCommand = serde_json::from_value(cmd_json).unwrap();
        assert!(apply_mac_command(&mut ctrl, cmd, 1280.0, 720.0));

        let snap_after: NativeStudioSnapshot = build_snapshot(&ctrl, 2);
        assert!(snap_after
            .recent_artworks
            .iter()
            .any(|r| r.path == new_path.to_string_lossy() && r.exists));
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn set_tool_strip_side_and_pan_to_doc_point_roundtrip() {
        let mut ctrl = test_controller();
        let right_cmd: NativeStudioCommand = serde_json::from_value(
            serde_json::json!({ "type": "set_tool_strip_side", "side": "right" }),
        )
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, right_cmd, 1280.0, 720.0));
        assert_eq!(
            build_snapshot(&ctrl, 1).workspace_layout.tool_strip_side,
            "right"
        );

        let invalid_cmd: NativeStudioCommand = serde_json::from_value(
            serde_json::json!({ "type": "set_tool_strip_side", "side": "top" }),
        )
        .unwrap();
        assert!(!apply_mac_command(&mut ctrl, invalid_cmd, 1280.0, 720.0));

        let pan_cmd: NativeStudioCommand = serde_json::from_value(
            serde_json::json!({ "type": "pan_to_doc_point", "x": 120.0, "y": 240.0 }),
        )
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, pan_cmd, 1280.0, 720.0));
    }

    #[test]
    fn show_tool_strip_defaults_toggle_and_custom_workspaces_roundtrip() {
        let mut ctrl = test_controller();
        assert!(!build_snapshot(&ctrl, 1).workspace_layout.show_tool_strip);

        for (preset, expected) in [
            ("sai2_classic", false),
            ("sai2_dual_left", false),
            ("csp_dual_left", true),
            ("left_handed", true),
            ("minimal_focus", true),
        ] {
            let cmd: NativeStudioCommand = serde_json::from_value(
                serde_json::json!({ "type": "set_workspace_preset", "preset": preset }),
            )
            .unwrap();
            assert!(apply_mac_command(&mut ctrl, cmd, 1280.0, 720.0));
            assert_eq!(
                build_snapshot(&ctrl, 1).workspace_layout.show_tool_strip,
                expected,
                "preset {preset} show_tool_strip mismatch"
            );
        }

        let cmd_classic: NativeStudioCommand = serde_json::from_value(
            serde_json::json!({ "type": "set_workspace_preset", "preset": "sai2_classic" }),
        )
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, cmd_classic, 1280.0, 720.0));
        assert!(!build_snapshot(&ctrl, 1).workspace_layout.show_tool_strip);

        let show_cmd: NativeStudioCommand = serde_json::from_value(
            serde_json::json!({ "type": "set_show_tool_strip", "enabled": true }),
        )
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, show_cmd, 1280.0, 720.0));
        let side_right_cmd: NativeStudioCommand = serde_json::from_value(
            serde_json::json!({ "type": "set_tool_strip_side", "side": "right" }),
        )
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, side_right_cmd, 1280.0, 720.0));
        let save_a: NativeStudioCommand = serde_json::from_value(
            serde_json::json!({ "type": "save_custom_workspace", "name": "RightRail" }),
        )
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, save_a, 1280.0, 720.0));

        let hide_cmd: NativeStudioCommand = serde_json::from_value(
            serde_json::json!({ "type": "set_show_tool_strip", "enabled": false }),
        )
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, hide_cmd, 1280.0, 720.0));
        let side_left_cmd: NativeStudioCommand = serde_json::from_value(
            serde_json::json!({ "type": "set_tool_strip_side", "side": "left" }),
        )
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, side_left_cmd, 1280.0, 720.0));
        let save_b: NativeStudioCommand = serde_json::from_value(
            serde_json::json!({ "type": "save_custom_workspace", "name": "CleanSai2" }),
        )
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, save_b, 1280.0, 720.0));

        let apply_a: NativeStudioCommand = serde_json::from_value(
            serde_json::json!({ "type": "apply_custom_workspace", "name": "RightRail" }),
        )
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, apply_a, 1280.0, 720.0));
        let snap_a = build_snapshot(&ctrl, 1).workspace_layout;
        assert!(snap_a.show_tool_strip);
        assert_eq!(snap_a.tool_strip_side, "right");

        let apply_b: NativeStudioCommand = serde_json::from_value(
            serde_json::json!({ "type": "apply_custom_workspace", "name": "CleanSai2" }),
        )
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, apply_b, 1280.0, 720.0));
        let snap_b = build_snapshot(&ctrl, 1).workspace_layout;
        assert!(!snap_b.show_tool_strip);
        assert_eq!(snap_b.tool_strip_side, "left");
    }

    #[test]
    fn plugin_lifecycle_parameterized_run_theme_and_component_roundtrip() {
        let _env_lock = crate::tests::FFI_ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let root = std::env::temp_dir().join(format!(
            "saier-ffi-ext-comp-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        struct AppDataRestoreGuard {
            root: std::path::PathBuf,
            prev: Option<std::ffi::OsString>,
        }
        impl Drop for AppDataRestoreGuard {
            fn drop(&mut self) {
                if let Some(p) = self.prev.take() {
                    std::env::set_var("SAIER_APP_DATA_DIR", p);
                } else {
                    std::env::remove_var("SAIER_APP_DATA_DIR");
                }
                let _ = std::fs::remove_dir_all(&self.root);
            }
        }
        let _app_data_guard = AppDataRestoreGuard {
            root: root.clone(),
            prev: std::env::var_os("SAIER_APP_DATA_DIR"),
        };
        std::env::set_var("SAIER_APP_DATA_DIR", &root);

        let mut ctrl = StudioController::new_with_locale(Locale::En);
        let starter_path = root.join("starter.saierext");

        // 1. Export starter .saierext & install
        let exp: NativeStudioCommand = serde_json::from_value(serde_json::json!({
            "type": "export_starter_plugin",
            "path": starter_path.to_string_lossy()
        }))
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, exp, 1280.0, 720.0));
        assert!(starter_path.is_file());

        let inst: NativeStudioCommand = serde_json::from_value(serde_json::json!({
            "type": "install_plugin",
            "path": starter_path.to_string_lossy()
        }))
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, inst, 1280.0, 720.0));

        let snap = build_snapshot(&ctrl, 1);
        assert!(snap
            .plugins
            .iter()
            .any(|p| p.id == "community.starter-pack" && p.source == "user_installed"));
        assert!(snap
            .available_themes
            .iter()
            .any(|t| t.id == "community_mist_slate"));

        // 2. Select plugin theme
        let sel_theme: NativeStudioCommand = serde_json::from_value(serde_json::json!({
            "type": "select_theme",
            "theme_id": "community_mist_slate"
        }))
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, sel_theme, 1280.0, 720.0));
        assert_eq!(
            build_snapshot(&ctrl, 2).active_theme_id,
            "community_mist_slate"
        );

        // 3. Run parameterized built-in macro (single undo)
        let layers_before = build_snapshot(&ctrl, 2).layers.len();
        let run_macro: NativeStudioCommand = serde_json::from_value(serde_json::json!({
            "type": "run_plugin_action",
            "plugin_id": "saier_workflow_macros",
            "action_id": "setup_lineart_color_stack",
            "params": { "shadow_opacity": 0.4 }
        }))
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, run_macro, 1280.0, 720.0));
        assert_eq!(build_snapshot(&ctrl, 3).layers.len(), layers_before + 3);
        let undo_cmd: NativeStudioCommand =
            serde_json::from_value(serde_json::json!({ "type": "undo" })).unwrap();
        assert!(apply_mac_command(&mut ctrl, undo_cmd, 1280.0, 720.0));
        assert_eq!(build_snapshot(&ctrl, 4).layers.len(), layers_before);

        // 4. Uninstall plugin falls back theme cleanly
        let uninst: NativeStudioCommand = serde_json::from_value(serde_json::json!({
            "type": "uninstall_plugin",
            "plugin_id": "community.starter-pack"
        }))
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, uninst, 1280.0, 720.0));
        assert_eq!(build_snapshot(&ctrl, 5).active_theme_id, "saier_dark");

        // 5. Component local install -> upgrade -> rollback -> uninstall
        let v1 = root.join("ff1");
        let v2 = root.join("ff2");
        std::fs::write(&v1, b"ff-v1").unwrap();
        std::fs::write(&v2, b"ff-v2").unwrap();
        let ic1: NativeStudioCommand = serde_json::from_value(serde_json::json!({
            "type": "install_component_from_path",
            "component_id": "ffmpeg",
            "path": v1.to_string_lossy(),
            "version": "7.0.0"
        }))
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, ic1, 1280.0, 720.0));
        let ic2: NativeStudioCommand = serde_json::from_value(serde_json::json!({
            "type": "install_component_from_path",
            "component_id": "ffmpeg",
            "path": v2.to_string_lossy(),
            "version": "7.1.0"
        }))
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, ic2, 1280.0, 720.0));
        let rb: NativeStudioCommand = serde_json::from_value(serde_json::json!({
            "type": "rollback_component",
            "component_id": "ffmpeg"
        }))
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, rb, 1280.0, 720.0));
        let comp_ff = build_snapshot(&ctrl, 6)
            .components
            .into_iter()
            .find(|c| c.id == "ffmpeg")
            .unwrap();
        assert_eq!(comp_ff.version.as_deref(), Some("7.0.0"));
        let rm_comp: NativeStudioCommand = serde_json::from_value(serde_json::json!({
            "type": "uninstall_component",
            "component_id": "ffmpeg"
        }))
        .unwrap();
        assert!(apply_mac_command(&mut ctrl, rm_comp, 1280.0, 720.0));
    }

    #[test]
    fn windows_shell_protocol_enum_and_command_contract() {
        use std::collections::BTreeSet;
        use std::path::Path;

        fn camel_to_snake(name: &str) -> String {
            let mut out = String::with_capacity(name.len() + 8);
            for (i, ch) in name.chars().enumerate() {
                if ch.is_ascii_uppercase() {
                    if i > 0 {
                        out.push('_');
                    }
                    out.push(ch.to_ascii_lowercase());
                } else {
                    out.push(ch);
                }
            }
            out
        }

        fn extract_between<'a>(src: &'a str, start_marker: &str, end_marker: &str) -> &'a str {
            let start = src
                .find(start_marker)
                .unwrap_or_else(|| panic!("missing marker: {start_marker}"));
            let rest = &src[start..];
            let end = rest
                .find(end_marker)
                .unwrap_or_else(|| panic!("missing end marker after {start_marker}: {end_marker}"));
            &rest[..end]
        }

        fn extract_attr_values(slice: &str, attr: &str) -> Vec<String> {
            let needle = format!("{attr}=\"");
            let mut values = Vec::new();
            let mut rest = slice;
            while let Some(pos) = rest.find(&needle) {
                let after = &rest[pos + needle.len()..];
                if let Some(end) = after.find('"') {
                    values.push(after[..end].to_string());
                    rest = &after[end + 1..];
                } else {
                    break;
                }
            }
            values
        }

        fn extract_string_array_after(src: &str, label: &str) -> Vec<String> {
            let idx = src
                .find(label)
                .unwrap_or_else(|| panic!("missing settings label: {label}"));
            let rest = &src[idx + label.len()..];
            let open = rest
                .find('[')
                .unwrap_or_else(|| panic!("missing '[' after {label}"));
            let after_open = &rest[open + 1..];
            let close = after_open
                .find(']')
                .unwrap_or_else(|| panic!("missing ']' after {label}"));
            let body = &after_open[..close];
            let mut values = Vec::new();
            for line in body.lines() {
                let trimmed = line.trim();
                let target = trimmed.strip_prefix('(').unwrap_or(trimmed);
                if let Some(after_q1) = target.strip_prefix('"') {
                    if let Some(q2) = after_q1.find('"') {
                        values.push(after_q1[..q2].to_string());
                    }
                }
            }
            if values.is_empty() {
                let mut cursor = body;
                while let Some(q1) = cursor.find('"') {
                    let after_q1 = &cursor[q1 + 1..];
                    if let Some(q2) = after_q1.find('"') {
                        values.push(after_q1[..q2].to_string());
                        cursor = &after_q1[q2 + 1..];
                    } else {
                        break;
                    }
                }
            }
            values
        }

        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let protocol_src =
            std::fs::read_to_string(manifest.join("src/protocol.rs")).expect("read protocol.rs");
        let session_src =
            std::fs::read_to_string(manifest.join("../../apps/windows/Services/StudioSession.cs"))
                .expect("read StudioSession.cs");
        let xaml_src = std::fs::read_to_string(manifest.join("../../apps/windows/MainWindow.xaml"))
            .expect("read MainWindow.xaml");
        let main_cs_src =
            std::fs::read_to_string(manifest.join("../../apps/windows/MainWindow.xaml.cs"))
                .expect("read MainWindow.xaml.cs");
        let settings_src = std::fs::read_to_string(
            manifest.join("../../apps/windows/Dialogs/StudioSettingsDialog.cs"),
        )
        .expect("read StudioSettingsDialog.cs");

        // 1. Every `type = "..."` literal in StudioSession.cs must match a MacStudioCommand variant.
        let enum_start = protocol_src
            .find("pub enum MacStudioCommand {")
            .expect("find MacStudioCommand");
        let mut valid_cmds = BTreeSet::new();
        let mut depth = 0i32;
        let mut started = false;
        let mut pending_rename: Option<String> = None;
        for line in protocol_src[enum_start..].lines() {
            let trimmed = line.trim();
            if started && depth == 1 {
                if let Some(pos) = trimmed.find("rename = \"") {
                    let after = &trimmed[pos + "rename = \"".len()..];
                    if let Some(end) = after.find('"') {
                        pending_rename = Some(after[..end].to_string());
                    }
                } else if trimmed
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_uppercase())
                {
                    let ident: String = trimmed
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                        .collect();
                    if !ident.is_empty() {
                        let wire = pending_rename
                            .take()
                            .unwrap_or_else(|| camel_to_snake(&ident));
                        valid_cmds.insert(wire);
                    }
                }
            }
            for ch in line.chars() {
                if ch == '{' {
                    depth += 1;
                    started = true;
                } else if ch == '}' {
                    depth -= 1;
                }
            }
            if started && depth == 0 {
                break;
            }
        }
        assert!(
            valid_cmds.len() > 200,
            "expected >200 MacStudioCommand variants, got {}",
            valid_cmds.len()
        );

        let mut checked_cmds = 0usize;
        for prefix in ["Send(\"", "SendCommand(\""] {
            let mut cursor = session_src.as_str();
            while let Some(pos) = cursor.find(prefix) {
                let after = &cursor[pos + prefix.len()..];
                let end = after.find('"').expect("closing quote for command literal");
                let cmd_name = &after[..end];
                assert!(
                    valid_cmds.contains(cmd_name),
                    "StudioSession.cs emits unknown command type: {cmd_name}"
                );
                checked_cmds += 1;
                cursor = &after[end + 1..];
            }
        }
        assert!(
            checked_cmds > 150,
            "expected >150 command literals in StudioSession.cs, got {checked_cmds}"
        );

        // 2. MainWindow.xaml enum tags.
        let adj_tags = extract_attr_values(
            extract_between(&xaml_src, "Text=\"新建调整图层\"", "</MenuFlyoutSubItem>"),
            "Tag",
        );
        assert!(!adj_tags.is_empty());
        for tag in adj_tags {
            assert!(
                str_to_adjustment_spec(&tag).is_some(),
                "invalid adjustment layer tag in MainWindow.xaml: {tag}"
            );
        }

        let grad_tags = extract_attr_values(
            extract_between(&xaml_src, "Text=\"渐变映射预设\"", "</MenuFlyoutSubItem>"),
            "Tag",
        );
        assert!(!grad_tags.is_empty());
        for tag in grad_tags {
            assert!(
                matches!(tag.as_str(), "sunset_glow" | "cyber_blue" | "mono_print")
                    && str_to_adjustment_spec(&tag).is_some(),
                "invalid gradient preset tag in MainWindow.xaml: {tag}"
            );
        }

        let symmetry_tags = extract_attr_values(
            extract_between(&xaml_src, "Text=\"对称辅助\"", "</MenuFlyoutSubItem>"),
            "Tag",
        );
        assert!(!symmetry_tags.is_empty());
        for tag in symmetry_tags {
            assert!(
                str_to_symmetry_mode(&tag).is_some(),
                "invalid symmetry mode tag in MainWindow.xaml: {tag}"
            );
        }

        let split_tags = extract_attr_values(
            extract_between(&xaml_src, "Text=\"分屏明度预览\"", "</MenuFlyoutSubItem>"),
            "Tag",
        );
        assert!(!split_tags.is_empty());
        for tag in split_tags {
            assert!(
                str_to_split_view_mode(&tag).is_some(),
                "invalid split view tag in MainWindow.xaml: {tag}"
            );
        }

        let tex_tags = extract_attr_values(
            extract_between(&xaml_src, "BrushTextureCombo", "</ComboBox>"),
            "Tag",
        );
        assert!(!tex_tags.is_empty());
        for tag in tex_tags {
            assert!(
                str_to_brush_texture(&tag).is_some(),
                "invalid brush texture tag in MainWindow.xaml: {tag}"
            );
        }

        let dual_blend_tags = extract_attr_values(
            extract_between(&xaml_src, "DualTipBlendCombo", "</ComboBox>"),
            "Tag",
        );
        assert!(!dual_blend_tags.is_empty());
        for tag in dual_blend_tags {
            assert!(
                parse_dual_brush_blend(&tag).is_some(),
                "invalid dual brush blend tag in MainWindow.xaml: {tag}"
            );
        }

        let transform_tags = extract_attr_values(
            extract_between(&xaml_src, "TransformModeCombo", "</ComboBox>"),
            "Tag",
        );
        assert!(!transform_tags.is_empty());
        for tag in transform_tags {
            assert!(
                str_to_transform_mode(&tag).is_some(),
                "invalid transform mode tag in MainWindow.xaml: {tag}"
            );
        }

        let blend_tags = extract_attr_values(
            extract_between(&xaml_src, "LayerBlendCombo", "</ComboBox>"),
            "Tag",
        );
        assert!(!blend_tags.is_empty());
        for tag in blend_tags {
            assert!(
                str_to_blend_mode(&tag).is_some(),
                "invalid blend mode tag in MainWindow.xaml: {tag}"
            );
        }

        for combo in ["FillSampleModeCombo", "WandSampleModeCombo"] {
            let sample_tags =
                extract_attr_values(extract_between(&xaml_src, combo, "</ComboBox>"), "Tag");
            assert!(!sample_tags.is_empty());
            for tag in sample_tags {
                assert!(
                    str_to_sample_source_mode(&tag).is_some(),
                    "invalid sample source mode tag in {combo}: {tag}"
                );
            }
        }

        let liquify_tags = extract_attr_values(
            extract_between(&xaml_src, "LiquifyModeCombo", "</ComboBox>"),
            "Tag",
        );
        assert!(!liquify_tags.is_empty());
        for tag in liquify_tags {
            assert!(
                str_to_liquify_mode(&tag).is_some(),
                "invalid liquify mode tag in MainWindow.xaml: {tag}"
            );
        }

        // 3. Built-in dual tip IDs in MainWindow.xaml.cs.
        let dual_tip_block = extract_between(
            &main_cs_src,
            "DualTipCombo.Items.Clear();",
            "foreach (var tip",
        );
        let mut tip_cursor = dual_tip_block;
        let mut checked_tips = 0usize;
        while let Some(pos) = tip_cursor.find("Tag = \"") {
            let after = &tip_cursor[pos + "Tag = \"".len()..];
            let end = after.find('"').expect("closing quote for dual tip Tag");
            let tip_id = &after[..end];
            if !tip_id.is_empty() {
                assert!(
                    saier_brush::CustomBrushTip::builtin_by_id_cached(tip_id).is_some(),
                    "invalid built-in dual tip ID in MainWindow.xaml.cs: {tip_id}"
                );
                checked_tips += 1;
            }
            tip_cursor = &after[end + 1..];
        }
        assert!(checked_tips >= 4, "expected >=4 built-in dual tips");

        // 4. StudioSettingsDialog.cs enum option arrays.
        for tag in extract_string_array_after(&settings_src, "\"压感曲线预设\"") {
            assert!(
                str_to_pressure_curve_preset(&tag).is_some(),
                "invalid pressure curve preset in StudioSettingsDialog.cs: {tag}"
            );
        }
        for tag in extract_string_array_after(&settings_src, "\"快捷键预设\"") {
            assert!(
                str_to_keymap_preset(&tag).is_some(),
                "invalid keymap preset in StudioSettingsDialog.cs: {tag}"
            );
        }
        for tag in extract_string_array_after(&settings_src, "\"文档色域\"") {
            assert!(
                str_to_color_gamut(&tag).is_some(),
                "invalid document color gamut in StudioSettingsDialog.cs: {tag}"
            );
        }
        for tag in extract_string_array_after(&settings_src, "\"软打样配置\"") {
            assert!(
                str_to_soft_proof_profile(&tag).is_some(),
                "invalid soft proof profile in StudioSettingsDialog.cs: {tag}"
            );
        }
        for tag in extract_string_array_after(&settings_src, "\"渲染意图\"") {
            assert!(
                str_to_rendering_intent(&tag).is_some(),
                "invalid rendering intent in StudioSettingsDialog.cs: {tag}"
            );
        }
        for tag in extract_string_array_after(&settings_src, "\"AI 提供方\"") {
            assert!(
                str_to_ai_provider(&tag).is_some(),
                "invalid AI provider in StudioSettingsDialog.cs: {tag}"
            );
        }
        for tag in extract_string_array_after(&settings_src, "\"线稿风格\"") {
            assert!(
                str_to_cleanup_line_style(&tag).is_some(),
                "invalid AI line style in StudioSettingsDialog.cs: {tag}"
            );
        }

        // 5. Declarative plugin action menu & parameterized dialog wiring.
        assert!(
            xaml_src.contains("x:Name=\"PluginActionsMenu\""),
            "MainWindow.xaml must expose PluginActionsMenu for .saierext actions"
        );
        let plugin_dialog_src = std::fs::read_to_string(
            manifest.join("../../apps/windows/Dialogs/PluginActionDialog.cs"),
        )
        .expect("read PluginActionDialog.cs");
        assert!(
            plugin_dialog_src.contains("RunPluginAction"),
            "PluginActionDialog.cs must invoke session.RunPluginAction"
        );
        assert!(
            settings_src.contains("RunPluginAction")
                && settings_src.contains("ExportStarterPlugin"),
            "StudioSettingsDialog.cs must wire RunPluginAction and ExportStarterPlugin"
        );
        assert!(
            main_cs_src.contains("RunPluginAction") && main_cs_src.contains("PluginActionDialog"),
            "MainWindow.xaml.cs must wire PluginActionsMenu to RunPluginAction and PluginActionDialog"
        );

        // 6. One-click Blender LTS install buttons on Windows & macOS.
        let session_cs_src =
            std::fs::read_to_string(manifest.join("../../apps/windows/Services/StudioSession.cs"))
                .expect("read StudioSession.cs");
        assert!(
            session_cs_src.contains("InstallBlenderOnDemand")
                && session_cs_src.contains("install_blender_on_demand"),
            "StudioSession.cs must expose InstallBlenderOnDemand"
        );
        assert!(
            settings_src.contains("InstallBlenderOnDemand")
                && settings_src.contains("InstallInProgress"),
            "StudioSettingsDialog.cs must wire one-click Blender LTS install and progress indicator"
        );
        let mac_plugin_views = std::fs::read_to_string(
            manifest.join("../../apps/macos/Sources/SaierMac/Views/PluginAndComponentViews.swift"),
        )
        .expect("read PluginAndComponentViews.swift");
        assert!(
            mac_plugin_views.contains("installBlenderOnDemand"),
            "PluginAndComponentViews.swift must expose one-click Blender LTS install button"
        );
    }

    #[test]
    fn user_swatch_commands_deserialize_and_map() {
        let mut ctrl = test_controller();
        let initial_len = build_snapshot(&ctrl, 1).user_swatches.len();

        let add: MacStudioCommand =
            serde_json::from_str(r#"{"type":"add_user_swatch","rgba":[0.2,0.4,0.8,1.0]}"#)
                .expect("deserialize add_user_swatch");
        assert!(apply_mac_command(&mut ctrl, add, 800.0, 600.0));
        let after_add = build_snapshot(&ctrl, 2).user_swatches;
        assert_eq!(after_add.len(), initial_len + 1);
        assert_eq!(after_add[initial_len], [0.2, 0.4, 0.8, 1.0]);

        let remove_json = format!(r#"{{"type":"remove_user_swatch","index":{}}}"#, initial_len);
        let remove: MacStudioCommand =
            serde_json::from_str(&remove_json).expect("deserialize remove_user_swatch");
        assert!(apply_mac_command(&mut ctrl, remove, 800.0, 600.0));
        let after_remove = build_snapshot(&ctrl, 3).user_swatches;
        assert_eq!(after_remove.len(), initial_len);
    }

    #[test]
    fn print_template_commands_and_catalog_json_work_across_ffi() {
        let mut ctrl = test_controller();
        let presets_ptr = crate::saier_studio_print_templates_json();
        assert!(!presets_ptr.is_null());
        let presets_json = unsafe { std::ffi::CStr::from_ptr(presets_ptr) }
            .to_str()
            .unwrap()
            .to_owned();
        unsafe { crate::saier_studio_free_string(presets_ptr) };
        let parsed: serde_json::Value = serde_json::from_str(&presets_json).unwrap();
        let arr = parsed.as_array().unwrap();
        assert_eq!(arr.len(), 21);

        let badge = arr
            .iter()
            .find(|item| item["spec"]["id"] == "badge_58_circle")
            .unwrap()["spec"]
            .clone();
        let cmd_json = serde_json::json!({
            "type": "new_document_tab_with_template",
            "width": 256,
            "height": 256,
            "dpi": 350.0,
            "transparent_bg": false,
            "print_template": badge,
            "enable_soft_proof": true,
            "title": "Badge 58"
        });
        let cmd: MacStudioCommand = serde_json::from_value(cmd_json).unwrap();
        assert!(apply_mac_command(&mut ctrl, cmd, 800.0, 600.0));
        let snap = build_snapshot(&ctrl, 1);
        assert_eq!(
            snap.print_template.as_ref().map(|t| t.id.as_str()),
            Some("badge_58_circle")
        );
        assert!(snap
            .print_template_overlay
            .as_ref()
            .is_some_and(|o| o.show_trim_mask));
    }
}
