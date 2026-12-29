using Microsoft.UI;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using SaierMerchWin.Models;
using Windows.Foundation;
using Windows.UI;
using XamlPath = Microsoft.UI.Xaml.Shapes.Path;

namespace SaierMerchWin.Controls;

/// <summary>
/// Trim-safe vector thumbnail illustrating the real geometric silhouette of a print template
/// (circle with safe ring, heart, standee with slot base, keychain with punch ring, book spread
/// with spine folds, or aspect-accurate card), tinted by its semantic category color.
/// Mirrors <c>MerchTemplateSilhouetteView.swift</c> on Apple platforms.
/// </summary>
public sealed partial class TemplateSilhouetteBadge : UserControl
{
    public static readonly DependencyProperty SpecProperty =
        DependencyProperty.Register(
            nameof(Spec),
            typeof(object),
            typeof(TemplateSilhouetteBadge),
            new PropertyMetadata(null, OnSpecChanged));

    public object? Spec
    {
        get => GetValue(SpecProperty);
        set => SetValue(SpecProperty, value);
    }

    private readonly Border _frame = new()
    {
        Width = 28,
        Height = 28,
        CornerRadius = new CornerRadius(5),
        BorderThickness = new Thickness(1),
    };

    private readonly Grid _canvas = new()
    {
        Width = 22,
        Height = 22,
        HorizontalAlignment = HorizontalAlignment.Center,
        VerticalAlignment = VerticalAlignment.Center,
    };

    public TemplateSilhouetteBadge()
    {
        Width = 28;
        Height = 28;
        _frame.Child = _canvas;
        Content = _frame;
        ActualThemeChanged += (_, _) => Rebuild();
    }

    private static void OnSpecChanged(DependencyObject d, DependencyPropertyChangedEventArgs e)
    {
        if (d is TemplateSilhouetteBadge badge)
        {
            badge.Rebuild();
        }
    }

    private static Color CategoryAccent(string category, bool dark) => category switch
    {
        "badge" => dark ? Color.FromArgb(255, 255, 133, 174) : Color.FromArgb(255, 232, 93, 136),
        "acrylic" => dark ? Color.FromArgb(255, 86, 204, 242) : Color.FromArgb(255, 14, 165, 233),
        "paper" => dark ? Color.FromArgb(255, 251, 191, 36) : Color.FromArgb(255, 217, 119, 6),
        "book" => dark ? Color.FromArgb(255, 167, 139, 250) : Color.FromArgb(255, 124, 58, 237),
        _ => dark ? Color.FromArgb(255, 86, 180, 255) : Color.FromArgb(255, 37, 137, 245),
    };

