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
    [JsonPropertyName("brush_scatter")] public float BrushScatter { get; set; }
    [JsonPropertyName("brush_size_jitter")] public float BrushSizeJitter { get; set; }
    [JsonPropertyName("brush_min_size")] public float BrushMinSize { get; set; }
    [JsonPropertyName("brush_texture")] public string BrushTexture { get; set; } = "none";
    [JsonPropertyName("brush_texture_strength")] public float BrushTextureStrength { get; set; }
    [JsonPropertyName("brush_blending")] public float BrushBlending { get; set; }
    [JsonPropertyName("brush_keep_opacity")] public bool BrushKeepOpacity { get; set; }
    [JsonPropertyName("brush_pigment_mix")] public float BrushPigmentMix { get; set; }
    [JsonPropertyName("brush_water_amount")] public float BrushWaterAmount { get; set; }
    [JsonPropertyName("brush_water_diffusion")] public float BrushWaterDiffusion { get; set; }
    [JsonPropertyName("brush_granulation")] public float BrushGranulation { get; set; }
    [JsonPropertyName("brush_backrun_strength")] public float BrushBackrunStrength { get; set; }
    [JsonPropertyName("brush_impasto_depth")] public float BrushImpastoDepth { get; set; }
    [JsonPropertyName("watercolor_dilution")] public float WatercolorDilution { get; set; }
    [JsonPropertyName("watercolor_wet_edge")] public float WatercolorWetEdge { get; set; }
    [JsonPropertyName("has_dryable_wet_media")] public bool HasDryableWetMedia { get; set; }
    [JsonPropertyName("active_builtin_preset_id")] public string? ActiveBuiltinPresetId { get; set; }
    [JsonPropertyName("active_custom_preset_id")] public string? ActiveCustomPresetId { get; set; }
    [JsonPropertyName("custom_presets")] public List<CustomBrushPresetDto> CustomPresets { get; set; } = [];
    [JsonPropertyName("custom_textures")] public List<CustomTextureItemDto> CustomTextures { get; set; } = [];
    [JsonPropertyName("active_custom_texture_id")] public string? ActiveCustomTextureId { get; set; }
    [JsonPropertyName("sai2_compact_brush_panel")] public bool Sai2CompactBrushPanel { get; set; }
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
    [JsonPropertyName("user_swatches")] public List<float[]> UserSwatches { get; set; } = [];
    [JsonPropertyName("color_wheel_style")] public string ColorWheelStyle { get; set; } = "sai2_square";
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
    [JsonPropertyName("cursor_doc_pos")] public float[]? CursorDocPos { get; set; }
    [JsonPropertyName("status_message")] public string StatusMessage { get; set; } = "";
    [JsonPropertyName("fps")] public double Fps { get; set; }

    [JsonPropertyName("can_undo")] public bool CanUndo { get; set; }
    [JsonPropertyName("can_redo")] public bool CanRedo { get; set; }
    [JsonPropertyName("has_clipboard")] public bool HasClipboard { get; set; }
    [JsonPropertyName("has_selection")] public bool HasSelection { get; set; }
    [JsonPropertyName("free_transform_active")] public bool FreeTransformActive { get; set; }
    [JsonPropertyName("transform_mode")] public string TransformMode { get; set; } = "scale";
    [JsonPropertyName("transform_summary")] public string? TransformSummary { get; set; }
    [JsonPropertyName("symmetry_mode")] public string SymmetryMode { get; set; } = "off";
    [JsonPropertyName("symmetry_radial_count")] public byte SymmetryRadialCount { get; set; } = 6;
    [JsonPropertyName("ruler_mode")] public string RulerMode { get; set; } = "off";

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
    [JsonPropertyName("update")] public UpdateDto Update { get; set; } = new();
}

internal sealed class LayerItemDto
{
    [JsonPropertyName("id")] public ulong Id { get; set; }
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
    [JsonPropertyName("is_group")] public bool IsGroup { get; set; }
    [JsonPropertyName("is_adjustment")] public bool IsAdjustment { get; set; }
    [JsonPropertyName("depth")] public int Depth { get; set; }
    [JsonPropertyName("has_mask")] public bool HasMask { get; set; }
    [JsonPropertyName("mask_enabled")] public bool MaskEnabled { get; set; }
    [JsonPropertyName("editing_mask")] public bool EditingMask { get; set; }
}

internal sealed class DocumentTabDto
{
    [JsonPropertyName("id")] public ulong Id { get; set; }
    [JsonPropertyName("index")] public int Index { get; set; }
    [JsonPropertyName("title")] public string Title { get; set; } = "";
    [JsonPropertyName("dirty")] public bool Dirty { get; set; }
    [JsonPropertyName("active")] public bool Active { get; set; }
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
    [JsonPropertyName("blender_version")] public string? BlenderVersion { get; set; }
    [JsonPropertyName("extension_installed")] public bool ExtensionInstalled { get; set; }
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
    [JsonPropertyName("show_left_dock")] public bool ShowLeftDock { get; set; } = true;
    [JsonPropertyName("show_right_dock")] public bool ShowRightDock { get; set; } = true;
    [JsonPropertyName("left_dock_width")] public float LeftDockWidth { get; set; } = 256f;
    [JsonPropertyName("right_dock_width")] public float RightDockWidth { get; set; } = 268f;
    [JsonPropertyName("left_split_ratio")] public float LeftSplitRatio { get; set; } = 0.42f;
    [JsonPropertyName("right_split_ratio")] public float RightSplitRatio { get; set; } = 0.28f;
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
    [JsonPropertyName("default_value")] public object? DefaultValue { get; set; }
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
    [JsonPropertyName("show_banner")] public bool ShowBanner { get; set; }
    [JsonPropertyName("error")] public string? Error { get; set; }
}
