using System.Text.Json;
using Microsoft.UI.Xaml.Controls;
using SaierWin.Interop;
using SaierWin.Models;

namespace SaierWin.Services;

/// <summary>
/// Owns the native <c>SaierStudioHandle</c>, DX12 <see cref="SwapChainPanel"/> lifecycle,
/// revision-gated snapshot synchronization, and typed command dispatch covering the full
/// <c>crates/saier-studio-ffi/src/protocol.rs</c> contract.
/// </summary>
internal sealed class StudioSession : IDisposable
{
    private nint _handle;
    private SwapChainPanelDpiProxy? _dpiProxy;
    private bool _surfaceAttached;
    private ulong _lastStateRevision;
    private ulong _lastViewportRevision;
    private ulong _lastOverlayRevision;
    private long _lastBackgroundPollTick;

    public bool IsSurfaceAttached => _surfaceAttached;
    public bool HasValidHandle => _handle != 0;
    public StudioSnapshot? LatestSnapshot { get; private set; }

    public event Action<StudioSnapshot>? StateChanged;
    public event Action<SaierViewportState>? ViewportChanged;
    public event Action<SelectionOverlayDto>? SelectionOverlayChanged;

    public StudioSession() => _handle = StudioFfi.saier_studio_create();

    public bool AttachSwapChainPanel(
        SwapChainPanel panel,
        uint pixelW,
        uint pixelH,
        float logicalW,
        float logicalH,
        float scaleX,
        float scaleY)
    {
        if (_surfaceAttached || _handle == 0 || logicalW < 2f || logicalH < 2f || pixelW == 0 || pixelH == 0)
        {
            return _surfaceAttached;
        }
        _surfaceAttached = StudioFfi.AttachSwapChainPanel(
            _handle,
            panel,
            pixelW,
            pixelH,
            logicalW,
            logicalH,
            scaleX,
            scaleY,
            out var proxy);
        if (_surfaceAttached)
        {
            _dpiProxy = proxy;
            _dpiProxy?.UpdateScale(scaleX, scaleY);
            StudioFfi.saier_studio_render_frame(_handle);
            SyncState(force: true);
        }
        return _surfaceAttached;
    }

    public void ResizeViewport(uint pixelW, uint pixelH, float logicalW, float logicalH, float scaleX, float scaleY)
    {
        if (_handle != 0 && _surfaceAttached && pixelW > 0 && pixelH > 0)
        {
            StudioFfi.saier_studio_resize_viewport(_handle, pixelW, pixelH, logicalW, logicalH);
            _dpiProxy?.UpdateScale(scaleX, scaleY);
        }
    }

    public void DetachSurface()
    {
        if (_handle != 0 && _surfaceAttached)
        {
            _dpiProxy?.ReleaseSwapChain();
            _dpiProxy = null;
            StudioFfi.saier_studio_detach_surface(_handle);
            _surfaceAttached = false;
        }
    }

    public void RenderTick()
    {
        if (_handle == 0 || !_surfaceAttached)
        {
            return;
        }
        long now = Environment.TickCount64;
        if (now - _lastBackgroundPollTick >= 100)
        {
            _lastBackgroundPollTick = now;
            StudioFfi.saier_studio_poll_background(_handle);
        }
        StudioFfi.saier_studio_render_frame(_handle);

        ulong stateRev = StudioFfi.saier_studio_get_state_revision(_handle);
        if (stateRev != _lastStateRevision)
        {
            SyncState(force: false);
        }
        else if (StudioFfi.saier_studio_get_viewport_state(_handle, out var vp) && vp.ViewportRevision != _lastViewportRevision)
        {
            _lastViewportRevision = vp.ViewportRevision;
            ViewportChanged?.Invoke(vp);
            if (vp.HasViewportOverlays)
            {
                SyncState(force: true);
            }
        }

        ulong ovRev = StudioFfi.saier_studio_get_selection_overlay_revision(_handle);
        if (ovRev != _lastOverlayRevision)
        {
            _lastOverlayRevision = ovRev;
            string? ovJson = StudioFfi.CopySelectionOverlayJson(_handle);
            if (!string.IsNullOrEmpty(ovJson))
            {
                var overlay = JsonSerializer.Deserialize<SelectionOverlayDto>(ovJson);
                if (overlay is not null)
                {
                    SelectionOverlayChanged?.Invoke(overlay);
                }
            }
        }
    }

    public float GetBrushCursorRadiusPx() =>
        _handle != 0 ? StudioFfi.saier_studio_get_brush_cursor_radius_px(_handle) : 6f;

    public void DrawStraightLineTo(float sx, float sy, float pressure, double timestampMs)
    {
        if (_handle == 0) return;
        StudioFfi.saier_studio_draw_straight_line_to(_handle, sx, sy, pressure, timestampMs);
        SyncState(force: false);
    }

    public bool RequestAutosaveIfDirty() =>
        _handle != 0 && StudioFfi.saier_studio_request_autosave_if_dirty(_handle);

    public void AutosaveIfDirty()
    {
        if (_handle != 0) StudioFfi.saier_studio_autosave_if_dirty(_handle);
    }

    public unsafe bool SampleColorAt(float sx, float sy, out float[] rgba)
    {
        rgba = new float[4];
        if (_handle == 0) return false;
        fixed (float* ptr = rgba)
        {
            if (!StudioFfi.saier_studio_sample_color_at(_handle, sx, sy, ptr))
            {
                return false;
            }
        }
        SyncState(force: false);
        return true;
    }

    public void SetEyedropperLoupe(bool active, float sx, float sy, float r, float g, float b, float a)
    {
        if (_handle == 0) return;
        StudioFfi.saier_studio_set_eyedropper_loupe(_handle, active, sx, sy, r, g, b, a);
        SyncState(force: false);
    }

    public bool HitTestRulerHandle(float sx, float sy) =>
        _handle != 0 && StudioFfi.saier_studio_hit_test_ruler_handle(_handle, sx, sy);

