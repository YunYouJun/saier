using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using SaierWin.Models;
using SaierWin.Services;
using Windows.Foundation;
using Windows.UI;

namespace SaierWin.Dialogs;

/// <summary>
/// Fluent 2 WinUI 3 dialog for creating canvases from built-in print &amp; merchandise templates
/// (can badges, doujinshi books/covers with adjustable spine, acrylic standees/keychains, paper goods).
/// </summary>
internal static class NewCanvasTemplateDialog
{
    private static readonly (string Id, string Label)[] Categories =
    [
        ("badge", "吧唧徽章"),
        ("book", "本子印刷"),
        ("acrylic", "立牌挂件"),
        ("paper", "纸品票根"),
    ];

    public static async Task ShowAsync(XamlRoot xamlRoot, StudioSession session)
    {
        var presets = session.GetPrintTemplatePresets();
        if (presets.Count == 0)
        {
            return;
        }

        string activeCategory = "badge";
        PrintTemplatePresetDto activePreset = presets.FirstOrDefault(p => p.Spec.Category == activeCategory) ?? presets[0];
        PrintTemplateSpecDto draft = activePreset.Spec.Clone();

        var root = new Grid { ColumnSpacing = 14, MinWidth = 660, MaxWidth = 760, MinHeight = 400 };
        root.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(280) });
        root.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });

        // Left column: category selector + preset list
        var leftCol = new StackPanel { Spacing = 8 };
        var catBar = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 4 };
        var listPanel = new StackPanel { Spacing = 6 };
        var scroller = new ScrollViewer { Content = listPanel, MaxHeight = 350, VerticalScrollBarVisibility = ScrollBarVisibility.Auto };
        leftCol.Children.Add(catBar);
        leftCol.Children.Add(scroller);
        root.Children.Add(leftCol);

        // Right column: preview + parameters
        var rightCol = new StackPanel { Spacing = 10 };
        var previewCanvas = new Canvas { Width = 340, Height = 165, Background = new SolidColorBrush(Color.FromArgb(24, 128, 128, 128)) };
        var previewBorder = new Border
        {
            CornerRadius = new CornerRadius(6),
            BorderThickness = new Thickness(1),
            BorderBrush = (Brush)Application.Current.Resources["StudioBorderBrush"],
            Child = previewCanvas,
            HorizontalAlignment = HorizontalAlignment.Stretch,
        };
        var sizeSummary = new TextBlock { FontSize = 12, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold };
        var trimWBox = new NumberBox { Header = "成品宽 (mm)", Minimum = 5, Maximum = 2000, SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline };
        var trimHBox = new NumberBox { Header = "成品高 (mm)", Minimum = 5, Maximum = 2000, SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline };
        var bleedBox = new NumberBox { Header = "出血 (mm)", Minimum = 0, Maximum = 100, SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline };
        var safeBox = new NumberBox { Header = "安全区 (mm)", Minimum = 0, Maximum = 200, SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline };
        var spineBox = new NumberBox { Header = "书脊厚度 (mm)", Minimum = 0.5, Maximum = 200, SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline };
        var dpiCombo = new ComboBox { Header = "DPI", HorizontalAlignment = HorizontalAlignment.Stretch };
        foreach (var d in new[] { 300f, 350f, 600f }) dpiCombo.Items.Add(d);

        var transparentCheck = new CheckBox { Content = "透明背景（适合立牌 / 挂件 / 透卡）" };
        var maskCheck = new CheckBox { Content = "开启成品外围遮罩预览（压暗裁切外圈）" };
        var softProofCheck = new CheckBox { Content = "同时开启 CMYK 软打样 (Japan Color 2001)" };

        var grid1 = new Grid { ColumnSpacing = 8 };
        grid1.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid1.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        Grid.SetColumn(trimHBox, 1);
        grid1.Children.Add(trimWBox);
        grid1.Children.Add(trimHBox);

        var grid2 = new Grid { ColumnSpacing = 8 };
        grid2.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid2.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        Grid.SetColumn(safeBox, 1);
        grid2.Children.Add(bleedBox);
        grid2.Children.Add(safeBox);

        var grid3 = new Grid { ColumnSpacing = 8 };
        grid3.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid3.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        Grid.SetColumn(dpiCombo, 1);
        grid3.Children.Add(spineBox);
        grid3.Children.Add(dpiCombo);

        rightCol.Children.Add(previewBorder);
        rightCol.Children.Add(sizeSummary);
        rightCol.Children.Add(grid1);
        rightCol.Children.Add(grid2);
        rightCol.Children.Add(grid3);
        rightCol.Children.Add(transparentCheck);
        rightCol.Children.Add(maskCheck);
        rightCol.Children.Add(softProofCheck);
        Grid.SetColumn(rightCol, 1);
        root.Children.Add(rightCol);

        bool updatingUi = false;

        (uint W, uint H) ResolvePixels()
        {
            uint w = (uint)Math.Clamp(Math.Round(draft.TotalWidthMm * draft.Dpi / 25.4f), 64, 16384);
            uint h = (uint)Math.Clamp(Math.Round(draft.TotalHeightMm * draft.Dpi / 25.4f), 64, 16384);
            return (w, h);
        }

        void RenderPreview()
        {
            var (pw, ph) = ResolvePixels();
            sizeSummary.Text = $"{pw} × {ph} px · {draft.TotalWidthMm:0.0} × {draft.TotalHeightMm:0.0} mm · {draft.Dpi:0} DPI";
            previewCanvas.Children.Clear();
            double cw = 340, ch = 165, pad = 16;
            double totalW = Math.Max(1.0, draft.TotalWidthMm);
            double totalH = Math.Max(1.0, draft.TotalHeightMm);
            double scale = Math.Min((cw - pad * 2) / totalW, (ch - pad * 2) / totalH);
            double dw = totalW * scale, dh = totalH * scale;
            double ox = (cw - dw) * 0.5, oy = (ch - dh) * 0.5;

            var paper = new Rectangle
            {
                Width = dw,
                Height = dh,
                Fill = new SolidColorBrush(draft.TransparentBackground ? Color.FromArgb(40, 180, 180, 180) : Color.FromArgb(255, 251, 250, 247)),
            };
            Canvas.SetLeft(paper, ox);
            Canvas.SetTop(paper, oy);
            previewCanvas.Children.Add(paper);

            double bx = draft.BleedMm * scale;
            double tx = ox + bx, ty = oy + bx;
            double tw = Math.Max(2, dw - bx * 2), th = Math.Max(2, dh - bx * 2);

            if (draft.ShowTrimMask)
            {
                var geo = new PathGeometry { FillRule = FillRule.EvenOdd };
                geo.Figures.Add(MakeRectFigure(ox, oy, dw, dh));
                geo.Figures.Add(MakeShapeFigure(tx, ty, tw, th, draft.Shape, draft.CornerRadiusMm * scale));
                previewCanvas.Children.Add(new Microsoft.UI.Xaml.Shapes.Path
                {
                    Data = geo,
                    Fill = new SolidColorBrush(Color.FromArgb(92, 12, 14, 18)),
                });
            }

            AddShapeStroke(previewCanvas, ox, oy, dw, dh, draft.Shape, draft.CornerRadiusMm * scale + bx, Color.FromArgb(220, 239, 68, 68), 1.1, dashed: true);
            AddShapeStroke(previewCanvas, tx, ty, tw, th, draft.Shape, draft.CornerRadiusMm * scale, Color.FromArgb(240, 6, 182, 212), 1.5, dashed: false);

            if (draft.SpineWidthMm is { } spine && spine > 0f)
            {
                double pageW = draft.TrimWidthMm * scale;
                double spineW = spine * scale;
                double lx = tx + pageW, rx = lx + spineW;
                AddLine(previewCanvas, lx, oy, lx, oy + dh, Color.FromArgb(230, 245, 158, 11), 1.2, dashed: true);
                AddLine(previewCanvas, rx, oy, rx, oy + dh, Color.FromArgb(230, 245, 158, 11), 1.2, dashed: true);
                double sm = draft.SafeMarginMm * scale;
                AddShapeStroke(previewCanvas, tx + sm, ty + sm, Math.Max(2, pageW - sm * 2), Math.Max(2, th - sm * 2), "rect", 0, Color.FromArgb(210, 34, 197, 94), 1.0, dashed: true);
                AddShapeStroke(previewCanvas, rx + sm, ty + sm, Math.Max(2, pageW - sm * 2), Math.Max(2, th - sm * 2), "rect", 0, Color.FromArgb(210, 34, 197, 94), 1.0, dashed: true);
            }
            else
            {
                double sm = draft.SafeMarginMm * scale;
                double smb = (draft.SafeMarginBottomMm ?? draft.SafeMarginMm) * scale;
                AddShapeStroke(previewCanvas, tx + sm, ty + sm, Math.Max(2, tw - sm * 2), Math.Max(2, th - sm - smb), draft.Shape, Math.Max(0, draft.CornerRadiusMm * scale - sm), Color.FromArgb(210, 34, 197, 94), 1.0, dashed: true);
            }

            if (draft.PunchHoleMm is { } punch)
            {
                double r = Math.Max(2, punch.DiameterMm * 0.5 * scale);
                var hole = new Ellipse { Width = r * 2, Height = r * 2, Stroke = new SolidColorBrush(Color.FromArgb(225, 168, 85, 247)), StrokeThickness = 1.1, StrokeDashArray = [3.0, 2.0] };
                Canvas.SetLeft(hole, tx + tw * 0.5 - r);
                Canvas.SetTop(hole, ty + punch.OffsetTopMm * scale - r);
                previewCanvas.Children.Add(hole);
            }

            if (draft.StandeeSlotMm is { } slot)
            {
                double sw = slot.WidthMm * scale, sh = Math.Max(2, slot.HeightMm * scale);
                AddShapeStroke(previewCanvas, tx + (tw - sw) * 0.5, ty + th - sh, sw, sh, "rect", 0, Color.FromArgb(225, 168, 85, 247), 1.1, dashed: true);
            }
        }

        void SyncControlsFromDraft()
        {
            updatingUi = true;
            trimWBox.Value = draft.TrimWidthMm;
            trimHBox.Value = draft.TrimHeightMm;
            bleedBox.Value = draft.BleedMm;
            safeBox.Value = draft.SafeMarginMm;
            bool hasSpine = (draft.SpineWidthMm ?? 0f) > 0f;
            spineBox.Visibility = hasSpine ? Visibility.Visible : Visibility.Collapsed;
            spineBox.Value = hasSpine ? draft.SpineWidthMm!.Value : 5.0;
            dpiCombo.SelectedItem = Math.Abs(draft.Dpi - 600f) < 1f ? 600f : (Math.Abs(draft.Dpi - 300f) < 1f ? 300f : 350f);
            transparentCheck.IsChecked = draft.TransparentBackground;
            maskCheck.IsChecked = draft.ShowTrimMask;
            softProofCheck.IsChecked = draft.RecommendedSoftProof != "off";
            updatingUi = false;
            RenderPreview();
        }

        void RebuildLists()
        {
            catBar.Children.Clear();
            foreach (var (cid, clabel) in Categories)
            {
                var btn = new ToggleButton
                {
                    Content = clabel,
                    IsChecked = cid == activeCategory,
                    Padding = new Thickness(8, 4, 8, 4),
                    FontSize = 11.5,
                };
                btn.Click += (_, _) =>
                {
                    activeCategory = cid;
                    var first = presets.FirstOrDefault(p => p.Spec.Category == activeCategory);
                    if (first is not null)
                    {
                        activePreset = first;
                        draft = first.Spec.Clone();
                        SyncControlsFromDraft();
                    }
                    RebuildLists();
                };
                catBar.Children.Add(btn);
            }

            listPanel.Children.Clear();
            foreach (var p in presets.Where(x => x.Spec.Category == activeCategory))
            {
                bool selected = p.Spec.Id == activePreset.Spec.Id;
                var card = new Button
                {
                    HorizontalAlignment = HorizontalAlignment.Stretch,
                    HorizontalContentAlignment = HorizontalAlignment.Left,
                    Padding = new Thickness(10, 7, 10, 7),
                    BorderThickness = new Thickness(selected ? 1.5 : 1),
                    Content = new StackPanel
                    {
                        Spacing = 2,
                        Children =
                        {
                            new TextBlock { Text = $"{p.Spec.NameZh}  ({p.Spec.Dpi:0} DPI)", FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, FontSize = 12.5 },
                            new TextBlock { Text = p.Spec.NoteZh, FontSize = 11, Opacity = 0.68, TextWrapping = TextWrapping.Wrap },
                        },
                    },
                };
                card.Click += (_, _) =>
                {
                    activePreset = p;
                    draft = p.Spec.Clone();
                    SyncControlsFromDraft();
                    RebuildLists();
                };
                listPanel.Children.Add(card);
            }
        }

        trimWBox.ValueChanged += (_, _) => { if (!updatingUi && !double.IsNaN(trimWBox.Value)) { draft.TrimWidthMm = (float)Math.Clamp(trimWBox.Value, 5, 2000); RenderPreview(); } };
        trimHBox.ValueChanged += (_, _) => { if (!updatingUi && !double.IsNaN(trimHBox.Value)) { draft.TrimHeightMm = (float)Math.Clamp(trimHBox.Value, 5, 2000); RenderPreview(); } };
        bleedBox.ValueChanged += (_, _) => { if (!updatingUi && !double.IsNaN(bleedBox.Value)) { draft.BleedMm = (float)Math.Clamp(bleedBox.Value, 0, 100); RenderPreview(); } };
        safeBox.ValueChanged += (_, _) => { if (!updatingUi && !double.IsNaN(safeBox.Value)) { draft.SafeMarginMm = (float)Math.Clamp(safeBox.Value, 0, 200); RenderPreview(); } };
        spineBox.ValueChanged += (_, _) => { if (!updatingUi && !double.IsNaN(spineBox.Value) && draft.SpineWidthMm is not null) { draft.SpineWidthMm = (float)Math.Clamp(spineBox.Value, 0.5, 200); RenderPreview(); } };
        dpiCombo.SelectionChanged += (_, _) => { if (!updatingUi && dpiCombo.SelectedItem is float d) { draft.Dpi = d; RenderPreview(); } };
        transparentCheck.Checked += (_, _) => { if (!updatingUi) { draft.TransparentBackground = true; RenderPreview(); } };
        transparentCheck.Unchecked += (_, _) => { if (!updatingUi) { draft.TransparentBackground = false; RenderPreview(); } };
        maskCheck.Checked += (_, _) => { if (!updatingUi) { draft.ShowTrimMask = true; RenderPreview(); } };
        maskCheck.Unchecked += (_, _) => { if (!updatingUi) { draft.ShowTrimMask = false; RenderPreview(); } };

        RebuildLists();
        SyncControlsFromDraft();

        var dialog = new ContentDialog
        {
            XamlRoot = xamlRoot,
            Title = "新建制品模板画布",
            Content = root,
            PrimaryButtonText = "创建画布",
            CloseButtonText = "取消",
            DefaultButton = ContentDialogButton.Primary,
        };
        dialog.Resources["ContentDialogMaxWidth"] = 820.0;
        if (await dialog.ShowAsync() == ContentDialogResult.Primary)
        {
            var (pw, ph) = ResolvePixels();
            session.NewDocumentTabWithTemplate(
                pw,
                ph,
                draft.Dpi,
                draft.TransparentBackground,
                draft,
                softProofCheck.IsChecked == true,
                draft.NameZh);
        }
    }

    private static void AddLine(Canvas canvas, double x1, double y1, double x2, double y2, Color color, double thickness, bool dashed)
    {
        var line = new Line { X1 = x1, Y1 = y1, X2 = x2, Y2 = y2, Stroke = new SolidColorBrush(color), StrokeThickness = thickness };
        if (dashed) line.StrokeDashArray = [4.0, 3.0];
        canvas.Children.Add(line);
    }

    private static void AddShapeStroke(Canvas canvas, double x, double y, double w, double h, string shape, double cornerR, Color color, double thickness, bool dashed)
    {
        var fig = MakeShapeFigure(x, y, w, h, shape, cornerR);
        var path = new Microsoft.UI.Xaml.Shapes.Path
        {
            Data = new PathGeometry { Figures = { fig } },
            Stroke = new SolidColorBrush(color),
            StrokeThickness = thickness,
        };
        if (dashed) path.StrokeDashArray = [4.0, 3.0];
        canvas.Children.Add(path);
    }

    private static PathFigure MakeRectFigure(double x, double y, double w, double h) => new()
    {
        StartPoint = new Point(x, y),
        IsClosed = true,
        IsFilled = true,
        Segments =
        {
            new LineSegment { Point = new Point(x + w, y) },
            new LineSegment { Point = new Point(x + w, y + h) },
            new LineSegment { Point = new Point(x, y + h) },
        },
    };

    private static PathFigure MakeShapeFigure(double x, double y, double w, double h, string shape, double cornerR)
    {
        if (shape == "circle")
        {
            var fig = new PathFigure { IsClosed = true, IsFilled = true };
            const int n = 48;
            for (int i = 0; i < n; i++)
            {
                double a = (i / (double)n) * Math.PI * 2.0 - Math.PI * 0.5;
                var pt = new Point(x + w * 0.5 + w * 0.5 * Math.Cos(a), y + h * 0.5 + h * 0.5 * Math.Sin(a));
                if (i == 0) fig.StartPoint = pt; else fig.Segments.Add(new LineSegment { Point = pt });
            }
            return fig;
        }
        if (shape == "heart")
        {
            var raw = new List<Point>(72);
            double minX = double.PositiveInfinity, maxX = double.NegativeInfinity;
            double minY = double.PositiveInfinity, maxY = double.NegativeInfinity;
            const int n = 72;
            for (int i = 0; i < n; i++)
            {
                double t = (i / (double)n) * Math.PI * 2.0;
                double rx = 16.0 * Math.Pow(Math.Sin(t), 3);
                double ry = -(13.0 * Math.Cos(t) - 5.0 * Math.Cos(2 * t) - 2.0 * Math.Cos(3 * t) - Math.Cos(4 * t));
                minX = Math.Min(minX, rx); maxX = Math.Max(maxX, rx);
                minY = Math.Min(minY, ry); maxY = Math.Max(maxY, ry);
                raw.Add(new Point(rx, ry));
            }
            double rw = Math.Max(1e-4, maxX - minX), rh = Math.Max(1e-4, maxY - minY);
            var fig = new PathFigure { IsClosed = true, IsFilled = true };
            for (int i = 0; i < raw.Count; i++)
            {
                var pt = new Point(x + (raw[i].X - minX) / rw * w, y + (raw[i].Y - minY) / rh * h);
                if (i == 0) fig.StartPoint = pt; else fig.Segments.Add(new LineSegment { Point = pt });
            }
            return fig;
        }
        if (shape == "rounded_rect" && cornerR > 0.2)
        {
            double r = Math.Min(cornerR, Math.Min(w, h) * 0.5);
            var corners = new[]
            {
                (x + w - r, y + r, -Math.PI * 0.5, 0.0),
                (x + w - r, y + h - r, 0.0, Math.PI * 0.5),
                (x + r, y + h - r, Math.PI * 0.5, Math.PI),
                (x + r, y + r, Math.PI, Math.PI * 1.5),
            };
            var fig = new PathFigure { IsClosed = true, IsFilled = true };
            bool first = true;
            foreach (var (cx, cy, a0, a1) in corners)
            {
                for (int i = 0; i <= 8; i++)
                {
                    double a = a0 + (a1 - a0) * (i / 8.0);
                    var pt = new Point(cx + r * Math.Cos(a), cy + r * Math.Sin(a));
                    if (first) { fig.StartPoint = pt; first = false; } else fig.Segments.Add(new LineSegment { Point = pt });
                }
            }
            return fig;
        }
        return MakeRectFigure(x, y, w, h);
    }
}
