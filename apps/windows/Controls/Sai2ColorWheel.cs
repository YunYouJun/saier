using System.Runtime.InteropServices.WindowsRuntime;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Microsoft.UI.Xaml.Shapes;
using Windows.Foundation;
using Windows.UI;

namespace SaierWin.Controls;

/// <summary>
/// Custom high-DPI 3-style HSV color wheel ported from <c>crates/saier-studio/src/ui_color_wheel.rs</c>.
/// Supports SAI2 Hue Ring + SV Square (<c>sai2_square</c>), Procreate Hue Ring + SV Disc
/// (<c>procreate_disc</c>), and Painter/Krita Hue Ring + rotating SV Triangle (<c>triangle</c>),
/// with Red (H=0) anchored at 10 o'clock matching SAI2.
/// </summary>
public sealed partial class Sai2ColorWheel : Grid
{
    private const int WheelPx = 360;
    private const float RingOuter = 0.485f;
    private const float RingInner = 0.382f;
    private const float SquareHalf = 0.256f;
    private const float DiscRadius = 0.340f;
    private const float TriRadius = 0.352f;
    private const float HueAngleOffset = -5f * MathF.PI / 6f;

    private enum DragTarget
    {
        None,
        Ring,
        Sv,
    }

    private readonly byte[] _ringBasePixels = new byte[WheelPx * WheelPx * 4];
    private readonly byte[] _workingPixels = new byte[WheelPx * WheelPx * 4];
    private readonly WriteableBitmap _bitmap = new(WheelPx, WheelPx);
    private readonly Image _wheelImage;
    private readonly Canvas _overlayCanvas;
    private readonly Ellipse _hueReticleOuter;
    private readonly Ellipse _hueReticleInner;
    private readonly Ellipse _svReticleOuter;
    private readonly Ellipse _svReticleInner;

    private string _style = "sai2_square";
    private int _lastHueQ = -1;
    private string? _lastStyle;
    private float _hue = 0f;
    private float _sat = 0.85f;
    private float _val = 0.90f;
    private (float R, float G, float B)? _lastSyncedRgb;
    private DragTarget _activeDrag = DragTarget.None;

    /// <summary>Raised when the user picks a color on the wheel (linearized 0..1 sRGB floats).</summary>
    public event Action<float, float, float>? ColorPicked;

    /// <summary>Raised when the user selects a wheel style from the context menu.</summary>
    public event Action<string>? StyleChangeRequested;

    public string WheelStyle
    {
        get => _style;
        set
        {
            string normalized = NormalizeStyle(value);
            if (_style == normalized && _lastStyle == normalized)
            {
                return;
            }
            _style = normalized;
            RedrawIfNeeded();
            UpdateReticles();
        }
    }

    public float Hue => _hue;
    public float Saturation => _sat;
    public float Value => _val;

    public Sai2ColorWheel()
    {
        Background = new SolidColorBrush(Color.FromArgb(0, 0, 0, 0));

        _wheelImage = new Image
        {
            Source = _bitmap,
            Stretch = Stretch.Uniform,
            IsHitTestVisible = false,
        };
        Children.Add(_wheelImage);

        _overlayCanvas = new Canvas { IsHitTestVisible = false };
        _hueReticleOuter = CreateReticleEllipse(1.1);
        _hueReticleInner = CreateReticleEllipse(1.8);
        _svReticleOuter = CreateReticleEllipse(1.1);
        _svReticleInner = CreateReticleEllipse(1.8);
        _overlayCanvas.Children.Add(_hueReticleOuter);
        _overlayCanvas.Children.Add(_hueReticleInner);
        _overlayCanvas.Children.Add(_svReticleOuter);
        _overlayCanvas.Children.Add(_svReticleInner);
        Children.Add(_overlayCanvas);

        BuildRingBasePixels();
        RedrawIfNeeded();

        ContextFlyout = BuildContextMenu();

        PointerPressed += OnPointerPressed;
        PointerMoved += OnPointerMoved;
        PointerReleased += OnPointerReleased;
        PointerCanceled += OnPointerReleased;
        PointerCaptureLost += OnPointerReleased;
        SizeChanged += (_, _) => UpdateReticles();
    }

