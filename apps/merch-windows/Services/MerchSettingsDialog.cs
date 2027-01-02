using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;

namespace SaierMerchWin.Services;

/// <summary>
/// Fluent 2 Settings dialog with 3 sections (通用与外观 / 送印与导出 / AI 助手)
/// mirroring the Apple native <c>MerchSettingsView</c>.
/// </summary>
internal static class MerchSettingsDialog
{
    public static async Task ShowAsync(
        XamlRoot xamlRoot,
        ElementTheme currentTheme,
        MerchPreferencesStore prefs,
        Func<string, ElementTheme> onAppearanceChanged,
        Action<bool> onSoundFeedbackChanged,
        Action<bool> onShowGestureGuidesChanged,
        Action onResetGuides,
        Action onReplayHelpGuide,
        Action onResetAllDefaults,
        string initialTab = "general")
    {
        bool replayHelpAfterClose = false;
        bool suppressing = true;
        string appVersion = typeof(MerchSettingsDialog).Assembly.GetName().Version?.ToString(3) ?? "0.1.0";

        ContentDialog? dialog = null;

        // --- Navigation SelectorBar ---
        var selector = new SelectorBar
        {
            HorizontalAlignment = HorizontalAlignment.Left,
            Margin = new Thickness(0, 0, 0, 8),
        };
        var tabGeneral = new SelectorBarItem { Text = "通用与外观", Tag = "general", Icon = new FontIcon { Glyph = "\uE713" } };
        var tabExport = new SelectorBarItem { Text = "送印与导出", Tag = "export", Icon = new FontIcon { Glyph = "\uE749" } };
        var tabAi = new SelectorBarItem { Text = "AI 助手", Tag = "ai", Icon = new FontIcon { Glyph = "\uE945" } };
        selector.Items.Add(tabGeneral);
        selector.Items.Add(tabExport);
        selector.Items.Add(tabAi);

        // --- Tab 1: General & Appearance ---
        var appearanceCombo = new ComboBox
        {
            Header = "界面外观",
            HorizontalAlignment = HorizontalAlignment.Stretch,
        };
        appearanceCombo.Items.Add(new ComboBoxItem { Content = "跟随系统", Tag = "system" });
        appearanceCombo.Items.Add(new ComboBoxItem { Content = "雾白工作台", Tag = "light" });
        appearanceCombo.Items.Add(new ComboBoxItem { Content = "夜间灯箱", Tag = "dark" });

        var soundToggle = new ToggleSwitch
        {
            Header = "互动音效",
            OnContent = "开启",
            OffContent = "关闭",
        };
        var guidesToggle = new ToggleSwitch
        {
            Header = "显示操作手势提示气泡",
            OnContent = "显示",
            OffContent = "隐藏",
        };
        var resetGuidesBtn = new Button { Content = "重置已学提示" };
        var resetGuidesHint = new TextBlock
        {
            Text = "已重置",
            FontSize = 12,
            Opacity = 0.72,
            VerticalAlignment = VerticalAlignment.Center,
            Visibility = Visibility.Collapsed,
        };
        var replayGuideBtn = new Button { Content = "重新观看 30 秒送印引导" };

        var resetDefaultsBtn = new Button { Content = "恢复默认设置…" };
        var confirmResetRow = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            Spacing = 8,
            Visibility = Visibility.Collapsed,
        };
        var confirmResetBtn = new Button { Content = "确认恢复默认" };
        var cancelResetBtn = new Button { Content = "取消" };
        confirmResetRow.Children.Add(confirmResetBtn);
        confirmResetRow.Children.Add(cancelResetBtn);

        static Border MakeDivider() => new()
        {
            Height = 1,
            Background = new SolidColorBrush(Windows.UI.Color.FromArgb(36, 128, 128, 128)),
        };

        var generalPanel = new StackPanel
        {
            Spacing = 12,
            Children =
            {
                appearanceCombo,
                new TextBlock
                {
                    Text = "选择跟随系统，或固定为雾白工作台 / 夜间灯箱。",
                    FontSize = 12,
                    Opacity = 0.68,
                    Margin = new Thickness(0, -6, 0, 0),
                },
                MakeDivider(),
                soundToggle,
                guidesToggle,
                new StackPanel
                {
                    Orientation = Orientation.Horizontal,
                    Spacing = 8,
                    Children = { resetGuidesBtn, resetGuidesHint },
                },
                replayGuideBtn,
                MakeDivider(),
                new StackPanel
                {
                    Spacing = 6,
                    Children =
                    {
                        resetDefaultsBtn,
                        confirmResetRow,
                        new TextBlock
                        {
                            Text = "恢复默认会重置外观、反馈与导出偏好，不会清除已保存的 AI 密钥。",
                            FontSize = 11.5,
                            Opacity = 0.64,
                            TextWrapping = TextWrapping.Wrap,
                        },
                    },
                },
                MakeDivider(),
                new TextBlock
                {
                    Text = $"云打样 · YunMerch  v{appVersion}",
                    FontSize = 12,
                    Opacity = 0.68,
                },
            },
        };

