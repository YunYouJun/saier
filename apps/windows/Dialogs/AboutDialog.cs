using System.Diagnostics;
using System.Reflection;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using SaierWin.Models;
using SaierWin.Services;

namespace SaierWin.Dialogs;

/// <summary>
/// Fluent 2 About dialog and shared brand/link helpers for WinUI 3 Saier Studio.
/// </summary>
internal static class AboutDialog
{
    public const string DocsUrl = "https://docs.saier.yunle.fun/guide/getting-started";
    public const string RepoUrl = "https://github.com/YunYouJun/saier";
    public const string SupportUrl = "https://support.yunle.fun/contact?v=1&product=saier&type=ticket&source=saier-windows";

    public static BitmapImage? TryLoadBrandLogo(int decodePixelWidth)
    {
        try
        {
            string path = Path.Combine(AppContext.BaseDirectory, "AppLogo.png");
            if (!File.Exists(path)) return null;
            return new BitmapImage
            {
                DecodePixelWidth = decodePixelWidth,
                UriSource = new Uri(path),
            };
        }
        catch
        {
            return null;
        }
    }

    public static void OpenExternalUrl(string url)
    {
        if (!Uri.TryCreate(url, UriKind.Absolute, out var uri) || uri.Scheme != Uri.UriSchemeHttps)
        {
            return;
        }
        try
        {
            Process.Start(new ProcessStartInfo(uri.AbsoluteUri) { UseShellExecute = true });
        }
        catch
        {
            // Ignore shell launch failures on restricted environments.
        }
    }

