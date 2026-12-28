using System.Runtime.InteropServices.WindowsRuntime;
using System.Text;
using Microsoft.UI.Composition.SystemBackdrops;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Microsoft.UI.Xaml.Shapes;
using SaierMerchWin.Models;
using SaierMerchWin.Services;
using System.Numerics;
using Windows.ApplicationModel.DataTransfer;
using Windows.Foundation;
using Windows.Graphics;
using Windows.Storage;
using Windows.Storage.Pickers;
using Windows.System;
using WinRT.Interop;
using XamlPath = Microsoft.UI.Xaml.Shapes.Path;

namespace SaierMerchWin;

public sealed partial class MainWindow : Window
{
    private readonly MerchSession _session = new();
    private readonly DispatcherTimer _toastTimer = new() { Interval = TimeSpan.FromSeconds(3.5) };
    private readonly string? _initialFilePath;
    private bool _syncingUi = true;
    private bool _needsRedraw;
    private bool _isDragging;
    private Point _lastPointerPos;
    private long _lastTickTicks;
    private string _categoryFilter = "all";
    private int _toastUndoSteps;
    private bool _isExportingVideo;

    public MainWindow(string? initialFilePath = null)
    {
        _initialFilePath = initialFilePath;
        InitializeComponent();
        AppWindow.TitleBar.ExtendsContentIntoTitleBar = true;
        SetTitleBar(AppTitleBar);
        AppWindow.Resize(new SizeInt32(1380, 860));
        TryApplyAppWindowIcon();
        TryApplyMicaBackdrop();
        LoadAppLogo();
        SetupFloatingHudShadows();

        // Also fix initial caption button contrast immediately at startup before first SyncUiFromState
        AppTitleBar.SizeChanged += (_, _) => UpdateTitleBarRightInset();
        UpdateTitleBarRightInset();
        ApplyTitleBarTheme(false);

        _session.StateChanged += SyncUiFromState;
        _session.NeedsRedraw += () =>
        {
            _needsRedraw = true;
            if (_session.RenderFrame())
            {
                _needsRedraw = false;
            }
        };
        _toastTimer.Tick += (_, _) =>
        {
            _toastTimer.Stop();
            ToastBanner.Visibility = Visibility.Collapsed;
            _toastUndoSteps = 0;
        };

        DxStagePanel.Loaded += OnStageLoaded;
        DxStagePanel.SizeChanged += OnStageSizeChanged;
        DxStagePanel.CompositionScaleChanged += OnStageScaleChanged;
        DxStagePanel.Unloaded += (_, _) => _session.DetachSurface();
        Activated += (_, _) => _needsRedraw = true;
        VisibilityChanged += (_, args) =>
        {
            if (args.Visible)
            {
                _needsRedraw = true;
            }
        };
        Closed += OnWindowClosed;

        CompositionTarget.Rendering += OnCompositionRendering;

        _syncingUi = true;
        ModeSelectorBar.SelectedItem = ModeFlatItem;
        CategorySelectorBar.SelectedItem = CatAllItem;
        CraftHudSelector.SelectedItem = HudGlossItem;
        BoothHudSelector.SelectedItem = HudSakuraItem;
        CompareHudSelector.SelectedItem = HudTiltedItem;
        SceneBox.SelectedIndex = 0;
        PosterShapeBox.SelectedIndex = 0;
        CompareRefBox.SelectedIndex = 0;
        CompareAngleBox.SelectedIndex = 1;
        MotionActionBox.SelectedIndex = 0;
        VideoShapeBox.SelectedIndex = 0;
        _syncingUi = false;

        RefreshTemplateList();
        SyncUiFromState();
        _ = InitializeDemoArtAsync();
    }

    private async Task InitializeDemoArtAsync()
    {
        await _session.LoadDemoSamplesAsync();
        if (!string.IsNullOrWhiteSpace(_initialFilePath) && System.IO.File.Exists(_initialFilePath))
        {
            await OpenExternalFileAsync(_initialFilePath);
            return;
        }
        if (_session.IsDemoMode)
        {
            PosterTitleBox.Text = _session.State.Poster.Title;
            PosterAuthorBox.Text = _session.State.Poster.Author;
            await UploadPosterTextOverlayAsync();
        }
        SyncUiFromState();
    }

    public void BringToForeground()
    {
        if (AppWindow.Presenter is Microsoft.UI.Windowing.OverlappedPresenter presenter &&
            presenter.State == Microsoft.UI.Windowing.OverlappedPresenterState.Minimized)
        {
            presenter.Restore();
        }
        Activate();
    }

    public async Task OpenExternalFileAsync(string filePath)
    {
        if (string.IsNullOrWhiteSpace(filePath) || !System.IO.File.Exists(filePath))
        {
            return;
        }

        string ext = System.IO.Path.GetExtension(filePath);
        if (string.Equals(ext, ".saiermerch", StringComparison.OrdinalIgnoreCase))
        {
            byte[] bytes = await System.IO.File.ReadAllBytesAsync(filePath);
            if (_session.LoadProjectBytes(bytes))
            {
                PosterTitleBox.Text = _session.State.Poster.Title;
                PosterAuthorBox.Text = _session.State.Poster.Author;
                await UploadPosterTextOverlayAsync();
                SyncUiFromState();
                ShowToast($"已打开 {System.IO.Path.GetFileName(filePath)}");
            }
            return;
        }

        if (string.Equals(ext, ".png", StringComparison.OrdinalIgnoreCase) ||
            string.Equals(ext, ".jpg", StringComparison.OrdinalIgnoreCase) ||
            string.Equals(ext, ".jpeg", StringComparison.OrdinalIgnoreCase) ||
            string.Equals(ext, ".webp", StringComparison.OrdinalIgnoreCase))
        {
            var file = await StorageFile.GetFileFromPathAsync(filePath);
            if (await _session.ImportImageFileAsync(file))
            {
                ShowToast($"已导入 {file.Name}");
            }
        }
    }

    private void TryApplyAppWindowIcon()
    {
        try
        {
            string iconPath = System.IO.Path.Combine(AppContext.BaseDirectory, "AppIcon.ico");
            if (System.IO.File.Exists(iconPath))
            {
                AppWindow.SetIcon(iconPath);
            }
        }
        catch
        {
            // Ignore icon loading errors in dev environments.
        }
    }

    private void OnWindowClosed(object sender, WindowEventArgs args)
    {
        _toastTimer.Stop();
        CompositionTarget.Rendering -= OnCompositionRendering;
        if (Application.Current is App app)
        {
            app.ShutdownSingleInstance();
        }
        _session.Dispose();
    }

    private void TryApplyMicaBackdrop()
    {
        try
        {
            SystemBackdrop = new MicaBackdrop { Kind = MicaKind.BaseAlt };
        }
        catch
        {
            // Fallback gracefully on Windows 10 builds without Mica support.
            if (Application.Current.Resources.TryGetValue("ApplicationPageBackgroundThemeBrush", out object? fallback) && fallback is Brush b)
            {
                RootGrid.Background = b;
            }
        }
    }

    private void LoadAppLogo()
    {
        try
        {
            string logoPath = System.IO.Path.Combine(AppContext.BaseDirectory, "AppLogo.png");
            if (System.IO.File.Exists(logoPath))
            {
                AppLogoImage.Source = new BitmapImage(new Uri(logoPath));
            }
        }
        catch
        {
            // Ignore missing logo in dev edge cases.
        }
    }

    private void SetupFloatingHudShadows()
    {
        var shadow = new ThemeShadow();
        shadow.Receivers.Add(StageHost);
        foreach (var hud in new UIElement[] { ToastBanner, FlatHud, CraftHud, BoothHud, CompareHud, MotionBar })
        {
            hud.Shadow = shadow;
            hud.Translation = new Vector3(0, 0, 24);
        }
    }

