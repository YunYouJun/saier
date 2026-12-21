using Microsoft.UI.Input;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.System;
using Windows.UI.Core;

namespace SaierWin.Services;

/// <summary>
/// Translates WinUI 3 mouse / Windows Ink pointer packets (from either the 240Hz off-thread
/// <see cref="IndependentCanvasInputService"/>, Wintab packets, or XAML fallback events) into
/// chronological, pressure-mapped engine input with strict per-stroke pointer ownership and
/// unified cancellation.
/// </summary>
internal sealed class CanvasInputController
{
    private readonly SwapChainPanel _panel;
    private readonly StudioSession _session;

    private bool _spaceHeld;
    private bool _isPanning;
    private bool _isRotating;
    private bool _isScrubbyZooming;
    private bool _isResizingBrush;
    private bool _isEyedropperLoupe;
    private bool _isDrawing;
    private uint? _activePointerId;

    private double _lastX;
    private double _lastY;
    private float _zoomAnchorX;
    private float _zoomAnchorY;
    private double _resizeStartX;
    private double _resizeAnchorX;
    private double _resizeAnchorY;
    private float _resizeStartRadius;
    private string? _eraserEndPrevTool;

    private static readonly HashSet<string> BrushFamilyTools =
    [
        "pen", "binary_pen", "pencil", "marker", "watercolor", "airbrush", "smudge", "blur", "eraser"
    ];

    public bool SpaceHeld
    {
        get => _spaceHeld;
        set
        {
            _spaceHeld = value;
            if (_spaceHeld) OnCursorShapeChanged?.Invoke(InputSystemCursorShape.Hand);
            else if (!_isPanning && !_isRotating && !_isScrubbyZooming && !_isResizingBrush)
                OnCursorShapeChanged?.Invoke(InputSystemCursorShape.Cross);
        }
    }

    public Func<float>? GetBrushRadius { get; set; }
    public Func<string>? GetActiveTool { get; set; }
    public Func<bool>? IsWintabActive { get; set; }
    public Action<float>? OnLiveBrushRadiusDrag { get; set; }
    public Action<double, double, bool>? OnCursorMoved { get; set; }
    public Action? OnCursorLeft { get; set; }
    public Action<double, double, float, bool>? OnBrushResizeHudChanged { get; set; }
    public Action<InputSystemCursorShape?>? OnCursorShapeChanged { get; set; }
    /// <summary>
    /// Called before starting a canvas pointer-press interaction.
    /// Returns <c>true</c> if the press should proceed, or <c>false</c> if it was
    /// consumed (e.g. dismissing an open dropdown/flyout or blocked by a modal dialog).
    /// </summary>
    public Func<bool>? OnCanvasFocused { get; set; }

    public CanvasInputController(SwapChainPanel panel, StudioSession session)
    {
        _panel = panel;
        _session = session;
    }

    public void ProcessWintabPacket(CanvasPointerPacket packet)
    {
        if (!_session.HasValidHandle)
        {
            return;
        }
        DispatchOwnedPacket(packet);
    }

    public void ProcessPacket(CanvasPointerPacket packet)
    {
        if (!_session.HasValidHandle)
        {
            return;
        }
        // Single per-stroke ownership: when Wintab is active, suppress Windows pen packets and
        // any non-Wintab press/move/release while Wintab owns the active interaction.
        if (IsWintabActive?.Invoke() == true && (packet.Current.IsPen || _activePointerId == 0x7FFF_0001u))
        {
            return;
        }
        DispatchOwnedPacket(packet);
    }

    public void HandlePointerPressed(PointerRoutedEventArgs e)
    {
        if (!_session.HasValidHandle)
        {
            return;
        }
        var pt = e.GetCurrentPoint(_panel);
        var sample = ToSample(pt);
        if (IsWintabActive?.Invoke() == true && (sample.IsPen || _activePointerId == 0x7FFF_0001u))
        {
            return;
        }
        if (_activePointerId is not null)
        {
            return;
        }
        if (OnCanvasFocused is { } focusCheck && !focusCheck())
        {
            e.Handled = true;
            return;
        }
        if (!_panel.CapturePointer(e.Pointer))
        {
            return;
        }
        HandlePressedCore(pt.PointerId, sample, e.KeyModifiers);
        e.Handled = true;
    }