    public static string NormalizeStyle(string? style) => (style ?? "").Trim().ToLowerInvariant() switch
    {
        "procreate_disc" or "disc" or "circle" => "procreate_disc",
        "triangle" => "triangle",
        _ => "sai2_square",
    };

    public static string NextStyle(string? current) => NormalizeStyle(current) switch
    {
        "sai2_square" => "procreate_disc",
        "procreate_disc" => "triangle",
        _ => "sai2_square",
    };

    public void SetHsv(float h, float s, float v, bool raiseEvent = false)
    {
        _hue = Wrap01(h);
        _sat = Math.Clamp(s, 0f, 1f);
        _val = Math.Clamp(v, 0f, 1f);
        var (r, g, b) = HsvToRgb(_hue, _sat, _val);
        _lastSyncedRgb = (r, g, b);
        RedrawIfNeeded();
        UpdateReticles();
        if (raiseEvent)
        {
            ColorPicked?.Invoke(r, g, b);
        }
    }

    /// <summary>
    /// Syncs cached HSV from external RGB while preserving cached Hue on achromatic colors
    /// and avoiding feedback drift on echoed values.
    /// </summary>
    public void SyncFromRgb(float r, float g, float b)
    {
        const float eps = 1.5f / 255f;
        if (_lastSyncedRgb is { } prev &&
            MathF.Abs(prev.R - r) <= eps &&
            MathF.Abs(prev.G - g) <= eps &&
            MathF.Abs(prev.B - b) <= eps)
        {
            return;
        }

        var (nh, ns, nv) = RgbToHsv(r, g, b);
        if (ns >= 1e-4f && nv >= 1e-4f)
        {
            _hue = nh;
        }
        if (nv >= 1e-4f)
        {
            _sat = ns;
        }
        _val = nv;
        _lastSyncedRgb = (r, g, b);
        RedrawIfNeeded();
        UpdateReticles();
    }

    private MenuFlyout BuildContextMenu()
    {
        var flyout = new MenuFlyout();
        flyout.Items.Add(CreateStyleItem("色环 + 方形 (SAI2)", "sai2_square"));
        flyout.Items.Add(CreateStyleItem("色环 + 圆盘 (Procreate)", "procreate_disc"));
        flyout.Items.Add(CreateStyleItem("色环 + 三角 (Painter)", "triangle"));
        return flyout;
    }

    private MenuFlyoutItem CreateStyleItem(string label, string style)
    {
        var item = new MenuFlyoutItem { Text = label };
        item.Click += (_, _) =>
        {
            WheelStyle = style;
            StyleChangeRequested?.Invoke(style);
        };
        return item;
    }

    private static Ellipse CreateReticleEllipse(double strokeThickness) => new()
    {
        StrokeThickness = strokeThickness,
        Fill = new SolidColorBrush(Color.FromArgb(0, 0, 0, 0)),
        IsHitTestVisible = false,
    };

    private void OnPointerPressed(object sender, PointerRoutedEventArgs e)
    {
        var pt = e.GetCurrentPoint(this);
        if (!pt.Properties.IsLeftButtonPressed)
        {
            return;
        }
        var (dx, dy) = ToNormalized(pt.Position);
        _activeDrag = ClassifyHit(dx, dy, _style);
        if (_activeDrag == DragTarget.None)
        {
            return;
        }
        CapturePointer(e.Pointer);
        ApplyDragAt(dx, dy);
        e.Handled = true;
    }

    private void OnPointerMoved(object sender, PointerRoutedEventArgs e)
    {
        if (_activeDrag == DragTarget.None)
        {
            return;
        }
        var pt = e.GetCurrentPoint(this);
        var (dx, dy) = ToNormalized(pt.Position);
        ApplyDragAt(dx, dy);
        e.Handled = true;
    }

    private void OnPointerReleased(object sender, PointerRoutedEventArgs e)
    {
        if (_activeDrag != DragTarget.None)
        {
            _activeDrag = DragTarget.None;
            ReleasePointerCapture(e.Pointer);
            UpdateReticles();
            e.Handled = true;
        }
    }