    public void SyncState(bool force)
    {
        if (_handle == 0) return;
        ulong rev = StudioFfi.saier_studio_get_state_revision(_handle);
        if (!force && rev == _lastStateRevision) return;
        string? json = StudioFfi.CopyStateJson(_handle);
        if (string.IsNullOrEmpty(json)) return;
        var snap = JsonSerializer.Deserialize<StudioSnapshot>(json);
        if (snap is null) return;
        _lastStateRevision = rev;
        LatestSnapshot = snap;
        StateChanged?.Invoke(snap);
    }

    // Bitmap helpers (BGRA8 ready for WriteableBitmap)
    public BgraImageBuffer? CopyNavigatorBgra() => _handle == 0 ? null : StudioFfi.CopyNavigatorBgra(_handle);
    public BgraImageBuffer? CopyLayerThumbnailBgra(ulong layerId) => _handle == 0 ? null : StudioFfi.CopyLayerThumbnailBgra(_handle, layerId);
    public BgraImageBuffer? CopyReferenceImageBgra() => _handle == 0 ? null : StudioFfi.CopyReferenceImageBgra(_handle);
    public BgraImageBuffer? CopySplitPreviewBgra() => _handle == 0 ? null : StudioFfi.CopySplitPreviewBgra(_handle);

    // Raw canvas input forwarding
    public void SetModifiers(bool shift, bool alt, bool ctrl, bool space)
    {
        if (_handle != 0) StudioFfi.saier_studio_set_modifiers(_handle, shift, alt, ctrl, false, space);
    }
    public void SetPenTilt(float xDeg, float yDeg)
    {
        if (_handle != 0) StudioFfi.saier_studio_set_pen_tilt(_handle, xDeg, yDeg);
    }
    public float MapPenPressure(float raw) => _handle == 0 ? raw : StudioFfi.saier_studio_map_pen_pressure(_handle, raw);
    public void PointerBegin(float sx, float sy, float pressure, double tsMs)
    {
        if (_handle != 0) StudioFfi.saier_studio_pointer_begin(_handle, sx, sy, pressure, tsMs);
    }
    public void PointerMove(float sx, float sy, float pressure, double tsMs)
    {
        if (_handle != 0) StudioFfi.saier_studio_pointer_move(_handle, sx, sy, pressure, tsMs);
    }
    public void PointerEnd()
    {
        if (_handle != 0) StudioFfi.saier_studio_pointer_end(_handle);
    }
    public void PointerHover(float sx, float sy)
    {
        if (_handle != 0) StudioFfi.saier_studio_pointer_hover(_handle, sx, sy);
    }
    public void PointerLeave()
    {
        if (_handle != 0) StudioFfi.saier_studio_pointer_leave(_handle);
    }
    public void PanBy(float dx, float dy)
    {
        if (_handle != 0) StudioFfi.saier_studio_pan_by(_handle, dx, dy);
    }
    public void ZoomAt(float sx, float sy, float factor)
    {
        if (_handle != 0) StudioFfi.saier_studio_zoom_at(_handle, sx, sy, factor);
    }
    public void RotateByRad(float rad)
    {
        if (_handle != 0) StudioFfi.saier_studio_rotate_by(_handle, rad);
    }
    public void CenterCanvas()
    {
        if (_handle != 0) StudioFfi.saier_studio_center_canvas(_handle);
    }

    // Files, Tabs, Recovery & Recent Artworks
    public void NewCanvas(uint width, uint height) => Send(new { type = "new_canvas", width, height });
    public void NewDocumentTab(uint width, uint height) => Send(new { type = "new_document_tab", width, height });
    public void SwitchDocumentTab(int index) => Send(new { type = "switch_document_tab", index });
    public void CloseDocumentTab(int index) => Send(new { type = "close_document_tab", index });
    public void OpenProject(string path) => Send(new { type = "load_project_from", path });
    public void OpenExternalFile(string path) => Send(new { type = "open_external_file", path });
    public void DropFile(string path) => Send(new { type = "drop_file", path });
    public bool SaveProject(ulong? tabId = null, ulong? expectedGeneration = null) =>
        Send(new { type = "save_project", tab_id = tabId, expected_generation = expectedGeneration });
    public bool SaveProjectAs(string path, ulong? tabId = null, ulong? expectedGeneration = null) =>
        Send(new { type = "save_project_as", path, tab_id = tabId, expected_generation = expectedGeneration });
    public void ImportImageAsLayer(string path) => Send(new { type = "import_image_as_layer", path });
    public void ExportPng(string path) => Send(new { type = "export_png_to", path });
    public void ExportPsd(string path) => Send(new { type = "export_psd_to", path });
    public void ExportTimelapseMp4(string path) => Send(new { type = "export_timelapse_mp4_to", path, target_secs = (uint?)null });
    public void ExportTrajectoryMp4(string path) => Send(new { type = "export_trajectory_mp4_to", path });
    public void ExportTrajectoryJson(string path) => Send(new { type = "export_trajectory_json_to", path });
    public void ImportTrajectoryJsonForReplay(string path) => Send(new { type = "import_trajectory_json_for_replay", path });
    public void ImportTrajectoryJsonRedraw(string path) => Send(new { type = "import_trajectory_json_redraw", path });
    public void RestoreAutosave() => Send(new { type = "restore_autosave" });
    public void RestoreRecoveryItem(string id) => Send(new { type = "restore_recovery_item", id });
    public void DiscardRecoveryItem(string id) => Send(new { type = "discard_recovery_item", id });
    public void PruneMissingRecentArtworks() => Send(new { type = "prune_missing_recent_artworks" });
    public void ClearRecentArtworks() => Send(new { type = "clear_recent_artworks" });
    public void RelocateRecentArtwork(string oldPath, string newPath) =>
        Send(new { type = "relocate_recent_artwork", old_path = oldPath, new_path = newPath });
    public void ResolveConflictSaveCopy() => Send(new { type = "resolve_conflict_save_copy" });
    public void ResolveConflictReload() => Send(new { type = "resolve_conflict_reload" });
    public void ResolveConflictOverwrite() => Send(new { type = "resolve_conflict_overwrite" });
    public void DismissExternalConflict() => Send(new { type = "dismiss_external_conflict" });

