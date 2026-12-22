using System.Text.Json;
using System.Text.Json.Serialization;

namespace SaierWin.Models;

internal sealed class StudioSnapshot
{
    [JsonPropertyName("revision")] public ulong Revision { get; set; }
    [JsonPropertyName("canvas_width")] public uint CanvasWidth { get; set; }
    [JsonPropertyName("canvas_height")] public uint CanvasHeight { get; set; }
    [JsonPropertyName("canvas_dpi")] public float CanvasDpi { get; set; } = 300f;
    [JsonPropertyName("has_unsaved_changes")] public bool HasUnsavedChanges { get; set; }
    [JsonPropertyName("current_project_path")] public string? CurrentProjectPath { get; set; }
    [JsonPropertyName("external_conflict_path")] public string? ExternalConflictPath { get; set; }
    [JsonPropertyName("autosave_available")] public bool AutosaveAvailable { get; set; }
    [JsonPropertyName("autosave_in_flight")] public bool AutosaveInFlight { get; set; }
    [JsonPropertyName("pending_crash_summary")] public string? PendingCrashSummary { get; set; }
    [JsonPropertyName("recovery_items")] public List<RecoveryItemDto> RecoveryItems { get; set; } = [];

    [JsonPropertyName("tool")] public string Tool { get; set; } = "pen";
    [JsonPropertyName("brush_radius")] public float BrushRadius { get; set; } = 8f;
    [JsonPropertyName("brush_opacity")] public float BrushOpacity { get; set; } = 1f;
    [JsonPropertyName("brush_hardness")] public float BrushHardness { get; set; } = 0.85f;
    [JsonPropertyName("brush_roundness")] public float BrushRoundness { get; set; } = 1f;
    [JsonPropertyName("brush_rotation")] public float BrushRotation { get; set; }
    [JsonPropertyName("brush_angle_follow")] public bool BrushAngleFollow { get; set; }
    [JsonPropertyName("brush_scatter")] public float BrushScatter { get; set; }
    [JsonPropertyName("brush_size_jitter")] public float BrushSizeJitter { get; set; }
    [JsonPropertyName("brush_angle_jitter")] public float BrushAngleJitter { get; set; }
    [JsonPropertyName("brush_min_size")] public float BrushMinSize { get; set; }
    [JsonPropertyName("brush_min_density")] public float BrushMinDensity { get; set; }
    [JsonPropertyName("brush_texture")] public string BrushTexture { get; set; } = "none";
    [JsonPropertyName("brush_texture_strength")] public float BrushTextureStrength { get; set; }
    [JsonPropertyName("brush_blending")] public float BrushBlending { get; set; }
    [JsonPropertyName("brush_keep_opacity")] public bool BrushKeepOpacity { get; set; }
    [JsonPropertyName("brush_pigment_mix")] public float BrushPigmentMix { get; set; }
    [JsonPropertyName("brush_color_mix_space")] public string BrushColorMixSpace { get; set; } = "linear";
    [JsonPropertyName("brush_water_amount")] public float BrushWaterAmount { get; set; }
    [JsonPropertyName("brush_water_diffusion")] public float BrushWaterDiffusion { get; set; }
    [JsonPropertyName("brush_granulation")] public float BrushGranulation { get; set; }
    [JsonPropertyName("brush_backrun_strength")] public float BrushBackrunStrength { get; set; }
    [JsonPropertyName("brush_impasto_depth")] public float BrushImpastoDepth { get; set; }
    [JsonPropertyName("brush_impasto_gloss")] public float BrushImpastoGloss { get; set; }
    [JsonPropertyName("brush_hue_jitter")] public float BrushHueJitter { get; set; }
    [JsonPropertyName("brush_saturation_jitter")] public float BrushSaturationJitter { get; set; }
    [JsonPropertyName("brush_lightness_jitter")] public float BrushLightnessJitter { get; set; }
    [JsonPropertyName("brush_fg_bg_jitter")] public float BrushFgBgJitter { get; set; }
    [JsonPropertyName("brush_color_pressure_shift")] public float BrushColorPressureShift { get; set; }
    [JsonPropertyName("brush_color_velocity_shift")] public float BrushColorVelocityShift { get; set; }
    [JsonPropertyName("brush_dual_tip_id")] public string? BrushDualTipId { get; set; }
    [JsonPropertyName("brush_dual_tip_scale")] public float BrushDualTipScale { get; set; } = 1f;
    [JsonPropertyName("brush_dual_tip_scatter")] public float BrushDualTipScatter { get; set; }
    [JsonPropertyName("brush_dual_tip_rotation")] public float BrushDualTipRotation { get; set; }
    [JsonPropertyName("brush_dual_tip_strength")] public float BrushDualTipStrength { get; set; }
    [JsonPropertyName("brush_dual_tip_blend")] public string BrushDualTipBlend { get; set; } = "multiply";
    [JsonPropertyName("brush_tilt_size")] public float BrushTiltSize { get; set; }
    [JsonPropertyName("brush_tilt_roundness")] public float BrushTiltRoundness { get; set; }
    [JsonPropertyName("brush_tilt_angle_follow")] public float BrushTiltAngleFollow { get; set; }
    [JsonPropertyName("brush_tilt_scatter")] public float BrushTiltScatter { get; set; }
    [JsonPropertyName("brush_tilt_texture_density")] public float BrushTiltTextureDensity { get; set; }
    [JsonPropertyName("active_tip_id")] public string ActiveTipId { get; set; } = "";
    [JsonPropertyName("custom_tips")] public List<CustomTipItemDto> CustomTips { get; set; } = [];
    [JsonPropertyName("impasto_lighting_enabled")] public bool ImpastoLightingEnabled { get; set; }
    [JsonPropertyName("impasto_lighting_azimuth_deg")] public float ImpastoLightingAzimuthDeg { get; set; } = 45f;
    [JsonPropertyName("impasto_lighting_elevation_deg")] public float ImpastoLightingElevationDeg { get; set; } = 45f;
    [JsonPropertyName("impasto_lighting_strength")] public float ImpastoLightingStrength { get; set; } = 0.5f;
    [JsonPropertyName("impasto_lighting_specular")] public float ImpastoLightingSpecular { get; set; } = 0.35f;
    [JsonPropertyName("watercolor_dilution")] public float WatercolorDilution { get; set; }
    [JsonPropertyName("watercolor_wet_edge")] public float WatercolorWetEdge { get; set; }
    [JsonPropertyName("has_dryable_wet_media")] public bool HasDryableWetMedia { get; set; }
    [JsonPropertyName("active_builtin_preset_id")] public string? ActiveBuiltinPresetId { get; set; }
    [JsonPropertyName("active_custom_preset_id")] public string? ActiveCustomPresetId { get; set; }
    [JsonPropertyName("custom_presets")] public List<CustomBrushPresetDto> CustomPresets { get; set; } = [];
    [JsonPropertyName("custom_textures")] public List<CustomTextureItemDto> CustomTextures { get; set; } = [];
    [JsonPropertyName("active_custom_texture_id")] public string? ActiveCustomTextureId { get; set; }
    [JsonPropertyName("sai2_compact_brush_panel")] public bool Sai2CompactBrushPanel { get; set; }
    [JsonPropertyName("brush_shelf_tabs")] public List<BrushShelfTabDto> BrushShelfTabs { get; set; } = [];
    [JsonPropertyName("brush_shelf_slots")] public Dictionary<string, List<string?>> BrushShelfSlots { get; set; } = [];
    [JsonPropertyName("lasso_fill_feather_px")] public float LassoFillFeatherPx { get; set; }
    [JsonPropertyName("stabilizer_level")] public byte StabilizerLevel { get; set; }
    [JsonPropertyName("stabilizer_label")] public string StabilizerLabel { get; set; } = "0";
    [JsonPropertyName("pressure_affects_size")] public bool PressureAffectsSize { get; set; } = true;
    [JsonPropertyName("pressure_affects_opacity")] public bool PressureAffectsOpacity { get; set; }
    [JsonPropertyName("keymap_preset")] public string KeymapPreset { get; set; } = "sai2";
    [JsonPropertyName("stylus_backend")] public string StylusBackend { get; set; } = "auto";