    public static void OpenAppDataDirectory()
    {
        try
        {
            string? overrideDir = Environment.GetEnvironmentVariable("SAIER_APP_DATA_DIR");
            string dir = !string.IsNullOrWhiteSpace(overrideDir)
                ? overrideDir
                : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "Saier");
            Directory.CreateDirectory(dir);
            Process.Start(new ProcessStartInfo("explorer.exe", dir) { UseShellExecute = true });
        }
        catch
        {
            // Ignore shell launch failures on restricted environments.
        }
    }

    public static async Task ShowAsync(XamlRoot xamlRoot, StudioSnapshot? snapshot, StudioSession session)
    {
        string version = ResolveVersion(snapshot);
        string? latest = snapshot?.Update.LatestVersion;
        string versionDisplay = !string.IsNullOrWhiteSpace(latest) && !string.Equals(latest.TrimStart('v'), version.TrimStart('v'), StringComparison.OrdinalIgnoreCase)
            ? $"v{version}（发现新版本 v{latest.TrimStart('v')}）"
            : $"v{version}";

        var cardBg = Application.Current.Resources.TryGetValue("StudioCardBg", out object? cb) && cb is Brush cardBrush ? cardBrush : null;
        var borderBrush = Application.Current.Resources.TryGetValue("StudioBorderBrush", out object? bb) && bb is Brush bBrush ? bBrush : null;

        var root = new StackPanel { Spacing = 14, MinWidth = 420 };

        // Header: logo + app name + tagline
        var header = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 14 };
        var logo = TryLoadBrandLogo(104);
        if (logo is not null)
        {
            header.Children.Add(new Border
            {
                Width = 52,
                Height = 52,
                CornerRadius = new CornerRadius(11),
                BorderThickness = new Thickness(1),
                BorderBrush = borderBrush,
                VerticalAlignment = VerticalAlignment.Center,
                Child = new Image
                {
                    Source = logo,
                    Stretch = Stretch.UniformToFill,
                },
            });
        }

        var headerText = new StackPanel { Spacing = 3, VerticalAlignment = VerticalAlignment.Center };
        headerText.Children.Add(new TextBlock
        {
            Text = "云绘 · Saier Studio",
            FontSize = 18,
            FontWeight = FontWeights.SemiBold,
        });
        headerText.Children.Add(new TextBlock
        {
            Text = $"v{version}",
            FontFamily = new FontFamily("Consolas"),
            FontSize = 12,
            Opacity = 0.78,
        });
        headerText.Children.Add(new TextBlock
        {
            Text = "高性能原生数字绘画工作台 · WinUI 3 + DX12 (wgpu)",
            FontSize = 12,
            Opacity = 0.72,
            TextWrapping = TextWrapping.Wrap,
        });
        header.Children.Add(headerText);
        root.Children.Add(header);

        // Metadata card
        var metaGrid = new Grid { ColumnSpacing = 16, RowSpacing = 6 };
        metaGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        metaGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });

        (string Label, string Value)[] rows =
        [
            ("版本", versionDisplay),
            ("渲染引擎", "DirectX 12 · SwapChainPanel"),
            ("开源协议", "MPL-2.0"),
            ("版权归属", "© YunLeFun"),
        ];

        for (int i = 0; i < rows.Length; i++)
        {
            metaGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            var labelBlock = new TextBlock
            {
                Text = rows[i].Label,
                FontSize = 12,
                Opacity = 0.65,
                VerticalAlignment = VerticalAlignment.Center,
            };
            var valueBlock = new TextBlock
            {
                Text = rows[i].Value,
                FontSize = 12,
                TextWrapping = TextWrapping.Wrap,
                VerticalAlignment = VerticalAlignment.Center,
            };
            Grid.SetRow(labelBlock, i);
            Grid.SetColumn(labelBlock, 0);
            Grid.SetRow(valueBlock, i);
            Grid.SetColumn(valueBlock, 1);
            metaGrid.Children.Add(labelBlock);
            metaGrid.Children.Add(valueBlock);
        }

        root.Children.Add(new Border
        {
            Background = cardBg,
            BorderBrush = borderBrush,
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(8),
            Padding = new Thickness(12, 10, 12, 10),
            Child = metaGrid,
        });

        // Quick links
        bool openFeedbackAfterClose = false;
        ContentDialog? dialog = null;
        var links = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        links.Children.Add(CreateQuickLinkButton("使用文档", () => OpenExternalUrl(DocsUrl)));
        links.Children.Add(CreateQuickLinkButton("反馈问题", () =>
        {
            openFeedbackAfterClose = true;
            dialog?.Hide();
        }));
        links.Children.Add(CreateQuickLinkButton("GitHub 仓库", () => OpenExternalUrl(RepoUrl)));
        links.Children.Add(CreateQuickLinkButton("打开数据目录", OpenAppDataDirectory));
        root.Children.Add(links);

        dialog = new ContentDialog
        {
            XamlRoot = xamlRoot,
            Title = "关于云绘",
            Content = new ScrollViewer
            {
                Content = root,
                MaxHeight = 460,
                VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            },
            PrimaryButtonText = "检查更新",
            CloseButtonText = "关闭",
            DefaultButton = ContentDialogButton.Close,
        };

        var result = await dialog.ShowAsync();
        if (openFeedbackAfterClose)
        {
            await FeedbackDialog.ShowAsync(xamlRoot, snapshot, session);
        }
        else if (result == ContentDialogResult.Primary)
        {
            session.CheckForUpdates();
        }
    }

    private static Button CreateQuickLinkButton(string text, Action onClick)
    {
        var btn = new Button
        {
            Content = text,
            Padding = new Thickness(10, 5, 10, 5),
            FontSize = 12,
        };
        btn.Click += (_, _) => onClick();
        return btn;
    }

    private static string ResolveVersion(StudioSnapshot? snapshot)
    {
        if (!string.IsNullOrWhiteSpace(snapshot?.Update.CurrentVersion))
        {
            return snapshot!.Update.CurrentVersion.TrimStart('v');
        }
        var asmVersion = Assembly.GetExecutingAssembly().GetName().Version;
        if (asmVersion is not null)
        {
            return $"{asmVersion.Major}.{asmVersion.Minor}.{Math.Max(0, asmVersion.Build)}";
        }
        return "0.1.0";
    }
}
