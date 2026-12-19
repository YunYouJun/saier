using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace SaierWin.Dialogs;

/// <summary>
/// Reusable native WinUI 3 input dialogs for renaming layers, adding text layers,
/// resizing canvases, and entering AI cleanup prompts.
/// </summary>
internal static class TextInputDialog
{
    public static async Task<string?> ShowTextAsync(
        XamlRoot xamlRoot,
        string title,
        string placeholder,
        string initialValue = "",
        string primaryText = "确定")
    {
        var box = new TextBox
        {
            Text = initialValue,
            PlaceholderText = placeholder,
            HorizontalAlignment = HorizontalAlignment.Stretch,
        };
        var dialog = new ContentDialog
        {
            XamlRoot = xamlRoot,
            Title = title,
            Content = box,
            PrimaryButtonText = primaryText,
            CloseButtonText = "取消",
            DefaultButton = ContentDialogButton.Primary,
        };
        var result = await dialog.ShowAsync();
        return result == ContentDialogResult.Primary && !string.IsNullOrWhiteSpace(box.Text)
            ? box.Text.Trim()
            : null;
    }

    public static async Task<(uint Width, uint Height, bool AnchorCenter)?> ShowCanvasSizeAsync(
        XamlRoot xamlRoot,
        string title,
        uint initialWidth,
        uint initialHeight,
        bool showAnchor = true)
    {
        var wBox = new NumberBox { Header = "宽度 (px)", Value = initialWidth, Minimum = 64, Maximum = 8192, SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline };
        var hBox = new NumberBox { Header = "高度 (px)", Value = initialHeight, Minimum = 64, Maximum = 8192, SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline };
        var anchor = new CheckBox { Content = "居中锚点", IsChecked = true };
        var panel = new StackPanel { Spacing = 10, MinWidth = 300 };
        panel.Children.Add(wBox);
        panel.Children.Add(hBox);
        if (showAnchor) panel.Children.Add(anchor);

        var dialog = new ContentDialog
        {
            XamlRoot = xamlRoot,
            Title = title,
            Content = panel,
            PrimaryButtonText = "应用",
            CloseButtonText = "取消",
            DefaultButton = ContentDialogButton.Primary,
        };
        if (await dialog.ShowAsync() != ContentDialogResult.Primary)
        {
            return null;
        }
        uint w = (uint)Math.Clamp(Math.Round(double.IsNaN(wBox.Value) ? initialWidth : wBox.Value), 64, 8192);
        uint h = (uint)Math.Clamp(Math.Round(double.IsNaN(hBox.Value) ? initialHeight : hBox.Value), 64, 8192);
        return (w, h, anchor.IsChecked == true);
    }
}