    private (float Dx, float Dy) ToNormalized(Point pos)
    {
        double size = Math.Min(ActualWidth, ActualHeight);
        if (size <= 1.0)
        {
            return (0f, 0f);
        }
        double ox = (ActualWidth - size) * 0.5;
        double oy = (ActualHeight - size) * 0.5;
        return ((float)((pos.X - ox) / size - 0.5), (float)((pos.Y - oy) / size - 0.5));
    }

    private void ApplyDragAt(float dx, float dy)
    {
        if (_activeDrag == DragTarget.Ring)
        {
            _hue = AngleToHue(MathF.Atan2(dy, dx));
        }
        else if (_activeDrag == DragTarget.Sv)
        {
            (_sat, _val) = _style switch
            {
                "procreate_disc" => DiscPosToSv(dx, dy),
                "triangle" => TrianglePosToSv(dx, dy, _hue, _sat),
                _ => SquarePosToSv(dx, dy),
            };
        }

        var (r, g, b) = HsvToRgb(_hue, _sat, _val);
        _lastSyncedRgb = (r, g, b);
        RedrawIfNeeded();
        UpdateReticles();
        ColorPicked?.Invoke(r, g, b);
    }

    private void RedrawIfNeeded()
    {
        int hueQ = (int)MathF.Round(Wrap01(_hue) * 1440f);
        if (_lastHueQ == hueQ && _lastStyle == _style)
        {
            return;
        }

        Array.Copy(_ringBasePixels, _workingPixels, _ringBasePixels.Length);
        switch (_style)
        {
            case "procreate_disc":
                RasterizeSvDisc(_workingPixels, _hue);
                break;
            case "triangle":
                RasterizeSvTriangle(_workingPixels, _hue);
                break;
            default:
                RasterizeSvSquare(_workingPixels, _hue);
                break;
        }

        using var stream = _bitmap.PixelBuffer.AsStream();
        stream.Seek(0, SeekOrigin.Begin);
        stream.Write(_workingPixels, 0, _workingPixels.Length);
        _bitmap.Invalidate();

        _lastHueQ = hueQ;
        _lastStyle = _style;
    }

    private void UpdateReticles()
    {
        double size = Math.Min(ActualWidth, ActualHeight);
        if (size <= 1.0)
        {
            return;
        }
        double cx = ActualWidth * 0.5;
        double cy = ActualHeight * 0.5;

        // Hue ring reticle
        float hAngle = HueToAngle(_hue);
        float ringMid = (RingInner + RingOuter) * 0.5f;
        double hx = cx + MathF.Cos(hAngle) * ringMid * size;
        double hy = cy + MathF.Sin(hAngle) * ringMid * size;
        var pure = HsvToRgb(_hue, 1f, 1f);
        PlaceReticle(_hueReticleOuter, _hueReticleInner, hx, hy, 5.2, pure, _activeDrag == DragTarget.Ring);

        // SV reticle
        var (sxNorm, syNorm) = _style switch
        {
            "procreate_disc" => SvToDiscPos(_sat, _val),
            "triangle" => SvToTrianglePos(_sat, _val, _hue),
            _ => SvToSquarePos(_sat, _val),
        };
        double sx = cx + sxNorm * size;
        double sy = cy + syNorm * size;
        var cur = HsvToRgb(_hue, _sat, _val);
        PlaceReticle(_svReticleOuter, _svReticleInner, sx, sy, 5.6, cur, _activeDrag == DragTarget.Sv);
    }

    private static void PlaceReticle(
        Ellipse outer,
        Ellipse inner,
        double cx,
        double cy,
        double baseRadius,
        (float R, float G, float B) rgb,
        bool active)
    {
        float luma = 0.299f * rgb.R + 0.587f * rgb.G + 0.114f * rgb.B;
        double r = baseRadius + (active ? 1.3 : 0.0);
        Color innerColor = luma >= 0.54f
            ? Color.FromArgb(255, 24, 26, 30)
            : Color.FromArgb(255, 255, 255, 255);
        Color outerColor = luma >= 0.54f
            ? Color.FromArgb(200, 255, 255, 255)
            : Color.FromArgb(175, 0, 0, 0);

        outer.Stroke = new SolidColorBrush(outerColor);
        inner.Stroke = new SolidColorBrush(innerColor);

        double outerD = (r + 1.15) * 2.0;
        outer.Width = outerD;
        outer.Height = outerD;
        Canvas.SetLeft(outer, cx - outerD * 0.5);
        Canvas.SetTop(outer, cy - outerD * 0.5);

        double innerD = r * 2.0;
        inner.Width = innerD;
        inner.Height = innerD;
        Canvas.SetLeft(inner, cx - innerD * 0.5);
        Canvas.SetTop(inner, cy - innerD * 0.5);
    }

