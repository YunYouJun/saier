using System.Runtime.InteropServices.WindowsRuntime;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.UI;

namespace SaierWin.Controls;

/// <summary>
/// 42px interactive live brush stroke S-curve preview rendered into a cached <see cref="WriteableBitmap"/>.
/// Reflects diameter, opacity, hardness, roundness, deterministic scatter, paper texture, dual-tip grain,
/// and wet blending. Supports horizontal drag-to-scrub and mouse-wheel diameter nudging.
/// </summary>
public sealed partial class BrushStrokePreview : Grid
{
    private const int TexWidth = 480;
    private const int TexHeight = 84;
    private const float TexScale = 2f;

    private readonly Border _frame;
    private readonly Image _image;
    private readonly TextBlock _readout;
    private readonly WriteableBitmap _bitmap;
    private readonly byte[] _pixels = new byte[TexWidth * TexHeight * 4];

    private float _diameterPx = 16f;
    private float _opacity = 1f;
    private float _hardness = 0.85f;
    private float _minSize = 0.1f;
    private float _roundness = 1f;
    private float _scatter;
    private string _textureKind = "none";
    private bool _hasDualTip;
    private float _blending;
    private bool _pressureSize = true;
    private bool _binaryMode;
    private bool _transparentErase;
    private bool _initialized;

    private bool _scrubbing;
    private double _scrubStartX;
    private float _scrubStartDiameter;

    /// <summary>
    /// Fired when the user drags horizontally or scrolls the mouse wheel over the stroke preview.
    /// </summary>
    public event Action<float>? DiameterScrubbed;

    public BrushStrokePreview()
    {
        Height = 42;
        _frame = new Border
        {
            CornerRadius = new CornerRadius(6),
            BorderThickness = new Thickness(1),
            Padding = new Thickness(2),
            IsHitTestVisible = true,
        };

        var inner = new Grid();
        _bitmap = new WriteableBitmap(TexWidth, TexHeight);
        _image = new Image
        {
            Source = _bitmap,
            Stretch = Stretch.Uniform,
            HorizontalAlignment = HorizontalAlignment.Stretch,
            VerticalAlignment = VerticalAlignment.Stretch,
            IsHitTestVisible = false,
        };
        inner.Children.Add(_image);

        _readout = new TextBlock
        {
            FontSize = 9.5,
            FontFamily = new FontFamily("Cascadia Mono, Consolas"),
            Opacity = 0.62,
            HorizontalAlignment = HorizontalAlignment.Right,
            VerticalAlignment = VerticalAlignment.Bottom,
            Margin = new Thickness(0, 0, 5, 2),
            IsHitTestVisible = false,
            Text = "16 px",
        };
        inner.Children.Add(_readout);

        _frame.Child = inner;
        Children.Add(_frame);

        ToolTipService.SetToolTip(this, "左右拖拽或滚轮快速调整画笔直径");
        PointerPressed += OnPreviewPointerPressed;
        PointerMoved += OnPreviewPointerMoved;
        PointerReleased += OnPreviewPointerReleased;
        PointerCanceled += OnPreviewPointerReleased;
        PointerCaptureLost += OnPreviewPointerReleased;
        PointerWheelChanged += OnPreviewPointerWheelChanged;

        ActualThemeChanged += (_, _) =>
        {
            ApplyThemeBrushes();
            Redraw();
        };
        ApplyThemeBrushes();
        Redraw();
        _initialized = true;
    }

    public void Update(
        float diameterPx,
        float opacity,
        float hardness,
        float minSize,
        bool pressureSize,
        bool binaryMode,
        bool transparentErase,
        float roundness = 1f,
        float scatter = 0f,
        string textureKind = "none",
        bool hasDualTip = false,
        float blending = 0f)
    {
        string texNorm = string.IsNullOrEmpty(textureKind) ? "none" : textureKind;
        if (_initialized
            && MathF.Abs(_diameterPx - diameterPx) < 0.05f
            && MathF.Abs(_opacity - opacity) < 0.005f
            && MathF.Abs(_hardness - hardness) < 0.005f
            && MathF.Abs(_minSize - minSize) < 0.005f
            && MathF.Abs(_roundness - roundness) < 0.005f
            && MathF.Abs(_scatter - scatter) < 0.005f
            && _textureKind == texNorm
            && _hasDualTip == hasDualTip
            && MathF.Abs(_blending - blending) < 0.005f
            && _pressureSize == pressureSize
            && _binaryMode == binaryMode
            && _transparentErase == transparentErase)
        {
            return;
        }

        _diameterPx = Math.Clamp(diameterPx, 1f, 512f);
        _opacity = Math.Clamp(opacity, 0.02f, 1f);
        _hardness = Math.Clamp(hardness, 0f, 1f);
        _minSize = Math.Clamp(minSize, 0f, 1f);
        _roundness = Math.Clamp(roundness, 0.08f, 1f);
        _scatter = Math.Clamp(scatter, 0f, 4f);
        _textureKind = texNorm;
        _hasDualTip = hasDualTip;
        _blending = Math.Clamp(blending, 0f, 1f);
        _pressureSize = pressureSize;
        _binaryMode = binaryMode;
        _transparentErase = transparentErase;
        _readout.Text = _diameterPx >= 10f ? $"{MathF.Round(_diameterPx):0} px" : $"{_diameterPx:0.#} px";
        Redraw();
    }