    // Edit, Selection, Transform & Canvas
    public void Undo() => Send(new { type = "undo" });
    public void Redo() => Send(new { type = "redo" });
    public void CutSelection() => Send(new { type = "cut_selection" });
    public void CopySelection() => Send(new { type = "copy_selection" });
    public void PasteClipboard() => Send(new { type = "paste_clipboard" });
    public void ClearActiveLayerOrSelection() => Send(new { type = "clear_active_layer_or_selection" });
    public void SelectAll() => Send(new { type = "select_all" });
    public void Deselect() => Send(new { type = "deselect" });
    public void InvertSelection() => Send(new { type = "invert_selection" });
    public void ExpandSelection(uint px) => Send(new { type = "expand_selection", px });
    public void ContractSelection(uint px) => Send(new { type = "contract_selection", px });
    public void FeatherSelection(uint px) => Send(new { type = "feather_selection", px });
    public void FillSelection() => Send(new { type = "fill_selection" });
    public void StrokeSelection(float widthPx) => Send(new { type = "stroke_selection", width_px = widthPx });
    public void CropToSelection() => Send(new { type = "crop_to_selection" });
    public void SelectLayerOpacity(ulong id) => Send(new { type = "select_layer_opacity", id });
    public void BeginFreeTransform() => Send(new { type = "begin_free_transform" });
    public void CommitFreeTransform() => Send(new { type = "commit_free_transform" });
    public void CancelFreeTransform() => Send(new { type = "cancel_free_transform" });
    public void SetTransformMode(string mode) => Send(new { type = "set_transform_mode", mode });
    public void FlipTransformHorizontal() => Send(new { type = "flip_transform_horizontal" });
    public void FlipTransformVertical() => Send(new { type = "flip_transform_vertical" });
    public void TransformRotateByDeg(float deg) => Send(new { type = "transform_rotate_by_deg", deg });
    public void FlipCanvasDocumentHorizontal() => Send(new { type = "flip_canvas_document_horizontal" });
    public void FlipCanvasDocumentVertical() => Send(new { type = "flip_canvas_document_vertical" });
    public void RotateCanvasDocument90Cw() => Send(new { type = "rotate_canvas_document_90_cw" });
    public void ResizeCanvas(uint width, uint height, bool anchorCenter) =>
        Send(new { type = "resize_canvas", width, height, anchor_center = anchorCenter });
    public void SetCanvasDpi(float dpi) => Send(new { type = "set_canvas_dpi", dpi });

