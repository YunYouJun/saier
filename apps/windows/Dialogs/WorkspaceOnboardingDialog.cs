using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using SaierWin.Controls;
using SaierWin.Models;
using SaierWin.Services;
using Windows.UI;

namespace SaierWin.Dialogs;

/// <summary>
/// Fluent 2 initial workspace & appearance onboarding dialog.
/// Lets artists choose SAI2 Dual-Left / Classic 3-Column / Left-Handed / Minimal Focus
/// with live wireframe previews and select System-following / Light / Dark WinUI 3 appearance.
/// </summary>
internal static class WorkspaceOnboardingDialog
{
    private static readonly (string Id, string Title, string Subtitle, bool Badge)[] LayoutOptions =
    [
        ("sai2_dual_left", "SAI2 现代双左列", "最左导航/图层 · 内左色轮/工具/笔刷 · 右侧全画布", true),
        ("sai2_classic", "经典三栏工作台", "左色轮/内联工具/笔刷 · 中间画布 · 右导航/图层", false),
        ("left_handed", "左手画师镜像", "面板移至右侧 · 右侧执笔操作更顺手", false),
        ("minimal_focus", "极简专注画布", "隐藏两侧停靠栏 · 最大化纯净绘图区域", false),
    ];

    private static readonly (string Id, string Title, string Subtitle, string Glyph, StudioSemanticRole Role)[] ThemeOptions =
    [
        ("system", "跟随系统（推荐）", "自动同步 Windows 浅色/深色外观", "\uE770", StudioSemanticRole.Primary),
        ("light", "浅色中性灰", "低饱和银灰底板 · 贴近经典 SAI2", "\uE706", StudioSemanticRole.Amber),
        ("dark", "深色石墨灰", "低眩光石墨底板 · 适合暗光创作", "\uE708", StudioSemanticRole.Color),
    ];

