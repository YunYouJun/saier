using System.Runtime.InteropServices.WindowsRuntime;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.UI;

namespace SaierWin.Controls;

/// <summary>
/// Lightweight 34px live brush stroke S-curve preview rendered into a cached <see cref="WriteableBitmap"/>.
/// Re-renders only when brush parameters or the active theme change.
/// </summary>
public sealed class BrushStrokePreview : Grid
{
    private const int TexWidth = 220;
    private const int TexHeight = 34;

    private readonly Border _frame;
    private readonly Image _image;
    private readonly WriteableBitmap _bitmap;
    private readonly byte[] _pixels = new byte[TexWidth * TexHeight * 4];

    private float _diameterPx = 16f;
    private float _opacity = 1f;
    private float _hardness = 0.85f;
    private float _minSize = 0.1f;
    private bool _pressureSize = true;
    private bool _binaryMode;
    private bool _transparentErase;
    private bool _initialized;

    public BrushStrokePreview()
    {
        Height = 34;
        _frame = new Border
        {
            CornerRadius = new CornerRadius(4),
            BorderThickness = new Thickness(1),
            Padding = new Thickness(2),
        };

        _bitmap = new WriteableBitmap(TexWidth, TexHeight);
        _image = new Image
        {
            Source = _bitmap,
            Stretch = Stretch.Uniform,
            HorizontalAlignment = HorizontalAlignment.Stretch,
            VerticalAlignment = VerticalAlignment.Stretch,
            IsHitTestVisible = false,
        };
        _frame.Child = _image;
        Children.Add(_frame);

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
        bool transparentErase)
    {
        if (_initialized
            && MathF.Abs(_diameterPx - diameterPx) < 0.05f
            && MathF.Abs(_opacity - opacity) < 0.005f
            && MathF.Abs(_hardness - hardness) < 0.005f
            && MathF.Abs(_minSize - minSize) < 0.005f
            && _pressureSize == pressureSize
            && _binaryMode == binaryMode
            && _transparentErase == transparentErase)
        {
            return;
        }

        _diameterPx = diameterPx;
        _opacity = Math.Clamp(opacity, 0.02f, 1f);
        _hardness = Math.Clamp(hardness, 0f, 1f);
        _minSize = Math.Clamp(minSize, 0f, 1f);
        _pressureSize = pressureSize;
        _binaryMode = binaryMode;
        _transparentErase = transparentErase;
        Redraw();
    }

    private void ApplyThemeBrushes()
    {
        string themeKey = ActualTheme == ElementTheme.Dark ? "Dark" : "Light";
        if (Application.Current.Resources.ThemeDictionaries.TryGetValue(themeKey, out object? tdObj) && tdObj is ResourceDictionary td)
        {
            if (td.TryGetValue("StudioWellBg", out object? bg) && bg is Brush bgBrush) _frame.Background = bgBrush;
            if (td.TryGetValue("StudioBorderBrush", out object? br) && br is Brush brBrush) _frame.BorderBrush = brBrush;
        }
    }

    private void Redraw()
    {
        bool isDark = ActualTheme == ElementTheme.Dark;
        byte inkR = isDark ? (byte)235 : (byte)28;
        byte inkG = isDark ? (byte)238 : (byte)30;
        byte inkB = isDark ? (byte)245 : (byte)36;

        // Clear to transparent (or subtle checkerboard when erasing)
        for (int y = 0; y < TexHeight; y++)
        {
            for (int x = 0; x < TexWidth; x++)
            {
                int idx = (y * TexWidth + x) * 4;
                if (_transparentErase)
                {
                    bool check = ((x / 6) + (y / 6)) % 2 == 0;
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

        // Visual radius compressed logarithmically so 1px..400px all read clearly inside 34px height
        float baseR = Math.Clamp(1.1f + MathF.Sqrt(Math.Max(0.5f, _diameterPx)) * 0.92f, 1.1f, 12.0f);
        float hard = _binaryMode ? 1.0f : _hardness;
        float effOpacity = _transparentErase ? 0.85f : _opacity;

        const float padX = 14f;
        const float spanX = TexWidth - padX * 2f;
        const float midY = TexHeight * 0.5f;
        const int steps = 220;

        float[] accum = new float[TexWidth * TexHeight];
        for (int i = 0; i <= steps; i++)
        {
            float t = i / (float)steps;
            float cx = padX + t * spanX;
            float cy = midY - MathF.Sin(t * MathF.Tau) * 5.8f;

            // Smooth tapered pressure profile: thin tips, fuller middle
            float taper = MathF.Sin(t * MathF.PI);
            float pressure = _pressureSize ? MathF.Pow(taper, 0.72f) : 1.0f;
            float r = Math.Max(0.65f, baseR * (_minSize + (1f - _minSize) * pressure));
            float outer = r + (_binaryMode ? 0.25f : 0.85f);

            int x0 = Math.Max(0, (int)MathF.Floor(cx - outer));
            int x1 = Math.Min(TexWidth - 1, (int)MathF.Ceiling(cx + outer));
            int y0 = Math.Max(0, (int)MathF.Floor(cy - outer));
            int y1 = Math.Min(TexHeight - 1, (int)MathF.Ceiling(cy + outer));

            for (int y = y0; y <= y1; y++)
            {
                float dy = y - cy;
                for (int x = x0; x <= x1; x++)
                {
                    float dx = x - cx;
                    float dist = MathF.Sqrt(dx * dx + dy * dy);
                    if (dist > outer) continue;

                    float alpha;
                    if (_binaryMode)
                    {
                        alpha = dist <= r ? 1f : 0f;
                    }
                    else
                    {
                        float inner = r * hard * 0.88f;
                        if (dist <= inner)
                        {
                            alpha = 1f;
                        }
                        else
                        {
                            float u = (dist - inner) / Math.Max(0.35f, r - inner + 0.55f);
                            alpha = Math.Clamp(1f - u, 0f, 1f);
                            alpha = alpha * alpha * (3f - 2f * alpha);
                        }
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
                // Punch stroke out visually with crisp neutral white/dark overlay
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