    // Tool, Brush, Dynamics, Presets & Input
    public void SelectTool(string tool) => Send(new { type = "select_tool", tool });
    public void SelectBuiltinBrushPreset(string id) => Send(new { type = "select_builtin_brush_preset", id });
    public void SaveCustomBrushPreset() => Send(new { type = "save_custom_brush_preset" });
    public void SelectCustomBrushPreset(string id) => Send(new { type = "select_custom_brush_preset", id });
    public void DeleteCustomBrushPreset(string id) => Send(new { type = "delete_custom_brush_preset", id });
    public void DuplicateCustomBrushPreset(string id) => Send(new { type = "duplicate_custom_brush_preset", id });
    public void RenameCustomBrushPreset(string id, string name) => Send(new { type = "rename_custom_brush_preset", id, name });
    public void SetCustomBrushPresetGroup(string id, string? group) => Send(new { type = "set_custom_brush_preset_group", id, group });
    public void ReorderCustomBrushPreset(string id, int delta) => Send(new { type = "reorder_custom_brush_preset", id, delta });
    public void SetBrushShelfHeight(float height) => Send(new { type = "set_brush_shelf_height", height });
    public void MoveBrushShelfSlot(string tab, int fromSlot, int toSlot) =>
        Send(new { type = "move_brush_shelf_slot", tab, from_slot = fromSlot, to_slot = toSlot });
    public void InsertBrushShelfBlankSlot(string tab, int slot) =>
        Send(new { type = "insert_brush_shelf_blank_slot", tab, slot });
    public void RemoveBrushShelfBlankSlot(string tab, int slot) =>
        Send(new { type = "remove_brush_shelf_blank_slot", tab, slot });
    public void CompactBrushShelfTab(string tab) => Send(new { type = "compact_brush_shelf_tab", tab });
    public void ResetBrushShelfTab(string tab) => Send(new { type = "reset_brush_shelf_tab", tab });
    public void SaveCustomBrushPresetAtSlot(int slot, string? tab = null)
    {
        if (tab is not null)
            Send(new { type = "save_custom_brush_preset_at_slot", slot, tab });
        else
            Send(new { type = "save_custom_brush_preset_at_slot", slot });
    }
    public void CreateBrushShelfTab(string name) => Send(new { type = "create_brush_shelf_tab", name });
    public void RenameBrushShelfTab(string tab, string name) => Send(new { type = "rename_brush_shelf_tab", tab, name });
    public void DeleteBrushShelfTab(string tab) => Send(new { type = "delete_brush_shelf_tab", tab });
    public void ReorderBrushShelfTab(string tab, int delta) => Send(new { type = "reorder_brush_shelf_tab", tab, delta });
    public void ResetAllBrushShelfTabs() => Send(new { type = "reset_all_brush_shelf_tabs" });
    public void AddBrushToShelfTab(string tab, string brushRef, int? slot = null)
    {
        if (slot.HasValue)
            Send(new { type = "add_brush_to_shelf_tab", tab, brush_ref = brushRef, slot = slot.Value });
        else
            Send(new { type = "add_brush_to_shelf_tab", tab, brush_ref = brushRef });
    }
    public void RemoveBrushFromShelfTab(string tab, int slot) =>
        Send(new { type = "remove_brush_from_shelf_tab", tab, slot });
    public void SelectCustomBrushTexture(string? id) => Send(new { type = "select_custom_brush_texture", id });
    public void SetSai2CompactBrushPanel(bool enabled) => Send(new { type = "set_sai2_compact_brush_panel", enabled });
    public void SetLassoFillFeather(float px) => Send(new { type = "set_lasso_fill_feather", px });
    public void ResetActiveBrushToDefault() => Send(new { type = "reset_active_brush_to_default" });
    public void ExportBrushPackageToPath(string path) => Send(new { type = "export_brush_package_to_path", path });
    public void ImportBrushPackageFromPath(string path) => Send(new { type = "import_brush_package_from_path", path });
    public void SetBrushRadius(float value) => Send(new { type = "set_brush_radius", value });
    public void SetBrushOpacity(float value) => Send(new { type = "set_brush_opacity", value });
    public void SetBrushHardness(float value) => Send(new { type = "set_brush_hardness", value });
    public void SetBrushRoundness(float value) => Send(new { type = "set_brush_roundness", value });
    public void SetBrushRotation(float value) => Send(new { type = "set_brush_rotation", value });
    public void SetBrushAngleFollow(bool enabled) => Send(new { type = "set_brush_angle_follow", enabled });
    public void SetBrushScatter(float value) => Send(new { type = "set_brush_scatter", value });
    public void SetBrushSizeJitter(float value) => Send(new { type = "set_brush_size_jitter", value });
    public void SetBrushAngleJitter(float value) => Send(new { type = "set_brush_angle_jitter", value });
    public void SetBrushMinSize(float value) => Send(new { type = "set_brush_min_size", value });
    public void SetBrushMinDensity(float value) => Send(new { type = "set_brush_min_density", value });
    public void SetBrushTexture(string texture) => Send(new { type = "set_brush_texture", texture });
    public void SetBrushTextureStrength(float value) => Send(new { type = "set_brush_texture_strength", value });
    public void SetBrushBlending(float value) => Send(new { type = "set_brush_blending", value });
    public void SetBrushKeepOpacity(bool enabled) => Send(new { type = "set_brush_keep_opacity", enabled });
    public void SetBrushPigmentMix(float value) => Send(new { type = "set_brush_pigment_mix", value });
    public void SetBrushColorMixSpace(string value) => Send(new { type = "set_brush_color_mix_space", value });
    public void SetBrushWaterAmount(float value) => Send(new { type = "set_brush_water_amount", value });
    public void SetBrushWaterDiffusion(float value) => Send(new { type = "set_brush_water_diffusion", value });
    public void SetBrushGranulation(float value) => Send(new { type = "set_brush_granulation", value });
    public void SetBrushBackrunStrength(float value) => Send(new { type = "set_brush_backrun_strength", value });
    public void SetBrushImpastoDepth(float value) => Send(new { type = "set_brush_impasto_depth", value });
    public void SetBrushImpastoGloss(float value) => Send(new { type = "set_brush_impasto_gloss", value });
    public void SetBrushHueJitter(float value) => Send(new { type = "set_brush_hue_jitter", value });
    public void SetBrushSaturationJitter(float value) => Send(new { type = "set_brush_saturation_jitter", value });
    public void SetBrushLightnessJitter(float value) => Send(new { type = "set_brush_lightness_jitter", value });
    public void SetBrushFgBgJitter(float value) => Send(new { type = "set_brush_fg_bg_jitter", value });
    public void SetBrushColorPressureShift(float value) => Send(new { type = "set_brush_color_pressure_shift", value });
    public void SetBrushColorVelocityShift(float value) => Send(new { type = "set_brush_color_velocity_shift", value });
    public void SetBrushDualTipId(string? id) => Send(new { type = "set_brush_dual_tip_id", id });
    public void SetBrushDualTipScale(float value) => Send(new { type = "set_brush_dual_tip_scale", value });
    public void SetBrushDualTipScatter(float value) => Send(new { type = "set_brush_dual_tip_scatter", value });
    public void SetBrushDualTipRotation(float value) => Send(new { type = "set_brush_dual_tip_rotation", value });
    public void SetBrushDualTipStrength(float value) => Send(new { type = "set_brush_dual_tip_strength", value });
    public void SetBrushDualTipBlend(string blend) => Send(new { type = "set_brush_dual_tip_blend", blend });
    public void SetBrushTiltSize(float value) => Send(new { type = "set_brush_tilt_size", value });
    public void SetBrushTiltRoundness(float value) => Send(new { type = "set_brush_tilt_roundness", value });
    public void SetBrushTiltAngleFollow(float value) => Send(new { type = "set_brush_tilt_angle_follow", value });
    public void SetBrushTiltScatter(float value) => Send(new { type = "set_brush_tilt_scatter", value });
    public void SetBrushTiltTextureDensity(float value) => Send(new { type = "set_brush_tilt_texture_density", value });
    public void SetImpastoLighting(bool enabled, float azimuthDeg, float elevationDeg, float strength, float specular) =>
        Send(new
        {
            type = "set_impasto_lighting",
            enabled,
            azimuth_deg = azimuthDeg,
            elevation_deg = elevationDeg,
            strength,
            specular,
        });
    public void SetFillTolerance(float tolerance) => Send(new { type = "set_fill_tolerance", tolerance });
    public void SetFillCloseGap(uint px) => Send(new { type = "set_fill_close_gap", px });
    public void SetFillExpand(int px) => Send(new { type = "set_fill_expand", px });
    public void SetFillSampleMode(string mode) => Send(new { type = "set_fill_sample_mode", mode });
    public void SetWandTolerance(float tolerance) => Send(new { type = "set_wand_tolerance", tolerance });
    public void SetWandCloseGap(uint px) => Send(new { type = "set_wand_close_gap", px });
    public void SetWandContiguous(bool contiguous) => Send(new { type = "set_wand_contiguous", contiguous });
    public void SetWandSampleMode(string mode) => Send(new { type = "set_wand_sample_mode", mode });
    public void SetLiquifyMode(string mode) => Send(new { type = "set_liquify_mode", mode });
    public void SetLiquifyStrength(float strength) => Send(new { type = "set_liquify_strength", strength });
    public void SetGradientRadial(bool radial) => Send(new { type = "set_gradient_radial", radial });
    public void SetGradientToTransparent(bool toTransparent) => Send(new { type = "set_gradient_to_transparent", to_transparent = toTransparent });
    public void SetTransformMeshGrid(int cols, int rows) => Send(new { type = "set_transform_mesh_grid", cols, rows });
    public void CommitActiveVectorCurve() => Send(new { type = "commit_active_vector_curve" });
    public void CancelActiveVectorCurve() => Send(new { type = "cancel_active_vector_curve" });
    public void SetWatercolorDilution(float value) => Send(new { type = "set_watercolor_dilution", value });
    public void SetWatercolorWetEdge(float value) => Send(new { type = "set_watercolor_wet_edge", value });
    public void DryActiveLayer() => Send(new { type = "dry_active_layer" });
    public void DryAllLayers() => Send(new { type = "dry_all_layers" });
    public void SetStabilizerLevel(byte level) => Send(new { type = "set_stabilizer_level", level });
    public void SetPressureAffectsSize(bool enabled) => Send(new { type = "set_pressure_affects_size", enabled });
    public void SetPressureAffectsOpacity(bool enabled) => Send(new { type = "set_pressure_affects_opacity", enabled });
    public void ApplyPressureCurvePreset(string preset) => Send(new { type = "apply_pressure_curve_preset", preset });
    public void SetKeymapPreset(string preset) => Send(new { type = "set_keymap_preset", preset });
    public void SetStylusBackend(string backend) => Send(new { type = "set_stylus_backend", backend });