        // --- Tab 2: Print & Export ---
        var preflightToggle = new ToggleSwitch
        {
            Header = "导出印刷稿前检查提醒",
            OnContent = "开启",
            OffContent = "关闭",
        };
        var fitCombo = new ComboBox
        {
            Header = "导入图片默认构图",
            HorizontalAlignment = HorizontalAlignment.Stretch,
        };
        fitCombo.Items.Add(new ComboBoxItem { Content = "铺满画布（推荐）", Tag = "cover" });
        fitCombo.Items.Add(new ComboBoxItem { Content = "完整适应", Tag = "contain" });

        var bleedCombo = new ComboBox
        {
            Header = "默认自动补出血",
            HorizontalAlignment = HorizontalAlignment.Stretch,
        };
        bleedCombo.Items.Add(new ComboBoxItem { Content = "关闭（按原图）", Tag = "none" });
        bleedCombo.Items.Add(new ComboBoxItem { Content = "镜像补出血", Tag = "mirror" });
        bleedCombo.Items.Add(new ComboBoxItem { Content = "边缘延展", Tag = "edge" });

        var videoAudioToggle = new ToggleSwitch
        {
            Header = "动态视频附带合成音效轨",
            OnContent = "包含",
            OffContent = "静音",
        };

        var exportPanel = new StackPanel
        {
            Spacing = 12,
            Visibility = Visibility.Collapsed,
            Children =
            {
                preflightToggle,
                new TextBlock
                {
                    Text = "开启后，当分辨率、出血或安全区存在提醒项时，导出印刷稿 PNG 前会先弹出印前检查确认。",
                    FontSize = 12,
                    Opacity = 0.68,
                    TextWrapping = TextWrapping.Wrap,
                    Margin = new Thickness(0, -6, 0, 0),
                },
                MakeDivider(),
                fitCombo,
                bleedCombo,
                MakeDivider(),
                videoAudioToggle,
                new TextBlock
                {
                    Text = "为 6 秒互动动态 MP4 合成 48 kHz AAC 材质音效。",
                    FontSize = 12,
                    Opacity = 0.68,
                },
            },
        };

        // --- Tab 3: AI Assistant ---
        var aiConfig = MerchAIConfig.Load();
        var aiDot = new Ellipse
        {
            Width = 8,
            Height = 8,
            VerticalAlignment = VerticalAlignment.Center,
        };
        var aiStateLabel = new TextBlock { FontSize = 13, VerticalAlignment = VerticalAlignment.Center };
        var apiKeyBox = new PasswordBox
        {
            Header = "API Key",
            PlaceholderText = "API Key (sk-...)",
            Password = aiConfig.ApiKey,
        };
        var baseUrlBox = new TextBox
        {
            Header = "Base URL",
            PlaceholderText = MerchAIAgent.DefaultBaseUrl,
            Text = aiConfig.BaseUrl,
        };
        var modelBox = new TextBox
        {
            Header = "Model",
            PlaceholderText = MerchAIAgent.DefaultModel,
            Text = aiConfig.Model,
        };
        var aiStatusText = new TextBlock
        {
            FontSize = 12,
            Opacity = 0.75,
            TextWrapping = TextWrapping.Wrap,
        };
        var deepSeekPresetBtn = new Button { Content = "DeepSeek" };
        var openAiPresetBtn = new Button { Content = "OpenAI" };
        var saveAiBtn = new Button { Content = "保存云端配置" };
        var clearAiBtn = new Button { Content = "清除 Key" };

        void UpdateAiStatusBadge()
        {
            bool hasKey = !string.IsNullOrWhiteSpace(aiConfig.ApiKey);
            aiDot.Fill = new SolidColorBrush(hasKey
                ? Windows.UI.Color.FromArgb(255, 52, 199, 89)
                : Windows.UI.Color.FromArgb(140, 142, 142, 147));
            aiStateLabel.Text = hasKey ? "已配置云端模型" : "仅本地离线规则";
            clearAiBtn.Visibility = hasKey ? Visibility.Visible : Visibility.Collapsed;
        }
        UpdateAiStatusBadge();