    private void ApplyTitleBarTheme(bool dark)
    {
        var tb = AppWindow.TitleBar;
        if (dark)
        {
            tb.ButtonBackgroundColor = Microsoft.UI.Colors.Transparent;
            tb.ButtonInactiveBackgroundColor = Microsoft.UI.Colors.Transparent;
            tb.ButtonForegroundColor = Microsoft.UI.ColorHelper.FromArgb(255, 232, 236, 244);
            tb.ButtonInactiveForegroundColor = Microsoft.UI.ColorHelper.FromArgb(160, 232, 236, 244);
            tb.ButtonHoverBackgroundColor = Microsoft.UI.ColorHelper.FromArgb(32, 255, 255, 255);
            tb.ButtonHoverForegroundColor = Microsoft.UI.Colors.White;
            tb.ButtonPressedBackgroundColor = Microsoft.UI.ColorHelper.FromArgb(52, 255, 255, 255);
            tb.ButtonPressedForegroundColor = Microsoft.UI.Colors.White;
        }
        else
        {
            tb.ButtonBackgroundColor = Microsoft.UI.Colors.Transparent;
            tb.ButtonInactiveBackgroundColor = Microsoft.UI.Colors.Transparent;
            tb.ButtonForegroundColor = Microsoft.UI.ColorHelper.FromArgb(255, 28, 32, 40);
            tb.ButtonInactiveForegroundColor = Microsoft.UI.ColorHelper.FromArgb(150, 28, 32, 40);
            tb.ButtonHoverBackgroundColor = Microsoft.UI.ColorHelper.FromArgb(22, 0, 0, 0);
            tb.ButtonHoverForegroundColor = Microsoft.UI.Colors.Black;
            tb.ButtonPressedBackgroundColor = Microsoft.UI.ColorHelper.FromArgb(40, 0, 0, 0);
            tb.ButtonPressedForegroundColor = Microsoft.UI.Colors.Black;
        }
    }

    private void UpdateTitleBarRightInset()
    {
        double scale = Math.Max(1.0, DxStagePanel.CompositionScaleX);
        double rightInsetLogical = AppWindow.TitleBar.RightInset > 0
            ? Math.Ceiling(AppWindow.TitleBar.RightInset / scale) + 6
            : 144;
        TitleBarActionsPanel.Margin = new Thickness(0, 0, Math.Max(140, rightInsetLogical), 0);
    }

    private (uint PixelW, uint PixelH, float ScaleX, float ScaleY) ComputeStageMetrics()
    {
        float sx = MathF.Max(0.5f, DxStagePanel.CompositionScaleX);
        float sy = MathF.Max(0.5f, DxStagePanel.CompositionScaleY);
        uint pw = (uint)Math.Max(1, Math.Round(DxStagePanel.ActualWidth * sx));
        uint ph = (uint)Math.Max(1, Math.Round(DxStagePanel.ActualHeight * sy));
        return (pw, ph, sx, sy);
    }

    private void EnsureStageAttached()
    {
        var (pw, ph, sx, sy) = ComputeStageMetrics();
        if (pw <= 1 || ph <= 1)
        {
            return;
        }
        if (!_session.IsAttached)
        {
            if (_session.AttachSwapChainPanel(DxStagePanel, pw, ph, sx, sy))
            {
                _needsRedraw = true;
                _ = UploadPosterTextOverlayAsync();
            }
        }
        else
        {
            _session.ResizeViewport(pw, ph, sx, sy);
            _needsRedraw = true;
        }
    }

    private void OnStageLoaded(object sender, RoutedEventArgs e) => EnsureStageAttached();

    private void OnStageSizeChanged(object sender, SizeChangedEventArgs e) => EnsureStageAttached();

    private void OnStageScaleChanged(SwapChainPanel sender, object args) => EnsureStageAttached();

    private void OnCompositionRendering(object? sender, object e)
    {
        long now = Environment.TickCount64;
        double dt = _lastTickTicks > 0 ? Math.Min(0.1, (now - _lastTickTicks) / 1000.0) : 1.0 / 60.0;
        _lastTickTicks = now;

        if (_session.State.ViewMode == "motion" &&
            (_session.State.MotionPlaying || _session.State.Motion.Action == "swing"))
        {
            _session.TickMotion(dt);
        }

        if (_needsRedraw && _session.IsAttached)
        {
            if (_session.RenderFrame())
            {
                _needsRedraw = false;
            }
        }
    }