    // Color & Color Management
    public void SetColor(float r, float g, float b, float a = 1f) => Send(new { type = "set_color", rgba = new[] { r, g, b, a } });
    public void SetSecondaryColor(float r, float g, float b, float a = 1f) => Send(new { type = "set_secondary_color", rgba = new[] { r, g, b, a } });
    public void SetColorWheelStyle(string style) => Send(new { type = "set_color_wheel_style", style });
    public void SwapColors() => Send(new { type = "swap_colors" });
    public void ToggleTransparentColor() => Send(new { type = "toggle_transparent_color" });
    public void AddUserSwatch(float[] rgba) => Send(new { type = "add_user_swatch", rgba });
    public void RemoveUserSwatch(int index) => Send(new { type = "remove_user_swatch", index });
    public void SetDocumentColorGamut(string gamut, bool convertPixels) =>
        Send(new { type = "set_document_color_gamut", gamut, convert_pixels = convertPixels });
    public void SetSoftProofProfile(string profile) => Send(new { type = "set_soft_proof_profile", profile });
    public void ToggleSoftProof() => Send(new { type = "toggle_soft_proof" });
    public void ToggleGamutWarning() => Send(new { type = "toggle_gamut_warning" });
    public void ToggleSimulatePaperWhite() => Send(new { type = "toggle_simulate_paper_white" });
    public void SetProofRenderingIntent(string intent) => Send(new { type = "set_proof_rendering_intent", intent });

    // Layers & Masks
    public void AddRasterLayer() => Send(new { type = "add_raster_layer" });
    public void AddVectorLayer() => Send(new { type = "add_vector_layer" });
    public void AddGroupLayer() => Send(new { type = "add_group_layer" });
    public void AddAdjustmentLayer(string kind) => Send(new { type = "add_adjustment_layer", kind });
    public void AddTextLayer(string text, float fontSize = 48f) => Send(new { type = "add_text_layer", text, font_size = fontSize });
    public void AddRulerLayer(string kind) => Send(new { type = "add_ruler_layer", kind });
    public void SelectLayer(ulong id) => Send(new { type = "select_layer", id });
    public void SelectLayerMulti(ulong id, bool additive, bool range) =>
        Send(new { type = "select_layer_multi", id, additive, range });
    public void ToggleGroupCollapsed(ulong id) => Send(new { type = "toggle_group_collapsed", id });
    public void DeleteLayer(ulong id) => Send(new { type = "delete_layer", id });
    public void DuplicateLayer(ulong id) => Send(new { type = "duplicate_layer", id });
    public void ClearLayer(ulong id) => Send(new { type = "clear_layer", id });
    public void MergeLayerDown(ulong id) => Send(new { type = "merge_layer_down", id });
    public void MoveLayerUp(ulong id) => Send(new { type = "move_layer_up", id });
    public void MoveLayerDown(ulong id) => Send(new { type = "move_layer_down", id });
    public void RenameLayer(ulong id, string name) => Send(new { type = "rename_layer", id, name });
    public void SetLayerVisible(ulong id, bool visible) => Send(new { type = "set_layer_visible", id, visible });
    public void SetLayerOpacity(ulong id, float opacity) => Send(new { type = "set_layer_opacity", id, opacity });
    public void SetLayerBlendMode(ulong id, string blendMode) => Send(new { type = "set_layer_blend_mode", id, blend_mode = blendMode });
    public void SetLayerLockAlpha(ulong id, bool locked) => Send(new { type = "set_layer_lock_alpha", id, locked });
    public void SetLayerClipping(ulong id, bool clipping) => Send(new { type = "set_layer_clipping", id, clipping });
    public void SetLayerLocked(ulong id, bool locked) => Send(new { type = "set_layer_locked", id, locked });
    public void SetLayerSelectionSource(ulong id, bool selectionSource) =>
        Send(new { type = "set_layer_selection_source", id, selection_source = selectionSource });
    public void ReorderLayer(ulong draggedId, ulong targetId, bool placeAbove) =>
        Send(new { type = "reorder_layer", dragged_id = draggedId, target_id = targetId, place_above = placeAbove });
    public void MoveLayerIntoGroup(ulong layerId, ulong groupId) =>
        Send(new { type = "move_layer_into_group", layer_id = layerId, group_id = groupId });
    public void MoveLayerOutOfGroup(ulong id) =>
        Send(new { type = "move_layer_out_of_group", id });
    public void FocusRulerLayer(ulong id) => Send(new { type = "focus_ruler_layer", id });
    public void BeginTextEdit(ulong id) => Send(new { type = "begin_text_edit", id });
    public void CommitTextEdit() => Send(new { type = "commit_text_edit" });
    public void CancelTextEdit() => Send(new { type = "cancel_text_edit" });
    public void TextEditInsert(string text) => Send(new { type = "text_edit_insert", text });
    public void TextEditPreedit(string text, int start = 0, int length = 0) =>
        Send(new { type = "text_edit_preedit", text, start, length });
    public void TextEditKey(string key, bool extend = false) =>
        Send(new { type = "text_edit_key", key, extend });
    public void UpdateActiveTextEditSpec(
        string? fontFamily = null,
        float? fontSize = null,
        ushort? fontWeight = null,
        bool? italic = null,
        string? align = null,
        bool? vertical = null,
        float? letterSpacing = null,
        float? lineHeight = null,
        float? outlineWidth = null,
        float? rotationDeg = null,
        bool? flipX = null,
        bool? flipY = null) =>
        Send(new
        {
            type = "update_active_text_edit_spec",
            font_family = fontFamily,
            font_size = fontSize,
            font_weight = fontWeight,
            italic,
            align,
            vertical,
            letter_spacing = letterSpacing,
            line_height = lineHeight,
            outline_width = outlineWidth,
            rotation_deg = rotationDeg,
            flip_x = flipX,
            flip_y = flipY,
        });
    public void AddLayerMask(ulong id) => Send(new { type = "add_layer_mask", id });
    public void DeleteLayerMask(ulong id) => Send(new { type = "delete_layer_mask", id });
    public void ToggleLayerMaskEnabled(ulong id) => Send(new { type = "toggle_layer_mask_enabled", id });
    public void ToggleEditLayerMask(ulong id) => Send(new { type = "toggle_edit_layer_mask", id });
    public void RasterizeVectorLayer(ulong id) => Send(new { type = "rasterize_vector_layer", id });
    public void RasterizeTextLayer(ulong id) => Send(new { type = "rasterize_text_layer", id });

