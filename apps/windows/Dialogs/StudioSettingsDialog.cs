using Microsoft.UI;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Microsoft.UI.Xaml.Shapes;
using SaierWin.Controls;
using SaierWin.Models;
using SaierWin.Services;
using Windows.Storage.Streams;
using Windows.UI;

namespace SaierWin.Dialogs;

/// <summary>
/// Modern Fluent 2 two-pane Studio Settings & Extensions dialog with colored category
/// badges, zero horizontal clipping, and live snapshot updates for downloads & components.
/// </summary>
internal static class StudioSettingsDialog
{
    private sealed record CategorySpec(
        string Id,
        string Title,
        string Subtitle,
        string? VectorIconKey,
        string? GlyphIcon,
        StudioSemanticRole Role);

    private static readonly CategorySpec[] Categories =
    [
        new(
            "input_layout",
            "压感与布局",
            "数位板压感、工作区预设、外观主题与图标风格",
            VectorIconKey: "pen",
            GlyphIcon: null,
            StudioSemanticRole.Primary),
        new(
            "color",
            "色彩管理",
            "文档色域、软打样配置与溢色预览",
            VectorIconKey: "color_wheel",
            GlyphIcon: null,
            StudioSemanticRole.Color),
        new(
            "ai",
            "AI 辅助",
            "AI 线稿清理、提供方与密钥配置",
            VectorIconKey: null,
            GlyphIcon: "\uE734",
            StudioSemanticRole.View),
        new(
            "blender",
            "Blender 桥接与远端节点",
            "本地 3D 桥接服务与 Linux 无头远端节点（saier-studio serve）",
            VectorIconKey: null,
            GlyphIcon: "\uE774",
            StudioSemanticRole.Orange),
        new(
            "plugins_updates",
            "插件与更新",
            "软件更新下载安装、.saierext 扩展与按需组件",
            VectorIconKey: null,
            GlyphIcon: "\uE895",
            StudioSemanticRole.Positive),
    ];