    private void SyncUiFromState()
    {
        _syncingUi = true;
        var st = _session.State;

        SpecSubtitleText.Text = $"{st.Spec.NameZh} · {(int)Math.Round(st.Spec.TrimWidthMm)}×{(int)Math.Round(st.Spec.TrimHeightMm)} mm · {(int)Math.Round(st.Spec.Dpi)} DPI";
        bool isDark = st.Theme == "dark";
        ThemeLabel.Text = isDark ? "雾白" : "夜间";
        ThemeIcon.Glyph = isDark ? "\uE706" : "\uE708";
        RootGrid.RequestedTheme = isDark ? ElementTheme.Dark : ElementTheme.Light;
        ApplyTitleBarTheme(isDark);

        ModeSelectorBar.SelectedItem = st.ViewMode switch
        {
            "showcase" => ModeShowcaseItem,
            "mockup3d" => ModeMockupItem,
            "booth" => ModeBoothItem,
            "compare" => ModeCompareItem,
            "motion" => ModeMotionItem,
            _ => ModeFlatItem,
        };

        // Active mode inspector header & icon badge
        (InspectorModeHeader.Text, InspectorModeIcon.Glyph) = st.ViewMode switch
        {
            "showcase" => ("实物预览", "\uEB9F"),
            "mockup3d" => ("3D 样机", "\uF158"),
            "booth" => ("同人摊位", "\uE719"),
            "compare" => ("尺寸对比", "\uE8AB"),
            "motion" => ("互动试玩", "\uE768"),
            _ => ("平面设计", "\uE70F"),
        };
        FlatInspector.Visibility = st.ViewMode == "flat" ? Visibility.Visible : Visibility.Collapsed;
        CraftInspector.Visibility = st.ViewMode is "showcase" or "mockup3d" ? Visibility.Visible : Visibility.Collapsed;
        BoothInspector.Visibility = st.ViewMode == "booth" ? Visibility.Visible : Visibility.Collapsed;
        CompareInspector.Visibility = st.ViewMode == "compare" ? Visibility.Visible : Visibility.Collapsed;
        MotionInspector.Visibility = st.ViewMode == "motion" ? Visibility.Visible : Visibility.Collapsed;

        // Contextual floating HUDs
        FlatHud.Visibility = st.ViewMode == "flat" ? Visibility.Visible : Visibility.Collapsed;
        CraftHud.Visibility = st.ViewMode is "showcase" or "mockup3d" ? Visibility.Visible : Visibility.Collapsed;
        BoothHud.Visibility = st.ViewMode == "booth" ? Visibility.Visible : Visibility.Collapsed;
        CompareHud.Visibility = st.ViewMode == "compare" ? Visibility.Visible : Visibility.Collapsed;
        MotionBar.Visibility = st.ViewMode == "motion" ? Visibility.Visible : Visibility.Collapsed;

        // Sidebar artwork & preflight health card
        ArtworkNameLabel.Text = string.IsNullOrWhiteSpace(st.ArtworkName) ? "未导入图稿" : st.ArtworkName;
        ArtworkMetaLabel.Text = _session.IsDemoMode ? "小云示例模式" : $"{st.ArtworkSize[0]}×{st.ArtworkSize[1]} px";
        int issueCount = st.Preflight?.TotalIssueCount ?? 0;
        PreflightTitleLabel.Text = issueCount == 0 ? "印前体检通过" : $"印前提醒 · {issueCount} 项";
        if (st.Preflight is { } pf)
        {
            PreflightSummaryLabel.Text = $"{pf.Resolution.EffectivePpi:F0} PPI · 出血 {pf.Bleed.Mm:F1} mm";
        }
        else
        {
            PreflightSummaryLabel.Text = "点击查看完整检查报告";
        }
        string pfBgKey = issueCount == 0 ? "MerchPreflightOkBg" : "MerchPreflightWarnBg";
        string pfFgKey = issueCount == 0 ? "MerchPreflightOkFg" : "MerchPreflightWarnFg";
        string themeDictKey = isDark ? "Dark" : "Light";
        PreflightStatusIcon.Glyph = issueCount == 0 ? "\uE73E" : "\uE7BA";
        if (Application.Current.Resources.ThemeDictionaries.TryGetValue(themeDictKey, out object? tdObj) &&
            tdObj is ResourceDictionary td)
        {
            if (td.TryGetValue(pfBgKey, out object? bgObj) && bgObj is Brush pfBgBrush)
            {
                PreflightCardBtn.Background = pfBgBrush;
            }
            if (td.TryGetValue(pfFgKey, out object? fgObj) && fgObj is Brush pfFgBrush)
            {
                PreflightStatusIcon.Foreground = pfFgBrush;
            }
        }

        // Transform & Specs
        string scalePct = $"{(int)Math.Round(st.Transform.Scale * 100)}%";
        ScaleLabel.Text = scalePct;
        FlatScaleHudLabel.Text = scalePct;
        ScaleSlider.Value = Math.Clamp(st.Transform.Scale, 0.2, 4.0);
        RotationLabel.Text = $"{(int)Math.Round(st.Transform.Rotation)}°";
        RotationSlider.Value = Math.Clamp(st.Transform.Rotation, -180, 180);

        TrimWidthBox.Value = st.Spec.TrimWidthMm;
        TrimHeightBox.Value = st.Spec.TrimHeightMm;
        BleedBox.Value = st.Spec.BleedMm;
        SafeMarginBox.Value = st.Spec.SafeMarginMm;
        CornerRadiusBox.Visibility = st.Spec.Shape == "rounded_rect" ? Visibility.Visible : Visibility.Collapsed;
        CornerRadiusBox.Value = st.Spec.CornerRadiusMm;
        SpineWidthBox.Visibility = st.Spec.SpineWidthMm is not null ? Visibility.Visible : Visibility.Collapsed;
        if (st.Spec.SpineWidthMm is { } spine) SpineWidthBox.Value = spine;
        PunchHoleRow.Visibility = st.Spec.PunchHoleMm is not null ? Visibility.Visible : Visibility.Collapsed;
        if (st.Spec.PunchHoleMm is { } hole)
        {
            PunchOffsetBox.Value = hole.OffsetTopMm;
            PunchDiameterBox.Value = hole.DiameterMm;
        }
        StandeeSlotRow.Visibility = st.Spec.StandeeSlotMm is not null ? Visibility.Visible : Visibility.Collapsed;
        if (st.Spec.StandeeSlotMm is { } slot)
        {
            SlotWidthBox.Value = slot.WidthMm;
            SlotHeightBox.Value = slot.HeightMm;
        }

        DpiLabel.Text = $"{(int)Math.Round(st.Spec.Dpi)}";
        DpiSlider.Value = Math.Clamp(st.Spec.Dpi, 72, 600);
        TransparentBgCheck.IsChecked = st.Spec.TransparentBackground;
        DieCutCheck.IsChecked = st.DieCutEnabled;
        TrimMaskCheck.IsChecked = st.Spec.ShowTrimMask;
        GuidesVisibleCheck.IsChecked = st.Spec.Visible;
        SoftProofCheck.IsChecked = st.SoftProof;
        CraftSoftProofCheck.IsChecked = st.SoftProof;

        GuideBleedCheck.IsChecked = !st.HiddenGuides.Contains("bleed");
        GuideTrimCheck.IsChecked = !st.HiddenGuides.Contains("trim");
        GuideSafeCheck.IsChecked = !st.HiddenGuides.Contains("safe");
        GuideFoldCheck.IsChecked = !st.HiddenGuides.Contains("fold");
        GuidePunchCheck.IsChecked = !st.HiddenGuides.Contains("punch");
        GuideSlotCheck.IsChecked = !st.HiddenGuides.Contains("slot");

        // Craft & Styling (native 2px accent-ring swatch tiles + SelectorBar HUD)
        SetSwatchSelected(FinishGlossBtn, st.Styling.Finish == "gloss");
        SetSwatchSelected(FinishMatteBtn, st.Styling.Finish == "matte");
        SetSwatchSelected(FinishHoloBtn, st.Styling.Finish == "holo");
        SetSwatchSelected(FoilNoneBtn, st.Styling.Foil == "none");
        SetSwatchSelected(FoilGoldBtn, st.Styling.Foil == "gold");
        SetSwatchSelected(FoilSilverBtn, st.Styling.Foil == "silver");
        SetSwatchSelected(FoilRoseBtn, st.Styling.Foil == "rose");
        CraftHudSelector.SelectedItem = st.Styling.Finish switch
        {
            "matte" => HudMatteItem,
            "holo" => HudHoloItem,
            _ => HudGlossItem,
        };
        HudResetCamBtn.Visibility = st.ViewMode == "mockup3d" ? Visibility.Visible : Visibility.Collapsed;
        YawLabel.Text = $"{(int)Math.Round(st.Styling.Yaw)}°";
        YawSlider.Value = Math.Clamp(st.Styling.Yaw, -45, 45);
        GlossLabel.Text = $"{(int)Math.Round(st.Styling.Gloss)}%";
        GlossSlider.Value = Math.Clamp(st.Styling.Gloss, 0, 100);
        ShadowCheck.IsChecked = st.Styling.Shadow;
        RingCheck.IsChecked = st.Styling.Ring;
        ClearFoilBtn.Visibility = st.HasFoilMask ? Visibility.Visible : Visibility.Collapsed;

        // Poster (native 2px accent-ring palette tiles + SelectorBar HUD)
        SelectByTag(SceneBox, st.Poster.Scene);
        SelectByTag(PosterShapeBox, st.Poster.Shape);
        SetSwatchSelected(PaletteSakuraBtn, st.Poster.Palette == "sakura");
        SetSwatchSelected(PaletteSkyBtn, st.Poster.Palette == "sky");
        SetSwatchSelected(PaletteOatBtn, st.Poster.Palette == "oat");
        BoothHudSelector.SelectedItem = st.Poster.Palette switch
        {
            "sky" => HudSkyItem,
            "oat" => HudOatItem,
            _ => HudSakuraItem,
        };
        SwitchKeychainShortcutBtn.Visibility = st.Poster.Scene == "bag" && st.Spec.Id != "acrylic_keychain_6cm"
            ? Visibility.Visible : Visibility.Collapsed;

        // Compare & Thickness
        SelectByTag(CompareRefBox, st.CompareRef);
        SelectByTag(CompareAngleBox, st.CompareAngle);
        CompareHudSelector.SelectedItem = st.CompareAngle switch
        {
            "front" => HudFrontItem,
            "side" => HudSideItem,
            _ => HudTiltedItem,
        };
        string tiltText = $"{(int)Math.Round(st.CompareTiltDeg)}°";
        CompareTiltLabel.Text = tiltText;
        CompareHudTiltLabel.Text = tiltText;
        CompareTiltSlider.Value = Math.Clamp(st.CompareTiltDeg, 0, 90);

        string thickTitle = st.ExampleThickness ? "示例厚度" : "制品厚度";
        string thickText = $"{st.ThicknessMm:F2} mm";
        Visibility resetThickVis = st.ExampleThickness ? Visibility.Collapsed : Visibility.Visible;
        ThicknessTitle.Text = thickTitle;
        CraftThicknessTitle.Text = thickTitle;
        ThicknessLabel.Text = thickText;
        CraftThicknessLabel.Text = thickText;
        ResetThicknessBtn.Visibility = resetThickVis;
        CraftResetThicknessBtn.Visibility = resetThickVis;
        ThicknessSlider.Value = Math.Clamp(st.ThicknessMm, 0.1, 10.0);
        CraftThicknessSlider.Value = Math.Clamp(st.ThicknessMm, 0.1, 10.0);

        // Motion
        SelectByTag(MotionActionBox, st.Motion.Action);
        SelectByTag(VideoShapeBox, st.Motion.VideoShape);
        MotionCutoutCheck.IsChecked = st.Motion.Cutout;
        FeedbackCheck.IsChecked = _session.FeedbackEnabled;
        MotionPlayBtn.Content = st.MotionPlaying ? "暂停" : "播放";
        MotionScrubber.Value = st.Motion.Action == "swing"
            ? (st.MotionPose.Amount + 1.0) * 0.5
            : Math.Clamp(st.MotionPose.Amount, 0, 1);

        _syncingUi = false;
    }

