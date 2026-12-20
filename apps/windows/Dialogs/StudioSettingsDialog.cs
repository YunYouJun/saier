using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using SaierWin.Models;
using SaierWin.Services;

namespace SaierWin.Dialogs;

/// <summary>
/// Tabbed WinUI 3 Studio Settings & Pro Hub covering pressure/keymap/brushes,
/// color management, AI lineart cleanup, Blender 3D bridge, plugins, and updates.
/// </summary>
internal static class StudioSettingsDialog
{
    public static async Task ShowAsync(Window owner, XamlRoot xamlRoot, StudioSnapshot snap, StudioSession session, Func<bool>? isSystemLight = null)
    {
        ContentDialog? dialog = null;
        bool openGuide = false;
        (PluginDto Plugin, PluginActionDto Action)? pendingPluginAction = null;
        var pivot = new Pivot { MinWidth = 520, MinHeight = 360 };

        // Tab 1: Brush, Pressure & Keymap
        var inputPanel = new StackPanel { Spacing = 10, Padding = new Thickness(0, 8, 0, 0) };
        string activeCurvePreset = DetectPressureCurvePreset(snap.PressureCurvePoints);
        inputPanel.Children.Add(MakeComboRow("压感曲线预设", ["linear", "soft", "firm", "fine_ink"], activeCurvePreset,
            v => session.ApplyPressureCurvePreset(v)));
        inputPanel.Children.Add(MakeComboRow("快捷键预设", ["sai2", "saier", "csp", "photoshop"], snap.KeymapPreset,
            v => session.SetKeymapPreset(v)));
        inputPanel.Children.Add(MakeComboRow("数位板后端", ["auto", "windows_ink", "wintab"], snap.StylusBackend,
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
        var railRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 20 };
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
            inputPanel.Children.Add(MakeComboRow("外观主题", ["system", "light", "dark"], string.IsNullOrEmpty(snap.ThemeMode) ? "system" : snap.ThemeMode,
                v => session.SetThemeMode(v, isSystemLight())));
        }
        var brushIo = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Margin = new Thickness(0, 6, 0, 0) };
        var impBtn = new Button { Content = "导入笔刷包…" };
        impBtn.Click += async (_, _) =>
        {
            string? path = await FileDialogService.PickOpenFileAsync(owner, ".saierbrushes", ".abr", ".json");
            if (path is not null) session.ImportBrushPackageFromPath(path);
        };
        var expBtn = new Button { Content = "导出笔刷包…" };
        expBtn.Click += async (_, _) =>
        {
            string? path = await FileDialogService.PickSaveFileAsync(owner, "brushes", "Saier Brush Pack", ".saierbrushes");
            if (path is not null) session.ExportBrushPackageToPath(path);
        };
        var resetWs = new Button { Content = "重置工作区" };
        resetWs.Click += (_, _) => session.ResetWorkspaceLayout();
        brushIo.Children.Add(impBtn);
        brushIo.Children.Add(expBtn);
        brushIo.Children.Add(resetWs);
        if (isSystemLight is not null)
        {
            var guideBtn = new Button { Content = "初始布局引导…" };
            guideBtn.Click += (_, _) =>
            {
                openGuide = true;
                dialog?.Hide();
            };
            brushIo.Children.Add(guideBtn);
        }
        inputPanel.Children.Add(brushIo);
        pivot.Items.Add(new PivotItem { Header = "压感与布局", Content = new ScrollViewer { MaxHeight = 460, Content = inputPanel } });

