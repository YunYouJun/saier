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
    Canceled,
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
/// Uses generation-guarded async startup (no disposed-event timeout race) and caches cursor objects.
/// </summary>
internal sealed partial class IndependentCanvasInputService : IDisposable
{
    private readonly SwapChainPanel _panel;
    private readonly DispatcherQueue _uiDispatcher;
    private readonly Action _onPacketsReady;
    private readonly ConcurrentQueue<CanvasPointerPacket> _queue = new();

    private DispatcherQueueController? _inputController;
    private InputPointerSource? _source;
    private InputSystemCursor? _ownedCursor;
    private InputSystemCursorShape? _lastCursorShape;
    private bool _hasCursorShape;
    private int _drainScheduled;
    private int _generation;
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

    public Task<bool> StartAsync()
    {
        if (IsActive)
        {
            return Task.FromResult(true);
        }
        if (_disposed)
        {
            return Task.FromResult(false);
        }

        int gen = Interlocked.Increment(ref _generation);
        var tcs = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);

        try
        {
            var controller = DispatcherQueueController.CreateOnDedicatedThread();
            _inputController = controller;

            bool enqueued = controller.DispatcherQueue.TryEnqueue(() =>
            {
                InputPointerSource? created = null;
                try
                {
                    if (_disposed || Volatile.Read(ref _generation) != gen)
                    {
                        tcs.TrySetResult(false);
                        return;
                    }

                    var kinds =
                        InputPointerSourceDeviceKinds.Pen |
                        InputPointerSourceDeviceKinds.Mouse |
                        InputPointerSourceDeviceKinds.Touch;
                    created = _panel.CreateCoreIndependentInputSource(kinds);

                    if (_disposed || Volatile.Read(ref _generation) != gen)
                    {
                        tcs.TrySetResult(false);
                        return;
                    }

                    created.PointerPressed += OnPointerPressed;
                    created.PointerMoved += OnPointerMoved;
                    created.PointerReleased += OnPointerReleased;
                    created.PointerCaptureLost += OnPointerCaptureLost;
                    created.PointerExited += OnPointerExited;
                    created.PointerWheelChanged += OnPointerWheelChanged;
                    _source = created;
                    IsActive = true;
                    tcs.TrySetResult(true);
                }
                catch
                {
                    if (created is not null)
                    {
                        DetachHandlers(created);
                    }
                    IsActive = false;
                    tcs.TrySetResult(false);
                }
            });

            if (!enqueued)
            {
                CleanupController();
                tcs.TrySetResult(false);
            }
        }
        catch
        {
            CleanupController();
            IsActive = false;
            tcs.TrySetResult(false);
        }

        return tcs.Task;
    }

    public bool TryDequeue(out CanvasPointerPacket packet) => _queue.TryDequeue(out packet);

    public void SetCursorShape(InputSystemCursorShape? shape)
    {
        if (!IsActive || _disposed)
        {
            return;
        }
        if (_hasCursorShape && _lastCursorShape == shape)
        {
            return;
        }
        _hasCursorShape = true;
        _lastCursorShape = shape;

        var controller = _inputController;
        var source = _source;
        if (controller is null || source is null)
        {
            return;
        }
        controller.DispatcherQueue.TryEnqueue(() =>
        {
            try
            {
                if (_disposed)
                {
                    return;
                }
                var oldCursor = _ownedCursor;
                _ownedCursor = shape is { } s ? InputSystemCursor.Create(s) : null;
                source.Cursor = _ownedCursor;
                oldCursor?.Dispose();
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

    private void OnPointerCaptureLost(InputPointerSource sender, PointerEventArgs args)
    {
        Enqueue(new CanvasPointerPacket
        {
            Kind = CanvasPointerKind.Canceled,
            PointerId = args.CurrentPoint.PointerId,
            KeyModifiers = args.KeyModifiers,
            Current = ExtractSample(args.CurrentPoint),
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

    private void DetachHandlers(InputPointerSource source)
    {
        source.PointerPressed -= OnPointerPressed;
        source.PointerMoved -= OnPointerMoved;
        source.PointerReleased -= OnPointerReleased;
        source.PointerCaptureLost -= OnPointerCaptureLost;
        source.PointerExited -= OnPointerExited;
        source.PointerWheelChanged -= OnPointerWheelChanged;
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

    public async Task DisposeAsync()
    {
        if (_disposed)
        {
            return;
        }
        _disposed = true;
        Interlocked.Increment(ref _generation);
        IsActive = false;

        var source = _source;
        var controller = _inputController;
        _inputController = null;
        _source = null;
        var cursor = _ownedCursor;
        _ownedCursor = null;

        if (controller is not null)
        {
            var detachDone = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
            bool queued = controller.DispatcherQueue.TryEnqueue(() =>
            {
                try
                {
                    if (source is not null)
                    {
                        DetachHandlers(source);
                        try { source.Cursor = null; } catch { /* ignore */ }
                    }
                    cursor?.Dispose();
                }
                finally
                {
                    detachDone.TrySetResult(true);
                }
            });
            if (queued)
            {
                try
                {
                    await detachDone.Task.WaitAsync(TimeSpan.FromSeconds(1)).ConfigureAwait(false);
                }
                catch
                {
                    // Proceed to shutdown if the input thread timed out.
                }
            }
            else
            {
                cursor?.Dispose();
            }

            try
            {
                var shutdownDone = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
                var op = controller.ShutdownQueueAsync();
                op.Completed = (_, _) => shutdownDone.TrySetResult(true);
                await shutdownDone.Task.WaitAsync(TimeSpan.FromSeconds(1)).ConfigureAwait(false);
            }
            catch
            {
                // Ignore shutdown exceptions or timeouts during teardown.
            }
        }
        else
        {
            cursor?.Dispose();
        }
    }

    public void Dispose()
    {
        if (_disposed)
        {
            return;
        }
        _disposed = true;
        Interlocked.Increment(ref _generation);
        IsActive = false;

        var source = _source;
        var controller = _inputController;
        _inputController = null;
        _source = null;
        var cursor = _ownedCursor;
        _ownedCursor = null;
        if (controller is not null)
        {
            var detachDone = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
            bool queued = controller.DispatcherQueue.TryEnqueue(() =>
            {
                try
                {
                    if (source is not null)
                    {
                        DetachHandlers(source);
                        try { source.Cursor = null; } catch { /* ignore */ }
                    }
                    cursor?.Dispose();
                }
                finally
                {
                    detachDone.TrySetResult(true);
                }
            });
            if (queued)
            {
                try
                {
                    _ = detachDone.Task.Wait(TimeSpan.FromMilliseconds(500));
                }
                catch
                {
                    // Ignore wait timeout during synchronous teardown.
                }
            }
            else
            {
                cursor?.Dispose();
            }
            try
            {
                _ = controller.ShutdownQueueAsync();
            }
            catch
            {
                // Ignore shutdown exceptions.
            }
        }
        else
        {
            cursor?.Dispose();
        }
    }
}