    [JsonPropertyName("color")] public float[] Color { get; set; } = [0.1f, 0.1f, 0.12f, 1f];
    [JsonPropertyName("secondary_color")] public float[] SecondaryColor { get; set; } = [1f, 1f, 1f, 1f];
    [JsonPropertyName("transparent_erase_mode")] public bool TransparentEraseMode { get; set; }
    [JsonPropertyName("recent_colors")] public List<float[]> RecentColors { get; set; } = [];
    [JsonPropertyName("user_swatches")] public List<float[]> UserSwatches { get; set; } = [];
    [JsonPropertyName("color_wheel_style")] public string ColorWheelStyle { get; set; } = "sai2_square";
    [JsonPropertyName("pressure_curve_points")] public List<float[]> PressureCurvePoints { get; set; } = [];
    [JsonPropertyName("document_gamut")] public string DocumentGamut { get; set; } = "srgb";
    [JsonPropertyName("soft_proof_profile")] public string SoftProofProfile { get; set; } = "none";
    [JsonPropertyName("soft_proof_gamut_warning")] public bool SoftProofGamutWarning { get; set; }
    [JsonPropertyName("soft_proof_simulate_paper_white")] public bool SoftProofSimulatePaperWhite { get; set; }
    [JsonPropertyName("soft_proof_rendering_intent")] public string SoftProofRenderingIntent { get; set; } = "perceptual";

    [JsonPropertyName("zoom")] public float Zoom { get; set; } = 1f;
    [JsonPropertyName("rotation_deg")] public float RotationDeg { get; set; }
    [JsonPropertyName("flip_h")] public bool FlipH { get; set; }
    [JsonPropertyName("show_grid")] public bool ShowGrid { get; set; }
    [JsonPropertyName("dark_theme")] public bool DarkTheme { get; set; }
    [JsonPropertyName("theme_mode")] public string ThemeMode { get; set; } = "system";
    [JsonPropertyName("onboarding_completed")] public bool OnboardingCompleted { get; set; }
    [JsonPropertyName("show_welcome_on_startup")] public bool ShowWelcomeOnStartup { get; set; } = true;
    [JsonPropertyName("cursor_doc_pos")] public float[]? CursorDocPos { get; set; }
    [JsonPropertyName("status_message")] public string StatusMessage { get; set; } = "";
    [JsonPropertyName("fps")] public double Fps { get; set; }

