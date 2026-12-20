using System.Globalization;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using SaierWin.Models;
using Windows.Foundation;
using Windows.UI;

namespace SaierWin.Controls;

/// <summary>
/// DPI-independent vector painting icons (16×16 logical viewbox) built programmatically from
/// SVG path commands so tools and brushes render crisply without mismatched Segoe font glyphs.
/// </summary>
internal static class StudioIcons
{
    public static FrameworkElement CreateToolIcon(string iconKey, double size = 15, Brush? ink = null)
    {
        var canvas = new Canvas { Width = 16, Height = 16 };
        Brush stroke = ink ?? LookupPrimaryInk();

        void Stroke(string d, double thickness = 1.25, double opacity = 1.0, DoubleCollection? dash = null)
        {
            var path = new Microsoft.UI.Xaml.Shapes.Path
            {
                Data = ParseSvgPath(d),
                Stroke = stroke,
                StrokeThickness = thickness,
                StrokeStartLineCap = PenLineCap.Round,
                StrokeEndLineCap = PenLineCap.Round,
                StrokeLineJoin = PenLineJoin.Round,
                Opacity = opacity,
            };
            if (dash is not null) path.StrokeDashArray = dash;
            canvas.Children.Add(path);
        }

        void Fill(string d, double opacity = 1.0)
        {
            canvas.Children.Add(new Microsoft.UI.Xaml.Shapes.Path
            {
                Data = ParseSvgPath(d),
                Fill = stroke,
                Opacity = opacity,
            });
        }

        void Dot(double cx, double cy, double r, double opacity = 1.0)
        {
            var el = new Ellipse { Width = r * 2, Height = r * 2, Fill = stroke, Opacity = opacity };
            Canvas.SetLeft(el, cx - r);
            Canvas.SetTop(el, cy - r);
            canvas.Children.Add(el);
        }

        void Ring(double cx, double cy, double r, double thickness = 1.15, double opacity = 1.0, DoubleCollection? dash = null)
        {
            var el = new Ellipse
            {
                Width = r * 2,
                Height = r * 2,
                Stroke = stroke,
                StrokeThickness = thickness,
                Opacity = opacity,
            };
            if (dash is not null) el.StrokeDashArray = dash;
            Canvas.SetLeft(el, cx - r);
            Canvas.SetTop(el, cy - r);
            canvas.Children.Add(el);
        }

        switch (iconKey.Trim().ToLowerInvariant())
        {
            case "pen":
            case "gpen":
                // Classic angled fountain nib with slit & breather hole
                Fill("M 2.3 13.7 L 4.5 7.4 L 9.8 2.6 L 13.4 6.2 L 8.6 11.5 Z", 0.18);
                Stroke("M 2.3 13.7 L 4.5 7.4 L 9.8 2.6 L 13.4 6.2 L 8.6 11.5 Z", 1.25);
                Stroke("M 2.7 13.3 L 7.2 8.8", 1.05);
                Dot(7.8, 8.2, 1.05);
                Stroke("M 10.6 1.8 L 14.2 5.4", 1.25);
                break;

            case "binary_pen":
            case "binary":
                // Crisp 3-step pixel staircase nib
                Fill("M 2 11 H 5 V 14 H 2 Z");
                Fill("M 5 8 H 8 V 11 H 5 Z");
                Fill("M 8 5 H 11 V 8 H 8 Z");
                Fill("M 11 2 H 14 V 5 H 11 Z", 0.55);
                Stroke("M 2 14 H 5 V 11 H 8 V 8 H 11 V 5 H 14", 0.8, 0.35);
                break;

            case "pencil":
                // Angled sharpened wooden pencil with graphite tip
                Fill("M 2.4 13.6 L 3.8 9.6 L 6.4 12.2 Z", 0.22);
                Stroke("M 2.4 13.6 L 3.8 9.6 L 10.9 2.5 L 13.5 5.1 L 6.4 12.2 Z", 1.25);
                Stroke("M 3.8 9.6 L 6.4 12.2", 1.05);
                Stroke("M 9.3 4.1 L 11.9 6.7", 1.05);
                Fill("M 2.4 13.6 L 3.1 11.6 L 4.4 12.9 Z");
                break;

            case "marker":
                // Broad angled chisel-tip marker
                Fill("M 5.6 10.4 L 11.2 2.4 L 14.0 5.2 L 8.4 13.2 Z", 0.18);
                Stroke("M 5.4 10.2 L 10.8 2.4 L 13.8 5.4 L 8.4 13.2 Z", 1.25);
                Stroke("M 3.0 13.2 L 5.4 10.2 L 8.4 13.2 L 5.6 13.8 Z", 1.2);
                Fill("M 2.5 13.5 L 5.4 10.4 L 7.6 12.6 L 5.4 13.8 Z", 0.65);
                break;

            case "watercolor":
                // Soft water droplet with inner specular crescent
                Fill("M 8 2.0 C 8 2.0 3.0 7.6 3.0 10.4 C 3.0 13.1 5.2 14.8 8 14.8 C 10.8 14.8 13.0 13.1 13.0 10.4 C 13.0 7.6 8 2.0 8 2.0 Z", 0.22);
                Stroke("M 8 2.0 C 8 2.0 3.0 7.6 3.0 10.4 C 3.0 13.1 5.2 14.8 8 14.8 C 10.8 14.8 13.0 13.1 13.0 10.4 C 13.0 7.6 8 2.0 8 2.0 Z", 1.25);
                Stroke("M 5.6 10.2 C 5.6 11.6 6.6 12.6 8.0 12.6", 1.1, 0.7);
                break;

            case "airbrush":
                // Angled spray nozzle with radial mist dots
                Stroke("M 8.4 13.8 L 12.4 7.0 L 14.2 8.2 L 10.4 14.4 Z", 1.15);
                Fill("M 7.8 9.2 L 9.8 6.4 L 11.6 7.6 L 9.6 10.4 Z", 0.24);
                Stroke("M 7.8 9.2 L 9.8 6.4 L 11.6 7.6 L 9.6 10.4 Z", 1.1);
                Dot(6.2, 6.2, 0.9, 0.9);
                Dot(4.4, 4.4, 0.75, 0.75);
                Dot(6.4, 3.3, 0.65, 0.65);
                Dot(3.5, 6.6, 0.7, 0.65);
                Dot(2.2, 2.8, 0.55, 0.45);
                Dot(2.2, 5.2, 0.55, 0.45);
                Dot(4.6, 2.0, 0.55, 0.45);
                break;

            case "smudge":
                // Curved fingertip blend smear
                Fill("M 3.0 11.8 C 4.2 7.2 7.0 4.0 11.2 3.2 C 13.0 2.9 13.6 4.7 12.1 5.9 C 9.2 8.2 7.8 10.4 7.0 12.9 C 6.4 14.3 2.7 13.4 3.0 11.8 Z", 0.22);
                Stroke("M 3.0 11.8 C 4.2 7.2 7.0 4.0 11.2 3.2 C 13.0 2.9 13.6 4.7 12.1 5.9 C 9.2 8.2 7.8 10.4 7.0 12.9 C 6.4 14.3 2.7 13.4 3.0 11.8 Z", 1.25);
                Stroke("M 9.6 12.2 C 11.0 11.8 12.2 10.8 13.0 9.6", 1.1, 0.65);
                break;

            case "blur":
                // Concentric Gaussian halo rings around soft center droplet
                Ring(8, 8, 6.0, 1.0, 0.35, [1.5, 1.8]);
                Ring(8, 8, 3.8, 1.15, 0.72);
                Dot(8, 8, 1.8, 0.95);
                break;

            case "liquify":
                // Smooth vortex S-swirl
                Stroke("M 8.0 8.0 C 8.0 6.2 9.8 5.2 11.2 6.0 C 13.2 7.2 12.8 10.6 10.2 11.8 C 6.8 13.4 3.0 11.2 3.2 7.4 C 3.4 4.0 6.6 2.2 10.2 2.8", 1.3);
                Dot(8.0, 8.0, 1.15);
                break;

            case "eraser":
                // Angled two-tone block eraser with sleeve band
                Fill("M 2.3 10.8 L 8.2 4.8 L 13.6 10.2 L 10.0 13.8 H 5.2 Z", 0.2);
                Stroke("M 2.2 10.6 L 9.0 3.8 L 13.8 8.6 L 8.8 13.6 H 5.2 Z", 1.25);
                Stroke("M 6.0 6.8 L 10.8 11.6", 1.2);
                Stroke("M 8.8 13.6 H 13.6", 1.15, 0.75);
                break;

            case "flood_fill":
                // Tilted paint bucket pouring a drop
                Fill("M 2.2 8.8 L 7.4 3.6 L 11.8 8.0 L 6.6 13.2 Z", 0.22);
                Stroke("M 2.2 8.8 L 7.4 3.6 L 11.8 8.0 L 6.6 13.2 Z", 1.25);
                Stroke("M 4.4 5.2 C 4.4 2.4 8.0 2.0 8.6 4.8", 1.15);
                Fill("M 13.1 9.0 C 13.1 9.0 11.6 11.2 11.6 12.2 C 11.6 13.1 12.3 13.7 13.1 13.7 C 13.9 13.7 14.6 13.1 14.6 12.2 C 14.6 11.2 13.1 9.0 13.1 9.0 Z", 0.9);
                break;

            case "lasso_fill":
                // Closed organic lasso loop with soft fill + knot
                Fill("M 3.0 8.4 C 2.4 4.8 6.4 2.4 10.2 3.4 C 13.8 4.4 14.2 8.6 11.6 10.8 C 9.2 12.8 4.0 11.8 3.0 8.4 Z", 0.35);
                Stroke("M 3.0 8.4 C 2.4 4.8 6.4 2.4 10.2 3.4 C 13.8 4.4 14.2 8.6 11.6 10.8 C 9.2 12.8 4.0 11.8 3.0 8.4 Z", 1.2);
                Stroke("M 7.0 11.8 C 6.6 13.4 7.6 14.4 9.0 14.0", 1.15);
                Dot(7.0, 11.7, 1.1);
                break;

            case "gradient":
                // Square with stepped diagonal tone bands
                Stroke("M 2.5 2.5 H 13.5 V 13.5 H 2.5 Z", 1.2);
                Fill("M 2.8 13.2 L 13.2 2.8 V 13.2 Z", 0.72);
                Fill("M 2.8 9.2 L 9.2 2.8 H 13.2 L 2.8 13.2 Z", 0.28);
                break;

            case "eyedropper":
                // Classic angled pipette dropper
                Stroke("M 3.0 13.0 L 4.0 10.0 L 9.0 5.0 L 11.0 7.0 L 6.0 12.0 Z", 1.2);
                Fill("M 8.6 4.4 L 11.6 7.4 L 13.4 5.6 C 14.2 4.8 14.2 3.4 13.4 2.6 C 12.6 1.8 11.2 1.8 10.4 2.6 Z", 0.85);
                Stroke("M 7.2 3.2 L 12.8 8.8", 1.25);
                break;

            case "text":
                // Crisp serif T
                Stroke("M 3.0 4.5 V 3.0 H 13.0 V 4.5", 1.3);
                Stroke("M 8.0 3.0 V 13.2", 1.4);
                Stroke("M 5.6 13.2 H 10.4", 1.25);
                break;

            case "vector":
            case "vector_menu":
                // Bezier curve with square anchor nodes & handle line
                Stroke("M 2.6 12.8 C 4.2 5.0 11.8 5.0 13.4 12.8", 1.25);
                Stroke("M 4.4 4.2 H 11.6", 1.0, 0.55);
                Dot(4.4, 4.2, 1.0, 0.7);
                Dot(11.6, 4.2, 1.0, 0.7);
                Fill("M 1.4 11.6 H 4.0 V 14.2 H 1.4 Z");
                Fill("M 12.0 11.6 H 14.6 V 14.2 H 12.0 Z");
                break;

            case "select_rect":
                // Dashed marquee rectangle
                Stroke("M 2.8 3.2 H 13.2 V 12.8 H 2.8 Z", 1.25, 1.0, [2.0, 1.8]);
                break;

            case "select_ellipse":
                // Dashed marquee ellipse
                Ring(8.0, 8.0, 5.4, 1.25, 1.0, [2.0, 1.8]);
                break;

            case "select_lasso":
                // Freehand dashed lasso loop with knot
                Stroke("M 2.8 7.8 C 2.4 4.2 6.6 2.2 10.4 3.4 C 13.8 4.4 14.2 8.4 11.6 10.4 C 9.2 12.2 4.0 11.4 2.8 7.8 Z", 1.2, 1.0, [2.0, 1.7]);
                Stroke("M 6.8 11.4 C 6.6 13.0 7.6 14.2 9.2 13.8", 1.15);
                Dot(6.8, 11.4, 1.1);
                break;

            case "magic_wand":
                // Angled wand + 4-point star sparkles
                Stroke("M 2.6 13.4 L 9.8 6.2", 1.45);
                Fill("M 11.4 1.6 L 12.2 3.8 L 14.4 4.6 L 12.2 5.4 L 11.4 7.6 L 10.6 5.4 L 8.4 4.6 L 10.6 3.8 Z");
                Dot(5.4, 3.0, 0.85, 0.78);
                Dot(13.2, 9.8, 0.8, 0.78);
                break;

            case "selection_pen":
                // Dashed selection corner + small nib
                Stroke("M 2.4 11.0 V 3.2 H 10.2", 1.15, 0.85, [1.8, 1.5]);
                Fill("M 6.2 13.6 L 7.6 9.6 L 11.8 5.4 L 13.8 7.4 L 9.6 11.6 Z", 0.25);
                Stroke("M 6.2 13.6 L 7.6 9.6 L 11.8 5.4 L 13.8 7.4 L 9.6 11.6 Z", 1.15);
                break;

            case "selection_eraser":
                // Dashed selection corner + small block eraser
                Stroke("M 2.4 11.0 V 3.2 H 10.2", 1.15, 0.85, [1.8, 1.5]);
                Fill("M 6.0 11.4 L 10.6 6.8 L 13.8 10.0 L 10.6 13.2 H 7.6 Z", 0.25);
                Stroke("M 6.0 11.4 L 10.6 6.8 L 13.8 10.0 L 10.6 13.2 H 7.6 Z", 1.15);
                Stroke("M 8.4 9.0 L 11.6 12.2", 1.05);
                break;

            case "charcoal":
                // Rough textured charcoal stick + grain dots
                Fill("M 2.6 12.4 L 10.6 2.8 L 13.6 5.4 L 5.6 14.0 Z", 0.35);
                Stroke("M 2.6 12.4 L 10.6 2.8 L 13.6 5.4 L 5.6 14.0 Z", 1.25);
                Dot(10.8, 12.2, 0.8, 0.7);
                Dot(12.8, 10.6, 0.7, 0.55);
                Dot(8.8, 13.6, 0.65, 0.55);
                break;

            case "crayon":
                // Banded wax crayon tip
                Fill("M 2.6 13.4 L 4.0 9.8 L 10.8 3.0 L 13.4 5.6 L 6.6 12.4 Z", 0.28);
                Stroke("M 2.6 13.4 L 4.0 9.8 L 10.8 3.0 L 13.4 5.6 L 6.6 12.4 Z", 1.25);
                Stroke("M 5.8 8.0 L 8.4 10.6", 1.15);
                Stroke("M 8.6 5.2 L 11.2 7.8", 1.15);
                Fill("M 2.6 13.4 L 3.4 11.2 L 5.0 12.8 Z", 0.85);
                break;

            case "gouache":
                // Square flat bristle head
                Fill("M 3.2 7.4 H 12.8 V 13.4 H 3.2 Z", 0.28);
                Stroke("M 3.2 7.4 H 12.8 V 13.4 H 3.2 Z", 1.2);
                Stroke("M 5.6 7.4 V 11.2 M 8.0 7.4 V 10.6 M 10.4 7.4 V 11.4", 0.95, 0.7);
                Stroke("M 5.4 7.4 V 2.8 H 10.6 V 7.4", 1.2);
                break;

            case "oil":
                // Thick round painting brush with curved paint dab
                Fill("M 2.8 12.8 C 2.4 10.0 5.0 8.0 7.4 9.0 C 8.4 11.4 6.0 14.0 2.8 12.8 Z", 0.65);
                Stroke("M 6.8 8.8 L 12.6 3.0", 2.0);
                Stroke("M 7.8 9.8 L 13.4 4.2", 1.0, 0.55);
                Dot(12.2, 12.0, 1.3, 0.35);
                break;

            case "knife":
                // Angled triangular palette knife
                Fill("M 2.2 13.2 L 8.8 6.4 L 11.2 8.8 Z", 0.32);
                Stroke("M 2.2 13.2 L 8.8 6.4 L 11.2 8.8 Z", 1.25);
                Stroke("M 10.0 7.6 L 13.6 3.4", 2.1);
                break;

            case "bristle":
                // Flared multi-bristle fan tip
                Stroke("M 8.0 2.6 V 6.4", 2.0);
                Fill("M 5.4 6.4 H 10.6 L 13.2 13.4 H 2.8 Z", 0.25);
                Stroke("M 5.4 6.4 H 10.6 L 13.2 13.4 H 2.8 Z", 1.15);
                Stroke("M 6.6 6.4 L 5.4 13.2", 0.9, 0.72);
                Stroke("M 8.0 6.4 V 13.4", 0.9, 0.72);
                Stroke("M 9.4 6.4 L 10.6 13.2", 0.9, 0.72);
                break;

            case "dry_ink":
                // Expressive tapered sumi brush tip
                Fill("M 2.8 13.0 C 5.8 12.6 9.8 10.2 12.8 3.2 C 11.8 7.8 9.2 11.6 5.2 13.6 Z", 0.85);
                Stroke("M 2.6 13.0 C 5.8 10.0 8.8 6.8 13.2 2.8", 1.25);
                Stroke("M 4.6 13.6 L 9.4 11.4", 0.9, 0.55);
                break;

            case "chalk":
                // Dual-tip speckled chalk oval
                Ring(8.0, 8.2, 5.2, 1.15, 0.78, [2.2, 1.4]);
                Dot(6.2, 7.0, 0.9, 0.85);
                Dot(9.4, 7.4, 0.8, 0.7);
                Dot(7.6, 9.8, 0.95, 0.82);
                Dot(10.0, 10.2, 0.65, 0.55);
                Dot(5.4, 9.6, 0.65, 0.55);
                break;

            case "foliage":
                // Twin stylized leaves with stem
                Fill("M 8.0 9.6 C 4.4 9.8 2.6 7.0 3.0 3.6 C 6.6 3.2 9.2 5.4 8.0 9.6 Z", 0.35);
                Stroke("M 8.0 9.6 C 4.4 9.8 2.6 7.0 3.0 3.6 C 6.6 3.2 9.2 5.4 8.0 9.6 Z", 1.15);
                Fill("M 8.2 10.8 C 8.0 7.4 10.4 5.2 13.4 5.6 C 13.8 8.8 11.8 11.2 8.2 10.8 Z", 0.35);
                Stroke("M 8.2 10.8 C 8.0 7.4 10.4 5.2 13.4 5.6 C 13.8 8.8 11.8 11.2 8.2 10.8 Z", 1.15);
                Stroke("M 8.0 9.6 V 13.8", 1.15);
                break;

            case "focus":
                // Four-corner fullscreen expand brackets
                Stroke("M 2.6 6.2 V 2.8 H 6.0", 1.3);
                Stroke("M 10.0 2.8 H 13.4 V 6.2", 1.3);
                Stroke("M 13.4 9.8 V 13.2 H 10.0", 1.3);
                Stroke("M 6.0 13.2 H 2.6 V 9.8", 1.3);
                break;

            default:
                // Clean fallback nib
                Fill("M 2.8 13.2 L 5.0 7.2 L 10.0 2.6 L 13.4 6.0 L 8.8 11.0 Z", 0.18);
                Stroke("M 2.8 13.2 L 5.0 7.2 L 10.0 2.6 L 13.4 6.0 L 8.8 11.0 Z", 1.25);
                Dot(7.9, 8.1, 1.0);
                break;
        }

        return new Viewbox
        {
            Width = size,
            Height = size,
            Stretch = Stretch.Uniform,
            Child = canvas,
            IsHitTestVisible = false,
        };
    }