    private void RefreshTemplateList()
    {
        string q = TemplateSearchBox.Text.Trim().ToLowerInvariant();
        var filtered = _session.Templates.Where(t =>
        {
            if (_categoryFilter != "all" && t.Spec.Category != _categoryFilter)
            {
                return false;
            }
            if (string.IsNullOrEmpty(q))
            {
                return true;
            }
            return t.Spec.NameZh.Contains(q, StringComparison.OrdinalIgnoreCase)
                || t.Spec.NameEn.Contains(q, StringComparison.OrdinalIgnoreCase)
                || t.Spec.Id.Contains(q, StringComparison.OrdinalIgnoreCase)
                || $"{(int)Math.Round(t.Spec.TrimWidthMm)}x{(int)Math.Round(t.Spec.TrimHeightMm)}".Contains(q, StringComparison.OrdinalIgnoreCase);
        }).ToList();

        _syncingUi = true;
        TemplateList.ItemsSource = filtered;
        TemplateList.SelectedItem = filtered.FirstOrDefault(t => t.Spec.Id == _session.State.Spec.Id);
        _syncingUi = false;
    }

    private static string? SelectedTag(ComboBox box) =>
        (box.SelectedItem as ComboBoxItem)?.Tag as string;

    private static void SelectByTag(ComboBox box, string tag)
    {
        foreach (object item in box.Items)
        {
            if (item is ComboBoxItem cbi && string.Equals(cbi.Tag as string, tag, StringComparison.Ordinal))
            {
                box.SelectedItem = cbi;
                return;
            }
        }
    }

    private void ShowToast(string message, int undoSteps = 0)
    {
        _toastTimer.Stop();
        ToastText.Text = message;
        _toastUndoSteps = undoSteps;
        ToastUndoBtn.Visibility = undoSteps > 0 ? Visibility.Visible : Visibility.Collapsed;
        ToastBanner.Visibility = Visibility.Visible;
        _toastTimer.Start();
    }

    private void OnToastUndoClick(object sender, RoutedEventArgs e)
    {
        MerchAIAgent.UndoLast(_toastUndoSteps, _session);
        _toastTimer.Stop();
        ToastBanner.Visibility = Visibility.Collapsed;
        _toastUndoSteps = 0;
    }

    // MARK: - Pointer, Wheel & Keyboard Gestures

    private void OnStagePointerPressed(object sender, PointerRoutedEventArgs e)
    {
        _isDragging = true;
        _lastPointerPos = e.GetCurrentPoint(StageHost).Position;
        StageHost.CapturePointer(e.Pointer);
    }

    private void OnStagePointerMoved(object sender, PointerRoutedEventArgs e)
    {
        if (!_isDragging) return;
        Point cur = e.GetCurrentPoint(StageHost).Position;
        double dx = cur.X - _lastPointerPos.X;
        double dy = cur.Y - _lastPointerPos.Y;
        _lastPointerPos = cur;

        double w = Math.Max(1.0, StageHost.ActualWidth);
        double h = Math.Max(1.0, StageHost.ActualHeight);
        var st = _session.State;

        switch (st.ViewMode)
        {
            case "flat":
                _session.PanArtwork(dx / w * 1.4, dy / h * 1.4);
                break;
            case "mockup3d":
                _session.SetCamera(
                    st.CameraYaw + (float)(dx / w * 3.2),
                    st.CameraPitch + (float)(dy / h * 2.2),
                    st.Zoom);
                break;
            case "showcase":
            case "booth":
                st.Styling.Yaw = Math.Clamp(st.Styling.Yaw + dx / w * 90.0, -45, 45);
                _session.SetStyling(st.Styling);
                break;
            case "compare":
                _session.SetCompareTilt(st.CompareTiltDeg + dy / h * 110.0);
                break;
            case "motion":
                double delta = dx / w * 1.6;
                double next = st.Motion.Action == "swing"
                    ? Math.Clamp(st.MotionPose.Amount + delta, -1, 1)
                    : Math.Clamp(st.MotionPose.Amount + delta, 0, 1);
                _session.ScrubMotion(next);
                break;
        }
    }

    private void OnStagePointerReleased(object sender, PointerRoutedEventArgs e)
    {
        if (!_isDragging) return;
        _isDragging = false;
        StageHost.ReleasePointerCapture(e.Pointer);
        if (_session.State.ViewMode == "flat")
        {
            _session.CommitGesture();
        }
    }

    private void OnStagePointerWheelChanged(object sender, PointerRoutedEventArgs e)
    {
        int delta = e.GetCurrentPoint(StageHost).Properties.MouseWheelDelta;
        double factor = Math.Exp(delta * 0.0012);
        if (_session.State.ViewMode == "flat")
        {
            _session.ZoomArtwork(factor);
            _session.CommitGesture();
        }
        else
        {
            _session.SetCamera(_session.State.CameraYaw, _session.State.CameraPitch, _session.State.Zoom * (float)factor);
        }
    }

    private void OnRootKeyDown(object sender, KeyRoutedEventArgs e)
    {
        if (_session.State.ViewMode != "flat") return;
        double step = 0.01;
        switch (e.Key)
        {
            case VirtualKey.Left: _session.PanArtwork(-step, 0); _session.CommitGesture(); e.Handled = true; break;
            case VirtualKey.Right: _session.PanArtwork(step, 0); _session.CommitGesture(); e.Handled = true; break;
            case VirtualKey.Up: _session.PanArtwork(0, -step); _session.CommitGesture(); e.Handled = true; break;
            case VirtualKey.Down: _session.PanArtwork(0, step); _session.CommitGesture(); e.Handled = true; break;
        }
    }

    // MARK: - Keyboard Accelerators

    private void OnAccelAI(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) { args.Handled = true; _ = ShowAIAssistantDialogAsync(); }
    private void OnAccelToggleSidebar(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) { args.Handled = true; ToggleSidebar(); }
    private void OnAccelToggleInspector(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) { args.Handled = true; ToggleInspector(); }
    private void OnAccelUndo(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) { args.Handled = true; _session.Undo(); }
    private void OnAccelRedo(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) { args.Handled = true; _session.Redo(); }
    private void OnAccelImport(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) { args.Handled = true; _ = ImportArtworkAsync(); }
    private void OnAccelSaveProject(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) { args.Handled = true; _ = SaveProjectAsync(); }
    private void OnAccelExportPrint(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) { args.Handled = true; _ = ExportPngAsync("print"); }
    private void OnAccelMode1(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) { args.Handled = true; _session.SetViewMode("flat"); }
    private void OnAccelMode2(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) { args.Handled = true; _session.SetViewMode("showcase"); }
    private void OnAccelMode3(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) { args.Handled = true; _session.SetViewMode("mockup3d"); }
    private void OnAccelMode4(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) { args.Handled = true; _session.SetViewMode("booth"); _ = UploadPosterTextOverlayAsync(); }
    private void OnAccelMode5(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) { args.Handled = true; _session.SetViewMode("compare"); }
    private void OnAccelMode6(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) { args.Handled = true; _session.SetViewMode("motion"); }
    private void OnAccelEscape(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args)
    {
        if (_session.State.ViewMode != "flat")
        {
            args.Handled = true;
            _session.SetViewMode("flat");
        }
    }