    [JsonPropertyName("can_undo")] public bool CanUndo { get; set; }
    [JsonPropertyName("can_redo")] public bool CanRedo { get; set; }
    [JsonPropertyName("has_clipboard")] public bool HasClipboard { get; set; }
    [JsonPropertyName("has_selection")] public bool HasSelection { get; set; }
    [JsonPropertyName("free_transform_active")] public bool FreeTransformActive { get; set; }
    [JsonPropertyName("transform_mode")] public string TransformMode { get; set; } = "scale_rotate";
    [JsonPropertyName("transform_corners_screen")] public List<float[]>? TransformCornersScreen { get; set; }
    [JsonPropertyName("transform_rotate_knob_screen")] public float[]? TransformRotateKnobScreen { get; set; }
    [JsonPropertyName("transform_mesh_points_screen")] public List<float[]> TransformMeshPointsScreen { get; set; } = [];
    [JsonPropertyName("transform_mesh_cols")] public int TransformMeshCols { get; set; } = 4;
    [JsonPropertyName("transform_mesh_rows")] public int TransformMeshRows { get; set; } = 4;
    [JsonPropertyName("transform_summary")] public string? TransformSummary { get; set; }
    [JsonPropertyName("symmetry_mode")] public string SymmetryMode { get; set; } = "off";
    [JsonPropertyName("symmetry_radial_count")] public byte SymmetryRadialCount { get; set; } = 6;
    [JsonPropertyName("symmetry_axis_screen")] public float[] SymmetryAxisScreen { get; set; } = [];
    [JsonPropertyName("ruler_mode")] public string RulerMode { get; set; } = "off";
    [JsonPropertyName("straight_line_preview_screen")] public List<float[]>? StraightLinePreviewScreen { get; set; }
    [JsonPropertyName("gradient_preview_screen")] public List<float[]>? GradientPreviewScreen { get; set; }
    [JsonPropertyName("gradient_radial")] public bool GradientRadial { get; set; }
    [JsonPropertyName("gradient_to_transparent")] public bool GradientToTransparent { get; set; }
    [JsonPropertyName("eyedropper_loupe_pos")] public float[]? EyedropperLoupePos { get; set; }
    [JsonPropertyName("eyedropper_loupe_color")] public float[]? EyedropperLoupeColor { get; set; }
    [JsonPropertyName("eyedropper_compare_color")] public float[]? EyedropperCompareColor { get; set; }
    [JsonPropertyName("vector_control_points_screen")] public List<float[]> VectorControlPointsScreen { get; set; } = [];
    [JsonPropertyName("vector_curve_preview_screen")] public List<float[]> VectorCurvePreviewScreen { get; set; } = [];
    [JsonPropertyName("has_active_vector_curve")] public bool HasActiveVectorCurve { get; set; }
    [JsonPropertyName("fill_tolerance")] public float FillTolerance { get; set; } = 0.2f;
    [JsonPropertyName("fill_close_gap_px")] public uint FillCloseGapPx { get; set; }
    [JsonPropertyName("fill_expand_px")] public int FillExpandPx { get; set; }
    [JsonPropertyName("fill_sample_mode")] public string FillSampleMode { get; set; } = "all_visible";
    [JsonPropertyName("wand_tolerance")] public float WandTolerance { get; set; } = 0.2f;
    [JsonPropertyName("wand_close_gap_px")] public uint WandCloseGapPx { get; set; }
    [JsonPropertyName("wand_contiguous")] public bool WandContiguous { get; set; } = true;
    [JsonPropertyName("wand_sample_mode")] public string WandSampleMode { get; set; } = "all_visible";
    [JsonPropertyName("liquify_mode")] public string LiquifyMode { get; set; } = "push";
    [JsonPropertyName("liquify_strength")] public float LiquifyStrength { get; set; } = 0.5f;
    [JsonPropertyName("system_fonts")] public List<string> SystemFonts { get; set; } = [];
    [JsonPropertyName("ruler_layers")] public List<RulerLayerOverlayDto> RulerLayers { get; set; } = [];
    [JsonPropertyName("ruler_drag_active")] public bool RulerDragActive { get; set; }
    [JsonPropertyName("ruler_handle_hovered")] public bool RulerHandleHovered { get; set; }
    [JsonPropertyName("focused_ruler_layer_id")] public ulong? FocusedRulerLayerId { get; set; }
    [JsonPropertyName("text_edit_overlay")] public TextEditOverlayDto? TextEditOverlay { get; set; }
    [JsonPropertyName("print_template")] public PrintTemplateSpecDto? PrintTemplate { get; set; }
    [JsonPropertyName("print_template_overlay")] public PrintTemplateOverlayDto? PrintTemplateOverlay { get; set; }

    [JsonPropertyName("active_layer_id")] public ulong? ActiveLayerId { get; set; }
    [JsonPropertyName("thumbnails_rev")] public ulong ThumbnailsRev { get; set; }
    [JsonPropertyName("navigator_rev")] public ulong NavigatorRev { get; set; }
    [JsonPropertyName("layers")] public List<LayerItemDto> Layers { get; set; } = [];
    [JsonPropertyName("tabs")] public List<DocumentTabDto> Tabs { get; set; } = [];
    [JsonPropertyName("active_tab_index")] public int ActiveTabIndex { get; set; }
    [JsonPropertyName("recent_artworks")] public List<RecentArtworkDto> RecentArtworks { get; set; } = [];

    [JsonPropertyName("timelapse_recording")] public bool TimelapseRecording { get; set; }
    [JsonPropertyName("timelapse_frames")] public int TimelapseFrames { get; set; }
    [JsonPropertyName("replay_mode")] public bool ReplayMode { get; set; }
    [JsonPropertyName("replay_playing")] public bool ReplayPlaying { get; set; }
    [JsonPropertyName("replay_progress")] public float ReplayProgress { get; set; }
    [JsonPropertyName("replay_source")] public string ReplaySource { get; set; } = "timelapse";

    [JsonPropertyName("active_proposal_id")] public string? ActiveProposalId { get; set; }
    [JsonPropertyName("proposal_opacity")] public float ProposalOpacity { get; set; } = 1f;
    [JsonPropertyName("proposal_split_mode")] public bool ProposalSplitMode { get; set; }
    [JsonPropertyName("proposal_compare_mode")] public string ProposalCompareMode { get; set; } = "overlay";
    [JsonPropertyName("ai_assist_enabled")] public bool AiAssistEnabled { get; set; }
    [JsonPropertyName("ai_provider")] public string AiProvider { get; set; } = "gemini";
    [JsonPropertyName("ai_gemini_model")] public string AiGeminiModel { get; set; } = "";
    [JsonPropertyName("ai_gemini_key_source")] public string AiGeminiKeySource { get; set; } = "none";
    [JsonPropertyName("ai_line_style")] public string AiLineStyle { get; set; } = "clean_ink";
    [JsonPropertyName("ai_privacy_acknowledged")] public bool AiPrivacyAcknowledged { get; set; }
    [JsonPropertyName("ai_cleanup_running")] public bool AiCleanupRunning { get; set; }
    [JsonPropertyName("ai_cleanup_roi_screen")] public List<float[]>? AiCleanupRoiScreen { get; set; }
    [JsonPropertyName("ai_cleanup_status_text")] public string? AiCleanupStatusText { get; set; }
    [JsonPropertyName("ai_cleanup_error")] public string? AiCleanupError { get; set; }

