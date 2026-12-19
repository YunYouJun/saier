using System.Collections.ObjectModel;
using System.IO;
using System.Runtime.InteropServices.WindowsRuntime;
using System.Text.Json;
using Microsoft.UI.Input;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using SaierWin.Interop;
using SaierWin.Models;
using Windows.Graphics;
using Windows.Storage.Pickers;
using Windows.System;
using Windows.UI;
using WinRT.Interop;

namespace SaierWin;

internal sealed class LayerRowViewModel
{
    public ulong Id { get; init; }
    public string Name { get; init; } = "";
    public bool Visible { get; init; }
    public float Opacity { get; init; }
    public string BlendMode { get; init; } = "normal";
    public bool LockAlpha { get; init; }
    public bool ClippingMask { get; init; }
    public string MetaText => $"{BlendMode} · {Math.Round(Opacity * 100f)}%";
}

public sealed partial class MainWindow : Window
{
    private nint _handle;
    private bool _surfaceAttached;
    private bool _renderingHooked;
    private bool _suppressUiEvents;
    private bool _isPanning;
    private bool _spaceHeld;
    private bool _isDrawing;
    private bool _focusMode;
    private bool _allowClose;
    private bool _closingPromptOpen;
    private bool _hasUnsavedChanges;
    private string? _currentProjectPath;
    private ulong _lastStateRevision;
    private ulong _lastViewportRevision;
    private ulong _lastNavigatorRevision;
    private ulong? _activeLayerId;
    private float _currentBrushRadius = 8f;
    private double _lastPanX;
    private double _lastPanY;
    private long _lastBackgroundPollTick;
    private WriteableBitmap? _navigatorBitmap;

    private readonly ObservableCollection<LayerRowViewModel> _layerRows = [];

    public MainWindow()
    {
        InitializeComponent();
        LayerListView.ItemsSource = _layerRows;

        ExtendsContentIntoTitleBar = true;
        SetTitleBar(TitleDragArea);
        AppWindow.Resize(new SizeInt32(1360, 860));
        AppWindow.Closing += OnAppWindowClosing;
        Closed += OnWindowClosed;

        _handle = StudioFfi.saier_studio_create();
        SyncStateFromEngine(force: true);
    }

    private void OnCanvasLoaded(object sender, RoutedEventArgs e)
    {
        EnsureSurfaceAttached();
        if (!_renderingHooked)
        {
            CompositionTarget.Rendering += OnCompositionRendering;
            _renderingHooked = true;
        }
    }

    private void OnCanvasSizeChanged(object sender, SizeChangedEventArgs e)
    {
        UpdateCanvasSize();
    }

    private void OnCanvasScaleChanged(SwapChainPanel sender, object args)
    {
        UpdateCanvasSize();
    }

    private void EnsureSurfaceAttached()
    {
        if (_surfaceAttached || _handle == 0)
        {
            return;
        }

        float logicalW = (float)Math.Max(1.0, CanvasPanel.ActualWidth);
        float logicalH = (float)Math.Max(1.0, CanvasPanel.ActualHeight);
        uint pixelW = (uint)Math.Max(1.0, Math.Round(logicalW * CanvasPanel.CompositionScaleX));
        uint pixelH = (uint)Math.Max(1.0, Math.Round(logicalH * CanvasPanel.CompositionScaleY));
        if (logicalW < 2f || logicalH < 2f)
        {
            return;
        }

        _surfaceAttached = StudioFfi.AttachSwapChainPanel(_handle, CanvasPanel, pixelW, pixelH, logicalW, logicalH);
        if (_surfaceAttached)
        {
            StudioFfi.saier_studio_render_frame(_handle);
            SyncStateFromEngine(force: true);
        }
    }

    private void UpdateCanvasSize()
    {
        if (_handle == 0)
        {
            return;
        }

        if (!_surfaceAttached)
        {
            EnsureSurfaceAttached();
            return;
        }

        float logicalW = (float)Math.Max(1.0, CanvasPanel.ActualWidth);
        float logicalH = (float)Math.Max(1.0, CanvasPanel.ActualHeight);
        uint pixelW = (uint)Math.Max(1.0, Math.Round(logicalW * CanvasPanel.CompositionScaleX));
        uint pixelH = (uint)Math.Max(1.0, Math.Round(logicalH * CanvasPanel.CompositionScaleY));
        StudioFfi.saier_studio_resize_viewport(_handle, pixelW, pixelH, logicalW, logicalH);
    }

