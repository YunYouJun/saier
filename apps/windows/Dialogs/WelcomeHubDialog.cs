using System.Diagnostics;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using SaierWin.Controls;
using SaierWin.Models;
using SaierWin.Services;

namespace SaierWin.Dialogs;

/// <summary>
/// Minimalist WinUI 3 Fluent 2 Welcome Hub: quick canvas presets, crash recovery,
/// searchable recent artworks, and one-click missing-file relocate / reveal actions.
/// </summary>
internal static class WelcomeHubDialog
{
    internal static bool MatchesRecentArtwork(RecentArtworkDto artwork, string query) =>
        query.Length == 0
        || artwork.Title.Contains(query, StringComparison.OrdinalIgnoreCase)
        || artwork.Path.Contains(query, StringComparison.OrdinalIgnoreCase);

    public static async Task ShowAsync(Window owner, XamlRoot xamlRoot, StudioSnapshot snapshot, StudioSession session, Func<bool>? isSystemLight = null)
    {
        ContentDialog? dialog = null;
        string themeMode = string.IsNullOrEmpty(snapshot.ThemeMode) ? "system" : snapshot.ThemeMode;
        bool isDark = themeMode == "system" && isSystemLight is not null ? !isSystemLight() : snapshot.DarkTheme;
        var root = new StackPanel { Spacing = 12, MinWidth = 480, MaxWidth = 590, HorizontalAlignment = HorizontalAlignment.Stretch };

        // Quick Start presets
        root.Children.Add(MakeSectionHeader("\uE710", StudioSemanticRole.Positive, "快速新建画布", isDark));
        var presets = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        foreach (var (label, w, h) in new[] { ("1024×1024", 1024u, 1024u), ("2048×2048", 2048u, 2048u), ("A4 竖版", 2480u, 3508u), ("2K 横版", 2560u, 1440u) })
        {
            var btn = new Button { Content = label, Padding = new Thickness(12, 6, 12, 6) };
            btn.Click += (_, _) =>
            {
                session.NewDocumentTab(w, h);
                dialog?.Hide();
            };
            presets.Children.Add(btn);
        }
        var templateBtn = new Button { Content = "制品模板…", Padding = new Thickness(12, 6, 12, 6) };
        templateBtn.Click += async (_, _) =>
        {
            dialog?.Hide();
            await NewCanvasTemplateDialog.ShowAsync(xamlRoot, session);
        };
        presets.Children.Add(templateBtn);
        root.Children.Add(presets);

        // Recovery items
        if (snapshot.RecoveryItems.Count > 0)
        {
            root.Children.Add(MakeSectionHeader("\uE7BA", StudioSemanticRole.Amber, "发现可恢复草稿", isDark));
            foreach (var item in snapshot.RecoveryItems)
            {
                var row = new Grid { ColumnSpacing = 8 };
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                var title = new TextBlock { Text = $"{item.Title} ({item.CanvasWidth}×{item.CanvasHeight})", VerticalAlignment = VerticalAlignment.Center };
                var restoreBtn = new Button { Content = "恢复" };
                restoreBtn.Click += (_, _) => { session.RestoreRecoveryItem(item.Id); dialog?.Hide(); };
                var dropBtn = new Button { Content = "丢弃" };
                bool dropArmed = false;
                dropBtn.Click += (_, _) =>
                {
                    if (!dropArmed)
                    {
                        dropArmed = true;
                        dropBtn.Content = "确认丢弃?";
                        return;
                    }
                    session.DiscardRecoveryItem(item.Id);
                    dialog?.Hide();
                };
                Grid.SetColumn(restoreBtn, 1);
                Grid.SetColumn(dropBtn, 2);
                row.Children.Add(title);
                row.Children.Add(restoreBtn);
                row.Children.Add(dropBtn);
                root.Children.Add(row);
            }
        }

        // Recent artworks header + actions
        var recentHeader = new Grid();
        recentHeader.Children.Add(MakeSectionHeader("\uE81C", StudioSemanticRole.Media, $"最近画稿 ({snapshot.RecentArtworks.Count})", isDark));
        var recentActions = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right, Spacing = 6 };
        if (snapshot.RecentArtworks.Any(r => !r.Exists))
        {
            var pruneBtn = new Button { Content = "清理失效", FontSize = 12 };
            pruneBtn.Click += (_, _) => { session.PruneMissingRecentArtworks(); dialog?.Hide(); };
            recentActions.Children.Add(pruneBtn);
        }
        if (snapshot.RecentArtworks.Any(r => !r.Pinned))
        {
            var clearBtn = new Button { Content = "清空未置顶", FontSize = 12 };
            clearBtn.Click += (_, _) => { session.ClearRecentArtworks(); dialog?.Hide(); };
            recentActions.Children.Add(clearBtn);
        }
        recentHeader.Children.Add(recentActions);
        root.Children.Add(recentHeader);

