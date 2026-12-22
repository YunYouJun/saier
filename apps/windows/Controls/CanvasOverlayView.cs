using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using SaierWin.Models;
using Windows.Foundation;
using Windows.UI;

namespace SaierWin.Controls;

/// <summary>
/// Zero-churn 120Hz canvas overlay rendering the live brush size ring (supporting elliptical
/// roundness/rotation and eraser tint), pinpoint center reticle, Ctrl+Alt resize HUD pill,
/// SAI2 stabilizer tether string, and marching-ants selection previews.
/// </summary>
public sealed partial class CanvasOverlayView : Canvas
{
    private readonly Canvas _sceneOverlayLayer;
    private readonly Canvas _selectionLayer;
    private readonly Line _stabilizerLine;
    private readonly Ellipse _stabilizerDot;

    private readonly Ellipse _brushOuterRing;
    private readonly Ellipse _brushInnerRing;
    private readonly RotateTransform _outerRotate = new();
    private readonly RotateTransform _innerRotate = new();
    private readonly Ellipse _centerDotOuter;
    private readonly Ellipse _centerDotInner;

    private readonly Border _resizePill;
    private readonly TextBlock _resizePillText;

    private readonly SolidColorBrush _paintInnerBrush = new(Color.FromArgb(242, 255, 255, 255));
    private readonly SolidColorBrush _eraseInnerBrush = new(Color.FromArgb(245, 56, 189, 248));
    private readonly SolidColorBrush _resizeInnerBrush = new(Color.FromArgb(248, 96, 165, 250));
    private readonly SolidColorBrush _selDarkBrush = new(Color.FromArgb(184, 15, 18, 24));
    private readonly SolidColorBrush _selLightBrush = new(Color.FromArgb(245, 255, 255, 255));
    private readonly SolidColorBrush _lassoFillBrush = new(Color.FromArgb(228, 96, 165, 250));
    private readonly SolidColorBrush _accentBrush = new(Color.FromArgb(255, 37, 99, 235));
    private readonly SolidColorBrush _accentSoftBrush = new(Color.FromArgb(170, 37, 99, 235));
    private readonly SolidColorBrush _accentSelectionFill = new(Color.FromArgb(72, 37, 99, 235));
    private readonly SolidColorBrush _accentPreeditFill = new(Color.FromArgb(36, 37, 99, 235));
    private readonly SolidColorBrush _cyanBrush = new(Color.FromArgb(220, 6, 182, 212));
    private readonly SolidColorBrush _cyanFillBrush = new(Color.FromArgb(16, 6, 182, 212));
    private readonly SolidColorBrush _purpleBrush = new(Color.FromArgb(200, 168, 85, 247));
    private readonly SolidColorBrush _amberBrush = new(Color.FromArgb(230, 245, 158, 11));
    private readonly SolidColorBrush _whiteBrush = new(Color.FromArgb(255, 255, 255, 255));
    private readonly SolidColorBrush _darkHaloBrush = new(Color.FromArgb(145, 15, 18, 24));
    private readonly SolidColorBrush _hudPillBrush = new(Color.FromArgb(196, 15, 18, 24));
    private readonly FontFamily _monoFont = new("Cascadia Mono, Consolas");

    private bool _resizeActive;

    public CanvasOverlayView()
    {
        IsHitTestVisible = false;
        Clip = new RectangleGeometry();
        SizeChanged += (_, e) =>
        {
            if (Clip is RectangleGeometry rg)
            {
                rg.Rect = new Rect(0, 0, Math.Max(0, e.NewSize.Width), Math.Max(0, e.NewSize.Height));
            }
        };

        _sceneOverlayLayer = new Canvas { IsHitTestVisible = false };
        Children.Add(_sceneOverlayLayer);

        _selectionLayer = new Canvas { IsHitTestVisible = false };
        Children.Add(_selectionLayer);

        _stabilizerLine = new Line
        {
            Stroke = new SolidColorBrush(Color.FromArgb(204, 96, 165, 250)),
            StrokeThickness = 1.35,
            StrokeDashArray = [4.0, 3.0],
            Visibility = Visibility.Collapsed,
            IsHitTestVisible = false,
        };
        _stabilizerDot = new Ellipse
        {
            Width = 5,
            Height = 5,
            Fill = new SolidColorBrush(Color.FromArgb(230, 96, 165, 250)),
            Visibility = Visibility.Collapsed,
            IsHitTestVisible = false,
        };
        Children.Add(_stabilizerLine);
        Children.Add(_stabilizerDot);

        _brushOuterRing = new Ellipse
        {
            Stroke = new SolidColorBrush(Color.FromArgb(188, 15, 18, 24)),
            StrokeThickness = 2.1,
            Visibility = Visibility.Collapsed,
            IsHitTestVisible = false,
            RenderTransformOrigin = new Point(0.5, 0.5),
            RenderTransform = _outerRotate,
        };
        _brushInnerRing = new Ellipse
        {
            Stroke = _paintInnerBrush,
            StrokeThickness = 1.2,
            Visibility = Visibility.Collapsed,
            IsHitTestVisible = false,
            RenderTransformOrigin = new Point(0.5, 0.5),
            RenderTransform = _innerRotate,
        };
        _centerDotOuter = new Ellipse
        {
            Width = 4,
            Height = 4,
            Fill = new SolidColorBrush(Color.FromArgb(176, 15, 18, 24)),
            Visibility = Visibility.Collapsed,
            IsHitTestVisible = false,
        };
        _centerDotInner = new Ellipse
        {
            Width = 2,
            Height = 2,
            Fill = new SolidColorBrush(Color.FromArgb(245, 255, 255, 255)),
            Visibility = Visibility.Collapsed,
            IsHitTestVisible = false,
        };
        Children.Add(_brushOuterRing);
        Children.Add(_brushInnerRing);
        Children.Add(_centerDotOuter);
        Children.Add(_centerDotInner);

        _resizePillText = new TextBlock
        {
            FontSize = 11,
            FontFamily = new FontFamily("Cascadia Mono, Consolas"),
            Foreground = new SolidColorBrush(Color.FromArgb(250, 245, 248, 255)),
            Text = "16 px",
        };
        _resizePill = new Border
        {
            Background = new SolidColorBrush(Color.FromArgb(218, 18, 20, 26)),
            CornerRadius = new CornerRadius(5),
            Padding = new Thickness(7, 2, 7, 2),
            Child = _resizePillText,
            Visibility = Visibility.Collapsed,
            IsHitTestVisible = false,
        };
        Children.Add(_resizePill);
    }

