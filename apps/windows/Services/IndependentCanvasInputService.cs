using System.Collections.Concurrent;
using Microsoft.UI.Input;
using Microsoft.UI.Xaml.Controls;
using Windows.System;
using DispatcherQueue = Microsoft.UI.Dispatching.DispatcherQueue;
using DispatcherQueueController = Microsoft.UI.Dispatching.DispatcherQueueController;

namespace SaierWin.Services;

internal enum CanvasPointerKind
{
    Pressed,
    Moved,
    Released,
    Exited,
    WheelChanged,
}

internal readonly struct CanvasPointerSample
{
    public double X { get; init; }
    public double Y { get; init; }
    public float Pressure { get; init; }
    public float TiltX { get; init; }
    public float TiltY { get; init; }
    public double TimestampMs { get; init; }
    public bool IsPen { get; init; }
    public bool IsEraser { get; init; }
    public bool IsBarrelPressed { get; init; }
    public bool IsLeftPressed { get; init; }
    public bool IsRightPressed { get; init; }
    public bool IsMiddlePressed { get; init; }
    public int WheelDelta { get; init; }
}

internal readonly struct CanvasPointerPacket
{
    public CanvasPointerKind Kind { get; init; }
    public uint PointerId { get; init; }
    public VirtualKeyModifiers KeyModifiers { get; init; }
    public CanvasPointerSample Current { get; init; }
    public CanvasPointerSample[]? History { get; init; }
}

/// <summary>
/// Hosts a 240Hz+ off-UI-thread <see cref="InputPointerSource"/> via
/// <see cref="SwapChainPanel.CreateCoreIndependentInputSource"/> on a dedicated dispatcher thread,
/// queuing chronological intermediate samples for coalesced UI/engine draining.
/// Falls back silently to standard XAML pointer events if creation fails.
/// </summary>
internal sealed class IndependentCanvasInputService : IDisposable
{
    private readonly SwapChainPanel _panel;
    private readonly DispatcherQueue _uiDispatcher;
    private readonly Action _onPacketsReady;
    private readonly ConcurrentQueue<CanvasPointerPacket> _queue = new();

    private DispatcherQueueController? _inputController;
    private InputPointerSource? _source;
    private int _drainScheduled;
    private bool _disposed;

    public bool IsActive { get; private set; }

    public IndependentCanvasInputService(
        SwapChainPanel panel,
        DispatcherQueue uiDispatcher,
        Action onPacketsReady)
    {
        _panel = panel;
        _uiDispatcher = uiDispatcher;
        _onPacketsReady = onPacketsReady;
    }

    public bool Start()
    {
        if (IsActive || _disposed)
        {
            return IsActive;
        }

        try
        {
            _inputController = DispatcherQueueController.CreateOnDedicatedThread();
            using var ready = new ManualResetEventSlim(false);
            bool ok = false;

            _inputController.DispatcherQueue.TryEnqueue(() =>
            {
                try
                {
                    var kinds =
                        InputPointerSourceDeviceKinds.Pen |
                        InputPointerSourceDeviceKinds.Mouse |
                        InputPointerSourceDeviceKinds.Touch;
                    _source = _panel.CreateCoreIndependentInputSource(kinds);
                    _source.PointerPressed += OnPointerPressed;
                    _source.PointerMoved += OnPointerMoved;
                    _source.PointerReleased += OnPointerReleased;
                    _source.PointerCaptureLost += OnPointerReleased;
                    _source.PointerExited += OnPointerExited;
                    _source.PointerWheelChanged += OnPointerWheelChanged;
                    ok = true;
                }
                catch
                {
                    ok = false;
                }
                finally
                {
                    ready.Set();
                }
            });

            ready.Wait(TimeSpan.FromSeconds(2));
            IsActive = ok;
            if (!ok)
            {
                CleanupController();
            }
            return IsActive;
        }
        catch
        {
            CleanupController();
            IsActive = false;
            return false;
        }
    }

    public bool TryDequeue(out CanvasPointerPacket packet) => _queue.TryDequeue(out packet);