    // MARK: - Drag & Drop

    private void OnStageDragOver(object sender, DragEventArgs e)
    {
        e.AcceptedOperation = e.DataView.Contains(StandardDataFormats.StorageItems)
            ? DataPackageOperation.Copy
            : DataPackageOperation.None;
    }

    private async void OnStageDrop(object sender, DragEventArgs e)
    {
        if (!e.DataView.Contains(StandardDataFormats.StorageItems)) return;
        var items = await e.DataView.GetStorageItemsAsync();
        if (items.Count > 0 && items[0] is StorageFile file)
        {
            if (file.FileType.Equals(".saiermerch", StringComparison.OrdinalIgnoreCase))
            {
                var buf = await FileIO.ReadBufferAsync(file);
                if (_session.LoadProjectBytes(buf.ToArray())) ShowToast($"已打开 {file.Name}");
            }
            else
            {
                if (await _session.ImportImageFileAsync(file)) ShowToast($"已导入 {file.Name}");
            }
        }
    }

    // MARK: - Toolbar, Sidebar & Mode Handlers

    private static void SetSwatchSelected(Button btn, bool selected)
    {
        if (selected)
        {
            btn.BorderThickness = new Thickness(2);
            if (Application.Current.Resources.TryGetValue("AccentFillColorDefaultBrush", out object? ab) && ab is Brush accentBrush)
            {
                btn.BorderBrush = accentBrush;
            }
        }
        else
        {
            btn.BorderThickness = new Thickness(1);
            if (Application.Current.Resources.TryGetValue("CardStrokeColorDefaultBrush", out object? cb) && cb is Brush cardStroke)
            {
                btn.BorderBrush = cardStroke;
            }
        }
    }

    private void OnModeSelectorChanged(SelectorBar sender, SelectorBarSelectionChangedEventArgs args)
    {
        if (_syncingUi || sender.SelectedItem?.Tag is not string mode) return;
        _session.SetViewMode(mode);
        if (mode == "booth")
        {
            _ = UploadPosterTextOverlayAsync();
        }
    }

    private void OnToggleThemeClick(object sender, RoutedEventArgs e) =>
        _session.SetTheme(_session.State.Theme == "dark" ? "light" : "dark");

    private void OnToggleSidebarClick(object sender, RoutedEventArgs e) => ToggleSidebar();
    private void ToggleSidebar() => SetSidebarVisible(SidebarPane.Visibility != Visibility.Visible);
    private void SetSidebarVisible(bool show)
    {
        SidebarPane.Visibility = show ? Visibility.Visible : Visibility.Collapsed;
        SidebarColumn.Width = new GridLength(show ? 280 : 0);
    }

    private void OnToggleInspectorClick(object sender, RoutedEventArgs e) => ToggleInspector();
    private void ToggleInspector() => SetInspectorVisible(InspectorPane.Visibility != Visibility.Visible);
    private void SetInspectorVisible(bool show)
    {
        InspectorPane.Visibility = show ? Visibility.Visible : Visibility.Collapsed;
        InspectorColumn.Width = new GridLength(show ? 316 : 0);
    }

    private void OnTemplateSearchChanged(AutoSuggestBox sender, AutoSuggestBoxTextChangedEventArgs args) => RefreshTemplateList();

    private void OnCategorySelectorChanged(SelectorBar sender, SelectorBarSelectionChangedEventArgs args)
    {
        if (_syncingUi || sender.SelectedItem?.Tag is not string cat) return;
        _categoryFilter = cat;
        RefreshTemplateList();
    }

    private void OnTemplateSelected(object sender, SelectionChangedEventArgs e)
    {
        if (_syncingUi || TemplateList.SelectedItem is not MerchTemplatePreset preset) return;
        _session.SelectTemplate(preset.Spec.Id);
    }

    // MARK: - Inspector & HUD Controls

    private void OnScaleChanged(object sender, RangeBaseValueChangedEventArgs e)
    {
        if (_syncingUi) return;
        var t = _session.State.Transform;
        t.Scale = e.NewValue;
        _session.SetTransform(t, live: true);
    }

    private void OnRotationChanged(object sender, RangeBaseValueChangedEventArgs e)
    {
        if (_syncingUi) return;
        var t = _session.State.Transform;
        t.Rotation = Math.Round(e.NewValue);
        _session.SetTransform(t, live: true);
    }

    private void OnFitCoverClick(object sender, RoutedEventArgs e) => _session.FitArtwork("cover");
    private void OnFitContainClick(object sender, RoutedEventArgs e) => _session.FitArtwork("contain");
    private void OnFitCenterClick(object sender, RoutedEventArgs e) => _session.FitArtwork("center");
    private void OnFitResetClick(object sender, RoutedEventArgs e) => _session.FitArtwork("reset");

    private void OnResetSpecClick(object sender, RoutedEventArgs e) => _session.ResetSpec();

    private void OnSpecDimensionChanged(NumberBox sender, NumberBoxValueChangedEventArgs args)
    {
        if (_syncingUi || double.IsNaN(args.NewValue)) return;
        if (ReferenceEquals(sender, TrimWidthBox)) _session.UpdateSpecNumber("trim_width_mm", Math.Max(5, args.NewValue));
        else if (ReferenceEquals(sender, TrimHeightBox)) _session.UpdateSpecNumber("trim_height_mm", Math.Max(5, args.NewValue));
        else if (ReferenceEquals(sender, BleedBox)) _session.UpdateSpecNumber("bleed_mm", Math.Max(0, args.NewValue));
        else if (ReferenceEquals(sender, SafeMarginBox)) _session.UpdateSpecNumber("safe_margin_mm", Math.Max(0, args.NewValue));
        else if (ReferenceEquals(sender, CornerRadiusBox)) _session.UpdateSpecNumber("corner_radius_mm", Math.Max(0, args.NewValue));
        else if (ReferenceEquals(sender, SpineWidthBox)) _session.UpdateSpecNumber("spine_width_mm", Math.Max(0.5, args.NewValue));
    }

    private void OnPunchHoleChanged(NumberBox sender, NumberBoxValueChangedEventArgs args)
    {
        if (_syncingUi || double.IsNaN(PunchOffsetBox.Value) || double.IsNaN(PunchDiameterBox.Value)) return;
        _session.UpdatePunchHole(PunchOffsetBox.Value, PunchDiameterBox.Value);
    }

    private void OnStandeeSlotChanged(NumberBox sender, NumberBoxValueChangedEventArgs args)
    {
        if (_syncingUi || double.IsNaN(SlotWidthBox.Value) || double.IsNaN(SlotHeightBox.Value)) return;
        _session.UpdateStandeeSlot(SlotWidthBox.Value, SlotHeightBox.Value);
    }

    private void OnDpiChanged(object sender, RangeBaseValueChangedEventArgs e)
    {
        if (_syncingUi) return;
        _session.UpdateDpi(e.NewValue);
    }

    private void OnSpecToggleChanged(object sender, RoutedEventArgs e)
    {
        if (_syncingUi || sender is not CheckBox cb) return;
        if (ReferenceEquals(cb, TransparentBgCheck)) _session.UpdateSpecBool("transparent_background", cb.IsChecked == true);
        else if (ReferenceEquals(cb, TrimMaskCheck)) _session.UpdateSpecBool("show_trim_mask", cb.IsChecked == true);
        else if (ReferenceEquals(cb, GuidesVisibleCheck)) _session.UpdateSpecBool("visible", cb.IsChecked == true);
    }