    private void BuildRingBasePixels()
    {
        const float sizeF = WheelPx;
        const float aa = 1.25f / sizeF;

        for (int py = 0; py < WheelPx; py++)
        {
            float vy = (py + 0.5f) / sizeF - 0.5f;
            for (int px = 0; px < WheelPx; px++)
            {
                float ux = (px + 0.5f) / sizeF - 0.5f;
                float r = MathF.Sqrt(ux * ux + vy * vy);
                if (r >= RingInner - aa && r <= RingOuter + aa)
                {
                    float outerA = Math.Clamp((RingOuter + aa - r) / (2f * aa), 0f, 1f);
                    float innerA = Math.Clamp((r - (RingInner - aa)) / (2f * aa), 0f, 1f);
                    float alpha = MathF.Min(outerA, innerA);
                    var (cr, cg, cb) = HsvToRgb(AngleToHue(MathF.Atan2(vy, ux)), 1f, 1f);
                    WritePremulBgra(_ringBasePixels, (py * WheelPx + px) * 4, cr, cg, cb, alpha);
                }
            }
        }
    }

    private static void RasterizeSvSquare(byte[] pixels, float hue)
    {
        const float sizeF = WheelPx;
        const float aa = 1f / sizeF;
        var (pr, pg, pb) = HsvToRgb(hue, 1f, 1f);
        int minPx = Math.Max(0, (int)MathF.Floor((0.5f - SquareHalf - aa) * sizeF));
        int maxPx = Math.Min(WheelPx - 1, (int)MathF.Ceiling((0.5f + SquareHalf + aa) * sizeF));

        for (int py = minPx; py <= maxPx; py++)
        {
            float vy = (py + 0.5f) / sizeF - 0.5f;
            float ay = Math.Clamp((SquareHalf - MathF.Abs(vy) + aa) / (2f * aa), 0f, 1f);
            if (ay <= 0f) continue;
            float v = Math.Clamp(1f - (vy + SquareHalf) / (2f * SquareHalf), 0f, 1f);
            for (int px = minPx; px <= maxPx; px++)
            {
                float ux = (px + 0.5f) / sizeF - 0.5f;
                float ax = Math.Clamp((SquareHalf - MathF.Abs(ux) + aa) / (2f * aa), 0f, 1f);
                float alpha = MathF.Min(ax, ay);
                if (alpha <= 0f) continue;
                float s = Math.Clamp((ux + SquareHalf) / (2f * SquareHalf), 0f, 1f);
                float baseW = 1f - s;
                WritePremulBgra(pixels, (py * WheelPx + px) * 4,
                    v * (baseW + s * pr), v * (baseW + s * pg), v * (baseW + s * pb), alpha);
            }
        }
    }

    private static void RasterizeSvDisc(byte[] pixels, float hue)
    {
        const float sizeF = WheelPx;
        const float aa = 1.25f / sizeF;
        var (pr, pg, pb) = HsvToRgb(hue, 1f, 1f);
        int minPx = Math.Max(0, (int)MathF.Floor((0.5f - DiscRadius - aa) * sizeF));
        int maxPx = Math.Min(WheelPx - 1, (int)MathF.Ceiling((0.5f + DiscRadius + aa) * sizeF));

        for (int py = minPx; py <= maxPx; py++)
        {
            float vy = (py + 0.5f) / sizeF - 0.5f;
            float ny = Math.Clamp(vy / DiscRadius, -1f, 1f);
            float v = Math.Clamp((1f - ny) * 0.5f, 0f, 1f);
            float chord = MathF.Sqrt(MathF.Max(1e-4f, 1f - ny * ny));
            for (int px = minPx; px <= maxPx; px++)
            {
                float ux = (px + 0.5f) / sizeF - 0.5f;
                float r = MathF.Sqrt(ux * ux + vy * vy);
                if (r > DiscRadius + aa) continue;
                float alpha = Math.Clamp((DiscRadius + aa - r) / (2f * aa), 0f, 1f);
                float nx = Math.Clamp(ux / DiscRadius, -1f, 1f);
                float s = Math.Clamp((nx / chord) * 0.5f + 0.5f, 0f, 1f);
                float baseW = 1f - s;
                WritePremulBgra(pixels, (py * WheelPx + px) * 4,
                    v * (baseW + s * pr), v * (baseW + s * pg), v * (baseW + s * pb), alpha);
            }
        }
    }