    public void SetCursorShape(InputSystemCursorShape? shape)
    {
        var controller = _inputController;
        var source = _source;
        if (!IsActive || controller is null || source is null)
        {
            return;
        }
        controller.DispatcherQueue.TryEnqueue(() =>
        {
            try
            {
                source.Cursor = shape is { } s ? InputSystemCursor.Create(s) : null;
            }
            catch
            {
                // Ignore cursor update failures during teardown.
            }
        });
    }

    private void Enqueue(CanvasPointerPacket packet)
    {
        _queue.Enqueue(packet);
        if (Interlocked.Exchange(ref _drainScheduled, 1) == 0)
        {
            _uiDispatcher.TryEnqueue(() =>
            {
                Interlocked.Exchange(ref _drainScheduled, 0);
                if (!_disposed)
                {
                    _onPacketsReady();
                }
            });
        }
    }

    private static CanvasPointerSample ExtractSample(PointerPoint pt) => new()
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

    private static CanvasPointerSample[] ExtractChronologicalHistory(PointerEventArgs args)
    {
        var pts = args.GetIntermediatePoints();
        int count = pts.Count;
        var arr = new CanvasPointerSample[count];
        for (int i = 0; i < count; i++)
        {
            arr[i] = ExtractSample(pts[count - 1 - i]);
        }
        return arr;
    }

    private void OnPointerPressed(InputPointerSource sender, PointerEventArgs args)
    {
        var cur = ExtractSample(args.CurrentPoint);
        Enqueue(new CanvasPointerPacket
        {
            Kind = CanvasPointerKind.Pressed,
            PointerId = args.CurrentPoint.PointerId,
            KeyModifiers = args.KeyModifiers,
            Current = cur,
        });
        args.Handled = true;
    }

    private void OnPointerMoved(InputPointerSource sender, PointerEventArgs args)
    {
        var cur = ExtractSample(args.CurrentPoint);
        CanvasPointerSample[]? history = cur.IsPen || cur.IsLeftPressed
            ? ExtractChronologicalHistory(args)
            : null;
        Enqueue(new CanvasPointerPacket
        {
            Kind = CanvasPointerKind.Moved,
            PointerId = args.CurrentPoint.PointerId,
            KeyModifiers = args.KeyModifiers,
            Current = cur,
            History = history,
        });
        args.Handled = true;
    }

    private void OnPointerReleased(InputPointerSource sender, PointerEventArgs args)
    {
        var cur = ExtractSample(args.CurrentPoint);
        Enqueue(new CanvasPointerPacket
        {
            Kind = CanvasPointerKind.Released,
            PointerId = args.CurrentPoint.PointerId,
            KeyModifiers = args.KeyModifiers,
            Current = cur,
        });
        args.Handled = true;
    }

    private void OnPointerExited(InputPointerSource sender, PointerEventArgs args)
    {
        Enqueue(new CanvasPointerPacket
        {
            Kind = CanvasPointerKind.Exited,
            PointerId = args.CurrentPoint.PointerId,
            KeyModifiers = args.KeyModifiers,
            Current = ExtractSample(args.CurrentPoint),
        });
    }

    private void OnPointerWheelChanged(InputPointerSource sender, PointerEventArgs args)
    {
        Enqueue(new CanvasPointerPacket
        {
            Kind = CanvasPointerKind.WheelChanged,
            PointerId = args.CurrentPoint.PointerId,
            KeyModifiers = args.KeyModifiers,
            Current = ExtractSample(args.CurrentPoint),
        });
        args.Handled = true;
    }

    private void CleanupController()
    {
        if (_inputController is { } ctrl)
        {
            _inputController = null;
            try
            {
                _ = ctrl.ShutdownQueueAsync();
            }
            catch
            {
                // Ignore shutdown exceptions.
            }
        }
        _source = null;
    }

    public void Dispose()
    {
        if (_disposed)
        {
            return;
        }
        _disposed = true;
        IsActive = false;

        var source = _source;
        var controller = _inputController;
        if (source is not null && controller is not null)
        {
            controller.DispatcherQueue.TryEnqueue(() =>
            {
                source.PointerPressed -= OnPointerPressed;
                source.PointerMoved -= OnPointerMoved;
                source.PointerReleased -= OnPointerReleased;
                source.PointerCaptureLost -= OnPointerReleased;
                source.PointerExited -= OnPointerExited;
                source.PointerWheelChanged -= OnPointerWheelChanged;
            });
        }
        CleanupController();
    }
}
