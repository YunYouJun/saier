using System.Runtime.InteropServices.WindowsRuntime;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media.Imaging;
using SaierWin.Services;

namespace SaierWin.Dialogs;

/// <summary>
/// Interactive native DirectX 12 / wgpu PBR 3D merchandise mockup preview dialog.
/// </summary>
internal static class PrintMockup3DDialog
{
    public static async Task ShowAsync(XamlRoot xamlRoot, StudioSession session, bool darkMode)
    {
        string preset = ResolveInitialPreset(session.LatestSnapshot);
        string finish = "foil";
        float spineMm = Math.Clamp(session.LatestSnapshot?.PrintTemplate?.SpineWidthMm ?? 8f, 2f, 20f);
        bool acrylicDieCut = true;
        uint acrylicPrintMode = 0;
        bool acrylicGlare = true;
        float acrylicMarginMm = 3.5f;
        bool softProof = false;
        float yaw = preset == "book_cover" ? -0.46f : (preset == "acrylic_standee" ? -0.44f : -0.34f);
        float pitch = preset == "acrylic_standee" ? 0.14f : 0.18f;
        bool dragging = false;
        double lastX = 0;
        double lastY = 0;

        const int previewW = 760;
        const int previewH = 420;
        var bitmap = new WriteableBitmap(previewW, previewH);
        var image = new Image
        {
            Source = bitmap,
            Width = previewW,
            Height = previewH,
            Stretch = Microsoft.UI.Xaml.Media.Stretch.Uniform,
        };
        var statusText = new TextBlock
        {
            FontSize = 12,
            Opacity = 0.72,
            HorizontalAlignment = HorizontalAlignment.Center,
            Text = preset == "acrylic_standee"
                ? "拖拽 360° 旋转查看异形刀模切割边、透明亚克力折光与白墨/全透效果"
                : "拖拽 360° 旋转查看金属卷边、凹凸烫金、双闪细闪与背面 3D 别针",
        };

        void Rerender()
        {
            float timeSec = (float)(Environment.TickCount64 % 3_600_000L) / 1000f;
            var bgra = session.RenderPrintMockup3dBgra(
                preset,
                finish,
                yaw,
                pitch,
                spineMm,
                softProof,
                darkMode,
                timeSec,
                acrylicDieCut,
                acrylicPrintMode,
                acrylicGlare,
                acrylicMarginMm,
                previewW,
                previewH);
            if (bgra is null)
            {
                statusText.Text = "原生 GPU 视口尚未就绪，请先打开画布后重试。";
                return;
            }
            using var stream = bitmap.PixelBuffer.AsStream();
            stream.Seek(0, SeekOrigin.Begin);
            stream.Write(bgra.Pixels, 0, Math.Min(bgra.Pixels.Length, previewW * previewH * 4));
            bitmap.Invalidate();
        }

        image.PointerPressed += (_, e) =>
        {
            dragging = true;
            var pt = e.GetCurrentPoint(image).Position;
            lastX = pt.X;
            lastY = pt.Y;
            image.CapturePointer(e.Pointer);
        };
        image.PointerMoved += (_, e) =>
        {
            if (!dragging) return;
            var pt = e.GetCurrentPoint(image).Position;
            yaw += (float)(pt.X - lastX) * 0.011f;
            pitch = Math.Clamp(pitch + (float)(pt.Y - lastY) * 0.009f, -0.95f, 0.95f);
            lastX = pt.X;
            lastY = pt.Y;
            Rerender();
        };
        image.PointerReleased += (_, e) =>
        {
            dragging = false;
            image.ReleasePointerCapture(e.Pointer);
        };

        var presetCombo = new ComboBox { Width = 148, SelectedIndex = preset switch { "heart_badge" => 1, "book_cover" => 2, "acrylic_standee" => 3, _ => 0 } };
        presetCombo.Items.Add(new ComboBoxItem { Content = "58mm 圆吧唧", Tag = "round_badge" });
        presetCombo.Items.Add(new ComboBoxItem { Content = "心形吧唧", Tag = "heart_badge" });
        presetCombo.Items.Add(new ComboBoxItem { Content = "B5 封面书脊", Tag = "book_cover" });
        presetCombo.Items.Add(new ComboBoxItem { Content = "15cm 立牌", Tag = "acrylic_standee" });

        var finishCombo = new ComboBox { Width = 116, SelectedIndex = 1 };
        finishCombo.Items.Add(new ComboBoxItem { Content = "亮膜", Tag = "glossy" });
        finishCombo.Items.Add(new ComboBoxItem { Content = "烫金", Tag = "foil" });
        finishCombo.Items.Add(new ComboBoxItem { Content = "双闪细闪", Tag = "glitter" });
        finishCombo.Items.Add(new ComboBoxItem { Content = "镭射", Tag = "holo" });

        var spineLabel = new TextBlock { Text = $"书脊 {spineMm:0.0}mm", VerticalAlignment = VerticalAlignment.Center, FontSize = 12 };
        var spineSlider = new Slider { Minimum = 2, Maximum = 20, StepFrequency = 0.5, Value = spineMm, Width = 110, VerticalAlignment = VerticalAlignment.Center };
        var spinePanel = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, Visibility = preset == "book_cover" ? Visibility.Visible : Visibility.Collapsed };
        spinePanel.Children.Add(spineLabel);
        spinePanel.Children.Add(spineSlider);

