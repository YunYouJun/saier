using System.Buffers;
using System.Diagnostics;
using System.Text;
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
internal sealed partial class StudioSession : IDisposable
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
    public ulong PresentedFrames => _handle != 0 ? StudioFfi.saier_studio_get_presented_frames(_handle) : 0;
    public long FirstPresentedFrameTimestamp { get; private set; }
    public long FirstPresentedFrameUnixMs { get; private set; }
    public StudioSnapshot? LatestSnapshot { get; private set; }

    private void RecordFirstPresentedFrameIfNeeded()
    {
        if (FirstPresentedFrameTimestamp == 0 && _handle != 0 && StudioFfi.saier_studio_get_presented_frames(_handle) >= 1)
        {
            FirstPresentedFrameTimestamp = Stopwatch.GetTimestamp();
            FirstPresentedFrameUnixMs = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
        }
    }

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
            RecordFirstPresentedFrameIfNeeded();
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
        RecordFirstPresentedFrameIfNeeded();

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
                var overlay = JsonSerializer.Deserialize(ovJson, SaierJsonContext.Default.SelectionOverlayDto);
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
        var snap = JsonSerializer.Deserialize(json, SaierJsonContext.Default.StudioSnapshot);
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
    public void NewCanvas(uint width, uint height) => SendCommand("new_canvas", w => { w.WriteNumber("width", width); w.WriteNumber("height", height); });
    public void NewDocumentTab(uint width, uint height) => SendCommand("new_document_tab", w => { w.WriteNumber("width", width); w.WriteNumber("height", height); });

    private List<PrintTemplatePresetDto>? _cachedPrintTemplates;
    public IReadOnlyList<PrintTemplatePresetDto> GetPrintTemplatePresets()
    {
        if (_cachedPrintTemplates is not null) return _cachedPrintTemplates;
        try
        {
            string json = StudioFfi.GetPrintTemplatesJson();
            _cachedPrintTemplates = JsonSerializer.Deserialize(json, SaierJsonContext.Default.PrintTemplatePresets) ?? [];
        }
        catch (Exception ex)
        {
            RecordLog("warn", "winui.print_templates", ex.Message);
            _cachedPrintTemplates = [];
        }
        return _cachedPrintTemplates;
    }

    public void NewDocumentTabWithTemplate(
        uint width,
        uint height,
        float dpi,
        bool transparentBg,
        PrintTemplateSpecDto printTemplate,
        bool enableSoftProof,
        string? title = null) => SendCommand("new_document_tab_with_template", w =>
    {
        w.WriteNumber("width", width);
        w.WriteNumber("height", height);
        w.WriteNumber("dpi", dpi);
        w.WriteBoolean("transparent_bg", transparentBg);
        w.WritePropertyName("print_template");
        JsonSerializer.Serialize(w, printTemplate, SaierJsonContext.Default.PrintTemplateSpecDto);
        w.WriteBoolean("enable_soft_proof", enableSoftProof);
        if (!string.IsNullOrWhiteSpace(title))
        {
            w.WriteString("title", title);
        }
    });

    public void TogglePrintTemplateGuides() => SendCommand("toggle_print_template_guides");
    public void TogglePrintTemplateMask() => SendCommand("toggle_print_template_mask");
    public void ClearPrintTemplate() => SendCommand("set_print_template", w => w.WriteNull("template"));

    public BgraImageBuffer? RenderPrintMockup3dBgra(
        string preset,
        string finish,
        float yaw,
        float pitch,
        float spineMm,
        bool softProof,
        bool darkMode,
        float timeSec,
        bool acrylicDieCut,
        uint acrylicPrintMode,
        bool acrylicGlare,
        float acrylicMarginMm,
        uint width,
        uint height) =>
        StudioFfi.RenderPrintMockup3dBgra(_handle, preset, finish, yaw, pitch, spineMm, softProof, darkMode, timeSec, acrylicDieCut, acrylicPrintMode, acrylicGlare, acrylicMarginMm, width, height);
    public void SwitchDocumentTab(int index) => Send("switch_document_tab", "index", index);
    public void CloseDocumentTab(int index) => Send("close_document_tab", "index", index);
    public void OpenProject(string path) => Send("load_project_from", "path", path);
    public void OpenExternalFile(string path) => Send("open_external_file", "path", path);
    public void DropFile(string path) => Send("drop_file", "path", path);
    public bool SaveProject(ulong? tabId = null, ulong? expectedGeneration = null) =>
        SendCommand("save_project", w => { WriteNullableUInt64(w, "tab_id", tabId); WriteNullableUInt64(w, "expected_generation", expectedGeneration); });
    public bool SaveProjectAs(string path, ulong? tabId = null, ulong? expectedGeneration = null) =>
        SendCommand("save_project_as", w => { w.WriteString("path", path); WriteNullableUInt64(w, "tab_id", tabId); WriteNullableUInt64(w, "expected_generation", expectedGeneration); });
    public void ImportImageAsLayer(string path) => Send("import_image_as_layer", "path", path);
    public void ExportPng(string path) => Send("export_png_to", "path", path);
    public void ExportPsd(string path) => Send("export_psd_to", "path", path);
    public void ExportTimelapseMp4(string path) => SendCommand("export_timelapse_mp4_to", w => { w.WriteString("path", path); WriteNullableUInt32(w, "target_secs", null); });
    public void ExportTrajectoryMp4(string path) => Send("export_trajectory_mp4_to", "path", path);
    public void ExportTrajectoryJson(string path) => Send("export_trajectory_json_to", "path", path);
    public void ImportTrajectoryJsonForReplay(string path) => Send("import_trajectory_json_for_replay", "path", path);
    public void ImportTrajectoryJsonRedraw(string path) => Send("import_trajectory_json_redraw", "path", path);
    public void RestoreAutosave() => SendCommand("restore_autosave");
    public void RestoreRecoveryItem(string id) => Send("restore_recovery_item", "id", id);
    public void DiscardRecoveryItem(string id) => Send("discard_recovery_item", "id", id);
    public void PruneMissingRecentArtworks() => SendCommand("prune_missing_recent_artworks");
    public void ClearRecentArtworks() => SendCommand("clear_recent_artworks");
    public void RelocateRecentArtwork(string oldPath, string newPath) =>
        SendCommand("relocate_recent_artwork", w => { w.WriteString("old_path", oldPath); w.WriteString("new_path", newPath); });
    public void ResolveConflictSaveCopy() => SendCommand("resolve_conflict_save_copy");
    public void ResolveConflictReload() => SendCommand("resolve_conflict_reload");
    public void ResolveConflictOverwrite() => SendCommand("resolve_conflict_overwrite");
    public void DismissExternalConflict() => SendCommand("dismiss_external_conflict");

    // Edit, Selection, Transform & Canvas
    public void Undo() => SendCommand("undo");
    public void Redo() => SendCommand("redo");
    public void CutSelection() => SendCommand("cut_selection");
    public void CopySelection() => SendCommand("copy_selection");
    public void PasteClipboard() => SendCommand("paste_clipboard");
    public void ClearActiveLayerOrSelection() => SendCommand("clear_active_layer_or_selection");
    public void SelectAll() => SendCommand("select_all");
    public void Deselect() => SendCommand("deselect");
    public void InvertSelection() => SendCommand("invert_selection");
    public void ExpandSelection(uint px) => Send("expand_selection", "px", px);
    public void ContractSelection(uint px) => Send("contract_selection", "px", px);
    public void FeatherSelection(uint px) => Send("feather_selection", "px", px);
    public void FillSelection() => SendCommand("fill_selection");
    public void StrokeSelection(float widthPx) => Send("stroke_selection", "width_px", widthPx);
    public void CropToSelection() => SendCommand("crop_to_selection");
    public void SelectLayerOpacity(ulong id) => Send("select_layer_opacity", "id", id);
    public void BeginFreeTransform() => SendCommand("begin_free_transform");
    public void CommitFreeTransform() => SendCommand("commit_free_transform");
    public void CancelFreeTransform() => SendCommand("cancel_free_transform");
    public void SetTransformMode(string mode) => Send("set_transform_mode", "mode", mode);
    public void FlipTransformHorizontal() => SendCommand("flip_transform_horizontal");
    public void FlipTransformVertical() => SendCommand("flip_transform_vertical");
    public void TransformRotateByDeg(float deg) => Send("transform_rotate_by_deg", "deg", deg);
    public void FlipCanvasDocumentHorizontal() => SendCommand("flip_canvas_document_horizontal");
    public void FlipCanvasDocumentVertical() => SendCommand("flip_canvas_document_vertical");
    public void RotateCanvasDocument90Cw() => SendCommand("rotate_canvas_document_90_cw");
    public void ResizeCanvas(uint width, uint height, bool anchorCenter) =>
        SendCommand("resize_canvas", w => { w.WriteNumber("width", width); w.WriteNumber("height", height); w.WriteBoolean("anchor_center", anchorCenter); });
    public void SetCanvasDpi(float dpi) => Send("set_canvas_dpi", "dpi", dpi);

    // Tool, Brush, Dynamics, Presets & Input
    public void SelectTool(string tool) => Send("select_tool", "tool", tool);
    public void SelectBuiltinBrushPreset(string id) => Send("select_builtin_brush_preset", "id", id);
    public void SaveCustomBrushPreset() => SendCommand("save_custom_brush_preset");
    public void SelectCustomBrushPreset(string id) => Send("select_custom_brush_preset", "id", id);
    public void DeleteCustomBrushPreset(string id) => Send("delete_custom_brush_preset", "id", id);
    public void DuplicateCustomBrushPreset(string id) => Send("duplicate_custom_brush_preset", "id", id);
    public void RenameCustomBrushPreset(string id, string name) =>
        SendCommand("rename_custom_brush_preset", w => { w.WriteString("id", id); w.WriteString("name", name); });
    public void SetCustomBrushPresetGroup(string id, string? group) =>
        SendCommand("set_custom_brush_preset_group", w => { w.WriteString("id", id); WriteNullableString(w, "group", group); });
    public void ReorderCustomBrushPreset(string id, int delta) =>
        SendCommand("reorder_custom_brush_preset", w => { w.WriteString("id", id); w.WriteNumber("delta", delta); });
    public void SetBrushShelfHeight(float height) => Send("set_brush_shelf_height", "height", height);
    public void MoveBrushShelfSlot(string tab, int fromSlot, int toSlot) =>
        SendCommand("move_brush_shelf_slot", w => { w.WriteString("tab", tab); w.WriteNumber("from_slot", fromSlot); w.WriteNumber("to_slot", toSlot); });
    public void InsertBrushShelfBlankSlot(string tab, int slot) =>
        SendCommand("insert_brush_shelf_blank_slot", w => { w.WriteString("tab", tab); w.WriteNumber("slot", slot); });
    public void RemoveBrushShelfBlankSlot(string tab, int slot) =>
        SendCommand("remove_brush_shelf_blank_slot", w => { w.WriteString("tab", tab); w.WriteNumber("slot", slot); });
    public void CompactBrushShelfTab(string tab) => Send("compact_brush_shelf_tab", "tab", tab);
    public void ResetBrushShelfTab(string tab) => Send("reset_brush_shelf_tab", "tab", tab);
    public void SaveCustomBrushPresetAtSlot(int slot, string? tab = null)
    {
        if (tab is not null)
            SendCommand("save_custom_brush_preset_at_slot", w => { w.WriteNumber("slot", slot); w.WriteString("tab", tab); });
        else
            Send("save_custom_brush_preset_at_slot", "slot", slot);
    }
    public void CreateBrushShelfTab(string name) => Send("create_brush_shelf_tab", "name", name);
    public void RenameBrushShelfTab(string tab, string name) =>
        SendCommand("rename_brush_shelf_tab", w => { w.WriteString("tab", tab); w.WriteString("name", name); });
    public void DeleteBrushShelfTab(string tab) => Send("delete_brush_shelf_tab", "tab", tab);
    public void ReorderBrushShelfTab(string tab, int delta) =>
        SendCommand("reorder_brush_shelf_tab", w => { w.WriteString("tab", tab); w.WriteNumber("delta", delta); });
    public void ResetAllBrushShelfTabs() => SendCommand("reset_all_brush_shelf_tabs");
    public void AddBrushToShelfTab(string tab, string brushRef, int? slot = null)
    {
        if (slot.HasValue)
            SendCommand("add_brush_to_shelf_tab", w => { w.WriteString("tab", tab); w.WriteString("brush_ref", brushRef); w.WriteNumber("slot", slot.Value); });
        else
            SendCommand("add_brush_to_shelf_tab", w => { w.WriteString("tab", tab); w.WriteString("brush_ref", brushRef); });
    }
    public void RemoveBrushFromShelfTab(string tab, int slot) =>
        SendCommand("remove_brush_from_shelf_tab", w => { w.WriteString("tab", tab); w.WriteNumber("slot", slot); });
    public void SelectCustomBrushTexture(string? id) => Send("select_custom_brush_texture", "id", id);
    public void SetSai2CompactBrushPanel(bool enabled) => Send("set_sai2_compact_brush_panel", "enabled", enabled);
    public void SetLassoFillFeather(float px) => Send("set_lasso_fill_feather", "px", px);
    public void ResetActiveBrushToDefault() => SendCommand("reset_active_brush_to_default");
    public void ExportBrushPackageToPath(string path) => Send("export_brush_package_to_path", "path", path);
    public void ImportBrushPackageFromPath(string path) => Send("import_brush_package_from_path", "path", path);
    public void ImportBrushPackageJson(string json) => Send("import_brush_package_json", "json", json);
    public void TryBrushPackageJson(string json) => Send("try_brush_package_json", "json", json);
    public void SetBrushRadius(float value) => Send("set_brush_radius", "value", value);
    public void SetBrushOpacity(float value) => Send("set_brush_opacity", "value", value);
    public void SetBrushHardness(float value) => Send("set_brush_hardness", "value", value);
    public void SetBrushRoundness(float value) => Send("set_brush_roundness", "value", value);
    public void SetBrushRotation(float value) => Send("set_brush_rotation", "value", value);
    public void SetBrushAngleFollow(bool enabled) => Send("set_brush_angle_follow", "enabled", enabled);
    public void SetBrushScatter(float value) => Send("set_brush_scatter", "value", value);
    public void SetBrushSizeJitter(float value) => Send("set_brush_size_jitter", "value", value);
    public void SetBrushAngleJitter(float value) => Send("set_brush_angle_jitter", "value", value);
    public void SetBrushMinSize(float value) => Send("set_brush_min_size", "value", value);
    public void SetBrushMinDensity(float value) => Send("set_brush_min_density", "value", value);
    public void SetBrushTexture(string texture) => Send("set_brush_texture", "texture", texture);
    public void SetBrushTextureStrength(float value) => Send("set_brush_texture_strength", "value", value);
    public void SetBrushBlending(float value) => Send("set_brush_blending", "value", value);
    public void SetBrushKeepOpacity(bool enabled) => Send("set_brush_keep_opacity", "enabled", enabled);
    public void SetBrushPigmentMix(float value) => Send("set_brush_pigment_mix", "value", value);
    public void SetBrushColorMixSpace(string value) => Send("set_brush_color_mix_space", "value", value);
    public void SetBrushWaterAmount(float value) => Send("set_brush_water_amount", "value", value);
    public void SetBrushWaterDiffusion(float value) => Send("set_brush_water_diffusion", "value", value);
    public void SetBrushGranulation(float value) => Send("set_brush_granulation", "value", value);
    public void SetBrushBackrunStrength(float value) => Send("set_brush_backrun_strength", "value", value);
    public void SetBrushImpastoDepth(float value) => Send("set_brush_impasto_depth", "value", value);
    public void SetBrushImpastoGloss(float value) => Send("set_brush_impasto_gloss", "value", value);
    public void SetBrushHueJitter(float value) => Send("set_brush_hue_jitter", "value", value);
    public void SetBrushSaturationJitter(float value) => Send("set_brush_saturation_jitter", "value", value);
    public void SetBrushLightnessJitter(float value) => Send("set_brush_lightness_jitter", "value", value);
    public void SetBrushFgBgJitter(float value) => Send("set_brush_fg_bg_jitter", "value", value);
    public void SetBrushColorPressureShift(float value) => Send("set_brush_color_pressure_shift", "value", value);
    public void SetBrushColorVelocityShift(float value) => Send("set_brush_color_velocity_shift", "value", value);
    public void SetBrushDualTipId(string? id) => Send("set_brush_dual_tip_id", "id", id);
    public void SetBrushDualTipScale(float value) => Send("set_brush_dual_tip_scale", "value", value);
    public void SetBrushDualTipScatter(float value) => Send("set_brush_dual_tip_scatter", "value", value);
    public void SetBrushDualTipRotation(float value) => Send("set_brush_dual_tip_rotation", "value", value);
    public void SetBrushDualTipStrength(float value) => Send("set_brush_dual_tip_strength", "value", value);
    public void SetBrushDualTipBlend(string blend) => Send("set_brush_dual_tip_blend", "blend", blend);
    public void SetBrushTiltSize(float value) => Send("set_brush_tilt_size", "value", value);
    public void SetBrushTiltRoundness(float value) => Send("set_brush_tilt_roundness", "value", value);
    public void SetBrushTiltAngleFollow(float value) => Send("set_brush_tilt_angle_follow", "value", value);
    public void SetBrushTiltScatter(float value) => Send("set_brush_tilt_scatter", "value", value);
    public void SetBrushTiltTextureDensity(float value) => Send("set_brush_tilt_texture_density", "value", value);
    public void SetImpastoLighting(bool enabled, float azimuthDeg, float elevationDeg, float strength, float specular) =>
        SendCommand("set_impasto_lighting", w =>
        {
            w.WriteBoolean("enabled", enabled);
            w.WriteNumber("azimuth_deg", azimuthDeg);
            w.WriteNumber("elevation_deg", elevationDeg);
            w.WriteNumber("strength", strength);
            w.WriteNumber("specular", specular);
        });
    public void SetFillTolerance(float tolerance) => Send("set_fill_tolerance", "tolerance", tolerance);
    public void SetFillCloseGap(uint px) => Send("set_fill_close_gap", "px", px);
    public void SetFillExpand(int px) => Send("set_fill_expand", "px", px);
    public void SetFillSampleMode(string mode) => Send("set_fill_sample_mode", "mode", mode);
    public void SetWandTolerance(float tolerance) => Send("set_wand_tolerance", "tolerance", tolerance);
    public void SetWandCloseGap(uint px) => Send("set_wand_close_gap", "px", px);
    public void SetWandContiguous(bool contiguous) => Send("set_wand_contiguous", "contiguous", contiguous);
    public void SetWandSampleMode(string mode) => Send("set_wand_sample_mode", "mode", mode);
    public void SetLiquifyMode(string mode) => Send("set_liquify_mode", "mode", mode);
    public void SetLiquifyStrength(float strength) => Send("set_liquify_strength", "strength", strength);
    public void SetGradientRadial(bool radial) => Send("set_gradient_radial", "radial", radial);
    public void SetGradientToTransparent(bool toTransparent) => Send("set_gradient_to_transparent", "to_transparent", toTransparent);
    public void SetTransformMeshGrid(int cols, int rows) =>
        SendCommand("set_transform_mesh_grid", w => { w.WriteNumber("cols", cols); w.WriteNumber("rows", rows); });
    public void CommitActiveVectorCurve() => SendCommand("commit_active_vector_curve");
    public void CancelActiveVectorCurve() => SendCommand("cancel_active_vector_curve");
    public void SetWatercolorDilution(float value) => Send("set_watercolor_dilution", "value", value);
    public void SetWatercolorWetEdge(float value) => Send("set_watercolor_wet_edge", "value", value);
    public void DryActiveLayer() => SendCommand("dry_active_layer");
    public void DryAllLayers() => SendCommand("dry_all_layers");
    public void SetStabilizerLevel(byte level) => Send("set_stabilizer_level", "level", level);
    public void SetPressureAffectsSize(bool enabled) => Send("set_pressure_affects_size", "enabled", enabled);
    public void SetPressureAffectsOpacity(bool enabled) => Send("set_pressure_affects_opacity", "enabled", enabled);
    public void ApplyPressureCurvePreset(string preset) => Send("apply_pressure_curve_preset", "preset", preset);
    public void SetKeymapPreset(string preset) => Send("set_keymap_preset", "preset", preset);
    public void SetStylusBackend(string backend) => Send("set_stylus_backend", "backend", backend);

    // Color & Color Management
    public void SetColor(float r, float g, float b, float a = 1f) => Send("set_color", "rgba", [r, g, b, a]);
    public void SetSecondaryColor(float r, float g, float b, float a = 1f) => Send("set_secondary_color", "rgba", [r, g, b, a]);
    public void SetColorWheelStyle(string style) => Send("set_color_wheel_style", "style", style);
    public void SwapColors() => SendCommand("swap_colors");
    public void ToggleTransparentColor() => SendCommand("toggle_transparent_color");
    public void AddUserSwatch(float[] rgba) => Send("add_user_swatch", "rgba", rgba);
    public void RemoveUserSwatch(int index) => Send("remove_user_swatch", "index", index);
    public void SetDocumentColorGamut(string gamut, bool convertPixels) =>
        SendCommand("set_document_color_gamut", w => { w.WriteString("gamut", gamut); w.WriteBoolean("convert_pixels", convertPixels); });
    public void SetSoftProofProfile(string profile) => Send("set_soft_proof_profile", "profile", profile);
    public void ToggleSoftProof() => SendCommand("toggle_soft_proof");
    public void ToggleGamutWarning() => SendCommand("toggle_gamut_warning");
    public void ToggleSimulatePaperWhite() => SendCommand("toggle_simulate_paper_white");
    public void SetProofRenderingIntent(string intent) => Send("set_proof_rendering_intent", "intent", intent);

    // Layers & Masks
    public void AddRasterLayer() => SendCommand("add_raster_layer");
    public void AddVectorLayer() => SendCommand("add_vector_layer");
    public void AddGroupLayer() => SendCommand("add_group_layer");
    public void AddAdjustmentLayer(string kind) => Send("add_adjustment_layer", "kind", kind);
    public void AddTextLayer(string text, float fontSize = 48f) =>
        SendCommand("add_text_layer", w => { w.WriteString("text", text); w.WriteNumber("font_size", fontSize); });
    public void AddRulerLayer(string kind) => Send("add_ruler_layer", "kind", kind);
    public void SelectLayer(ulong id) => Send("select_layer", "id", id);
    public void SelectLayerMulti(ulong id, bool additive, bool range) =>
        SendCommand("select_layer_multi", w => { w.WriteNumber("id", id); w.WriteBoolean("additive", additive); w.WriteBoolean("range", range); });
    public void ToggleGroupCollapsed(ulong id) => Send("toggle_group_collapsed", "id", id);
    public void DeleteLayer(ulong id) => Send("delete_layer", "id", id);
    public void DuplicateLayer(ulong id) => Send("duplicate_layer", "id", id);
    public void ClearLayer(ulong id) => Send("clear_layer", "id", id);
    public void MergeLayerDown(ulong id) => Send("merge_layer_down", "id", id);
    public void MoveLayerUp(ulong id) => Send("move_layer_up", "id", id);
    public void MoveLayerDown(ulong id) => Send("move_layer_down", "id", id);
    public void RenameLayer(ulong id, string name) =>
        SendCommand("rename_layer", w => { w.WriteNumber("id", id); w.WriteString("name", name); });
    public void SetLayerVisible(ulong id, bool visible) =>
        SendCommand("set_layer_visible", w => { w.WriteNumber("id", id); w.WriteBoolean("visible", visible); });
    public void SetLayerOpacity(ulong id, float opacity) =>
        SendCommand("set_layer_opacity", w => { w.WriteNumber("id", id); w.WriteNumber("opacity", opacity); });
    public void SetLayerBlendMode(ulong id, string blendMode) =>
        SendCommand("set_layer_blend_mode", w => { w.WriteNumber("id", id); w.WriteString("blend_mode", blendMode); });
    public void SetLayerLockAlpha(ulong id, bool locked) =>
        SendCommand("set_layer_lock_alpha", w => { w.WriteNumber("id", id); w.WriteBoolean("locked", locked); });
    public void SetLayerClipping(ulong id, bool clipping) =>
        SendCommand("set_layer_clipping", w => { w.WriteNumber("id", id); w.WriteBoolean("clipping", clipping); });
    public void SetLayerLocked(ulong id, bool locked) =>
        SendCommand("set_layer_locked", w => { w.WriteNumber("id", id); w.WriteBoolean("locked", locked); });
    public void SetLayerSelectionSource(ulong id, bool selectionSource) =>
        SendCommand("set_layer_selection_source", w => { w.WriteNumber("id", id); w.WriteBoolean("selection_source", selectionSource); });
    public void ReorderLayer(ulong draggedId, ulong targetId, bool placeAbove) =>
        SendCommand("reorder_layer", w => { w.WriteNumber("dragged_id", draggedId); w.WriteNumber("target_id", targetId); w.WriteBoolean("place_above", placeAbove); });
    public void MoveLayerIntoGroup(ulong layerId, ulong groupId) =>
        SendCommand("move_layer_into_group", w => { w.WriteNumber("layer_id", layerId); w.WriteNumber("group_id", groupId); });
    public void MoveLayerOutOfGroup(ulong id) => Send("move_layer_out_of_group", "id", id);
    public void FocusRulerLayer(ulong id) => Send("focus_ruler_layer", "id", id);
    public void BeginTextEdit(ulong id) => Send("begin_text_edit", "id", id);
    public void CommitTextEdit() => SendCommand("commit_text_edit");
    public void CancelTextEdit() => SendCommand("cancel_text_edit");
    public void TextEditInsert(string text) => Send("text_edit_insert", "text", text);
    public void TextEditPreedit(string text, int start = 0, int length = 0) =>
        SendCommand("text_edit_preedit", w => { w.WriteString("text", text); w.WriteNumber("start", start); w.WriteNumber("length", length); });
    public void TextEditKey(string key, bool extend = false) =>
        SendCommand("text_edit_key", w => { w.WriteString("key", key); w.WriteBoolean("extend", extend); });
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
        SendCommand("update_active_text_edit_spec", w =>
        {
            WriteNullableString(w, "font_family", fontFamily);
            WriteNullableSingle(w, "font_size", fontSize);
            WriteNullableUInt16(w, "font_weight", fontWeight);
            WriteNullableBoolean(w, "italic", italic);
            WriteNullableString(w, "align", align);
            WriteNullableBoolean(w, "vertical", vertical);
            WriteNullableSingle(w, "letter_spacing", letterSpacing);
            WriteNullableSingle(w, "line_height", lineHeight);
            WriteNullableSingle(w, "outline_width", outlineWidth);
            WriteNullableSingle(w, "rotation_deg", rotationDeg);
            WriteNullableBoolean(w, "flip_x", flipX);
            WriteNullableBoolean(w, "flip_y", flipY);
        });
    public void AddLayerMask(ulong id) => Send("add_layer_mask", "id", id);
    public void DeleteLayerMask(ulong id) => Send("delete_layer_mask", "id", id);
    public void ToggleLayerMaskEnabled(ulong id) => Send("toggle_layer_mask_enabled", "id", id);
    public void ToggleEditLayerMask(ulong id) => Send("toggle_edit_layer_mask", "id", id);
    public void RasterizeVectorLayer(ulong id) => Send("rasterize_vector_layer", "id", id);
    public void RasterizeTextLayer(ulong id) => Send("rasterize_text_layer", "id", id);

    // Filters (preview + apply + clear)
    public void PreviewHueSaturation(float hueDeg, float satDelta, float lightDelta) =>
        SendCommand("preview_hue_saturation", w => { w.WriteNumber("hue_deg", hueDeg); w.WriteNumber("sat_delta", satDelta); w.WriteNumber("light_delta", lightDelta); });
    public void ApplyHueSaturation(float hueDeg, float satDelta, float lightDelta) =>
        SendCommand("apply_hue_saturation", w => { w.WriteNumber("hue_deg", hueDeg); w.WriteNumber("sat_delta", satDelta); w.WriteNumber("light_delta", lightDelta); });
    public void PreviewBrightnessContrast(float brightness, float contrast) =>
        SendCommand("preview_brightness_contrast", w => { w.WriteNumber("brightness", brightness); w.WriteNumber("contrast", contrast); });
    public void ApplyBrightnessContrast(float brightness, float contrast) =>
        SendCommand("apply_brightness_contrast", w => { w.WriteNumber("brightness", brightness); w.WriteNumber("contrast", contrast); });
    public void PreviewGaussianBlur(float radius) => Send("preview_gaussian_blur", "radius", radius);
    public void ApplyGaussianBlur(float radius) => Send("apply_gaussian_blur", "radius", radius);
    public void PreviewLevels(float black, float gamma, float white) =>
        SendCommand("preview_levels", w => { w.WriteNumber("black", black); w.WriteNumber("gamma", gamma); w.WriteNumber("white", white); });
    public void ApplyLevels(float black, float gamma, float white) =>
        SendCommand("apply_levels", w => { w.WriteNumber("black", black); w.WriteNumber("gamma", gamma); w.WriteNumber("white", white); });
    public void PreviewOutlineStroke(float widthPx, float[] color) =>
        SendCommand("preview_outline_stroke", w => { w.WriteNumber("width_px", widthPx); WriteFloatArray(w, "color", color); });
    public void ApplyOutlineStroke(float widthPx, float[] color) =>
        SendCommand("apply_outline_stroke", w => { w.WriteNumber("width_px", widthPx); WriteFloatArray(w, "color", color); });
    public void PreviewDropShadow(float offsetX, float offsetY, float blurRadius, float[] color) =>
        SendCommand("preview_drop_shadow", w => { w.WriteNumber("offset_x", offsetX); w.WriteNumber("offset_y", offsetY); w.WriteNumber("blur_radius", blurRadius); WriteFloatArray(w, "color", color); });
    public void ApplyDropShadow(float offsetX, float offsetY, float blurRadius, float[] color) =>
        SendCommand("apply_drop_shadow", w => { w.WriteNumber("offset_x", offsetX); w.WriteNumber("offset_y", offsetY); w.WriteNumber("blur_radius", blurRadius); WriteFloatArray(w, "color", color); });
    public void PreviewFilmGrain(float amount, bool monochrome, uint seed = 42) =>
        SendCommand("preview_film_grain", w => { w.WriteNumber("amount", amount); w.WriteBoolean("monochrome", monochrome); w.WriteNumber("seed", seed); });
    public void ApplyFilmGrain(float amount, bool monochrome, uint seed = 42) =>
        SendCommand("apply_film_grain", w => { w.WriteNumber("amount", amount); w.WriteBoolean("monochrome", monochrome); w.WriteNumber("seed", seed); });
    public void PreviewChromaticAberration(float shiftPx, bool radial) =>
        SendCommand("preview_chromatic_aberration", w => { w.WriteNumber("shift_px", shiftPx); w.WriteBoolean("radial", radial); });
    public void ApplyChromaticAberration(float shiftPx, bool radial) =>
        SendCommand("apply_chromatic_aberration", w => { w.WriteNumber("shift_px", shiftPx); w.WriteBoolean("radial", radial); });
    public void PreviewHalftoneDots(float cellSize, float contrast, float angleDeg) =>
        SendCommand("preview_halftone_dots", w => { w.WriteNumber("cell_size", cellSize); w.WriteNumber("contrast", contrast); w.WriteNumber("angle_deg", angleDeg); });
    public void ApplyHalftoneDots(float cellSize, float contrast, float angleDeg) =>
        SendCommand("apply_halftone_dots", w => { w.WriteNumber("cell_size", cellSize); w.WriteNumber("contrast", contrast); w.WriteNumber("angle_deg", angleDeg); });
    public void ApplyInvertColors() => SendCommand("apply_invert_colors");
    public void ApplyPosterGradientMapPreset(string preset) => Send("apply_poster_gradient_map_preset", "preset", preset);
    public void ClearFilterPreview() => SendCommand("clear_filter_preview");

    // View, Guides, Split Preview, Reference, Timelapse & Animation
    public void ResetView() => SendCommand("reset_view");
    public void ZoomBy(float factor) => Send("zoom_by", "factor", factor);
    public void PanToDocPoint(float x, float y) =>
        SendCommand("pan_to_doc_point", w => { w.WriteNumber("x", x); w.WriteNumber("y", y); });
    public void ResetRotation() => SendCommand("reset_rotation");
    public void RotateViewByDeg(float deg) => Send("rotate_by_deg", "deg", deg);
    public void ZoomActualPixels() => SendCommand("zoom_actual_pixels");
    public void ToggleFlipHorizontal() => SendCommand("toggle_flip_horizontal");
    public void ToggleGrid() => SendCommand("toggle_grid");
    public void ToggleTheme() => SendCommand("toggle_theme");
    public void SetSymmetryMode(string mode) => Send("set_symmetry_mode", "mode", mode);
    public void SetRulerMode(string mode) => Send("set_ruler_mode", "mode", mode);
    public void SetSplitViewMode(string mode) => Send("set_split_view_mode", "mode", mode);
    public void ToggleSplitGrayscale() => SendCommand("toggle_split_grayscale");
    public void ToggleReferenceWindow() => SendCommand("toggle_reference_window");
    public void LoadReferenceImage(string path) => Send("load_reference_image", "path", path);
    public void ClearReferenceImage() => SendCommand("clear_reference_image");
    public void ToggleReferenceFlipH() => SendCommand("toggle_reference_flip_h");
    public void ToggleReferenceGrayscale() => SendCommand("toggle_reference_grayscale");
    public void ToggleTimelapseRecording() => SendCommand("toggle_timelapse_recording");
    public void ClearTimelapseRecording() => SendCommand("clear_timelapse_recording");
    public void ToggleReplayMode() => SendCommand("toggle_replay_mode");
    public void ToggleReplayPlaying() => SendCommand("toggle_replay_playing");
    public void SetReplayProgress(float progress) => Send("set_replay_progress", "progress", progress);
    public void SetReplaySource(string source) => Send("set_replay_source", "source", source);
    public void ToggleAnimationTimeline() => SendCommand("toggle_animation_timeline");
    public void AddAnimationFrame() => SendCommand("add_animation_frame");
    public void DuplicateAnimationFrame() => SendCommand("duplicate_animation_frame");
    public void DeleteAnimationFrame() => SendCommand("delete_animation_frame");
    public void SelectAnimationFrame(int index) => Send("select_animation_frame", "index", index);
    public void ToggleAnimationPlayback() => SendCommand("toggle_animation_playback");
    public void SetAnimationFps(float fps) => Send("set_animation_fps", "fps", fps);
    public void ToggleOnionSkin() => SendCommand("toggle_onion_skin");

    // AI Cleanup, Blender Bridge, Workspace, Plugins & Updates
    public void SetAiAssistEnabled(bool enabled) => Send("set_ai_assist_enabled", "enabled", enabled);
    public void SetAiCleanupProvider(string provider) => Send("set_ai_cleanup_provider", "provider", provider);
    public void SetAiGeminiModel(string model) => Send("set_ai_gemini_model", "model", model);
    public void SetAiLineStyle(string style) => Send("set_ai_line_style", "style", style);
    public void AcknowledgeAiPrivacy() => SendCommand("acknowledge_ai_privacy");
    public void SaveGeminiApiKey(string apiKey) => Send("save_gemini_api_key", "api_key", apiKey);
    public void DeleteGeminiApiKey() => SendCommand("delete_gemini_api_key");
    public void StartAiLineartCleanup(string prompt) => Send("start_ai_lineart_cleanup", "prompt", prompt);
    public void CancelAiLineartCleanup() => SendCommand("cancel_ai_lineart_cleanup");
    public void ProposalSetOpacity(float value) => Send("proposal_set_opacity", "value", value);
    public void ProposalSetSplitMode(bool enabled) => Send("proposal_set_split_mode", "enabled", enabled);
    public void ProposalAccept() => SendCommand("proposal_accept");
    public void ProposalFork() => SendCommand("proposal_fork");
    public void ProposalReject() => SendCommand("proposal_reject");
    public void VectorizeActiveLayer() => SendCommand("vectorize_active_layer");
    public void ToggleBridgeServer() => SendCommand("toggle_bridge_server");
    public void FreezeBlenderLayers() => SendCommand("freeze_blender_layers");
    public void ClearBlenderLayers() => SendCommand("clear_blender_layers");
    public void SplitBlenderByDepth(float threshold = 0.5f) => Send("split_blender_by_depth", "threshold", threshold);
    public void RefreshBlenderDetection() => SendCommand("refresh_blender_detection");
    public void InstallBlenderOnDemand() => SendCommand("install_blender_on_demand");
    public void InstallBlenderBridgeExtension() => SendCommand("install_blender_bridge_extension");
    public void LaunchBlenderWithBridge() => SendCommand("launch_blender_with_bridge", w => WriteNullableString(w, "blend_path", null));
    public void SetWorkspacePreset(string preset) => Send("set_workspace_preset", "preset", preset);
    public void SetToolStripSide(string side) => Send("set_tool_strip_side", "side", side);
    public void SetShowToolStrip(bool enabled) => Send("set_show_tool_strip", "enabled", enabled);
    public void ToggleLeftDock() => SendCommand("toggle_left_dock");
    public void ToggleRightDock() => SendCommand("toggle_right_dock");
    public void SetDockVisibility(bool? left, bool? right) =>
        SendCommand("set_dock_visibility", w => { WriteNullableBoolean(w, "left", left); WriteNullableBoolean(w, "right", right); });
    public void TogglePanelSide(string panel) => Send("toggle_panel_side", "panel", panel);
    public void DockPanelToSide(string panel, string side) =>
        SendCommand("dock_panel_to_side", w => { w.WriteString("panel", panel); w.WriteString("side", side); });
    public void DockPanelToLeftOuter(string panel) => Send("dock_panel_to_left_outer", "panel", panel);
    public void SetLeftOuterDockWidth(float width) => Send("set_left_outer_dock_width", "width", width);
    public void SetSystemAppearance(bool prefersLight) => Send("set_system_appearance", "prefers_light", prefersLight);
    public void SetThemeMode(string mode, bool prefersLight) =>
        SendCommand("set_theme_mode", w => { w.WriteString("mode", mode); w.WriteBoolean("prefers_light", prefersLight); });
    public void CompleteOnboarding() => SendCommand("complete_onboarding");
    public void ReopenOnboarding() => SendCommand("reopen_onboarding");
    public void SetShowWelcomeOnStartup(bool enabled) => Send("set_show_welcome_on_startup", "enabled", enabled);
    public void TogglePanelCollapsed(string panel) => Send("toggle_panel_collapsed", "panel", panel);
    public void SetPanelFloating(string panel, bool floating) =>
        SendCommand("set_panel_floating", w => { w.WriteString("panel", panel); w.WriteBoolean("floating", floating); });
    public void TogglePanelFloating(string panel) => Send("toggle_panel_floating", "panel", panel);
    public void SetPanelHidden(string panel, bool hidden) =>
        SendCommand("set_panel_hidden", w => { w.WriteString("panel", panel); w.WriteBoolean("hidden", hidden); });
    public void TogglePanelHidden(string panel) => Send("toggle_panel_hidden", "panel", panel);
    public void SetDockMetrics(float? leftWidth = null, float? rightWidth = null, float? leftSplitRatio = null, float? rightSplitRatio = null) =>
        SendCommand("set_dock_metrics", w =>
        {
            WriteNullableSingle(w, "left_width", leftWidth);
            WriteNullableSingle(w, "right_width", rightWidth);
            WriteNullableSingle(w, "left_split_ratio", leftSplitRatio);
            WriteNullableSingle(w, "right_split_ratio", rightSplitRatio);
        });
    public void SetFloatingPanelRect(string panel, float x, float y, float width, float height) =>
        SendCommand("set_floating_panel_rect", w =>
        {
            w.WriteString("panel", panel);
            w.WriteNumber("x", x);
            w.WriteNumber("y", y);
            w.WriteNumber("width", width);
            w.WriteNumber("height", height);
        });
    public void SaveCustomWorkspace(string name) => Send("save_custom_workspace", "name", name);
    public void ApplyCustomWorkspace(string name) => Send("apply_custom_workspace", "name", name);
    public void DeleteCustomWorkspace(string name) => Send("delete_custom_workspace", "name", name);
    public void ResetWorkspaceLayout() => SendCommand("reset_workspace_layout");
    public void TogglePluginEnabled(string pluginId) => Send("toggle_plugin_enabled", "plugin_id", pluginId);
    public void RunPluginAction(string pluginId, string actionId, Dictionary<string, object?>? @params = null) =>
        SendCommand("run_plugin_action", w =>
        {
            w.WriteString("plugin_id", pluginId);
            w.WriteString("action_id", actionId);
            w.WriteStartObject("params");
            if (@params is not null)
            {
                foreach (var (key, value) in @params)
                {
                    WritePluginParamValue(w, key, value);
                }
            }
            w.WriteEndObject();
        });
    public void InstallPlugin(string path) => Send("install_plugin", "path", path);
    public void UninstallPlugin(string pluginId) => Send("uninstall_plugin", "plugin_id", pluginId);
    public void ReloadPlugins() => SendCommand("reload_plugins");
    public void ExportStarterPlugin(string path) => Send("export_starter_plugin", "path", path);
    public void RevealPluginsDir() => SendCommand("reveal_plugins_dir");
    public void SelectTheme(string themeId) => Send("select_theme", "theme_id", themeId);
    public void RefreshComponents() => SendCommand("refresh_components");
    public void InstallComponentFromPath(string componentId, string path, string version, string? sha256 = null) =>
        SendCommand("install_component_from_path", w =>
        {
            w.WriteString("component_id", componentId);
            w.WriteString("path", path);
            w.WriteString("version", version);
            WriteNullableString(w, "sha256", sha256);
        });
    public void RollbackComponent(string componentId) => Send("rollback_component", "component_id", componentId);
    public void UninstallComponent(string componentId) => Send("uninstall_component", "component_id", componentId);
    public void CancelComponentJob() => SendCommand("cancel_component_job");
    public void RevealComponentsDir() => SendCommand("reveal_components_dir");
    public void MaybeStartStartupUpdateCheck() => SendCommand("maybe_start_startup_update_check");
    public void SetAutoCheckUpdates(bool enabled) =>
        SendCommand("set_auto_check_updates", w => { w.WriteBoolean("enabled", enabled); w.WriteBoolean("persist", true); });
    public bool TriggerKeyChord(string code, bool cmd = false, bool shift = false, bool alt = false, ulong? timestampMs = null) =>
        SendCommand("trigger_key_chord", w =>
        {
            w.WriteString("code", code);
            w.WriteBoolean("cmd", cmd);
            w.WriteBoolean("shift", shift);
            w.WriteBoolean("alt", alt);
            WriteNullableUInt64(w, "timestamp_ms", timestampMs);
        });
    public bool KeyUpCode(string code, ulong timestampMs) =>
        SendCommand("key_up_code", w => { w.WriteString("code", code); w.WriteNumber("timestamp_ms", timestampMs); });
    public void CheckForUpdates() => SendCommand("check_for_updates");
    public void DownloadUpdate() => SendCommand("download_update");
    public void LaunchDownloadedUpdate() => SendCommand("launch_downloaded_update");
    public void DismissUpdateBanner() => SendCommand("dismiss_update_banner");
    public void DismissCrashNotice() => SendCommand("dismiss_crash_notice");
    public void SkipUpdateVersion(string version) =>
        SendCommand("skip_update_version", w => { w.WriteString("version", version); w.WriteBoolean("persist", true); });

    public static void RecordLog(string level, string source, string message)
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

    public CloudSnapshotExportDto? ExportCloudSnapshot(bool includeTimelapse = false)
    {
        if (_handle == 0) return null;
        var buffer = new ArrayBufferWriter<byte>(64);
        using (var writer = new Utf8JsonWriter(buffer))
        {
            writer.WriteStartObject();
            writer.WriteBoolean("include_timelapse", includeTimelapse);
            writer.WriteEndObject();
        }
        string reqJson = Encoding.UTF8.GetString(buffer.WrittenSpan);
        string respJson = StudioFfi.ExportCloudSnapshotJson(_handle, reqJson);
        if (string.IsNullOrEmpty(respJson)) return null;
        try
        {
            return JsonSerializer.Deserialize(respJson, SaierJsonContext.Default.CloudSnapshotExportDto);
        }
        catch
        {
            return null;
        }
    }

    public bool OpenProjectSnapshotInNewTab(string path, string title) =>
        SendCommand("open_cloud_project_snapshot", w =>
        {
            w.WriteString("path", path);
            w.WriteString("title", title);
            w.WriteBoolean("open_in_new_tab", true);
        });

    private bool SendCommand(string type, Action<Utf8JsonWriter>? writeFields = null)
    {
        if (_handle == 0) return false;
        var buffer = new ArrayBufferWriter<byte>(128);
        using (var writer = new Utf8JsonWriter(buffer))
        {
            writer.WriteStartObject();
            writer.WriteString("type", type);
            writeFields?.Invoke(writer);
            writer.WriteEndObject();
        }
        string json = Encoding.UTF8.GetString(buffer.WrittenSpan);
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

    private bool Send(string type, string field, string? value) =>
        SendCommand(type, w => WriteNullableString(w, field, value));
    private bool Send(string type, string field, float value) =>
        SendCommand(type, w => w.WriteNumber(field, value));
    private bool Send(string type, string field, bool value) =>
        SendCommand(type, w => w.WriteBoolean(field, value));
    private bool Send(string type, string field, int value) =>
        SendCommand(type, w => w.WriteNumber(field, value));
    private bool Send(string type, string field, uint value) =>
        SendCommand(type, w => w.WriteNumber(field, value));
    private bool Send(string type, string field, ulong value) =>
        SendCommand(type, w => w.WriteNumber(field, value));
    private bool Send(string type, string field, byte value) =>
        SendCommand(type, w => w.WriteNumber(field, value));
    private bool Send(string type, string field, float[] value) =>
        SendCommand(type, w => WriteFloatArray(w, field, value));

    private static void WriteNullableString(Utf8JsonWriter w, string name, string? value)
    {
        if (value is null) w.WriteNull(name);
        else w.WriteString(name, value);
    }

    private static void WriteNullableUInt64(Utf8JsonWriter w, string name, ulong? value)
    {
        if (value.HasValue) w.WriteNumber(name, value.Value);
        else w.WriteNull(name);
    }

    private static void WriteNullableUInt32(Utf8JsonWriter w, string name, uint? value)
    {
        if (value.HasValue) w.WriteNumber(name, value.Value);
        else w.WriteNull(name);
    }

    private static void WriteNullableUInt16(Utf8JsonWriter w, string name, ushort? value)
    {
        if (value.HasValue) w.WriteNumber(name, value.Value);
        else w.WriteNull(name);
    }

    private static void WriteNullableSingle(Utf8JsonWriter w, string name, float? value)
    {
        if (value.HasValue) w.WriteNumber(name, value.Value);
        else w.WriteNull(name);
    }

    private static void WriteNullableBoolean(Utf8JsonWriter w, string name, bool? value)
    {
        if (value.HasValue) w.WriteBoolean(name, value.Value);
        else w.WriteNull(name);
    }

    private static void WriteFloatArray(Utf8JsonWriter w, string name, float[] values)
    {
        w.WriteStartArray(name);
        for (int i = 0; i < values.Length; i++)
        {
            w.WriteNumberValue(values[i]);
        }
        w.WriteEndArray();
    }

    private static void WriteDoubleArray(Utf8JsonWriter w, string name, double[] values)
    {
        w.WriteStartArray(name);
        for (int i = 0; i < values.Length; i++)
        {
            w.WriteNumberValue(values[i]);
        }
        w.WriteEndArray();
    }

    private static void WritePluginParamValue(Utf8JsonWriter w, string name, object? value)
    {
        switch (value)
        {
            case null:
                w.WriteNull(name);
                break;
            case double d:
                w.WriteNumber(name, d);
                break;
            case int i:
                w.WriteNumber(name, i);
                break;
            case long l:
                w.WriteNumber(name, l);
                break;
            case float f:
                w.WriteNumber(name, f);
                break;
            case bool b:
                w.WriteBoolean(name, b);
                break;
            case string s:
                w.WriteString(name, s);
                break;
            case double[] da:
                WriteDoubleArray(w, name, da);
                break;
            case float[] fa:
                WriteFloatArray(w, name, fa);
                break;
            default:
                throw new NotSupportedException($"Unsupported plugin parameter value type: {value.GetType().FullName}");
        }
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
