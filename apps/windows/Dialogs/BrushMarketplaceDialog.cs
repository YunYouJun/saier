using System.Runtime.InteropServices.WindowsRuntime;
using System.Text.Json;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using SaierWin.Interop;
using SaierWin.Models;
using SaierWin.Services;
using Windows.System;

namespace SaierWin.Dialogs;

/// <summary>
/// AOT-safe Fluent 2 brush marketplace dialog backed by Rust canonical S-curve
/// previews, live canvas trial, 1-click install, and validated HTTPS creator/store links.
/// </summary>
internal static class BrushMarketplaceDialog
{
    private sealed record SupportLinkItem(string Platform, string Url, string? Label)
    {
        public string DisplayLabel()
        {
            if (!string.IsNullOrWhiteSpace(Label)) return Label!;
            return Platform switch
            {
                "afdian" => "爱发电",
                "kofi" => "Ko-fi",
                "gumroad" => "Gumroad",
                "booth" => "BOOTH",
                "patreon" => "Patreon",
                "github-sponsors" => "GitHub Sponsors",
                _ => ExtractHostLabel(Url),
            };
        }
    }

    private sealed record MarketplaceItem(
        string Slug,
        string Name,
        string? NameZh,
        string Description,
        string? DescriptionZh,
        string Category,
        string[] Tags,
        string AuthorName,
        string License,
        ulong Downloads,
        ulong Likes,
        ulong UpdatedAt,
        bool Featured,
        string Distribution,
        string? FullPackUrl,
        string? FullPackLabel,
        SupportLinkItem[] SupportLinks,
        string[] PresetIds,
        string PackageJson)
    {
        public bool IsSample => Distribution == "sample" || !string.IsNullOrWhiteSpace(FullPackUrl);
        public string DisplayName => !string.IsNullOrWhiteSpace(NameZh) ? NameZh! : Name;
        public string DisplayDesc => !string.IsNullOrWhiteSpace(DescriptionZh) ? DescriptionZh! : Description;

        public string FullPackButtonText()
        {
            string hostLabel = FullPackUrl is not null ? ClassifyHostLabel(FullPackUrl) : "商店";
            return !string.IsNullOrWhiteSpace(FullPackLabel)
                ? $"{FullPackLabel} · {hostLabel} ↗"
                : $"完整包 · {hostLabel} ↗";
        }
    }