    // Filters (preview + apply + clear)
    public void PreviewHueSaturation(float hueDeg, float satDelta, float lightDelta) =>
        Send(new { type = "preview_hue_saturation", hue_deg = hueDeg, sat_delta = satDelta, light_delta = lightDelta });
    public void ApplyHueSaturation(float hueDeg, float satDelta, float lightDelta) =>
        Send(new { type = "apply_hue_saturation", hue_deg = hueDeg, sat_delta = satDelta, light_delta = lightDelta });
    public void PreviewBrightnessContrast(float brightness, float contrast) =>
        Send(new { type = "preview_brightness_contrast", brightness, contrast });
    public void ApplyBrightnessContrast(float brightness, float contrast) =>
        Send(new { type = "apply_brightness_contrast", brightness, contrast });
    public void PreviewGaussianBlur(float radius) => Send(new { type = "preview_gaussian_blur", radius });
    public void ApplyGaussianBlur(float radius) => Send(new { type = "apply_gaussian_blur", radius });
    public void PreviewLevels(float black, float gamma, float white) =>
        Send(new { type = "preview_levels", black, gamma, white });
    public void ApplyLevels(float black, float gamma, float white) =>
        Send(new { type = "apply_levels", black, gamma, white });
    public void PreviewOutlineStroke(float widthPx, float[] color) =>
        Send(new { type = "preview_outline_stroke", width_px = widthPx, color });
    public void ApplyOutlineStroke(float widthPx, float[] color) =>
        Send(new { type = "apply_outline_stroke", width_px = widthPx, color });
    public void PreviewDropShadow(float offsetX, float offsetY, float blurRadius, float[] color) =>
        Send(new { type = "preview_drop_shadow", offset_x = offsetX, offset_y = offsetY, blur_radius = blurRadius, color });
    public void ApplyDropShadow(float offsetX, float offsetY, float blurRadius, float[] color) =>
        Send(new { type = "apply_drop_shadow", offset_x = offsetX, offset_y = offsetY, blur_radius = blurRadius, color });
    public void PreviewFilmGrain(float amount, bool monochrome, uint seed = 42) =>
        Send(new { type = "preview_film_grain", amount, monochrome, seed });
    public void ApplyFilmGrain(float amount, bool monochrome, uint seed = 42) =>
        Send(new { type = "apply_film_grain", amount, monochrome, seed });
    public void PreviewChromaticAberration(float shiftPx, bool radial) =>
        Send(new { type = "preview_chromatic_aberration", shift_px = shiftPx, radial });
    public void ApplyChromaticAberration(float shiftPx, bool radial) =>
        Send(new { type = "apply_chromatic_aberration", shift_px = shiftPx, radial });
    public void PreviewHalftoneDots(float cellSize, float contrast, float angleDeg) =>
        Send(new { type = "preview_halftone_dots", cell_size = cellSize, contrast, angle_deg = angleDeg });
    public void ApplyHalftoneDots(float cellSize, float contrast, float angleDeg) =>
        Send(new { type = "apply_halftone_dots", cell_size = cellSize, contrast, angle_deg = angleDeg });
    public void ApplyInvertColors() => Send(new { type = "apply_invert_colors" });
    public void ApplyPosterGradientMapPreset(string preset) => Send(new { type = "apply_poster_gradient_map_preset", preset });
    public void ClearFilterPreview() => Send(new { type = "clear_filter_preview" });