    private void OnPreviewPointerPressed(object sender, PointerRoutedEventArgs e)
    {
        var pt = e.GetCurrentPoint(this);
        if (!pt.Properties.IsLeftButtonPressed) return;
        if (!CapturePointer(e.Pointer)) return;
        _scrubbing = true;
        _scrubStartX = pt.Position.X;
        _scrubStartDiameter = _diameterPx;
        e.Handled = true;
    }

    private void OnPreviewPointerMoved(object sender, PointerRoutedEventArgs e)
    {
        if (!_scrubbing) return;
        double dx = e.GetCurrentPoint(this).Position.X - _scrubStartX;
        float factor = MathF.Pow(2f, (float)(dx / 65.0));
        float next = Math.Clamp(MathF.Round(_scrubStartDiameter * factor), 1f, 512f);
        if (MathF.Abs(next - _diameterPx) >= 0.5f)
        {
            _diameterPx = next;
            _readout.Text = $"{next:0} px";
            Redraw();
            DiameterScrubbed?.Invoke(next);
        }
        e.Handled = true;
    }

    private void OnPreviewPointerReleased(object sender, PointerRoutedEventArgs e)
    {
        if (!_scrubbing) return;
        _scrubbing = false;
        ReleasePointerCapture(e.Pointer);
        e.Handled = true;
    }

    private void OnPreviewPointerWheelChanged(object sender, PointerRoutedEventArgs e)
    {
        int delta = e.GetCurrentPoint(this).Properties.MouseWheelDelta;
        if (delta == 0) return;
        float step = _diameterPx < 10f ? 1f : _diameterPx < 40f ? 2f : _diameterPx < 120f ? 6f : 16f;
        float next = Math.Clamp(MathF.Round(_diameterPx + Math.Sign(delta) * step), 1f, 512f);
        if (MathF.Abs(next - _diameterPx) >= 0.5f)
        {
            _diameterPx = next;
            _readout.Text = $"{next:0} px";
            Redraw();
            DiameterScrubbed?.Invoke(next);
        }
        e.Handled = true;
    }

    private void ApplyThemeBrushes()
    {
        string themeKey = ActualTheme == ElementTheme.Dark ? "Dark" : "Light";
        if (Application.Current.Resources.ThemeDictionaries.TryGetValue(themeKey, out object? tdObj) && tdObj is ResourceDictionary td)
        {
            if (td.TryGetValue("StudioCardBg", out object? bg) && bg is Brush bgBrush) _frame.Background = bgBrush;
            if (td.TryGetValue("StudioBorderBrush", out object? br) && br is Brush brBrush) _frame.BorderBrush = brBrush;
        }
    }

    private static float DeterministicHash(int seed)
    {
        uint x = (uint)seed * 747796405u + 2891336453u;
        uint word = ((x >> ((int)((x >> 28) + 4))) ^ x) * 277803737u;
        return ((word >> 22) ^ word) / (float)uint.MaxValue;
    }