    [JsonPropertyName("ref_image")] public ReferenceImageDto RefImage { get; set; } = new();
    [JsonPropertyName("blender_bridge")] public BlenderBridgeDto BlenderBridge { get; set; } = new();
    [JsonPropertyName("animation")] public AnimationDto Animation { get; set; } = new();
    [JsonPropertyName("split_preview")] public SplitPreviewDto SplitPreview { get; set; } = new();
    [JsonPropertyName("workspace_layout")] public WorkspaceLayoutDto WorkspaceLayout { get; set; } = new();
    [JsonPropertyName("plugins")] public List<PluginDto> Plugins { get; set; } = [];
    [JsonPropertyName("plugin_errors")] public List<PluginLoadErrorDto> PluginErrors { get; set; } = [];
    [JsonPropertyName("plugins_dir")] public string PluginsDir { get; set; } = "";
    [JsonPropertyName("components")] public List<ComponentDto> Components { get; set; } = [];
    [JsonPropertyName("components_dir")] public string ComponentsDir { get; set; } = "";
    [JsonPropertyName("available_themes")] public List<ThemeItemDto> AvailableThemes { get; set; } = [];
    [JsonPropertyName("memory_stats")] public MemoryStatsDto MemoryStats { get; set; } = new();
    [JsonPropertyName("update")] public UpdateDto Update { get; set; } = new();
}

internal sealed class MemoryStatsDto
{
    [JsonPropertyName("active_canvas_cpu_bytes")] public ulong ActiveCanvasCpuBytes { get; set; }
    [JsonPropertyName("active_canvas_compressed_bytes")] public ulong ActiveCanvasCompressedBytes { get; set; }
    [JsonPropertyName("active_canvas_disk_bytes")] public ulong ActiveCanvasDiskBytes { get; set; }
    [JsonPropertyName("active_canvas_tiles")] public ulong ActiveCanvasTiles { get; set; }
    [JsonPropertyName("all_canvases_cpu_bytes")] public ulong AllCanvasesCpuBytes { get; set; }
    [JsonPropertyName("all_canvases_compressed_bytes")] public ulong AllCanvasesCompressedBytes { get; set; }
    [JsonPropertyName("all_canvases_disk_bytes")] public ulong AllCanvasesDiskBytes { get; set; }
    [JsonPropertyName("all_canvases_tiles")] public ulong AllCanvasesTiles { get; set; }
}

internal sealed class LayerItemDto
{
    [JsonPropertyName("id")] public ulong Id { get; set; }
    [JsonPropertyName("parent_id")] public ulong? ParentId { get; set; }
    [JsonPropertyName("name")] public string Name { get; set; } = "";
    [JsonPropertyName("kind_id")] public string KindId { get; set; } = "raster";
    [JsonPropertyName("kind")] public string Kind { get; set; } = "";
    [JsonPropertyName("visible")] public bool Visible { get; set; } = true;
    [JsonPropertyName("opacity")] public float Opacity { get; set; } = 1f;
    [JsonPropertyName("blend_mode")] public string BlendMode { get; set; } = "normal";
    [JsonPropertyName("clipping_mask")] public bool ClippingMask { get; set; }
    [JsonPropertyName("lock_alpha")] public bool LockAlpha { get; set; }
    [JsonPropertyName("locked")] public bool Locked { get; set; }
    [JsonPropertyName("selection_source")] public bool SelectionSource { get; set; }
    [JsonPropertyName("is_active")] public bool IsActive { get; set; }
    [JsonPropertyName("is_selected")] public bool IsSelected { get; set; }
    [JsonPropertyName("is_group")] public bool IsGroup { get; set; }
    [JsonPropertyName("is_adjustment")] public bool IsAdjustment { get; set; }
    [JsonPropertyName("depth")] public int Depth { get; set; }
    [JsonPropertyName("has_mask")] public bool HasMask { get; set; }
    [JsonPropertyName("mask_enabled")] public bool MaskEnabled { get; set; }
    [JsonPropertyName("editing_mask")] public bool EditingMask { get; set; }
    [JsonPropertyName("collapsed")] public bool Collapsed { get; set; }
    [JsonPropertyName("thumbnail_rev")] public ulong ThumbnailRev { get; set; }
}

internal sealed class DocumentTabDto
{
    [JsonPropertyName("id")] public ulong Id { get; set; }
    [JsonPropertyName("index")] public int Index { get; set; }
    [JsonPropertyName("title")] public string Title { get; set; } = "";
    [JsonPropertyName("dirty")] public bool Dirty { get; set; }
    [JsonPropertyName("active")] public bool Active { get; set; }
    [JsonPropertyName("document_generation")] public ulong DocumentGeneration { get; set; }
}

internal sealed class RecentArtworkDto
{
    [JsonPropertyName("path")] public string Path { get; set; } = "";
    [JsonPropertyName("title")] public string Title { get; set; } = "";
    [JsonPropertyName("parent_dir")] public string ParentDir { get; set; } = "";
    [JsonPropertyName("parent_exists")] public bool ParentExists { get; set; }
    [JsonPropertyName("format_badge")] public string FormatBadge { get; set; } = "SAIER";
    [JsonPropertyName("exists")] public bool Exists { get; set; }
    [JsonPropertyName("pinned")] public bool Pinned { get; set; }
}

internal sealed class RecoveryItemDto
{
    [JsonPropertyName("id")] public string Id { get; set; } = "";
    [JsonPropertyName("title")] public string Title { get; set; } = "";
    [JsonPropertyName("canvas_width")] public uint CanvasWidth { get; set; }
    [JsonPropertyName("canvas_height")] public uint CanvasHeight { get; set; }
}