    // View, Guides, Split Preview, Reference, Timelapse & Animation
    public void ResetView() => Send(new { type = "reset_view" });
    public void ZoomBy(float factor) => Send(new { type = "zoom_by", factor });
    public void PanToDocPoint(float x, float y) => Send(new { type = "pan_to_doc_point", x, y });
    public void ResetRotation() => Send(new { type = "reset_rotation" });
    public void RotateViewByDeg(float deg) => Send(new { type = "rotate_by_deg", deg });
    public void ZoomActualPixels() => Send(new { type = "zoom_actual_pixels" });
    public void ToggleFlipHorizontal() => Send(new { type = "toggle_flip_horizontal" });
    public void ToggleGrid() => Send(new { type = "toggle_grid" });
    public void ToggleTheme() => Send(new { type = "toggle_theme" });
    public void SetSymmetryMode(string mode) => Send(new { type = "set_symmetry_mode", mode });
    public void SetRulerMode(string mode) => Send(new { type = "set_ruler_mode", mode });
    public void SetSplitViewMode(string mode) => Send(new { type = "set_split_view_mode", mode });
    public void ToggleSplitGrayscale() => Send(new { type = "toggle_split_grayscale" });
    public void ToggleReferenceWindow() => Send(new { type = "toggle_reference_window" });
    public void LoadReferenceImage(string path) => Send(new { type = "load_reference_image", path });
    public void ClearReferenceImage() => Send(new { type = "clear_reference_image" });
    public void ToggleReferenceFlipH() => Send(new { type = "toggle_reference_flip_h" });
    public void ToggleReferenceGrayscale() => Send(new { type = "toggle_reference_grayscale" });
    public void ToggleTimelapseRecording() => Send(new { type = "toggle_timelapse_recording" });
    public void ClearTimelapseRecording() => Send(new { type = "clear_timelapse_recording" });
    public void ToggleReplayMode() => Send(new { type = "toggle_replay_mode" });
    public void ToggleReplayPlaying() => Send(new { type = "toggle_replay_playing" });
    public void SetReplayProgress(float progress) => Send(new { type = "set_replay_progress", progress });
    public void SetReplaySource(string source) => Send(new { type = "set_replay_source", source });
    public void ToggleAnimationTimeline() => Send(new { type = "toggle_animation_timeline" });
    public void AddAnimationFrame() => Send(new { type = "add_animation_frame" });
    public void DuplicateAnimationFrame() => Send(new { type = "duplicate_animation_frame" });
    public void DeleteAnimationFrame() => Send(new { type = "delete_animation_frame" });
    public void SelectAnimationFrame(int index) => Send(new { type = "select_animation_frame", index });
    public void ToggleAnimationPlayback() => Send(new { type = "toggle_animation_playback" });
    public void SetAnimationFps(float fps) => Send(new { type = "set_animation_fps", fps });
    public void ToggleOnionSkin() => Send(new { type = "toggle_onion_skin" });