    public void UpdateBrushCursor(
        double x,
        double y,
        bool visible,
        float screenRadiusPx,
        float roundness,
        float totalRotationDeg,
        bool isEraserMode)
    {
        if (_resizeActive)
        {
            return;
        }
        if (!visible)
        {
            HideCursor();
            return;
        }

        float r = Math.Clamp(screenRadiusPx, 2.5f, 900f);
        float rn = Math.Clamp(roundness, 0.08f, 1.0f);
        double outerW = (r + 0.75) * 2.0;
        double outerH = (r * rn + 0.75) * 2.0;
        double innerW = r * 2.0;
        double innerH = (r * rn) * 2.0;

        _brushOuterRing.Width = outerW;
        _brushOuterRing.Height = outerH;
        SetLeft(_brushOuterRing, x - outerW * 0.5);
        SetTop(_brushOuterRing, y - outerH * 0.5);
        _outerRotate.Angle = rn < 0.99f ? totalRotationDeg : 0.0;
        _brushOuterRing.Visibility = Visibility.Visible;

        _brushInnerRing.Width = innerW;
        _brushInnerRing.Height = innerH;
        _brushInnerRing.Stroke = isEraserMode ? _eraseInnerBrush : _paintInnerBrush;
        SetLeft(_brushInnerRing, x - innerW * 0.5);
        SetTop(_brushInnerRing, y - innerH * 0.5);
        _innerRotate.Angle = rn < 0.99f ? totalRotationDeg : 0.0;
        _brushInnerRing.Visibility = Visibility.Visible;

        SetLeft(_centerDotOuter, x - 2.0);
        SetTop(_centerDotOuter, y - 2.0);
        _centerDotOuter.Visibility = Visibility.Visible;

        SetLeft(_centerDotInner, x - 1.0);
        SetTop(_centerDotInner, y - 1.0);
        _centerDotInner.Visibility = Visibility.Visible;
    }

    public void UpdateResizeHud(double anchorX, double anchorY, float screenRadiusPx, float docDiameterPx, bool active)
    {
        _resizeActive = active;
        if (!active)
        {
            _resizePill.Visibility = Visibility.Collapsed;
            return;
        }

        float r = Math.Clamp(screenRadiusPx, 3.0f, 900f);
        double outerD = (r + 1.0) * 2.0;
        double innerD = r * 2.0;

        _brushOuterRing.Width = outerD;
        _brushOuterRing.Height = outerD;
        SetLeft(_brushOuterRing, anchorX - outerD * 0.5);
        SetTop(_brushOuterRing, anchorY - outerD * 0.5);
        _outerRotate.Angle = 0.0;
        _brushOuterRing.Visibility = Visibility.Visible;

        _brushInnerRing.Width = innerD;
        _brushInnerRing.Height = innerD;
        _brushInnerRing.Stroke = _resizeInnerBrush;
        SetLeft(_brushInnerRing, anchorX - innerD * 0.5);
        SetTop(_brushInnerRing, anchorY - innerD * 0.5);
        _innerRotate.Angle = 0.0;
        _brushInnerRing.Visibility = Visibility.Visible;

        _centerDotOuter.Visibility = Visibility.Collapsed;
        _centerDotInner.Visibility = Visibility.Collapsed;

        _resizePillText.Text = $"{MathF.Round(docDiameterPx)} px";
        _resizePill.Visibility = Visibility.Visible;
        double pillY = Math.Max(8.0, anchorY - r - 28.0);
        SetLeft(_resizePill, Math.Max(8.0, anchorX - 24.0));
        SetTop(_resizePill, pillY);
    }