    public static async Task ShowAsync(
        Window owner,
        XamlRoot xamlRoot,
        StudioSnapshot snap,
        StudioSession session,
        Func<bool> isSystemLight,
        Action<ContentDialog>? onOpenedForSmoke = null)
    {
        string selectedPreset = snap.WorkspaceLayout.Preset;
        string selectedThemeMode = string.IsNullOrEmpty(snap.ThemeMode) ? "system" : snap.ThemeMode;

        var layoutBorders = new Dictionary<string, Border>();
        var themeBorders = new Dictionary<string, Border>();
        var themeIconHosts = new Dictionary<string, ContentPresenter>();
        ContentPresenter? tipIconHost = null;
        var wireframeFrames = new Dictionary<string, Border>();
        Border? tipBanner = null;
        ContentDialog? dialog = null;

        bool EffectiveDark() => selectedThemeMode switch
        {
            "light" => false,
            "dark" => true,
            _ => !isSystemLight(),
        };

        var scroller = new ScrollViewer
        {
            MaxHeight = 500,
            VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
        };

        var root = new StackPanel
        {
            Spacing = 14,
            MinWidth = 560,
            MaxWidth = 620,
            Padding = new Thickness(0, 2, 4, 4),
        };

        root.Children.Add(new TextBlock
        {
            Text = "选择适合你习惯的初始工作区与外观。选择后会实时生效，之后随时可拖拽面板自由停靠或浮窗。",
            FontSize = 12,
            Opacity = 0.78,
            TextWrapping = TextWrapping.Wrap,
        });

        // Section 1: Workspace Layout Wireframe Cards (2x2)
        root.Children.Add(new TextBlock
        {
            Text = "1. 选择初始布局",
            FontSize = 13,
            FontWeight = FontWeights.SemiBold,
        });

        var layoutGrid = new Grid { ColumnSpacing = 10, RowSpacing = 10 };
        layoutGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        layoutGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        layoutGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        layoutGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });

        void RefreshSelectionVisuals()
        {
            bool isDark = EffectiveDark();
            var accent = LookupAccentBrush();
            var neutralBorder = LookupResourceBrush("StudioBorderBrush", isDark) ?? new SolidColorBrush(Color.FromArgb(40, 128, 128, 128));
            var cardBg = LookupResourceBrush("StudioCardBg", isDark);
            var wellBg = LookupResourceBrush("StudioWellBg", isDark);

            if (dialog is not null)
            {
                dialog.RequestedTheme = selectedThemeMode switch
                {
                    "light" => ElementTheme.Light,
                    "dark" => ElementTheme.Dark,
                    _ => ElementTheme.Default,
                };
            }

            foreach (var (id, border) in layoutBorders)
            {
                bool active = string.Equals(id, selectedPreset, StringComparison.OrdinalIgnoreCase);
                border.BorderBrush = active ? accent : neutralBorder;
                border.BorderThickness = new Thickness(active ? 2 : 1);
                if (cardBg is not null) border.Background = cardBg;
            }
            foreach (var (id, border) in themeBorders)
            {
                bool active = string.Equals(id, selectedThemeMode, StringComparison.OrdinalIgnoreCase);
                border.BorderBrush = active ? accent : neutralBorder;
                border.BorderThickness = new Thickness(active ? 2 : 1);
                if (cardBg is not null) border.Background = cardBg;
            }
            foreach (var opt in ThemeOptions)
            {
                if (themeIconHosts.TryGetValue(opt.Id, out var host))
                {
                    host.Content = StudioIcons.CreateFluentGlyphBadge(opt.Glyph, opt.Role, isDark, badgeSize: 22, fontSize: 11.5, cornerRadius: 5.5);
                }
            }
            if (tipIconHost is not null)
            {
                tipIconHost.Content = StudioIcons.CreateFluentGlyphBadge("\uE946", StudioSemanticRole.View, isDark, badgeSize: 22, fontSize: 11.5, cornerRadius: 5.5);
            }
            if (tipBanner is not null)
            {
                tipBanner.BorderBrush = neutralBorder;
                if (wellBg is not null) tipBanner.Background = wellBg;
            }
            var backdrop = LookupResourceBrush("StudioCanvasBackdrop", isDark);
            if (backdrop is not null)
            {
                foreach (var wf in wireframeFrames.Values)
                {
                    wf.Background = backdrop;
                }
            }
        }

        for (int i = 0; i < LayoutOptions.Length; i++)
        {
            var opt = LayoutOptions[i];
            var card = new Border
            {
                CornerRadius = new CornerRadius(8),
                Padding = new Thickness(10),
                BorderThickness = new Thickness(1),
                Background = LookupResourceBrush("StudioCardBg", EffectiveDark()),
            };

            var content = new StackPanel { Spacing = 8 };
            var wireframe = BuildWireframePreview(opt.Id, EffectiveDark());
            wireframeFrames[opt.Id] = wireframe;
            content.Children.Add(wireframe);

            var titleRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6 };
            titleRow.Children.Add(new TextBlock
            {
                Text = opt.Title,
                FontSize = 12.5,
                FontWeight = FontWeights.SemiBold,
                VerticalAlignment = VerticalAlignment.Center,
            });
            if (opt.Badge)
            {
                titleRow.Children.Add(new Border
                {
                    CornerRadius = new CornerRadius(4),
                    Padding = new Thickness(5, 1, 5, 1),
                    Background = LookupAccentBrush(),
                    Child = new TextBlock
                    {
                        Text = "推荐",
                        FontSize = 9.5,
                        Foreground = new SolidColorBrush(Color.FromArgb(255, 255, 255, 255)),
                    },
                });
            }
            content.Children.Add(titleRow);
            content.Children.Add(new TextBlock
            {
                Text = opt.Subtitle,
                FontSize = 11,
                Opacity = 0.68,
                TextWrapping = TextWrapping.Wrap,
            });

            var btn = new Button
            {
                Content = content,
                Padding = new Thickness(0),
                HorizontalAlignment = HorizontalAlignment.Stretch,
                HorizontalContentAlignment = HorizontalAlignment.Stretch,
                VerticalContentAlignment = VerticalAlignment.Stretch,
                Background = new SolidColorBrush(Color.FromArgb(0, 0, 0, 0)),
                BorderThickness = new Thickness(0),
            };
            card.Child = btn;

            string capturedId = opt.Id;
            btn.Click += (_, _) =>
            {
                selectedPreset = capturedId;
                session.SetWorkspacePreset(capturedId);
                RefreshSelectionVisuals();
            };

            layoutBorders[opt.Id] = card;
            Grid.SetColumn(card, i % 2);
            Grid.SetRow(card, i / 2);
            layoutGrid.Children.Add(card);
        }
        root.Children.Add(layoutGrid);

        // Section 2: Appearance Mode (default WinUI 3 follow system)
        root.Children.Add(new TextBlock
        {
            Text = "2. 选择外观主题（WinUI 3 中性色板）",
            FontSize = 13,
            FontWeight = FontWeights.SemiBold,
            Margin = new Thickness(0, 4, 0, 0),
        });

        var themeGrid = new Grid { ColumnSpacing = 8 };
        for (int i = 0; i < ThemeOptions.Length; i++)
        {
            themeGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            var opt = ThemeOptions[i];
            var card = new Border
            {
                CornerRadius = new CornerRadius(8),
                Padding = new Thickness(10, 8, 10, 8),
                BorderThickness = new Thickness(1),
                Background = LookupResourceBrush("StudioCardBg", EffectiveDark()),
            };

            var stack = new StackPanel { Spacing = 3 };
            var head = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, VerticalAlignment = VerticalAlignment.Center };
            var iconHost = new ContentPresenter { VerticalAlignment = VerticalAlignment.Center };
            themeIconHosts[opt.Id] = iconHost;
            head.Children.Add(iconHost);
            head.Children.Add(new TextBlock { Text = opt.Title, FontSize = 12, FontWeight = FontWeights.SemiBold, VerticalAlignment = VerticalAlignment.Center });
            stack.Children.Add(head);
            stack.Children.Add(new TextBlock { Text = opt.Subtitle, FontSize = 10.5, Opacity = 0.66, TextWrapping = TextWrapping.Wrap });

            var btn = new Button
            {
                Content = stack,
                Padding = new Thickness(0),
                HorizontalAlignment = HorizontalAlignment.Stretch,
                HorizontalContentAlignment = HorizontalAlignment.Stretch,
                Background = new SolidColorBrush(Color.FromArgb(0, 0, 0, 0)),
                BorderThickness = new Thickness(0),
            };
            card.Child = btn;

            string capturedMode = opt.Id;
            btn.Click += (_, _) =>
            {
                selectedThemeMode = capturedMode;
                session.SetThemeMode(capturedMode, isSystemLight());
                RefreshSelectionVisuals();
            };

            themeBorders[opt.Id] = card;
            Grid.SetColumn(card, i);
            themeGrid.Children.Add(card);
        }
        root.Children.Add(themeGrid);

        // Tip banner explaining free customization
        var tip = new Border
        {
            CornerRadius = new CornerRadius(6),
            Padding = new Thickness(10, 8, 10, 8),
            BorderThickness = new Thickness(1),
            BorderBrush = LookupResourceBrush("StudioBorderBrush", EffectiveDark()),
            Background = LookupResourceBrush("StudioWellBg", EffectiveDark()),
        };
        tipBanner = tip;
        var tipRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        tipIconHost = new ContentPresenter { VerticalAlignment = VerticalAlignment.Center };
        tipRow.Children.Add(tipIconHost);
        tipRow.Children.Add(new TextBlock
        {
            Text = "自定义提示：拖动面板标题栏可弹出为浮窗，或吸附到「最左列 / 内左列 / 右侧栏」；拖动分隔线可调列宽；完成后可在「窗口 → 自定义布局」保存。",
            FontSize = 11,
            Opacity = 0.76,
            TextWrapping = TextWrapping.Wrap,
            MaxWidth = 520,
        });
        tip.Child = tipRow;
        root.Children.Add(tip);

        RefreshSelectionVisuals();
        scroller.Content = root;

        dialog = new ContentDialog
        {
            XamlRoot = xamlRoot,
            Title = "欢迎使用 · 设置初始工作区与外观",
            Content = scroller,
            PrimaryButtonText = "开始绘画",
            SecondaryButtonText = "浏览最近画稿…",
            DefaultButton = ContentDialogButton.Primary,
            RequestedTheme = selectedThemeMode switch
            {
                "light" => ElementTheme.Light,
                "dark" => ElementTheme.Dark,
                _ => ElementTheme.Default,
            },
        };

        if (onOpenedForSmoke is not null)
        {
            dialog.Opened += (s, _) => onOpenedForSmoke(s);
        }

        var result = await dialog.ShowAsync();
        if (onOpenedForSmoke is not null)
        {
            return;
        }
        session.CompleteOnboarding();
        if (result == ContentDialogResult.Secondary)
        {
            await WelcomeHubDialog.ShowAsync(owner, xamlRoot, snap, session, isSystemLight);
        }
    }

    private static Border BuildWireframePreview(string presetId, bool isDark)
    {
        var backdrop = LookupResourceBrush("StudioCanvasBackdrop", isDark) ?? new SolidColorBrush(Color.FromArgb(255, 196, 198, 206));
        var panelBrush = LookupResourceBrush("StudioPanelBg", isDark) ?? new SolidColorBrush(Color.FromArgb(255, 240, 241, 244));
        var accent = LookupAccentBrush();
        var canvasPaper = new SolidColorBrush(Color.FromArgb(240, 255, 255, 255));

        var frame = new Border
        {
            Height = 68,
            CornerRadius = new CornerRadius(5),
            Background = backdrop,
            Padding = new Thickness(4),
        };

        var outer = new Grid { RowSpacing = 3 };
        outer.RowDefinitions.Add(new RowDefinition { Height = new GridLength(8) });
        outer.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });

        // Top quick bar representation
        var topBar = new Border { CornerRadius = new CornerRadius(2), Background = panelBrush, Opacity = presetId == "minimal_focus" ? 0.35 : 0.95 };
        outer.Children.Add(topBar);

        var body = new Grid { ColumnSpacing = 3 };
        Grid.SetRow(body, 1);

        if (presetId == "sai2_dual_left")
        {
            body.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(36) });
            body.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(46) });
            body.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });

            var col1 = BuildStackedBlocks(panelBrush, accent, true);
            var col2 = BuildStackedBlocks(panelBrush, accent, false);
            var canvas = new Border { CornerRadius = new CornerRadius(2), Background = canvasPaper, Margin = new Thickness(12, 4, 12, 4) };
            Grid.SetColumn(col1, 0);
            Grid.SetColumn(col2, 1);
            Grid.SetColumn(canvas, 2);
            body.Children.Add(col1);
            body.Children.Add(col2);
            body.Children.Add(canvas);
        }
        else if (presetId == "sai2_classic")
        {
            body.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(46) });
            body.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            body.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(44) });

            var left = BuildStackedBlocks(panelBrush, accent, false);
            var canvas = new Border { CornerRadius = new CornerRadius(2), Background = canvasPaper, Margin = new Thickness(8, 4, 8, 4) };
            var right = BuildStackedBlocks(panelBrush, accent, true);
            Grid.SetColumn(left, 0);
            Grid.SetColumn(canvas, 1);
            Grid.SetColumn(right, 2);
            body.Children.Add(left);
            body.Children.Add(canvas);
            body.Children.Add(right);
        }
        else if (presetId == "left_handed")
        {
            body.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(42) });
            body.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            body.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(42) });
            body.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(12) });

            var left = BuildStackedBlocks(panelBrush, accent, true);
            var canvas = new Border { CornerRadius = new CornerRadius(2), Background = canvasPaper, Margin = new Thickness(8, 4, 8, 4) };
            var right = BuildStackedBlocks(panelBrush, accent, false);
            var rail = new Border { CornerRadius = new CornerRadius(2), Background = panelBrush, Opacity = 0.85 };
            Grid.SetColumn(left, 0);
            Grid.SetColumn(canvas, 1);
            Grid.SetColumn(right, 2);
            Grid.SetColumn(rail, 3);
            body.Children.Add(left);
            body.Children.Add(canvas);
            body.Children.Add(right);
            body.Children.Add(rail);
        }
        else
        {
            var canvas = new Border { CornerRadius = new CornerRadius(2), Background = canvasPaper, Margin = new Thickness(18, 3, 18, 3) };
            body.Children.Add(canvas);
        }

        outer.Children.Add(body);
        frame.Child = outer;
        return frame;
    }

    private static Grid BuildStackedBlocks(Brush panelBrush, Brush accentBrush, bool navTop)
    {
        var g = new Grid { RowSpacing = 3 };
        g.RowDefinitions.Add(new RowDefinition { Height = new GridLength(navTop ? 0.36 : 0.44, GridUnitType.Star) });
        g.RowDefinitions.Add(new RowDefinition { Height = new GridLength(navTop ? 0.64 : 0.56, GridUnitType.Star) });

        var top = new Border
        {
            CornerRadius = new CornerRadius(2),
            Background = panelBrush,
            Child = navTop
                ? null
                : new Border { Width = 14, Height = 14, CornerRadius = new CornerRadius(7), Background = accentBrush, Opacity = 0.35, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center },
        };
        var bot = new Border { CornerRadius = new CornerRadius(2), Background = panelBrush };
        Grid.SetRow(bot, 1);
        g.Children.Add(top);
        g.Children.Add(bot);
        return g;
    }

    private static Brush LookupAccentBrush() =>
        Application.Current.Resources.TryGetValue("AccentFillColorDefaultBrush", out object? ab) && ab is Brush b
            ? b
            : new SolidColorBrush(Color.FromArgb(255, 37, 99, 235));

    private static Brush? LookupResourceBrush(string key, bool isDark)
    {
        string themeKey = isDark ? "Dark" : "Light";
        if (Application.Current.Resources.ThemeDictionaries.TryGetValue(themeKey, out object? tdObj)
            && tdObj is ResourceDictionary td
            && td.TryGetValue(key, out object? tb)
            && tb is Brush themeBrush)
        {
            return themeBrush;
        }
        return Application.Current.Resources.TryGetValue(key, out object? b) && b is Brush brush
            ? brush
            : null;
    }
}