    private void Rebuild()
    {
        _canvas.Children.Clear();
        if (Spec is not MerchTemplateSpec spec)
        {
            _frame.Background = new SolidColorBrush(Colors.Transparent);
            _frame.BorderBrush = new SolidColorBrush(Colors.Transparent);
            return;
        }

        bool dark = ActualTheme == ElementTheme.Dark;
        Color accent = CategoryAccent(spec.Category, dark);
        Color badgeBg = Color.FromArgb(dark ? (byte)36 : (byte)24, accent.R, accent.G, accent.B);
        Color badgeBorder = Color.FromArgb(dark ? (byte)76 : (byte)54, accent.R, accent.G, accent.B);
        Color shapeFill = Color.FromArgb(dark ? (byte)54 : (byte)42, accent.R, accent.G, accent.B);

        _frame.Background = new SolidColorBrush(badgeBg);
        _frame.BorderBrush = new SolidColorBrush(badgeBorder);
        var strokeBrush = new SolidColorBrush(accent);
        var fillBrush = new SolidColorBrush(shapeFill);

        double w = Math.Max(1.0, spec.TrimWidthMm);
        double h = Math.Max(1.0, spec.TrimHeightMm);
        double aspect = Math.Clamp(w / h, 0.45, 2.2);

        if (spec.IsDieCutSticker)
        {
            var body = new PathFigure { StartPoint = new Point(5, 2), IsClosed = true, IsFilled = true };
            body.Segments.Add(new LineSegment { Point = new Point(17, 2) });
            body.Segments.Add(new QuadraticBezierSegment { Point1 = new Point(20, 2), Point2 = new Point(20, 5) });
            body.Segments.Add(new LineSegment { Point = new Point(20, 13.5) });
            body.Segments.Add(new LineSegment { Point = new Point(13.5, 20) });
            body.Segments.Add(new LineSegment { Point = new Point(5, 20) });
            body.Segments.Add(new QuadraticBezierSegment { Point1 = new Point(2, 20), Point2 = new Point(2, 17) });
            body.Segments.Add(new LineSegment { Point = new Point(2, 5) });
            body.Segments.Add(new QuadraticBezierSegment { Point1 = new Point(2, 2), Point2 = new Point(5, 2) });
            var bodyGeom = new PathGeometry();
            bodyGeom.Figures.Add(body);
            _canvas.Children.Add(new XamlPath { Data = bodyGeom, Fill = fillBrush, Stroke = strokeBrush, StrokeThickness = 1.35, Width = 22, Height = 22 });

            var flap = new PathFigure { StartPoint = new Point(13.5, 20), IsClosed = true, IsFilled = true };
            flap.Segments.Add(new LineSegment { Point = new Point(13.5, 14.5) });
            flap.Segments.Add(new QuadraticBezierSegment { Point1 = new Point(14.5, 13.5), Point2 = new Point(20, 13.5) });
            var flapGeom = new PathGeometry();
            flapGeom.Figures.Add(flap);
            _canvas.Children.Add(new XamlPath { Data = flapGeom, Fill = new SolidColorBrush(Color.FromArgb(90, accent.R, accent.G, accent.B)), Stroke = strokeBrush, StrokeThickness = 1.0, Width = 22, Height = 22 });
        }
        else if (spec.StandeeSlotMm is not null)
        {
            var stack = new StackPanel
            {
                Spacing = 1,
                HorizontalAlignment = HorizontalAlignment.Center,
                VerticalAlignment = VerticalAlignment.Center,
            };
            var body = new Grid { Width = 14, Height = 16, HorizontalAlignment = HorizontalAlignment.Center };
            if (spec.Shape == "heart")
            {
                body.Children.Add(BuildHeartShape(fillBrush, strokeBrush));
            }
            else
            {
                body.Children.Add(new Border
                {
                    CornerRadius = new CornerRadius(spec.Shape == "circle" ? 7 : 5),
                    Background = fillBrush,
                    BorderBrush = strokeBrush,
                    BorderThickness = new Thickness(1.3),
                });
            }
            body.Children.Add(new Border
            {
                Width = 5,
                Height = 2.2,
                Background = strokeBrush,
                VerticalAlignment = VerticalAlignment.Bottom,
                HorizontalAlignment = HorizontalAlignment.Center,
                Margin = new Thickness(0, 0, 0, -1),
            });
            stack.Children.Add(body);
            stack.Children.Add(new Border
            {
                Width = 19,
                Height = 2.4,
                CornerRadius = new CornerRadius(1.2),
                Background = new SolidColorBrush(Color.FromArgb(190, accent.R, accent.G, accent.B)),
            });
            _canvas.Children.Add(stack);
        }
        else if (spec.PunchHoleMm is not null)
        {
            double bodyW = Math.Clamp(15.0 * Math.Sqrt(aspect), 11.0, 17.0);
            var stack = new StackPanel
            {
                Spacing = spec.Shape == "heart" ? -4 : -2,
                HorizontalAlignment = HorizontalAlignment.Center,
                VerticalAlignment = VerticalAlignment.Center,
            };
            stack.Children.Add(new Ellipse
            {
                Width = 5.5,
                Height = 5.5,
                Stroke = strokeBrush,
                StrokeThickness = 1.3,
                HorizontalAlignment = HorizontalAlignment.Center,
            });
            if (spec.Shape == "heart")
            {
                var heart = BuildHeartShape(fillBrush, strokeBrush);
                heart.Width = 18;
                heart.Height = 16;
                stack.Children.Add(heart);
            }
            else if (spec.Shape == "circle")
            {
                stack.Children.Add(new Ellipse
                {
                    Width = 15,
                    Height = 15,
                    Fill = fillBrush,
                    Stroke = strokeBrush,
                    StrokeThickness = 1.3,
                });
            }
            else
            {
                stack.Children.Add(new Border
                {
                    Width = bodyW,
                    Height = 16,
                    CornerRadius = new CornerRadius(spec.Shape == "rounded_rect" ? 4 : 1.5),
                    Background = fillBrush,
                    BorderBrush = strokeBrush,
                    BorderThickness = new Thickness(1.3),
                });
            }
            _canvas.Children.Add(stack);
        }
        else if (spec.SpineWidthMm is not null)
        {
            var book = new Grid
            {
                Width = 20,
                Height = 14,
                HorizontalAlignment = HorizontalAlignment.Center,
                VerticalAlignment = VerticalAlignment.Center,
            };
            book.Children.Add(new Border
            {
                CornerRadius = new CornerRadius(2),
                Background = fillBrush,
                BorderBrush = strokeBrush,
                BorderThickness = new Thickness(1.3),
            });
            var spineLines = new StackPanel
            {
                Orientation = Orientation.Horizontal,
                Spacing = 2.5,
                HorizontalAlignment = HorizontalAlignment.Center,
            };
            spineLines.Children.Add(new Rectangle { Width = 1, Height = 12, Fill = new SolidColorBrush(Color.FromArgb(195, accent.R, accent.G, accent.B)) });
            spineLines.Children.Add(new Rectangle { Width = 1, Height = 12, Fill = new SolidColorBrush(Color.FromArgb(195, accent.R, accent.G, accent.B)) });
            book.Children.Add(spineLines);
            _canvas.Children.Add(book);
        }
        else if (spec.Shape == "circle")
        {
            _canvas.Children.Add(new Ellipse
            {
                Width = 18,
                Height = 18,
                Fill = fillBrush,
                Stroke = strokeBrush,
                StrokeThickness = 1.4,
            });
            _canvas.Children.Add(new Ellipse
            {
                Width = 11,
                Height = 11,
                Stroke = new SolidColorBrush(Color.FromArgb(140, accent.R, accent.G, accent.B)),
                StrokeThickness = 0.9,
                StrokeDashArray = [2, 1.5],
            });
        }
        else if (spec.Shape == "heart")
        {
            _canvas.Children.Add(BuildHeartShape(fillBrush, strokeBrush));
        }
        else
        {
            double boxW = aspect >= 1.0 ? 19.0 : Math.Max(8.5, 19.0 * aspect);
            double boxH = aspect >= 1.0 ? Math.Max(8.5, 19.0 / aspect) : 19.0;
            double radius = spec.Shape == "rounded_rect" ? 3.5 : 1.5;
            _canvas.Children.Add(new Border
            {
                Width = boxW,
                Height = boxH,
                CornerRadius = new CornerRadius(radius),
                Background = fillBrush,
                BorderBrush = strokeBrush,
                BorderThickness = new Thickness(1.3),
            });
        }
    }