    public void HandlePointerMoved(PointerRoutedEventArgs e)
    {
        if (!_session.HasValidHandle)
        {
            return;
        }
        var pt = e.GetCurrentPoint(_panel);
        var cur = ToSample(pt);
        if (IsWintabActive?.Invoke() == true && (cur.IsPen || _activePointerId == 0x7FFF_0001u))
        {
            return;
        }
        if (_activePointerId is uint ownerId && ownerId != pt.PointerId)
        {
            return;
        }
        CanvasPointerSample[]? history = null;
        if (_isDrawing)
        {
            var pts = e.GetIntermediatePoints(_panel);
            history = new CanvasPointerSample[pts.Count];
            for (int i = 0; i < pts.Count; i++)
            {
                history[i] = ToSample(pts[pts.Count - 1 - i]);
            }
        }
        if (HandleMoved(pt.PointerId, cur, history, e.KeyModifiers))
        {
            e.Handled = true;
        }
    }

    public void HandlePointerReleased(PointerRoutedEventArgs e)
    {
        if (!_session.HasValidHandle)
        {
            return;
        }
        var pt = e.GetCurrentPoint(_panel);
        if (_activePointerId is uint ownerId && ownerId != pt.PointerId)
        {
            return;
        }
        HandleReleased(e.KeyModifiers);
        _panel.ReleasePointerCapture(e.Pointer);
        e.Handled = true;
    }

    public void HandlePointerExited()
    {
        if (_session.HasValidHandle && _activePointerId is null && !_isDrawing && !_isEyedropperLoupe)
        {
            _session.PointerLeave();
            OnCursorLeft?.Invoke();
            OnCursorShapeChanged?.Invoke(null);
        }
    }

    public void HandlePointerWheelChanged(PointerRoutedEventArgs e)
    {
        if (!_session.HasValidHandle)
        {
            return;
        }

        var sample = ToSample(e.GetCurrentPoint(_panel));
        if (HandleWheel(sample))
        {
            e.Handled = true;
        }
    }

    public void CancelActiveInteraction()
    {
        if (_isResizingBrush)
        {
            OnBrushResizeHudChanged?.Invoke(_resizeAnchorX, _resizeAnchorY, GetBrushRadius?.Invoke() ?? _resizeStartRadius, false);
        }
        if (_isEyedropperLoupe)
        {
            _session.SetEyedropperLoupe(false, 0f, 0f, 0f, 0f, 0f, 0f);
        }
        if (_isDrawing)
        {
            _session.PointerEnd();
        }
        _activePointerId = null;
        _isPanning = false;
        _isRotating = false;
        _isScrubbyZooming = false;
        _isResizingBrush = false;
        _isEyedropperLoupe = false;
        _isDrawing = false;
        _spaceHeld = false;
        _session.SetModifiers(false, false, false, false);
        OnCursorShapeChanged?.Invoke(InputSystemCursorShape.Cross);
    }

    private void DispatchOwnedPacket(CanvasPointerPacket packet)
    {
        switch (packet.Kind)
        {
            case CanvasPointerKind.Pressed:
                if (_activePointerId is null)
                {
                    HandlePressed(packet.PointerId, packet.Current, packet.KeyModifiers);
                }
                break;
            case CanvasPointerKind.Moved:
                if (_activePointerId is null || _activePointerId == packet.PointerId)
                {
                    HandleMoved(packet.PointerId, packet.Current, packet.History, packet.KeyModifiers);
                }
                break;
            case CanvasPointerKind.Released:
                if (_activePointerId is null || _activePointerId == packet.PointerId)
                {
                    HandleReleased(packet.KeyModifiers);
                }
                break;
            case CanvasPointerKind.Canceled:
                if (_activePointerId is null || _activePointerId == packet.PointerId)
                {
                    CancelActiveInteraction();
                }
                break;
            case CanvasPointerKind.Exited:
                HandlePointerExited();
                break;
            case CanvasPointerKind.WheelChanged:
                HandleWheel(packet.Current);
                break;
        }
    }