internal sealed class CustomTextureItemDto
{
    [JsonPropertyName("id")] public string Id { get; set; } = "";
    [JsonPropertyName("name")] public string Name { get; set; } = "";
}

internal sealed class BrushShelfTabDto
{
    [JsonPropertyName("id")] public string Id { get; set; } = "";
    [JsonPropertyName("name")] public string Name { get; set; } = "";
}

internal sealed class CustomBrushPresetDto
{
    [JsonPropertyName("id")] public string Id { get; set; } = "";
    [JsonPropertyName("name")] public string Name { get; set; } = "";
    [JsonPropertyName("radius")] public float Radius { get; set; }
    [JsonPropertyName("opacity")] public float Opacity { get; set; }
    [JsonPropertyName("group")] public string? Group { get; set; }
    [JsonPropertyName("sort_order")] public int SortOrder { get; set; }
    [JsonPropertyName("binary_mode")] public bool BinaryMode { get; set; }
}

internal sealed class ReferenceImageDto
{
    [JsonPropertyName("visible")] public bool Visible { get; set; }
    [JsonPropertyName("loaded")] public bool Loaded { get; set; }
    [JsonPropertyName("flip_h")] public bool FlipH { get; set; }
    [JsonPropertyName("grayscale")] public bool Grayscale { get; set; }
    [JsonPropertyName("rev")] public ulong Rev { get; set; }
}

internal sealed class BlenderBridgeDto
{
    [JsonPropertyName("running")] public bool Running { get; set; }
    [JsonPropertyName("port")] public ushort Port { get; set; }
    [JsonPropertyName("sync_count")] public ulong SyncCount { get; set; }
    [JsonPropertyName("status_note")] public string StatusNote { get; set; } = "";
    [JsonPropertyName("blender_detected")] public bool BlenderDetected { get; set; }
    [JsonPropertyName("blender_path")] public string? BlenderPath { get; set; }
    [JsonPropertyName("blender_version")] public string? BlenderVersion { get; set; }
    [JsonPropertyName("extension_installed")] public bool ExtensionInstalled { get; set; }
    [JsonPropertyName("install_in_progress")] public bool InstallInProgress { get; set; }
}

internal sealed class AnimationDto
{
    [JsonPropertyName("enabled")] public bool Enabled { get; set; }
    [JsonPropertyName("playing")] public bool Playing { get; set; }
    [JsonPropertyName("fps")] public float Fps { get; set; } = 12f;
    [JsonPropertyName("current_frame")] public int CurrentFrame { get; set; }
    [JsonPropertyName("frame_count")] public int FrameCount { get; set; }
    [JsonPropertyName("onion_skin_enabled")] public bool OnionSkinEnabled { get; set; }
}

internal sealed class SplitPreviewDto
{
    [JsonPropertyName("mode")] public string Mode { get; set; } = "off";
    [JsonPropertyName("grayscale")] public bool Grayscale { get; set; }
    [JsonPropertyName("rev")] public ulong Rev { get; set; }
}

internal sealed class FloatingPanelRectDto
{
    [JsonPropertyName("x")] public float X { get; set; }
    [JsonPropertyName("y")] public float Y { get; set; }
    [JsonPropertyName("width")] public float Width { get; set; }
    [JsonPropertyName("height")] public float Height { get; set; }
}

internal sealed class PanelStateDto
{
    [JsonPropertyName("id")] public string Id { get; set; } = "";
    [JsonPropertyName("side")] public string Side { get; set; } = "left";
    [JsonPropertyName("collapsed")] public bool Collapsed { get; set; }
    [JsonPropertyName("floating")] public bool Floating { get; set; }
    [JsonPropertyName("hidden")] public bool Hidden { get; set; }
    [JsonPropertyName("floating_rect")] public FloatingPanelRectDto? FloatingRect { get; set; }
}

internal sealed class WorkspaceLayoutDto
{
    [JsonPropertyName("preset")] public string Preset { get; set; } = "sai2_classic";
    [JsonPropertyName("active_custom_workspace")] public string? ActiveCustomWorkspace { get; set; }
    [JsonPropertyName("custom_workspaces")] public List<string> CustomWorkspaces { get; set; } = [];
    [JsonPropertyName("tool_strip_side")] public string ToolStripSide { get; set; } = "left";
    [JsonPropertyName("show_tool_strip")] public bool ShowToolStrip { get; set; }
    [JsonPropertyName("show_left_dock")] public bool ShowLeftDock { get; set; } = true;
    [JsonPropertyName("show_right_dock")] public bool ShowRightDock { get; set; } = true;
    [JsonPropertyName("left_dock_width")] public float LeftDockWidth { get; set; } = 256f;
    [JsonPropertyName("left_outer_dock_width")] public float LeftOuterDockWidth { get; set; } = 192f;
    [JsonPropertyName("left_dual_columns")] public bool LeftDualColumns { get; set; }
    [JsonPropertyName("left_outer_panels")] public List<string> LeftOuterPanels { get; set; } = [];
    [JsonPropertyName("right_dock_width")] public float RightDockWidth { get; set; } = 268f;
    [JsonPropertyName("left_split_ratio")] public float LeftSplitRatio { get; set; } = 0.42f;
    [JsonPropertyName("right_split_ratio")] public float RightSplitRatio { get; set; } = 0.28f;
    [JsonPropertyName("brush_shelf_height")] public float BrushShelfHeight { get; set; } = 128f;
    [JsonPropertyName("panels")] public List<PanelStateDto> Panels { get; set; } = [];
}

internal sealed class PluginParamOptionDto
{
    [JsonPropertyName("value")] public string Value { get; set; } = "";
    [JsonPropertyName("label")] public string Label { get; set; } = "";
}