    private static XamlPath BuildHeartShape(Brush fill, Brush stroke)
    {
        var fig = new PathFigure
        {
            StartPoint = new Point(12, 19.5),
            IsClosed = true,
            IsFilled = true,
        };
        fig.Segments.Add(new BezierSegment
        {
            Point1 = new Point(4.2, 14.8),
            Point2 = new Point(2.8, 12.2),
            Point3 = new Point(2.8, 8.6),
        });
        fig.Segments.Add(new BezierSegment
        {
            Point1 = new Point(2.8, 4.0),
            Point2 = new Point(9.2, 3.8),
            Point3 = new Point(12, 7.2),
        });
        fig.Segments.Add(new BezierSegment
        {
            Point1 = new Point(14.8, 3.8),
            Point2 = new Point(21.2, 4.0),
            Point3 = new Point(21.2, 8.6),
        });
        fig.Segments.Add(new BezierSegment
        {
            Point1 = new Point(21.2, 12.2),
            Point2 = new Point(19.8, 14.8),
            Point3 = new Point(12, 19.5),
        });
        var geom = new PathGeometry();
        geom.Figures.Add(fig);
        return new XamlPath
        {
            Data = geom,
            Fill = fill,
            Stroke = stroke,
            StrokeThickness = 1.4,
            Width = 24,
            Height = 24,
        };
    }
}