    internal void ApplyStylusEraserState(bool isEraserEnd)
    {
        string current = GetActiveTool?.Invoke() ?? "";
        if (isEraserEnd)
        {
            if (_eraserEndPrevTool is null && current != "eraser")
            {
                _eraserEndPrevTool = current;
                _session.SelectTool("eraser");
            }
        }
        else if (_eraserEndPrevTool is { } prev)
        {
            _eraserEndPrevTool = null;
            if (current == "eraser")
            {
                _session.SelectTool(prev);
            }
        }
    }

    private void HandlePressed(uint pointerId, CanvasPointerSample pt, VirtualKeyModifiers keyMods)
    {
        if (OnCanvasFocused is { } focusCheck && !focusCheck())
        {
            return;
        }
        HandlePressedCore(pointerId, pt, keyMods);
    }

    private void HandlePressedCore(uint pointerId, CanvasPointerSample pt, VirtualKeyModifiers keyMods)
    {
        var (shift, alt, ctrl) = ReadModifiers(keyMods);
        SyncModifiers(shift, alt, ctrl, _spaceHeld);

        // SAI2 Space + Alt + Drag = Rotate canvas
        if (_spaceHeld && alt && (pt.IsLeftPressed || pt.IsPen))
        {
            _activePointerId = pointerId;
            _isRotating = true;
            _lastX = pt.X;
            _lastY = pt.Y;
            OnCursorShapeChanged?.Invoke(InputSystemCursorShape.Hand);
            return;
        }

        // SAI2 Space + Ctrl + Drag = Scrubby zoom around press point
        if (_spaceHeld && ctrl && (pt.IsLeftPressed || pt.IsPen))
        {
            _activePointerId = pointerId;
            _isScrubbyZooming = true;
            _lastX = pt.X;
            _zoomAnchorX = (float)pt.X;
            _zoomAnchorY = (float)pt.Y;
            OnCursorShapeChanged?.Invoke(InputSystemCursorShape.Hand);
            return;
        }

        // Space or Middle mouse = Pan canvas
        if (_spaceHeld || pt.IsMiddlePressed)
        {
            _activePointerId = pointerId;
            _isPanning = true;
            _lastX = pt.X;
            _lastY = pt.Y;
            OnCursorShapeChanged?.Invoke(InputSystemCursorShape.Hand);
            return;
        }

        // SAI2 Ctrl + Alt + Horizontal Drag = Live brush size resize
        if (ctrl && alt && (pt.IsLeftPressed || pt.IsPen))
        {
            _activePointerId = pointerId;
            _isResizingBrush = true;
            _resizeStartX = pt.X;
            _resizeAnchorX = pt.X;
            _resizeAnchorY = pt.Y;
            _resizeStartRadius = GetBrushRadius?.Invoke() ?? 8f;
            OnCursorShapeChanged?.Invoke(InputSystemCursorShape.SizeWestEast);
            OnBrushResizeHudChanged?.Invoke(_resizeAnchorX, _resizeAnchorY, _resizeStartRadius, true);
            return;
        }

        if (pt.IsPen)
        {
            ApplyStylusEraserState(pt.IsEraser);
        }

        string activeTool = GetActiveTool?.Invoke() ?? "";
        bool rightOrBarrel = pt.IsRightPressed || (pt.IsPen && pt.IsBarrelPressed);
        bool altEyedropper = alt && !ctrl && !_spaceHeld && (pt.IsLeftPressed || pt.IsPen) && BrushFamilyTools.Contains(activeTool);
        if (rightOrBarrel || altEyedropper || activeTool == "eyedropper")
        {
            _activePointerId = pointerId;
            _isEyedropperLoupe = true;
            SampleEyedropper(pt.X, pt.Y);
            OnCursorMoved?.Invoke(pt.X, pt.Y, false);
            return;
        }

        if (pt.IsLeftPressed || pt.IsPen)
        {
            bool hittingRuler = _session.HitTestRulerHandle((float)pt.X, (float)pt.Y);
            if (shift && !ctrl && !alt && !_spaceHeld && !hittingRuler && BrushFamilyTools.Contains(activeTool))
            {
                ApplyTilt(pt);
                float linePressure = _session.MapPenPressure(pt.Pressure);
                _session.DrawStraightLineTo((float)pt.X, (float)pt.Y, linePressure, pt.TimestampMs);
                OnCursorMoved?.Invoke(pt.X, pt.Y, false);
                return;
            }

            _activePointerId = pointerId;
            _isDrawing = true;
            ApplyTilt(pt);
            float pressure = _session.MapPenPressure(pt.Pressure);
            _session.PointerBegin((float)pt.X, (float)pt.Y, pressure, pt.TimestampMs);
            OnCursorMoved?.Invoke(pt.X, pt.Y, true);
        }
    }