internal sealed class PluginParamDto
{
    [JsonPropertyName("id")] public string Id { get; set; } = "";
    [JsonPropertyName("label")] public string Label { get; set; } = "";
    [JsonPropertyName("description")] public string Description { get; set; } = "";
    [JsonPropertyName("kind")] public string Kind { get; set; } = "number";
    [JsonPropertyName("min")] public double? Min { get; set; }
    [JsonPropertyName("max")] public double? Max { get; set; }
    [JsonPropertyName("step")] public double? Step { get; set; }
    [JsonPropertyName("unit")] public string? Unit { get; set; }
    [JsonPropertyName("options")] public List<PluginParamOptionDto> Options { get; set; } = [];
    [JsonPropertyName("default_value")] public JsonElement? DefaultValue { get; set; }

    public double GetDefaultDouble(double fallback) =>
        DefaultValue is { ValueKind: JsonValueKind.Number } el && el.TryGetDouble(out double d)
            ? d
            : fallback;

    public int GetDefaultInt(int fallback)
    {
        if (DefaultValue is not { ValueKind: JsonValueKind.Number } el)
        {
            return fallback;
        }
        if (el.TryGetInt32(out int i))
        {
            return i;
        }
        return el.TryGetDouble(out double d) ? (int)Math.Round(d) : fallback;
    }

    public bool GetDefaultBool(bool fallback) => DefaultValue switch
    {
        { ValueKind: JsonValueKind.True } => true,
        { ValueKind: JsonValueKind.False } => false,
        _ => fallback,
    };

    public string GetDefaultString(string fallback) =>
        DefaultValue is { ValueKind: JsonValueKind.String } el && el.GetString() is { } s
            ? s
            : fallback;

    public double[] GetDefaultColorRgba()
    {
        if (DefaultValue is { ValueKind: JsonValueKind.Array } arr)
        {
            int len = arr.GetArrayLength();
            if (len is 3 or 4)
            {
                double[] rgba = [1.0, 1.0, 1.0, 1.0];
                bool valid = true;
                for (int i = 0; i < len; i++)
                {
                    if (!arr[i].TryGetDouble(out double c))
                    {
                        valid = false;
                        break;
                    }
                    rgba[i] = Math.Clamp(c, 0.0, 1.0);
                }
                if (valid)
                {
                    return rgba;
                }
            }
        }
        return [1.0, 1.0, 1.0, 1.0];
    }
}

internal sealed class PluginActionDto
{
    [JsonPropertyName("id")] public string Id { get; set; } = "";
    [JsonPropertyName("label")] public string Label { get; set; } = "";
    [JsonPropertyName("description")] public string Description { get; set; } = "";
    [JsonPropertyName("category")] public string? Category { get; set; }
    [JsonPropertyName("params")] public List<PluginParamDto> Params { get; set; } = [];
}

internal sealed class PluginDto
{
    [JsonPropertyName("id")] public string Id { get; set; } = "";
    [JsonPropertyName("name")] public string Name { get; set; } = "";
    [JsonPropertyName("version")] public string Version { get; set; } = "";
    [JsonPropertyName("author")] public string Author { get; set; } = "";
    [JsonPropertyName("description")] public string Description { get; set; } = "";
    [JsonPropertyName("capabilities")] public List<string> Capabilities { get; set; } = [];
    [JsonPropertyName("enabled")] public bool Enabled { get; set; }
    [JsonPropertyName("source")] public string Source { get; set; } = "builtin";
    [JsonPropertyName("install_path")] public string? InstallPath { get; set; }
    [JsonPropertyName("sha256")] public string? Sha256 { get; set; }
    [JsonPropertyName("theme_ids")] public List<string> ThemeIds { get; set; } = [];
    [JsonPropertyName("brush_count")] public int BrushCount { get; set; }
    [JsonPropertyName("texture_count")] public int TextureCount { get; set; }
    [JsonPropertyName("actions")] public List<PluginActionDto> Actions { get; set; } = [];
}

internal sealed class PluginLoadErrorDto
{
    [JsonPropertyName("path")] public string Path { get; set; } = "";
    [JsonPropertyName("message")] public string Message { get; set; } = "";
}

internal sealed class ComponentDto
{
    [JsonPropertyName("id")] public string Id { get; set; } = "";
    [JsonPropertyName("name")] public string Name { get; set; } = "";
    [JsonPropertyName("description")] public string Description { get; set; } = "";
    [JsonPropertyName("state")] public string State { get; set; } = "not_installed";
    [JsonPropertyName("version")] public string? Version { get; set; }
    [JsonPropertyName("previous_version")] public string? PreviousVersion { get; set; }
    [JsonPropertyName("can_rollback")] public bool CanRollback { get; set; }
    [JsonPropertyName("resolved_path")] public string? ResolvedPath { get; set; }
    [JsonPropertyName("managed")] public bool Managed { get; set; }
    [JsonPropertyName("sha256")] public string? Sha256 { get; set; }
    [JsonPropertyName("progress_bytes")] public ulong? ProgressBytes { get; set; }
    [JsonPropertyName("total_bytes")] public ulong? TotalBytes { get; set; }
    [JsonPropertyName("error")] public string? Error { get; set; }
}

internal sealed class ThemeItemDto
{
    [JsonPropertyName("id")] public string Id { get; set; } = "";
    [JsonPropertyName("name")] public string Name { get; set; } = "";
    [JsonPropertyName("is_dark")] public bool IsDark { get; set; }
}

internal sealed class UpdateDto
{
    [JsonPropertyName("current_version")] public string CurrentVersion { get; set; } = "";
    [JsonPropertyName("auto_check_updates")] public bool AutoCheckUpdates { get; set; }
    [JsonPropertyName("status")] public string Status { get; set; } = "idle";
    [JsonPropertyName("latest_version")] public string? LatestVersion { get; set; }
    [JsonPropertyName("tag")] public string? Tag { get; set; }
    [JsonPropertyName("published_at")] public string? PublishedAt { get; set; }
    [JsonPropertyName("release_url")] public string? ReleaseUrl { get; set; }
    [JsonPropertyName("asset_name")] public string? AssetName { get; set; }
    [JsonPropertyName("asset_size_label")] public string? AssetSizeLabel { get; set; }
    [JsonPropertyName("downloaded_bytes")] public ulong? DownloadedBytes { get; set; }
    [JsonPropertyName("download_total_bytes")] public ulong? DownloadTotalBytes { get; set; }
    [JsonPropertyName("installer_path")] public string? InstallerPath { get; set; }
    [JsonPropertyName("show_banner")] public bool ShowBanner { get; set; }
    [JsonPropertyName("error")] public string? Error { get; set; }
}