    public static async Task ShowAsync(
        Window owner,
        XamlRoot xamlRoot,
        StudioSnapshot snap,
        StudioSession session,
        WinUiPreferences remotePrefs,
        Func<bool>? isSystemLight = null,
        string initialSection = "input_layout",
        bool fluentColoredIcons = false,
        Action<bool>? onFluentColoredIconsChanged = null,
        bool overlayHollowDocks = true,
        Action<bool>? onOverlayHollowDocksChanged = null,
        Action<string?>? onInstallUpdate = null)
    {
        ContentDialog? dialog = null;
        bool openGuide = false;
        (PluginDto Plugin, PluginActionDto Action)? pendingPluginAction = null;
        bool isClosed = false;
        StudioSnapshot liveSnap = snap;
        bool currentFluentIcons = fluentColoredIcons;
        bool currentOverlayHollowDocks = overlayHollowDocks;
        string activeSection = Categories.Any(c => c.Id == initialSection) ? initialSection : Categories[0].Id;

        bool ResolveIsDark(StudioSnapshot s)
        {
            string mode = string.IsNullOrEmpty(s.ThemeMode) ? "system" : s.ThemeMode;
            return mode == "system" && isSystemLight is not null ? !isSystemLight() : s.DarkTheme;
        }

        bool lastRenderedDark = ResolveIsDark(liveSnap);

        var rootGrid = new Grid
        {
            Width = 716,
            Height = 470,
        };
        rootGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(178) });
        rootGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });

        // Left sidebar navigation
        var sidebarBorder = new Border
        {
            BorderBrush = LookupBrush("StudioDividerBrush"),
            BorderThickness = new Thickness(0, 0, 1, 0),
            Padding = new Thickness(0, 4, 10, 4),
        };
        var sidebarList = new StackPanel { Spacing = 4 };
        sidebarBorder.Child = sidebarList;
        Grid.SetColumn(sidebarBorder, 0);
        rootGrid.Children.Add(sidebarBorder);

        // Right content pane
        var rightGrid = new Grid();
        rightGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        rightGrid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        Grid.SetColumn(rightGrid, 1);
        rootGrid.Children.Add(rightGrid);

        var headerIconHost = new ContentPresenter
        {
            VerticalAlignment = VerticalAlignment.Center,
            HorizontalAlignment = HorizontalAlignment.Center,
        };
        var headerTitle = new TextBlock
        {
            FontSize = 16,
            FontWeight = FontWeights.SemiBold,
            VerticalAlignment = VerticalAlignment.Center,
        };
        var headerSubtitle = new TextBlock
        {
            FontSize = 11.5,
            Opacity = 0.68,
            TextWrapping = TextWrapping.Wrap,
        };
        var headerTextStack = new StackPanel { Spacing = 1, VerticalAlignment = VerticalAlignment.Center };
        headerTextStack.Children.Add(headerTitle);
        headerTextStack.Children.Add(headerSubtitle);

        var headerRow = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            Spacing = 10,
            VerticalAlignment = VerticalAlignment.Center,
        };
        headerRow.Children.Add(headerIconHost);
        headerRow.Children.Add(headerTextStack);

        var headerContainer = new Border
        {
            BorderBrush = LookupBrush("StudioDividerBrush"),
            BorderThickness = new Thickness(0, 0, 0, 1),
            Padding = new Thickness(16, 4, 12, 12),
            Child = headerRow,
        };
        Grid.SetRow(headerContainer, 0);
        rightGrid.Children.Add(headerContainer);

        var sectionHost = new Border();
        var contentScroll = new ScrollViewer
        {
            VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            VerticalScrollMode = ScrollMode.Auto,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
            HorizontalScrollMode = ScrollMode.Disabled,
            Padding = new Thickness(16, 12, 12, 12),
            Content = sectionHost,
        };
        Grid.SetRow(contentScroll, 1);
        rightGrid.Children.Add(contentScroll);

        // Build Tab 1: Input & Layout
        var inputPanel = new StackPanel { Spacing = 10 };
        string activeCurvePreset = DetectPressureCurvePreset(snap.PressureCurvePoints);
        inputPanel.Children.Add(MakeLabeledComboRow(
            "压感曲线预设",
            [
                ("linear", "线性 (linear)"),
                ("soft", "柔和 (soft)"),
                ("firm", "硬朗 (firm)"),
                ("fine_ink", "精细勾线 (fine_ink)"),
            ],
            activeCurvePreset,
            v => session.ApplyPressureCurvePreset(v),
            emptyPlaceholder: "自定义曲线"));
        inputPanel.Children.Add(MakeLabeledComboRow(
            "快捷键预设",
            [
                ("sai2", "SAI2"),
                ("saier", "云绘默认 (Saier)"),
                ("csp", "Clip Studio Paint"),
                ("photoshop", "Photoshop"),
            ],
            snap.KeymapPreset,
            v => session.SetKeymapPreset(v)));
        inputPanel.Children.Add(MakeLabeledComboRow(
            "数位板后端",
            [
                ("auto", "自动检测"),
                ("windows_ink", "Windows Ink"),
                ("wintab", "Wintab"),
            ],
            snap.StylusBackend,
            v => session.SetStylusBackend(v)));
        inputPanel.Children.Add(MakeLabeledComboRow(
            "工作区布局",
            [
                ("sai2_dual_left", "SAI2 现代双左列"),
                ("sai2_classic", "SAI2 经典三栏"),
                ("csp_dual_left", "CSP 左双栏"),
                ("left_handed", "左手画师镜像"),
                ("minimal_focus", "极简专注画布"),
            ],
            snap.WorkspaceLayout.Preset,
            v => session.SetWorkspacePreset(v)));
        if (snap.WorkspaceLayout.CustomWorkspaces.Count > 0)
        {
            inputPanel.Children.Add(MakeComboRow(
                "自定义布局",
                [.. snap.WorkspaceLayout.CustomWorkspaces],
                snap.WorkspaceLayout.ActiveCustomWorkspace ?? "",
                v => session.ApplyCustomWorkspace(v)));
        }

        var railRow = new Grid { ColumnSpacing = 16, Margin = new Thickness(0, 2, 0, 2) };
        railRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        railRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        var showRailSw = new ToggleSwitch
        {
            Header = "显示独立工具条",
            OnContent = "显示",
            OffContent = "隐藏",
            IsOn = snap.WorkspaceLayout.ShowToolStrip,
        };
        var railRightSw = new ToggleSwitch
        {
            Header = "独立工具条靠右",
            OnContent = "右侧",
            OffContent = "左侧",
            IsOn = string.Equals(snap.WorkspaceLayout.ToolStripSide, "right", StringComparison.OrdinalIgnoreCase),
        };
        showRailSw.Toggled += (_, _) => session.SetShowToolStrip(showRailSw.IsOn);
        railRightSw.Toggled += (_, _) => session.SetToolStripSide(railRightSw.IsOn ? "right" : "left");
        Grid.SetColumn(showRailSw, 0);
        Grid.SetColumn(railRightSw, 1);
        railRow.Children.Add(showRailSw);
        railRow.Children.Add(railRightSw);
        inputPanel.Children.Add(railRow);

        var saveCustomRow = new Grid { ColumnSpacing = 8 };
        saveCustomRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        saveCustomRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var customNameBox = new TextBox
        {
            PlaceholderText = "输入名称保存当前布局…",
            Text = snap.WorkspaceLayout.ActiveCustomWorkspace ?? "",
        };
        var saveCustomBtn = new Button { Content = "保存自定义布局" };
        saveCustomBtn.Click += (_, _) =>
        {
            string trimmed = customNameBox.Text.Trim();
            if (trimmed.Length > 0)
            {
                session.SaveCustomWorkspace(trimmed);
            }
        };
        Grid.SetColumn(saveCustomBtn, 1);
        saveCustomRow.Children.Add(customNameBox);
        saveCustomRow.Children.Add(saveCustomBtn);
        inputPanel.Children.Add(saveCustomRow);

        if (isSystemLight is not null)
        {
            inputPanel.Children.Add(MakeLabeledComboRow(
                "外观主题",
                [
                    ("system", "跟随系统"),
                    ("light", "浅色中性灰"),
                    ("dark", "深色石墨灰"),
                ],
                string.IsNullOrEmpty(snap.ThemeMode) ? "system" : snap.ThemeMode,
                v => session.SetThemeMode(v, isSystemLight())));
        }

        if (onFluentColoredIconsChanged is not null)
        {
            inputPanel.Children.Add(MakeLabeledComboRow(
                "界面图标风格",
                [
                    ("neutral", "中性专业（推荐，减少色彩干扰）"),
                    ("fluent_color", "Fluent 彩色（面板与工具彩色图标）"),
                ],
                currentFluentIcons ? "fluent_color" : "neutral",
                v =>
                {
                    currentFluentIcons = v == "fluent_color";
                    onFluentColoredIconsChanged(currentFluentIcons);
                }));
        }

        if (onOverlayHollowDocksChanged is not null)
        {
            inputPanel.Children.Add(MakeLabeledComboRow(
                "停靠面板形态",
                [
                    ("overlay_hollow", "悬浮镂空（推荐，面板底部透出画布）"),
                    ("classic_solid", "经典实体分栏（通底固定侧栏）"),
                ],
                currentOverlayHollowDocks ? "overlay_hollow" : "classic_solid",
                v =>
                {
                    currentOverlayHollowDocks = v == "overlay_hollow";
                    onOverlayHollowDocksChanged(currentOverlayHollowDocks);
                }));
        }

        var brushActionGrid = new Grid
        {
            ColumnSpacing = 8,
            RowSpacing = 8,
            Margin = new Thickness(0, 6, 0, 0),
        };
        brushActionGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        brushActionGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        brushActionGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        brushActionGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });

        var impBtn = new Button { Content = "导入笔刷包…", HorizontalAlignment = HorizontalAlignment.Stretch };
        impBtn.Click += async (_, _) =>
        {
            string? path = await FileDialogService.PickOpenFileAsync(owner, ".saierbrushes", ".abr", ".json");
            if (path is not null) session.ImportBrushPackageFromPath(path);
        };
        var expBtn = new Button { Content = "导出笔刷包…", HorizontalAlignment = HorizontalAlignment.Stretch };
        expBtn.Click += async (_, _) =>
        {
            string? path = await FileDialogService.PickSaveFileAsync(owner, "brushes", "Saier Brush Pack", ".saierbrushes");
            if (path is not null) session.ExportBrushPackageToPath(path);
        };
        var resetWs = new Button { Content = "重置工作区", HorizontalAlignment = HorizontalAlignment.Stretch };
        resetWs.Click += (_, _) => session.ResetWorkspaceLayout();

        Grid.SetRow(impBtn, 0);
        Grid.SetColumn(impBtn, 0);
        Grid.SetRow(expBtn, 0);
        Grid.SetColumn(expBtn, 1);
        Grid.SetRow(resetWs, 1);
        Grid.SetColumn(resetWs, 0);
        brushActionGrid.Children.Add(impBtn);
        brushActionGrid.Children.Add(expBtn);
        brushActionGrid.Children.Add(resetWs);

        if (isSystemLight is not null)
        {
            var guideBtn = new Button { Content = "初始布局引导…", HorizontalAlignment = HorizontalAlignment.Stretch };
            guideBtn.Click += (_, _) =>
            {
                openGuide = true;
                dialog?.Hide();
            };
            Grid.SetRow(guideBtn, 1);
            Grid.SetColumn(guideBtn, 1);
            brushActionGrid.Children.Add(guideBtn);
        }
        else
        {
            Grid.SetColumnSpan(resetWs, 2);
        }
        inputPanel.Children.Add(brushActionGrid);

        // Build Tab 2: Color Management
        var colorPanel = new StackPanel { Spacing = 10 };
        colorPanel.Children.Add(MakeLabeledComboRow(
            "文档色域",
            [
                ("srgb", "sRGB"),
                ("display_p3", "Display P3"),
                ("adobe_rgb", "Adobe RGB"),
            ],
            snap.DocumentGamut,
            v => session.SetDocumentColorGamut(v, convertPixels: false)));
        colorPanel.Children.Add(MakeLabeledComboRow(
            "软打样配置",
            [
                ("off", "关闭"),
                ("japan_color_2001", "Japan Color 2001"),
                ("fogra39", "FOGRA39"),
                ("swop_v2", "SWOP v2"),
                ("uncoated_newsprint", "新闻纸 (Uncoated)"),
            ],
            snap.SoftProofProfile,
            v => session.SetSoftProofProfile(v)));
        colorPanel.Children.Add(MakeLabeledComboRow(
            "渲染意图",
            [
                ("perceptual", "感知 (Perceptual)"),
                ("relative_colorimetric", "相对色度 (Relative)"),
            ],
            snap.SoftProofRenderingIntent,
            v => session.SetProofRenderingIntent(v)));
        var proofSw = new ToggleSwitch { Header = "启用软打样", IsOn = snap.SoftProofProfile != "off" };
        proofSw.Toggled += (_, _) => session.ToggleSoftProof();
        var gamutSw = new ToggleSwitch { Header = "溢色警告", IsOn = snap.SoftProofGamutWarning };
        gamutSw.Toggled += (_, _) => session.ToggleGamutWarning();
        var paperSw = new ToggleSwitch { Header = "模拟纸白", IsOn = snap.SoftProofSimulatePaperWhite };
        paperSw.Toggled += (_, _) => session.ToggleSimulatePaperWhite();
        colorPanel.Children.Add(proofSw);
        colorPanel.Children.Add(gamutSw);
        colorPanel.Children.Add(paperSw);

        // Build Tab 3: AI Lineart Cleanup
        var aiPanel = new StackPanel { Spacing = 10 };
        var aiSw = new ToggleSwitch { Header = "启用 AI 线稿辅助", IsOn = snap.AiAssistEnabled };
        aiSw.Toggled += (_, _) => session.SetAiAssistEnabled(aiSw.IsOn);
        aiPanel.Children.Add(aiSw);
        aiPanel.Children.Add(MakeLabeledComboRow(
            "AI 提供方",
            [
                ("gemini", "Gemini"),
                ("codex", "Codex"),
            ],
            snap.AiProvider,
            v => session.SetAiCleanupProvider(v)));
        aiPanel.Children.Add(MakeLabeledComboRow(
            "线稿风格",
            [
                ("cel_closed", "赛璐璐闭合线稿"),
                ("sketch_pencil", "铅笔草稿质感"),
                ("manga_dynamic", "漫画张力勾线"),
                ("keep_hand_drawn", "保留手绘笔触"),
            ],
            snap.AiLineStyle,
            v => session.SetAiLineStyle(v)));
        var keyBox = new PasswordBox
        {
            Header = $"Gemini API Key（当前来源：{snap.AiGeminiKeySource}）",
            PlaceholderText = "输入新密钥后点击保存",
        };
        aiPanel.Children.Add(keyBox);
        var keyBtns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        var saveKey = new Button { Content = "保存密钥" };
        saveKey.Click += (_, _) =>
        {
            if (!string.IsNullOrWhiteSpace(keyBox.Password)) session.SaveGeminiApiKey(keyBox.Password.Trim());
        };
        var delKey = new Button { Content = "删除密钥" };
        delKey.Click += (_, _) => session.DeleteGeminiApiKey();
        var vecBtn = new Button { Content = "当前层矢量化" };
        vecBtn.Click += (_, _) => session.VectorizeActiveLayer();
        keyBtns.Children.Add(saveKey);
        keyBtns.Children.Add(delKey);
        keyBtns.Children.Add(vecBtn);
        aiPanel.Children.Add(keyBtns);

        // Build Tab 4: Blender 3D Bridge (live dynamic status + controls)
        var blenderPanel = new StackPanel { Spacing = 10 };
        var blenderDynamicHost = new StackPanel { Spacing = 10 };
        blenderPanel.Children.Add(blenderDynamicHost);
        var bLayerBtns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Margin = new Thickness(0, 4, 0, 0) };
        var splitBtn = new Button { Content = "按深度分层" };
        splitBtn.Click += (_, _) => session.SplitBlenderByDepth();
        var freezeBtn = new Button { Content = "冻结 3D 层" };
        freezeBtn.Click += (_, _) => session.FreezeBlenderLayers();
        var clearBtn = new Button { Content = "清空 3D 层" };
        clearBtn.Click += (_, _) => session.ClearBlenderLayers();
        bLayerBtns.Children.Add(splitBtn);
        bLayerBtns.Children.Add(freezeBtn);
        bLayerBtns.Children.Add(clearBtn);
        blenderPanel.Children.Add(bLayerBtns);

        // Linux Headless remote worker node card (saier-studio serve)
        var remoteCard = CreateCardBorder();
        var remoteStack = new StackPanel { Spacing = 8 };
        remoteStack.Children.Add(new TextBlock
        {
            Text = "Linux 无头远端节点（saier-studio serve）",
            FontWeight = FontWeights.SemiBold,
            FontSize = 12.5,
        });
        remoteStack.Children.Add(new TextBlock
        {
            Text = "推荐经 SSH 隧道连接：ssh -L 47393:127.0.0.1:47393 user@linux-host（绘画保持本地 DX12 零延迟）",
            Opacity = 0.72,
            FontSize = 11.5,
            TextWrapping = TextWrapping.Wrap,
        });
        var remoteUrlBox = new TextBox
        {
            Header = "节点地址",
            Text = string.IsNullOrWhiteSpace(remotePrefs.RemoteHeadlessUrl) ? "http://127.0.0.1:47393" : remotePrefs.RemoteHeadlessUrl,
            PlaceholderText = "http://127.0.0.1:47393",
        };
        var remoteTokenBox = new PasswordBox
        {
            Header = "Bearer 令牌（回环地址可选，不落盘）",
            Password = Environment.GetEnvironmentVariable("SAIER_REMOTE_TOKEN") ?? "",
        };
        var remoteStatusText = new TextBlock
        {
            Text = "未连接",
            Opacity = 0.76,
            FontSize = 11.5,
            TextWrapping = TextWrapping.Wrap,
        };
        var remotePreviewImage = new Image
        {
            MaxHeight = 140,
            Stretch = Stretch.Uniform,
            Visibility = Visibility.Collapsed,
        };
        var remoteBtns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        var remoteConnectBtn = new Button { Content = "连接 / 刷新" };
        var remotePushBtn = new Button { Content = "推送当前画布" };
        var remotePullBtn = new Button { Content = "拉取到新标签页" };
        var remoteAcceptBtn = new Button { Content = "采纳 Proposal" };
        var remoteDiscardBtn = new Button { Content = "丢弃 Proposal" };
        remoteBtns.Children.Add(remoteConnectBtn);
        remoteBtns.Children.Add(remotePushBtn);
        remoteBtns.Children.Add(remotePullBtn);
        var reviewBtns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Visibility = Visibility.Collapsed };
        reviewBtns.Children.Add(remoteAcceptBtn);
        reviewBtns.Children.Add(remoteDiscardBtn);
        RemoteProposalReview? displayedProposal = null;
        Control[] remoteControls = [remoteUrlBox, remoteTokenBox, remoteConnectBtn, remotePushBtn, remotePullBtn, remoteAcceptBtn, remoteDiscardBtn];

        void ClearRemotePreview()
        {
            displayedProposal = null;
            reviewBtns.Visibility = Visibility.Collapsed;
            remotePreviewImage.Source = null;
            remotePreviewImage.Visibility = Visibility.Collapsed;
            remoteStatusText.Text = "未连接";
        }

        remoteUrlBox.TextChanged += (_, _) => ClearRemotePreview();
        remoteTokenBox.PasswordChanged += (_, _) => ClearRemotePreview();

        async Task RunRemoteAsync(string label, Func<string, string, Task> operation)
        {
            if (isClosed || !remoteConnectBtn.IsEnabled) return;
            string url = remoteUrlBox.Text.Trim();
            if (url.Length == 0) url = "http://127.0.0.1:47393";
            foreach (var control in remoteControls) control.IsEnabled = false;
            remoteStatusText.Text = $"正在{label}…";
            try
            {
                await operation(url, remoteTokenBox.Password);
            }
            catch (Exception ex)
            {
                if (!isClosed) remoteStatusText.Text = $"{label}失败：{ex.Message}";
            }
            finally
            {
                if (!isClosed)
                {
                    foreach (var control in remoteControls) control.IsEnabled = true;
                }
            }
        }

        async Task RefreshRemoteAsync(string url, string token)
        {
            if (isClosed) return;
            ClearRemotePreview();
            remoteStatusText.Text = "正在刷新预览…";
            remotePrefs.RemoteHeadlessUrl = url;
            remotePrefs.Save();
            var st = await RemoteHeadlessClient.GetStatusAsync(url, token);
            if (isClosed) return;
            var (png, review) = await RemoteHeadlessClient.GetPreviewPngAsync(url, token, st);
            if (isClosed) return;
            using var stream = new InMemoryRandomAccessStream();
            using (var writer = new DataWriter(stream))
            {
                writer.WriteBytes(png);
                await writer.StoreAsync();
                writer.DetachStream();
            }
            stream.Seek(0);
            var bmp = new BitmapImage();
            await bmp.SetSourceAsync(stream);
            if (isClosed) return;
            remotePreviewImage.Source = bmp;
            remotePreviewImage.Visibility = Visibility.Visible;
            remoteStatusText.Text = $"已连接 {st.Os}/{st.Arch} · {st.GpuBackend} ({st.GpuAdapter}) · {st.CanvasWidth}×{st.CanvasHeight} · {st.LayerCount}L · rev {st.Revision} · {st.TrajectoryStrokeCount} strokes";
            if (review is not null)
            {
                displayedProposal = review;
                remoteStatusText.Text += $" · {review.ProposalId}";
                reviewBtns.Visibility = Visibility.Visible;
            }
        }

        remoteConnectBtn.Click += async (_, _) => await RunRemoteAsync("连接", RefreshRemoteAsync);
        remotePushBtn.Click += async (_, _) => await RunRemoteAsync("推送", async (url, token) =>
        {
            string? stagingDir = null;
            try
            {
                var exported = session.ExportCloudSnapshot(includeTimelapse: false);
                if (exported is null || !exported.Ok || string.IsNullOrEmpty(exported.StagingPath))
                {
                    remoteStatusText.Text = $"导出当前画布失败：{exported?.Error ?? "unknown"}";
                    return;
                }
                stagingDir = exported.StagingDir;
                byte[] bytes = await File.ReadAllBytesAsync(exported.StagingPath);
                if (isClosed) return;
                ClearRemotePreview();
                remoteStatusText.Text = "正在推送当前画布…";
                await RemoteHeadlessClient.UploadProjectAsync(url, token, bytes);
                await RefreshRemoteAsync(url, token);
            }
            finally
            {
                if (!string.IsNullOrEmpty(stagingDir))
                {
                    try { Directory.Delete(stagingDir, recursive: true); } catch { }
                }
            }
        });
        remotePullBtn.Click += async (_, _) => await RunRemoteAsync("拉取", async (url, token) =>
        {
            byte[] bytes = await RemoteHeadlessClient.DownloadProjectAsync(url, token);
            if (isClosed) return;
            string tempFile = System.IO.Path.Combine(System.IO.Path.GetTempPath(), $"saier-remote-{Guid.NewGuid():N}.saier");
            try
            {
                await File.WriteAllBytesAsync(tempFile, bytes);
                if (isClosed) return;
                bool ok = session.OpenProjectSnapshotInNewTab(tempFile, "远端无头工程.saier");
                remoteStatusText.Text = ok ? "已拉取远端工程到新标签页" : "打开远端工程失败";
            }
            finally
            {
                try { File.Delete(tempFile); } catch { }
            }
        });

        async Task ReviewProposalAsync(bool accept)
        {
            if (displayedProposal is not { } review) return;
            ClearRemotePreview();
            await RunRemoteAsync(accept ? "采纳 Proposal" : "丢弃 Proposal", async (url, token) =>
            {
                await RemoteHeadlessClient.ReviewProposalAsync(url, token, review, accept);
                await RefreshRemoteAsync(url, token);
            });
        }
        remoteAcceptBtn.Click += async (_, _) => await ReviewProposalAsync(accept: true);
        remoteDiscardBtn.Click += async (_, _) => await ReviewProposalAsync(accept: false);

        remoteStack.Children.Add(remoteUrlBox);
        remoteStack.Children.Add(remoteTokenBox);
        remoteStack.Children.Add(remoteBtns);
        remoteStack.Children.Add(remoteStatusText);
        remoteStack.Children.Add(remotePreviewImage);
        remoteStack.Children.Add(reviewBtns);
        remoteCard.Child = remoteStack;
        blenderPanel.Children.Add(remoteCard);

        string lastBlenderSig = "";
        void RefreshBlenderDynamic(StudioSnapshot cur, bool force = false)
        {
            var bb = cur.BlenderBridge;
            string sig = $"{bb.Running}|{bb.Port}|{bb.SyncCount}|{bb.BlenderDetected}|{bb.BlenderVersion}|{bb.ExtensionInstalled}|{bb.InstallInProgress}";
            if (!force && sig == lastBlenderSig) return;
            lastBlenderSig = sig;
            blenderDynamicHost.Children.Clear();

            var card = CreateCardBorder();
            var cardStack = new StackPanel { Spacing = 6 };
            cardStack.Children.Add(new TextBlock
            {
                Text = $"桥接服务：{(bb.Running ? $"运行中 (:{bb.Port})" : "未启动")}  ·  同步次数：{bb.SyncCount}",
                FontWeight = FontWeights.SemiBold,
                FontSize = 12.5,
            });
            cardStack.Children.Add(new TextBlock
            {
                Text = $"Blender：{(bb.BlenderDetected ? bb.BlenderVersion ?? "已检测" : "未检测到")}  ·  插件：{(bb.ExtensionInstalled ? "已安装" : "未安装")}",
                Opacity = 0.74,
                FontSize = 12,
                TextWrapping = TextWrapping.Wrap,
            });
            if (bb.InstallInProgress)
            {
                var installRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Margin = new Thickness(0, 4, 0, 0) };
                installRow.Children.Add(new ProgressBar { Width = 160, IsIndeterminate = true, VerticalAlignment = VerticalAlignment.Center });
                installRow.Children.Add(new TextBlock { Text = "正在后台下载安装 Blender LTS…", FontSize = 11.5, Opacity = 0.8, VerticalAlignment = VerticalAlignment.Center });
                cardStack.Children.Add(installRow);
            }
            else
            {
                var bBtns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Margin = new Thickness(0, 4, 0, 0) };
                var srvBtn = new Button { Content = bb.Running ? "停止服务" : "启动桥接服务" };
                srvBtn.Click += (_, _) => session.ToggleBridgeServer();
                var detBtn = new Button { Content = "重新检测" };
                detBtn.Click += (_, _) => session.RefreshBlenderDetection();
                bBtns.Children.Add(srvBtn);
                bBtns.Children.Add(detBtn);
                if (!bb.BlenderDetected)
                {
                    var installBtn = new Button { Content = "一键下载安装 Blender LTS" };
                    if (Application.Current.Resources.TryGetValue("AccentButtonStyle", out object? accentStyleObj) && accentStyleObj is Style accentStyle)
                        installBtn.Style = accentStyle;
                    installBtn.Click += (_, _) => session.InstallBlenderOnDemand();
                    bBtns.Children.Add(installBtn);
                }
                else
                {
                    var launchBtn = new Button { Content = "启动 Blender" };
                    launchBtn.Click += (_, _) => session.LaunchBlenderWithBridge();
                    var extBtn = new Button { Content = bb.ExtensionInstalled ? "更新桥接插件" : "安装桥接插件" };
                    extBtn.Click += (_, _) => session.InstallBlenderBridgeExtension();
                    bBtns.Children.Add(launchBtn);
                    bBtns.Children.Add(extBtn);
                }
                cardStack.Children.Add(bBtns);
            }
            card.Child = cardStack;
            blenderDynamicHost.Children.Add(card);
        }

        // Build Tab 5: Plugins & Updates
        var puPanel = new StackPanel { Spacing = 12 };

        var updateCardHost = new Border();
        var updateDynamicStack = new StackPanel { Spacing = 8 };
        var updateCardOuter = CreateCardBorder();
        var updateCardBody = new StackPanel { Spacing = 8 };
        updateCardBody.Children.Add(updateDynamicStack);

        bool suppressAutoCheck = false;
        var autoCheckSw = new ToggleSwitch
        {
            Header = "启动时自动检查更新",
            OnContent = "开启",
            OffContent = "关闭",
            IsOn = snap.Update.AutoCheckUpdates,
        };
        autoCheckSw.Toggled += (_, _) =>
        {
            if (!suppressAutoCheck) session.SetAutoCheckUpdates(autoCheckSw.IsOn);
        };
        updateCardBody.Children.Add(autoCheckSw);
        updateCardOuter.Child = updateCardBody;
        updateCardHost.Child = updateCardOuter;
        puPanel.Children.Add(updateCardHost);

        var pluginsHeaderRow = new Grid { Margin = new Thickness(0, 2, 0, 0) };
        pluginsHeaderRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        pluginsHeaderRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var pluginsTitleText = new TextBlock
        {
            Text = $"已加载插件 ({snap.Plugins.Count})",
            FontWeight = FontWeights.SemiBold,
            FontSize = 13,
            VerticalAlignment = VerticalAlignment.Center,
        };
        pluginsHeaderRow.Children.Add(pluginsTitleText);
        puPanel.Children.Add(pluginsHeaderRow);

        var pActionGrid = new Grid { ColumnSpacing = 8, RowSpacing = 8 };
        pActionGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        pActionGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        pActionGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        pActionGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });

        var pInstall = new Button { Content = "安装 .saierext…", HorizontalAlignment = HorizontalAlignment.Stretch };
        pInstall.Click += async (_, _) =>
        {
            string? path = await FileDialogService.PickOpenFileAsync(owner, [".saierext", ".json", ".zip"]);
            if (path is not null) session.InstallPlugin(path);
        };
        var pReload = new Button { Content = "重载插件", HorizontalAlignment = HorizontalAlignment.Stretch };
        pReload.Click += (_, _) => session.ReloadPlugins();
        var pDir = new Button { Content = "打开插件目录", HorizontalAlignment = HorizontalAlignment.Stretch };
        pDir.Click += (_, _) => session.RevealPluginsDir();
        var pStarter = new Button { Content = "导出模板…", HorizontalAlignment = HorizontalAlignment.Stretch };
        pStarter.Click += async (_, _) =>
        {
            string? path = await FileDialogService.PickSaveFileAsync(owner, "starter-pack", "Saier Extension", ".saierext");
            if (path is not null) session.ExportStarterPlugin(path);
        };
        Grid.SetRow(pInstall, 0); Grid.SetColumn(pInstall, 0);
        Grid.SetRow(pReload, 0); Grid.SetColumn(pReload, 1);
        Grid.SetRow(pDir, 1); Grid.SetColumn(pDir, 0);
        Grid.SetRow(pStarter, 1); Grid.SetColumn(pStarter, 1);
        pActionGrid.Children.Add(pInstall);
        pActionGrid.Children.Add(pReload);
        pActionGrid.Children.Add(pDir);
        pActionGrid.Children.Add(pStarter);
        puPanel.Children.Add(pActionGrid);

        var pluginsDynamicHost = new StackPanel { Spacing = 8 };
        puPanel.Children.Add(pluginsDynamicHost);

        var componentsDynamicHost = new StackPanel { Spacing = 8, Margin = new Thickness(0, 4, 0, 0) };
        puPanel.Children.Add(componentsDynamicHost);

        string lastUpdateSig = "";
        void RefreshUpdateCard(StudioSnapshot cur, bool force = false)
        {
            var u = cur.Update;
            string sig = $"{u.CurrentVersion}|{u.Status}|{u.LatestVersion}|{u.AssetName}|{u.AssetSizeLabel}|{u.DownloadedBytes}|{u.DownloadTotalBytes}|{u.InstallerPath}|{u.ReleaseUrl}|{u.Error}|{u.AutoCheckUpdates}";
            if (!force && sig == lastUpdateSig) return;
            lastUpdateSig = sig;

            if (autoCheckSw.IsOn != u.AutoCheckUpdates)
            {
                suppressAutoCheck = true;
                autoCheckSw.IsOn = u.AutoCheckUpdates;
                suppressAutoCheck = false;
            }

            updateDynamicStack.Children.Clear();

            var topLine = new Grid { ColumnSpacing = 8 };
            topLine.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            topLine.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            string statusLabel = u.Status switch
            {
                "checking" => "正在检查更新…",
                "up_to_date" => "已是最新版本",
                "available" => "发现新版本",
                "downloading" => "正在下载更新…",
                "verifying" => "正在校验 SHA-256 完整性…",
                "ready_to_install" => "已下载就绪，可安装",
                "download_failed" => "下载失败",
                "failed" => "检查失败",
                _ => "就绪",
            };

            var verInfoStack = new StackPanel { Spacing = 2 };
            verInfoStack.Children.Add(new TextBlock
            {
                Text = $"当前版本：v{u.CurrentVersion.TrimStart('v')}",
                FontWeight = FontWeights.SemiBold,
                FontSize = 13,
            });
            string detail = !string.IsNullOrWhiteSpace(u.LatestVersion) && u.Status is "available" or "downloading" or "verifying" or "ready_to_install" or "download_failed"
                ? $"最新 v{u.LatestVersion.TrimStart('v')}{(!string.IsNullOrWhiteSpace(u.AssetSizeLabel) ? $" · {u.AssetSizeLabel}" : "")} · {statusLabel}"
                : statusLabel;
            verInfoStack.Children.Add(new TextBlock
            {
                Text = detail,
                Opacity = 0.78,
                FontSize = 12,
                TextWrapping = TextWrapping.Wrap,
            });
            topLine.Children.Add(verInfoStack);

            bool isDark = ResolveIsDark(cur);
            StudioSemanticRole badgeRole = u.Status switch
            {
                "available" or "ready_to_install" => StudioSemanticRole.Positive,
                "downloading" or "verifying" or "checking" => StudioSemanticRole.Primary,
                "failed" or "download_failed" => StudioSemanticRole.Danger,
                _ => StudioSemanticRole.Neutral,
            };
            Color badgeColor = StudioSemanticPalette.GetAccent(badgeRole, isDark);
            var statusPill = new Border
            {
                CornerRadius = new CornerRadius(10),
                Padding = new Thickness(8, 2, 8, 2),
                VerticalAlignment = VerticalAlignment.Top,
                Background = new SolidColorBrush(Color.FromArgb(isDark ? (byte)42 : (byte)26, badgeColor.R, badgeColor.G, badgeColor.B)),
                BorderBrush = new SolidColorBrush(Color.FromArgb(isDark ? (byte)80 : (byte)55, badgeColor.R, badgeColor.G, badgeColor.B)),
                BorderThickness = new Thickness(1),
                Child = new TextBlock
                {
                    Text = statusLabel,
                    FontSize = 11,
                    Foreground = StudioSemanticPalette.GetInkBrush(badgeRole, isDark),
                },
            };
            Grid.SetColumn(statusPill, 1);
            topLine.Children.Add(statusPill);
            updateDynamicStack.Children.Add(topLine);

            if (u.Status is "downloading" or "verifying")
            {
                var prog = new ProgressBar { HorizontalAlignment = HorizontalAlignment.Stretch };
                string progText;
                if (u.Status == "verifying")
                {
                    prog.IsIndeterminate = true;
                    progText = "正在校验 SHA-256 完整性…";
                }
                else if (u.DownloadTotalBytes is ulong total && total > 0)
                {
                    ulong done = u.DownloadedBytes ?? 0;
                    prog.IsIndeterminate = false;
                    prog.Maximum = total;
                    prog.Value = Math.Min(done, total);
                    double pct = Math.Min(100.0, done * 100.0 / total);
                    progText = $"{StudioIcons.FormatByteSize(done)} / {StudioIcons.FormatByteSize(total)} ({pct:F0}%)";
                }
                else
                {
                    prog.IsIndeterminate = true;
                    progText = u.DownloadedBytes is ulong doneOnly && doneOnly > 0
                        ? $"已下载 {StudioIcons.FormatByteSize(doneOnly)}…"
                        : "正在连接下载源…";
                }
                updateDynamicStack.Children.Add(prog);
                updateDynamicStack.Children.Add(new TextBlock { Text = progText, FontSize = 11, Opacity = 0.72 });
            }

            if (!string.IsNullOrWhiteSpace(u.Error) && u.Status is "failed" or "download_failed")
            {
                updateDynamicStack.Children.Add(new TextBlock
                {
                    Text = u.Error,
                    FontSize = 11.5,
                    Foreground = LookupBrush("StudioDangerBrush"),
                    TextWrapping = TextWrapping.Wrap,
                });
            }

            var btnGrid = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Margin = new Thickness(0, 2, 0, 0) };
            var chkBtn = new Button
            {
                Content = "检查更新",
                IsEnabled = u.Status is not ("checking" or "downloading" or "verifying"),
            };
            chkBtn.Click += (_, _) => session.CheckForUpdates();
            btnGrid.Children.Add(chkBtn);

            if (u.Status is "available" or "download_failed" && !string.IsNullOrEmpty(u.AssetName))
            {
                var dlBtn = new Button
                {
                    Content = u.Status == "download_failed" ? "重试下载" : "下载更新",
                    Style = LookupStyle("AccentButtonStyle"),
                };
                dlBtn.Click += (_, _) => session.DownloadUpdate();
                btnGrid.Children.Add(dlBtn);
            }
            else if (u.Status == "ready_to_install")
            {
                bool isExe = !string.IsNullOrEmpty(u.InstallerPath) && u.InstallerPath.EndsWith(".exe", StringComparison.OrdinalIgnoreCase);
                string capturedPath = u.InstallerPath ?? "";
                var instBtn = new Button
                {
                    Content = isExe ? "安装并重启" : "打开安装包",
                    Style = LookupStyle("AccentButtonStyle"),
                };
                instBtn.Click += (_, _) =>
                {
                    if (onInstallUpdate is not null) onInstallUpdate(capturedPath);
                    else session.LaunchDownloadedUpdate();
                    dialog?.Hide();
                };
                btnGrid.Children.Add(instBtn);

                if (!string.IsNullOrWhiteSpace(u.InstallerPath))
                {
                    var revealBtn = new Button { Content = "打开所在文件夹" };
                    revealBtn.Click += (_, _) => MainWindow.RevealFileInExplorer(capturedPath);
                    btnGrid.Children.Add(revealBtn);
                }
            }

            updateDynamicStack.Children.Add(btnGrid);

            if (u.Status is "available" or "download_failed" && (!string.IsNullOrEmpty(u.ReleaseUrl) || !string.IsNullOrEmpty(u.LatestVersion)))
            {
                var extraRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
                if (!string.IsNullOrEmpty(u.ReleaseUrl))
                {
                    string relUrl = u.ReleaseUrl!;
                    var notesBtn = new Button { Content = "更新日志", FontSize = 11.5, Padding = new Thickness(8, 3, 8, 3) };
                    notesBtn.Click += (_, _) => AboutDialog.OpenExternalUrl(relUrl);
                    extraRow.Children.Add(notesBtn);
                }
                if (!string.IsNullOrEmpty(u.LatestVersion))
                {
                    string skipVer = u.LatestVersion!;
                    var skipBtn = new Button { Content = "跳过此版本", FontSize = 11.5, Padding = new Thickness(8, 3, 8, 3) };
                    skipBtn.Click += (_, _) => session.SkipUpdateVersion(skipVer);
                    extraRow.Children.Add(skipBtn);
                }
                updateDynamicStack.Children.Add(extraRow);
            }
        }

        string lastPluginsSig = "";
        void RefreshPluginsDynamic(StudioSnapshot cur, bool force = false)
        {
            string sig = string.Join("||", cur.Plugins.Select(p => $"{p.Id}:{p.Version}:{p.Enabled}:{p.Actions.Count}"))
                + "##ERR:" + string.Join("||", cur.PluginErrors.Select(e => $"{e.Path}:{e.Message}"));
            if (!force && sig == lastPluginsSig) return;
            lastPluginsSig = sig;
            pluginsTitleText.Text = $"已加载插件 ({cur.Plugins.Count})";
            pluginsDynamicHost.Children.Clear();

            if (cur.PluginErrors.Count > 0)
            {
                var errCard = CreateCardBorder();
                var errBox = new StackPanel { Spacing = 3 };
                errBox.Children.Add(new TextBlock
                {
                    Text = $"扩展加载异常 ({cur.PluginErrors.Count})",
                    FontWeight = FontWeights.SemiBold,
                    FontSize = 11.5,
                    Foreground = LookupBrush("StudioDangerBrush"),
                });
                foreach (var err in cur.PluginErrors)
                {
                    errBox.Children.Add(new TextBlock
                    {
                        Text = $"{err.Path}: {err.Message}",
                        Opacity = 0.78,
                        FontSize = 11,
                        TextWrapping = TextWrapping.Wrap,
                    });
                }
                errCard.Child = errBox;
                pluginsDynamicHost.Children.Add(errCard);
            }

            foreach (var pl in cur.Plugins)
            {
                var capturedPlugin = pl;
                var card = CreateCardBorder();
                var row = new StackPanel { Spacing = 5 };
                var sw = new ToggleSwitch
                {
                    Header = $"{pl.Name} v{pl.Version} ({(pl.Source == "user_installed" ? "已安装" : "内置")})",
                    IsOn = pl.Enabled,
                };
                sw.Toggled += (_, _) => session.TogglePluginEnabled(capturedPlugin.Id);
                row.Children.Add(sw);
                if (!string.IsNullOrEmpty(pl.Description))
                {
                    row.Children.Add(new TextBlock { Text = pl.Description, Opacity = 0.74, FontSize = 11.5, TextWrapping = TextWrapping.Wrap });
                }
                if (!string.IsNullOrEmpty(pl.Sha256))
                {
                    string shortSha = pl.Sha256.Length > 16 ? $"{pl.Sha256[..16]}…" : pl.Sha256;
                    row.Children.Add(new TextBlock { Text = $"SHA-256: {shortSha}", Opacity = 0.58, FontSize = 10.5 });
                }
                if (pl.Capabilities.Count > 0)
                {
                    row.Children.Add(new TextBlock { Text = $"能力：{string.Join(" · ", pl.Capabilities)}", Opacity = 0.66, FontSize = 10.5, TextWrapping = TextWrapping.Wrap });
                }
                if (pl.Actions.Count > 0)
                {
                    var actGrid = new Grid { ColumnSpacing = 6, RowSpacing = 6 };
                    actGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                    actGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                    for (int i = 0; i < pl.Actions.Count; i++)
                    {
                        if (i % 2 == 0) actGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
                        var capturedAction = pl.Actions[i];
                        var actBtn = new Button
                        {
                            Content = capturedAction.Params.Count > 0 ? $"{capturedAction.Label}…" : capturedAction.Label,
                            FontSize = 11.5,
                            IsEnabled = pl.Enabled,
                            HorizontalAlignment = HorizontalAlignment.Stretch,
                        };
                        if (!string.IsNullOrEmpty(capturedAction.Description))
                        {
                            ToolTipService.SetToolTip(actBtn, capturedAction.Description);
                        }
                        actBtn.Click += (_, _) =>
                        {
                            if (capturedAction.Params.Count == 0)
                            {
                                session.RunPluginAction(capturedPlugin.Id, capturedAction.Id);
                            }
                            else
                            {
                                pendingPluginAction = (capturedPlugin, capturedAction);
                                dialog?.Hide();
                            }
                        };
                        Grid.SetRow(actBtn, i / 2);
                        Grid.SetColumn(actBtn, i % 2);
                        actGrid.Children.Add(actBtn);
                    }
                    row.Children.Add(actGrid);
                }
                if (pl.Source == "user_installed")
                {
                    var rm = new Button { Content = "卸载", FontSize = 11.5 };
                    rm.Click += (_, _) => session.UninstallPlugin(capturedPlugin.Id);
                    row.Children.Add(rm);
                }
                card.Child = row;
                pluginsDynamicHost.Children.Add(card);
            }
        }

        string lastComponentsSig = "";
        void RefreshComponentsDynamic(StudioSnapshot cur, bool force = false)
        {
            string sig = $"{cur.BlenderBridge.InstallInProgress}||" + string.Join("||", cur.Components.Select(c => $"{c.Id}:{c.State}:{c.Version}:{c.ProgressBytes}:{c.TotalBytes}:{c.Error}:{c.CanRollback}:{c.Managed}"));
            if (!force && sig == lastComponentsSig) return;
            lastComponentsSig = sig;
            componentsDynamicHost.Children.Clear();

            if (cur.Components.Count == 0) return;

            componentsDynamicHost.Children.Add(new TextBlock
            {
                Text = "按需组件 (FFmpeg / Blender)",
                FontWeight = FontWeights.SemiBold,
                FontSize = 13,
            });
            var cHeaderBtns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
            var cRefresh = new Button { Content = "刷新状态", FontSize = 11.5 };
            cRefresh.Click += (_, _) => session.RefreshComponents();
            var cReveal = new Button { Content = "打开目录", FontSize = 11.5 };
            cReveal.Click += (_, _) => session.RevealComponentsDir();
            cHeaderBtns.Children.Add(cRefresh);
            cHeaderBtns.Children.Add(cReveal);
            componentsDynamicHost.Children.Add(cHeaderBtns);

            foreach (var comp in cur.Components)
            {
                var card = CreateCardBorder();
                var cRow = new StackPanel { Spacing = 4 };
                cRow.Children.Add(new TextBlock
                {
                    Text = $"{comp.Name} · {comp.State}{(comp.Version is not null ? $" v{comp.Version}" : "")}",
                    FontSize = 12,
                    FontWeight = FontWeights.SemiBold,
                });
                if (comp.ResolvedPath is not null)
                    cRow.Children.Add(new TextBlock { Text = comp.ResolvedPath, Opacity = 0.66, FontSize = 11, TextWrapping = TextWrapping.Wrap });
                if (!string.IsNullOrEmpty(comp.Error))
                    cRow.Children.Add(new TextBlock { Text = comp.Error, Opacity = 0.88, FontSize = 11, Foreground = LookupBrush("StudioDangerBrush"), TextWrapping = TextWrapping.Wrap });

                var cBtns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, Margin = new Thickness(0, 2, 0, 0) };
                bool isInstalling = comp.State == "installing"
                    || (comp.Id == "blender" && cur.BlenderBridge.InstallInProgress);
                if (isInstalling)
                {
                    var prog = new ProgressBar { Width = 180, VerticalAlignment = VerticalAlignment.Center };
                    if (comp.ProgressBytes is ulong done && comp.TotalBytes is ulong total && total > 0)
                    {
                        prog.IsIndeterminate = false;
                        prog.Maximum = total;
                        prog.Value = Math.Min(done, total);
                    }
                    else
                    {
                        prog.IsIndeterminate = true;
                    }
                    cBtns.Children.Add(prog);
                    if (comp.State == "installing")
                    {
                        var cancelBtn = new Button { Content = "取消", FontSize = 11.5 };
                        cancelBtn.Click += (_, _) => session.CancelComponentJob();
                        cBtns.Children.Add(cancelBtn);
                    }
                }
                else
                {
                    if (comp.Id == "blender" && comp.State is "not_installed" or "failed")
                    {
                        var installLtsBtn = new Button { Content = "一键下载安装 LTS", FontSize = 11.5 };
                        if (Application.Current.Resources.TryGetValue("AccentButtonStyle", out object? accentStyleObj) && accentStyleObj is Style accentStyle)
                            installLtsBtn.Style = accentStyle;
                        installLtsBtn.Click += (_, _) => session.InstallBlenderOnDemand();
                        cBtns.Children.Add(installLtsBtn);
                    }
                    var localBtn = new Button { Content = "安装本地包…", FontSize = 11.5 };
                    localBtn.Click += async (_, _) =>
                    {
                        string? path = await FileDialogService.PickOpenFileAsync(owner, "*");
                        if (path is not null) session.InstallComponentFromPath(comp.Id, path, "local");
                    };
                    cBtns.Children.Add(localBtn);
                    if (comp.CanRollback)
                    {
                        var rb = new Button { Content = "回滚", FontSize = 11.5 };
                        rb.Click += (_, _) => session.RollbackComponent(comp.Id);
                        cBtns.Children.Add(rb);
                    }
                    if (comp.Managed)
                    {
                        var un = new Button { Content = "卸载", FontSize = 11.5 };
                        un.Click += (_, _) => session.UninstallComponent(comp.Id);
                        cBtns.Children.Add(un);
                    }
                }
                if (cBtns.Children.Count > 0) cRow.Children.Add(cBtns);
                card.Child = cRow;
                componentsDynamicHost.Children.Add(card);
            }
        }

        // Section dictionary
        var sectionContents = new Dictionary<string, FrameworkElement>
        {
            ["input_layout"] = inputPanel,
            ["color"] = colorPanel,
            ["ai"] = aiPanel,
            ["blender"] = blenderPanel,
            ["plugins_updates"] = puPanel,
        };

        // Sidebar item refs for live selection & theme/update-dot updates
        var navButtons = new Dictionary<string, (Button Btn, Border Pill, ContentPresenter IconHost, Ellipse? UpdateDot)>();

        void RebuildSidebar(bool isDark)
        {
            sidebarList.Children.Clear();
            navButtons.Clear();

            foreach (var cat in Categories)
            {
                Color accent = StudioSemanticPalette.GetAccent(cat.Role, isDark);
                var pill = new Border
                {
                    Width = 3,
                    Height = 16,
                    CornerRadius = new CornerRadius(1.5),
                    Background = new SolidColorBrush(accent),
                    VerticalAlignment = VerticalAlignment.Center,
                    Opacity = activeSection == cat.Id ? 1.0 : 0.0,
                };
                var iconHost = new ContentPresenter
                {
                    Content = CreateCategoryBadge(cat, isDark, 24),
                    VerticalAlignment = VerticalAlignment.Center,
                };
                var label = new TextBlock
                {
                    Text = cat.Title,
                    FontSize = 12.5,
                    FontWeight = activeSection == cat.Id ? FontWeights.SemiBold : FontWeights.Normal,
                    VerticalAlignment = VerticalAlignment.Center,
                };

                var row = new Grid { ColumnSpacing = 8 };
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

                Grid.SetColumn(pill, 0);
                Grid.SetColumn(iconHost, 1);
                Grid.SetColumn(label, 2);
                row.Children.Add(pill);
                row.Children.Add(iconHost);
                row.Children.Add(label);

                Ellipse? dot = null;
                if (cat.Id == "plugins_updates")
                {
                    dot = new Ellipse
                    {
                        Width = 7,
                        Height = 7,
                        Fill = new SolidColorBrush(accent),
                        VerticalAlignment = VerticalAlignment.Center,
                        Margin = new Thickness(0, 0, 2, 0),
                        Visibility = HasActiveUpdateBadge(liveSnap.Update.Status) ? Visibility.Visible : Visibility.Collapsed,
                    };
                    Grid.SetColumn(dot, 3);
                    row.Children.Add(dot);
                }

                var btn = new Button
                {
                    HorizontalAlignment = HorizontalAlignment.Stretch,
                    HorizontalContentAlignment = HorizontalAlignment.Stretch,
                    Padding = new Thickness(6, 7, 8, 7),
                    CornerRadius = new CornerRadius(6),
                    BorderThickness = new Thickness(0),
                    Background = activeSection == cat.Id
                        ? LookupBrush("StudioTileActiveBg")
                        : new SolidColorBrush(Colors.Transparent),
                    Content = row,
                };
                string capturedId = cat.Id;
                btn.Click += (_, _) => SelectSection(capturedId);
                sidebarList.Children.Add(btn);
                navButtons[cat.Id] = (btn, pill, iconHost, dot);
            }
        }

        void SelectSection(string id)
        {
            activeSection = id;
            bool isDark = ResolveIsDark(liveSnap);
            var cat = Categories.FirstOrDefault(c => c.Id == id) ?? Categories[0];

            headerIconHost.Content = CreateCategoryBadge(cat, isDark, 28);
            headerTitle.Text = cat.Title;
            headerSubtitle.Text = cat.Subtitle;
            sectionHost.Child = sectionContents[cat.Id];
            contentScroll.ChangeView(null, 0, null, disableAnimation: true);

            foreach (var c in Categories)
            {
                if (!navButtons.TryGetValue(c.Id, out var ui)) continue;
                bool active = c.Id == cat.Id;
                ui.Pill.Opacity = active ? 1.0 : 0.0;
                ui.Btn.Background = active
                    ? LookupBrush("StudioTileActiveBg")
                    : new SolidColorBrush(Colors.Transparent);
                if (ui.Btn.Content is Grid g && g.Children.Count > 2 && g.Children[2] is TextBlock tb)
                {
                    tb.FontWeight = active ? FontWeights.SemiBold : FontWeights.Normal;
                }
            }
        }

        // Initial render
        RefreshBlenderDynamic(liveSnap, force: true);
        RefreshUpdateCard(liveSnap, force: true);
        RefreshPluginsDynamic(liveSnap, force: true);
        RefreshComponentsDynamic(liveSnap, force: true);
        RebuildSidebar(lastRenderedDark);
        SelectSection(activeSection);

        dialog = new ContentDialog
        {
            XamlRoot = xamlRoot,
            Title = "工作室设置与扩展",
            Content = rootGrid,
            CloseButtonText = "关闭",
        };
        dialog.Resources["ContentDialogMaxWidth"] = 780.0;
        dialog.Resources["ContentDialogMinWidth"] = 680.0;

        void OnStateChanged(StudioSnapshot next)
        {
            if (isClosed) return;
            liveSnap = next;
            bool isDark = ResolveIsDark(next);
            if (isDark != lastRenderedDark)
            {
                lastRenderedDark = isDark;
                RebuildSidebar(isDark);
                var cat = Categories.FirstOrDefault(c => c.Id == activeSection) ?? Categories[0];
                headerIconHost.Content = CreateCategoryBadge(cat, isDark, 28);
                RefreshUpdateCard(next, force: true);
            }
            else
            {
                RefreshUpdateCard(next);
            }
            if (navButtons.TryGetValue("plugins_updates", out var pui) && pui.UpdateDot is not null)
            {
                pui.UpdateDot.Visibility = HasActiveUpdateBadge(next.Update.Status) ? Visibility.Visible : Visibility.Collapsed;
            }
            RefreshBlenderDynamic(next);
            RefreshPluginsDynamic(next);
            RefreshComponentsDynamic(next);
        }

        session.StateChanged += OnStateChanged;
        try
        {
            await dialog.ShowAsync();
        }
        finally
        {
            isClosed = true;
            session.StateChanged -= OnStateChanged;
        }

        if (pendingPluginAction is { } pa)
        {
            await PluginActionDialog.ShowAsync(xamlRoot, pa.Plugin, pa.Action, session);
        }
        else if (openGuide && isSystemLight is not null)
        {
            await WorkspaceOnboardingDialog.ShowAsync(owner, xamlRoot, liveSnap, session, isSystemLight);
        }
    }

    private static bool HasActiveUpdateBadge(string status) =>
        status is "available" or "ready_to_install" or "downloading" or "verifying";

    private static FrameworkElement CreateCategoryBadge(CategorySpec cat, bool isDark, double badgeSize)
    {
        if (!string.IsNullOrEmpty(cat.VectorIconKey))
        {
            return StudioIcons.CreateFluentVectorBadge(cat.VectorIconKey, cat.Role, isDark, badgeSize, badgeSize * 0.56, badgeSize >= 28 ? 7 : 6);
        }
        return StudioIcons.CreateFluentGlyphBadge(cat.GlyphIcon ?? "\uE713", cat.Role, isDark, badgeSize, badgeSize * 0.52, badgeSize >= 28 ? 7 : 6);
    }

    private static Border CreateCardBorder() => new()
    {
        Background = LookupBrush("StudioCardBg"),
        BorderBrush = LookupBrush("StudioBorderBrush"),
        BorderThickness = new Thickness(1),
        CornerRadius = new CornerRadius(8),
        Padding = new Thickness(12),
    };

    private static Brush LookupBrush(string key) =>
        Application.Current.Resources.TryGetValue(key, out object? obj) && obj is Brush b
            ? b
            : new SolidColorBrush(Colors.Transparent);

    private static Style? LookupStyle(string key) =>
        Application.Current.Resources.TryGetValue(key, out object? obj) && obj is Style s ? s : null;

    private static string DetectPressureCurvePreset(List<float[]> pts)
    {
        if (pts.Count != 4 || pts.Any(p => p.Length < 2)) return "custom";
        static bool Near(List<float[]> actual, float x0, float y0, float x1, float y1, float x2, float y2, float x3, float y3) =>
            MathF.Abs(actual[0][0] - x0) < 0.02f && MathF.Abs(actual[0][1] - y0) < 0.02f &&
            MathF.Abs(actual[1][0] - x1) < 0.02f && MathF.Abs(actual[1][1] - y1) < 0.02f &&
            MathF.Abs(actual[2][0] - x2) < 0.02f && MathF.Abs(actual[2][1] - y2) < 0.02f &&
            MathF.Abs(actual[3][0] - x3) < 0.02f && MathF.Abs(actual[3][1] - y3) < 0.02f;

        if (Near(pts, 0f, 0f, 0.33f, 0.33f, 0.67f, 0.67f, 1f, 1f)) return "linear";
        if (Near(pts, 0f, 0f, 0.25f, 0.55f, 0.55f, 0.85f, 1f, 1f)) return "soft";
        if (Near(pts, 0f, 0f, 0.45f, 0.15f, 0.78f, 0.45f, 1f, 1f)) return "firm";
        if (Near(pts, 0f, 0f, 0.42f, 0.12f, 0.62f, 0.88f, 1f, 1f)) return "fine_ink";
        return "custom";
    }

    private static Grid MakeComboRow(string label, string[] options, string current, Action<string> onSelect)
    {
        var grid = new Grid { ColumnSpacing = 12 };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(116) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.Children.Add(new TextBlock { Text = label, VerticalAlignment = VerticalAlignment.Center, FontSize = 12.5 });
        var combo = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        foreach (string opt in options) combo.Items.Add(opt);
        if (options.Contains(current))
        {
            combo.SelectedItem = current;
        }
        else if (current == "custom")
        {
            combo.PlaceholderText = "自定义曲线";
            combo.SelectedIndex = -1;
        }
        else if (string.IsNullOrEmpty(current))
        {
            combo.PlaceholderText = "未选择";
            combo.SelectedIndex = -1;
        }
        else
        {
            combo.SelectedItem = options.FirstOrDefault();
        }
        combo.SelectionChanged += (_, _) =>
        {
            if (combo.SelectedItem is string s) onSelect(s);
        };
        Grid.SetColumn(combo, 1);
        grid.Children.Add(combo);
        return grid;
    }

    private static Grid MakeLabeledComboRow(
        string label,
        (string Id, string Label)[] options,
        string currentId,
        Action<string> onSelect,
        string? emptyPlaceholder = null)
    {
        var grid = new Grid { ColumnSpacing = 12 };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(116) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.Children.Add(new TextBlock { Text = label, VerticalAlignment = VerticalAlignment.Center, FontSize = 12.5 });
        var combo = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        int selectedIdx = -1;
        for (int i = 0; i < options.Length; i++)
        {
            combo.Items.Add(new ComboBoxItem { Content = options[i].Label, Tag = options[i].Id });
            if (string.Equals(options[i].Id, currentId, StringComparison.OrdinalIgnoreCase))
            {
                selectedIdx = i;
            }
        }
        if (selectedIdx >= 0)
        {
            combo.SelectedIndex = selectedIdx;
        }
        else if (emptyPlaceholder is not null)
        {
            combo.PlaceholderText = emptyPlaceholder;
            combo.SelectedIndex = -1;
        }
        else
        {
            combo.SelectedIndex = 0;
        }
        combo.SelectionChanged += (_, _) =>
        {
            if (combo.SelectedItem is ComboBoxItem item && item.Tag is string id) onSelect(id);
        };
        Grid.SetColumn(combo, 1);
        grid.Children.Add(combo);
        return grid;
    }
}