    public void HideCursor()
    {
        if (_resizeActive)
        {
            return;
        }
        _brushOuterRing.Visibility = Visibility.Collapsed;
        _brushInnerRing.Visibility = Visibility.Collapsed;
        _centerDotOuter.Visibility = Visibility.Collapsed;
        _centerDotInner.Visibility = Visibility.Collapsed;
    }

    internal void UpdateSelectionOverlay(SelectionOverlayDto overlay)
    {
        // 1. Stabilizer tether string (S-1 ~ S-7)
        if (overlay.StabilizerGuideScreen is { Count: >= 2 } guide
            && guide[0] is { Length: >= 2 } g0
            && guide[1] is { Length: >= 2 } g1)
        {
            _stabilizerLine.X1 = g0[0];
            _stabilizerLine.Y1 = g0[1];
            _stabilizerLine.X2 = g1[0];
            _stabilizerLine.Y2 = g1[1];
            _stabilizerLine.Visibility = Visibility.Visible;

            SetLeft(_stabilizerDot, g0[0] - 2.5);
            SetTop(_stabilizerDot, g0[1] - 2.5);
            _stabilizerDot.Visibility = Visibility.Visible;
        }
        else
        {
            _stabilizerLine.Visibility = Visibility.Collapsed;
            _stabilizerDot.Visibility = Visibility.Collapsed;
        }

        // 2. Selection loops & drag previews
        _selectionLayer.Children.Clear();

        foreach (var loop in overlay.SelectionLoopsScreen)
        {
            if (loop.Count < 3) continue;
            AddClosedStroke(loop, _selDarkBrush, _selLightBrush, 1.35, dashed: true);
        }

        if (overlay.ActiveRectPreviewScreen is { Count: >= 4 } rectPts)
        {
            AddClosedStroke(rectPts, _selDarkBrush, _selLightBrush, 1.5, dashed: true);
        }

        if (overlay.ActiveLassoPreviewScreen.Count >= 2)
        {
            var topBrush = overlay.ActiveLassoFillMode ? _lassoFillBrush : _selLightBrush;
            if (overlay.ActiveSelectionPreviewClosed && overlay.ActiveLassoPreviewScreen.Count >= 3)
            {
                AddClosedStroke(overlay.ActiveLassoPreviewScreen, _selDarkBrush, topBrush, 1.5, dashed: !overlay.ActiveLassoFillMode);
            }
            else
            {
                AddOpenStroke(overlay.ActiveLassoPreviewScreen, _selDarkBrush, topBrush, 1.5, dashed: !overlay.ActiveLassoFillMode);
            }
        }
    }