    public static Color ResolveBrushFamilyAccent(string family, bool isDark) =>
        family.Trim().ToLowerInvariant() switch
        {
            "pen" or "gpen" => isDark ? Color.FromArgb(255, 96, 165, 250) : Color.FromArgb(255, 37, 99, 235),
            "pencil" or "sketch" => isDark ? Color.FromArgb(255, 251, 191, 36) : Color.FromArgb(255, 217, 119, 6),
            "watercolor" => isDark ? Color.FromArgb(255, 56, 189, 248) : Color.FromArgb(255, 2, 132, 199),
            "marker" => isDark ? Color.FromArgb(255, 129, 140, 248) : Color.FromArgb(255, 79, 70, 229),
            "airbrush" => isDark ? Color.FromArgb(255, 192, 132, 252) : Color.FromArgb(255, 147, 51, 234),
            "blur" or "smudge" => isDark ? Color.FromArgb(255, 45, 212, 191) : Color.FromArgb(255, 13, 148, 136),
            "binary" => isDark ? Color.FromArgb(255, 148, 163, 184) : Color.FromArgb(255, 71, 85, 105),
            "charcoal" => isDark ? Color.FromArgb(255, 245, 158, 11) : Color.FromArgb(255, 146, 64, 14),
            "crayon" => isDark ? Color.FromArgb(255, 251, 113, 133) : Color.FromArgb(255, 225, 29, 72),
            "oil" or "impasto" or "gouache" => isDark ? Color.FromArgb(255, 251, 146, 60) : Color.FromArgb(255, 194, 65, 12),
            "knife" => isDark ? Color.FromArgb(255, 203, 213, 225) : Color.FromArgb(255, 100, 116, 139),
            "ink" => isDark ? Color.FromArgb(255, 203, 213, 225) : Color.FromArgb(255, 51, 65, 85),
            "effects" or "chalk" => isDark ? Color.FromArgb(255, 167, 139, 250) : Color.FromArgb(255, 124, 58, 237),
            "foliage" => isDark ? Color.FromArgb(255, 74, 222, 128) : Color.FromArgb(255, 22, 163, 74),
            "eraser" => isDark ? Color.FromArgb(255, 244, 114, 182) : Color.FromArgb(255, 219, 39, 119),
            _ => isDark ? Color.FromArgb(255, 96, 165, 250) : Color.FromArgb(255, 37, 99, 235),
        };