    private static void RasterizeSvTriangle(byte[] pixels, float hue)
    {
        const float sizeF = WheelPx;
        const float aa = 1.25f / sizeF;
        var (pr, pg, pb) = HsvToRgb(hue, 1f, 1f);
        var (pH, pW, pK) = TriangleVertices(hue);

        float minX = MathF.Min(pH.X, MathF.Min(pW.X, pK.X)) - aa;
        float maxX = MathF.Max(pH.X, MathF.Max(pW.X, pK.X)) + aa;
        float minY = MathF.Min(pH.Y, MathF.Min(pW.Y, pK.Y)) - aa;
        float maxY = MathF.Max(pH.Y, MathF.Max(pW.Y, pK.Y)) + aa;

        int x0 = Math.Max(0, (int)MathF.Floor((minX + 0.5f) * sizeF));
        int x1 = Math.Min(WheelPx - 1, (int)MathF.Ceiling((maxX + 0.5f) * sizeF));
        int y0 = Math.Max(0, (int)MathF.Floor((minY + 0.5f) * sizeF));
        int y1 = Math.Min(WheelPx - 1, (int)MathF.Ceiling((maxY + 0.5f) * sizeF));

        float e0x = pW.X - pH.X, e0y = pW.Y - pH.Y;
        float e1x = pK.X - pW.X, e1y = pK.Y - pW.Y;
        float e2x = pH.X - pK.X, e2y = pH.Y - pK.Y;
        float invEdge = 1f / MathF.Max(1e-6f, MathF.Sqrt(e0x * e0x + e0y * e0y));

        for (int py = y0; py <= y1; py++)
        {
            float vy = (py + 0.5f) / sizeF - 0.5f;
            for (int px = x0; px <= x1; px++)
            {
                float ux = (px + 0.5f) / sizeF - 0.5f;
                float d0 = (e0x * (vy - pH.Y) - e0y * (ux - pH.X)) * invEdge;
                float d1 = (e1x * (vy - pW.Y) - e1y * (ux - pW.X)) * invEdge;
                float d2 = (e2x * (vy - pK.Y) - e2y * (ux - pK.X)) * invEdge;
                float minD = MathF.Min(d0, MathF.Min(d1, d2));
                if (minD < -aa) continue;

                float alpha = Math.Clamp((minD + aa) / (2f * aa), 0f, 1f);
                var (wH, wW, wK) = Barycentric(ux, vy, pH, pW, pK);
                wH = MathF.Max(0f, wH);
                wW = MathF.Max(0f, wW);
                wK = MathF.Max(0f, wK);
                float sum = MathF.Max(1e-6f, wH + wW + wK);
                wH /= sum;
                wW /= sum;
                WritePremulBgra(pixels, (py * WheelPx + px) * 4,
                    Math.Clamp(wH * pr + wW, 0f, 1f),
                    Math.Clamp(wH * pg + wW, 0f, 1f),
                    Math.Clamp(wH * pb + wW, 0f, 1f),
                    alpha);
            }
        }
    }

    private static void WritePremulBgra(byte[] pixels, int idx, float r, float g, float b, float a)
    {
        float af = Math.Clamp(a, 0f, 1f);
        pixels[idx] = (byte)MathF.Round(Math.Clamp(b, 0f, 1f) * af * 255f);
        pixels[idx + 1] = (byte)MathF.Round(Math.Clamp(g, 0f, 1f) * af * 255f);
        pixels[idx + 2] = (byte)MathF.Round(Math.Clamp(r, 0f, 1f) * af * 255f);
        pixels[idx + 3] = (byte)MathF.Round(af * 255f);
    }

