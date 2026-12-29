using System.Runtime.InteropServices.WindowsRuntime;
using System.Text;
using Microsoft.UI.Composition.SystemBackdrops;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Animation;
using Microsoft.UI.Xaml.Media.Imaging;
using Microsoft.UI.Xaml.Shapes;
using SaierMerchWin.Controls;
using SaierMerchWin.Models;
using SaierMerchWin.Services;
using System.Numerics;
using Windows.ApplicationModel.DataTransfer;
using Windows.Foundation;
using Windows.Graphics;
using Windows.Storage;
using Windows.Storage.Pickers;
using Windows.System;
using Windows.UI.Core;
using Windows.UI.ViewManagement;
using WinRT.Interop;
using XamlPath = Microsoft.UI.Xaml.Shapes.Path;

namespace SaierMerchWin;

public sealed partial class MainWindow : Window
{
    private readonly MerchSession _session = new();
    private readonly MerchPreferencesStore _prefs = MerchPreferencesStore.Load();
    private readonly UISettings _uiSettings = new();
    private readonly DispatcherTimer _toastTimer = new() { Interval = TimeSpan.FromSeconds(3.5) };
    private readonly DispatcherTimer _guideTimer = new() { Interval = TimeSpan.FromSeconds(5.5) };
    private readonly HashSet<string> _learnedGuideKeys = new(StringComparer.Ordinal);
    private string? _lastGuideKey;
    private bool _isSettingsDialogOpen;
    private Storyboard? _guideStoryboard;
    private readonly string? _initialFilePath;
    private bool _syncingUi = true;
    private bool _needsRedraw;
    private bool _isDragging;
    private Point _lastPointerPos;
    private long _lastPointerMoveTicks;
    private float _yawVelocity;
    private float _pitchVelocity;
    private double _motionGrabCardX;
    private double _motionGrabCardY;
    private bool _motionDirLocked;
    private double _motionDragAngle = 0.72;
    private double _motionDragSide = 1.0;
    private bool _camTransActive;
    private float _camStartYaw;
    private float _camStartPitch;
    private float _camStartZoom = 1f;
    private float _camTargetYaw;
    private float _camTargetPitch;
    private float _camTargetZoom = 1f;
    private double _camTransElapsed;
    private const double CamTransDuration = 0.38;
    private long _lastTickTicks;
    private string _categoryFilter = "all";
    private readonly HashSet<string> _expandedFamilyIds = new(StringComparer.Ordinal);
    private readonly Dictionary<string, string> _lastVariantByFamily = new(StringComparer.Ordinal);
    private string? _inspectorMotionHintAction;
    private int _toastUndoSteps;
    private Action? _toastAction;
    private bool _isExportingVideo;
    private string? _lastSidebarCatalogKey;
    private string? _lastInspectorCatalogKey;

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
        _session.FeedbackEnabled = _prefs.SoundFeedbackEnabled;
        foreach (string key in _prefs.LearnedGuideKeys)
        {
            _learnedGuideKeys.Add(key);
        }
        _uiSettings.ColorValuesChanged += OnSystemColorValuesChanged;
        ApplyAppearanceFromPreferences();