internal sealed class CustomTipItemDto
{
    [JsonPropertyName("id")] public string Id { get; set; } = "";
    [JsonPropertyName("name")] public string Name { get; set; } = "";
}

internal sealed class RulerHandleOverlayDto
{
    [JsonPropertyName("kind")] public string Kind { get; set; } = "";
    [JsonPropertyName("pos_screen")] public float[] PosScreen { get; set; } = [];
    [JsonPropertyName("label")] public string Label { get; set; } = "";
    [JsonPropertyName("hovered")] public bool Hovered { get; set; }
    [JsonPropertyName("active")] public bool Active { get; set; }
}

internal sealed class RulerLayerOverlayDto
{
    [JsonPropertyName("id")] public ulong Id { get; set; }
    [JsonPropertyName("visible")] public bool Visible { get; set; }
    [JsonPropertyName("is_active")] public bool IsActive { get; set; }
    [JsonPropertyName("is_focused")] public bool IsFocused { get; set; }
    [JsonPropertyName("locked")] public bool Locked { get; set; }
    [JsonPropertyName("kind")] public string Kind { get; set; } = "";
    [JsonPropertyName("angle_rad")] public float AngleRad { get; set; }
    [JsonPropertyName("grid_density")] public byte GridDensity { get; set; } = 8;
    [JsonPropertyName("origin_screen")] public float[] OriginScreen { get; set; } = [];
    [JsonPropertyName("radii_screen")] public float[] RadiiScreen { get; set; } = [];
    [JsonPropertyName("vp_a_screen")] public float[] VpAScreen { get; set; } = [];
    [JsonPropertyName("vp_b_screen")] public float[] VpBScreen { get; set; } = [];
    [JsonPropertyName("vp_c_screen")] public float[] VpCScreen { get; set; } = [];
    [JsonPropertyName("horizon_screen")] public List<float[]>? HorizonScreen { get; set; }
    [JsonPropertyName("rays_screen")] public List<float[]> RaysScreen { get; set; } = [];
    [JsonPropertyName("handles")] public List<RulerHandleOverlayDto> Handles { get; set; } = [];
    [JsonPropertyName("guide_color")] public float[] GuideColor { get; set; } = [];
    [JsonPropertyName("guide_opacity")] public float GuideOpacity { get; set; } = 0.8f;
}

internal sealed class TextEditOverlayDto
{
    [JsonPropertyName("layer_id")] public ulong LayerId { get; set; }
    [JsonPropertyName("box_corners_screen")] public List<float[]> BoxCornersScreen { get; set; } = [];
    [JsonPropertyName("rotate_knob_screen")] public float[] RotateKnobScreen { get; set; } = [];
    [JsonPropertyName("caret_screen")] public List<float[]> CaretScreen { get; set; } = [];
    [JsonPropertyName("selection_quads_screen")] public List<List<float[]>> SelectionQuadsScreen { get; set; } = [];
    [JsonPropertyName("preedit_quads_screen")] public List<List<float[]>> PreeditQuadsScreen { get; set; } = [];
    [JsonPropertyName("ime_rect_screen")] public float[] ImeRectScreen { get; set; } = [];
    [JsonPropertyName("has_preedit")] public bool HasPreedit { get; set; }
    [JsonPropertyName("has_selection")] public bool HasSelection { get; set; }
    [JsonPropertyName("selected_text")] public string? SelectedText { get; set; }
    [JsonPropertyName("text")] public string Text { get; set; } = "";
    [JsonPropertyName("font_family")] public string FontFamily { get; set; } = "";
    [JsonPropertyName("font_size")] public float FontSize { get; set; } = 48f;
    [JsonPropertyName("font_weight")] public ushort FontWeight { get; set; } = 400;
    [JsonPropertyName("italic")] public bool Italic { get; set; }
    [JsonPropertyName("align")] public string Align { get; set; } = "left";
    [JsonPropertyName("vertical")] public bool Vertical { get; set; }
    [JsonPropertyName("letter_spacing")] public float LetterSpacing { get; set; }
    [JsonPropertyName("line_height")] public float LineHeight { get; set; } = 1.25f;
    [JsonPropertyName("outline_width")] public float OutlineWidth { get; set; }
    [JsonPropertyName("rotation_deg")] public float RotationDeg { get; set; }
    [JsonPropertyName("flip_x")] public bool FlipX { get; set; }
    [JsonPropertyName("flip_y")] public bool FlipY { get; set; }
}

internal sealed class SelectionOverlayDto
{
    [JsonPropertyName("overlay_revision")] public ulong OverlayRevision { get; set; }
    [JsonPropertyName("has_selection")] public bool HasSelection { get; set; }
    [JsonPropertyName("selection_drag_active")] public bool SelectionDragActive { get; set; }
    [JsonPropertyName("selection_loops_screen")] public List<List<float[]>> SelectionLoopsScreen { get; set; } = [];
    [JsonPropertyName("active_rect_preview_screen")] public List<float[]>? ActiveRectPreviewScreen { get; set; }
    [JsonPropertyName("active_lasso_preview_screen")] public List<float[]> ActiveLassoPreviewScreen { get; set; } = [];
    [JsonPropertyName("active_selection_preview_closed")] public bool ActiveSelectionPreviewClosed { get; set; }
    [JsonPropertyName("active_lasso_fill_mode")] public bool ActiveLassoFillMode { get; set; }
    [JsonPropertyName("stabilizer_guide_screen")] public List<float[]>? StabilizerGuideScreen { get; set; }
}