    private static DragTarget ClassifyHit(float dx, float dy, string style)
    {
        float r = MathF.Sqrt(dx * dx + dy * dy);
        if (r > RingOuter + 0.035f) return DragTarget.None;
        return style switch
        {
            "procreate_disc" => r <= DiscRadius + 0.015f ? DragTarget.Sv
                : r >= (RingInner + DiscRadius) * 0.5f ? DragTarget.Ring : DragTarget.Sv,
            "triangle" => r < RingInner - 0.015f ? DragTarget.Sv : DragTarget.Ring,
            _ => (MathF.Abs(dx) <= SquareHalf && MathF.Abs(dy) <= SquareHalf) ? DragTarget.Sv
                : r >= RingInner - 0.025f ? DragTarget.Ring : DragTarget.Sv,
        };
    }

    private static float Wrap01(float v) => v - MathF.Floor(v);
    private static float HueToAngle(float hue) => Wrap01(hue) * MathF.Tau + HueAngleOffset;
    private static float AngleToHue(float angleRad) => Wrap01((angleRad - HueAngleOffset) / MathF.Tau);

    private static (float S, float V) SquarePosToSv(float dx, float dy) => (
        Math.Clamp((dx + SquareHalf) / (2f * SquareHalf), 0f, 1f),
        Math.Clamp(1f - (dy + SquareHalf) / (2f * SquareHalf), 0f, 1f));

    private static (float Dx, float Dy) SvToSquarePos(float s, float v) => (
        (Math.Clamp(s, 0f, 1f) * 2f - 1f) * SquareHalf,
        (1f - Math.Clamp(v, 0f, 1f) * 2f) * SquareHalf);

    private static (float S, float V) DiscPosToSv(float dx, float dy)
    {
        float r = MathF.Sqrt(dx * dx + dy * dy);
        float scale = r > DiscRadius ? DiscRadius / r : 1f;
        float nx = Math.Clamp(dx * scale / DiscRadius, -1f, 1f);
        float ny = Math.Clamp(dy * scale / DiscRadius, -1f, 1f);
        float v = Math.Clamp((1f - ny) * 0.5f, 0f, 1f);
        float chord = MathF.Sqrt(MathF.Max(1e-4f, 1f - ny * ny));
        float s = Math.Clamp((nx / chord) * 0.5f + 0.5f, 0f, 1f);
        return (s, v);
    }

    private static (float Dx, float Dy) SvToDiscPos(float s, float v)
    {
        float ny = 1f - 2f * Math.Clamp(v, 0f, 1f);
        float chord = MathF.Sqrt(MathF.Max(0f, 1f - ny * ny));
        float nx = (2f * Math.Clamp(s, 0f, 1f) - 1f) * chord;
        return (nx * DiscRadius, ny * DiscRadius);
    }

    private static ((float X, float Y) H, (float X, float Y) W, (float X, float Y) K) TriangleVertices(float hue)
    {
        float a0 = HueToAngle(hue);
        float a1 = a0 + MathF.Tau / 3f;
        float a2 = a0 + 2f * MathF.Tau / 3f;
        return (
            (MathF.Cos(a0) * TriRadius, MathF.Sin(a0) * TriRadius),
            (MathF.Cos(a1) * TriRadius, MathF.Sin(a1) * TriRadius),
            (MathF.Cos(a2) * TriRadius, MathF.Sin(a2) * TriRadius));
    }

    private static (float Wa, float Wb, float Wc) Barycentric(float px, float py, (float X, float Y) a, (float X, float Y) b, (float X, float Y) c)
    {
        float v0x = b.X - a.X, v0y = b.Y - a.Y;
        float v1x = c.X - a.X, v1y = c.Y - a.Y;
        float denom = v0x * v1y - v1x * v0y;
        if (MathF.Abs(denom) < 1e-8f) return (1f, 0f, 0f);
        float inv = 1f / denom;
        float v2x = px - a.X, v2y = py - a.Y;
        float wb = (v2x * v1y - v1x * v2y) * inv;
        float wc = (v0x * v2y - v2x * v0y) * inv;
        return (1f - wb - wc, wb, wc);
    }