    internal void UpdateSceneOverlay(StudioSnapshot snap)
    {
        _sceneOverlayLayer.Children.Clear();
        double width = Math.Max(1.0, ActualWidth);
        double height = Math.Max(1.0, ActualHeight);

        // 1. Symmetry guide lines
        if (snap.SymmetryMode is not ("off" or "none" or "") && snap.SymmetryAxisScreen.Length >= 2)
        {
            double ax = snap.SymmetryAxisScreen[0];
            double ay = snap.SymmetryAxisScreen[1];
            switch (snap.SymmetryMode)
            {
                case "vertical":
                    AddSceneLine(ax, 0, ax, height, _accentSoftBrush, 1.1, dashed: true);
                    break;
                case "horizontal":
                    AddSceneLine(0, ay, width, ay, _accentSoftBrush, 1.1, dashed: true);
                    break;
                case "quad":
                    AddSceneLine(ax, 0, ax, height, _accentSoftBrush, 1.1, dashed: true);
                    AddSceneLine(0, ay, width, ay, _accentSoftBrush, 1.1, dashed: true);
                    break;
                case "radial":
                    int count = Math.Max(2, (int)snap.SymmetryRadialCount);
                    double radius = Math.Sqrt(width * width + height * height);
                    for (int i = 0; i < count; i++)
                    {
                        double angle = (i / (double)count) * Math.PI;
                        double dx = Math.Cos(angle) * radius;
                        double dy = Math.Sin(angle) * radius;
                        AddSceneLine(ax - dx, ay - dy, ax + dx, ay + dy, _accentSoftBrush, 1.0, dashed: true);
                    }
                    break;
            }
        }

        // 2. Independent Ruler Layer guides
        foreach (var ruler in snap.RulerLayers)
        {
            if (!ruler.Visible || ruler.OriginScreen.Length < 2 || ruler.RadiiScreen.Length < 2)
            {
                continue;
            }
            double ox = ruler.OriginScreen[0];
            double oy = ruler.OriginScreen[1];
            byte cR = ruler.GuideColor.Length >= 3 ? ToByte(ruler.GuideColor[0]) : (byte)61;
            byte cG = ruler.GuideColor.Length >= 3 ? ToByte(ruler.GuideColor[1]) : (byte)143;
            byte cB = ruler.GuideColor.Length >= 3 ? ToByte(ruler.GuideColor[2]) : (byte)245;
            double alpha = Math.Clamp(ruler.GuideOpacity, 0.1f, 1.0f) * (ruler.IsFocused ? 0.85 : 0.45);
            byte aByte = (byte)Math.Clamp(Math.Round(alpha * 255.0), 16, 255);
            byte rayAlpha = (byte)Math.Clamp(Math.Round(alpha * 0.72 * 255.0), 12, 255);
            var guideBrush = new SolidColorBrush(Color.FromArgb(aByte, cR, cG, cB));
            var defaultRayBrush = new SolidColorBrush(Color.FromArgb(rayAlpha, cR, cG, cB));
            var cyanRayBrush = new SolidColorBrush(Color.FromArgb(rayAlpha, 6, 182, 212));
            var purpleRayBrush = new SolidColorBrush(Color.FromArgb(rayAlpha, 168, 85, 247));
            double lineW = ruler.IsFocused ? 1.5 : 1.0;

            foreach (var ray in ruler.RaysScreen)
            {
                if (ray.Length < 5) continue;
                int axis = (int)MathF.Round(ray[0]);
                var rayBrush = axis switch
                {
                    1 => cyanRayBrush,
                    2 => purpleRayBrush,
                    _ => defaultRayBrush,
                };
                AddSceneLine(ray[1], ray[2], ray[3], ray[4], rayBrush, 1.0, dashed: false);
            }

            if (ruler.HorizonScreen is { Count: >= 2 } horizon &&
                horizon[0].Length >= 2 && horizon[1].Length >= 2)
            {
                AddSceneLine(horizon[0][0], horizon[0][1], horizon[1][0], horizon[1][1], _darkHaloBrush, 3.0, dashed: false);
                AddSceneLine(horizon[0][0], horizon[0][1], horizon[1][0], horizon[1][1], _amberBrush, ruler.IsFocused ? 1.75 : 1.1, dashed: false);
            }

            if (ruler.Kind == "ellipse")
            {
                double rx = Math.Max(0.5, ruler.RadiiScreen[0]);
                double ry = Math.Max(0.5, ruler.RadiiScreen[1]);
                double aSin = Math.Sin(ruler.AngleRad);
                double aCos = Math.Cos(ruler.AngleRad);
                double rotRad = snap.RotationDeg * Math.PI / 180.0;
                double rSin = Math.Sin(rotRad);
                double rCos = Math.Cos(rotRad);
                double fx = snap.FlipH ? -1.0 : 1.0;
                (double X, double Y) Xform(double vx, double vy)
                {
                    double mvx = vx * fx;
                    return (mvx * rCos - vy * rSin, mvx * rSin + vy * rCos);
                }
                var ux = Xform(rx * aCos, rx * aSin);
                var uy = Xform(-ry * aSin, ry * aCos);
                var pts = new PointCollection();
                for (int i = 0; i <= 64; i++)
                {
                    double t = (i / 64.0) * 2.0 * Math.PI;
                    double ct = Math.Cos(t);
                    double st = Math.Sin(t);
                    pts.Add(new Point(ox + ux.X * ct + uy.X * st, oy + ux.Y * ct + uy.Y * st));
                }
                _sceneOverlayLayer.Children.Add(new Polyline
                {
                    Points = pts,
                    Stroke = guideBrush,
                    StrokeThickness = lineW,
                    IsHitTestVisible = false,
                });
                if (ruler.IsFocused)
                {
                    var axisBrush = new SolidColorBrush(Color.FromArgb((byte)Math.Clamp(aByte * 0.45, 10, 255), cR, cG, cB));
                    AddSceneLine(ox - ux.X, oy - ux.Y, ox + ux.X, oy + ux.Y, axisBrush, 1.0, dashed: false);
                    AddSceneLine(ox - uy.X, oy - uy.Y, ox + uy.X, oy + uy.Y, axisBrush, 1.0, dashed: false);
                    var rotH = ruler.Handles.FirstOrDefault(h => h.Kind == "rotate");
                    if (rotH is { PosScreen.Length: >= 2 })
                    {
                        AddSceneLine(ox - uy.X, oy - uy.Y, rotH.PosScreen[0], rotH.PosScreen[1], guideBrush, 1.2, dashed: false);
                    }
                }
            }
            else if (ruler.Kind == "concentric")
            {
                double baseR = Math.Max(16.0, ruler.RadiiScreen[0]);
                for (int k = 1; k <= 3; k++)
                {
                    double r = baseR * k * 0.5;
                    var ring = new Ellipse
                    {
                        Width = r * 2.0,
                        Height = r * 2.0,
                        Stroke = guideBrush,
                        StrokeThickness = lineW,
                        IsHitTestVisible = false,
                    };
                    SetLeft(ring, ox - r);
                    SetTop(ring, oy - r);
                    _sceneOverlayLayer.Children.Add(ring);
                }
            }

            var hMove = ruler.Handles.FirstOrDefault(h => h.Kind == "horizon_move");
            var hRot = ruler.Handles.FirstOrDefault(h => h.Kind == "horizon_rotate");
            if (hMove is { PosScreen.Length: >= 2 } && hRot is { PosScreen.Length: >= 2 })
            {
                AddSceneLine(hMove.PosScreen[0], hMove.PosScreen[1], hRot.PosScreen[0], hRot.PosScreen[1], _amberBrush, 1.25, dashed: false);
            }

            foreach (var h in ruler.Handles)
            {
                if (h.PosScreen.Length < 2) continue;
                double hx = h.PosScreen[0];
                double hy = h.PosScreen[1];
                double r = (h.Active || h.Hovered) ? 6.5 : 5.0;
                Brush fill = h.Active
                    ? _accentBrush
                    : (h.Hovered || h.Kind is "horizon_move" or "horizon_rotate")
                        ? _amberBrush
                        : new SolidColorBrush(Color.FromArgb(255, cR, cG, cB));

                if (h.Kind is "horizon_move" or "horizon_rotate")
                {
                    var diamond = new Polygon
                    {
                        Points =
                        [
                            new Point(hx, hy - r),
                            new Point(hx + r, hy),
                            new Point(hx, hy + r),
                            new Point(hx - r, hy),
                        ],
                        Fill = fill,
                        Stroke = _whiteBrush,
                        StrokeThickness = 1.4,
                        IsHitTestVisible = false,
                    };
                    _sceneOverlayLayer.Children.Add(diamond);
                }
                else
                {
                    AddSceneCircle(hx, hy, r, fill, _whiteBrush, 1.4);
                }

                if (ruler.IsFocused && !string.IsNullOrEmpty(h.Label))
                {
                    var tag = new Border
                    {
                        Background = _hudPillBrush,
                        CornerRadius = new CornerRadius(3),
                        Padding = new Thickness(4, 1, 4, 1),
                        IsHitTestVisible = false,
                        Child = new TextBlock
                        {
                            Text = h.Label,
                            FontSize = 9.5,
                            Foreground = _whiteBrush,
                        },
                    };
                    SetLeft(tag, hx + 8);
                    SetTop(tag, hy - 20);
                    _sceneOverlayLayer.Children.Add(tag);
                }
            }
        }

        // 2b. Non-destructive print & merchandise template overlay (bleed, trim, safe, fold, punch, slot, even-odd mask)
        if (snap.PrintTemplateOverlay is { Visible: true } printOv)
        {
            if (printOv.ShowTrimMask && printOv.MaskOpacity > 0.01f &&
                printOv.CanvasQuadScreen.Count == 4 && printOv.TrimMaskScreen.Count >= 3)
            {
                var geo = new PathGeometry { FillRule = FillRule.EvenOdd };
                var outerFig = BuildClosedFigure(printOv.CanvasQuadScreen);
                var innerFig = BuildClosedFigure(printOv.TrimMaskScreen);
                if (outerFig is not null) geo.Figures.Add(outerFig);
                if (innerFig is not null) geo.Figures.Add(innerFig);
                byte maskAlpha = (byte)Math.Clamp(Math.Round(printOv.MaskOpacity * 255.0), 0, 242);
                _sceneOverlayLayer.Children.Add(new Microsoft.UI.Xaml.Shapes.Path
                {
                    Data = geo,
                    Fill = new SolidColorBrush(Color.FromArgb(maskAlpha, 12, 14, 18)),
                    IsHitTestVisible = false,
                });
            }

            foreach (var guide in printOv.Guides)
            {
                if (guide.PointsScreen.Count < 2) continue;
                var pts = new PointCollection();
                foreach (var pt in guide.PointsScreen)
                {
                    if (pt.Length >= 2) pts.Add(new Point(pt[0], pt[1]));
                }
                if (pts.Count < 2) continue;
                if (guide.Closed) pts.Add(pts[0]);

                var (strokeColor, thickness, dashed) = guide.Role switch
                {
                    "bleed" => (Color.FromArgb(215, 239, 68, 68), 1.3, true),
                    "trim" => (Color.FromArgb(235, 6, 182, 212), 1.6, false),
                    "safe" => (Color.FromArgb(210, 34, 197, 94), 1.2, true),
                    "fold" => (Color.FromArgb(225, 245, 158, 11), 1.3, true),
                    _ => (Color.FromArgb(225, 168, 85, 247), 1.3, true),
                };
                var poly = new Polyline
                {
                    Points = pts,
                    Stroke = new SolidColorBrush(strokeColor),
                    StrokeThickness = thickness,
                    IsHitTestVisible = false,
                };
                if (dashed)
                {
                    poly.StrokeDashArray = [6.0, 4.0];
                }
                _sceneOverlayLayer.Children.Add(poly);
            }
        }

        // 3. Shift straight-line preview
        if (snap.StraightLinePreviewScreen is { Count: >= 2 } sl &&
            sl[0].Length >= 2 && sl[1].Length >= 2)
        {
            AddSceneLine(sl[0][0], sl[0][1], sl[1][0], sl[1][1], _accentBrush, 1.25, dashed: true);
        }

        // 4. Gradient drag direction & radial preview
        if (snap.GradientPreviewScreen is { Count: >= 2 } gp &&
            gp[0].Length >= 2 && gp[1].Length >= 2)
        {
            double ax = gp[0][0], ay = gp[0][1];
            double bx = gp[1][0], by = gp[1][1];
            AddSceneLine(ax, ay, bx, by, _accentBrush, 2.0, dashed: false);
            if (snap.GradientRadial)
            {
                double rad = Math.Sqrt((bx - ax) * (bx - ax) + (by - ay) * (by - ay));
                if (rad > 0.5)
                {
                    var ring = new Ellipse
                    {
                        Width = rad * 2.0,
                        Height = rad * 2.0,
                        Stroke = _accentSoftBrush,
                        StrokeThickness = 1.25,
                        StrokeDashArray = [5.0, 4.0],
                        IsHitTestVisible = false,
                    };
                    SetLeft(ring, ax - rad);
                    SetTop(ring, ay - rad);
                    _sceneOverlayLayer.Children.Add(ring);
                }
            }
            AddSceneCircle(ax, ay, 4.0, _accentBrush, _whiteBrush, 1.2);
            AddSceneCircle(bx, by, 4.0, null, _darkHaloBrush, 3.0);
            AddSceneCircle(bx, by, 4.0, null, _whiteBrush, 1.5);
        }

        // 5. Vector curve preview & control points
        if (snap.VectorCurvePreviewScreen.Count >= 2)
        {
            var pts = ToPointCollection(snap.VectorCurvePreviewScreen);
            _sceneOverlayLayer.Children.Add(new Polyline
            {
                Points = pts,
                Stroke = _accentBrush,
                StrokeThickness = 1.5,
                IsHitTestVisible = false,
            });
        }
        foreach (var pt in snap.VectorControlPointsScreen)
        {
            if (pt.Length < 4) continue;
            double cx = pt[0];
            double cy = pt[1];
            bool selected = pt[3] > 0.5f;
            double r = selected ? 5.0 : 3.5;
            AddSceneCircle(cx, cy, r, selected ? _accentBrush : _whiteBrush, _accentBrush, 1.4);
            if (snap.Tool == "vector_pressure" && selected)
            {
                string pct = $"{MathF.Round(MathF.Max(0f, pt[2]) * 100f)}%";
                var pill = new Border
                {
                    Background = _hudPillBrush,
                    CornerRadius = new CornerRadius(4),
                    Padding = new Thickness(5, 2, 5, 2),
                    IsHitTestVisible = false,
                    Child = new TextBlock
                    {
                        Text = pct,
                        FontSize = 10,
                        FontFamily = _monoFont,
                        Foreground = _whiteBrush,
                    },
                };
                SetLeft(pill, cx + 8);
                SetTop(pill, Math.Max(4, cy - 22));
                _sceneOverlayLayer.Children.Add(pill);
            }
        }

        // 6. Free Transform wireframe, corners, rotate knob, and mesh warp handles
        if (snap.FreeTransformActive)
        {
            if (snap.TransformCornersScreen is { Count: >= 4 } corners &&
                corners[0].Length >= 2 && corners[1].Length >= 2 && corners[2].Length >= 2 && corners[3].Length >= 2)
            {
                AddScenePolygon(corners, null, _whiteBrush, 2.2);
                AddScenePolygon(corners, null, _accentBrush, 1.25);

                if (snap.TransformMode != "mesh_warp")
                {
                    if (snap.TransformRotateKnobScreen is { Length: >= 2 } knob)
                    {
                        double topMidX = (corners[0][0] + corners[1][0]) * 0.5;
                        double topMidY = (corners[0][1] + corners[1][1]) * 0.5;
                        AddSceneLine(topMidX, topMidY, knob[0], knob[1], _accentBrush, 1.25, dashed: false);
                        AddSceneCircle(knob[0], knob[1], 5.5, _whiteBrush, _accentBrush, 1.8);
                    }
                    foreach (var c in corners.Take(4))
                    {
                        AddSceneHandleSquare(c[0], c[1], 9.0, _whiteBrush, _accentBrush, 1.6);
                    }
                }
            }

            if (snap.TransformMode == "mesh_warp" && snap.TransformMeshPointsScreen.Count > 0)
            {
                int cols = Math.Max(2, snap.TransformMeshCols);
                int rows = Math.Max(2, snap.TransformMeshRows);
                var mesh = snap.TransformMeshPointsScreen;
                if (mesh.Count >= cols * rows)
                {
                    for (int r = 0; r < rows; r++)
                    {
                        for (int c = 0; c < cols; c++)
                        {
                            int idx = r * cols + c;
                            if (mesh[idx].Length < 2) continue;
                            if (c + 1 < cols && mesh[idx + 1].Length >= 2)
                            {
                                AddSceneLine(mesh[idx][0], mesh[idx][1], mesh[idx + 1][0], mesh[idx + 1][1], _accentSoftBrush, 1.0, dashed: false);
                            }
                            if (r + 1 < rows && mesh[idx + cols].Length >= 2)
                            {
                                AddSceneLine(mesh[idx][0], mesh[idx][1], mesh[idx + cols][0], mesh[idx + cols][1], _accentSoftBrush, 1.0, dashed: false);
                            }
                        }
                    }
                }
                foreach (var pt in mesh)
                {
                    if (pt.Length < 2) continue;
                    AddSceneCircle(pt[0], pt[1], 4.5, _whiteBrush, _accentBrush, 1.6);
                }
            }
        }

        // 7. Dual-color Eyedropper Loupe Ring
        if (snap.EyedropperLoupePos is { Length: >= 2 } lPos &&
            snap.EyedropperLoupeColor is { Length: >= 3 } lCol)
        {
            double cx = lPos[0];
            double cy = Math.Max(40.0, lPos[1] - 42.0);
            const double outerR = 24.0;
            const double innerR = 15.0;
            const double midR = (outerR + innerR) * 0.5;
            const double band = outerR - innerR;

            var newColor = Color.FromArgb(255, ToByte(lCol[0]), ToByte(lCol[1]), ToByte(lCol[2]));
            var cmp = snap.EyedropperCompareColor is { Length: >= 3 } ? snap.EyedropperCompareColor : snap.Color;
            var oldColor = cmp.Length >= 3
                ? Color.FromArgb(255, ToByte(cmp[0]), ToByte(cmp[1]), ToByte(cmp[2]))
                : newColor;

            AddSceneArc(cx, cy, midR, startLeft: true, newColor, band);
            AddSceneArc(cx, cy, midR, startLeft: false, oldColor, band);
            AddSceneCircle(cx, cy, outerR, null, _whiteBrush, 1.5);
            AddSceneCircle(cx, cy, innerR, null, _darkHaloBrush, 1.0);
        }

        // 8. On-Canvas Text Edit overlay (selection, IME preedit, box, rotate knob, caret)
        if (snap.TextEditOverlay is { BoxCornersScreen.Count: >= 4 } textOv)
        {
            foreach (var quad in textOv.SelectionQuadsScreen)
            {
                if (quad.Count >= 4) AddScenePolygon(quad, _accentSelectionFill, null, 0);
            }
            foreach (var quad in textOv.PreeditQuadsScreen)
            {
                if (quad.Count >= 4 && quad[2].Length >= 2 && quad[3].Length >= 2)
                {
                    AddScenePolygon(quad, _accentPreeditFill, null, 0);
                    AddSceneLine(quad[3][0], quad[3][1], quad[2][0], quad[2][1], _accentBrush, 2.0, dashed: false);
                }
            }
            AddScenePolygon(textOv.BoxCornersScreen, null, _accentBrush, 1.5);
            if (textOv.RotateKnobScreen.Length >= 2 &&
                textOv.BoxCornersScreen[0].Length >= 2 && textOv.BoxCornersScreen[1].Length >= 2)
            {
                double topMidX = (textOv.BoxCornersScreen[0][0] + textOv.BoxCornersScreen[1][0]) * 0.5;
                double topMidY = (textOv.BoxCornersScreen[0][1] + textOv.BoxCornersScreen[1][1]) * 0.5;
                AddSceneLine(topMidX, topMidY, textOv.RotateKnobScreen[0], textOv.RotateKnobScreen[1], _accentBrush, 1.4, dashed: false);
                AddSceneCircle(textOv.RotateKnobScreen[0], textOv.RotateKnobScreen[1], 5.0, _whiteBrush, _accentBrush, 1.6);
            }
            foreach (var c in textOv.BoxCornersScreen.Take(4))
            {
                if (c.Length >= 2) AddSceneHandleSquare(c[0], c[1], 8.0, _whiteBrush, _accentBrush, 1.5);
            }
            if (textOv.CaretScreen.Count >= 2 && textOv.CaretScreen[0].Length >= 2 && textOv.CaretScreen[1].Length >= 2)
            {
                AddSceneLine(textOv.CaretScreen[0][0], textOv.CaretScreen[0][1], textOv.CaretScreen[1][0], textOv.CaretScreen[1][1], _whiteBrush, 3.0, dashed: false);
                AddSceneLine(textOv.CaretScreen[0][0], textOv.CaretScreen[0][1], textOv.CaretScreen[1][0], textOv.CaretScreen[1][1], _accentBrush, 1.8, dashed: false);
            }
        }

        // 9. AI Lineart Cleanup ROI highlight
        if (snap.AiCleanupRunning && snap.AiCleanupRoiScreen is { Count: >= 4 } roi)
        {
            var poly = new Polygon
            {
                Points = ToPointCollection(roi),
                Fill = _cyanFillBrush,
                Stroke = _cyanBrush,
                StrokeThickness = 1.5,
                StrokeDashArray = [6.0, 4.0],
                IsHitTestVisible = false,
            };
            _sceneOverlayLayer.Children.Add(poly);
        }
    }