internal sealed class PunchHoleSpecDto
{
    [JsonPropertyName("offset_top_mm")] public float OffsetTopMm { get; set; }
    [JsonPropertyName("diameter_mm")] public float DiameterMm { get; set; }
}

internal sealed class StandeeSlotSpecDto
{
    [JsonPropertyName("width_mm")] public float WidthMm { get; set; }
    [JsonPropertyName("height_mm")] public float HeightMm { get; set; }
}

internal sealed class PrintTemplateSpecDto
{
    [JsonPropertyName("schema")] public string Schema { get; set; } = "saier.print-template.v1";
    [JsonPropertyName("id")] public string Id { get; set; } = "custom_print";
    [JsonPropertyName("name_zh")] public string NameZh { get; set; } = "自定义制品";
    [JsonPropertyName("name_en")] public string NameEn { get; set; } = "Custom Print";
    [JsonPropertyName("note_zh")] public string NoteZh { get; set; } = "";
    [JsonPropertyName("note_en")] public string NoteEn { get; set; } = "";
    [JsonPropertyName("category")] public string Category { get; set; } = "badge";
    [JsonPropertyName("shape")] public string Shape { get; set; } = "rect";
    [JsonPropertyName("trim_width_mm")] public float TrimWidthMm { get; set; } = 58f;
    [JsonPropertyName("trim_height_mm")] public float TrimHeightMm { get; set; } = 58f;
    [JsonPropertyName("bleed_mm")] public float BleedMm { get; set; } = 6f;
    [JsonPropertyName("safe_margin_mm")] public float SafeMarginMm { get; set; } = 5f;
    [JsonPropertyName("safe_margin_bottom_mm")] public float? SafeMarginBottomMm { get; set; }
    [JsonPropertyName("corner_radius_mm")] public float CornerRadiusMm { get; set; }
    [JsonPropertyName("spine_width_mm")] public float? SpineWidthMm { get; set; }
    [JsonPropertyName("punch_hole_mm")] public PunchHoleSpecDto? PunchHoleMm { get; set; }
    [JsonPropertyName("standee_slot_mm")] public StandeeSlotSpecDto? StandeeSlotMm { get; set; }
    [JsonPropertyName("dpi")] public float Dpi { get; set; } = 350f;
    [JsonPropertyName("transparent_background")] public bool TransparentBackground { get; set; }
    [JsonPropertyName("recommended_soft_proof")] public string RecommendedSoftProof { get; set; } = "japan_color_2001_coated";
    [JsonPropertyName("visible")] public bool Visible { get; set; } = true;
    [JsonPropertyName("show_trim_mask")] public bool ShowTrimMask { get; set; }
    [JsonPropertyName("mask_opacity")] public float MaskOpacity { get; set; } = 0.42f;

    public float TotalWidthMm =>
        ((SpineWidthMm ?? 0f) > 0f ? (TrimWidthMm * 2f + SpineWidthMm!.Value) : TrimWidthMm) + BleedMm * 2f;

    public float TotalHeightMm => TrimHeightMm + BleedMm * 2f;

    public PrintTemplateSpecDto Clone() => new()
    {
        Schema = Schema,
        Id = Id,
        NameZh = NameZh,
        NameEn = NameEn,
        NoteZh = NoteZh,
        NoteEn = NoteEn,
        Category = Category,
        Shape = Shape,
        TrimWidthMm = TrimWidthMm,
        TrimHeightMm = TrimHeightMm,
        BleedMm = BleedMm,
        SafeMarginMm = SafeMarginMm,
        SafeMarginBottomMm = SafeMarginBottomMm,
        CornerRadiusMm = CornerRadiusMm,
        SpineWidthMm = SpineWidthMm,
        PunchHoleMm = PunchHoleMm is null ? null : new PunchHoleSpecDto { OffsetTopMm = PunchHoleMm.OffsetTopMm, DiameterMm = PunchHoleMm.DiameterMm },
        StandeeSlotMm = StandeeSlotMm is null ? null : new StandeeSlotSpecDto { WidthMm = StandeeSlotMm.WidthMm, HeightMm = StandeeSlotMm.HeightMm },
        Dpi = Dpi,
        TransparentBackground = TransparentBackground,
        RecommendedSoftProof = RecommendedSoftProof,
        Visible = Visible,
        ShowTrimMask = ShowTrimMask,
        MaskOpacity = MaskOpacity,
    };
}

internal sealed class PrintTemplatePresetDto
{
    [JsonPropertyName("spec")] public PrintTemplateSpecDto Spec { get; set; } = new();
    [JsonPropertyName("recommended_width_px")] public uint RecommendedWidthPx { get; set; } = 1024;
    [JsonPropertyName("recommended_height_px")] public uint RecommendedHeightPx { get; set; } = 1024;
}

internal sealed class PrintGuideOverlayPathDto
{
    [JsonPropertyName("role")] public string Role { get; set; } = "trim";
    [JsonPropertyName("closed")] public bool Closed { get; set; }
    [JsonPropertyName("points_screen")] public List<float[]> PointsScreen { get; set; } = [];
}

internal sealed class PrintTemplateOverlayDto
{
    [JsonPropertyName("visible")] public bool Visible { get; set; }
    [JsonPropertyName("show_trim_mask")] public bool ShowTrimMask { get; set; }
    [JsonPropertyName("mask_opacity")] public float MaskOpacity { get; set; } = 0.42f;
    [JsonPropertyName("canvas_quad_screen")] public List<float[]> CanvasQuadScreen { get; set; } = [];
    [JsonPropertyName("trim_mask_screen")] public List<float[]> TrimMaskScreen { get; set; } = [];
    [JsonPropertyName("guides")] public List<PrintGuideOverlayPathDto> Guides { get; set; } = [];
}