    private static (float X, float Y) ClosestPointOnSegment(float px, float py, (float X, float Y) a, (float X, float Y) b)
    {
        float abx = b.X - a.X, aby = b.Y - a.Y;
        float lenSq = abx * abx + aby * aby;
        if (lenSq < 1e-10f) return a;
        float t = Math.Clamp(((px - a.X) * abx + (py - a.Y) * aby) / lenSq, 0f, 1f);
        return (a.X + abx * t, a.Y + aby * t);
    }

    private static (float S, float V) TrianglePosToSv(float dx, float dy, float hue, float fallbackS)
    {
        var (pH, pW, pK) = TriangleVertices(hue);
        var (wa, wb, wc) = Barycentric(dx, dy, pH, pW, pK);
        (float X, float Y) q;
        if (wa >= 0f && wb >= 0f && wc >= 0f)
        {
            q = (dx, dy);
        }
        else
        {
            var c0 = ClosestPointOnSegment(dx, dy, pH, pW);
            var c1 = ClosestPointOnSegment(dx, dy, pW, pK);
            var c2 = ClosestPointOnSegment(dx, dy, pK, pH);
            float d0 = (dx - c0.X) * (dx - c0.X) + (dy - c0.Y) * (dy - c0.Y);
            float d1 = (dx - c1.X) * (dx - c1.X) + (dy - c1.Y) * (dy - c1.Y);
            float d2 = (dx - c2.X) * (dx - c2.X) + (dy - c2.Y) * (dy - c2.Y);
            q = d0 <= d1 && d0 <= d2 ? c0 : d1 <= d2 ? c1 : c2;
        }
        var (wH, wW, wK) = Barycentric(q.X, q.Y, pH, pW, pK);
        wH = MathF.Max(0f, wH);
        wW = MathF.Max(0f, wW);
        wK = MathF.Max(0f, wK);
        float sum = MathF.Max(1e-6f, wH + wW + wK);
        wH /= sum;
        wW /= sum;
        float v = Math.Clamp(wH + wW, 0f, 1f);
        float s = v > 1e-4f ? Math.Clamp(wH / v, 0f, 1f) : Math.Clamp(fallbackS, 0f, 1f);
        return (s, v);
    }

    private static (float Dx, float Dy) SvToTrianglePos(float s, float v, float hue)
    {
        s = Math.Clamp(s, 0f, 1f);
        v = Math.Clamp(v, 0f, 1f);
        var (pH, pW, pK) = TriangleVertices(hue);
        float wH = s * v;
        float wW = (1f - s) * v;
        float wK = 1f - v;
        return (wH * pH.X + wW * pW.X + wK * pK.X, wH * pH.Y + wW * pW.Y + wK * pK.Y);
    }

    public static (float R, float G, float B) HsvToRgb(float h, float s, float v)
    {
        float h6 = Wrap01(h) * 6f;
        int i = (int)MathF.Floor(h6);
        float f = h6 - i;
        float p = v * (1f - s);
        float q = v * (1f - f * s);
        float t = v * (1f - (1f - f) * s);
        return (i % 6) switch
        {
            0 => (v, t, p),
            1 => (q, v, p),
            2 => (p, v, t),
            3 => (p, q, v),
            4 => (t, p, v),
            _ => (v, p, q),
        };
    }

    public static (float H, float S, float V) RgbToHsv(float r, float g, float b)
    {
        float max = MathF.Max(r, MathF.Max(g, b));
        float min = MathF.Min(r, MathF.Min(g, b));
        float d = max - min;
        float v = max;
        float s = max > 1e-5f ? d / max : 0f;
        float h;
        if (d <= 1e-5f) h = 0f;
        else if (MathF.Abs(max - r) <= 1e-6f) h = ((g - b) / d + (g < b ? 6f : 0f)) / 6f;
        else if (MathF.Abs(max - g) <= 1e-6f) h = ((b - r) / d + 2f) / 6f;
        else h = ((r - g) / d + 4f) / 6f;
        return (Wrap01(h), Math.Clamp(s, 0f, 1f), Math.Clamp(v, 0f, 1f));
    }
}