        _session.StateChanged += SyncUiFromState;
        _session.NeedsRedraw += () =>
        {
            // Coalesce all high-rate pointer updates into exactly one DX12 frame per DWM VSync.
            _needsRedraw = true;
        };
        _toastTimer.Tick += (_, _) =>
        {
            _toastTimer.Stop();
            ToastBanner.Visibility = Visibility.Collapsed;
            _toastUndoSteps = 0;
            _toastAction = null;
            ToastActionBtn.Visibility = Visibility.Collapsed;
        };
        _guideTimer.Tick += (_, _) => DismissStageGuide(markLearned: false);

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
        TurntableSpeedBox.SelectedIndex = 1;
        TurntableVideoShapeBox.SelectedIndex = 0;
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
                ApplyImportDefaultsToArtwork();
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
        _uiSettings.ColorValuesChanged -= OnSystemColorValuesChanged;
        CompositionTarget.Rendering -= OnCompositionRendering;
        if (Application.Current is App app)
        {
            app.ShutdownSingleInstance();
        }
        _session.Dispose();
    }

    private string ResolveTheme(string mode)
    {
        if (mode is "light" or "dark") return mode;
        try
        {
            var bg = _uiSettings.GetColorValue(UIColorType.Background);
            int luma = (bg.R * 299 + bg.G * 587 + bg.B * 114) / 1000;
            return luma < 128 ? "dark" : "light";
        }
        catch
        {
            return "light";
        }
    }

    private ElementTheme ApplyAppearanceFromPreferences()
    {
        string resolved = ResolveTheme(_prefs.AppearanceMode);
        bool isDark = resolved == "dark";
        if (_session.State.Theme != resolved)
        {
            _session.SetTheme(resolved);
        }
        var elementTheme = isDark ? ElementTheme.Dark : ElementTheme.Light;
        RootGrid.RequestedTheme = elementTheme;
        ApplyTitleBarTheme(isDark);
        return elementTheme;
    }

    private void OnSystemColorValuesChanged(UISettings sender, object args)
    {
        if (_prefs.AppearanceMode != "system") return;
        DispatcherQueue.TryEnqueue(() => ApplyAppearanceFromPreferences());
    }

    private void ApplyImportDefaultsToArtwork()
    {
        if (_prefs.DefaultImportFitMode == "contain")
        {
            _session.FitArtwork("contain");
        }
        if (_prefs.DefaultBleedFillMode != "none"
            && !_session.State.Spec.TransparentBackground
            && _session.State.Spec.BleedMm > 0
            && !_session.State.Spec.AllowsAlphaDieCut)
        {
            _session.SetBleedFill(_prefs.DefaultBleedFillMode);
        }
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
        foreach (var hud in new UIElement[] { ToastBanner, StageGuideBanner, FlatHud, CraftHud, BoothHud, CompareHud, MotionBar })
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

    internal (bool Attached, ulong PresentedFrames) EnsureSmokeSurfaceAndPresent()
    {
        if (!_session.IsAttached)
        {
            EnsureStageAttached();
        }
        else if (_session.PresentedFrames == 0)
        {
            _session.RenderFrame();
        }
        return (_session.IsAttached, _session.PresentedFrames);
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
            (_session.State.MotionPlaying || _session.IsMotionActive))
        {
            _session.TickMotion(dt);
        }

        if (_session.State.ViewMode == "mockup3d")
        {
            if (_camTransActive)
            {
                _camTransElapsed += dt;
                double rawT = Math.Min(1.0, _camTransElapsed / CamTransDuration);
                float eased = (float)(1.0 - Math.Pow(1.0 - rawT, 3.0));
                float deltaYaw = MathF.Atan2(MathF.Sin(_camTargetYaw - _camStartYaw), MathF.Cos(_camTargetYaw - _camStartYaw));
                float nextYaw = _camStartYaw + deltaYaw * eased;
                float nextPitch = _camStartPitch + (_camTargetPitch - _camStartPitch) * eased;
                float nextZoom = _camStartZoom + (_camTargetZoom - _camStartZoom) * eased;
                _session.SetCamera(nextYaw, nextPitch, nextZoom);
                if (rawT >= 1.0)
                {
                    _camTransActive = false;
                    _session.CommitLiveUiSync();
                }
            }
            else if (!_isDragging && _session.State.TurntablePlaying)
            {
                _session.TickTurntable(dt);
            }
            else if (!_isDragging && (MathF.Abs(_yawVelocity) > 0.025f || MathF.Abs(_pitchVelocity) > 0.025f))
            {
                float decay = MathF.Exp((float)(-dt * 7.5));
                float nextYaw = _session.State.CameraYaw + _yawVelocity * (float)dt;
                float nextPitch = _session.State.CameraPitch + _pitchVelocity * (float)dt;
                _yawVelocity *= decay;
                _pitchVelocity *= decay;
                if (MathF.Abs(nextPitch) >= 1.399f) _pitchVelocity = 0;
                _session.SetCamera(nextYaw, nextPitch, _session.State.Zoom);
                if (MathF.Abs(_yawVelocity) <= 0.025f && MathF.Abs(_pitchVelocity) <= 0.025f)
                {
                    _yawVelocity = 0;
                    _pitchVelocity = 0;
                    _session.CommitLiveUiSync();
                }
            }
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
        DieCutCheck.Visibility = st.Spec.AllowsAlphaDieCut ? Visibility.Visible : Visibility.Collapsed;
        StickerBorderRow.Visibility = st.Spec.IsDieCutSticker ? Visibility.Visible : Visibility.Collapsed;
        if (st.Spec.IsDieCutSticker)
        {
            double mm = st.Spec.CutPolicy?.MarginMm ?? 2.0;
            StickerBorderCombo.SelectedIndex = mm <= 1.5 ? 0 : (mm >= 2.5 ? 2 : 1);
        }
        BleedFillCombo.SelectedIndex = st.BleedFill switch
        {
            "mirror" => 1,
            "edge" => 2,
            _ => 0,
        };
        BleedFillCombo.IsEnabled = st.Spec.BleedMm > 0 && !st.Spec.TransparentBackground && !st.Spec.AllowsAlphaDieCut;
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
        HudCamPresetPanel.Visibility = st.ViewMode == "mockup3d" ? Visibility.Visible : Visibility.Collapsed;
        Mockup3dTurntableCard.Visibility = st.ViewMode == "mockup3d" ? Visibility.Visible : Visibility.Collapsed;
        HudTurntablePlayIcon.Glyph = st.TurntablePlaying ? "\uE769" : "\uE768";
        TurntablePlayBtn.Content = st.TurntablePlaying ? "暂停旋转" : "开始自动旋转";
        TurntableDurationLabel.Text = $"{(int)Math.Round(MerchVideoExporter.ResolveTurntableDuration(st.Turntable.Speed))} 秒无缝循环";
        SetSwatchSelected(PresetTurntableBtn, st.Turntable.Preset == "turntable");
        SetSwatchSelected(PresetShimmerBtn, st.Turntable.Preset == "shimmer");
        SetSwatchSelected(PresetFlipBtn, st.Turntable.Preset == "flip");
        SetSwatchSelected(PresetOrbitBtn, st.Turntable.Preset == "orbit");
        SelectByTag(TurntableSpeedBox, st.Turntable.Speed);
        SelectByTag(TurntableVideoShapeBox, st.Turntable.VideoShape);
        ShowStageGuideIfNeeded(st);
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
        MotionScrubber.Value = (st.Motion.Action is "swing" or "shaker")
            ? (st.MotionPose.Amount + 1.0) * 0.5
            : Math.Clamp(st.MotionPose.Amount, 0, 1);

        // Keep sidebar expansion/highlight & inspector same-family quick switcher in sync (Undo / AI / Open).
        var activePreset = _session.Templates.FirstOrDefault(t => t.Spec.Id == st.Spec.Id);
        if (activePreset?.Catalog?.FamilyId is { Length: > 0 } activeFid)
        {
            _expandedFamilyIds.Add(activeFid);
            _lastVariantByFamily[activeFid] = activePreset.Spec.Id;
        }
        string sidebarKey = ComputeSidebarCatalogKey(st.Spec.Id);
        if (sidebarKey != _lastSidebarCatalogKey)
        {
            RefreshTemplateList();
        }
        string inspectorKey = ComputeInspectorCatalogKey(activePreset);
        if (inspectorKey != _lastInspectorCatalogKey)
        {
            RefreshInspectorFamilySection(activePreset);
        }

        _syncingUi = false;
    }

    private string ComputeSidebarCatalogKey(string activeId)
    {
        string q = TemplateSearchBox.Text.Trim();
        string expanded = string.Join(',', _expandedFamilyIds.OrderBy(static id => id, StringComparer.Ordinal));
        return $"{activeId}|{_categoryFilter}|{q}|{(_isExportingVideo ? 1 : 0)}|{expanded}";
    }

    private string ComputeInspectorCatalogKey(MerchTemplatePreset? activePreset)
    {
        bool customized = MerchTemplateCatalog.IsSpecCustomized(_session.State.Spec, activePreset);
        string recMotion = activePreset?.Catalog?.RecommendedMotion ?? "";
        bool inMotion = _session.State.ViewMode == "motion";
        return $"{_session.State.Spec.Id}|{(customized ? 1 : 0)}|{recMotion}|{(inMotion ? 1 : 0)}|{(_isExportingVideo ? 1 : 0)}";
    }

    private void RefreshCatalogForExportState()
    {
        var activePreset = _session.Templates.FirstOrDefault(t => t.Spec.Id == _session.State.Spec.Id);
        RefreshTemplateList();
        RefreshInspectorFamilySection(activePreset);
    }

    private void SelectTemplateFromUi(MerchTemplatePreset preset)
    {
        if (_isExportingVideo) return;
        if (preset.Spec.Id == _session.State.Spec.Id) return;
        ulong revBefore = _session.State.StateRevision;
        _session.SelectTemplate(preset.Spec.Id);
        if (preset.Catalog?.FamilyId is { Length: > 0 } fid)
        {
            _expandedFamilyIds.Add(fid);
            _lastVariantByFamily[fid] = preset.Spec.Id;
        }
        if (_session.State.StateRevision != revBefore)
        {
            double fullW = preset.Spec.SpineWidthMm is { } sp ? preset.Spec.TrimWidthMm * 2 + sp : preset.Spec.TrimWidthMm;
            int w = (int)Math.Round(fullW);
            int h = (int)Math.Round(preset.Spec.TrimHeightMm);
            bool canCompare = _session.State.ViewMode != "compare";
            ShowToast(
                $"已切换至 {preset.Spec.NameZh} · {w}×{h} mm",
                undoSteps: 0,
                actionTitle: canCompare ? "看看实际大小" : null,
                action: canCompare ? () => _session.SetViewMode("compare") : null);
        }
    }

    private void RefreshInspectorFamilySection(MerchTemplatePreset? activePreset)
    {
        _lastInspectorCatalogKey = ComputeInspectorCatalogKey(activePreset);
        bool customized = MerchTemplateCatalog.IsSpecCustomized(_session.State.Spec, activePreset);
        SpecCustomizedBadge.Visibility = customized ? Visibility.Visible : Visibility.Collapsed;
        ResetSpecBtn.IsEnabled = !_isExportingVideo;

        string? recMotion = activePreset?.Catalog?.RecommendedMotion;
        if (!string.IsNullOrEmpty(recMotion) && _session.State.ViewMode != "motion")
        {
            _inspectorMotionHintAction = recMotion;
            InspectorMotionHintBtn.Content = $"试试「{MerchTemplateCatalog.MotionLabel(recMotion)}」";
            InspectorMotionHintBtn.IsEnabled = !_isExportingVideo;
            InspectorMotionHintBtn.Visibility = Visibility.Visible;
        }
        else
        {
            _inspectorMotionHintAction = null;
            InspectorMotionHintBtn.Visibility = Visibility.Collapsed;
        }

        string? fid = activePreset?.Catalog?.FamilyId;
        var siblings = string.IsNullOrEmpty(fid)
            ? []
            : _session.Templates
                .Where(t => t.Catalog?.FamilyId == fid)
                .OrderBy(t => t.Catalog?.SortOrder ?? 999)
                .ToList();
        InspectorFamilyPills.Children.Clear();
        if (siblings.Count <= 1)
        {
            InspectorFamilySection.Visibility = Visibility.Collapsed;
            return;
        }
        InspectorFamilySection.Visibility = Visibility.Visible;
        InspectorFamilyPills.Children.Add(BuildVariantPillRows(siblings, _session.State.Spec.Id, perRow: 3));
    }

    private UIElement BuildVariantPillRows(IReadOnlyList<MerchTemplatePreset> variants, string activeId, int perRow)
    {
        var outer = new StackPanel { Spacing = 4 };
        for (int i = 0; i < variants.Count; i += perRow)
        {
            var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 5 };
            for (int j = i; j < Math.Min(variants.Count, i + perRow); j++)
            {
                var preset = variants[j];
                bool selected = preset.Spec.Id == activeId;
                string label = preset.Catalog?.VariantLabelZh is { Length: > 0 } vl ? vl : preset.Spec.NameZh;
                var btn = new Button
                {
                    Content = selected ? $"✓ {label}" : label,
                    FontSize = 11,
                    Padding = new Thickness(8, 3, 8, 3),
                    CornerRadius = new CornerRadius(12),
                    IsEnabled = !_isExportingVideo,
                    Style = selected
                        ? (Style)Application.Current.Resources["AccentButtonStyle"]
                        : null,
                };
                ToolTipService.SetToolTip(btn, $"{preset.Spec.NameZh} · {preset.CompactDimensionsLabel}");
                var captured = preset;
                btn.Click += (_, _) => SelectTemplateFromUi(captured);
                row.Children.Add(btn);
            }
            outer.Children.Add(row);
        }
        return outer;
    }

    private void RefreshTemplateList()
    {
        _lastSidebarCatalogKey = ComputeSidebarCatalogKey(_session.State.Spec.Id);
        TemplateSidebarHost.Children.Clear();
        string q = TemplateSearchBox.Text.Trim();
        string activeId = _session.State.Spec.Id;
        var accentBrush = (Brush)Application.Current.Resources["AccentFillColorDefaultBrush"];
        var secondaryBrush = (Brush)Application.Current.Resources["TextFillColorSecondaryBrush"];
        var cardBg = (Brush)Application.Current.Resources["SubtleFillColorSecondaryBrush"];
        var selectedBg = (Brush)Application.Current.Resources["AccentFillColorTertiaryBrush"];

        if (q.Length > 0)
        {
            var hint = MerchTemplateCatalog.GetMotionHint(q);
            if (hint is not null)
            {
                var hintBtn = new Button
                {
                    HorizontalAlignment = HorizontalAlignment.Stretch,
                    HorizontalContentAlignment = HorizontalAlignment.Left,
                    Padding = new Thickness(10, 8, 10, 8),
                    Margin = new Thickness(0, 0, 0, 6),
                    CornerRadius = new CornerRadius(8),
                    IsEnabled = !_isExportingVideo,
                };
                var sp = new StackPanel { Spacing = 1 };
                sp.Children.Add(new TextBlock { Text = hint.LabelZh, FontSize = 12, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
                sp.Children.Add(new TextBlock { Text = hint.HintZh, FontSize = 10.5, Foreground = secondaryBrush, TextWrapping = TextWrapping.Wrap });
                hintBtn.Content = sp;
                string action = hint.Action;
                hintBtn.Click += (_, _) =>
                {
                    if (_isExportingVideo) return;
                    var m = _session.State.Motion;
                    _session.SetMotion(new MerchMotionPrefs
                    {
                        Action = action,
                        Cutout = m.Cutout,
                        VideoShape = m.VideoShape,
                    });
                    _session.SetViewMode("motion");
                };
                TemplateSidebarHost.Children.Add(hintBtn);
            }

            var matches = MerchTemplateCatalog.Search(_session.Templates, q, _categoryFilter);
            if (matches.Count == 0 && hint is null)
            {
                TemplateSidebarHost.Children.Add(new TextBlock
                {
                    Text = "未找到匹配的制品模板",
                    FontSize = 12,
                    Foreground = secondaryBrush,
                    HorizontalAlignment = HorizontalAlignment.Center,
                    Margin = new Thickness(0, 20, 0, 20),
                });
                return;
            }
            foreach (var match in matches)
            {
                TemplateSidebarHost.Children.Add(BuildTemplateRow(match.Preset, activeId, match.MatchedTag, selectedBg, secondaryBrush));
            }
            return;
        }

        string[] order = _categoryFilter == "all"
            ? ["badge", "acrylic", "paper", "book"]
            : [_categoryFilter];
        foreach (string cat in order)
        {
            var families = MerchTemplateCatalog.GroupByFamily(_session.Templates, cat);
            if (families.Count == 0) continue;
            int total = families.Sum(f => f.Variants.Count);
            if (_categoryFilter == "all")
            {
                string catTitle = cat switch
                {
                    "badge" => "吧唧",
                    "acrylic" => "亚克力",
                    "paper" => "纸品",
                    "book" => "装帧",
                    _ => cat,
                };
                var header = new Grid { Margin = new Thickness(4, 8, 4, 2) };
                header.Children.Add(new TextBlock { Text = catTitle, FontSize = 11.5, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, Foreground = secondaryBrush });
                header.Children.Add(new TextBlock
                {
                    Text = families.Count == total ? $"{total}" : $"{families.Count} 系列 · {total} 款",
                    FontSize = 10.5,
                    Foreground = secondaryBrush,
                    HorizontalAlignment = HorizontalAlignment.Right,
                });
                TemplateSidebarHost.Children.Add(header);
            }

            foreach (var fam in families)
            {
                if (fam.Variants.Count <= 1)
                {
                    TemplateSidebarHost.Children.Add(BuildTemplateRow(fam.DefaultPreset, activeId, null, selectedBg, secondaryBrush));
                    continue;
                }

                bool containsActive = fam.Variants.Any(v => v.Spec.Id == activeId);
                bool expanded = _expandedFamilyIds.Contains(fam.FamilyId) || containsActive;
                var display = fam.Variants.FirstOrDefault(v => v.Spec.Id == activeId)
                    ?? (_lastVariantByFamily.TryGetValue(fam.FamilyId, out string? rid) ? fam.Variants.FirstOrDefault(v => v.Spec.Id == rid) : null)
                    ?? fam.DefaultPreset;

                var rowBtn = new Button
                {
                    HorizontalAlignment = HorizontalAlignment.Stretch,
                    HorizontalContentAlignment = HorizontalAlignment.Stretch,
                    Padding = new Thickness(8, 6, 8, 6),
                    CornerRadius = new CornerRadius(7),
                    BorderThickness = new Thickness(containsActive ? 1 : 0),
                    BorderBrush = containsActive ? accentBrush : null,
                    Background = containsActive ? cardBg : new SolidColorBrush(Microsoft.UI.Colors.Transparent),
                };
                var grid = new Grid { ColumnSpacing = 9 };
                grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(28) });
                grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                var badge = new TemplateSilhouetteBadge { Spec = display.Spec };
                Grid.SetColumn(badge, 0);
                grid.Children.Add(badge);
                var textStack = new StackPanel { VerticalAlignment = VerticalAlignment.Center, Spacing = 1 };
                textStack.Children.Add(new TextBlock
                {
                    Text = fam.FamilyNameZh,
                    FontSize = 12.5,
                    FontWeight = containsActive ? Microsoft.UI.Text.FontWeights.SemiBold : Microsoft.UI.Text.FontWeights.Normal,
                    TextTrimming = TextTrimming.CharacterEllipsis,
                });
                textStack.Children.Add(new TextBlock { Text = display.CompactDimensionsLabel, FontSize = 10.5, Foreground = secondaryBrush });
                Grid.SetColumn(textStack, 1);
                grid.Children.Add(textStack);
                var rightMeta = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 5, VerticalAlignment = VerticalAlignment.Center };
                rightMeta.Children.Add(new TextBlock { Text = $"{fam.Variants.Count} 款", FontSize = 10, Foreground = secondaryBrush });
                rightMeta.Children.Add(new TextBlock { Text = expanded ? "▾" : "▸", FontSize = 10.5, Foreground = secondaryBrush });
                Grid.SetColumn(rightMeta, 2);
                grid.Children.Add(rightMeta);
                rowBtn.Content = grid;
                string fid = fam.FamilyId;
                rowBtn.Click += (_, _) =>
                {
                    // Clicking a collapsed unselected family ONLY toggles expansion without modifying design.
                    if (_expandedFamilyIds.Contains(fid) && !containsActive)
                    {
                        _expandedFamilyIds.Remove(fid);
                    }
                    else
                    {
                        _expandedFamilyIds.Add(fid);
                    }
                    RefreshTemplateList();
                };
                TemplateSidebarHost.Children.Add(rowBtn);

                if (expanded)
                {
                    var tray = new Border { Margin = new Thickness(38, 2, 2, 6) };
                    tray.Child = BuildVariantPillRows(fam.Variants, activeId, perRow: 2);
                    TemplateSidebarHost.Children.Add(tray);
                }
            }
        }
    }

    private Button BuildTemplateRow(MerchTemplatePreset preset, string activeId, string? matchedTag, Brush selectedBg, Brush secondaryBrush)
    {
        bool selected = preset.Spec.Id == activeId;
        var btn = new Button
        {
            HorizontalAlignment = HorizontalAlignment.Stretch,
            HorizontalContentAlignment = HorizontalAlignment.Stretch,
            Padding = new Thickness(8, 6, 8, 6),
            CornerRadius = new CornerRadius(7),
            IsEnabled = !_isExportingVideo,
            Background = selected ? selectedBg : new SolidColorBrush(Microsoft.UI.Colors.Transparent),
            BorderThickness = new Thickness(selected ? 1 : 0),
        };
        var grid = new Grid { ColumnSpacing = 9 };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(28) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var badge = new TemplateSilhouetteBadge { Spec = preset.Spec };
        Grid.SetColumn(badge, 0);
        grid.Children.Add(badge);
        var textStack = new StackPanel { VerticalAlignment = VerticalAlignment.Center, Spacing = 1 };
        textStack.Children.Add(new TextBlock
        {
            Text = preset.Spec.NameZh,
            FontSize = 12.5,
            FontWeight = selected ? Microsoft.UI.Text.FontWeights.SemiBold : Microsoft.UI.Text.FontWeights.Normal,
            TextTrimming = TextTrimming.CharacterEllipsis,
        });
        textStack.Children.Add(new TextBlock { Text = preset.CompactDimensionsLabel, FontSize = 10.5, Foreground = secondaryBrush });
        Grid.SetColumn(textStack, 1);
        grid.Children.Add(textStack);
        if (!string.IsNullOrEmpty(matchedTag) || selected)
        {
            var meta = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 5, VerticalAlignment = VerticalAlignment.Center };
            if (!string.IsNullOrEmpty(matchedTag))
            {
                meta.Children.Add(new Border
                {
                    CornerRadius = new CornerRadius(8),
                    Padding = new Thickness(5, 1, 5, 1),
                    Background = (Brush)Application.Current.Resources["SubtleFillColorTertiaryBrush"],
                    Child = new TextBlock { Text = matchedTag, FontSize = 9.5, Foreground = secondaryBrush },
                });
            }
            if (selected)
            {
                meta.Children.Add(new TextBlock { Text = "✓", FontSize = 11.5, FontWeight = Microsoft.UI.Text.FontWeights.Bold });
            }
            Grid.SetColumn(meta, 2);
            grid.Children.Add(meta);
        }
        btn.Content = grid;
        ToolTipService.SetToolTip(btn, $"{preset.Spec.NameZh} · {preset.CompactDimensionsLabel}");
        var captured = preset;
        btn.Click += (_, _) => SelectTemplateFromUi(captured);
        return btn;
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

    private void ShowToast(string message, int undoSteps = 0, string? actionTitle = null, Action? action = null)
    {
        DismissStageGuide(markLearned: false);
        _toastTimer.Stop();
        ToastText.Text = message;
        _toastUndoSteps = undoSteps;
        _toastAction = action;
        if (!string.IsNullOrEmpty(actionTitle) && action is not null)
        {
            ToastActionBtn.Content = actionTitle;
            ToastActionBtn.Visibility = Visibility.Visible;
        }
        else
        {
            ToastActionBtn.Visibility = Visibility.Collapsed;
        }
        ToastUndoBtn.Visibility = undoSteps > 0 ? Visibility.Visible : Visibility.Collapsed;
        ToastBanner.Visibility = Visibility.Visible;
        _toastTimer.Start();
    }

    private string CurrentGuideKey(MerchStateSnapshot st) =>
        st.ViewMode == "motion" ? $"motion:{st.Motion.Action}" : st.ViewMode;

    private void ShowStageGuideIfNeeded(MerchStateSnapshot st)
    {
        string key = CurrentGuideKey(st);
        if (key == _lastGuideKey) return;
        _lastGuideKey = key;

        if (!_prefs.ShowGestureGuides || _learnedGuideKeys.Contains(key) || ToastBanner.Visibility == Visibility.Visible)
        {
            DismissStageGuide(markLearned: false);
            return;
        }

        (string text, string glyph, string prop, double from, double to, double ms) = key switch
        {
            "flat" => ("拖动排版 · 滚轮缩放 · 方向键微调", "\uE7C2", "TranslateX", -5, 5, 1100),
            "showcase" => ("左右拖动查看反光角度", "\uE8AB", "TranslateX", -6, 6, 1000),
            "mockup3d" => ("拖动 360° 旋转 · 点下方播放自动转盘", "\uF158", "TranslateX", -5, 5, 1200),
            "booth" => ("左右拖动微调光影 · 右侧可改宣图文案", "\uE8AB", "TranslateX", -5, 5, 1100),
            "compare" => ("上下拖动切换倾角，对比实测厚度", "\uE7AD", "TranslateY", -4, 4, 950),
            "motion:peel" => ("从边角向内拖动揭开贴纸 · 点下方播放演示", "\uE8AB", "TranslateX", -6, 6, 950),
            "motion:open" => ("左右拖动拆开封装袋 · 点下方播放演示", "\uE8AB", "TranslateX", -6, 6, 950),
            "motion:tear" => ("左右拖动沿虚线撕开 · 点下方播放演示", "\uE8AB", "TranslateX", -6, 6, 950),
            "motion:swing" => ("左右拖动晃动挂件，松手自然回摆", "\uE72C", "Rotation", -16, 16, 900),
            "motion:shaker" => ("左右晃动摇摇乐，看胶囊星星碰撞 · 点下方播放导出", "\uE72C", "Rotation", -14, 14, 850),
            _ => ("拖动舞台预览效果", "\uE7C2", "TranslateX", -4, 4, 1000),
        };

        _guideStoryboard?.Stop();
        StageGuideIconTransform.TranslateX = 0;
        StageGuideIconTransform.TranslateY = 0;
        StageGuideIconTransform.Rotation = 0;

        StageGuideText.Text = text;
        StageGuideIcon.Glyph = glyph;
        StageGuideBanner.Visibility = Visibility.Visible;

        var anim = new DoubleAnimation
        {
            From = from,
            To = to,
            Duration = new Duration(TimeSpan.FromMilliseconds(ms)),
            AutoReverse = true,
            RepeatBehavior = RepeatBehavior.Forever,
            EasingFunction = new SineEase { EasingMode = EasingMode.EaseInOut },
        };
        Storyboard.SetTarget(anim, StageGuideIconTransform);
        Storyboard.SetTargetProperty(anim, prop);
        var sb = new Storyboard();
        sb.Children.Add(anim);
        _guideStoryboard = sb;
        sb.Begin();

        _guideTimer.Stop();
        _guideTimer.Start();
    }

    private void DismissStageGuide(bool markLearned)
    {
        _guideTimer.Stop();
        _guideStoryboard?.Stop();
        _guideStoryboard = null;
        if (markLearned && !string.IsNullOrEmpty(_lastGuideKey))
        {
            if (_learnedGuideKeys.Add(_lastGuideKey))
            {
                _prefs.LearnedGuideKeys.Add(_lastGuideKey);
                _prefs.Save();
            }
        }
        if (StageGuideBanner.Visibility != Visibility.Collapsed)
        {
            StageGuideBanner.Visibility = Visibility.Collapsed;
        }
    }

    private void OnToastActionClick(object sender, RoutedEventArgs e)
    {
        var act = _toastAction;
        _toastTimer.Stop();
        ToastBanner.Visibility = Visibility.Collapsed;
        _toastUndoSteps = 0;
        _toastAction = null;
        ToastActionBtn.Visibility = Visibility.Collapsed;
        act?.Invoke();
    }

    private void OnInspectorMotionHintClick(object sender, RoutedEventArgs e)
    {
        if (_isExportingVideo || string.IsNullOrEmpty(_inspectorMotionHintAction)) return;
        var m = _session.State.Motion;
        _session.SetMotion(new MerchMotionPrefs
        {
            Action = _inspectorMotionHintAction,
            Cutout = m.Cutout,
            VideoShape = m.VideoShape,
        });
        _session.SetViewMode("motion");
    }

    private void OnToastUndoClick(object sender, RoutedEventArgs e)
    {
        MerchAIAgent.UndoLast(_toastUndoSteps, _session);
        _toastTimer.Stop();
        ToastBanner.Visibility = Visibility.Collapsed;
        _toastUndoSteps = 0;
        _toastAction = null;
        ToastActionBtn.Visibility = Visibility.Collapsed;
    }

    // MARK: - Pointer, Wheel & Keyboard Gestures

    private void OnStageDoubleTapped(object sender, DoubleTappedRoutedEventArgs e)
    {
        switch (_session.State.ViewMode)
        {
            case "mockup3d":
                DismissStageGuide(markLearned: true);
                AnimateCameraTo(-0.45f, 0.18f, 1.0f);
                break;
            case "showcase":
            case "booth":
                DismissStageGuide(markLearned: true);
                _session.SetStylingYawLive(0.0);
                _session.CommitLiveUiSync();
                break;
            case "motion":
                DismissStageGuide(markLearned: true);
                _session.ResetMotion();
                break;
        }
    }

    private void OnStagePointerPressed(object sender, PointerRoutedEventArgs e)
    {
        _isDragging = true;
        _yawVelocity = 0;
        _pitchVelocity = 0;
        _camTransActive = false;
        if (_session.State.ViewMode == "mockup3d" && _session.State.TurntablePlaying)
        {
            _session.SetTurntablePlaying(false);
        }
        if (_session.State.ViewMode == "motion")
        {
            _session.SetMotionDragging(true);
        }
        Point pt = e.GetCurrentPoint(StageHost).Position;
        double w = Math.Max(1.0, StageHost.ActualWidth);
        double h = Math.Max(1.0, StageHost.ActualHeight);
        double minDim = Math.Max(1.0, Math.Min(w, h));
        double gx = (pt.X - w * 0.5) / minDim;
        double gy = (pt.Y - h * 0.5) / minDim;
        double c = Math.Cos(-0.05);
        double s = Math.Sin(-0.05);
        _motionGrabCardX = gx * c - gy * s;
        _motionGrabCardY = gx * s + gy * c;
        _motionDirLocked = false;
        _motionDragAngle = _session.State.MotionPose.Angle;
        _motionDragSide = _session.State.MotionPose.Side;
        _lastPointerPos = pt;
        _lastPointerMoveTicks = Environment.TickCount64;
        StageHost.CapturePointer(e.Pointer);
    }

    private void OnStagePointerMoved(object sender, PointerRoutedEventArgs e)
    {
        if (!_isDragging) return;
        DismissStageGuide(markLearned: true);
        Point cur = e.GetCurrentPoint(StageHost).Position;
        double dx = cur.X - _lastPointerPos.X;
        double dy = cur.Y - _lastPointerPos.Y;
        long now = Environment.TickCount64;
        double dt = Math.Clamp((now - _lastPointerMoveTicks) / 1000.0, 1.0 / 240.0, 0.1);
        _lastPointerPos = cur;
        _lastPointerMoveTicks = now;

        double w = Math.Max(1.0, StageHost.ActualWidth);
        double h = Math.Max(1.0, StageHost.ActualHeight);
        var st = _session.State;

        switch (st.ViewMode)
        {
            case "flat":
                _session.PanArtwork(dx / w * 1.4, dy / h * 1.4);
                break;
            case "mockup3d":
                float dYaw = (float)(dx / w * 3.4);
                float dPitch = (float)(dy / h * 2.4);
                _yawVelocity = _yawVelocity * 0.45f + (dYaw / (float)dt) * 0.55f;
                _pitchVelocity = _pitchVelocity * 0.45f + (dPitch / (float)dt) * 0.55f;
                _session.SetCamera(st.CameraYaw + dYaw, st.CameraPitch + dPitch, st.Zoom);
                break;
            case "showcase":
            case "booth":
                _session.SetStylingYawLive(st.Styling.Yaw + dx / w * 90.0);
                break;
            case "compare":
                _session.SetCompareTiltLive(st.CompareTiltDeg + dy / h * 110.0);
                break;
            case "motion":
                double minDim = Math.Max(1.0, Math.Min(w, h));
                switch (st.Motion.Action)
                {
                    case "peel":
                    {
                        double c = Math.Cos(-0.05);
                        double s = Math.Sin(-0.05);
                        double dxC = (dx * c - dy * s) / minDim;
                        double dyC = (dx * s + dy * c) / minDim;
                        if (!_motionDirLocked && (Math.Abs(dxC) > 0.0005 || Math.Abs(dyC) > 0.0005))
                        {
                            if (st.MotionPose.Amount < 0.12)
                            {
                                _motionDragAngle = Math.Sqrt(_motionGrabCardX * _motionGrabCardX + _motionGrabCardY * _motionGrabCardY) >= 0.08
                                    ? Math.Atan2(_motionGrabCardY, _motionGrabCardX)
                                    : Math.Atan2(-dyC, -dxC);
                                _motionDragSide = 1.0;
                            }
                            _motionDirLocked = true;
                        }
                        double delta = (-dxC * Math.Cos(_motionDragAngle) * _motionDragSide - dyC * Math.Sin(_motionDragAngle)) * 2.2;
                        _session.ScrubMotion(Math.Clamp(st.MotionPose.Amount + delta, 0, 1), _motionDragAngle, _motionDragSide);
                        break;
                    }
                    case "open":
                    {
                        double delta = st.MotionPose.Amount < 0.50
                            ? (dx / minDim * 1.8 + dy / minDim * 0.3)
                            : (dx / minDim * 0.5 + dy / minDim * 1.8);
                        _session.ScrubMotion(Math.Clamp(st.MotionPose.Amount + delta, 0, 1));
                        break;
                    }
                    case "tear":
                    {
                        double delta = dx / minDim * 1.6 + dy / minDim * 0.9;
                        _session.ScrubMotion(Math.Clamp(st.MotionPose.Amount + delta, 0, 1));
                        break;
                    }
                    case "shaker":
                    {
                        double delta = dx / minDim * 2.6;
                        _session.ScrubMotion(Math.Clamp(st.MotionPose.Amount + delta, -1, 1));
                        break;
                    }
                    default:
                    {
                        double delta = dx / minDim * 2.2;
                        _session.ScrubMotion(Math.Clamp(st.MotionPose.Amount + delta, -1, 1));
                        break;
                    }
                }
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
            return;
        }
        if (_session.State.ViewMode == "mockup3d")
        {
            bool stale = (Environment.TickCount64 - _lastPointerMoveTicks) > 80;
            if (stale || (MathF.Abs(_yawVelocity) < 0.12f && MathF.Abs(_pitchVelocity) < 0.12f))
            {
                _yawVelocity = 0;
                _pitchVelocity = 0;
                _session.CommitLiveUiSync();
            }
            else
            {
                _yawVelocity = Math.Clamp(_yawVelocity, -10f, 10f);
                _pitchVelocity = Math.Clamp(_pitchVelocity, -6f, 6f);
            }
            return;
        }
        if (_session.State.ViewMode == "motion")
        {
            _session.SetMotionDragging(false);
            if (!_session.IsMotionActive)
            {
                _session.CommitLiveUiSync();
            }
            return;
        }
        _session.CommitLiveUiSync();
    }

    private void OnStagePointerWheelChanged(object sender, PointerRoutedEventArgs e)
    {
        DismissStageGuide(markLearned: true);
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
        bool ctrlDown = Microsoft.UI.Input.InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Control)
            .HasFlag(CoreVirtualKeyStates.Down);
        if (ctrlDown && (int)e.Key == 188)
        {
            e.Handled = true;
            _ = ShowSettingsDialogAsync();
            return;
        }
        if (_session.State.ViewMode != "flat") return;
        double step = 0.01;
        switch (e.Key)
        {
            case VirtualKey.Left: DismissStageGuide(markLearned: true); _session.PanArtwork(-step, 0); _session.CommitGesture(); e.Handled = true; break;
            case VirtualKey.Right: DismissStageGuide(markLearned: true); _session.PanArtwork(step, 0); _session.CommitGesture(); e.Handled = true; break;
            case VirtualKey.Up: DismissStageGuide(markLearned: true); _session.PanArtwork(0, -step); _session.CommitGesture(); e.Handled = true; break;
            case VirtualKey.Down: DismissStageGuide(markLearned: true); _session.PanArtwork(0, step); _session.CommitGesture(); e.Handled = true; break;
        }
    }

    // MARK: - Keyboard Accelerators

    private void OnAccelAI(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) { args.Handled = true; _ = ShowAIAssistantDialogAsync(); }
    private void OnAccelSearchTemplates(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args)
    {
        args.Handled = true;
        if (SidebarPane.Visibility != Visibility.Visible)
        {
            SetSidebarVisible(true);
        }
        TemplateSearchBox.Focus(FocusState.Programmatic);
    }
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
                if (await _session.ImportImageFileAsync(file))
                {
                    ApplyImportDefaultsToArtwork();
                    ShowToast($"已导入 {file.Name}");
                }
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

    private void OnOpenSettingsClick(object sender, RoutedEventArgs e) => _ = ShowSettingsDialogAsync();

    private async Task ShowSettingsDialogAsync(string initialTab = "general")
    {
        if (_isSettingsDialogOpen || RootGrid.XamlRoot is null) return;
        _isSettingsDialogOpen = true;
        bool openHelpAfterClose = false;
        try
        {
            await MerchSettingsDialog.ShowAsync(
                RootGrid.XamlRoot,
                RootGrid.RequestedTheme,
                _prefs,
                onAppearanceChanged: mode =>
                {
                    _prefs.AppearanceMode = mode;
                    return ApplyAppearanceFromPreferences();
                },
                onSoundFeedbackChanged: enabled =>
                {
                    _session.FeedbackEnabled = enabled;
                    FeedbackCheck.IsChecked = enabled;
                },
                onShowGestureGuidesChanged: show =>
                {
                    if (!show)
                    {
                        DismissStageGuide(markLearned: false);
                    }
                    else
                    {
                        _lastGuideKey = null;
                        ShowStageGuideIfNeeded(_session.State);
                    }
                },
                onResetGuides: () =>
                {
                    _learnedGuideKeys.Clear();
                    _prefs.LearnedGuideKeys.Clear();
                    _prefs.ShowGestureGuides = true;
                    _prefs.Save();
                    _lastGuideKey = null;
                    ShowStageGuideIfNeeded(_session.State);
                },
                onReplayHelpGuide: () => openHelpAfterClose = true,
                onResetAllDefaults: () =>
                {
                    _prefs.ResetToDefaults();
                    _learnedGuideKeys.Clear();
                    _session.FeedbackEnabled = _prefs.SoundFeedbackEnabled;
                    FeedbackCheck.IsChecked = _prefs.SoundFeedbackEnabled;
                    _lastGuideKey = null;
                    ApplyAppearanceFromPreferences();
                },
                initialTab: initialTab);
        }
        finally
        {
            _isSettingsDialogOpen = false;
        }

        if (openHelpAfterClose)
        {
            await ShowHelpGuideAsync();
        }
    }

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

    private void OnTransformSliderCaptureLost(object sender, PointerRoutedEventArgs e)
    {
        if (_syncingUi) return;
        _session.SetTransform(_session.State.Transform, live: false);
    }

    private void OnTransformSliderKeyUp(object sender, KeyRoutedEventArgs e)
    {
        if (_syncingUi) return;
        if (e.Key is VirtualKey.Left or VirtualKey.Right or VirtualKey.Up or VirtualKey.Down
            or VirtualKey.Home or VirtualKey.End or VirtualKey.PageUp or VirtualKey.PageDown)
        {
            _session.SetTransform(_session.State.Transform, live: false);
        }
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

    private void OnStickerBorderChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_syncingUi || StickerBorderCombo.SelectedItem is not ComboBoxItem item || item.Tag is not string raw) return;
        if (!double.TryParse(raw, System.Globalization.NumberStyles.Float, System.Globalization.CultureInfo.InvariantCulture, out double mm)) return;
        _session.UpdateCutPolicy("alpha", true, mm);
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
    private void AnimateCameraTo(float yawRad, float pitchRad, float zoom)
    {
        if (_session.State.TurntablePlaying)
        {
            _session.SetTurntablePlaying(false);
        }
        if (!_uiSettings.AnimationsEnabled)
        {
            _camTransActive = false;
            _session.SetCamera(yawRad, Math.Clamp(pitchRad, -1.4f, 1.4f), Math.Clamp(zoom, 0.25f, 4.0f));
            _session.CommitLiveUiSync();
            return;
        }
        _camStartYaw = _session.State.CameraYaw;
        _camStartPitch = _session.State.CameraPitch;
        _camStartZoom = _session.State.Zoom;
        _camTargetYaw = yawRad;
        _camTargetPitch = Math.Clamp(pitchRad, -1.4f, 1.4f);
        _camTargetZoom = Math.Clamp(zoom, 0.25f, 4.0f);
        _camTransElapsed = 0;
        _camTransActive = true;
        _needsRedraw = true;
    }

    private void OnResetCameraClick(object sender, RoutedEventArgs e) => AnimateCameraTo(-0.45f, 0.18f, 1.0f);
    private void OnCamFrontClick(object sender, RoutedEventArgs e) { DismissStageGuide(markLearned: true); AnimateCameraTo(0f, 0f, 1.0f); }
    private void OnCamTiltedClick(object sender, RoutedEventArgs e) { DismissStageGuide(markLearned: true); AnimateCameraTo(-0.45f, 0.18f, 1.0f); }
    private void OnCamSideClick(object sender, RoutedEventArgs e) { DismissStageGuide(markLearned: true); AnimateCameraTo(-1.24f, 0.10f, 1.0f); }
    private void OnCamBackClick(object sender, RoutedEventArgs e) { DismissStageGuide(markLearned: true); AnimateCameraTo(MathF.PI - 0.25f, 0.08f, 1.0f); }

    private void OnTurntablePlayClick(object sender, RoutedEventArgs e)
    {
        DismissStageGuide(markLearned: true);
        _camTransActive = false;
        _session.SetTurntablePlaying(!_session.State.TurntablePlaying);
    }

    private void OnTurntablePresetClick(object sender, RoutedEventArgs e)
    {
        if (_syncingUi || sender is not Button btn || btn.Tag is not string preset) return;
        DismissStageGuide(markLearned: true);
        _camTransActive = false;
        var t = _session.State.Turntable;
        t.Preset = preset;
        _session.SetTurntable(t, autoplay: true);
    }

    private void OnTurntableOptionsChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_syncingUi) return;
        var t = _session.State.Turntable;
        t.Speed = SelectedTag(TurntableSpeedBox) ?? t.Speed;
        t.VideoShape = SelectedTag(TurntableVideoShapeBox) ?? t.VideoShape;
        _session.SetTurntable(t, autoplay: false);
    }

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
        bool enabled = FeedbackCheck.IsChecked == true;
        _session.FeedbackEnabled = enabled;
        _prefs.SoundFeedbackEnabled = enabled;
        _prefs.Save();
    }

    private void OnMotionPlayClick(object sender, RoutedEventArgs e) =>
        _session.SetMotionPlaying(!_session.State.MotionPlaying);

    private void OnMotionScrubChanged(object sender, RangeBaseValueChangedEventArgs e)
    {
        if (_syncingUi) return;
        double mapped = (_session.State.Motion.Action is "swing" or "shaker") ? e.NewValue * 2.0 - 1.0 : e.NewValue;
        _session.ScrubMotion(mapped, _session.State.MotionPose.Angle, _session.State.MotionPose.Side);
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

        bool openSettingsAfterClose = false;
        bool hasCloudKey = !string.IsNullOrWhiteSpace(config.ApiKey);
        var aiStatusDot = new Ellipse
        {
            Width = 7,
            Height = 7,
            VerticalAlignment = VerticalAlignment.Center,
            Fill = new SolidColorBrush(hasCloudKey
                ? Windows.UI.Color.FromArgb(255, 52, 199, 89)
                : Windows.UI.Color.FromArgb(140, 142, 142, 147)),
        };
        var aiModeLabel = new TextBlock
        {
            Text = hasCloudKey ? $"已配置云端模型（{config.Model}）" : "本地离线规则模式",
            FontSize = 12,
            Opacity = 0.72,
            VerticalAlignment = VerticalAlignment.Center,
        };
        var openSettingsBtn = new HyperlinkButton
        {
            Content = "前往设置配置…",
            FontSize = 12,
            Padding = new Thickness(4, 2, 4, 2),
            HorizontalAlignment = HorizontalAlignment.Right,
        };
        var aiFooter = new Grid();
        aiFooter.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        aiFooter.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var aiModeStack = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, VerticalAlignment = VerticalAlignment.Center };
        aiModeStack.Children.Add(aiStatusDot);
        aiModeStack.Children.Add(aiModeLabel);
        Grid.SetColumn(aiModeStack, 0);
        Grid.SetColumn(openSettingsBtn, 1);
        aiFooter.Children.Add(aiModeStack);
        aiFooter.Children.Add(openSettingsBtn);

        var contentStack = new StackPanel { Spacing = 10, MinWidth = 460 };
        contentStack.Children.Add(promptBox);
        contentStack.Children.Add(quickScroll);
        contentStack.Children.Add(statusText);
        contentStack.Children.Add(receiptPanel);
        contentStack.Children.Add(new Border
        {
            Height = 1,
            Background = new SolidColorBrush(Windows.UI.Color.FromArgb(36, 128, 128, 128)),
        });
        contentStack.Children.Add(aiFooter);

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

        openSettingsBtn.Click += (_, _) =>
        {
            openSettingsAfterClose = true;
            dialog.Hide();
        };

        void ExecutePrompt(string text)
        {
            var actions = MerchAIAgent.PlanLocally(text, _session.State, _session.Templates);
            var record = MerchAIAgent.Execute(
                text,
                actions,
                _session,
                onExport: kind => _ = HandleAIExportAsync(kind),
                onOpenPreflight: () => _ = ShowPreflightDialogAsync(),
                onThemeChanged: mode =>
                {
                    _prefs.AppearanceMode = MerchPreferencesStore.NormalizeAppearanceMode(mode);
                    _prefs.Save();
                },
                onFeedbackChanged: enabled =>
                {
                    _prefs.SoundFeedbackEnabled = enabled;
                    _prefs.Save();
                    FeedbackCheck.IsChecked = enabled;
                });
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
                var rec = MerchAIAgent.ExecuteValidatedCommands(
                    p,
                    summary,
                    commands,
                    _session,
                    onThemeChanged: mode =>
                    {
                        _prefs.AppearanceMode = MerchPreferencesStore.NormalizeAppearanceMode(mode);
                        _prefs.Save();
                    });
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

        if (openSettingsAfterClose)
        {
            await ShowSettingsDialogAsync("ai");
        }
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
            ApplyImportDefaultsToArtwork();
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
    private void OnExportBundleZipClick(object sender, RoutedEventArgs e) => _ = ExportBundleZipAsync();
    private void OnExportPdfRgbClick(object sender, RoutedEventArgs e) => _ = ExportPdfAsync(false);
    private void OnExportPdfCmykClick(object sender, RoutedEventArgs e) => _ = ExportPdfAsync(true);
    private void OnExportPsdRgbClick(object sender, RoutedEventArgs e) => _ = ExportPsdAsync(false);
    private void OnExportPsdCmykClick(object sender, RoutedEventArgs e) => _ = ExportPsdAsync(true);
    private void OnExportTrimPngClick(object sender, RoutedEventArgs e) => _ = ExportPngAsync("trim");
    private void OnExportProofPngClick(object sender, RoutedEventArgs e) => _ = ExportPngAsync("proof");
    private void OnExportShowcasePngClick(object sender, RoutedEventArgs e) => _ = ExportStagePngAsync("showcase", 1440, 1440, "showcase");
    private void OnExportMockupPngClick(object sender, RoutedEventArgs e) => _ = ExportStagePngAsync("mockup3d", 1440, 1440, "mockup");
    private void OnExportPosterPngClick(object sender, RoutedEventArgs e) => _ = ExportPosterPngAsync();
    private void OnExportComparePngClick(object sender, RoutedEventArgs e) => _ = ExportStagePngAsync("compare", 1440, 1080, "compare");
    private void OnExportSvgClick(object sender, RoutedEventArgs e) => _ = ExportSvgAsync();
    private void OnExportMp4Click(object sender, RoutedEventArgs e) => _ = ExportMp4Async();
    private void OnExportTurntableMp4Click(object sender, RoutedEventArgs e) => _ = ExportTurntableMp4Async();
    private void OnShowHelpGuideClick(object sender, RoutedEventArgs e) => _ = ShowHelpGuideAsync();

    private void OnBleedFillChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_syncingUi) return;
        string mode = (BleedFillCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "none";
        _session.SetBleedFill(mode);
    }

    private async Task ShowHelpGuideAsync()
    {
        var steps = new (string Title, string Desc)[]
        {
            ("1. 选模板", "先选制品（吧唧、亚克力、明信片或本子），画布按真实毫米与出血自动建好。"),
            ("2. 导图调构图", "导入图片并缩放定位；原图没画出血时可开启「镜像 / 边缘」自动补出血。"),
            ("3. 预览确认效果", "在实物预览、3D 样机或同人摊位确认反光、厚度和最终裁切范围。"),
            ("4. 一键保存送印", "导出「印刷稿 PNG」或「送印打包 ZIP」，自动裁切为准确尺寸并写入 DPI。"),
        };
        int idx = 0;
        var titleBlock = new TextBlock { FontSize = 18, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, Text = steps[0].Title };
        var descBlock = new TextBlock { FontSize = 13.5, TextWrapping = TextWrapping.Wrap, Opacity = 0.85, Text = steps[0].Desc };
        var nextBtn = new Button { Content = "下一步" };
        var prevBtn = new Button { Content = "上一步", IsEnabled = false };
        void Refresh()
        {
            titleBlock.Text = steps[idx].Title;
            descBlock.Text = steps[idx].Desc;
            prevBtn.IsEnabled = idx > 0;
            nextBtn.IsEnabled = idx < steps.Length - 1;
        }
        prevBtn.Click += (_, _) => { if (idx > 0) { idx--; Refresh(); } };
        nextBtn.Click += (_, _) => { if (idx < steps.Length - 1) { idx++; Refresh(); } };
        var navRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        navRow.Children.Add(prevBtn);
        navRow.Children.Add(nextBtn);
        var panel = new StackPanel { Spacing = 12, MinWidth = 380 };
        panel.Children.Add(titleBlock);
        panel.Children.Add(descBlock);
        panel.Children.Add(navRow);
        var dlg = new ContentDialog
        {
            Title = "30 秒送印引导",
            Content = panel,
            CloseButtonText = "开始使用",
            RequestedTheme = RootGrid.RequestedTheme,
            XamlRoot = RootGrid.XamlRoot,
        };
        await dlg.ShowAsync();
    }

    private async Task ExportPngAsync(string kind)
    {
        if (kind == "print" && _prefs.PreflightGateOnPrintExport && (_session.State.Preflight?.TotalIssueCount ?? 0) > 0)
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
        string defaultName = System.IO.Path.GetFileNameWithoutExtension(_session.GetDeliveryFilename(kind));
        var file = await CreateSavePicker(defaultName, "PNG Image", ".png").PickSaveFileAsync();
        if (file is not null)
        {
            await FileIO.WriteBytesAsync(file, bytes);
            ShowToast($"已保存至 {file.Name}");
        }
    }

    private async Task ExportBundleZipAsync()
    {
        byte[]? bytes = _session.ExportPrintBundleZip();
        if (bytes is null) return;
        string defaultName = System.IO.Path.GetFileNameWithoutExtension(_session.GetDeliveryFilename("bundle"));
        var file = await CreateSavePicker(defaultName, "ZIP Archive", ".zip").PickSaveFileAsync();
        if (file is not null)
        {
            await FileIO.WriteBytesAsync(file, bytes);
            ShowToast($"已保存送印包：{file.Name}");
        }
    }

    private async Task ExportPdfAsync(bool cmyk)
    {
        byte[]? bytes = _session.ExportPrintPdf(cmyk);
        if (bytes is null) return;
        string kind = cmyk ? "pdf_cmyk" : "pdf";
        string defaultName = System.IO.Path.GetFileNameWithoutExtension(_session.GetDeliveryFilename(kind));
        var file = await CreateSavePicker(defaultName, "PDF Document", ".pdf").PickSaveFileAsync();
        if (file is not null)
        {
            await FileIO.WriteBytesAsync(file, bytes);
            ShowToast($"已保存印厂 PDF：{file.Name}");
        }
    }

    private async Task ExportPsdAsync(bool cmyk)
    {
        byte[]? bytes = _session.ExportPrintPsd(cmyk);
        if (bytes is null) return;
        string kind = cmyk ? "psd_cmyk" : "psd";
        string defaultName = System.IO.Path.GetFileNameWithoutExtension(_session.GetDeliveryFilename(kind));
        var file = await CreateSavePicker(defaultName, "Photoshop PSD", ".psd").PickSaveFileAsync();
        if (file is not null)
        {
            await FileIO.WriteBytesAsync(file, bytes);
            ShowToast($"已保存分层 PSD：{file.Name}");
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
        string defaultName = System.IO.Path.GetFileNameWithoutExtension(_session.GetDeliveryFilename("svg"));
        var file = await CreateSavePicker(defaultName, "SVG Vector", ".svg").PickSaveFileAsync();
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
        RefreshCatalogForExportState();
        ExportMp4Btn.IsEnabled = false;
        ExportMp4Btn.Content = "正在导出 MP4…";
        try
        {
            await MerchVideoExporter.ExportMotionMp4Async(
                _session,
                file,
                _session.State.Motion.VideoShape,
                includeAudio: _prefs.IncludeAudioInVideoExport);
            ShowToast($"动态视频已导出：{file.Name}");
        }
        catch (Exception ex)
        {
            ShowToast($"视频导出失败：{ex.Message}");
        }
        finally
        {
            _isExportingVideo = false;
            RefreshCatalogForExportState();
            ExportMp4Btn.IsEnabled = true;
            ExportMp4Btn.Content = "导出 6 秒动态视频 MP4";
        }
    }

    private async Task ExportTurntableMp4Async()
    {
        if (_isExportingVideo) return;
        string preset = _session.State.Turntable.Preset;
        var file = await CreateSavePicker($"saier-{_session.State.Spec.Id}-3d-{preset}", "MP4 Video", ".mp4").PickSaveFileAsync();
        if (file is null) return;
        if (_session.State.TurntablePlaying)
        {
            _session.SetTurntablePlaying(false);
        }
        _isExportingVideo = true;
        RefreshCatalogForExportState();
        Export3dMp4Btn.IsEnabled = false;
        Export3dMp4Btn.Content = "正在导出 MP4…";
        try
        {
            await MerchVideoExporter.ExportTurntableMp4Async(
                _session,
                file,
                _session.State.Turntable.VideoShape,
                _session.State.Turntable.Speed,
                onProgress: p => DispatcherQueue.TryEnqueue(() =>
                    Export3dMp4Btn.Content = $"正在导出 MP4… {(int)Math.Round(p * 100)}%"));
            ShowToast($"3D 展示视频已导出：{file.Name}");
        }
        catch (Exception ex)
        {
            ShowToast($"视频导出失败：{ex.Message}");
        }
        finally
        {
            _isExportingVideo = false;
            RefreshCatalogForExportState();
            Export3dMp4Btn.IsEnabled = true;
            Export3dMp4Btn.Content = "导出 3D 展示视频 MP4";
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