    private void OnCompositionRendering(object? sender, object e)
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
            SyncStateFromEngine(force: false);
        }
        else if (StudioFfi.saier_studio_get_viewport_state(_handle, out var vp) && vp.ViewportRevision != _lastViewportRevision)
        {
            _lastViewportRevision = vp.ViewportRevision;
            ZoomTextButton.Content = $"{Math.Round(vp.Zoom * 100f)}%";
            _suppressUiEvents = true;
            FlipHButton.IsChecked = vp.FlipH;
            _suppressUiEvents = false;
        }
    }

    private void SyncStateFromEngine(bool force)
    {
        if (_handle == 0)
        {
            return;
        }

        ulong rev = StudioFfi.saier_studio_get_state_revision(_handle);
        if (!force && rev == _lastStateRevision)
        {
            return;
        }

        string? json = StudioFfi.CopyStateJson(_handle);
        if (string.IsNullOrEmpty(json))
        {
            return;
        }

        StudioSnapshot? snap = JsonSerializer.Deserialize<StudioSnapshot>(json);
        if (snap is null)
        {
            return;
        }

        _lastStateRevision = rev;
        _hasUnsavedChanges = snap.HasUnsavedChanges;
        _currentProjectPath = snap.CurrentProjectPath;
        _activeLayerId = snap.ActiveLayerId;

        _suppressUiEvents = true;
        try
        {
            string docName = string.IsNullOrWhiteSpace(snap.CurrentProjectPath)
                ? "未命名画布"
                : Path.GetFileName(snap.CurrentProjectPath);
            DocTitleText.Text = $"{docName}  ({snap.CanvasWidth}×{snap.CanvasHeight})";
            UnsavedDot.Visibility = snap.HasUnsavedChanges ? Visibility.Visible : Visibility.Collapsed;

            UndoButton.IsEnabled = snap.CanUndo;
            RedoButton.IsEnabled = snap.CanRedo;

            RootGrid.RequestedTheme = snap.DarkTheme ? ElementTheme.Dark : ElementTheme.Light;
            ThemeIcon.Glyph = snap.DarkTheme ? "\uE706" : "\uE708";
            ApplyTitleBarTheme(snap.DarkTheme);

            SelectToolToggle(snap.Tool);

            _currentBrushRadius = Math.Clamp(snap.BrushRadius, 1f, 200f);
            BrushSizeSlider.Value = _currentBrushRadius;
            BrushSizeValueText.Text = $"{snap.BrushRadius:0.#} px";
            BrushOpacitySlider.Value = Math.Clamp(snap.BrushOpacity * 100f, 1f, 100f);
            BrushOpacityValueText.Text = $"{Math.Round(snap.BrushOpacity * 100f)}%";
            BrushHardnessSlider.Value = Math.Clamp(snap.BrushHardness * 100f, 0f, 100f);
            BrushHardnessValueText.Text = $"{Math.Round(snap.BrushHardness * 100f)}%";

            if (snap.Color.Length >= 3)
            {
                StudioColorPicker.Color = Color.FromArgb(
                    255,
                    (byte)Math.Clamp(Math.Round(snap.Color[0] * 255f), 0, 255),
                    (byte)Math.Clamp(Math.Round(snap.Color[1] * 255f), 0, 255),
                    (byte)Math.Clamp(Math.Round(snap.Color[2] * 255f), 0, 255));
            }

            ZoomTextButton.Content = $"{Math.Round(snap.Zoom * 100f)}%";
            FlipHButton.IsChecked = snap.FlipH;

            _layerRows.Clear();
            int selectedIndex = -1;
            for (int i = 0; i < snap.Layers.Count; i++)
            {
                var l = snap.Layers[i];
                _layerRows.Add(new LayerRowViewModel
                {
                    Id = l.Id,
                    Name = l.Name,
                    Visible = l.Visible,
                    Opacity = l.Opacity,
                    BlendMode = l.BlendMode,
                    LockAlpha = l.LockAlpha,
                    ClippingMask = l.ClippingMask,
                });
                if (l.IsActive || (snap.ActiveLayerId.HasValue && l.Id == snap.ActiveLayerId.Value))
                {
                    selectedIndex = i;
                }
            }
            if (selectedIndex >= 0 && selectedIndex < _layerRows.Count)
            {
                LayerListView.SelectedIndex = selectedIndex;
                var active = _layerRows[selectedIndex];
                LayerOpacitySlider.Value = Math.Clamp(active.Opacity * 100f, 0f, 100f);
                LayerOpacityValueText.Text = $"{Math.Round(active.Opacity * 100f)}%";
                LockAlphaButton.IsChecked = active.LockAlpha;
                ClippingButton.IsChecked = active.ClippingMask;
                SelectBlendMode(active.BlendMode);
            }

            if (force || snap.NavigatorRev != _lastNavigatorRevision)
            {
                _lastNavigatorRevision = snap.NavigatorRev;
                RefreshNavigatorBitmap();
            }
        }
        finally
        {
            _suppressUiEvents = false;
        }
    }

    private void ApplyTitleBarTheme(bool dark)
    {
        var tb = AppWindow.TitleBar;
        if (dark)
        {
            tb.ButtonForegroundColor = Color.FromArgb(255, 240, 242, 246);
            tb.ButtonHoverForegroundColor = Color.FromArgb(255, 255, 255, 255);
            tb.ButtonHoverBackgroundColor = Color.FromArgb(28, 255, 255, 255);
            tb.ButtonPressedBackgroundColor = Color.FromArgb(44, 255, 255, 255);
            tb.ButtonInactiveForegroundColor = Color.FromArgb(255, 140, 146, 158);
        }
        else
        {
            tb.ButtonForegroundColor = Color.FromArgb(255, 29, 30, 34);
            tb.ButtonHoverForegroundColor = Color.FromArgb(255, 0, 0, 0);
            tb.ButtonHoverBackgroundColor = Color.FromArgb(18, 0, 0, 0);
            tb.ButtonPressedBackgroundColor = Color.FromArgb(32, 0, 0, 0);
            tb.ButtonInactiveForegroundColor = Color.FromArgb(255, 120, 122, 130);
        }
    }

    private void SelectBlendMode(string blendMode)
    {
        for (int i = 0; i < LayerBlendCombo.Items.Count; i++)
        {
            if (LayerBlendCombo.Items[i] is ComboBoxItem item && item.Tag is string tag && tag == blendMode)
            {
                LayerBlendCombo.SelectedIndex = i;
                return;
            }
        }
        LayerBlendCombo.SelectedIndex = 0;
    }

    private void RefreshNavigatorBitmap()
    {
        var data = StudioFfi.CopyNavigatorBgra(_handle);
        if (data is null)
        {
            return;
        }
        var (bgra, w, h) = data.Value;
        if (_navigatorBitmap is null || _navigatorBitmap.PixelWidth != w || _navigatorBitmap.PixelHeight != h)
        {
            _navigatorBitmap = new WriteableBitmap(w, h);
            NavigatorImage.Source = _navigatorBitmap;
        }
        using var stream = _navigatorBitmap.PixelBuffer.AsStream();
        stream.Position = 0;
        stream.Write(bgra, 0, bgra.Length);
        _navigatorBitmap.Invalidate();
    }

    private void SelectToolToggle(string tool)
    {
        ToolPen.IsChecked = tool == "pen";
        ToolPencil.IsChecked = tool == "pencil";
        ToolWatercolor.IsChecked = tool == "watercolor";
        ToolEraser.IsChecked = tool == "eraser";
        ToolEyedropper.IsChecked = tool == "eyedropper";
        ToolFill.IsChecked = tool == "flood_fill";
        ToolSelect.IsChecked = tool == "select_rect";
    }

    private void SendCommand(object command)
    {
        if (_handle == 0)
        {
            return;
        }

        string json = JsonSerializer.Serialize(command);
        StudioFfi.DispatchCommandJson(_handle, json);
        SyncStateFromEngine(force: false);
    }

    private void UpdateModifiers(VirtualKeyModifiers mods)
    {
        if (_handle == 0)
        {
            return;
        }

        StudioFfi.saier_studio_set_modifiers(
            _handle,
            mods.HasFlag(VirtualKeyModifiers.Shift),
            mods.HasFlag(VirtualKeyModifiers.Menu),
            mods.HasFlag(VirtualKeyModifiers.Control),
            false,
            _spaceHeld);
    }

    private static float ExtractPressure(PointerPoint pt)
    {
        if (pt.PointerDeviceType == PointerDeviceType.Pen)
        {
            return Math.Clamp(pt.Properties.Pressure, 0f, 1f);
        }
        return 1.0f;
    }

    private void ApplyPenTilt(PointerPoint pt)
    {
        if (pt.PointerDeviceType == PointerDeviceType.Pen)
        {
            StudioFfi.saier_studio_set_pen_tilt(_handle, pt.Properties.XTilt, pt.Properties.YTilt);
        }
    }

    private void OnCanvasPointerPressed(object sender, PointerRoutedEventArgs e)
    {
        if (_handle == 0)
        {
            return;
        }

        CanvasPanel.CapturePointer(e.Pointer);
        var pt = e.GetCurrentPoint(CanvasPanel);
        UpdateModifiers(e.KeyModifiers);

        if (_spaceHeld || pt.Properties.IsMiddleButtonPressed)
        {
            _isPanning = true;
            _lastPanX = pt.Position.X;
            _lastPanY = pt.Position.Y;
            e.Handled = true;
            return;
        }

        if (pt.Properties.IsLeftButtonPressed || pt.PointerDeviceType == PointerDeviceType.Pen)
        {
            _isDrawing = true;
            ApplyPenTilt(pt);
            float pressure = StudioFfi.saier_studio_map_pen_pressure(_handle, ExtractPressure(pt));
            double tsMs = pt.Timestamp / 1000.0;
            StudioFfi.saier_studio_pointer_begin(_handle, (float)pt.Position.X, (float)pt.Position.Y, pressure, tsMs);
            e.Handled = true;
        }
    }

    private void OnCanvasPointerMoved(object sender, PointerRoutedEventArgs e)
    {
        if (_handle == 0)
        {
            return;
        }

        UpdateModifiers(e.KeyModifiers);
        var cur = e.GetCurrentPoint(CanvasPanel);

        if (_isPanning)
        {
            float dx = (float)(cur.Position.X - _lastPanX);
            float dy = (float)(cur.Position.Y - _lastPanY);
            _lastPanX = cur.Position.X;
            _lastPanY = cur.Position.Y;
            StudioFfi.saier_studio_pan_by(_handle, dx, dy);
            e.Handled = true;
            return;
        }

        if (_isDrawing)
        {
            // GetIntermediatePoints returns points in reverse chronological order (newest first).
            var pts = e.GetIntermediatePoints(CanvasPanel);
            for (int i = pts.Count - 1; i >= 0; i--)
            {
                var pt = pts[i];
                ApplyPenTilt(pt);
                float pressure = StudioFfi.saier_studio_map_pen_pressure(_handle, ExtractPressure(pt));
                double tsMs = pt.Timestamp / 1000.0;
                StudioFfi.saier_studio_pointer_move(_handle, (float)pt.Position.X, (float)pt.Position.Y, pressure, tsMs);
            }
            e.Handled = true;
        }
        else
        {
            StudioFfi.saier_studio_pointer_hover(_handle, (float)cur.Position.X, (float)cur.Position.Y);
        }
    }

    private void OnCanvasPointerReleased(object sender, PointerRoutedEventArgs e)
    {
        if (_handle == 0)
        {
            return;
        }

        if (_isPanning)
        {
            _isPanning = false;
        }
        if (_isDrawing)
        {
            _isDrawing = false;
            StudioFfi.saier_studio_pointer_end(_handle);
        }
        CanvasPanel.ReleasePointerCapture(e.Pointer);
        e.Handled = true;
    }

    private void OnCanvasPointerExited(object sender, PointerRoutedEventArgs e)
    {
        if (_handle != 0 && !_isDrawing)
        {
            StudioFfi.saier_studio_pointer_leave(_handle);
        }
    }

    private void OnCanvasPointerWheelChanged(object sender, PointerRoutedEventArgs e)
    {
        if (_handle == 0)
        {
            return;
        }

        var pt = e.GetCurrentPoint(CanvasPanel);
        int delta = pt.Properties.MouseWheelDelta;
        if (delta == 0)
        {
            return;
        }

        float factor = delta > 0 ? 1.12f : 1f / 1.12f;
        StudioFfi.saier_studio_zoom_at(_handle, (float)pt.Position.X, (float)pt.Position.Y, factor);
        e.Handled = true;
    }

    private void OnRootKeyDown(object sender, KeyRoutedEventArgs e)
    {
        var ctrl = InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Control)
            .HasFlag(Windows.UI.Core.CoreVirtualKeyStates.Down);
        var shift = InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Shift)
            .HasFlag(Windows.UI.Core.CoreVirtualKeyStates.Down);

        if (e.Key == VirtualKey.Space)
        {
            _spaceHeld = true;
        }
        else if (e.Key == VirtualKey.Tab)
        {
            ToggleFocusMode();
            e.Handled = true;
        }
        else if (ctrl && e.Key == VirtualKey.Z)
        {
            SendCommand(shift ? new { type = "redo" } : new { type = "undo" });
            e.Handled = true;
        }
        else if (ctrl && e.Key == VirtualKey.Y)
        {
            SendCommand(new { type = "redo" });
            e.Handled = true;
        }
        else if (ctrl && e.Key == VirtualKey.S)
        {
            _ = SaveProjectAsync(forceSaveAs: shift);
            e.Handled = true;
        }
        else if (ctrl && e.Key == VirtualKey.Number0)
        {
            StudioFfi.saier_studio_center_canvas(_handle);
            e.Handled = true;
        }
        else if (ctrl && e.Key == VirtualKey.Number1)
        {
            SendCommand(new { type = "zoom_actual_pixels" });
            e.Handled = true;
        }
        else if (!ctrl)
        {
            switch (e.Key)
            {
                case VirtualKey.B:
                    SendCommand(new { type = "select_tool", tool = "pen" });
                    break;
                case VirtualKey.P:
                    SendCommand(new { type = "select_tool", tool = "pencil" });
                    break;
                case VirtualKey.E:
                    SendCommand(new { type = "select_tool", tool = "eraser" });
                    break;
                case VirtualKey.I:
                    SendCommand(new { type = "select_tool", tool = "eyedropper" });
                    break;
                case VirtualKey.G:
                    SendCommand(new { type = "select_tool", tool = "flood_fill" });
                    break;
                case VirtualKey.M:
                    SendCommand(new { type = "select_tool", tool = "select_rect" });
                    break;
                case VirtualKey.X:
                    SendCommand(new { type = "swap_colors" });
                    break;
                case VirtualKey.H:
                    SendCommand(new { type = "toggle_flip_horizontal" });
                    break;
                case (VirtualKey)219: // '['
                    SendCommand(new { type = "set_brush_radius", value = Math.Max(1f, _currentBrushRadius - 2f) });
                    break;
                case (VirtualKey)221: // ']'
                    SendCommand(new { type = "set_brush_radius", value = Math.Min(200f, _currentBrushRadius + 2f) });
                    break;
            }
        }
    }

    private void OnRootKeyUp(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key == VirtualKey.Space)
        {
            _spaceHeld = false;
        }
    }

    private void ToggleFocusMode()
    {
        _focusMode = !_focusMode;
        var vis = _focusMode ? Visibility.Collapsed : Visibility.Visible;
        LeftDock.Visibility = vis;
        RightDock.Visibility = vis;
    }

    private void OnToolClick(object sender, RoutedEventArgs e)
    {
        if (sender is ToggleButton btn && btn.Tag is string tool)
        {
            SendCommand(new { type = "select_tool", tool });
        }
    }

    private void OnColorChanged(ColorPicker sender, ColorChangedEventArgs args)
    {
        if (_suppressUiEvents)
        {
            return;
        }

        var c = args.NewColor;
        SendCommand(new
        {
            type = "set_color",
            rgba = new[] { c.R / 255f, c.G / 255f, c.B / 255f, 1f },
        });
    }

    private void OnQuickSwatchClick(object sender, RoutedEventArgs e)
    {
        if (sender is not Button btn || btn.Tag is not string hex || hex.Length != 7)
        {
            return;
        }

        byte r = Convert.ToByte(hex[1..3], 16);
        byte g = Convert.ToByte(hex[3..5], 16);
        byte b = Convert.ToByte(hex[5..7], 16);
        StudioColorPicker.Color = Color.FromArgb(255, r, g, b);
    }

    private void OnBrushSizeChanged(object sender, RangeBaseValueChangedEventArgs e)
    {
        if (_suppressUiEvents)
        {
            return;
        }
        float v = (float)e.NewValue;
        BrushSizeValueText.Text = $"{v:0.#} px";
        SendCommand(new { type = "set_brush_radius", value = v });
    }

    private void OnBrushOpacityChanged(object sender, RangeBaseValueChangedEventArgs e)
    {
        if (_suppressUiEvents)
        {
            return;
        }
        float pct = (float)e.NewValue;
        BrushOpacityValueText.Text = $"{Math.Round(pct)}%";
        SendCommand(new { type = "set_brush_opacity", value = pct / 100f });
    }

    private void OnBrushHardnessChanged(object sender, RangeBaseValueChangedEventArgs e)
    {
        if (_suppressUiEvents)
        {
            return;
        }
        float pct = (float)e.NewValue;
        BrushHardnessValueText.Text = $"{Math.Round(pct)}%";
        SendCommand(new { type = "set_brush_hardness", value = pct / 100f });
    }

    private void OnAddLayerClick(object sender, RoutedEventArgs e) => SendCommand(new { type = "add_raster_layer" });

    private void OnDeleteLayerClick(object sender, RoutedEventArgs e)
    {
        if (_activeLayerId is ulong id)
        {
            SendCommand(new { type = "delete_layer", id });
        }
    }

    private void OnLayerSelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_suppressUiEvents || LayerListView.SelectedItem is not LayerRowViewModel row)
        {
            return;
        }
        SendCommand(new { type = "select_layer", id = row.Id });
    }

    private void OnLayerVisibleToggle(object sender, RoutedEventArgs e)
    {
        if (_suppressUiEvents || sender is not CheckBox cb || cb.Tag is not ulong id)
        {
            return;
        }
        SendCommand(new { type = "set_layer_visible", id, visible = cb.IsChecked == true });
    }

    private void OnLayerOpacityChanged(object sender, RangeBaseValueChangedEventArgs e)
    {
        if (_suppressUiEvents || _activeLayerId is not ulong id)
        {
            return;
        }
        float pct = (float)e.NewValue;
        LayerOpacityValueText.Text = $"{Math.Round(pct)}%";
        SendCommand(new { type = "set_layer_opacity", id, opacity = pct / 100f });
    }

    private void OnLayerBlendChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_suppressUiEvents || _activeLayerId is not ulong id)
        {
            return;
        }
        if (LayerBlendCombo.SelectedItem is ComboBoxItem item && item.Tag is string mode)
        {
            SendCommand(new { type = "set_layer_blend_mode", id, blend_mode = mode });
        }
    }

    private void OnToggleLockAlphaClick(object sender, RoutedEventArgs e)
    {
        if (_suppressUiEvents || _activeLayerId is not ulong id)
        {
            return;
        }
        SendCommand(new { type = "set_layer_lock_alpha", id, locked = LockAlphaButton.IsChecked == true });
    }

    private void OnToggleClippingClick(object sender, RoutedEventArgs e)
    {
        if (_suppressUiEvents || _activeLayerId is not ulong id)
        {
            return;
        }
        SendCommand(new { type = "set_layer_clipping", id, clipping = ClippingButton.IsChecked == true });
    }

    private async void OnExportPngClick(object sender, RoutedEventArgs e)
    {
        var picker = new FileSavePicker { SuggestedFileName = "artwork" };
        InitializeWithWindow.Initialize(picker, WindowNative.GetWindowHandle(this));
        picker.FileTypeChoices.Add("PNG Image", [".png"]);
        var file = await picker.PickSaveFileAsync();
        if (file is not null)
        {
            SendCommand(new { type = "export_png_to", path = file.Path });
        }
    }

    private async void OnExportPsdClick(object sender, RoutedEventArgs e)
    {
        var picker = new FileSavePicker { SuggestedFileName = "artwork" };
        InitializeWithWindow.Initialize(picker, WindowNative.GetWindowHandle(this));
        picker.FileTypeChoices.Add("Adobe Photoshop PSD", [".psd"]);
        var file = await picker.PickSaveFileAsync();
        if (file is not null)
        {
            SendCommand(new { type = "export_psd_to", path = file.Path });
        }
    }

    private void OnUndoClick(object sender, RoutedEventArgs e) => SendCommand(new { type = "undo" });
    private void OnRedoClick(object sender, RoutedEventArgs e) => SendCommand(new { type = "redo" });
    private void OnFitCanvasClick(object sender, RoutedEventArgs e) => StudioFfi.saier_studio_center_canvas(_handle);
    private void OnActualPixelsClick(object sender, RoutedEventArgs e) => SendCommand(new { type = "zoom_actual_pixels" });
    private void OnFlipHClick(object sender, RoutedEventArgs e) => SendCommand(new { type = "toggle_flip_horizontal" });
    private void OnToggleFocusClick(object sender, RoutedEventArgs e) => ToggleFocusMode();
    private void OnToggleThemeClick(object sender, RoutedEventArgs e) => SendCommand(new { type = "toggle_theme" });
    private void OnNewCanvasClick(object sender, RoutedEventArgs e) => SendCommand(new { type = "new_canvas", width = 1024u, height = 1024u });

    private async void OnOpenProjectClick(object sender, RoutedEventArgs e)
    {
        var picker = new FileOpenPicker();
        InitializeWithWindow.Initialize(picker, WindowNative.GetWindowHandle(this));
        picker.FileTypeFilter.Add(".saier");
        picker.FileTypeFilter.Add(".psd");
        picker.FileTypeFilter.Add(".png");
        var file = await picker.PickSingleFileAsync();
        if (file is not null)
        {
            SendCommand(new { type = "load_project_from", path = file.Path });
        }
    }

    private async void OnSaveProjectClick(object sender, RoutedEventArgs e) => await SaveProjectAsync(forceSaveAs: false);
    private async void OnSaveProjectAsClick(object sender, RoutedEventArgs e) => await SaveProjectAsync(forceSaveAs: true);

    private async Task<bool> SaveProjectAsync(bool forceSaveAs)
    {
        if (!forceSaveAs && !string.IsNullOrWhiteSpace(_currentProjectPath))
        {
            SendCommand(new { type = "save_project" });
            return !_hasUnsavedChanges;
        }

        var picker = new FileSavePicker
        {
            SuggestedFileName = "untitled",
        };
        InitializeWithWindow.Initialize(picker, WindowNative.GetWindowHandle(this));
        picker.FileTypeChoices.Add("Saier Project", [".saier"]);
        var file = await picker.PickSaveFileAsync();
        if (file is null)
        {
            return false;
        }
        SendCommand(new { type = "save_project_as", path = file.Path });
        return true;
    }

    private async void OnAppWindowClosing(AppWindow sender, AppWindowClosingEventArgs args)
    {
        if (_allowClose || !_hasUnsavedChanges)
        {
            return;
        }

        args.Cancel = true;
        if (_closingPromptOpen)
        {
            return;
        }

        _closingPromptOpen = true;
        try
        {
            var dialog = new ContentDialog
            {
                XamlRoot = RootGrid.XamlRoot,
                Title = "退出前是否保存更改？",
                Content = "当前画布有尚未保存的编辑内容。如果不保存，更改将会丢失。",
                PrimaryButtonText = "保存并退出",
                SecondaryButtonText = "不保存",
                CloseButtonText = "取消",
                DefaultButton = ContentDialogButton.Primary,
            };

            var result = await dialog.ShowAsync();
            if (result == ContentDialogResult.Primary)
            {
                if (await SaveProjectAsync(forceSaveAs: false))
                {
                    _allowClose = true;
                    Close();
                }
            }
            else if (result == ContentDialogResult.Secondary)
            {
                _allowClose = true;
                Close();
            }
        }
        finally
        {
            _closingPromptOpen = false;
        }
    }

    private void OnWindowClosed(object sender, WindowEventArgs args)
    {
        if (_renderingHooked)
        {
            CompositionTarget.Rendering -= OnCompositionRendering;
            _renderingHooked = false;
        }

        if (_handle != 0)
        {
            if (_surfaceAttached)
            {
                StudioFfi.saier_studio_detach_surface(_handle);
                _surfaceAttached = false;
            }
            StudioFfi.saier_studio_destroy(_handle);
            _handle = 0;
        }
    }
}