        var dieCutCheck = new CheckBox { Content = "异形刀模", IsChecked = acrylicDieCut, MinWidth = 0 };
        var marginLabel = new TextBlock { Text = $"留边 {acrylicMarginMm:0.0}mm", VerticalAlignment = VerticalAlignment.Center, FontSize = 12 };
        var marginSlider = new Slider { Minimum = 2, Maximum = 8, StepFrequency = 0.5, Value = acrylicMarginMm, Width = 92, VerticalAlignment = VerticalAlignment.Center };
        AutomationProperties.SetLabeledBy(marginSlider, marginLabel);
        var printModeCombo = new ComboBox { Width = 124, SelectedIndex = 0 };
        printModeCombo.Items.Add(new ComboBoxItem { Content = "双面夹层", Tag = 0u });
        printModeCombo.Items.Add(new ComboBoxItem { Content = "白墨背印", Tag = 1u });
        printModeCombo.Items.Add(new ComboBoxItem { Content = "全透无白墨", Tag = 2u });
        var glareCheck = new CheckBox { Content = "炫光", IsChecked = acrylicGlare, MinWidth = 0 };
        var acrylicPanel = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Visibility = preset == "acrylic_standee" ? Visibility.Visible : Visibility.Collapsed };
        acrylicPanel.Children.Add(dieCutCheck);
        acrylicPanel.Children.Add(marginLabel);
        acrylicPanel.Children.Add(marginSlider);
        acrylicPanel.Children.Add(printModeCombo);
        acrylicPanel.Children.Add(glareCheck);

        var proofCheck = new CheckBox { Content = "CMYK 校样", IsChecked = softProof, MinWidth = 0 };
        var resetBtn = new Button { Content = "重置视角" };

        presetCombo.SelectionChanged += (_, _) =>
        {
            if (presetCombo.SelectedItem is ComboBoxItem item && item.Tag is string tag)
            {
                preset = tag;
                spinePanel.Visibility = preset == "book_cover" ? Visibility.Visible : Visibility.Collapsed;
                acrylicPanel.Visibility = preset == "acrylic_standee" ? Visibility.Visible : Visibility.Collapsed;
                statusText.Text = preset == "acrylic_standee"
                    ? "拖拽 360° 旋转查看异形刀模切割边、透明亚克力折光与白墨/全透效果"
                    : "拖拽 360° 旋转查看金属卷边、凹凸烫金、双闪细闪与背面 3D 别针";
                yaw = preset == "book_cover" ? -0.46f : (preset == "acrylic_standee" ? -0.44f : -0.34f);
                pitch = preset == "acrylic_standee" ? 0.14f : 0.18f;
                Rerender();
            }
        };
        dieCutCheck.Checked += (_, _) => { acrylicDieCut = true; marginLabel.Visibility = Visibility.Visible; marginSlider.Visibility = Visibility.Visible; Rerender(); };
        dieCutCheck.Unchecked += (_, _) => { acrylicDieCut = false; marginLabel.Visibility = Visibility.Collapsed; marginSlider.Visibility = Visibility.Collapsed; Rerender(); };
        marginSlider.ValueChanged += (_, e) => { acrylicMarginMm = (float)e.NewValue; marginLabel.Text = $"留边 {acrylicMarginMm:0.0}mm"; Rerender(); };
        printModeCombo.SelectionChanged += (_, _) =>
        {
            if (printModeCombo.SelectedItem is ComboBoxItem item && item.Tag is uint mode)
            {
                acrylicPrintMode = mode;
                Rerender();
            }
        };
        glareCheck.Checked += (_, _) => { acrylicGlare = true; Rerender(); };
        glareCheck.Unchecked += (_, _) => { acrylicGlare = false; Rerender(); };
        finishCombo.SelectionChanged += (_, _) =>
        {
            if (finishCombo.SelectedItem is ComboBoxItem item && item.Tag is string tag)
            {
                finish = tag;
                Rerender();
            }
        };
        spineSlider.ValueChanged += (_, e) =>
        {
            spineMm = (float)e.NewValue;
            spineLabel.Text = $"书脊 {spineMm:0.0}mm";
            Rerender();
        };
        proofCheck.Checked += (_, _) => { softProof = true; Rerender(); };
        proofCheck.Unchecked += (_, _) => { softProof = false; Rerender(); };
        resetBtn.Click += (_, _) =>
        {
            yaw = preset == "book_cover" ? -0.46f : (preset == "acrylic_standee" ? -0.44f : -0.34f);
            pitch = preset == "acrylic_standee" ? 0.14f : 0.18f;
            Rerender();
        };

        var controls = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 10 };
        controls.Children.Add(presetCombo);
        controls.Children.Add(finishCombo);
        controls.Children.Add(spinePanel);
        controls.Children.Add(proofCheck);
        controls.Children.Add(resetBtn);

        var root = new StackPanel { Spacing = 10 };
        root.Children.Add(controls);
        root.Children.Add(acrylicPanel);
        root.Children.Add(new Border
        {
            CornerRadius = new CornerRadius(10),
            Child = image,
        });
        root.Children.Add(statusText);

        var dialog = new ContentDialog
        {
            XamlRoot = xamlRoot,
            Title = "3D 实物样机预览（原生 wgpu PBR）",
            Content = root,
            CloseButtonText = "关闭",
            DefaultButton = ContentDialogButton.Close,
        };
        Rerender();
        await dialog.ShowAsync();
    }

    private static string ResolveInitialPreset(Models.StudioSnapshot? snap)
    {
        var tpl = snap?.PrintTemplate;
        if (tpl is null) return "round_badge";
        if (tpl.Shape == "heart" || tpl.Id.Contains("heart", StringComparison.OrdinalIgnoreCase)) return "heart_badge";
        if (tpl.Category == "acrylic" || tpl.Id.Contains("standee", StringComparison.OrdinalIgnoreCase)) return "acrylic_standee";
        if (tpl.Category == "book" || (tpl.SpineWidthMm ?? 0) > 0) return "book_cover";
        return "round_badge";
    }
}