        // Tab 2: Color Management
        var colorPanel = new StackPanel { Spacing = 10, Padding = new Thickness(0, 8, 0, 0) };
        colorPanel.Children.Add(MakeComboRow("文档色域", ["srgb", "display_p3", "adobe_rgb"], snap.DocumentGamut,
            v => session.SetDocumentColorGamut(v, convertPixels: false)));
        colorPanel.Children.Add(MakeComboRow("软打样配置", ["off", "japan_color_2001", "fogra39", "swop_v2", "uncoated_newsprint"], snap.SoftProofProfile,
            v => session.SetSoftProofProfile(v)));
        colorPanel.Children.Add(MakeComboRow("渲染意图", ["perceptual", "relative_colorimetric"], snap.SoftProofRenderingIntent,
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
        pivot.Items.Add(new PivotItem { Header = "色彩管理", Content = colorPanel });

        // Tab 3: AI Lineart Cleanup
        var aiPanel = new StackPanel { Spacing = 10, Padding = new Thickness(0, 8, 0, 0) };
        var aiSw = new ToggleSwitch { Header = "启用 AI 线稿辅助", IsOn = snap.AiAssistEnabled };
        aiSw.Toggled += (_, _) => session.SetAiAssistEnabled(aiSw.IsOn);
        aiPanel.Children.Add(aiSw);
        aiPanel.Children.Add(MakeComboRow("AI 提供方", ["gemini", "codex"], snap.AiProvider, v => session.SetAiCleanupProvider(v)));
        aiPanel.Children.Add(MakeComboRow("线稿风格", ["cel_closed", "sketch_pencil", "manga_dynamic", "keep_hand_drawn"], snap.AiLineStyle, v => session.SetAiLineStyle(v)));
        var keyBox = new PasswordBox { Header = $"Gemini API Key（当前来源：{snap.AiGeminiKeySource}）", PlaceholderText = "输入新密钥后点击保存" };
        aiPanel.Children.Add(keyBox);
        var keyBtns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        var saveKey = new Button { Content = "保存密钥" };
        saveKey.Click += (_, _) => { if (!string.IsNullOrWhiteSpace(keyBox.Password)) session.SaveGeminiApiKey(keyBox.Password.Trim()); };
        var delKey = new Button { Content = "删除密钥" };
        delKey.Click += (_, _) => session.DeleteGeminiApiKey();
        var vecBtn = new Button { Content = "当前层矢量化" };
        vecBtn.Click += (_, _) => session.VectorizeActiveLayer();
        keyBtns.Children.Add(saveKey);
        keyBtns.Children.Add(delKey);
        keyBtns.Children.Add(vecBtn);
        aiPanel.Children.Add(keyBtns);
        pivot.Items.Add(new PivotItem { Header = "AI 辅助", Content = aiPanel });

        // Tab 4: Blender 3D Bridge
        var bPanel = new StackPanel { Spacing = 10, Padding = new Thickness(0, 8, 0, 0) };
        var bb = snap.BlenderBridge;
        bPanel.Children.Add(new TextBlock { Text = $"桥接服务：{(bb.Running ? $"运行中 (:{bb.Port})" : "未启动")}  ·  同步次数：{bb.SyncCount}" });
        bPanel.Children.Add(new TextBlock { Text = $"Blender：{(bb.BlenderDetected ? bb.BlenderVersion ?? "已检测" : "未检测到")}  ·  插件：{(bb.ExtensionInstalled ? "已安装" : "未安装")}", Opacity = 0.72 });
        var bBtns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        var srvBtn = new Button { Content = bb.Running ? "停止服务" : "启动桥接服务" };
        srvBtn.Click += (_, _) => session.ToggleBridgeServer();
        var detBtn = new Button { Content = "重新检测" };
        detBtn.Click += (_, _) => session.RefreshBlenderDetection();
        var launchBtn = new Button { Content = "启动 Blender" };
        launchBtn.Click += (_, _) => session.LaunchBlenderWithBridge();
        bBtns.Children.Add(srvBtn);
        bBtns.Children.Add(detBtn);
        bBtns.Children.Add(launchBtn);
        bPanel.Children.Add(bBtns);
        var bLayerBtns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        var splitBtn = new Button { Content = "按深度分层" };
        splitBtn.Click += (_, _) => session.SplitBlenderByDepth();
        var freezeBtn = new Button { Content = "冻结 3D 层" };
        freezeBtn.Click += (_, _) => session.FreezeBlenderLayers();
        var clearBtn = new Button { Content = "清空 3D 层" };
        clearBtn.Click += (_, _) => session.ClearBlenderLayers();
        bLayerBtns.Children.Add(splitBtn);
        bLayerBtns.Children.Add(freezeBtn);
        bLayerBtns.Children.Add(clearBtn);
        bPanel.Children.Add(bLayerBtns);
        pivot.Items.Add(new PivotItem { Header = "Blender 桥接", Content = bPanel });

        // Tab 5: Plugins & Updates
        var puPanel = new StackPanel { Spacing = 10, Padding = new Thickness(0, 8, 0, 0) };
        puPanel.Children.Add(new TextBlock { Text = $"当前版本：v{snap.Update.CurrentVersion}  ·  状态：{snap.Update.Status}{(snap.Update.LatestVersion is not null ? $"（最新 {snap.Update.LatestVersion}）" : "")}" });
        var autoCheckSw = new ToggleSwitch { Header = "启动时自动检查更新", IsOn = snap.Update.AutoCheckUpdates };
        autoCheckSw.Toggled += (_, _) => session.SetAutoCheckUpdates(autoCheckSw.IsOn);
        puPanel.Children.Add(autoCheckSw);
        var uBtns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        var chkBtn = new Button { Content = "检查更新" };
        chkBtn.Click += (_, _) => session.CheckForUpdates();
        uBtns.Children.Add(chkBtn);
        if (snap.Update.Status == "available")
        {
            var dlBtn = new Button { Content = "下载更新" };
            dlBtn.Click += (_, _) => session.DownloadUpdate();
            uBtns.Children.Add(dlBtn);
        }
        else if (snap.Update.Status == "ready_to_install")
        {
            var instBtn = new Button { Content = "安装并重启" };
            instBtn.Click += (_, _) => session.LaunchDownloadedUpdate();
            uBtns.Children.Add(instBtn);
        }
        puPanel.Children.Add(uBtns);
        puPanel.Children.Add(new TextBlock { Text = $"已加载插件 ({snap.Plugins.Count})", FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, Margin = new Thickness(0, 6, 0, 0) });
        var pBtns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        var pInstall = new Button { Content = "安装 .saierext…" };
        pInstall.Click += async (_, _) =>
        {
            string? path = await FileDialogService.PickOpenFileAsync(owner, [".saierext", ".json", ".zip"]);
            if (path is not null) session.InstallPlugin(path);
        };
        var pReload = new Button { Content = "重载插件" };
        pReload.Click += (_, _) => session.ReloadPlugins();
        var pDir = new Button { Content = "打开插件目录" };
        pDir.Click += (_, _) => session.RevealPluginsDir();
        var pStarter = new Button { Content = "导出模板…" };
        pStarter.Click += async (_, _) =>
        {
            string? path = await FileDialogService.PickSaveFileAsync(owner, "starter-pack", "Saier Extension", ".saierext");
            if (path is not null) session.ExportStarterPlugin(path);
        };
        pBtns.Children.Add(pInstall);
        pBtns.Children.Add(pReload);
        pBtns.Children.Add(pDir);
        pBtns.Children.Add(pStarter);
        puPanel.Children.Add(pBtns);
        if (snap.PluginErrors.Count > 0)
        {
            var errBox = new StackPanel { Spacing = 2, Margin = new Thickness(0, 2, 0, 4) };
            errBox.Children.Add(new TextBlock
            {
                Text = $"扩展加载异常 ({snap.PluginErrors.Count})",
                FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
                FontSize = 11,
            });
            foreach (var err in snap.PluginErrors)
            {
                errBox.Children.Add(new TextBlock
                {
                    Text = $"{err.Path}: {err.Message}",
                    Opacity = 0.78,
                    FontSize = 11,
                    TextWrapping = TextWrapping.Wrap,
                });
            }
            puPanel.Children.Add(errBox);
        }
        foreach (var pl in snap.Plugins)
        {
            var capturedPlugin = pl;
            var row = new StackPanel { Spacing = 4, Margin = new Thickness(0, 2, 0, 4) };
            var sw = new ToggleSwitch { Header = $"{pl.Name} v{pl.Version} ({(pl.Source == "user_installed" ? "已安装" : "内置")})", IsOn = pl.Enabled };
            sw.Toggled += (_, _) => session.TogglePluginEnabled(capturedPlugin.Id);
            row.Children.Add(sw);
            if (!string.IsNullOrEmpty(pl.Description))
            {
                row.Children.Add(new TextBlock { Text = pl.Description, Opacity = 0.72, FontSize = 11, TextWrapping = TextWrapping.Wrap });
            }
            if (!string.IsNullOrEmpty(pl.Sha256))
            {
                string shortSha = pl.Sha256.Length > 16 ? $"{pl.Sha256[..16]}…" : pl.Sha256;
                row.Children.Add(new TextBlock { Text = $"SHA-256: {shortSha}", Opacity = 0.58, FontSize = 10.5 });
            }
            if (pl.Capabilities.Count > 0)
            {
                row.Children.Add(new TextBlock { Text = $"能力：{string.Join(" · ", pl.Capabilities)}", Opacity = 0.65, FontSize = 10.5 });
            }
            if (pl.Actions.Count > 0)
            {
                var actRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6 };
                foreach (var act in pl.Actions)
                {
                    var capturedAction = act;
                    var actBtn = new Button
                    {
                        Content = act.Params.Count > 0 ? $"{act.Label}…" : act.Label,
                        FontSize = 11,
                        IsEnabled = pl.Enabled,
                    };
                    if (!string.IsNullOrEmpty(act.Description))
                    {
                        ToolTipService.SetToolTip(actBtn, act.Description);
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
                    actRow.Children.Add(actBtn);
                }
                row.Children.Add(actRow);
            }
            if (pl.Source == "user_installed")
            {
                var rm = new Button { Content = "卸载", FontSize = 11 };
                rm.Click += (_, _) => session.UninstallPlugin(capturedPlugin.Id);
                row.Children.Add(rm);
            }
            puPanel.Children.Add(row);
        }
        if (snap.Components.Count > 0)
        {
            puPanel.Children.Add(new TextBlock { Text = "按需组件 (FFmpeg / Blender)", FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, Margin = new Thickness(0, 8, 0, 0) });
            var cHeaderBtns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
            var cRefresh = new Button { Content = "刷新状态", FontSize = 11 };
            cRefresh.Click += (_, _) => session.RefreshComponents();
            var cReveal = new Button { Content = "打开目录", FontSize = 11 };
            cReveal.Click += (_, _) => session.RevealComponentsDir();
            cHeaderBtns.Children.Add(cRefresh);
            cHeaderBtns.Children.Add(cReveal);
            puPanel.Children.Add(cHeaderBtns);
            foreach (var comp in snap.Components)
            {
                var cRow = new StackPanel { Spacing = 2 };
                cRow.Children.Add(new TextBlock { Text = $"{comp.Name} · {comp.State}{(comp.Version is not null ? $" v{comp.Version}" : "")}", FontSize = 12 });
                if (comp.ResolvedPath is not null)
                    cRow.Children.Add(new TextBlock { Text = comp.ResolvedPath, Opacity = 0.65, FontSize = 11 });
                if (!string.IsNullOrEmpty(comp.Error))
                    cRow.Children.Add(new TextBlock { Text = comp.Error, Opacity = 0.85, FontSize = 11, TextWrapping = TextWrapping.Wrap });
                var cBtns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6 };
                if (comp.State == "installing")
                {
                    var prog = new ProgressBar { Width = 140, VerticalAlignment = VerticalAlignment.Center };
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
                    var cancelBtn = new Button { Content = "取消", FontSize = 11 };
                    cancelBtn.Click += (_, _) => session.CancelComponentJob();
                    cBtns.Children.Add(cancelBtn);
                }
                else
                {
                    var localBtn = new Button { Content = "安装本地包…", FontSize = 11 };
                    localBtn.Click += async (_, _) =>
                    {
                        string? path = await FileDialogService.PickOpenFileAsync(owner, "*");
                        if (path is not null) session.InstallComponentFromPath(comp.Id, path, "local");
                    };
                    cBtns.Children.Add(localBtn);
                    if (comp.CanRollback)
                    {
                        var rb = new Button { Content = "回滚", FontSize = 11 };
                        rb.Click += (_, _) => session.RollbackComponent(comp.Id);
                        cBtns.Children.Add(rb);
                    }
                    if (comp.Managed)
                    {
                        var un = new Button { Content = "卸载", FontSize = 11 };
                        un.Click += (_, _) => session.UninstallComponent(comp.Id);
                        cBtns.Children.Add(un);
                    }
                }
                if (cBtns.Children.Count > 0) cRow.Children.Add(cBtns);
                puPanel.Children.Add(cRow);
            }
        }
        pivot.Items.Add(new PivotItem { Header = "插件与更新", Content = new ScrollViewer { MaxHeight = 460, Content = puPanel } });

        dialog = new ContentDialog
        {
            XamlRoot = xamlRoot,
            Title = "工作室设置与扩展",
            Content = pivot,
            CloseButtonText = "关闭",
        };
        await dialog.ShowAsync();
        if (pendingPluginAction is { } pa)
        {
            await PluginActionDialog.ShowAsync(xamlRoot, pa.Plugin, pa.Action, session);
        }
        else if (openGuide && isSystemLight is not null)
        {
            await WorkspaceOnboardingDialog.ShowAsync(owner, xamlRoot, snap, session, isSystemLight);
        }
    }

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
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(120) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.Children.Add(new TextBlock { Text = label, VerticalAlignment = VerticalAlignment.Center, FontSize = 12 });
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
        bool armed = true;
        combo.SelectionChanged += (_, _) =>
        {
            if (armed && combo.SelectedItem is string s) onSelect(s);
        };
        Grid.SetColumn(combo, 1);
        grid.Children.Add(combo);
        return grid;
    }

    private static Grid MakeLabeledComboRow(string label, (string Id, string Label)[] options, string currentId, Action<string> onSelect)
    {
        var grid = new Grid { ColumnSpacing = 12 };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(120) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.Children.Add(new TextBlock { Text = label, VerticalAlignment = VerticalAlignment.Center, FontSize = 12 });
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
        combo.SelectedIndex = selectedIdx >= 0 ? selectedIdx : 0;
        combo.SelectionChanged += (_, _) =>
        {
            if (combo.SelectedItem is ComboBoxItem item && item.Tag is string id) onSelect(id);
        };
        Grid.SetColumn(combo, 1);
        grid.Children.Add(combo);
        return grid;
    }
}