        deepSeekPresetBtn.Click += (_, _) =>
        {
            baseUrlBox.Text = "https://api.deepseek.com/chat/completions";
            modelBox.Text = "deepseek-chat";
            aiStatusText.Text = "已填入 DeepSeek 默认配置，点击「保存云端配置」生效。";
        };
        openAiPresetBtn.Click += (_, _) =>
        {
            baseUrlBox.Text = "https://api.openai.com/v1/chat/completions";
            modelBox.Text = "gpt-4o-mini";
            aiStatusText.Text = "已填入 OpenAI 默认配置，点击「保存云端配置」生效。";
        };
        saveAiBtn.Click += (_, _) =>
        {
            string url = string.IsNullOrWhiteSpace(baseUrlBox.Text) ? MerchAIAgent.DefaultBaseUrl : baseUrlBox.Text.Trim();
            if (!Uri.TryCreate(url, UriKind.Absolute, out var uri) ||
                (uri.Scheme != Uri.UriSchemeHttp && uri.Scheme != Uri.UriSchemeHttps) ||
                string.IsNullOrWhiteSpace(uri.Host))
            {
                aiStatusText.Text = "Base URL 格式无效，请输入有效的 http(s) 地址。";
                return;
            }
            string model = string.IsNullOrWhiteSpace(modelBox.Text) ? MerchAIAgent.DefaultModel : modelBox.Text.Trim();
            aiConfig.ApiKey = apiKeyBox.Password.Trim();
            aiConfig.BaseUrl = url;
            aiConfig.Model = model;
            aiConfig.Save();
            baseUrlBox.Text = url;
            modelBox.Text = model;
            UpdateAiStatusBadge();
            aiStatusText.Text = string.IsNullOrWhiteSpace(aiConfig.ApiKey)
                ? "已保存服务地址与模型（尚未填写 API Key）。"
                : "已保存云端模型配置。";
        };
        clearAiBtn.Click += (_, _) =>
        {
            aiConfig.ApiKey = "";
            apiKeyBox.Password = "";
            aiConfig.Save();
            UpdateAiStatusBadge();
            aiStatusText.Text = "已清除云端 API Key，切换回仅本地离线规则模式。";
        };

        var aiPanel = new StackPanel
        {
            Spacing = 10,
            Visibility = Visibility.Collapsed,
            Children =
            {
                new StackPanel
                {
                    Orientation = Orientation.Horizontal,
                    Spacing = 8,
                    Children = { aiDot, aiStateLabel },
                },
                new StackPanel
                {
                    Orientation = Orientation.Horizontal,
                    Spacing = 8,
                    Children =
                    {
                        new TextBlock { Text = "快速填入", FontSize = 12, Opacity = 0.72, VerticalAlignment = VerticalAlignment.Center },
                        deepSeekPresetBtn,
                        openAiPresetBtn,
                    },
                },
                apiKeyBox,
                baseUrlBox,
                modelBox,
                new StackPanel
                {
                    Orientation = Orientation.Horizontal,
                    Spacing = 8,
                    Children = { saveAiBtn, clearAiBtn },
                },
                aiStatusText,
                new TextBlock
                {
                    Text = "不配置 API Key 也可正常使用本地离线规则引擎。支持 DeepSeek 与 OpenAI 兼容接口。",
                    FontSize = 12,
                    Opacity = 0.66,
                    TextWrapping = TextWrapping.Wrap,
                },
            },
        };

        // --- Sync Controls from Preferences ---
        static void SelectComboByTag(ComboBox combo, string tag)
        {
            foreach (var item in combo.Items)
            {
                if (item is ComboBoxItem cbi && cbi.Tag as string == tag)
                {
                    combo.SelectedItem = cbi;
                    return;
                }
            }
            if (combo.Items.Count > 0) combo.SelectedIndex = 0;
        }

        void SyncControls()
        {
            suppressing = true;
            SelectComboByTag(appearanceCombo, prefs.AppearanceMode);
            soundToggle.IsOn = prefs.SoundFeedbackEnabled;
            guidesToggle.IsOn = prefs.ShowGestureGuides;
            preflightToggle.IsOn = prefs.PreflightGateOnPrintExport;
            SelectComboByTag(fitCombo, prefs.DefaultImportFitMode);
            SelectComboByTag(bleedCombo, prefs.DefaultBleedFillMode);
            videoAudioToggle.IsOn = prefs.IncludeAudioInVideoExport;
            suppressing = false;
        }
        SyncControls();