    private void OnGuideCheckChanged(object sender, RoutedEventArgs e)
    {
        if (_syncingUi || sender is not CheckBox cb || cb.Tag is not string role) return;
        bool currentlyVisible = !_session.State.HiddenGuides.Contains(role);
        bool wantVisible = cb.IsChecked == true;
        if (currentlyVisible != wantVisible)
        {
            _session.ToggleGuide(role);
        }
    }

    private void OnDieCutChanged(object sender, RoutedEventArgs e)
    {
        if (_syncingUi) return;
        _session.SetDieCut(DieCutCheck.IsChecked == true);
    }

    private void OnSoftProofChanged(object sender, RoutedEventArgs e)
    {
        if (_syncingUi || sender is not CheckBox cb) return;
        _session.SetSoftProof(cb.IsChecked == true);
    }

    private void OnQuickFinishClick(object sender, RoutedEventArgs e)
    {
        if (_syncingUi || sender is not Button btn || btn.Tag is not string finish) return;
        var st = _session.State.Styling;
        st.Finish = finish;
        _session.SetStyling(st);
    }

    private void OnCraftHudSelectorChanged(SelectorBar sender, SelectorBarSelectionChangedEventArgs args)
    {
        if (_syncingUi || sender.SelectedItem?.Tag is not string finish) return;
        var st = _session.State.Styling;
        st.Finish = finish;
        _session.SetStyling(st);
    }

    private void OnQuickFoilClick(object sender, RoutedEventArgs e)
    {
        if (_syncingUi || sender is not Button btn || btn.Tag is not string foil) return;
        var st = _session.State.Styling;
        st.Foil = foil;
        _session.SetStyling(st);
    }

    private void OnCraftSliderChanged(object sender, RangeBaseValueChangedEventArgs e)
    {
        if (_syncingUi) return;
        var st = _session.State.Styling;
        if (ReferenceEquals(sender, YawSlider)) st.Yaw = e.NewValue;
        else if (ReferenceEquals(sender, GlossSlider)) st.Gloss = e.NewValue;
        _session.SetStyling(st);
    }

    private void OnStylingToggled(object sender, RoutedEventArgs e)
    {
        if (_syncingUi) return;
        var st = _session.State.Styling;
        st.Shadow = ShadowCheck.IsChecked == true;
        st.Ring = RingCheck.IsChecked == true;
        _session.SetStyling(st);
    }

    private void OnResetStylingClick(object sender, RoutedEventArgs e) => _session.ResetStyling();
    private void OnResetCameraClick(object sender, RoutedEventArgs e) => _session.SetCamera(-0.45f, 0.18f, 1.0f);