        var searchBox = new TextBox { PlaceholderText = "搜索画稿标题或路径…" };
        root.Children.Add(searchBox);

        var listPanel = new StackPanel { Spacing = 6 };
        var scroller = new ScrollViewer { Content = listPanel, MaxHeight = 260, VerticalScrollBarVisibility = ScrollBarVisibility.Auto };
        root.Children.Add(scroller);

        void PopulateList(string query)
        {
            listPanel.Children.Clear();
            string term = query.Trim();
            foreach (var r in snapshot.RecentArtworks)
            {
                if (!MatchesRecentArtwork(r, term)) continue;

                var card = new Border
                {
                    Padding = new Thickness(10, 8, 10, 8),
                    CornerRadius = new CornerRadius(6),
                    BorderThickness = new Thickness(1),
                    BorderBrush = (Microsoft.UI.Xaml.Media.Brush)Application.Current.Resources["StudioBorderBrush"],
                    Background = (Microsoft.UI.Xaml.Media.Brush)Application.Current.Resources["StudioCardBg"],
                };
                var grid = new Grid { ColumnSpacing = 8 };
                grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                var info = new StackPanel { Spacing = 2 };
                info.Children.Add(new TextBlock
                {
                    Text = r.Exists ? r.Title : $"{r.Title}（文件缺失）",
                    FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
                    FontSize = 12.5,
                    TextTrimming = TextTrimming.CharacterEllipsis,
                });
                info.Children.Add(new TextBlock
                {
                    Text = r.Path,
                    FontSize = 11,
                    Opacity = 0.62,
                    TextTrimming = TextTrimming.CharacterEllipsis,
                });
                grid.Children.Add(info);

                var btns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 4, VerticalAlignment = VerticalAlignment.Center };
                if (r.Exists)
                {
                    var openBtn = new Button { Content = "打开", FontSize = 12 };
                    openBtn.Click += (_, _) => { session.OpenExternalFile(r.Path); dialog?.Hide(); };
                    btns.Children.Add(openBtn);
                }
                else
                {
                    var relocateBtn = new Button { Content = "重新定位…", FontSize = 12 };
                    relocateBtn.Click += async (_, _) =>
                    {
                        string? picked = await FileDialogService.PickOpenFileAsync(owner, ".saier", ".psd", ".sai2", ".png");
                        if (picked is not null)
                        {
                            session.RelocateRecentArtwork(r.Path, picked);
                            dialog?.Hide();
                        }
                    };
                    btns.Children.Add(relocateBtn);
                }
                if (r.ParentExists)
                {
                    var dirBtn = new Button { Content = "目录", FontSize = 12 };
                    dirBtn.Click += (_, _) =>
                    {
                        try
                        {
                            string arg = r.Exists ? $"/select,\"{r.Path}\"" : $"\"{r.ParentDir}\"";
                            Process.Start(new ProcessStartInfo("explorer.exe", arg) { UseShellExecute = true });
                        }
                        catch { }
                    };
                    btns.Children.Add(dirBtn);
                }
                Grid.SetColumn(btns, 1);
                grid.Children.Add(btns);
                card.Child = grid;
                listPanel.Children.Add(card);
            }
            if (listPanel.Children.Count == 0)
            {
                listPanel.Children.Add(new TextBlock { Text = "暂无匹配的画稿记录", Opacity = 0.6, Margin = new Thickness(4, 12, 4, 12) });
            }
        }

        searchBox.TextChanged += (_, _) => PopulateList(searchBox.Text);
        PopulateList("");

        dialog = new ContentDialog
        {
            XamlRoot = xamlRoot,
            Title = "欢迎使用 · 云绘 Saier Studio",
            Content = root,
            PrimaryButtonText = "打开工程…",
            SecondaryButtonText = "布局与外观引导…",
            CloseButtonText = "继续当前画布",
        };
        dialog.Resources["ContentDialogMaxWidth"] = 660.0;
        var result = await dialog.ShowAsync();
        if (result == ContentDialogResult.Primary)
        {
            string? path = await FileDialogService.PickOpenFileAsync(owner, ".saier", ".psd", ".sai2", ".png", ".jpg", ".jpeg", ".webp", ".bmp");
            if (path is not null) session.OpenExternalFile(path);
        }
        else if (result == ContentDialogResult.Secondary && isSystemLight is not null)
        {
            await WorkspaceOnboardingDialog.ShowAsync(owner, xamlRoot, snapshot, session, isSystemLight);
        }
    }

    private static StackPanel MakeSectionHeader(string glyph, StudioSemanticRole role, string title, bool isDark)
    {
        var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, VerticalAlignment = VerticalAlignment.Center };
        row.Children.Add(StudioIcons.CreateFluentGlyphBadge(glyph, role, isDark, badgeSize: 22, fontSize: 11.5, cornerRadius: 5.5));
        row.Children.Add(new TextBlock { Text = title, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, FontSize = 13, VerticalAlignment = VerticalAlignment.Center });
        return row;
    }
}