    public static async Task ShowAsync(
        XamlRoot xamlRoot,
        StudioSession session,
        StudioSnapshot? snapshot,
        bool isDarkTheme,
        Action? onBrushInstalled = null)
    {
        var (initialEntries, initialOffline) = ParseCatalog(StudioFfi.GetBrushMarketplaceCuratedJson());
        List<MarketplaceItem> allEntries = initialEntries;
        var installedSlugs = new HashSet<string>(StringComparer.Ordinal);
        var existingPresetIds = new HashSet<string>(
            snapshot?.CustomPresets.Select(p => p.Id) ?? [],
            StringComparer.Ordinal);

        var root = new Grid { Width = 760, MaxHeight = 620, RowSpacing = 10 };
        root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        root.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });

        var filterGrid = new Grid { ColumnSpacing = 8 };
        filterGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        filterGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(126) });
        filterGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(136) });
        filterGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        var searchBox = new TextBox { PlaceholderText = "搜索笔刷名、作者或标签…" };
        var categoryBox = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        categoryBox.Items.Add(new ComboBoxItem { Content = "全部分类", Tag = "all" });
        categoryBox.Items.Add(new ComboBoxItem { Content = "勾线", Tag = "lineart" });
        categoryBox.Items.Add(new ComboBoxItem { Content = "草稿 / 素描", Tag = "sketch" });
        categoryBox.Items.Add(new ComboBoxItem { Content = "厚涂 / 绘画", Tag = "painting" });
        categoryBox.Items.Add(new ComboBoxItem { Content = "水彩 / 湿画", Tag = "watercolor" });
        categoryBox.Items.Add(new ComboBoxItem { Content = "网点 / 肌理", Tag = "texture" });
        categoryBox.Items.Add(new ComboBoxItem { Content = "散布 / 特效", Tag = "fx" });
        categoryBox.Items.Add(new ComboBoxItem { Content = "社区分享", Tag = "community" });
        categoryBox.SelectedIndex = 0;

        var editionBox = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        editionBox.Items.Add(new ComboBoxItem { Content = "全部版本", Tag = "all" });
        editionBox.Items.Add(new ComboBoxItem { Content = "纯开源免费", Tag = "free" });
        editionBox.Items.Add(new ComboBoxItem { Content = "免费试画版", Tag = "sample" });
        editionBox.SelectedIndex = 0;

        var refreshBtn = new Button { Content = "刷新" };

        Grid.SetColumn(searchBox, 0);
        Grid.SetColumn(categoryBox, 1);
        Grid.SetColumn(editionBox, 2);
        Grid.SetColumn(refreshBtn, 3);
        filterGrid.Children.Add(searchBox);
        filterGrid.Children.Add(categoryBox);
        filterGrid.Children.Add(editionBox);
        filterGrid.Children.Add(refreshBtn);

        var hintText = new TextBlock
        {
            Text = "原生引擎实时渲染预览，支持画布真压感试画、一键安装及创作者打赏 / 完整包外链。",
            FontSize = 11.5,
            Opacity = 0.72,
        };

        var offlineBar = new InfoBar
        {
            IsOpen = initialOffline,
            IsClosable = false,
            Severity = InfoBarSeverity.Warning,
            Message = "社区暂不可用，当前显示内置开源精选笔刷目录。",
        };

        var cardsPanel = new StackPanel { Spacing = 8 };
        var scrollViewer = new ScrollViewer
        {
            MaxHeight = 460,
            VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            Content = cardsPanel,
        };

        Grid.SetRow(filterGrid, 0);
        Grid.SetRow(hintText, 1);
        Grid.SetRow(offlineBar, 2);
        Grid.SetRow(scrollViewer, 3);
        root.Children.Add(filterGrid);
        root.Children.Add(hintText);
        root.Children.Add(offlineBar);
        root.Children.Add(scrollViewer);

        var dialog = new ContentDialog
        {
            XamlRoot = xamlRoot,
            Title = "开源笔刷市场",
            Content = root,
            CloseButtonText = "关闭",
            DefaultButton = ContentDialogButton.Close,
        };

        void RenderCards()
        {
            cardsPanel.Children.Clear();
            string q = searchBox.Text.Trim().ToLowerInvariant();
            string cat = (categoryBox.SelectedItem as ComboBoxItem)?.Tag as string ?? "all";
            string ed = (editionBox.SelectedItem as ComboBoxItem)?.Tag as string ?? "all";

            var filtered = allEntries.Where(item =>
            {
                if (cat != "all" && item.Category != cat) return false;
                if (ed == "free" && item.IsSample) return false;
                if (ed == "sample" && !item.IsSample) return false;
                if (q.Length == 0) return true;
                string hay = $"{item.Name} {item.NameZh} {item.Description} {item.DescriptionZh} {item.AuthorName} {string.Join(' ', item.Tags)}".ToLowerInvariant();
                return hay.Contains(q, StringComparison.Ordinal);
            })
            .OrderByDescending(item => (item.Featured ? 10_000UL : 0UL) + item.Downloads + item.Likes * 3UL)
            .ToList();

            if (filtered.Count == 0)
            {
                cardsPanel.Children.Add(new TextBlock
                {
                    Text = "没有找到匹配的笔刷。",
                    Opacity = 0.65,
                    Margin = new Thickness(0, 24, 0, 24),
                    HorizontalAlignment = HorizontalAlignment.Center,
                });
                return;
            }

            foreach (var item in filtered)
            {
                cardsPanel.Children.Add(BuildCard(item));
            }
        }

        UIElement BuildCard(MarketplaceItem item)
        {
            bool installed = installedSlugs.Contains(item.Slug) || item.PresetIds.Any(existingPresetIds.Contains);

            var cardGrid = new Grid { ColumnSpacing = 12 };
            cardGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(220) });
            cardGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            cardGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            var previewBorder = new Border
            {
                Width = 220,
                Height = 56,
                CornerRadius = new CornerRadius(6),
                Background = new SolidColorBrush(isDarkTheme
                    ? Windows.UI.Color.FromArgb(90, 0, 0, 0)
                    : Windows.UI.Color.FromArgb(16, 0, 0, 0)),
            };
            var previewImage = new Image { Width = 212, Height = 48, Stretch = Stretch.Uniform };
            var bgra = StudioFfi.RenderBrushPackagePreviewBgra(item.PackageJson, 220, 56, isDarkTheme);
            if (bgra is not null)
            {
                var bmp = new WriteableBitmap(bgra.Width, bgra.Height);
                using var stream = bmp.PixelBuffer.AsStream();
                stream.Write(bgra.Pixels, 0, bgra.Pixels.Length);
                bmp.Invalidate();
                previewImage.Source = bmp;
            }
            previewBorder.Child = previewImage;

            var info = new StackPanel { Spacing = 3, VerticalAlignment = VerticalAlignment.Center };
            var titleRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6 };
            titleRow.Children.Add(new TextBlock
            {
                Text = item.DisplayName,
                FontSize = 13,
                FontWeight = FontWeights.SemiBold,
                TextTrimming = TextTrimming.CharacterEllipsis,
            });
            if (item.IsSample)
            {
                titleRow.Children.Add(new Border
                {
                    CornerRadius = new CornerRadius(4),
                    Padding = new Thickness(5, 1, 5, 1),
                    Background = new SolidColorBrush(Windows.UI.Color.FromArgb(36, 96, 165, 250)),
                    Child = new TextBlock { Text = "试画版", FontSize = 10, FontWeight = FontWeights.SemiBold },
                });
            }
            titleRow.Children.Add(new Border
            {
                CornerRadius = new CornerRadius(4),
                Padding = new Thickness(5, 1, 5, 1),
                Background = new SolidColorBrush(Windows.UI.Color.FromArgb(26, 128, 128, 128)),
                Child = new TextBlock { Text = item.License, FontSize = 10, Opacity = 0.85 },
            });
            info.Children.Add(titleRow);
            info.Children.Add(new TextBlock
            {
                Text = item.DisplayDesc,
                FontSize = 11.5,
                Opacity = 0.72,
                TextWrapping = TextWrapping.Wrap,
                MaxLines = 2,
            });

            var metaRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
            metaRow.Children.Add(new TextBlock
            {
                Text = $"{item.AuthorName} · {item.Downloads} 次安装",
                FontSize = 10.5,
                Opacity = 0.62,
                VerticalAlignment = VerticalAlignment.Center,
            });
            if (item.FullPackUrl is not null)
            {
                string target = item.FullPackUrl;
                var fullBtn = new HyperlinkButton
                {
                    Content = item.FullPackButtonText(),
                    FontSize = 10.5,
                    Padding = new Thickness(4, 1, 4, 1),
                };
                ToolTipService.SetToolTip(fullBtn, target);
                fullBtn.Click += async (_, _) => await LaunchSafeHttpsAsync(target);
                metaRow.Children.Add(fullBtn);
            }
            foreach (var link in item.SupportLinks)
            {
                string target = link.Url;
                var tipBtn = new HyperlinkButton
                {
                    Content = $"{link.DisplayLabel()} ↗",
                    FontSize = 10.5,
                    Padding = new Thickness(4, 1, 4, 1),
                };
                ToolTipService.SetToolTip(tipBtn, target);
                tipBtn.Click += async (_, _) => await LaunchSafeHttpsAsync(target);
                metaRow.Children.Add(tipBtn);
            }
            info.Children.Add(metaRow);

            // Windows dialog button order: primary action on the left of secondary action.
            var actions = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, VerticalAlignment = VerticalAlignment.Center };
            var installBtn = new Button { Content = installed ? "已安装" : "一键安装" };
            installBtn.Click += (_, _) =>
            {
                session.ImportBrushPackageJson(item.PackageJson);
                installedSlugs.Add(item.Slug);
                installBtn.Content = "已安装";
                onBrushInstalled?.Invoke();
            };
            var tryBtn = new Button { Content = "画布试画" };
            tryBtn.Click += (_, _) =>
            {
                session.TryBrushPackageJson(item.PackageJson);
                dialog.Hide();
            };
            actions.Children.Add(installBtn);
            actions.Children.Add(tryBtn);

            Grid.SetColumn(previewBorder, 0);
            Grid.SetColumn(info, 1);
            Grid.SetColumn(actions, 2);
            cardGrid.Children.Add(previewBorder);
            cardGrid.Children.Add(info);
            cardGrid.Children.Add(actions);

            return new Border
            {
                CornerRadius = new CornerRadius(8),
                BorderThickness = new Thickness(1),
                BorderBrush = new SolidColorBrush(Windows.UI.Color.FromArgb(32, 128, 128, 128)),
                Padding = new Thickness(10),
                Child = cardGrid,
            };
        }

        async Task RefreshAsync()
        {
            refreshBtn.IsEnabled = false;
            try
            {
                string json = await Task.Run(() => StudioFfi.FetchBrushMarketplaceJson(null, null));
                var (fetched, isOffline) = ParseCatalog(json);
                allEntries = fetched;
                offlineBar.IsOpen = isOffline;
                RenderCards();
            }
            finally
            {
                refreshBtn.IsEnabled = true;
            }
        }

        searchBox.TextChanged += (_, _) => RenderCards();
        categoryBox.SelectionChanged += (_, _) => RenderCards();
        editionBox.SelectionChanged += (_, _) => RenderCards();
        refreshBtn.Click += async (_, _) => await RefreshAsync();

        RenderCards();
        _ = RefreshAsync();
        await dialog.ShowAsync();
    }

    private static async Task LaunchSafeHttpsAsync(string rawUrl)
    {
        if (!Uri.TryCreate(rawUrl, UriKind.Absolute, out Uri? uri)) return;
        if (!string.Equals(uri.Scheme, "https", StringComparison.OrdinalIgnoreCase)) return;
        if (!string.IsNullOrEmpty(uri.UserInfo) || string.IsNullOrEmpty(uri.Host)) return;
        await Launcher.LaunchUriAsync(uri);
    }

    private static string ExtractHostLabel(string url)
    {
        if (Uri.TryCreate(url, UriKind.Absolute, out Uri? uri) && !string.IsNullOrEmpty(uri.Host))
        {
            string h = uri.Host.ToLowerInvariant();
            return h.StartsWith("www.", StringComparison.Ordinal) ? h[4..] : h;
        }
        return "外链";
    }

    private static string ClassifyHostLabel(string url)
    {
        string h = ExtractHostLabel(url);
        if (h == "afdian.com" || h.EndsWith(".afdian.com", StringComparison.Ordinal) || h == "afdian.net" || h.EndsWith(".afdian.net", StringComparison.Ordinal))
            return "爱发电";
        if (h == "ko-fi.com" || h.EndsWith(".ko-fi.com", StringComparison.Ordinal)) return "Ko-fi";
        if (h == "gumroad.com" || h.EndsWith(".gumroad.com", StringComparison.Ordinal)) return "Gumroad";
        if (h == "booth.pm" || h.EndsWith(".booth.pm", StringComparison.Ordinal)) return "BOOTH";
        if (h == "patreon.com" || h.EndsWith(".patreon.com", StringComparison.Ordinal)) return "Patreon";
        return h;
    }

    private static (List<MarketplaceItem> Entries, bool Offline) ParseCatalog(string json)
    {
        var items = new List<MarketplaceItem>();
        bool offline = false;
        try
        {
            using var doc = JsonDocument.Parse(json);
            var root = doc.RootElement;
            if (root.TryGetProperty("offline", out var offProp) && offProp.ValueKind is JsonValueKind.True or JsonValueKind.False)
            {
                offline = offProp.GetBoolean();
            }
            if (root.TryGetProperty("entries", out var entriesEl) && entriesEl.ValueKind == JsonValueKind.Array)
            {
                foreach (var el in entriesEl.EnumerateArray())
                {
                    string slug = ReadStr(el, "slug");
                    string name = ReadStr(el, "name");
                    string pkgJson = ReadStr(el, "packageJson");
                    if (string.IsNullOrEmpty(slug) || string.IsNullOrEmpty(name) || string.IsNullOrEmpty(pkgJson))
                        continue;

                    var tags = ReadStrArray(el, "tags");
                    var presetIds = ReadStrArray(el, "presetIds");
                    var links = new List<SupportLinkItem>();
                    if (el.TryGetProperty("supportLinks", out var linksEl) && linksEl.ValueKind == JsonValueKind.Array)
                    {
                        foreach (var l in linksEl.EnumerateArray())
                        {
                            string lUrl = ReadStr(l, "url");
                            if (string.IsNullOrEmpty(lUrl)) continue;
                            links.Add(new SupportLinkItem(
                                ReadStr(l, "platform", "website"),
                                lUrl,
                                ReadOptStr(l, "label")));
                        }
                    }

                    items.Add(new MarketplaceItem(
                        slug,
                        name,
                        ReadOptStr(el, "nameZh"),
                        ReadStr(el, "description"),
                        ReadOptStr(el, "descriptionZh"),
                        ReadStr(el, "category", "community"),
                        tags,
                        ReadStr(el, "authorName", "Saier Artist"),
                        ReadStr(el, "license", "CC0-1.0"),
                        ReadU64(el, "downloads"),
                        ReadU64(el, "likes"),
                        ReadU64(el, "updatedAt"),
                        el.TryGetProperty("featured", out var f) && f.ValueKind == JsonValueKind.True,
                        ReadStr(el, "distribution", "free"),
                        ReadOptStr(el, "fullPackUrl"),
                        ReadOptStr(el, "fullPackLabel"),
                        [.. links],
                        presetIds,
                        pkgJson));
                }
            }
        }
        catch
        {
            offline = true;
        }
        return (items, offline);
    }

    private static string ReadStr(JsonElement el, string name, string fallback = "") =>
        el.TryGetProperty(name, out var prop) && prop.ValueKind == JsonValueKind.String
            ? prop.GetString() ?? fallback
            : fallback;

    private static string? ReadOptStr(JsonElement el, string name) =>
        el.TryGetProperty(name, out var prop) && prop.ValueKind == JsonValueKind.String
            ? prop.GetString()
            : null;

    private static ulong ReadU64(JsonElement el, string name) =>
        el.TryGetProperty(name, out var prop) && prop.ValueKind == JsonValueKind.Number && prop.TryGetUInt64(out ulong v)
            ? v
            : 0UL;

    private static string[] ReadStrArray(JsonElement el, string name)
    {
        if (!el.TryGetProperty(name, out var prop) || prop.ValueKind != JsonValueKind.Array)
            return [];
        var list = new List<string>();
        foreach (var item in prop.EnumerateArray())
        {
            if (item.ValueKind == JsonValueKind.String)
            {
                string? s = item.GetString();
                if (!string.IsNullOrEmpty(s)) list.Add(s);
            }
        }
        return [.. list];
    }
}
