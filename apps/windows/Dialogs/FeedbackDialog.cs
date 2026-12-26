using System.Buffers;
using System.Text;
using System.Text.Json;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using SaierWin.Models;
using SaierWin.Services;
using Windows.ApplicationModel.DataTransfer;
using Yunle.Support;

namespace SaierWin.Dialogs;

/// <summary>
/// Fluent 2 in-app feedback dialog wired directly to YunLeFun Support private tickets
/// via the shared Yunle.Support client with optional redacted schema v2 error logs and diagnostics attachment.
/// </summary>
internal static class FeedbackDialog
{
    private const string ProductId = "saier";
    private const string Source = "saier-windows";
    private static readonly SupportFeedbackClient SupportClient = new();
    public static async Task ShowAsync(
        XamlRoot xamlRoot,
        StudioSnapshot? snapshot,
        StudioSession session,
        bool presetCrash = false)
    {
        string version = !string.IsNullOrWhiteSpace(snapshot?.Update.CurrentVersion)
            ? snapshot!.Update.CurrentVersion.TrimStart('v')
            : "0.1.0";
        string diagnosticsJson = session.CollectDiagnosticsV2Json(version);
        string prettyDiagnostics = FormatPrettyJson(diagnosticsJson);

        SupportFeedbackSession? feedbackSession = null;
        SupportFeedbackReceipt? receipt = null;
        string idempotencyKey = Guid.NewGuid().ToString("D");
        string? lastSubmitFingerprint = null;
        bool busy = false;
        bool diagnosticsAttached = false;

        var root = new StackPanel { Spacing = 12, MinWidth = 460, MaxWidth = 540 };
        var formPanel = new StackPanel { Spacing = 12 };
        var successPanel = new StackPanel { Spacing = 12, Visibility = Visibility.Collapsed };

        var statusBar = new InfoBar { IsOpen = false, IsClosable = false };

        var categoryBox = new ComboBox
        {
            Header = "反馈类型",
            HorizontalAlignment = HorizontalAlignment.Stretch,
        };
        categoryBox.Items.Add(new ComboBoxItem { Content = "遇到问题（Bug / 崩溃 / 压感异常）", Tag = "problem" });
        categoryBox.Items.Add(new ComboBoxItem { Content = "功能建议", Tag = "suggestion" });
        categoryBox.Items.Add(new ComboBoxItem { Content = "其他", Tag = "other" });
        categoryBox.SelectedIndex = 0;

        string initialDesc = presetCrash && !string.IsNullOrWhiteSpace(snapshot?.PendingCrashSummary)
            ? $"软件上次异常退出：\n{snapshot!.PendingCrashSummary}\n\n操作步骤：\n"
            : "";
        var descriptionBox = new TextBox
        {
            Header = "问题描述（5–4000 字）",
            PlaceholderText = "请描述操作步骤、预期效果与实际现象。无需粘贴密码或隐私信息。",
            AcceptsReturn = true,
            TextWrapping = TextWrapping.Wrap,
            MinHeight = 110,
            MaxHeight = 200,
            MaxLength = 4000,
            Text = initialDesc,
        };
        ScrollViewer.SetVerticalScrollBarVisibility(descriptionBox, ScrollBarVisibility.Auto);

        var countText = new TextBlock
        {
            Text = $"{descriptionBox.Text.Trim().Length} / 4000",
            FontSize = 11,
            Opacity = 0.65,
            HorizontalAlignment = HorizontalAlignment.Right,
        };

        var contactGrid = new Grid { ColumnSpacing = 8 };
        contactGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(120) });
        contactGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });

        var contactChannelBox = new ComboBox
        {
            Header = "联系方式（选填）",
            HorizontalAlignment = HorizontalAlignment.Stretch,
        };
        contactChannelBox.Items.Add(new ComboBoxItem { Content = "不留联系方式", Tag = "none" });
        contactChannelBox.Items.Add(new ComboBoxItem { Content = "邮箱", Tag = "email" });
        contactChannelBox.Items.Add(new ComboBoxItem { Content = "微信", Tag = "wechat" });
        contactChannelBox.SelectedIndex = 0;

        var contactValueBox = new TextBox
        {
            Header = " ",
            PlaceholderText = "方便我们回访问题处理进展",
            IsEnabled = false,
            MaxLength = 100,
        };
        Grid.SetColumn(contactChannelBox, 0);
        Grid.SetColumn(contactValueBox, 1);
        contactGrid.Children.Add(contactChannelBox);
        contactGrid.Children.Add(contactValueBox);

        var attachDiagnosticsBox = new CheckBox
        {
            Content = "自动附带脱敏后的应用错误日志与设备诊断（不含画作内容）",
            IsChecked = true,
        };

        var previewExpander = new Expander
        {
            Header = "查看即将附带的诊断信息预览",
            HorizontalAlignment = HorizontalAlignment.Stretch,
            HorizontalContentAlignment = HorizontalAlignment.Stretch,
            Content = new ScrollViewer
            {
                MaxHeight = 160,
                VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
                HorizontalScrollBarVisibility = ScrollBarVisibility.Auto,
                Content = new TextBox
                {
                    Text = prettyDiagnostics,
                    IsReadOnly = true,
                    AcceptsReturn = true,
                    FontFamily = new FontFamily("Consolas"),
                    FontSize = 11,
                    BorderThickness = new Thickness(0),
                },
            },
        };

        var hintText = new TextBlock
        {
            Text = "以访客身份私密提交至云乐坊支持中心。诊断日志仅保留 7 天，用于排查与修复问题。",
            FontSize = 11.5,
            Opacity = 0.72,
            TextWrapping = TextWrapping.Wrap,
        };

        var webFallbackBtn = new HyperlinkButton
        {
            Content = "导出诊断包并打开网页支持中心",
            Padding = new Thickness(0),
            FontSize = 12,
        };
        webFallbackBtn.Click += (_, _) =>
        {
            string exportPath = Path.Combine(
                Environment.GetEnvironmentVariable("SAIER_APP_DATA_DIR") is { Length: > 0 } dir
                    ? dir
                    : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "Saier"),
                "logs",
                $"saier-diagnostics-{DateTimeOffset.UtcNow.ToUnixTimeSeconds()}.json");
            session.ExportDiagnosticsFile(exportPath);
            AboutDialog.OpenExternalUrl(SupportFeedbackClient.BuildWebSupportUrl(ProductId, Source, version, presetCrash ? "desktop_crash" : null));
        };

        formPanel.Children.Add(categoryBox);
        formPanel.Children.Add(descriptionBox);
        formPanel.Children.Add(countText);
        formPanel.Children.Add(contactGrid);
        formPanel.Children.Add(attachDiagnosticsBox);
        formPanel.Children.Add(previewExpander);
        formPanel.Children.Add(hintText);
        formPanel.Children.Add(webFallbackBtn);

        // Success view controls
        var ticketIdText = new TextBlock { FontFamily = new FontFamily("Consolas"), FontSize = 13, IsTextSelectionEnabled = true };
        var ticketLinkRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        var openTicketBtn = new Button { Content = "打开私密工单" };
        var copyTicketBtn = new Button { Content = "复制工单链接" };
        var retryDiagBtn = new Button { Content = "重试上传诊断日志", Visibility = Visibility.Collapsed };
        var privacyNote = new TextBlock
        {
            Text = "请保存此私密工单链接以查看回复与补充信息。任何持有链接的人都可以查看该工单，请勿公开转发。",
            FontSize = 11.5,
            Opacity = 0.75,
            TextWrapping = TextWrapping.Wrap,
        };
        ticketLinkRow.Children.Add(openTicketBtn);
        ticketLinkRow.Children.Add(copyTicketBtn);
        ticketLinkRow.Children.Add(retryDiagBtn);
        successPanel.Children.Add(new TextBlock { Text = "反馈已提交至云乐坊支持中心", FontSize = 15, FontWeight = FontWeights.SemiBold });
        successPanel.Children.Add(ticketIdText);
        successPanel.Children.Add(ticketLinkRow);
        successPanel.Children.Add(privacyNote);

        root.Children.Add(statusBar);
        root.Children.Add(formPanel);
        root.Children.Add(successPanel);

        var dialog = new ContentDialog
        {
            XamlRoot = xamlRoot,
            Title = presetCrash ? "反馈崩溃问题" : "反馈问题 / 联系支持中心",
            Content = new ScrollViewer
            {
                Content = root,
                MaxHeight = 560,
                VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            },
            PrimaryButtonText = "提交反馈",
            CloseButtonText = "关闭",
            DefaultButton = ContentDialogButton.Primary,
            IsPrimaryButtonEnabled = descriptionBox.Text.Trim().Length >= 5,
        };

        void UpdatePrimaryEnabled()
        {
            if (receipt is not null)
            {
                dialog.IsPrimaryButtonEnabled = false;
                return;
            }
            dialog.IsPrimaryButtonEnabled = !busy && descriptionBox.Text.Trim().Length >= 5;
        }

        categoryBox.SelectionChanged += (_, _) =>
        {
            string cat = (categoryBox.SelectedItem as ComboBoxItem)?.Tag as string ?? "problem";
            if (cat != "problem") attachDiagnosticsBox.IsChecked = false;
            else attachDiagnosticsBox.IsChecked = true;
            previewExpander.Visibility = attachDiagnosticsBox.IsChecked == true ? Visibility.Visible : Visibility.Collapsed;
        };
        attachDiagnosticsBox.Checked += (_, _) => previewExpander.Visibility = Visibility.Visible;
        attachDiagnosticsBox.Unchecked += (_, _) => previewExpander.Visibility = Visibility.Collapsed;
        contactChannelBox.SelectionChanged += (_, _) =>
        {
            string channel = (contactChannelBox.SelectedItem as ComboBoxItem)?.Tag as string ?? "none";
            contactValueBox.IsEnabled = channel != "none";
            if (channel == "none") contactValueBox.Text = "";
        };
        descriptionBox.TextChanged += (_, _) =>
        {
            countText.Text = $"{descriptionBox.Text.Trim().Length} / 4000";
            UpdatePrimaryEnabled();
        };

        openTicketBtn.Click += (_, _) =>
        {
            if (SupportFeedbackClient.IsSafeTicketUrl(receipt?.TicketUrl, receipt?.TicketId, requiringGuestAccess: true))
            {
                AboutDialog.OpenExternalUrl(receipt!.TicketUrl!);
            }
        };
        copyTicketBtn.Click += (_, _) =>
        {
            if (SupportFeedbackClient.IsSafeTicketUrl(receipt?.TicketUrl, receipt?.TicketId, requiringGuestAccess: true))
            {
                var pkg = new DataPackage();
                pkg.SetText(receipt!.TicketUrl!);
                Clipboard.SetContent(pkg);
                statusBar.Severity = InfoBarSeverity.Success;
                statusBar.Message = "已复制私密工单链接。";
                statusBar.IsOpen = true;
            }
        };

        async Task UploadDiagnosticsIfNeededAsync()
        {
            if (feedbackSession is null || receipt?.TicketId is null || diagnosticsAttached || attachDiagnosticsBox.IsChecked != true)
                return;
            if (string.IsNullOrWhiteSpace(diagnosticsJson))
                return;
            await SupportClient.AttachDiagnosticsJsonAsync(feedbackSession, receipt.TicketId, diagnosticsJson);
            diagnosticsAttached = true;
            retryDiagBtn.Visibility = Visibility.Collapsed;
        }

        retryDiagBtn.Click += async (_, _) =>
        {
            if (busy) return;
            busy = true;
            retryDiagBtn.IsEnabled = false;
            try
            {
                await UploadDiagnosticsIfNeededAsync();
                statusBar.Severity = InfoBarSeverity.Success;
                statusBar.Message = "诊断日志已成功附带至工单。";
                statusBar.IsOpen = true;
            }
            catch (Exception ex)
            {
                StudioSession.RecordLog("warn", "support.diagnostics", ex.Message);
                statusBar.Severity = InfoBarSeverity.Warning;
                statusBar.Message = $"诊断日志仍未上传成功：{ex.Message}";
                statusBar.IsOpen = true;
            }
            finally
            {
                retryDiagBtn.IsEnabled = true;
                busy = false;
            }
        };

        dialog.PrimaryButtonClick += async (_, args) =>
        {
            if (busy || receipt is not null)
            {
                args.Cancel = true;
                return;
            }
            args.Cancel = true;
            var deferral = args.GetDeferral();
            busy = true;
            dialog.IsPrimaryButtonEnabled = false;
            statusBar.IsOpen = false;
            try
            {
                string category = (categoryBox.SelectedItem as ComboBoxItem)?.Tag as string ?? "problem";
                string desc = descriptionBox.Text.Trim();
                string channel = (contactChannelBox.SelectedItem as ComboBoxItem)?.Tag as string ?? "none";
                string contactVal = contactValueBox.Text.Trim();
                if (channel == "email" && !string.IsNullOrWhiteSpace(contactVal))
                {
                    int atIdx = contactVal.IndexOf('@');
                    int dotIdx = atIdx > 0 ? contactVal.IndexOf('.', atIdx + 2) : -1;
                    if (atIdx <= 0 || dotIdx <= atIdx + 1 || dotIdx >= contactVal.Length - 1 || contactVal.Contains(' '))
                    {
                        statusBar.Severity = InfoBarSeverity.Warning;
                        statusBar.Message = "请输入有效的邮箱地址，或切换为「不留联系方式」。";
                        statusBar.IsOpen = true;
                        return;
                    }
                }
                SupportFeedbackContact? contact = channel != "none" && !string.IsNullOrWhiteSpace(contactVal)
                    ? new SupportFeedbackContact(channel, contactVal)
                    : null;
                string fingerprint = $"{category}|{desc}|{channel}|{contactVal}";
                if (lastSubmitFingerprint != fingerprint)
                {
                    idempotencyKey = Guid.NewGuid().ToString("D");
                    lastSubmitFingerprint = fingerprint;
                }

                feedbackSession ??= await SupportClient.ConnectGuestAsync();
                var req = new SupportFeedbackSubmission(
                    ProductId,
                    category,
                    desc,
                    contact,
                    new SupportFeedbackContext(Source, version));
                receipt = await SupportClient.SubmitPrivateFeedbackAsync(feedbackSession, req, idempotencyKey);

                if (presetCrash) session.DismissCrashNotice();

                ticketIdText.Text = $"工单编号：{receipt.TicketId ?? receipt.Id}";
                bool hasSafeUrl = SupportFeedbackClient.IsSafeTicketUrl(receipt.TicketUrl, receipt.TicketId, requiringGuestAccess: true);
                openTicketBtn.Visibility = hasSafeUrl ? Visibility.Visible : Visibility.Collapsed;
                copyTicketBtn.Visibility = hasSafeUrl ? Visibility.Visible : Visibility.Collapsed;
                formPanel.Visibility = Visibility.Collapsed;
                successPanel.Visibility = Visibility.Visible;
                dialog.PrimaryButtonText = "";

                if (attachDiagnosticsBox.IsChecked == true && !string.IsNullOrWhiteSpace(receipt.TicketId))
                {
                    try
                    {
                        await UploadDiagnosticsIfNeededAsync();
                        statusBar.Severity = InfoBarSeverity.Success;
                        statusBar.Message = "反馈与脱敏诊断日志已成功发送。";
                        statusBar.IsOpen = true;
                    }
                    catch (Exception diagEx)
                    {
                        StudioSession.RecordLog("warn", "support.diagnostics", diagEx.Message);
                        retryDiagBtn.Visibility = Visibility.Visible;
                        statusBar.Severity = InfoBarSeverity.Warning;
                        statusBar.Message = "工单已创建，但诊断日志上传未完成，可点击「重试上传诊断日志」。";
                        statusBar.IsOpen = true;
                    }
                }
                else
                {
                    statusBar.Severity = InfoBarSeverity.Success;
                    statusBar.Message = "反馈已发送。";
                    statusBar.IsOpen = true;
                }
            }
            catch (System.Net.Http.HttpRequestException ex)
            {
                StudioSession.RecordLog("warn", "support.submit", ex.Message);
                statusBar.Severity = InfoBarSeverity.Error;
                statusBar.Message = "无法连接云乐坊支持中心，请检查网络，或点击下方导出诊断包改用网页提交。";
                statusBar.IsOpen = true;
            }
            catch (TaskCanceledException ex)
            {
                StudioSession.RecordLog("warn", "support.submit", ex.Message);
                statusBar.Severity = InfoBarSeverity.Error;
                statusBar.Message = "请求超时，请保留当前内容后重试。";
                statusBar.IsOpen = true;
            }
            catch (Exception ex)
            {
                StudioSession.RecordLog("warn", "support.submit", ex.Message);
                statusBar.Severity = InfoBarSeverity.Error;
                statusBar.Message = $"{ex.Message}（可点击下方链接导出诊断包并改用网页提交）";
                statusBar.IsOpen = true;
            }
            finally
            {
                busy = false;
                UpdatePrimaryEnabled();
                deferral.Complete();
            }
        };

        await dialog.ShowAsync();
    }

    private static string FormatPrettyJson(string json)
    {
        if (string.IsNullOrWhiteSpace(json)) return "{}";
        try
        {
            using var doc = JsonDocument.Parse(json);
            var buffer = new ArrayBufferWriter<byte>();
            using (var writer = new Utf8JsonWriter(buffer, new JsonWriterOptions { Indented = true }))
            {
                doc.WriteTo(writer);
            }
            return Encoding.UTF8.GetString(buffer.WrittenSpan);
        }
        catch
        {
            return json;
        }
    }
}