    private bool HandleMoved(uint pointerId, CanvasPointerSample cur, CanvasPointerSample[]? history, VirtualKeyModifiers keyMods)
    {
        var (shift, alt, ctrl) = ReadModifiers(keyMods);

        if (_isRotating)
        {
            float dx = (float)(cur.X - _lastX);
            _lastX = cur.X;
            _lastY = cur.Y;
            if (MathF.Abs(dx) > 0.01f)
            {
                _session.RotateByRad(dx * 0.0085f);
            }
            return true;
        }

        if (_isScrubbyZooming)
        {
            float dx = (float)(cur.X - _lastX);
            _lastX = cur.X;
            if (MathF.Abs(dx) > 0.01f)
            {
                _session.ZoomAt(_zoomAnchorX, _zoomAnchorY, MathF.Exp(dx * 0.006f));
            }
            return true;
        }

        if (_isPanning)
        {
            float dx = (float)(cur.X - _lastX);
            float dy = (float)(cur.Y - _lastY);
            _lastX = cur.X;
            _lastY = cur.Y;
            _session.PanBy(dx, dy);
            return true;
        }

        if (_isResizingBrush)
        {
            float dx = (float)(cur.X - _resizeStartX);
            float nextRadius = Math.Clamp(_resizeStartRadius * MathF.Exp(dx * 0.008f), 0.5f, 256f);
            OnLiveBrushRadiusDrag?.Invoke(nextRadius);
            OnBrushResizeHudChanged?.Invoke(_resizeAnchorX, _resizeAnchorY, nextRadius, true);
            return true;
        }

        if (_isEyedropperLoupe)
        {
            SampleEyedropper(cur.X, cur.Y);
            OnCursorMoved?.Invoke(cur.X, cur.Y, false);
            return true;
        }

        if (cur.IsPen && !_isDrawing)
        {
            ApplyStylusEraserState(cur.IsEraser);
        }

        SyncModifiers(shift, alt, ctrl, _spaceHeld);
        if (_isDrawing)
        {
            if (history is { Length: > 0 })
            {
                for (int i = 0; i < history.Length; i++)
                {
                    var pt = history[i];
                    ApplyTilt(pt);
                    float pressure = _session.MapPenPressure(pt.Pressure);
                    _session.PointerMove((float)pt.X, (float)pt.Y, pressure, pt.TimestampMs);
                }
            }
            else
            {
                ApplyTilt(cur);
                float pressure = _session.MapPenPressure(cur.Pressure);
                _session.PointerMove((float)cur.X, (float)cur.Y, pressure, cur.TimestampMs);
            }
            OnCursorMoved?.Invoke(cur.X, cur.Y, true);
            return true;
        }

        _session.PointerHover((float)cur.X, (float)cur.Y);
        if (_spaceHeld || _session.HitTestRulerHandle((float)cur.X, (float)cur.Y))
        {
            OnCursorShapeChanged?.Invoke(InputSystemCursorShape.Hand);
        }
        else
        {
            OnCursorShapeChanged?.Invoke(InputSystemCursorShape.Cross);
        }
        OnCursorMoved?.Invoke(cur.X, cur.Y, false);
        return false;
    }