    public static Border CreateBrushBadge(string iconKey, string family, bool isDark, double badgeSize = 22)
    {
        Color accent = ResolveBrushFamilyAccent(family, isDark);
        return new Border
        {
            Width = badgeSize,
            Height = badgeSize,
            CornerRadius = new CornerRadius(5),
            Background = new SolidColorBrush(Color.FromArgb(isDark ? (byte)44 : (byte)28, accent.R, accent.G, accent.B)),
            BorderBrush = new SolidColorBrush(Color.FromArgb(isDark ? (byte)72 : (byte)46, accent.R, accent.G, accent.B)),
            BorderThickness = new Thickness(1),
            Child = CreateToolIcon(iconKey, Math.Max(10, badgeSize - 8), new SolidColorBrush(accent)),
            IsHitTestVisible = false,
            VerticalAlignment = VerticalAlignment.Center,
            HorizontalAlignment = HorizontalAlignment.Center,
        };
    }

    public static (string IconKey, string Family) ResolveCustomPresetVisual(CustomBrushPresetDto preset)
    {
        if (preset.BinaryMode) return ("binary_pen", "binary");
        string n = (preset.Name ?? "").ToLowerInvariant();
        if (n.Contains("水彩") || n.Contains("water")) return ("watercolor", "watercolor");
        if (n.Contains("铅") || n.Contains("pencil") || n.Contains("sketch") || n.Contains("起稿")) return ("pencil", "pencil");
        if (n.Contains("喷") || n.Contains("air")) return ("airbrush", "airbrush");
        if (n.Contains("刮刀") || n.Contains("knife")) return ("knife", "knife");
        if (n.Contains("鬃") || n.Contains("bristle") || n.Contains("排刷")) return ("bristle", "oil");
        if (n.Contains("水粉") || n.Contains("gouache")) return ("gouache", "oil");
        if (n.Contains("油") || n.Contains("oil") || n.Contains("impasto") || n.Contains("厚涂")) return ("oil", "oil");
        if (n.Contains("炭") || n.Contains("charcoal")) return ("charcoal", "charcoal");
        if (n.Contains("蜡") || n.Contains("crayon")) return ("crayon", "crayon");
        if (n.Contains("粉笔") || n.Contains("chalk")) return ("chalk", "effects");
        if (n.Contains("马克") || n.Contains("marker")) return ("marker", "marker");
        if (n.Contains("模糊") || n.Contains("blur")) return ("blur", "blur");
        if (n.Contains("涂抹") || n.Contains("smudge")) return ("smudge", "blur");
        if (n.Contains("橡皮") || n.Contains("eraser")) return ("eraser", "eraser");
        if (n.Contains("叶") || n.Contains("leaf") || n.Contains("foliage") || n.Contains("草")) return ("foliage", "foliage");
        if (n.Contains("枯") || n.Contains("墨") || n.Contains("ink")) return ("dry_ink", "ink");
        return ("pen", "pen");
    }