        // --- Wire Event Handlers ---
        appearanceCombo.SelectionChanged += (_, _) =>
        {
            if (suppressing) return;
            string mode = (appearanceCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "system";
            prefs.AppearanceMode = MerchPreferencesStore.NormalizeAppearanceMode(mode);
            prefs.Save();
            var nextTheme = onAppearanceChanged(prefs.AppearanceMode);
            if (dialog is not null)
            {
                dialog.RequestedTheme = nextTheme;
            }
        };
        soundToggle.Toggled += (_, _) =>
        {
            if (suppressing) return;
            prefs.SoundFeedbackEnabled = soundToggle.IsOn;
            prefs.Save();
            onSoundFeedbackChanged(soundToggle.IsOn);
        };
        guidesToggle.Toggled += (_, _) =>
        {
            if (suppressing) return;
            prefs.ShowGestureGuides = guidesToggle.IsOn;
            prefs.Save();
            onShowGestureGuidesChanged(guidesToggle.IsOn);
        };
        resetGuidesBtn.Click += (_, _) =>
        {
            onResetGuides();
            resetGuidesHint.Visibility = Visibility.Visible;
            guidesToggle.IsOn = true;
        };
        replayGuideBtn.Click += (_, _) =>
        {
            replayHelpAfterClose = true;
            dialog?.Hide();
        };
        resetDefaultsBtn.Click += (_, _) =>
        {
            resetDefaultsBtn.Visibility = Visibility.Collapsed;
            confirmResetRow.Visibility = Visibility.Visible;
        };
        cancelResetBtn.Click += (_, _) =>
        {
            confirmResetRow.Visibility = Visibility.Collapsed;
            resetDefaultsBtn.Visibility = Visibility.Visible;
        };
        confirmResetBtn.Click += (_, _) =>
        {
            confirmResetRow.Visibility = Visibility.Collapsed;
            resetDefaultsBtn.Visibility = Visibility.Visible;
            resetGuidesHint.Visibility = Visibility.Collapsed;
            onResetAllDefaults();
            SyncControls();
            if (dialog is not null)
            {
                dialog.RequestedTheme = onAppearanceChanged(prefs.AppearanceMode);
            }
        };
        preflightToggle.Toggled += (_, _) =>
        {
            if (suppressing) return;
            prefs.PreflightGateOnPrintExport = preflightToggle.IsOn;
            prefs.Save();
        };
        fitCombo.SelectionChanged += (_, _) =>
        {
            if (suppressing) return;
            string fit = (fitCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "cover";
            prefs.DefaultImportFitMode = MerchPreferencesStore.NormalizeImportFitMode(fit);
            prefs.Save();
        };
        bleedCombo.SelectionChanged += (_, _) =>
        {
            if (suppressing) return;
            string bf = (bleedCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "none";
            prefs.DefaultBleedFillMode = MerchPreferencesStore.NormalizeBleedFillMode(bf);
            prefs.Save();
        };
        videoAudioToggle.Toggled += (_, _) =>
        {
            if (suppressing) return;
            prefs.IncludeAudioInVideoExport = videoAudioToggle.IsOn;
            prefs.Save();
        };

        void ShowTab(string tab)
        {
            generalPanel.Visibility = tab == "general" ? Visibility.Visible : Visibility.Collapsed;
            exportPanel.Visibility = tab == "export" ? Visibility.Visible : Visibility.Collapsed;
            aiPanel.Visibility = tab == "ai" ? Visibility.Visible : Visibility.Collapsed;
        }

        selector.SelectionChanged += (s, _) =>
        {
            if (s.SelectedItem?.Tag is string tag) ShowTab(tag);
        };
        selector.SelectedItem = initialTab switch
        {
            "export" => tabExport,
            "ai" => tabAi,
            _ => tabGeneral,
        };
        ShowTab(initialTab);

        var scroll = new ScrollViewer
        {
            VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            MaxHeight = 460,
            Content = new StackPanel
            {
                Children = { generalPanel, exportPanel, aiPanel },
            },
        };

        var root = new StackPanel
        {
            MinWidth = 460,
            Spacing = 6,
            Children = { selector, scroll },
        };

        dialog = new ContentDialog
        {
            Title = "设置",
            Content = root,
            CloseButtonText = "完成",
            DefaultButton = ContentDialogButton.Close,
            RequestedTheme = currentTheme,
            XamlRoot = xamlRoot,
        };

        await dialog.ShowAsync();

        if (replayHelpAfterClose)
        {
            onReplayHelpGuide();
        }
    }
}