    private void AddSceneLine(double x1, double y1, double x2, double y2, Brush stroke, double thickness, bool dashed)
    {
        var line = new Line
        {
            X1 = x1,
            Y1 = y1,
            X2 = x2,
            Y2 = y2,
            Stroke = stroke,
            StrokeThickness = thickness,
            IsHitTestVisible = false,
        };
        if (dashed) line.StrokeDashArray = [5.0, 4.0];
        _sceneOverlayLayer.Children.Add(line);
    }

    private void AddSceneCircle(double cx, double cy, double r, Brush? fill, Brush? stroke, double thickness)
    {
        var e = new Ellipse
        {
            Width = r * 2.0,
            Height = r * 2.0,
            Fill = fill,
            Stroke = stroke,
            StrokeThickness = thickness,
            IsHitTestVisible = false,
        };
        SetLeft(e, cx - r);
        SetTop(e, cy - r);
        _sceneOverlayLayer.Children.Add(e);
    }

    private void AddSceneHandleSquare(double cx, double cy, double size, Brush fill, Brush stroke, double thickness)
    {
        var b = new Border
        {
            Width = size,
            Height = size,
            CornerRadius = new CornerRadius(2),
            Background = fill,
            BorderBrush = stroke,
            BorderThickness = new Thickness(thickness),
            IsHitTestVisible = false,
        };
        SetLeft(b, cx - size * 0.5);
        SetTop(b, cy - size * 0.5);
        _sceneOverlayLayer.Children.Add(b);
    }