    private void OnPosterChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_syncingUi) return;
        var p = _session.State.Poster;
        p.Scene = SelectedTag(SceneBox) ?? p.Scene;
        p.Shape = SelectedTag(PosterShapeBox) ?? p.Shape;
        _session.SetPoster(p);
    }

    private void OnQuickPaletteClick(object sender, RoutedEventArgs e)
    {
        if (_syncingUi || sender is not Button btn || btn.Tag is not string palette) return;
        var p = _session.State.Poster;
        p.Palette = palette;
        _session.SetPoster(p);
    }

    private void OnBoothHudSelectorChanged(SelectorBar sender, SelectorBarSelectionChangedEventArgs args)
    {
        if (_syncingUi || sender.SelectedItem?.Tag is not string palette) return;
        var p = _session.State.Poster;
        p.Palette = palette;
        _session.SetPoster(p);
    }

    private void OnSwitchKeychainShortcutClick(object sender, RoutedEventArgs e) =>
        _session.SelectTemplate("acrylic_keychain_6cm");

    private async void OnPosterTextChanged(object sender, TextChangedEventArgs e)
    {
        if (_syncingUi) return;
        var p = _session.State.Poster;
        p.Title = PosterTitleBox.Text;
        p.Author = PosterAuthorBox.Text;
        _session.SetPoster(p);
        await UploadPosterTextOverlayAsync();
    }

    private async Task UploadPosterTextOverlayAsync()
    {
        string title = PosterTitleBox.Text.Trim();
        string author = PosterAuthorBox.Text.Trim();
        if (string.IsNullOrEmpty(title) && string.IsNullOrEmpty(author))
        {
            _session.ClearTextOverlay();
            return;
        }

        PosterTitleCapture.Text = title;
        PosterAuthorCapture.Text = author;
        // Capture poster text while mounted on-screen briefly; render on transparent host and immediately clear opacity to 0.
        PosterTextCaptureHost.Opacity = 1.0;
        PosterTextCaptureHost.UpdateLayout();

        var rtb = new RenderTargetBitmap();
        await rtb.RenderAsync(PosterTextCaptureHost, 960, 240);
        PosterTextCaptureHost.Opacity = 0.0;

        var pixels = await rtb.GetPixelsAsync();
        byte[] bgra = pixels.ToArray();
        for (int i = 0; i < bgra.Length; i += 4)
        {
            byte b = bgra[i];
            byte g = bgra[i + 1];
            byte r = bgra[i + 2];
            byte a = bgra[i + 3];
            if (a > 0 && a < 255)
            {
                r = (byte)Math.Min(255, (r * 255 + a / 2) / a);
                g = (byte)Math.Min(255, (g * 255 + a / 2) / a);
                b = (byte)Math.Min(255, (b * 255 + a / 2) / a);
            }
            bgra[i] = r;
            bgra[i + 1] = g;
            bgra[i + 2] = b;
            bgra[i + 3] = a;
        }
        _ = _session.SetTextOverlayRgba(bgra, (uint)rtb.PixelWidth, (uint)rtb.PixelHeight);
    }

    private void OnCompareChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_syncingUi) return;
        _session.SetCompare(
            SelectedTag(CompareRefBox) ?? _session.State.CompareRef,
            SelectedTag(CompareAngleBox) ?? _session.State.CompareAngle);
    }

    private void OnCompareHudSelectorChanged(SelectorBar sender, SelectorBarSelectionChangedEventArgs args)
    {
        if (_syncingUi || sender.SelectedItem?.Tag is not string angle) return;
        _session.SetCompare(_session.State.CompareRef, angle);
    }

    private void OnCompareTiltChanged(object sender, RangeBaseValueChangedEventArgs e)
    {
        if (_syncingUi) return;
        _session.SetCompareTilt(e.NewValue);
    }

    private void OnThicknessChanged(object sender, RangeBaseValueChangedEventArgs e)
    {
        if (_syncingUi) return;
        _session.SetThickness(e.NewValue);
    }

    private void OnResetThicknessClick(object sender, RoutedEventArgs e) => _session.ResetThickness();

    private void OnMotionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_syncingUi) return;
        var m = _session.State.Motion;
        m.Action = SelectedTag(MotionActionBox) ?? m.Action;
        m.VideoShape = SelectedTag(VideoShapeBox) ?? m.VideoShape;
        _session.SetMotion(m);
    }

    private void OnMotionToggled(object sender, RoutedEventArgs e)
    {
        if (_syncingUi) return;
        var m = _session.State.Motion;
        m.Cutout = MotionCutoutCheck.IsChecked == true;
        _session.SetMotion(m);
    }

    private void OnFeedbackChanged(object sender, RoutedEventArgs e)
    {
        if (_syncingUi) return;
        _session.FeedbackEnabled = FeedbackCheck.IsChecked == true;
    }

    private void OnMotionPlayClick(object sender, RoutedEventArgs e) =>
        _session.SetMotionPlaying(!_session.State.MotionPlaying);

    private void OnMotionScrubChanged(object sender, RangeBaseValueChangedEventArgs e)
    {
        if (_syncingUi) return;
        double mapped = _session.State.Motion.Action == "swing" ? e.NewValue * 2.0 - 1.0 : e.NewValue;
        _session.ScrubMotion(mapped);
    }

    private void OnMotionResetClick(object sender, RoutedEventArgs e) => _session.ResetMotion();

    // MARK: - AI Operations Dialog (Ctrl+K)

    private void OnOpenAIClick(object sender, RoutedEventArgs e) => _ = ShowAIAssistantDialogAsync();

    private async Task ShowAIAssistantDialogAsync()
    {
        var config = MerchAIConfig.Load();
        var promptBox = new TextBox
        {
            PlaceholderText = "例如：换成15cm立牌，开启镭射烫金，切到3D样机",
        };
        var receiptPanel = new StackPanel { Spacing = 6 };
        var statusText = new TextBlock { FontSize = 12, Opacity = 0.72, Text = "支持离线组合解析，无需联网即可直接操作全部模板与工艺。" };

        var chipWrap = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6 };
        var quickScroll = new ScrollViewer
        {
            HorizontalScrollBarVisibility = ScrollBarVisibility.Auto,
            VerticalScrollBarVisibility = ScrollBarVisibility.Disabled,
            Padding = new Thickness(0, 0, 0, 10),
            Content = chipWrap,
        };

        var apiKeyBox = new PasswordBox { PlaceholderText = "API Key (sk-...)", Password = config.ApiKey };
        var baseUrlBox = new TextBox { Header = "Base URL", Text = config.BaseUrl };
        var modelBox = new TextBox { Header = "Model", Text = config.Model };
        var saveConfigBtn = new Button { Content = "保存云端配置" };
        saveConfigBtn.Click += (_, _) =>
        {
            config.ApiKey = apiKeyBox.Password;
            config.BaseUrl = baseUrlBox.Text;
            config.Model = modelBox.Text;
            config.Save();
            statusText.Text = string.IsNullOrWhiteSpace(config.ApiKey) ? "已清除云端 API Key" : "已保存云端模型配置";
        };
        var cloudExpander = new Expander
        {
            Header = "云端模型配置（可选 · DeepSeek / OpenAI 兼容）",
            HorizontalAlignment = HorizontalAlignment.Stretch,
            Content = new StackPanel { Spacing = 8, Children = { apiKeyBox, baseUrlBox, modelBox, saveConfigBtn } },
        };

        var contentStack = new StackPanel { Spacing = 10, MinWidth = 460 };
        contentStack.Children.Add(promptBox);
        contentStack.Children.Add(quickScroll);
        contentStack.Children.Add(statusText);
        contentStack.Children.Add(receiptPanel);
        contentStack.Children.Add(cloudExpander);

        var titleStack = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        var sparkle = new PathFigure { StartPoint = new Point(9, 0.75), IsClosed = true, IsFilled = true };
        sparkle.Segments.Add(new LineSegment { Point = new Point(11.1, 6.9) });
        sparkle.Segments.Add(new LineSegment { Point = new Point(17.25, 9) });
        sparkle.Segments.Add(new LineSegment { Point = new Point(11.1, 11.1) });
        sparkle.Segments.Add(new LineSegment { Point = new Point(9, 17.25) });
        sparkle.Segments.Add(new LineSegment { Point = new Point(6.9, 11.1) });
        sparkle.Segments.Add(new LineSegment { Point = new Point(0.75, 9) });
        sparkle.Segments.Add(new LineSegment { Point = new Point(6.9, 6.9) });
        var sparkleGeom = new PathGeometry();
        sparkleGeom.Figures.Add(sparkle);
        titleStack.Children.Add(new XamlPath
        {
            Width = 18,
            Height = 18,
            Fill = Application.Current.Resources["MerchAiGradientBrush"] as Brush,
            Data = sparkleGeom,
        });
        titleStack.Children.Add(new TextBlock { Text = "AI 操作助手", FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, VerticalAlignment = VerticalAlignment.Center });

        var dialog = new ContentDialog
        {
            Title = titleStack,
            Content = contentStack,
            PrimaryButtonText = "执行",
            CloseButtonText = "关闭",
            DefaultButton = ContentDialogButton.Primary,
            RequestedTheme = RootGrid.RequestedTheme,
            XamlRoot = RootGrid.XamlRoot,
        };

        void ExecutePrompt(string text)
        {
            var actions = MerchAIAgent.PlanLocally(text, _session.State, _session.Templates);
            var record = MerchAIAgent.Execute(
                text,
                actions,
                _session,
                onExport: kind => _ = HandleAIExportAsync(kind),
                onOpenPreflight: () => _ = ShowPreflightDialogAsync());
            receiptPanel.Children.Clear();
            receiptPanel.Children.Add(new TextBlock { Text = record.Summary, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
            foreach (string step in record.Steps)
            {
                receiptPanel.Children.Add(new TextBlock { Text = $"✓ {step}", FontSize = 12 });
            }
            if (record.PreflightSummary is not null)
            {
                receiptPanel.Children.Add(new TextBlock { Text = record.PreflightSummary, FontSize = 11, Opacity = 0.7 });
            }
            if (record.Steps.Count > 0)
            {
                ShowToast(record.Summary, record.UndoStepsCount);
            }
        }

        foreach (var qp in MerchAIAgent.QuickPrompts)
        {
            var chip = new Button { Content = qp.Title, FontSize = 11, Padding = new Thickness(8, 4, 8, 4) };
            string p = qp.Prompt;
            chip.Click += (_, _) =>
            {
                promptBox.Text = p;
                ExecutePrompt(p);
            };
            chipWrap.Children.Add(chip);
        }

        dialog.PrimaryButtonClick += async (_, args) =>
        {
            string p = promptBox.Text.Trim();
            if (string.IsNullOrEmpty(p)) return;
            args.Cancel = true;

            var localActions = MerchAIAgent.PlanLocally(p, _session.State, _session.Templates);
            if (localActions.Count > 0)
            {
                ExecutePrompt(p);
                return;
            }
            if (string.IsNullOrWhiteSpace(config.ApiKey))
            {
                ExecutePrompt(p);
                return;
            }

            statusText.Text = "正在调用云端模型规划指令…";
            try
            {
                var (summary, commands) = await MerchAIAgent.PlanWithLlmAsync(p, _session, config);
                var rec = MerchAIAgent.ExecuteValidatedCommands(p, summary, commands, _session);
                receiptPanel.Children.Clear();
                receiptPanel.Children.Add(new TextBlock { Text = rec.Summary, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
                foreach (string s in rec.Steps)
                {
                    receiptPanel.Children.Add(new TextBlock { Text = $"✓ {s}", FontSize = 12 });
                }
                statusText.Text = "云端模型执行完成";
                ShowToast(rec.Summary, rec.UndoStepsCount);
            }
            catch (Exception ex)
            {
                statusText.Text = $"云端解析失败：{ex.Message}";
            }
        };

        await dialog.ShowAsync();
    }

    private Task HandleAIExportAsync(string kind) => kind switch
    {
        "print" or "trim" or "proof" => ExportPngAsync(kind),
        "mockup3d" => ExportStagePngAsync("mockup3d", 1440, 1440, "mockup"),
        "poster" => ExportPosterPngAsync(),
        "svg" => ExportSvgAsync(),
        "video" => ExportMp4Async(),
        "project" => SaveProjectAsync(),
        _ => ExportPngAsync("print"),
    };

    // MARK: - File Pickers & Exports

    private FileOpenPicker CreateOpenPicker(params string[] exts)
    {
        var picker = new FileOpenPicker();
        InitializeWithWindow.Initialize(picker, WindowNative.GetWindowHandle(this));
        foreach (string ext in exts) picker.FileTypeFilter.Add(ext);
        return picker;
    }

    private FileSavePicker CreateSavePicker(string suggestedName, string label, params string[] exts)
    {
        var picker = new FileSavePicker { SuggestedFileName = suggestedName };
        InitializeWithWindow.Initialize(picker, WindowNative.GetWindowHandle(this));
        picker.FileTypeChoices.Add(label, [.. exts]);
        return picker;
    }

    private void OnImportArtworkClick(object sender, RoutedEventArgs e) => _ = ImportArtworkAsync();

    private async Task ImportArtworkAsync()
    {
        var file = await CreateOpenPicker(".png", ".jpg", ".jpeg", ".webp").PickSingleFileAsync();
        if (file is not null && await _session.ImportImageFileAsync(file))
        {
            ShowToast($"已导入 {file.Name}");
        }
    }

    private async void OnImportFoilMaskClick(object sender, RoutedEventArgs e)
    {
        var file = await CreateOpenPicker(".png").PickSingleFileAsync();
        if (file is not null && await _session.ImportImageFileAsync(file, asFoilMask: true))
        {
            ShowToast("已导入局部烫印图层");
        }
    }

    private void OnClearFoilMaskClick(object sender, RoutedEventArgs e) => _session.ClearFoilMask();

    private async void OnOpenProjectClick(object sender, RoutedEventArgs e)
    {
        var file = await CreateOpenPicker(".saiermerch").PickSingleFileAsync();
        if (file is not null)
        {
            var buf = await FileIO.ReadBufferAsync(file);
            if (_session.LoadProjectBytes(buf.ToArray())) ShowToast($"已打开 {file.Name}");
        }
    }

    private void OnSaveProjectClick(object sender, RoutedEventArgs e) => _ = SaveProjectAsync();

    private async Task SaveProjectAsync()
    {
        byte[]? bytes = _session.SaveProjectBytes();
        if (bytes is null) return;
        var file = await CreateSavePicker($"saier-{_session.State.Spec.Id}", "YunMerch Project", ".saiermerch").PickSaveFileAsync();
        if (file is not null)
        {
            await FileIO.WriteBytesAsync(file, bytes);
            ShowToast($"已保存工程 {file.Name}");
        }
    }

    private void OnExportPrintPngClick(object sender, RoutedEventArgs e) => _ = ExportPngAsync("print");
    private void OnExportTrimPngClick(object sender, RoutedEventArgs e) => _ = ExportPngAsync("trim");
    private void OnExportProofPngClick(object sender, RoutedEventArgs e) => _ = ExportPngAsync("proof");
    private void OnExportShowcasePngClick(object sender, RoutedEventArgs e) => _ = ExportStagePngAsync("showcase", 1440, 1440, "showcase");
    private void OnExportMockupPngClick(object sender, RoutedEventArgs e) => _ = ExportStagePngAsync("mockup3d", 1440, 1440, "mockup");
    private void OnExportPosterPngClick(object sender, RoutedEventArgs e) => _ = ExportPosterPngAsync();
    private void OnExportComparePngClick(object sender, RoutedEventArgs e) => _ = ExportStagePngAsync("compare", 1440, 1080, "compare");
    private void OnExportSvgClick(object sender, RoutedEventArgs e) => _ = ExportSvgAsync();
    private void OnExportMp4Click(object sender, RoutedEventArgs e) => _ = ExportMp4Async();

    private async Task ExportPngAsync(string kind)
    {
        if (kind == "print" && (_session.State.Preflight?.TotalIssueCount ?? 0) > 0)
        {
            int count = _session.State.Preflight!.TotalIssueCount;
            var gate = new ContentDialog
            {
                Title = "印前检查提醒",
                Content = $"当前稿件存在 {count} 项印前提醒，建议先核对分辨率、出血、安全区或刀线。",
                PrimaryButtonText = "仍要导出印刷稿",
                SecondaryButtonText = "查看报告",
                CloseButtonText = "取消",
                RequestedTheme = RootGrid.RequestedTheme,
                XamlRoot = RootGrid.XamlRoot,
            };
            var res = await gate.ShowAsync();
            if (res == ContentDialogResult.Secondary)
            {
                await ShowPreflightDialogAsync();
                return;
            }
            if (res != ContentDialogResult.Primary)
            {
                return;
            }
        }

        byte[]? bytes = _session.ExportSheetPng(kind);
        if (bytes is null) return;
        var file = await CreateSavePicker($"saier-{_session.State.Spec.Id}-{kind}", "PNG Image", ".png").PickSaveFileAsync();
        if (file is not null)
        {
            await FileIO.WriteBytesAsync(file, bytes);
            ShowToast($"已保存至 {file.Name}");
        }
    }

    private Task ExportPosterPngAsync()
    {
        bool portrait = _session.State.Poster.Shape == "portrait";
        return ExportStagePngAsync("booth", portrait ? 1536u : 1800u, portrait ? 2048u : 1800u, "poster");
    }

    private async Task ExportStagePngAsync(string mode, uint width, uint height, string suffix)
    {
        byte[]? bytes = _session.ExportStagePng(mode, width, height);
        if (bytes is null) return;
        var file = await CreateSavePicker($"saier-{_session.State.Spec.Id}-{suffix}", "PNG Image", ".png").PickSaveFileAsync();
        if (file is not null)
        {
            await FileIO.WriteBytesAsync(file, bytes);
            ShowToast($"已保存至 {file.Name}");
        }
    }

    private async Task ExportSvgAsync()
    {
        string svg = _session.ExportGuideSvg();
        var file = await CreateSavePicker($"saier-{_session.State.Spec.Id}-guides", "SVG Vector", ".svg").PickSaveFileAsync();
        if (file is not null)
        {
            await FileIO.WriteBytesAsync(file, Encoding.UTF8.GetBytes(svg));
            ShowToast($"已保存至 {file.Name}");
        }
    }

    private async Task ExportMp4Async()
    {
        if (_isExportingVideo) return;
        var file = await CreateSavePicker($"saier-{_session.State.Spec.Id}-motion", "MP4 Video", ".mp4").PickSaveFileAsync();
        if (file is null) return;
        _isExportingVideo = true;
        ExportMp4Btn.IsEnabled = false;
        ExportMp4Btn.Content = "正在导出 MP4…";
        try
        {
            await MerchVideoExporter.ExportMotionMp4Async(
                _session,
                file,
                _session.State.Motion.VideoShape,
                includeAudio: _session.FeedbackEnabled);
            ShowToast($"动态视频已导出：{file.Name}");
        }
        catch (Exception ex)
        {
            ShowToast($"视频导出失败：{ex.Message}");
        }
        finally
        {
            _isExportingVideo = false;
            ExportMp4Btn.IsEnabled = true;
            ExportMp4Btn.Content = "导出 6 秒动态视频 MP4";
        }
    }

    private void OnPreflightClick(object sender, RoutedEventArgs e) => _ = ShowPreflightDialogAsync();

    private async Task ShowPreflightDialogAsync()
    {
        var p = _session.State.Preflight;
        string body = p is null
            ? "请先导入图片以运行印前检查。"
            : $"有效分辨率：{p.Resolution.EffectivePpi:F0} PPI（导出 {(int)p.Resolution.TargetDpi} DPI）\n" +
              $"分辨率检查：{(p.Resolution.Issues.Count == 0 ? "通过" : string.Join(", ", p.Resolution.Issues))}\n\n" +
              $"出血：{p.Bleed.Mm:F1} mm（建议 {p.Bleed.RecommendedMm:F1} mm）\n" +
              $"出血检查：{(p.Bleed.Issues.Count == 0 ? "通过" : string.Join(", ", p.Bleed.Issues))}\n\n" +
              $"安全边距：{p.Safe.Mm:F1} mm\n" +
              $"安全区检查：{(p.Safe.Issues.Count == 0 ? "通过" : string.Join(", ", p.Safe.Issues))}\n\n" +
              $"刀线类型：{p.Cut.Kind}\n" +
              $"刀线检查：{(p.Cut.Issues.Count == 0 ? "通过" : string.Join(", ", p.Cut.Issues))}";

        var dialog = new ContentDialog
        {
            Title = "印前检查报告",
            Content = body,
            CloseButtonText = "关闭",
            RequestedTheme = RootGrid.RequestedTheme,
            XamlRoot = RootGrid.XamlRoot,
        };
        await dialog.ShowAsync();
    }
}
