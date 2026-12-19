using Microsoft.UI.Input;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.System;
using Windows.UI.Core;

namespace SaierWin.Services;

/// <summary>
/// Translates WinUI 3 mouse / Windows Ink pointer events on a <see cref="SwapChainPanel"/>
/// into chronological, pressure-mapped engine input plus SAI2 signature canvas gestures:
/// Space+Drag (pan), Space+Alt+Drag (rotate), Space+Ctrl+Drag (scrubby zoom),
/// Ctrl+Alt+Drag (live brush resize), and Right-Click / Barrel button (quick eyedropper).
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
    private bool _isRightEyedropper;
    private bool _isDrawing;

    private double _lastX;
    private double _lastY;
    private float _zoomAnchorX;
    private float _zoomAnchorY;
    private double _resizeStartX;
    private float _resizeStartRadius;

    public bool SpaceHeld
    {
        get => _spaceHeld;
        set => _spaceHeld = value;
    }

    public Func<float>? GetBrushRadius { get; set; }
    public Action<float>? OnLiveBrushRadiusDrag { get; set; }

    public CanvasInputController(SwapChainPanel panel, StudioSession session)
    {
        _panel = panel;
        _session = session;
    }

    public void HandlePointerPressed(PointerRoutedEventArgs e)
    {
        if (!_session.HasValidHandle)
        {
            return;
        }

        _panel.CapturePointer(e.Pointer);
        var pt = e.GetCurrentPoint(_panel);
        var (shift, alt, ctrl) = ReadModifiers(e.KeyModifiers);
        SyncModifiers(shift, alt, ctrl, _spaceHeld);

        // SAI2 Space + Alt + Drag = Rotate canvas
        if (_spaceHeld && alt && (pt.Properties.IsLeftButtonPressed || pt.PointerDeviceType == PointerDeviceType.Pen))
        {
            _isRotating = true;
            _lastX = pt.Position.X;
            _lastY = pt.Position.Y;
            e.Handled = true;
            return;
        }

        // SAI2 Space + Ctrl + Drag = Scrubby zoom around press point
        if (_spaceHeld && ctrl && (pt.Properties.IsLeftButtonPressed || pt.PointerDeviceType == PointerDeviceType.Pen))
        {
            _isScrubbyZooming = true;
            _lastX = pt.Position.X;
            _zoomAnchorX = (float)pt.Position.X;
            _zoomAnchorY = (float)pt.Position.Y;
            e.Handled = true;
            return;
        }

        // Space or Middle mouse = Pan canvas
        if (_spaceHeld || pt.Properties.IsMiddleButtonPressed)
        {
            _isPanning = true;
            _lastX = pt.Position.X;
            _lastY = pt.Position.Y;
            e.Handled = true;
            return;
        }

        // SAI2 Ctrl + Alt + Horizontal Drag = Live brush size resize
        if (ctrl && alt && (pt.Properties.IsLeftButtonPressed || pt.PointerDeviceType == PointerDeviceType.Pen))
        {
            _isResizingBrush = true;
            _resizeStartX = pt.Position.X;
            _resizeStartRadius = GetBrushRadius?.Invoke() ?? 8f;
            e.Handled = true;
            return;
        }

        // Right-click or stylus barrel button = Quick eyedropper pick
        if (pt.Properties.IsRightButtonPressed || (pt.PointerDeviceType == PointerDeviceType.Pen && pt.Properties.IsBarrelButtonPressed))
        {
            _isRightEyedropper = true;
            SyncModifiers(shift, alt: true, ctrl, space: false);
            _session.PointerBegin((float)pt.Position.X, (float)pt.Position.Y, 1f, pt.Timestamp / 1000.0);
            e.Handled = true;
            return;
        }

        if (pt.Properties.IsLeftButtonPressed || pt.PointerDeviceType == PointerDeviceType.Pen)
        {
            _isDrawing = true;
            ApplyTilt(pt);
            float pressure = _session.MapPenPressure(ExtractPressure(pt));
            _session.PointerBegin((float)pt.Position.X, (float)pt.Position.Y, pressure, pt.Timestamp / 1000.0);
            e.Handled = true;
        }
    }

    public void HandlePointerMoved(PointerRoutedEventArgs e)
    {
        if (!_session.HasValidHandle)
        {
            return;
        }

        var (shift, alt, ctrl) = ReadModifiers(e.KeyModifiers);
        var cur = e.GetCurrentPoint(_panel);

        if (_isRotating)
        {
            float dx = (float)(cur.Position.X - _lastX);
            _lastX = cur.Position.X;
            _lastY = cur.Position.Y;
            if (MathF.Abs(dx) > 0.01f)
            {
                _session.RotateByRad(dx * 0.0085f);
            }
            e.Handled = true;
            return;
        }

        if (_isScrubbyZooming)
        {
            float dx = (float)(cur.Position.X - _lastX);
            _lastX = cur.Position.X;
            if (MathF.Abs(dx) > 0.01f)
            {
                _session.ZoomAt(_zoomAnchorX, _zoomAnchorY, MathF.Exp(dx * 0.006f));
            }
            e.Handled = true;
            return;
        }

        if (_isPanning)
        {
            float dx = (float)(cur.Position.X - _lastX);
            float dy = (float)(cur.Position.Y - _lastY);
            _lastX = cur.Position.X;
            _lastY = cur.Position.Y;
            _session.PanBy(dx, dy);
            e.Handled = true;
            return;
        }

        if (_isResizingBrush)
        {
            float dx = (float)(cur.Position.X - _resizeStartX);
            float nextRadius = Math.Clamp(_resizeStartRadius * MathF.Exp(dx * 0.008f), 0.5f, 256f);
            OnLiveBrushRadiusDrag?.Invoke(nextRadius);
            e.Handled = true;
            return;
        }

        if (_isRightEyedropper)
        {
            SyncModifiers(shift, alt: true, ctrl, space: false);
            _session.PointerMove((float)cur.Position.X, (float)cur.Position.Y, 1f, cur.Timestamp / 1000.0);
            e.Handled = true;
            return;
        }

        SyncModifiers(shift, alt, ctrl, _spaceHeld);
        if (_isDrawing)
        {
            // GetIntermediatePoints returns samples in reverse chronological order (newest first).
            var pts = e.GetIntermediatePoints(_panel);
            for (int i = pts.Count - 1; i >= 0; i--)
            {
                var pt = pts[i];
                ApplyTilt(pt);
                float pressure = _session.MapPenPressure(ExtractPressure(pt));
                _session.PointerMove((float)pt.Position.X, (float)pt.Position.Y, pressure, pt.Timestamp / 1000.0);
            }
            e.Handled = true;
        }
        else
        {
            _session.PointerHover((float)cur.Position.X, (float)cur.Position.Y);
        }
    }

    public void HandlePointerReleased(PointerRoutedEventArgs e)
    {
        if (!_session.HasValidHandle)
        {
            return;
        }

        _isPanning = false;
        _isRotating = false;
        _isScrubbyZooming = false;
        _isResizingBrush = false;

        if (_isRightEyedropper)
        {
            _isRightEyedropper = false;
            _session.PointerEnd();
            var (shift, alt, ctrl) = ReadModifiers(e.KeyModifiers);
            SyncModifiers(shift, alt, ctrl, _spaceHeld);
        }
        else if (_isDrawing)
        {
            _isDrawing = false;
            _session.PointerEnd();
        }
        _panel.ReleasePointerCapture(e.Pointer);
        e.Handled = true;
    }

    public void HandlePointerExited()
    {
        if (_session.HasValidHandle && !_isDrawing && !_isRightEyedropper)
        {
            _session.PointerLeave();
        }
    }

    public void HandlePointerWheelChanged(PointerRoutedEventArgs e)
    {
        if (!_session.HasValidHandle)
        {
            return;
        }

        var pt = e.GetCurrentPoint(_panel);
        int delta = pt.Properties.MouseWheelDelta;
        if (delta == 0)
        {
            return;
        }

        float factor = delta > 0 ? 1.12f : 1f / 1.12f;
        _session.ZoomAt((float)pt.Position.X, (float)pt.Position.Y, factor);
        e.Handled = true;
    }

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

    private static float ExtractPressure(PointerPoint pt)
        => pt.PointerDeviceType == PointerDeviceType.Pen
            ? Math.Clamp(pt.Properties.Pressure, 0f, 1f)
            : 1f;

    private void ApplyTilt(PointerPoint pt)
    {
        if (pt.PointerDeviceType == PointerDeviceType.Pen)
        {
            _session.SetPenTilt(pt.Properties.XTilt, pt.Properties.YTilt);
        }
        else
        {
            _session.SetPenTilt(0f, 0f);
        }
    }
}
