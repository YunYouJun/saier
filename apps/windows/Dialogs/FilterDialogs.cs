using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using SaierWin.Services;

namespace SaierWin.Dialogs;

internal sealed record FilterSliderSpec(string Label, double Min, double Max, double Initial, double Step, string Unit = "");

/// <summary>
/// Live DX12 preview filter dialogs powered by <see cref="StudioSession"/> preview/apply/clear commands.
/// </summary>
internal static class FilterDialogs
{
    public static async Task ShowSliderFilterAsync(
        XamlRoot xamlRoot,
        StudioSession session,
        string title,
        FilterSliderSpec[] specs,
        Action<float[]> onPreview,
        Action<float[]> onApply)
    {
        var panel = new StackPanel { Spacing = 10, MinWidth = 320 };
        var values = specs.Select(s => (float)s.Initial).ToArray();

        for (int i = 0; i < specs.Length; i++)
        {
            int idx = i;
            var spec = specs[i];
            var valText = new TextBlock { Text = $"{spec.Initial:0.##}{spec.Unit}", FontSize = 11.5, Opacity = 0.75, HorizontalAlignment = HorizontalAlignment.Right };
            var header = new Grid();
            header.Children.Add(new TextBlock { Text = spec.Label, FontSize = 12 });
            header.Children.Add(valText);

            var slider = new Slider
            {
                Minimum = spec.Min,
                Maximum = spec.Max,
                Value = spec.Initial,
                StepFrequency = spec.Step,
            };
            slider.ValueChanged += (_, e) =>
            {
                values[idx] = (float)e.NewValue;
                valText.Text = $"{e.NewValue:0.##}{spec.Unit}";
                onPreview(values);
            };
            var group = new StackPanel { Spacing = 4 };
            group.Children.Add(header);
            group.Children.Add(slider);
            panel.Children.Add(group);
        }

        onPreview(values);

        var dialog = new ContentDialog
        {
            XamlRoot = xamlRoot,
            Title = title,
            Content = panel,
            PrimaryButtonText = "应用",
            CloseButtonText = "取消",
            DefaultButton = ContentDialogButton.Primary,
        };
        if (await dialog.ShowAsync() == ContentDialogResult.Primary)
        {
            onApply(values);
        }
        else
        {
            session.ClearFilterPreview();
        }
    }

    public static Task ShowHueSaturationAsync(XamlRoot root, StudioSession s) =>
        ShowSliderFilterAsync(root, s, "色相 / 饱和度 / 亮度",
            [
                new("色相", -180, 180, 0, 1, "°"),
                new("饱和度", -1, 1, 0, 0.02),
                new("亮度", -1, 1, 0, 0.02),
            ],
            v => s.PreviewHueSaturation(v[0], v[1], v[2]),
            v => s.ApplyHueSaturation(v[0], v[1], v[2]));

    public static Task ShowBrightnessContrastAsync(XamlRoot root, StudioSession s) =>
        ShowSliderFilterAsync(root, s, "亮度 / 对比度",
            [
                new("亮度", -1, 1, 0, 0.02),
                new("对比度", -1, 1, 0, 0.02),
            ],
            v => s.PreviewBrightnessContrast(v[0], v[1]),
            v => s.ApplyBrightnessContrast(v[0], v[1]));

    public static Task ShowGaussianBlurAsync(XamlRoot root, StudioSession s) =>
        ShowSliderFilterAsync(root, s, "高斯模糊",
            [new("半径", 0, 40, 4, 0.5, " px")],
            v => s.PreviewGaussianBlur(v[0]),
            v => s.ApplyGaussianBlur(v[0]));

    public static Task ShowLevelsAsync(XamlRoot root, StudioSession s) =>
        ShowSliderFilterAsync(root, s, "色阶调整",
            [
                new("黑场", 0, 0.9, 0, 0.01),
                new("伽马", 0.2, 3.0, 1.0, 0.02),
                new("白场", 0.1, 1.0, 1.0, 0.01),
            ],
            v => s.PreviewLevels(v[0], v[1], v[2]),
            v => s.ApplyLevels(v[0], v[1], v[2]));

    public static Task ShowOutlineStrokeAsync(XamlRoot root, StudioSession s, float[] color) =>
        ShowSliderFilterAsync(root, s, "轮廓描边",
            [new("描边宽度", 1, 32, 3, 0.5, " px")],
            v => s.PreviewOutlineStroke(v[0], color),
            v => s.ApplyOutlineStroke(v[0], color));

    public static Task ShowDropShadowAsync(XamlRoot root, StudioSession s)
    {
        float[] black = [0f, 0f, 0f, 0.65f];
        return ShowSliderFilterAsync(root, s, "投影",
            [
                new("水平偏移", -64, 64, 6, 1, " px"),
                new("垂直偏移", -64, 64, 8, 1, " px"),
                new("模糊半径", 0, 40, 10, 0.5, " px"),
            ],
            v => s.PreviewDropShadow(v[0], v[1], v[2], black),
            v => s.ApplyDropShadow(v[0], v[1], v[2], black));
    }

    public static Task ShowFilmGrainAsync(XamlRoot root, StudioSession s) =>
        ShowSliderFilterAsync(root, s, "胶片颗粒",
            [new("强度", 0, 1, 0.15, 0.01)],
            v => s.PreviewFilmGrain(v[0], monochrome: true),
            v => s.ApplyFilmGrain(v[0], monochrome: true));

    public static Task ShowChromaticAberrationAsync(XamlRoot root, StudioSession s) =>
        ShowSliderFilterAsync(root, s, "色差偏移",
            [new("偏移量", 0, 20, 3, 0.5, " px")],
            v => s.PreviewChromaticAberration(v[0], radial: true),
            v => s.ApplyChromaticAberration(v[0], radial: true));

    public static Task ShowHalftoneDotsAsync(XamlRoot root, StudioSession s) =>
        ShowSliderFilterAsync(root, s, "网点半色调",
            [
                new("网点大小", 3, 32, 8, 1, " px"),
                new("对比度", 0.2, 3.0, 1.2, 0.05),
                new("角度", -90, 90, 45, 1, "°"),
            ],
            v => s.PreviewHalftoneDots(v[0], v[1], v[2]),
            v => s.ApplyHalftoneDots(v[0], v[1], v[2]));
}