    public static (string IconKey, string Family) ResolveToolVisual(string tool) =>
        tool.Trim().ToLowerInvariant() switch
        {
            "binary_pen" => ("binary_pen", "binary"),
            "pencil" => ("pencil", "pencil"),
            "marker" => ("marker", "marker"),
            "watercolor" => ("watercolor", "watercolor"),
            "airbrush" => ("airbrush", "airbrush"),
            "smudge" => ("smudge", "blur"),
            "blur" => ("blur", "blur"),
            "liquify" => ("liquify", "effects"),
            "eraser" => ("eraser", "eraser"),
            "flood_fill" => ("flood_fill", "watercolor"),
            "lasso_fill" => ("lasso_fill", "marker"),
            "gradient" => ("gradient", "airbrush"),
            "eyedropper" => ("eyedropper", "blur"),
            "text" => ("text", "ink"),
            "vector_curve" or "vector_line" or "vector_edit" or "vector_pressure" or "vector_eraser" => ("vector", "pen"),
            "select_rect" => ("select_rect", "binary"),
            "select_ellipse" => ("select_ellipse", "binary"),
            "select_lasso" => ("select_lasso", "binary"),
            "magic_wand" => ("magic_wand", "effects"),
            "selection_pen" => ("selection_pen", "pen"),
            "selection_eraser" => ("selection_eraser", "eraser"),
            _ => ("pen", "pen"),
        };

