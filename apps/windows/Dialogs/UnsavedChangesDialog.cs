using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace SaierWin.Dialogs;

internal enum UnsavedChangesChoice
{
    Save,
    DontSave,
    Cancel,
}

/// <summary>
/// Native WinUI 3 Fluent 2 unsaved-changes confirmation dialog.
/// Mirrors <c>apps/macos/Sources/SaierMac/Components/UnsavedChangesPrompt.swift</c>.
/// </summary>
internal static class UnsavedChangesDialog
{
    public static async Task<UnsavedChangesChoice> ShowAsync(XamlRoot xamlRoot, string? title = null, string? content = null)
    {
        var dialog = new ContentDialog
        {
            XamlRoot = xamlRoot,
            Title = title ?? "退出前是否保存更改？",
            Content = content ?? "当前画布有尚未保存的编辑内容。如果不保存，更改将会丢失。",
            PrimaryButtonText = "保存并退出",
            SecondaryButtonText = "不保存",
            CloseButtonText = "取消",
            DefaultButton = ContentDialogButton.Primary,
        };

        return await dialog.ShowAsync() switch
        {
            ContentDialogResult.Primary => UnsavedChangesChoice.Save,
            ContentDialogResult.Secondary => UnsavedChangesChoice.DontSave,
            _ => UnsavedChangesChoice.Cancel,
        };
    }
}