    private void AddScenePolygon(List<float[]> rawPts, Brush? fill, Brush? stroke, double thickness)
    {
        _sceneOverlayLayer.Children.Add(new Polygon
        {
            Points = ToPointCollection(rawPts),
            Fill = fill,
            Stroke = stroke,
            StrokeThickness = thickness,
            IsHitTestVisible = false,
        });
    }

    private void AddSceneArc(double cx, double cy, double r, bool startLeft, Color color, double thickness)
    {
        var start = new Point(startLeft ? cx - r : cx + r, cy);
        var end = new Point(startLeft ? cx + r : cx - r, cy);
        var seg = new ArcSegment
        {
            Point = end,
            Size = new Size(r, r),
            IsLargeArc = false,
            SweepDirection = SweepDirection.Clockwise,
        };
        var fig = new PathFigure { StartPoint = start, IsClosed = false };
        fig.Segments.Add(seg);
        var geo = new PathGeometry();
        geo.Figures.Add(fig);
        _sceneOverlayLayer.Children.Add(new Microsoft.UI.Xaml.Shapes.Path
        {
            Data = geo,
            Stroke = new SolidColorBrush(color),
            StrokeThickness = thickness,
            IsHitTestVisible = false,
        });
    }

    private static byte ToByte(float v) => (byte)Math.Clamp(Math.Round(v * 255f), 0, 255);