    // AI Cleanup, Blender Bridge, Workspace, Plugins & Updates
    public void SetAiAssistEnabled(bool enabled) => Send(new { type = "set_ai_assist_enabled", enabled });
    public void SetAiCleanupProvider(string provider) => Send(new { type = "set_ai_cleanup_provider", provider });
    public void SetAiGeminiModel(string model) => Send(new { type = "set_ai_gemini_model", model });
    public void SetAiLineStyle(string style) => Send(new { type = "set_ai_line_style", style });
    public void AcknowledgeAiPrivacy() => Send(new { type = "acknowledge_ai_privacy" });
    public void SaveGeminiApiKey(string apiKey) => Send(new { type = "save_gemini_api_key", api_key = apiKey });
    public void DeleteGeminiApiKey() => Send(new { type = "delete_gemini_api_key" });
    public void StartAiLineartCleanup(string prompt) => Send(new { type = "start_ai_lineart_cleanup", prompt });
    public void CancelAiLineartCleanup() => Send(new { type = "cancel_ai_lineart_cleanup" });
    public void ProposalSetOpacity(float value) => Send(new { type = "proposal_set_opacity", value });
    public void ProposalSetSplitMode(bool enabled) => Send(new { type = "proposal_set_split_mode", enabled });
    public void ProposalAccept() => Send(new { type = "proposal_accept" });
    public void ProposalFork() => Send(new { type = "proposal_fork" });
    public void ProposalReject() => Send(new { type = "proposal_reject" });
    public void VectorizeActiveLayer() => Send(new { type = "vectorize_active_layer" });
    public void ToggleBridgeServer() => Send(new { type = "toggle_bridge_server" });
    public void FreezeBlenderLayers() => Send(new { type = "freeze_blender_layers" });
    public void ClearBlenderLayers() => Send(new { type = "clear_blender_layers" });
    public void SplitBlenderByDepth(float threshold = 0.5f) => Send(new { type = "split_blender_by_depth", threshold });
    public void RefreshBlenderDetection() => Send(new { type = "refresh_blender_detection" });
    public void LaunchBlenderWithBridge() => Send(new { type = "launch_blender_with_bridge", blend_path = (string?)null });
    public void SetWorkspacePreset(string preset) => Send(new { type = "set_workspace_preset", preset });
    public void SetToolStripSide(string side) => Send(new { type = "set_tool_strip_side", side });
    public void SetShowToolStrip(bool enabled) => Send(new { type = "set_show_tool_strip", enabled });
    public void ToggleLeftDock() => Send(new { type = "toggle_left_dock" });
    public void ToggleRightDock() => Send(new { type = "toggle_right_dock" });
    public void SetDockVisibility(bool? left, bool? right) => Send(new { type = "set_dock_visibility", left, right });
    public void TogglePanelSide(string panel) => Send(new { type = "toggle_panel_side", panel });
    public void DockPanelToSide(string panel, string side) => Send(new { type = "dock_panel_to_side", panel, side });
    public void DockPanelToLeftOuter(string panel) => Send(new { type = "dock_panel_to_left_outer", panel });
    public void SetLeftOuterDockWidth(float width) => Send(new { type = "set_left_outer_dock_width", width });
    public void SetSystemAppearance(bool prefersLight) => Send(new { type = "set_system_appearance", prefers_light = prefersLight });
    public void SetThemeMode(string mode, bool prefersLight) => Send(new { type = "set_theme_mode", mode, prefers_light = prefersLight });
    public void CompleteOnboarding() => Send(new { type = "complete_onboarding" });
    public void ReopenOnboarding() => Send(new { type = "reopen_onboarding" });
    public void SetShowWelcomeOnStartup(bool enabled) => Send(new { type = "set_show_welcome_on_startup", enabled });
    public void TogglePanelCollapsed(string panel) => Send(new { type = "toggle_panel_collapsed", panel });
    public void SetPanelFloating(string panel, bool floating) => Send(new { type = "set_panel_floating", panel, floating });
    public void TogglePanelFloating(string panel) => Send(new { type = "toggle_panel_floating", panel });
    public void SetPanelHidden(string panel, bool hidden) => Send(new { type = "set_panel_hidden", panel, hidden });
    public void TogglePanelHidden(string panel) => Send(new { type = "toggle_panel_hidden", panel });
    public void SetDockMetrics(float? leftWidth = null, float? rightWidth = null, float? leftSplitRatio = null, float? rightSplitRatio = null) =>
        Send(new { type = "set_dock_metrics", left_width = leftWidth, right_width = rightWidth, left_split_ratio = leftSplitRatio, right_split_ratio = rightSplitRatio });
    public void SetFloatingPanelRect(string panel, float x, float y, float width, float height) =>
        Send(new { type = "set_floating_panel_rect", panel, x, y, width, height });
    public void SaveCustomWorkspace(string name) => Send(new { type = "save_custom_workspace", name });
    public void ApplyCustomWorkspace(string name) => Send(new { type = "apply_custom_workspace", name });
    public void DeleteCustomWorkspace(string name) => Send(new { type = "delete_custom_workspace", name });
    public void ResetWorkspaceLayout() => Send(new { type = "reset_workspace_layout" });
    public void TogglePluginEnabled(string pluginId) => Send(new { type = "toggle_plugin_enabled", plugin_id = pluginId });
    public void RunPluginAction(string pluginId, string actionId, Dictionary<string, object?>? @params = null) =>
        Send(new { type = "run_plugin_action", plugin_id = pluginId, action_id = actionId, @params = @params ?? new Dictionary<string, object?>() });
    public void InstallPlugin(string path) => Send(new { type = "install_plugin", path });
    public void UninstallPlugin(string pluginId) => Send(new { type = "uninstall_plugin", plugin_id = pluginId });
    public void ReloadPlugins() => Send(new { type = "reload_plugins" });
    public void ExportStarterPlugin(string path) => Send(new { type = "export_starter_plugin", path });
    public void RevealPluginsDir() => Send(new { type = "reveal_plugins_dir" });
    public void SelectTheme(string themeId) => Send(new { type = "select_theme", theme_id = themeId });
    public void RefreshComponents() => Send(new { type = "refresh_components" });
    public void InstallComponentFromPath(string componentId, string path, string version, string? sha256 = null) =>
        Send(new { type = "install_component_from_path", component_id = componentId, path, version, sha256 });
    public void RollbackComponent(string componentId) => Send(new { type = "rollback_component", component_id = componentId });
    public void UninstallComponent(string componentId) => Send(new { type = "uninstall_component", component_id = componentId });
    public void CancelComponentJob() => Send(new { type = "cancel_component_job" });
    public void RevealComponentsDir() => Send(new { type = "reveal_components_dir" });
    public void MaybeStartStartupUpdateCheck() => Send(new { type = "maybe_start_startup_update_check" });
    public void SetAutoCheckUpdates(bool enabled) => Send(new { type = "set_auto_check_updates", enabled, persist = true });
    public bool TriggerKeyChord(string code, bool cmd = false, bool shift = false, bool alt = false, ulong? timestampMs = null) =>
        Send(new { type = "trigger_key_chord", code, cmd, shift, alt, timestamp_ms = timestampMs });
    public bool KeyUpCode(string code, ulong timestampMs) =>
        Send(new { type = "key_up_code", code, timestamp_ms = timestampMs });
    public void CheckForUpdates() => Send(new { type = "check_for_updates" });
    public void DownloadUpdate() => Send(new { type = "download_update" });
    public void LaunchDownloadedUpdate() => Send(new { type = "launch_downloaded_update" });
    public void DismissUpdateBanner() => Send(new { type = "dismiss_update_banner" });
    public void DismissCrashNotice() => Send(new { type = "dismiss_crash_notice" });
    public void SkipUpdateVersion(string version) => Send(new { type = "skip_update_version", version, persist = true });

    public void RecordLog(string level, string source, string message)
    {
        try
        {
            StudioFfi.saier_studio_record_log(level, source, message);
        }
        catch
        {
            // Never throw while logging.
        }
    }

    public string CollectDiagnosticsV2Json(string build)
    {
        if (_handle == 0) return "";
        try
        {
            return StudioFfi.CollectDiagnosticsV2Json(_handle, "windows-x86_64", build);
        }
        catch
        {
            return "";
        }
    }

    public bool ExportDiagnosticsFile(string path)
    {
        if (_handle == 0 || string.IsNullOrWhiteSpace(path)) return false;
        try
        {
            return StudioFfi.saier_studio_export_diagnostics_file(_handle, path);
        }
        catch
        {
            return false;
        }
    }

    private bool Send(object command)
    {
        if (_handle == 0) return false;
        string json = JsonSerializer.Serialize(command);
        bool ok = StudioFfi.DispatchCommandJson(_handle, json);
        if (!ok)
        {
            RecordLog("warn", "winui.command", $"Rejected command: {json}");
#if DEBUG
            System.Diagnostics.Debug.WriteLine($"[SaierWin] Rejected command: {json}");
#endif
        }
        SyncState(force: false);
        return ok;
    }

    public void Dispose()
    {
        if (_handle != 0)
        {
            DetachSurface();
            StudioFfi.saier_studio_destroy(_handle);
            _handle = 0;
        }
    }
}