    private void Redraw()
    {
        bool isDark = ActualTheme == ElementTheme.Dark;
        byte inkR = isDark ? (byte)235 : (byte)28;
        byte inkG = isDark ? (byte)238 : (byte)30;
        byte inkB = isDark ? (byte)245 : (byte)36;

        for (int y = 0; y < TexHeight; y++)
        {
            for (int x = 0; x < TexWidth; x++)
            {
                int idx = (y * TexWidth + x) * 4;
                if (_transparentErase)
                {
                    bool check = ((x / 12) + (y / 12)) % 2 == 0;
                    byte c = isDark ? (check ? (byte)54 : (byte)40) : (check ? (byte)214 : (byte)236);
                    _pixels[idx] = c;
                    _pixels[idx + 1] = c;
                    _pixels[idx + 2] = c;
                    _pixels[idx + 3] = 255;
                }
                else
                {
                    _pixels[idx] = 0;
                    _pixels[idx + 1] = 0;
                    _pixels[idx + 2] = 0;
                    _pixels[idx + 3] = 0;
                }
            }
        }

        // Visual radius compressed logarithmically so 1px..512px read clearly inside 42px DIP height (2x backing).
        float baseR = Math.Clamp(1.1f + MathF.Sqrt(Math.Max(0.5f, _diameterPx)) * 0.96f, 1.1f, 13.0f) * TexScale;
        float blendSoftness = _blending * 0.35f;
        float hard = _binaryMode ? 1.0f : Math.Clamp(_hardness * (1f - blendSoftness), 0f, 1f);
        float effOpacity = _transparentErase ? 0.85f : _opacity;
        bool hasGrain = _textureKind != "none" || _hasDualTip;

        const float padX = 14f * TexScale;
        const float spanX = TexWidth - padX * 2f - 18f * TexScale;
        const float midY = TexHeight * 0.5f;
        int steps = _scatter > 0.08f ? 110 : 280;

        float[] accum = new float[TexWidth * TexHeight];
        for (int i = 0; i <= steps; i++)
        {
            float t = i / (float)steps;
            float cx = padX + t * spanX;
            float cy = midY - MathF.Sin(t * MathF.Tau) * (6.8f * TexScale);

            if (_scatter > 0.02f && !_binaryMode)
            {
                float jitter = (DeterministicHash(i * 17 + 3) - 0.5f) * 2f;
                cy += jitter * Math.Min(9.5f * TexScale, baseR * 0.65f * Math.Min(2.0f, _scatter));
                cx += (DeterministicHash(i * 31 + 11) - 0.5f) * Math.Min(6.0f * TexScale, _scatter * 3.0f * TexScale);
            }

            float taper = MathF.Sin(t * MathF.PI);
            float pressure = _pressureSize ? MathF.Pow(taper, 0.72f) : 1.0f;
            float rx = Math.Max(0.65f * TexScale, baseR * (_minSize + (1f - _minSize) * pressure));
            float ry = Math.Max(0.55f * TexScale, rx * _roundness);
            float outerX = rx + (_binaryMode ? 0.25f : 0.9f) * TexScale;
            float outerY = ry + (_binaryMode ? 0.25f : 0.9f) * TexScale;

            int x0 = Math.Max(0, (int)MathF.Floor(cx - outerX));
            int x1 = Math.Min(TexWidth - 1, (int)MathF.Ceiling(cx + outerX));
            int y0 = Math.Max(0, (int)MathF.Floor(cy - outerY));
            int y1 = Math.Min(TexHeight - 1, (int)MathF.Ceiling(cy + outerY));

            for (int y = y0; y <= y1; y++)
            {
                float dy = (y - cy) / Math.Max(0.5f, ry);
                for (int x = x0; x <= x1; x++)
                {
                    float dx = (x - cx) / Math.Max(0.5f, rx);
                    float dist = MathF.Sqrt(dx * dx + dy * dy);
                    if (dist > 1.0f + (_binaryMode ? 0.05f : 0.16f)) continue;

                    float alpha;
                    if (_binaryMode)
                    {
                        alpha = dist <= 1.0f ? 1f : 0f;
                    }
                    else
                    {
                        float inner = hard * 0.86f;
                        if (dist <= inner)
                        {
                            alpha = 1f;
                        }
                        else
                        {
                            float u = (dist - inner) / Math.Max(0.14f, 1.08f - inner);
                            alpha = Math.Clamp(1f - u, 0f, 1f);
                            alpha = alpha * alpha * (3f - 2f * alpha);
                        }
                    }

                    if (hasGrain && !_binaryMode)
                    {
                        float g = DeterministicHash(y * 197 + x * 37 + 5);
                        float grainAmt = _hasDualTip ? 0.42f : 0.28f;
                        alpha *= (1f - grainAmt) + grainAmt * (0.45f + 0.55f * g);
                    }

                    int p = y * TexWidth + x;
                    if (alpha > accum[p]) accum[p] = alpha;
                }
            }
        }

        for (int i = 0; i < accum.Length; i++)
        {
            float a = accum[i] * effOpacity;
            if (a <= 0.002f) continue;
            int idx = i * 4;
            if (_transparentErase)
            {
                byte bgB = _pixels[idx];
                byte bgG = _pixels[idx + 1];
                byte bgR = _pixels[idx + 2];
                float target = isDark ? 24f : 252f;
                _pixels[idx] = (byte)Math.Clamp(bgB + (target - bgB) * a, 0, 255);
                _pixels[idx + 1] = (byte)Math.Clamp(bgG + (target - bgG) * a, 0, 255);
                _pixels[idx + 2] = (byte)Math.Clamp(bgR + (target - bgR) * a, 0, 255);
                _pixels[idx + 3] = 255;
            }
            else
            {
                // Premultiplied BGRA8 required by WriteableBitmap
                _pixels[idx] = (byte)Math.Clamp(MathF.Round(inkB * a), 0, 255);
                _pixels[idx + 1] = (byte)Math.Clamp(MathF.Round(inkG * a), 0, 255);
                _pixels[idx + 2] = (byte)Math.Clamp(MathF.Round(inkR * a), 0, 255);
                _pixels[idx + 3] = (byte)Math.Clamp(MathF.Round(255f * a), 0, 255);
            }
        }

        using var stream = _bitmap.PixelBuffer.AsStream();
        stream.Position = 0;
        stream.Write(_pixels, 0, _pixels.Length);
        _bitmap.Invalidate();
    }
}