    private static Brush LookupPrimaryInk()
    {
        if (Application.Current.Resources.TryGetValue("TextFillColorPrimaryBrush", out object? obj) && obj is Brush brush)
        {
            return brush;
        }
        return new SolidColorBrush(Color.FromArgb(235, 36, 40, 48));
    }

    /// <summary>
    /// Minimal SVG path parser supporting absolute M, L, H, V, C, Q, and Z commands.
    /// </summary>
    private static PathGeometry ParseSvgPath(string d)
    {
        var geometry = new PathGeometry();
        PathFigure? figure = null;
        double curX = 0, curY = 0;
        int i = 0;
        int n = d.Length;
        char cmd = '\0';

        void SkipSep()
        {
            while (i < n && (d[i] == ' ' || d[i] == '\t' || d[i] == '\r' || d[i] == '\n' || d[i] == ','))
            {
                i++;
            }
        }

        double ReadNum()
        {
            SkipSep();
            int start = i;
            if (i < n && (d[i] == '-' || d[i] == '+')) i++;
            while (i < n && (char.IsDigit(d[i]) || d[i] == '.')) i++;
            return double.Parse(d.AsSpan(start, i - start), NumberStyles.Float, CultureInfo.InvariantCulture);
        }

        bool HasNextNum()
        {
            SkipSep();
            return i < n && (char.IsDigit(d[i]) || d[i] == '-' || d[i] == '+' || d[i] == '.');
        }

        while (i < n)
        {
            SkipSep();
            if (i >= n) break;
            if (char.IsLetter(d[i]))
            {
                cmd = d[i++];
            }

            switch (cmd)
            {
                case 'M':
                    curX = ReadNum();
                    curY = ReadNum();
                    figure = new PathFigure { StartPoint = new Point(curX, curY), IsFilled = true };
                    geometry.Figures.Add(figure);
                    cmd = 'L';
                    break;
                case 'L':
                    if (figure is null) break;
                    curX = ReadNum();
                    curY = ReadNum();
                    figure.Segments.Add(new LineSegment { Point = new Point(curX, curY) });
                    break;
                case 'H':
                    if (figure is null) break;
                    curX = ReadNum();
                    figure.Segments.Add(new LineSegment { Point = new Point(curX, curY) });
                    break;
                case 'V':
                    if (figure is null) break;
                    curY = ReadNum();
                    figure.Segments.Add(new LineSegment { Point = new Point(curX, curY) });
                    break;
                case 'C':
                    if (figure is null) break;
                    double c1x = ReadNum(), c1y = ReadNum();
                    double c2x = ReadNum(), c2y = ReadNum();
                    curX = ReadNum();
                    curY = ReadNum();
                    figure.Segments.Add(new BezierSegment
                    {
                        Point1 = new Point(c1x, c1y),
                        Point2 = new Point(c2x, c2y),
                        Point3 = new Point(curX, curY),
                    });
                    break;
                case 'Q':
                    if (figure is null) break;
                    double qx = ReadNum(), qy = ReadNum();
                    curX = ReadNum();
                    curY = ReadNum();
                    figure.Segments.Add(new QuadraticBezierSegment
                    {
                        Point1 = new Point(qx, qy),
                        Point2 = new Point(curX, curY),
                    });
                    break;
                case 'Z':
                case 'z':
                    if (figure is not null) figure.IsClosed = true;
                    cmd = '\0';
                    break;
                default:
                    if (!HasNextNum()) i++;
                    break;
            }
        }

        return geometry;
    }
}
