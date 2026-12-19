using Microsoft.UI.Xaml;
using Windows.Storage.Pickers;
using WinRT.Interop;

namespace SaierWin.Services;

/// <summary>
/// Reusable WinUI 3 file picker helpers bound to the owning window handle.
/// </summary>
internal static class FileDialogService
{
    public static async Task<string?> PickOpenFileAsync(Window owner, params string[] extensions)
    {
        var picker = new FileOpenPicker();
        InitializeWithWindow.Initialize(picker, WindowNative.GetWindowHandle(owner));
        foreach (string ext in extensions)
        {
            picker.FileTypeFilter.Add(ext);
        }
        var file = await picker.PickSingleFileAsync();
        return file?.Path;
    }

    public static async Task<string?> PickSaveFileAsync(
        Window owner,
        string suggestedFileName,
        string typeDisplayName,
        params string[] extensions)
    {
        var picker = new FileSavePicker
        {
            SuggestedFileName = suggestedFileName,
        };
        InitializeWithWindow.Initialize(picker, WindowNative.GetWindowHandle(owner));
        picker.FileTypeChoices.Add(typeDisplayName, extensions.ToList());
        var file = await picker.PickSaveFileAsync();
        return file?.Path;
    }

    public static async Task<string?> PickFolderAsync(Window owner)
    {
        var picker = new FolderPicker();
        picker.FileTypeFilter.Add("*");
        InitializeWithWindow.Initialize(picker, WindowNative.GetWindowHandle(owner));
        var folder = await picker.PickSingleFolderAsync();
        return folder?.Path;
    }
}