    private void HandleReleased(VirtualKeyModifiers keyMods)
    {
        bool wasResizing = _isResizingBrush;
        _activePointerId = null;
        _isPanning = false;
        _isRotating = false;
        _isScrubbyZooming = false;
        _isResizingBrush = false;

        if (wasResizing)
        {
            OnBrushResizeHudChanged?.Invoke(_resizeAnchorX, _resizeAnchorY, GetBrushRadius?.Invoke() ?? _resizeStartRadius, false);
        }

        OnCursorShapeChanged?.Invoke(_spaceHeld ? InputSystemCursorShape.Hand : InputSystemCursorShape.Cross);

        if (_isEyedropperLoupe)
        {
            _isEyedropperLoupe = false;
            _session.SetEyedropperLoupe(false, 0f, 0f, 0f, 0f, 0f, 0f);
            var (shift, alt, ctrl) = ReadModifiers(keyMods);
            SyncModifiers(shift, alt, ctrl, _spaceHeld);
        }
        else if (_isDrawing)
        {
            _isDrawing = false;
            _session.PointerEnd();
        }
    }

    private bool HandleWheel(CanvasPointerSample pt)
    {
        if (pt.WheelDelta == 0)
        {
            return false;
        }
        float factor = pt.WheelDelta > 0 ? 1.12f : 1f / 1.12f;
        _session.ZoomAt((float)pt.X, (float)pt.Y, factor);
        OnCursorMoved?.Invoke(pt.X, pt.Y, _isDrawing);
        return true;
    }

    private void SampleEyedropper(double x, double y)
    {
        if (_session.SampleColorAt((float)x, (float)y, out float[] rgba))
        {
            _session.SetEyedropperLoupe(true, (float)x, (float)y, rgba[0], rgba[1], rgba[2], rgba[3]);
        }
    }

    private static CanvasPointerSample ToSample(PointerPoint pt) => new()
    {
        X = pt.Position.X,
        Y = pt.Position.Y,
        Pressure = pt.PointerDeviceType == PointerDeviceType.Pen
            ? Math.Clamp(pt.Properties.Pressure, 0f, 1f)
            : 1f,
        TiltX = pt.PointerDeviceType == PointerDeviceType.Pen ? pt.Properties.XTilt : 0f,
        TiltY = pt.PointerDeviceType == PointerDeviceType.Pen ? pt.Properties.YTilt : 0f,
        TimestampMs = pt.Timestamp / 1000.0,
        IsPen = pt.PointerDeviceType == PointerDeviceType.Pen,
        IsEraser = pt.PointerDeviceType == PointerDeviceType.Pen && pt.Properties.IsEraser,
        IsBarrelPressed = pt.PointerDeviceType == PointerDeviceType.Pen && pt.Properties.IsBarrelButtonPressed,
        IsLeftPressed = pt.Properties.IsLeftButtonPressed,
        IsRightPressed = pt.Properties.IsRightButtonPressed,
        IsMiddlePressed = pt.Properties.IsMiddleButtonPressed,
        WheelDelta = pt.Properties.MouseWheelDelta,
    };

    private static (bool Shift, bool Alt, bool Ctrl) ReadModifiers(VirtualKeyModifiers eventMods)
    {
        bool shift = eventMods.HasFlag(VirtualKeyModifiers.Shift) ||
            InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Shift).HasFlag(CoreVirtualKeyStates.Down);
        bool alt = eventMods.HasFlag(VirtualKeyModifiers.Menu) ||
            InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Menu).HasFlag(CoreVirtualKeyStates.Down);
        bool ctrl = eventMods.HasFlag(VirtualKeyModifiers.Control) ||
            InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Control).HasFlag(CoreVirtualKeyStates.Down);
        return (shift, alt, ctrl);
    }

    private void SyncModifiers(bool shift, bool alt, bool ctrl, bool space)
        => _session.SetModifiers(shift, alt, ctrl, space);

    private void ApplyTilt(CanvasPointerSample pt)
    {
        if (pt.IsPen)
        {
            _session.SetPenTilt(pt.TiltX, pt.TiltY);
        }
        else
        {
            _session.SetPenTilt(0f, 0f);
        }
    }
}