    private void AddClosedStroke(List<float[]> rawPts, Brush under, Brush over, double thickness, bool dashed)
    {
        var pts = ToPointCollection(rawPts);
        _selectionLayer.Children.Add(new Polygon
        {
            Points = pts,
            Stroke = under,
            StrokeThickness = thickness + 0.8,
            IsHitTestVisible = false,
        });
        var top = new Polygon
        {
            Points = ToPointCollection(rawPts),
            Stroke = over,
            StrokeThickness = thickness,
            IsHitTestVisible = false,
        };
        if (dashed) top.StrokeDashArray = [4.0, 3.0];
        _selectionLayer.Children.Add(top);
    }

    private void AddOpenStroke(List<float[]> rawPts, Brush under, Brush over, double thickness, bool dashed)
    {
        _selectionLayer.Children.Add(new Polyline
        {
            Points = ToPointCollection(rawPts),
            Stroke = under,
            StrokeThickness = thickness + 0.8,
            IsHitTestVisible = false,
        });
        var top = new Polyline
        {
            Points = ToPointCollection(rawPts),
            Stroke = over,
            StrokeThickness = thickness,
            IsHitTestVisible = false,
        };
        if (dashed) top.StrokeDashArray = [4.0, 3.0];
        _selectionLayer.Children.Add(top);
    }

    private static PointCollection ToPointCollection(List<float[]> rawPts)
    {
        var col = new PointCollection();
        foreach (var p in rawPts)
        {
            if (p.Length >= 2)
            {
                col.Add(new Point(p[0], p[1]));
            }
        }
        return col;
    }

    private static PathFigure? BuildClosedFigure(List<float[]> rawPts)
    {
        var pts = rawPts.Where(p => p.Length >= 2).ToList();
        if (pts.Count < 3) return null;
        var fig = new PathFigure
        {
            StartPoint = new Point(pts[0][0], pts[0][1]),
            IsClosed = true,
            IsFilled = true,
        };
        for (int i = 1; i < pts.Count; i++)
        {
            fig.Segments.Add(new LineSegment { Point = new Point(pts[i][0], pts[i][1]) });
        }
        return fig;
    }
}
