using System.Collections.ObjectModel;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using Microsoft.UI;
using Microsoft.UI.Input;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using SaierWin.Controls;
using SaierWin.Dialogs;
using SaierWin.Interop;
using SaierWin.Models;
using SaierWin.Services;
using Windows.ApplicationModel.DataTransfer;
using Windows.Foundation;
using Windows.Graphics;
using Windows.System;
using Windows.UI;
using Windows.UI.ViewManagement;

namespace SaierWin;

public enum LayerDropIndicator
{
    None,
    Above,
    IntoGroup,
    Below,
    BelowRoot,
}

public sealed partial class LayerRowViewModel : INotifyPropertyChanged
{
    public event PropertyChangedEventHandler? PropertyChanged;

    public ulong Id { get; init; }
    public ulong? ParentId { get; private set; }
    public string Name { get; private set; } = "";
    public string KindId { get; private set; } = "raster";
    public int Depth { get; private set; }
    public bool Visible { get; private set; }
    public float Opacity { get; private set; }
    public string BlendMode { get; private set; } = "normal";
    public bool LockAlpha { get; private set; }
    public bool ClippingMask { get; private set; }
    public bool Locked { get; private set; }
    public bool SelectionSource { get; private set; }
    public bool HasMask { get; private set; }
    public bool IsActive { get; private set; }
    public bool IsSelected { get; private set; }
    public bool IsGroup { get; private set; }
    public bool Collapsed { get; private set; }
    public WriteableBitmap? Thumbnail { get; private set; }

    private LayerDropIndicator _dropIndicator = LayerDropIndicator.None;
    public LayerDropIndicator DropIndicator
    {
        get => _dropIndicator;
        set
        {
            if (_dropIndicator == value) return;
            _dropIndicator = value;
            Raise(nameof(DropAboveVisibility));
            Raise(nameof(DropBelowVisibility));
            Raise(nameof(DropBelowRootVisibility));
            Raise(nameof(DropIntoVisibility));
            Raise(nameof(DropIntoOverlayBackground));
        }
    }

    public Visibility DropAboveVisibility => _dropIndicator == LayerDropIndicator.Above ? Visibility.Visible : Visibility.Collapsed;
    public Visibility DropBelowVisibility => _dropIndicator == LayerDropIndicator.Below ? Visibility.Visible : Visibility.Collapsed;
    public Visibility DropBelowRootVisibility => _dropIndicator == LayerDropIndicator.BelowRoot ? Visibility.Visible : Visibility.Collapsed;
    public Visibility DropIntoVisibility => _dropIndicator == LayerDropIndicator.IntoGroup ? Visibility.Visible : Visibility.Collapsed;
    public Brush DropIntoOverlayBackground => new SolidColorBrush(Color.FromArgb(_isDark ? (byte)44 : (byte)30, 59, 130, 246));

    private bool _isDark = true;

    public Thickness IndentMargin => new(Math.Min(Depth, 4) * 14, 0, 0, 0);
    public Visibility IndentGuideVisibility => Depth > 0 ? Visibility.Visible : Visibility.Collapsed;
    public double RowContentOpacity => Visible ? 1.0 : 0.48;
    public Windows.UI.Text.FontWeight TitleFontWeight => (IsGroup || IsActive)
        ? Microsoft.UI.Text.FontWeights.SemiBold
        : Microsoft.UI.Text.FontWeights.Normal;
    public Brush GroupRowBackground => IsGroup
        ? new SolidColorBrush(Color.FromArgb(_isDark ? (byte)22 : (byte)14, 128, 134, 152))
        : new SolidColorBrush(Color.FromArgb(0, 0, 0, 0));
    public string VisibleIconGlyph => Visible ? "\uE7B3" : "";
    public string VisibleTooltip => Visible ? "隐藏图层" : "显示图层";
    public string TargetIconGlyph => Locked ? "\uE72E" : (IsActive ? "\uE70F" : (IsSelected ? "\uE73E" : ""));
    public string TargetTooltip => Locked
        ? "已锁定 · 点击解锁"
        : (IsActive ? "当前编辑图层（点击切换多选）" : (IsSelected ? "已多选 · 点击取消" : "点击加入多选图层"));
    public Visibility GroupChevronVisibility => IsGroup ? Visibility.Visible : Visibility.Collapsed;
    public string GroupChevronGlyph => Collapsed ? "\uE76C" : "\uE70D";
    public Visibility ThumbnailVisibility => IsGroup ? Visibility.Collapsed : Visibility.Visible;
    public Visibility ClippingVisibility => ClippingMask ? Visibility.Visible : Visibility.Collapsed;

    public string DisplayTitle
    {
        get
        {
            string mask = HasMask ? " [M]" : "";
            string selSrc = SelectionSource ? " [选]" : "";
            return $"{Name}{mask}{selSrc}";
        }
    }

    public string BlendModeText => BlendMode switch
    {
        "normal" => "正常",
        "multiply" => "正片叠底",
        "screen" => "滤色",
        "overlay" => "叠加",
        "add_glow" => "发光",
        "darken" => "变暗",
        "lighten" => "变亮",
        _ => BlendMode,
    };

    public string OpacityText => $"{Math.Round(Opacity * 100f)}%";

    private static Brush LookupMutedTextBrush() =>
        Application.Current.Resources.TryGetValue("TextFillColorSecondaryBrush", out object? br) && br is Brush b
            ? b
            : new SolidColorBrush(Color.FromArgb(170, 130, 134, 145));

    public Brush BlendModeForeground => BlendMode != "normal"
        ? new SolidColorBrush(_isDark ? Color.FromArgb(255, 192, 132, 252) : Color.FromArgb(255, 126, 34, 206))
        : LookupMutedTextBrush();

    public Brush OpacityForeground => Opacity < 0.995f
        ? new SolidColorBrush(_isDark ? Color.FromArgb(255, 45, 212, 191) : Color.FromArgb(255, 15, 118, 110))
        : LookupMutedTextBrush();

    public string MetaText => $"{BlendModeText} · {OpacityText}";

    internal void UpdateFrom(LayerItemDto l, WriteableBitmap? thumb, bool isDark)
    {
        bool titleChanged = false;
        bool metaChanged = false;
        bool targetChanged = false;
        bool visChanged = false;
        bool groupChanged = false;
        bool depthChanged = false;
        bool themeChanged = _isDark != isDark;
        _isDark = isDark;

        if (ParentId != l.ParentId) { ParentId = l.ParentId; Raise(nameof(ParentId)); }
        if (Name != l.Name) { Name = l.Name; titleChanged = true; Raise(nameof(Name)); }
        if (KindId != l.KindId) { KindId = l.KindId; Raise(nameof(KindId)); }
        if (Depth != l.Depth) { Depth = l.Depth; depthChanged = true; Raise(nameof(Depth)); }
        if (Visible != l.Visible) { Visible = l.Visible; visChanged = true; Raise(nameof(Visible)); }
        if (MathF.Abs(Opacity - l.Opacity) > 1e-4f) { Opacity = l.Opacity; metaChanged = true; Raise(nameof(Opacity)); }
        if (BlendMode != l.BlendMode) { BlendMode = l.BlendMode; metaChanged = true; Raise(nameof(BlendMode)); }
        if (LockAlpha != l.LockAlpha) { LockAlpha = l.LockAlpha; Raise(nameof(LockAlpha)); }
        if (ClippingMask != l.ClippingMask) { ClippingMask = l.ClippingMask; Raise(nameof(ClippingMask)); Raise(nameof(ClippingVisibility)); }
        if (Locked != l.Locked) { Locked = l.Locked; targetChanged = true; Raise(nameof(Locked)); }
        if (SelectionSource != l.SelectionSource) { SelectionSource = l.SelectionSource; titleChanged = true; Raise(nameof(SelectionSource)); }
        if (HasMask != l.HasMask) { HasMask = l.HasMask; titleChanged = true; Raise(nameof(HasMask)); }
        if (IsActive != l.IsActive) { IsActive = l.IsActive; targetChanged = true; Raise(nameof(IsActive)); }
        if (IsSelected != l.IsSelected) { IsSelected = l.IsSelected; targetChanged = true; Raise(nameof(IsSelected)); }
        if (IsGroup != l.IsGroup) { IsGroup = l.IsGroup; groupChanged = true; Raise(nameof(IsGroup)); }
        if (Collapsed != l.Collapsed) { Collapsed = l.Collapsed; groupChanged = true; Raise(nameof(Collapsed)); }
        if (!ReferenceEquals(Thumbnail, thumb)) { Thumbnail = thumb; Raise(nameof(Thumbnail)); }

        if (titleChanged) Raise(nameof(DisplayTitle));
        if (depthChanged) { Raise(nameof(IndentMargin)); Raise(nameof(IndentGuideVisibility)); }
        if (metaChanged || themeChanged)
        {
            Raise(nameof(MetaText));
            Raise(nameof(BlendModeText));
            Raise(nameof(OpacityText));
            Raise(nameof(BlendModeForeground));
            Raise(nameof(OpacityForeground));
        }
        if (visChanged)
        {
            Raise(nameof(VisibleIconGlyph));
            Raise(nameof(VisibleTooltip));
            Raise(nameof(RowContentOpacity));
        }
        if (targetChanged)
        {
            Raise(nameof(TargetIconGlyph));
            Raise(nameof(TargetTooltip));
            Raise(nameof(TitleFontWeight));
        }
        if (groupChanged || themeChanged)
        {
            Raise(nameof(GroupChevronVisibility));
            Raise(nameof(GroupChevronGlyph));
            Raise(nameof(ThumbnailVisibility));
            Raise(nameof(GroupRowBackground));
            Raise(nameof(TitleFontWeight));
        }
        if (themeChanged)
        {
            Raise(nameof(DropIntoOverlayBackground));
        }
    }

    private void Raise(string propertyName) =>
        PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(propertyName));
}

public sealed partial class MainWindow : Window
{
    private static readonly Color[] IllustrationSwatches =
    [
        Color.FromArgb(255, 23, 26, 36),
        Color.FromArgb(255, 250, 250, 250),
        Color.FromArgb(255, 37, 99, 235),
        Color.FromArgb(255, 6, 182, 212),
        Color.FromArgb(255, 34, 197, 94),
        Color.FromArgb(255, 250, 204, 21),
        Color.FromArgb(255, 255, 107, 74),
        Color.FromArgb(255, 236, 72, 153),
        Color.FromArgb(255, 139, 92, 246),
        Color.FromArgb(255, 245, 208, 186),
        Color.FromArgb(255, 164, 108, 91),
        Color.FromArgb(255, 96, 110, 139),
    ];

    private readonly StudioSession _session;
    private readonly CanvasInputController _canvasInput;
    private readonly WintabTabletService _wintabService;
    private IndependentCanvasInputService? _independentInput;
    private readonly ObservableCollection<LayerRowViewModel> _layerRows = [];
    private readonly Dictionary<ulong, WriteableBitmap> _layerThumbs = [];
    private readonly Dictionary<ulong, ulong> _layerThumbRevs = [];
    private readonly Dictionary<string, StudioDockPanel> _panels = [];
    private readonly List<MenuFlyoutItemBase> _dynamicCustomWorkspaceItems = [];
    private readonly List<(float DiameterPx, ToggleButton Button, Microsoft.UI.Xaml.Shapes.Ellipse Dot)> _quickSizeButtons = [];
    private readonly List<(float DiameterPx, ToggleButton Button, Microsoft.UI.Xaml.Shapes.Ellipse Dot, TextBlock Label)> _sizeMatrixButtons = [];
    private readonly Dictionary<string, ToggleButton> _inlineToolButtons = [];
    private readonly Dictionary<string, string> _inlineToolIconKeys = [];
    private Button? _inlineVectorButton;
    private string _lastInlineBrushTool = "pen";
    private string? _lastInlineBrushCustomPresetId;
    private readonly UISettings _uiSettings = new();
    private readonly WinUiPreferences _winUiPrefs = WinUiPreferences.Load();
    private bool _fluentColoredIcons;
    private bool _overlayHollowDocks = true;
    private bool _hasInitialSafeCentered;
    private bool _dockMetricsQueued;
    private bool? _lastIconsDark;
    private bool? _lastIconsColored;
    private bool? _lastMenuIconsDark;
    private readonly string[] _startupPaths;
    private readonly SmokeTestOptions _smokeOptions;
    private bool _smokeStarted;

    private bool _initialized;
    private bool _renderingHooked;
    private bool _suppressUiEvents = true;
    private bool _focusMode;
    private Microsoft.UI.Dispatching.DispatcherQueueTimer? _focusToastTimer;
    private bool _allowClose;
    private bool _shutdownPrepared;
    private bool _closingPromptOpen;
    private bool _onboardingDialogShown;
    private bool _useSizeMatrix = true;
    private StudioSnapshot? _snapshot;
    private ulong _lastNavigatorRev;
    private ulong _lastThumbnailsRev;
    private ulong _lastRefRev;
    private ulong _lastSplitRev;
    private string? _lastUserSwatchesSignature = null;
    private string? _lastRecentColorsSignature = null;
    private string? _lastDualTipsSignature;
    private string _lastSystemFontsSignature = "";
    private string _activeInfoBarKind = "";
    private string _lastUpdateBannerSignature = "";
    private string _lastCrashBannerSummary = "";
    private string? _pendingUpdateInstallerPath;
    private bool _isDraggingLayer;
    private string _activeBrushShelfTab = "classic";
    private int _brushShelfCols = 3;
    private int _brushShelfVisibleRows = 3;
    private bool _brushShelfRebuildQueued;
    private string _draggingBrushShelfTab = "";
    private int _draggingBrushShelfFromSlot = -1;
    private string _draggingBrushShelfRef = "";
    private bool _selectNewestBrushTabOnNextSync;
    private HashSet<string> _knownBrushTabIds = [];
    private string _lastBrushShelfTabsSignature = "";
    private bool _draggingBrushShelfResize;
    private double _brushShelfResizeStartY;
    private double _brushShelfResizeStartHeight;
    private string? _lastSyncedBuiltinPreset;
    private string? _lastSyncedCustomPreset;
    private string _lastBrushShelfSignature = "";
    private string _lastActiveBrushIconKey = "";
    private string _lastCustomTexturesSignature = "";
    private string _lastTabsSignature = "";
    private string _lastLayoutSignature = "";
    private string _lastCustomWorkspacesSignature = "";
    private string _lastPluginsMenuSignature = "";
    private string _lastQuickLayoutSignature = "";
    private float _currentBrushRadius = 8f;
    private float _currentBrushRoundness = 1f;
    private float _currentBrushRotDeg;
    private float _currentZoom = 1f;
    private float _currentCanvasRotDeg;
    private string _currentTool = "pen";
    private bool _currentTransparentErase;
    private bool _cursorInsideCanvas;
    private double _lastCanvasX;
    private double _lastCanvasY;
    private long _lastMemoryUpdateTick;
    private string _lastMemoryStatsSignature = "";
    private long _lastAutosaveTick = Environment.TickCount64;
    private bool _startupUpdateCheckSent;
    private bool _imeComposing;
    private ulong? _activeTextEditLayerId;
    private ulong? _draggedLayerId;
    private ulong? _layerDropTargetId;
    private LayerDropIndicator _layerDropIndicator = LayerDropIndicator.None;
    private int _layerDropIndicatorRowIndex = -1;
    private WriteableBitmap? _navigatorBitmap;
    private WriteableBitmap? _referenceBitmap;
    private WriteableBitmap? _splitBitmap;

    // Floating panel drag & z-order
    private StudioDockPanel? _draggingPanel;
    private Point _dragOffset;
    private int _nextFloatingZ = 10;

    // Dock splitter resize state
    private bool _draggingLeftOuterSplitter;
    private bool _draggingLeftOuterVSplitter;
    private bool _draggingLeftSplitter;
    private bool _draggingRightSplitter;
    private bool _draggingLeftVSplitter;
    private bool _draggingRightVSplitter;
    private bool _draggingNavigator;
    private double _splitterStartX;
    private double _splitterStartWidth;
    private double _vSplitterStartY;
    private double _vSplitterStartHeight;

    // Contextual card drag state
    private bool _draggingRefCard;
    private Point _refDragStart;
    private Point _refStartTranslate;
    private bool _draggingSplitCard;
    private Point _splitDragStart;
    private Point _splitStartTranslate;

    [LibraryImport("user32.dll")]
    private static partial uint GetDpiForWindow(nint hwnd);

    public MainWindow(string[]? startupPaths = null) : this(startupPaths, null)
    {
    }

    internal MainWindow(string[]? startupPaths, SmokeTestOptions? smokeOptions)
    {
        _startupPaths = startupPaths ?? [];
        _smokeOptions = smokeOptions ?? SmokeTestOptions.Disabled;
        InitializeComponent();
        LayerListView.ItemsSource = _layerRows;

        _fluentColoredIcons = _winUiPrefs.FluentColoredIcons;
        _overlayHollowDocks = _winUiPrefs.OverlayHollowDocks;
        OverlayHollowDocksMenuItem.IsChecked = _overlayHollowDocks;
        RootGrid.ActualThemeChanged += (_, _) =>
        {
            if (!_overlayHollowDocks)
            {
                ApplyDockModeStyling();
            }
        };
        RegisterDockPanels();
        ApplyDockModeStyling();
        PopulateBuiltinSwatches();
        PopulateQuickBrushSizes();
        PopulateBrushSizeMatrix();
        PopulateInlineToolGrid();
        ApplyAllIconStyles(!IsSystemLightTheme(), force: true);
        PopulateQuickStabilizerCombo();

        StabilizerSlider.CustomFormatter = FormatStabilizerLabel;

        ExtendsContentIntoTitleBar = true;
        SetTitleBar(TitleDragArea);
        nint hwnd = WinRT.Interop.WindowNative.GetWindowHandle(this);
        uint windowDpi = GetDpiForWindow(hwnd);
        double dpiScale = windowDpi >= 96 ? windowDpi / 96.0 : 1.0;
        int targetW = (int)Math.Round(1420.0 * dpiScale);
        int targetH = (int)Math.Round(880.0 * dpiScale);
        var workArea = DisplayArea.GetFromWindowId(AppWindow.Id, DisplayAreaFallback.Primary)?.WorkArea;
        if (workArea is { Width: > 0, Height: > 0 } wa)
        {
            targetW = Math.Min(targetW, Math.Max(960, wa.Width - 40));
            targetH = Math.Min(targetH, Math.Max(640, wa.Height - 40));
        }
        AppWindow.Resize(new SizeInt32(targetW, targetH));
        string iconPath = Path.Combine(AppContext.BaseDirectory, "AppIcon.ico");
        if (File.Exists(iconPath))
        {
            AppWindow.SetIcon(iconPath);
        }
        if (AboutDialog.TryLoadBrandLogo(36) is { } brandLogo)
        {
            BrandLogoImage.Source = brandLogo;
            BrandLogoFrame.Visibility = Visibility.Visible;
        }
        AppWindow.Closing += OnAppWindowClosing;
        Activated += OnWindowActivated;
        Closed += OnWindowClosed;

        _uiSettings.ColorValuesChanged += OnSystemColorValuesChanged;
        RootGrid.ActualThemeChanged += (_, _) =>
        {
            _lastTabsSignature = "";
            if (_snapshot is not null)
            {
                SyncTabs(_snapshot);
            }
            UpdateMemoryStatusDisplay();
        };

        _wintabService = new WintabTabletService(hwnd);

        _session = new StudioSession();
        _session.StateChanged += ApplySnapshot;
        _session.ViewportChanged += ApplyViewportState;
        _session.SelectionOverlayChanged += overlay => CanvasOverlay.UpdateSelectionOverlay(overlay);
        _session.SetSystemAppearance(IsSystemLightTheme());

        BrushStrokePreviewCtrl.DiameterScrubbed += diam =>
        {
            _currentBrushRadius = Math.Clamp(diam * 0.5f, 0.5f, 256f);
            BrushSizeSlider.Value = Math.Clamp(diam, 1f, 512f);
            _session.SetBrushRadius(_currentBrushRadius);
        };

        _canvasInput = new CanvasInputController(CanvasPanel, _session)
        {
            GetBrushRadius = () => _currentBrushRadius,
            GetActiveTool = () => _currentTool,
            IsWintabActive = () => _wintabService.IsWintabActive,
            OnLiveBrushRadiusDrag = r =>
            {
                _currentBrushRadius = r;
                BrushSizeSlider.Value = Math.Clamp(r * 2f, 1f, 512f);
                _session.SetBrushRadius(r);
            },
            OnCursorMoved = (x, y, _) =>
            {
                _cursorInsideCanvas = true;
                _lastCanvasX = x;
                _lastCanvasY = y;
                RefreshBrushCursorRing();
            },
            OnCursorLeft = () =>
            {
                _cursorInsideCanvas = false;
                CanvasOverlay.HideCursor();
            },
            OnBrushResizeHudChanged = (ax, ay, rDoc, active) =>
            {
                float screenR = Math.Max(3f, rDoc * _currentZoom);
                CanvasOverlay.UpdateResizeHud(ax, ay, screenR, rDoc * 2f, active);
                if (!active)
                {
                    RefreshBrushCursorRing();
                }
            },
            OnCursorShapeChanged = shape =>
            {
                CanvasHost.SetCursorShape(shape);
                _independentInput?.SetCursorShape(shape);
            },
            OnCanvasFocused = PrepareCanvasForPointerPress,
        };

        foreach (var combo in GetMainComboBoxes())
        {
            if (combo != TextFontFamilyCombo)
            {
                combo.DropDownClosed += (_, _) =>
                {
                    if (_activeTextEditLayerId is null)
                    {
                        DispatcherQueue.TryEnqueue(() =>
                        {
                            if (_activeTextEditLayerId is null && !HasOpenModalDialog() && !HasOpenLightDismissPopup())
                            {
                                FocusCanvasSink();
                            }
                        });
                    }
                };
            }
        }

        _session.SyncState(force: true);
        foreach (string path in _startupPaths)
        {
            _session.OpenExternalFile(path);
        }
        RootGrid.Loaded += OnRootGridLoaded;
        _initialized = true;
    }

    private static string FormatStabilizerLabel(double level)
    {
        int lv = Math.Clamp((int)Math.Round(level), 0, 22);
        return lv == 0 ? "0 · 关" : (lv <= 15 ? $"{lv} · 平滑" : $"S-{lv - 15} · 牵引");
    }

    private bool IsSystemLightTheme()
    {
        try
        {
            var bg = _uiSettings.GetColorValue(UIColorType.Background);
            return (5 * bg.G + 2 * bg.R + bg.B) > 1024;
        }
        catch
        {
            return true;
        }
    }

    private void OnSystemColorValuesChanged(UISettings sender, object args)
    {
        DispatcherQueue.TryEnqueue(() =>
        {
            if (!_initialized) return;
            bool prefersLight = IsSystemLightTheme();
            _session.SetSystemAppearance(prefersLight);
            if (_snapshot is null || _snapshot.ThemeMode == "system")
            {
                ApplyTitleBarTheme(!prefersLight);
            }
        });
    }

    private async void OnRootGridLoaded(object sender, RoutedEventArgs e)
    {
        if (_smokeOptions.Enabled)
        {
            if (_smokeStarted) return;
            _smokeStarted = true;
            _ = RunSmokeTestAsync();
            return;
        }
        if (!_startupUpdateCheckSent)
        {
            _startupUpdateCheckSent = true;
            _session.MaybeStartStartupUpdateCheck();
        }
        if (_onboardingDialogShown || _snapshot is null)
        {
            return;
        }
        _onboardingDialogShown = true;
        await Task.Delay(120);
        if (_snapshot is null || RootGrid.XamlRoot is null)
        {
            return;
        }
        // Always surface recoverable drafts regardless of onboarding state.
        if (_snapshot.RecoveryItems.Count > 0)
        {
            await WelcomeHubDialog.ShowAsync(this, RootGrid.XamlRoot, _snapshot, _session, IsSystemLightTheme);
        }
        else if (!_snapshot.OnboardingCompleted)
        {
            await WorkspaceOnboardingDialog.ShowAsync(this, RootGrid.XamlRoot, _snapshot, _session, IsSystemLightTheme);
        }
        else if (_snapshot.ShowWelcomeOnStartup)
        {
            await WelcomeHubDialog.ShowAsync(this, RootGrid.XamlRoot, _snapshot, _session, IsSystemLightTheme);
        }
    }

    private async Task RunSmokeTestAsync()
    {
        bool ok = false;
        string appVersion = "";
        bool xamlLoaded = false;
        bool ffiHandleValid = false;
        bool surfaceAttached = false;
        ulong renderedFrames = 0;
        double firstFrameMs = 0;
        long firstFrameUnixMs = 0;
        uint canvasWidth = 0;
        uint canvasHeight = 0;
        int layerCount = 0;
        bool layerTemplateRealized = false;
        bool brushRadiusRoundtripOk = false;
        bool onboardingDialogOk = false;
        var func = new SmokeFunctionalResults(false, false, false, false, "");
        string gpuBackend = "unknown";
        string gpuAdapter = "unknown";
        var errors = new List<string>();

        try
        {
            var deadline = DateTime.UtcNow.AddSeconds(20);
            while (DateTime.UtcNow < deadline)
            {
                if (!_session.IsSurfaceAttached)
                {
                    UpdateCanvasSize();
                }
                else if (_session.PresentedFrames == 0)
                {
                    _session.RenderTick();
                }
                if (_session.IsSurfaceAttached && _session.PresentedFrames >= 1)
                {
                    long presentTs = _session.FirstPresentedFrameTimestamp != 0
                        ? _session.FirstPresentedFrameTimestamp
                        : Stopwatch.GetTimestamp();
                    firstFrameMs = Stopwatch.GetElapsedTime(_smokeOptions.StartTimestamp, presentTs).TotalMilliseconds;
                    firstFrameUnixMs = _session.FirstPresentedFrameUnixMs != 0
                        ? _session.FirstPresentedFrameUnixMs
                        : DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
                    break;
                }
                await Task.Delay(25);
            }

            xamlLoaded = RootGrid.IsLoaded;
            ffiHandleValid = _session.HasValidHandle;
            surfaceAttached = _session.IsSurfaceAttached;
            renderedFrames = _session.PresentedFrames;
            if (!surfaceAttached || renderedFrames == 0)
            {
                errors.Add($"surface not presented (attached={surfaceAttached}, rendered_frames={renderedFrames})");
            }

            _session.SyncState(force: true);
            appVersion = _snapshot?.Update.CurrentVersion ?? "";
            canvasWidth = _snapshot?.CanvasWidth ?? 0;
            canvasHeight = _snapshot?.CanvasHeight ?? 0;
            layerCount = _layerRows.Count;
            if (canvasWidth == 0 || canvasHeight == 0 || layerCount < 1)
            {
                errors.Add($"invalid document state ({canvasWidth}x{canvasHeight}, layers={layerCount})");
            }

            LayerListView.UpdateLayout();
            string expectedLayerTitle = _layerRows.Count >= 1 ? _layerRows[0].DisplayTitle : "";
            var firstLayerContainer = LayerListView.Items.Count >= 1 ? LayerListView.ContainerFromIndex(0) : null;
            layerTemplateRealized = firstLayerContainer is not null
                && !string.IsNullOrEmpty(expectedLayerTitle)
                && HasDescendantTextBlockWithText(firstLayerContainer, expectedLayerTitle);
            if (!layerTemplateRealized)
            {
                errors.Add($"LayerListView item template binding not realized (expected DisplayTitle='{expectedLayerTitle}')");
            }

            float targetRadius = MathF.Abs((_snapshot?.BrushRadius ?? 8f) - 23.5f) > 0.5f ? 23.5f : 17.5f;
            _session.SetBrushRadius(targetRadius);
            _session.SyncState(force: true);
            brushRadiusRoundtripOk = _snapshot is not null && MathF.Abs(_snapshot.BrushRadius - targetRadius) < 0.25f;
            if (!brushRadiusRoundtripOk)
            {
                errors.Add($"brush radius round-trip failed (expected={targetRadius}, actual={_snapshot?.BrushRadius})");
            }

            if (_snapshot is not null && RootGrid.XamlRoot is not null)
            {
                bool dialogOpened = false;
                ContentDialog? openedDialog = null;
                try
                {
                    var dialogTask = WorkspaceOnboardingDialog.ShowAsync(
                        this,
                        RootGrid.XamlRoot,
                        _snapshot,
                        _session,
                        IsSystemLightTheme,
                        onOpenedForSmoke: dlg =>
                        {
                            dialogOpened = true;
                            openedDialog = dlg;
                            DispatcherQueue.TryEnqueue(() => dlg.Hide());
                        });
                    using var dialogTimeoutCts = new CancellationTokenSource();
                    var delayTask = Task.Delay(TimeSpan.FromSeconds(10), dialogTimeoutCts.Token);
                    var finished = await Task.WhenAny(dialogTask, delayTask);
                    dialogTimeoutCts.Cancel();
                    if (finished == dialogTask)
                    {
                        await dialogTask;
                        onboardingDialogOk = dialogOpened;
                        if (!onboardingDialogOk)
                        {
                            errors.Add("WorkspaceOnboardingDialog closed without firing Opened");
                        }
                    }
                    else
                    {
                        openedDialog?.Hide();
                        errors.Add("WorkspaceOnboardingDialog smoke check timed out after 10s");
                    }
                }
                catch (Exception ex)
                {
                    openedDialog?.Hide();
                    errors.Add($"WorkspaceOnboardingDialog: {ex.Message}");
                }
            }
            else
            {
                errors.Add("WorkspaceOnboardingDialog skipped (snapshot or XamlRoot null)");
            }

            func = await SmokeTestRunner.RunFunctionalChecksAsync(appVersion, _session);
            if (!string.IsNullOrEmpty(func.Error))
            {
                errors.Add(func.Error);
            }

            (gpuBackend, gpuAdapter) = SmokeTestRunner.ExtractGpuDiagnostics(_session.CollectDiagnosticsV2Json("smoke"));

            ok = xamlLoaded
                && ffiHandleValid
                && surfaceAttached
                && renderedFrames >= 1
                && canvasWidth > 0
                && canvasHeight > 0
                && layerCount >= 1
                && layerTemplateRealized
                && brushRadiusRoundtripOk
                && onboardingDialogOk
                && func.PreferencesRoundtripOk
                && func.PickerChoicesOk
                && func.SupportMockOk
                && func.HttpLoopbackOk;
        }
        catch (Exception ex)
        {
            ok = false;
            errors.Add(ex.ToString());
        }

        double elapsedMs = Stopwatch.GetElapsedTime(_smokeOptions.StartTimestamp).TotalMilliseconds;
        bool reportWritten = SmokeTestRunner.WriteReport(
            _smokeOptions.ReportPath,
            new SmokeTestReport(
                Ok: ok,
                AppVersion: appVersion,
                XamlLoaded: xamlLoaded,
                FfiHandleValid: ffiHandleValid,
                SurfaceAttached: surfaceAttached,
                RenderedFrames: renderedFrames,
                FirstFrameMs: firstFrameMs,
                FirstFrameUnixMs: firstFrameUnixMs,
                CanvasWidth: canvasWidth,
                CanvasHeight: canvasHeight,
                LayerCount: layerCount,
                LayerTemplateRealized: layerTemplateRealized,
                BrushRadiusRoundtripOk: brushRadiusRoundtripOk,
                OnboardingDialogOk: onboardingDialogOk,
                PreferencesRoundtripOk: func.PreferencesRoundtripOk,
                PickerChoicesOk: func.PickerChoicesOk,
                SupportMockOk: func.SupportMockOk,
                HttpLoopbackOk: func.HttpLoopbackOk,
                GpuBackend: gpuBackend,
                GpuAdapter: gpuAdapter,
                ElapsedMs: elapsedMs,
                Error: string.Join(" | ", errors)));

        SmokeTestRunner.Trace(_smokeOptions, "report_written");
        await PrepareForShutdownAsync();
        SmokeTestRunner.Trace(_smokeOptions, "before_window_close");
        Environment.ExitCode = (ok && reportWritten) ? 0 : 1;
        _allowClose = true;
        Close();
        SmokeTestRunner.Trace(_smokeOptions, "after_window_close");
    }

    private static bool HasDescendantTextBlockWithText(DependencyObject root, string expectedText)
    {
        int count = VisualTreeHelper.GetChildrenCount(root);
        for (int i = 0; i < count; i++)
        {
            var child = VisualTreeHelper.GetChild(root, i);
            if (child is TextBlock tb && string.Equals(tb.Text, expectedText, StringComparison.Ordinal))
            {
                return true;
            }
            if (HasDescendantTextBlockWithText(child, expectedText))
            {
                return true;
            }
        }
        return false;
    }

    private void PopulateQuickStabilizerCombo()
    {
        QuickStabilizerCombo.Items.Clear();
        for (int i = 0; i <= 22; i++)
        {
            string label = i <= 15 ? i.ToString() : $"S-{i - 15}";
            QuickStabilizerCombo.Items.Add(new ComboBoxItem { Content = label, Tag = i });
        }
        QuickStabilizerCombo.SelectedIndex = 0;
    }

    private void ApplyAllIconStyles(bool effectiveDark, bool force = false)
    {
        ApplyMenuSemanticIcons(effectiveDark, force);

        if (!force && _lastIconsDark == effectiveDark && _lastIconsColored == _fluentColoredIcons)
        {
            return;
        }
        _lastIconsDark = effectiveDark;
        _lastIconsColored = _fluentColoredIcons;

        IconStyleNeutralItem.IsChecked = !_fluentColoredIcons;
        IconStyleColoredItem.IsChecked = _fluentColoredIcons;

        ApplyCustomStudioIcons(_fluentColoredIcons, effectiveDark);

        foreach (var (tag, btn) in _inlineToolButtons)
        {
            if (_inlineToolIconKeys.TryGetValue(tag, out string? iconKey))
            {
                btn.Content = StudioIcons.CreateToolIcon(iconKey, 13.5, _fluentColoredIcons, effectiveDark);
            }
        }
        if (_inlineVectorButton is not null)
        {
            _inlineVectorButton.Content = StudioIcons.CreateToolIcon("vector", 13.5, _fluentColoredIcons, effectiveDark);
        }

        ApplyTitleBarQuickButtonTints(effectiveDark);

        ColorDockPanel.SetFluentIconStyle(_fluentColoredIcons, effectiveDark);
        BrushDockPanel.SetFluentIconStyle(_fluentColoredIcons, effectiveDark);
        NavigatorDockPanel.SetFluentIconStyle(_fluentColoredIcons, effectiveDark);
        LayersDockPanel.SetFluentIconStyle(_fluentColoredIcons, effectiveDark);
    }

    private void ApplyMenuSemanticIcons(bool effectiveDark, bool force = false)
    {
        if (!force && _lastMenuIconsDark == effectiveDark) return;
        _lastMenuIconsDark = effectiveDark;
        StudioMenuStyler.ApplyToFlyout(BrandMenuButton.Flyout, effectiveDark);
        StudioMenuStyler.ApplyToMenuBar(MainMenuBar, effectiveDark);
        StudioMenuStyler.ApplyToFlyout(BrushMoreFlyout, effectiveDark);
        StudioMenuStyler.ApplyToFlyout(QuickLayoutFlyout, effectiveDark);
    }

    private void ApplyTitleBarQuickButtonTints(bool effectiveDark)
    {
        SetButtonGlyphTint(WelcomeHubBtn, StudioSemanticRole.Media, _fluentColoredIcons, effectiveDark);
        SetButtonGlyphTint(WorkspaceLayoutButton, StudioSemanticRole.Layer, _fluentColoredIcons, effectiveDark);
        SetButtonGlyphTint(ClearLayerBtn, StudioSemanticRole.Rose, _fluentColoredIcons, effectiveDark);
        SetButtonGlyphTint(MaskLayerBtn, StudioSemanticRole.Color, _fluentColoredIcons, effectiveDark);
        if (_fluentColoredIcons)
        {
            string mode = string.IsNullOrEmpty(_snapshot?.ThemeMode) ? "system" : _snapshot!.ThemeMode;
            StudioSemanticRole themeRole = mode switch
            {
                "light" => StudioSemanticRole.Amber,
                "dark" => StudioSemanticRole.Color,
                _ => StudioSemanticRole.Primary,
            };
            ThemeIcon.Foreground = StudioSemanticPalette.GetInkBrush(themeRole, effectiveDark);
        }
        else
        {
            ThemeIcon.ClearValue(FontIcon.ForegroundProperty);
        }
    }

    private static void SetButtonGlyphTint(Button? btn, StudioSemanticRole role, bool colored, bool isDark)
    {
        if (btn?.Content is not FontIcon icon) return;
        if (colored)
        {
            icon.Foreground = StudioSemanticPalette.GetInkBrush(role, isDark);
        }
        else
        {
            icon.ClearValue(FontIcon.ForegroundProperty);
        }
    }

    private void ApplyCustomStudioIcons(bool colored, bool isDark)
    {
        (FrameworkElement Control, string IconKey, double Size)[] icons =
        [
            // Tool rail
            (ToolPen, "pen", 15.5),
            (ToolBinaryPen, "binary_pen", 15.5),
            (ToolPencil, "pencil", 15.5),
            (ToolMarker, "marker", 15.5),
            (ToolWatercolor, "watercolor", 15.5),
            (ToolAirbrush, "airbrush", 15.5),
            (ToolSmudge, "smudge", 15.5),
            (ToolBlur, "blur", 15.5),
            (ToolLiquify, "liquify", 15.5),
            (ToolEraser, "eraser", 15.5),
            (ToolFill, "flood_fill", 15.5),
            (ToolLassoFill, "lasso_fill", 15.5),
            (ToolGradient, "gradient", 15.5),
            (ToolEyedropper, "eyedropper", 15.5),
            (ToolText, "text", 15.5),
            (ToolVectorMenuButton, "vector", 15.5),
            (ToolSelectRect, "select_rect", 15.5),
            (ToolSelectEllipse, "select_ellipse", 15.5),
            (ToolSelectLasso, "select_lasso", 15.5),
            (ToolMagicWand, "magic_wand", 15.5),
            (ToolSelectionPen, "selection_pen", 15.5),
            (ToolSelectionEraser, "selection_eraser", 15.5),
            (ToolFocusButton, "focus", 14.5),
            // Title bar dock toggles (replaces broken Segoe glyphs that showed "1" / "2")
            (ToggleLeftDockBtn, "sidebar_left", 14.5),
            (ToggleRightDockBtn, "sidebar_right", 14.5),
            // Color panel mode tabs
            (ColorTabWheel, "color_wheel", 13.5),
            (ColorTabSliders, "color_sliders", 13.5),
            (ColorTabSwatches, "color_swatches", 13.5),
            // Layer toolbar (replaces desktop-monitor glyph on vector layer)
            (AddLayerBtn, "layer_add", 12.5),
            (AddVectorLayerBtn, "vector", 12.5),
            (AddGroupLayerBtn, "layer_group", 12.5),
            (DupLayerBtn, "layer_dup", 12.5),
            (MergeDownBtn, "layer_merge", 12.5),
            (DeleteLayerBtn, "layer_delete", 12.5),
        ];
        foreach (var (control, key, size) in icons)
        {
            if (control is ContentControl cc)
            {
                cc.Content = StudioIcons.CreateToolIcon(key, size, colored, isDark);
            }
        }
    }

    private static bool IsInlineBrushFamilyTool(string tool) => tool is
        "pen" or "pencil" or "marker" or "watercolor" or "airbrush" or "blur" or "binary_pen";

    private void PopulateInlineToolGrid()
    {
        InlineToolGrid.Children.Clear();
        InlineToolGrid.ColumnDefinitions.Clear();
        InlineToolGrid.RowDefinitions.Clear();
        _inlineToolButtons.Clear();
        _inlineToolIconKeys.Clear();

        (string Tag, string IconKey, string Tip, int Col, int Row)[] tools =
        [
            // Row 0: Paint / Modify / Fill / Sample (8)
            ("brush", "pen", "画笔 (B) · 切回上次使用的笔刷", 0, 0),
            ("eraser", "eraser", "橡皮 (E)", 1, 0),
            ("smudge", "smudge", "涂抹 / 混色", 2, 0),
            ("liquify", "liquify", "液化", 3, 0),
            ("flood_fill", "flood_fill", "油漆桶 (G)", 4, 0),
            ("lasso_fill", "lasso_fill", "套索填充", 5, 0),
            ("gradient", "gradient", "渐变", 6, 0),
            ("eyedropper", "eyedropper", "吸管 (I)", 7, 0),
            // Row 1: Selection / Object (7 + vector flyout button at col 7)
            ("select_rect", "select_rect", "矩形选区 (M)", 0, 1),
            ("select_ellipse", "select_ellipse", "椭圆选区", 1, 1),
            ("select_lasso", "select_lasso", "套索选区 (L)", 2, 1),
            ("magic_wand", "magic_wand", "魔棒 (W)", 3, 1),
            ("selection_pen", "selection_pen", "选区笔", 4, 1),
            ("selection_eraser", "selection_eraser", "选区擦", 5, 1),
            ("text", "text", "文字 (T)", 6, 1),
        ];

        var softStyle = Application.Current.Resources.TryGetValue("StudioSoftToggleStyle", out object? st) && st is Style s ? s : null;
        const int cols = 8;
        for (int c = 0; c < cols; c++) InlineToolGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        for (int r = 0; r < 2; r++) InlineToolGrid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(26) });

        foreach (var (tag, iconKey, tip, col, row) in tools)
        {
            _inlineToolIconKeys[tag] = iconKey;
            var btn = new ToggleButton
            {
                Tag = tag,
                Style = softStyle,
                HorizontalAlignment = HorizontalAlignment.Stretch,
                VerticalAlignment = VerticalAlignment.Stretch,
                MinWidth = 0,
                MinHeight = 0,
                Padding = new Thickness(0),
                CornerRadius = new CornerRadius(4),
                Content = StudioIcons.CreateToolIcon(iconKey, 13.5, _fluentColoredIcons, _lastIconsDark ?? !IsSystemLightTheme()),
            };
            ToolTipService.SetToolTip(btn, tip);
            btn.Click += OnToolClick;
            Grid.SetColumn(btn, col);
            Grid.SetRow(btn, row);
            InlineToolGrid.Children.Add(btn);
            _inlineToolButtons[tag] = btn;
        }

        // Row 1 Col 7: Vector tools flyout button
        var vectorFlyout = new MenuFlyout();
        (string Tag, string Text)[] vectorItems =
        [
            ("vector_curve", "矢量曲线"),
            ("vector_line", "矢量直线"),
            ("vector_edit", "控制点编辑"),
            ("vector_pressure", "矢量压感调整"),
            ("vector_eraser", "矢量交点橡皮"),
        ];
        for (int i = 0; i < vectorItems.Length; i++)
        {
            if (i == 4) vectorFlyout.Items.Add(new MenuFlyoutSeparator());
            var item = new MenuFlyoutItem { Text = vectorItems[i].Text, Tag = vectorItems[i].Tag };
            item.Click += OnToolMenuClick;
            vectorFlyout.Items.Add(item);
        }
        _inlineVectorButton = new Button
        {
            HorizontalAlignment = HorizontalAlignment.Stretch,
            VerticalAlignment = VerticalAlignment.Stretch,
            MinWidth = 0,
            MinHeight = 0,
            Padding = new Thickness(0),
            CornerRadius = new CornerRadius(4),
            Background = new SolidColorBrush(Colors.Transparent),
            BorderThickness = new Thickness(0),
            Content = StudioIcons.CreateToolIcon("vector", 13.5, _fluentColoredIcons, _lastIconsDark ?? !IsSystemLightTheme()),
            Flyout = vectorFlyout,
        };
        ToolTipService.SetToolTip(_inlineVectorButton, "矢量线稿工具");
        Grid.SetColumn(_inlineVectorButton, 7);
        Grid.SetRow(_inlineVectorButton, 1);
        InlineToolGrid.Children.Add(_inlineVectorButton);
    }

    private void PopulateBrushSizeMatrix()
    {
        BrushSizeMatrixGrid.Children.Clear();
        BrushSizeMatrixGrid.ColumnDefinitions.Clear();
        BrushSizeMatrixGrid.RowDefinitions.Clear();
        _sizeMatrixButtons.Clear();

        var softStyle = Application.Current.Resources.TryGetValue("StudioSoftToggleStyle", out object? st) && st is Style s ? s : null;
        var tileBg = LookupStudioBrush("StudioTileBg");
        var borderBrush = LookupStudioBrush("StudioBorderBrush");

        const int cols = 5;
        int rows = (BrushCatalog.Sai2SizeMatrix.Length + cols - 1) / cols;
        for (int c = 0; c < cols; c++) BrushSizeMatrixGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        for (int r = 0; r < rows; r++) BrushSizeMatrixGrid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(32) });

        for (int i = 0; i < BrushCatalog.Sai2SizeMatrix.Length; i++)
        {
            var (diam, dotR) = BrushCatalog.Sai2SizeMatrix[i];
            var lbl = new TextBlock
            {
                Text = diam >= 1f ? ((int)MathF.Round(diam)).ToString() : diam.ToString("0.#"),
                FontSize = 8.5,
                FontFamily = new FontFamily("Cascadia Mono, Consolas"),
                Opacity = 0.72,
                HorizontalAlignment = HorizontalAlignment.Center,
                Margin = new Thickness(0, 1, 0, 0),
            };
            var dot = new Microsoft.UI.Xaml.Shapes.Ellipse
            {
                Width = dotR * 2.0,
                Height = dotR * 2.0,
                Fill = new SolidColorBrush(Color.FromArgb(235, 32, 36, 44)),
                HorizontalAlignment = HorizontalAlignment.Center,
                VerticalAlignment = VerticalAlignment.Center,
            };
            var dotBox = new Grid { Height = 17 };
            dotBox.Children.Add(dot);

            var stack = new StackPanel
            {
                Spacing = 0,
                VerticalAlignment = VerticalAlignment.Center,
                HorizontalAlignment = HorizontalAlignment.Center,
            };
            stack.Children.Add(lbl);
            stack.Children.Add(dotBox);

            float capturedDiam = diam;
            var btn = new ToggleButton
            {
                Style = softStyle,
                Background = tileBg,
                BorderBrush = borderBrush,
                BorderThickness = new Thickness(1),
                HorizontalAlignment = HorizontalAlignment.Stretch,
                VerticalAlignment = VerticalAlignment.Stretch,
                MinWidth = 0,
                MinHeight = 0,
                Padding = new Thickness(0),
                CornerRadius = new CornerRadius(4),
                Content = stack,
            };
            ToolTipService.SetToolTip(btn, $"{diam:0.#} px");
            btn.Click += (_, _) => _session.SetBrushRadius(capturedDiam * 0.5f);
            Grid.SetColumn(btn, i % cols);
            Grid.SetRow(btn, i / cols);
            BrushSizeMatrixGrid.Children.Add(btn);
            _sizeMatrixButtons.Add((diam, btn, dot, lbl));
        }
    }

    private void PopulateQuickBrushSizes()
    {
        QuickBrushSizesGrid.Children.Clear();
        QuickBrushSizesGrid.ColumnDefinitions.Clear();
        _quickSizeButtons.Clear();

        var softStyle = Application.Current.Resources.TryGetValue("StudioSoftToggleStyle", out object? st) && st is Style s ? s : null;
        var tileBg = LookupStudioBrush("StudioTileBg");
        var borderBrush = LookupStudioBrush("StudioBorderBrush");

        for (int i = 0; i < BrushCatalog.QuickBrushDiameters.Length; i++)
        {
            var (diam, dotR) = BrushCatalog.QuickBrushDiameters[i];
            QuickBrushSizesGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            var dot = new Microsoft.UI.Xaml.Shapes.Ellipse
            {
                Width = dotR * 2.0,
                Height = dotR * 2.0,
                Fill = new SolidColorBrush(Color.FromArgb(235, 32, 36, 44)),
                HorizontalAlignment = HorizontalAlignment.Center,
                VerticalAlignment = VerticalAlignment.Center,
            };
            float capturedDiam = diam;
            var btn = new ToggleButton
            {
                Style = softStyle,
                Background = tileBg,
                BorderBrush = borderBrush,
                BorderThickness = new Thickness(1),
                HorizontalAlignment = HorizontalAlignment.Stretch,
                VerticalAlignment = VerticalAlignment.Stretch,
                MinWidth = 0,
                Padding = new Thickness(0),
                CornerRadius = new CornerRadius(4),
                Content = dot,
            };
            ToolTipService.SetToolTip(btn, $"{diam:0} px");
            btn.Click += (_, _) => _session.SetBrushRadius(capturedDiam * 0.5f);
            Grid.SetColumn(btn, i);
            QuickBrushSizesGrid.Children.Add(btn);
            _quickSizeButtons.Add((diam, btn, dot));
        }
    }

    private Brush? LookupStudioBrush(string key)
    {
        string themeKey = RootGrid?.ActualTheme == ElementTheme.Dark ? "Dark" : "Light";
        if (Application.Current.Resources.ThemeDictionaries.TryGetValue(themeKey, out object? tdObj)
            && tdObj is ResourceDictionary td
            && td.TryGetValue(key, out object? tb)
            && tb is Brush b1)
        {
            return b1;
        }
        if (Application.Current.Resources.TryGetValue(key, out object? fb) && fb is Brush b2)
        {
            return b2;
        }
        return null;
    }

    private void RegisterDockPanels()
    {
        StudioDockPanel[] all = [ColorDockPanel, BrushDockPanel, NavigatorDockPanel, LayersDockPanel];
        foreach (var panel in all)
        {
            _panels[panel.PanelId] = panel;
            panel.SetDragCoordinateSpace(WorkspaceGrid);
            panel.SetShadowReceiver(CanvasHost);
            panel.Activated += BringPanelToFront;
            panel.DragStarted += OnPanelDragStarted;
            panel.DragMoved += OnPanelDragMoved;
            panel.DragCompleted += OnPanelDragCompleted;
            panel.ResizeCompleted += OnPanelResizeCompleted;
            panel.DockedHeightChanged += OnPanelDockedHeightChanged;
            panel.CollapseToggled += p => _session.TogglePanelCollapsed(p.PanelId);
            panel.FloatToggled += p =>
            {
                string id = p.PanelId;
                DispatcherQueue.TryEnqueue(() =>
                {
                    _lastLayoutSignature = "";
                    _session.TogglePanelFloating(id);
                });
            };
            panel.DockSideRequested += (p, side) =>
            {
                string id = p.PanelId;
                string targetSide = side;
                DispatcherQueue.TryEnqueue(() =>
                {
                    _lastLayoutSignature = "";
                    if (targetSide == "left_outer") _session.DockPanelToLeftOuter(id);
                    else _session.DockPanelToSide(id, targetSide);
                });
            };
            panel.HideRequested += p =>
            {
                string id = p.PanelId;
                DispatcherQueue.TryEnqueue(() =>
                {
                    _lastLayoutSignature = "";
                    _session.SetPanelHidden(id, true);
                });
            };
        }
    }

    private void PopulateBuiltinSwatches()
    {
        BuiltinSwatchesGrid.ColumnDefinitions.Clear();
        BuiltinSwatchesGrid.RowDefinitions.Clear();
        for (int c = 0; c < 6; c++) BuiltinSwatchesGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        for (int r = 0; r < 2; r++) BuiltinSwatchesGrid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(24) });
        for (int i = 0; i < IllustrationSwatches.Length; i++)
        {
            var color = IllustrationSwatches[i];
            var btn = CreateSwatchButton(color);
            Grid.SetRow(btn, i / 6);
            Grid.SetColumn(btn, i % 6);
            BuiltinSwatchesGrid.Children.Add(btn);
        }
    }

    private void RebuildUserSwatches(List<float[]> swatches)
    {
        QuickUserSwatchesGrid.Children.Clear();
        QuickUserSwatchesGrid.ColumnDefinitions.Clear();
        QuickUserSwatchesGrid.RowDefinitions.Clear();

        UserSwatchesGrid.Children.Clear();
        UserSwatchesGrid.ColumnDefinitions.Clear();
        UserSwatchesGrid.RowDefinitions.Clear();

        bool hasSwatches = swatches.Count > 0;
        QuickUserSwatchesGrid.Visibility = hasSwatches ? Visibility.Visible : Visibility.Collapsed;
        QuickUserSwatchesEmptyButton.Visibility = hasSwatches ? Visibility.Collapsed : Visibility.Visible;
        UserSwatchesGrid.Visibility = hasSwatches ? Visibility.Visible : Visibility.Collapsed;
        UserSwatchesEmptyButton.Visibility = hasSwatches ? Visibility.Collapsed : Visibility.Visible;
        if (!hasSwatches) return;

        const int quickCols = 8;
        int quickRows = (swatches.Count + quickCols - 1) / quickCols;
        for (int c = 0; c < quickCols; c++) QuickUserSwatchesGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        for (int r = 0; r < quickRows; r++) QuickUserSwatchesGrid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(18) });

        const int cols = 6;
        int rows = (swatches.Count + cols - 1) / cols;
        for (int c = 0; c < cols; c++) UserSwatchesGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        for (int r = 0; r < rows; r++) UserSwatchesGrid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(24) });

        for (int i = 0; i < swatches.Count; i++)
        {
            float[] rgba = swatches[i];
            if (rgba.Length < 3) continue;
            var color = FloatRgbToColor(rgba[0], rgba[1], rgba[2]);

            var quickBtn = CreateSwatchButton(color, removableUserSwatchIndex: i);
            Grid.SetRow(quickBtn, i / quickCols);
            Grid.SetColumn(quickBtn, i % quickCols);
            QuickUserSwatchesGrid.Children.Add(quickBtn);

            var btn = CreateSwatchButton(color, removableUserSwatchIndex: i);
            Grid.SetRow(btn, i / cols);
            Grid.SetColumn(btn, i % cols);
            UserSwatchesGrid.Children.Add(btn);
        }
    }

    private Button CreateSwatchButton(Color c, int? removableUserSwatchIndex = null)
    {
        var btn = new Button
        {
            Style = Application.Current.Resources["StudioSwatchButtonStyle"] as Style,
            HorizontalAlignment = HorizontalAlignment.Stretch,
            VerticalAlignment = VerticalAlignment.Stretch,
            Padding = new Thickness(0),
            CornerRadius = new CornerRadius(4),
            Background = new SolidColorBrush(c),
            BorderThickness = new Thickness(1),
        };
        string hex = $"#{c.R:X2}{c.G:X2}{c.B:X2}";
        ToolTipService.SetToolTip(
            btn,
            removableUserSwatchIndex.HasValue
                ? $"{hex} · 右键管理/删除"
                : $"{hex} · 右键收藏/设背景色");
        btn.Click += (_, _) => _session.SetColor(c.R / 255f, c.G / 255f, c.B / 255f);

        var menu = new MenuFlyout();
        var setFgItem = new MenuFlyoutItem { Text = "设为前景色" };
        setFgItem.Click += (_, _) => _session.SetColor(c.R / 255f, c.G / 255f, c.B / 255f);
        menu.Items.Add(setFgItem);

        var setBgItem = new MenuFlyoutItem { Text = "设为背景色" };
        setBgItem.Click += (_, _) => _session.SetSecondaryColor(c.R / 255f, c.G / 255f, c.B / 255f);
        menu.Items.Add(setBgItem);

        menu.Items.Add(new MenuFlyoutSeparator());

        if (removableUserSwatchIndex is int idx)
        {
            var removeItem = new MenuFlyoutItem { Text = "从常用色板删除" };
            removeItem.Click += (_, _) => _session.RemoveUserSwatch(idx);
            menu.Items.Add(removeItem);
        }
        else
        {
            var saveItem = new MenuFlyoutItem { Text = "收藏到常用色板" };
            saveItem.Click += (_, _) => _session.AddUserSwatch([c.R / 255f, c.G / 255f, c.B / 255f, 1f]);
            menu.Items.Add(saveItem);
        }

        btn.ContextFlyout = menu;
        return btn;
    }

    private (uint PixelW, uint PixelH, float LogicalW, float LogicalH, float ScaleX, float ScaleY) MeasureCanvas()
    {
        float lw = (float)Math.Max(1.0, CanvasPanel.ActualWidth);
        float lh = (float)Math.Max(1.0, CanvasPanel.ActualHeight);
        float sx = MathF.Max(0.5f, CanvasPanel.CompositionScaleX);
        float sy = MathF.Max(0.5f, CanvasPanel.CompositionScaleY);
        uint pw = (uint)Math.Max(1.0, Math.Round(lw * sx));
        uint ph = (uint)Math.Max(1.0, Math.Round(lh * sy));
        return (pw, ph, lw, lh, sx, sy);
    }

    private void OnCanvasLoaded(object sender, RoutedEventArgs e)
    {
        var (pw, ph, lw, lh, sx, sy) = MeasureCanvas();
        _session.AttachSwapChainPanel(CanvasPanel, pw, ph, lw, lh, sx, sy);
        TryInitialSafeCenter();
        if (_independentInput is null)
        {
            _independentInput = new IndependentCanvasInputService(CanvasPanel, DispatcherQueue, DrainIndependentInput);
            _ = _independentInput.StartAsync();
        }
        if (!_renderingHooked)
        {
            CompositionTarget.Rendering += OnCompositionRendering;
            _renderingHooked = true;
        }
    }

    private void DrainIndependentInput()
    {
        if (_independentInput is null) return;
        while (_independentInput.TryDequeue(out var pkt))
        {
            _canvasInput.ProcessPacket(pkt);
        }
    }

    private void OnCanvasSizeChanged(object sender, SizeChangedEventArgs e) => UpdateCanvasSize();
    private void OnCanvasScaleChanged(SwapChainPanel sender, object args) => UpdateCanvasSize();

    private void UpdateCanvasSize()
    {
        var (pw, ph, lw, lh, sx, sy) = MeasureCanvas();
        if (_session.IsSurfaceAttached) _session.ResizeViewport(pw, ph, lw, lh, sx, sy);
        else _session.AttachSwapChainPanel(CanvasPanel, pw, ph, lw, lh, sx, sy);
    }

    private static bool ToolShowsBrushRing(string tool) => tool is
        "pen" or "binary_pen" or "pencil" or "marker" or "watercolor" or
        "airbrush" or "smudge" or "blur" or "liquify" or "eraser" or
        "selection_pen" or "selection_eraser";

    private void RefreshBrushCursorRing()
    {
        if (!_cursorInsideCanvas || !ToolShowsBrushRing(_currentTool))
        {
            CanvasOverlay.HideCursor();
            return;
        }
        float screenRadius = MathF.Max(2.5f, _currentBrushRadius * _currentZoom);
        bool isEraser = _currentTransparentErase || _currentTool is "eraser" or "selection_eraser";
        CanvasOverlay.UpdateBrushCursor(
            _lastCanvasX,
            _lastCanvasY,
            visible: true,
            screenRadius,
            _currentBrushRoundness,
            _currentBrushRotDeg + _currentCanvasRotDeg,
            isEraser);
    }

    private void OnCompositionRendering(object? sender, object e)
    {
        DrainIndependentInput();
        if (_wintabService.IsWintabActive)
        {
            _wintabService.PollAndDispatch(
                ClientPxToCanvasDip,
                pkt => _canvasInput.ProcessWintabPacket(pkt));
        }
        _session.RenderTick();
        long now = Environment.TickCount64;
        if (now - _lastAutosaveTick >= 20_000)
        {
            _lastAutosaveTick = now;
            _session.RequestAutosaveIfDirty();
        }
        if (now - _lastMemoryUpdateTick >= 2000)
        {
            _lastMemoryUpdateTick = now;
            UpdateMemoryStatusDisplay();
        }
    }

    private ComboBox[] GetMainComboBoxes() =>
    [
        QuickStabilizerCombo,
        FillSampleModeCombo,
        WandSampleModeCombo,
        LiquifyModeCombo,
        ColorMixSpaceCombo,
        BrushTextureCombo,
        DualTipCombo,
        DualTipBlendCombo,
        TransformModeCombo,
        TextFontFamilyCombo,
        LayerBlendCombo,
    ];

    private bool IsTextInputFocused()
        => RootGrid.XamlRoot is { } xamlRoot
            && FocusManager.GetFocusedElement(xamlRoot) is TextBox or PasswordBox or RichEditBox or AutoSuggestBox;

    private bool HasOpenModalDialog()
    {
        if (RootGrid.XamlRoot is not { } xamlRoot) return false;
        foreach (var popup in VisualTreeHelper.GetOpenPopupsForXamlRoot(xamlRoot))
        {
            if (popup.IsOpen && popup.Child is ContentDialog)
            {
                return true;
            }
        }
        return false;
    }

    private bool HasOpenLightDismissPopup()
    {
        foreach (var combo in GetMainComboBoxes())
        {
            if (combo.IsDropDownOpen)
            {
                return true;
            }
        }
        if (RootGrid.XamlRoot is not { } xamlRoot) return false;
        foreach (var popup in VisualTreeHelper.GetOpenPopupsForXamlRoot(xamlRoot))
        {
            if (popup.IsOpen && popup.IsLightDismissEnabled && popup.Child is not ContentDialog && popup.Child is not ToolTip)
            {
                return true;
            }
        }
        return false;
    }

    private void FocusCanvasSink()
    {
        if (_activeTextEditLayerId is null
            && RootGrid.XamlRoot is { } xamlRoot
            && !ReferenceEquals(FocusManager.GetFocusedElement(xamlRoot), CanvasFocusSink))
        {
            CanvasFocusSink.Focus(FocusState.Programmatic);
        }
    }

    private bool PrepareCanvasForPointerPress()
    {
        if (RootGrid.XamlRoot is not { } xamlRoot) return true;
        if (HasOpenModalDialog()) return false;

        bool dismissedAny = false;
        foreach (var combo in GetMainComboBoxes())
        {
            if (combo.IsDropDownOpen)
            {
                combo.IsDropDownOpen = false;
                dismissedAny = true;
            }
        }

        DependencyObject? node = FocusManager.GetFocusedElement(xamlRoot) as DependencyObject;
        while (node is not null)
        {
            if (node is ComboBox focusedCombo && focusedCombo.IsDropDownOpen)
            {
                focusedCombo.IsDropDownOpen = false;
                dismissedAny = true;
            }
            node = VisualTreeHelper.GetParent(node);
        }

        var openPopups = new List<Popup>(VisualTreeHelper.GetOpenPopupsForXamlRoot(xamlRoot));
        foreach (var popup in openPopups)
        {
            if (popup.IsOpen && popup.IsLightDismissEnabled && popup.Child is not ContentDialog && popup.Child is not ToolTip)
            {
                popup.IsOpen = false;
                dismissedAny = true;
            }
        }

        if (_activeTextEditLayerId is null)
        {
            FocusCanvasSink();
        }
        else if (dismissedAny)
        {
            RestoreImeFocusIfEditing();
        }

        return !dismissedAny;
    }

    private (bool Inside, double X, double Y) ClientPxToCanvasDip(double clientPxX, double clientPxY)
    {
        try
        {
            double scale = RootGrid.XamlRoot?.RasterizationScale ?? 1.0;
            double rootX = clientPxX / Math.Max(0.5, scale);
            double rootY = clientPxY / Math.Max(0.5, scale);
            var transform = RootGrid.TransformToVisual(CanvasPanel);
            var pt = transform.TransformPoint(new Point(rootX, rootY));
            bool inside = pt.X >= 0 && pt.Y >= 0 && pt.X <= CanvasPanel.ActualWidth && pt.Y <= CanvasPanel.ActualHeight;
            if (inside && RootGrid.XamlRoot is { } xamlRoot)
            {
                foreach (var popup in VisualTreeHelper.GetOpenPopupsForXamlRoot(xamlRoot))
                {
                    if (!popup.IsOpen) continue;
                    if (popup.Child is ContentDialog)
                    {
                        return (false, pt.X, pt.Y);
                    }
                    if (popup.Child is UIElement popupChild
                        && popupChild is not ToolTip
                        && popupChild.Visibility == Visibility.Visible
                        && popupChild.IsHitTestVisible
                        && VisualTreeHelper.FindElementsInHostCoordinates(new Point(rootX, rootY), popupChild).Any())
                    {
                        return (false, pt.X, pt.Y);
                    }
                }
            }
            return (inside, pt.X, pt.Y);
        }
        catch
        {
            return (false, 0, 0);
        }
    }

    private void OnWindowActivated(object sender, WindowActivatedEventArgs args)
    {
        bool active = args.WindowActivationState != WindowActivationState.Deactivated;
        _wintabService.OnWindowActivated(active);
        if (!active)
        {
            _canvasInput.CancelActiveInteraction();
            _session.RequestAutosaveIfDirty();
        }
    }

    private void ApplyViewportState(SaierViewportState vp)
    {
        _currentZoom = MathF.Max(0.01f, vp.Zoom);
        _currentCanvasRotDeg = vp.RotationDeg;
        string zStr = $"{Math.Round(vp.Zoom * 100f)}%";
        ZoomTextButton.Content = zStr;
        QuickZoomButton.Content = zStr;
        NavZoomButton.Content = zStr;
        float rotRounded = MathF.Round(vp.RotationDeg);
        QuickRotButton.Content = $"{rotRounded:+0;-0;0}°";
        _suppressUiEvents = true;
        try
        {
            FlipHButton.IsChecked = vp.FlipH;
            QuickFlipButton.IsChecked = vp.FlipH;
            NavFlipButton.IsChecked = vp.FlipH;
        }
        finally { _suppressUiEvents = false; }
        RefreshBrushCursorRing();
    }

    private void ApplySnapshot(StudioSnapshot snap)
    {
        _snapshot = snap;
        _suppressUiEvents = true;
        try
        {
            string docName = string.IsNullOrWhiteSpace(snap.CurrentProjectPath)
                ? "未命名画布"
                : Path.GetFileName(snap.CurrentProjectPath);
            DocTitleText.Text = $"{docName}  ({snap.CanvasWidth}×{snap.CanvasHeight})";
            UnsavedDot.Visibility = snap.HasUnsavedChanges ? Visibility.Visible : Visibility.Collapsed;
            UndoButton.IsEnabled = snap.CanUndo;
            RedoButton.IsEnabled = snap.CanRedo;
            StatusText.Text = snap.StatusMessage;

            string themeMode = string.IsNullOrEmpty(snap.ThemeMode) ? "system" : snap.ThemeMode;
            RootGrid.RequestedTheme = themeMode switch
            {
                "light" => ElementTheme.Light,
                "dark" => ElementTheme.Dark,
                _ => ElementTheme.Default,
            };
            bool effectiveDark = themeMode == "system" ? !IsSystemLightTheme() : snap.DarkTheme;
            ThemeIcon.Glyph = themeMode switch
            {
                "light" => "\uE706",
                "dark" => "\uE708",
                _ => "\uE770",
            };
            ThemeModeSystemItem.IsChecked = themeMode == "system";
            ThemeModeLightItem.IsChecked = themeMode == "light";
            ThemeModeDarkItem.IsChecked = themeMode == "dark";
            ApplyTitleBarTheme(effectiveDark);
            ApplyAllIconStyles(effectiveDark);

            _currentTool = snap.Tool;
            _currentBrushRadius = Math.Clamp(snap.BrushRadius, 0.5f, 256f);
            _currentBrushRoundness = Math.Clamp(snap.BrushRoundness, 0.08f, 1f);
            _currentBrushRotDeg = snap.BrushRotation * (180f / MathF.PI);
            _currentZoom = MathF.Max(0.01f, snap.Zoom);
            _currentCanvasRotDeg = snap.RotationDeg;
            _currentTransparentErase = snap.TransparentEraseMode;

            SyncToolButtons(snap.Tool);
            SyncColorControls(snap);
            SyncBrushControls(snap);
            SyncTabs(snap);
            SyncLayers(snap);
            string memSig = BuildMemoryStatsSignature(snap.MemoryStats);
            if (memSig != _lastMemoryStatsSignature)
            {
                _lastMemoryStatsSignature = memSig;
                UpdateMemoryStatusDisplay();
            }
            SyncWorkspaceLayout(snap.WorkspaceLayout);
            SyncPluginActionsMenu(snap);
            SyncContextualOverlays(snap);
            CanvasOverlay.UpdateSceneOverlay(snap);
            _wintabService.SetBackendPreference(snap.StylusBackend);
            RefreshBrushCursorRing();

            string zoomStr = $"{Math.Round(snap.Zoom * 100f)}%";
            ZoomTextButton.Content = zoomStr;
            NavZoomButton.Content = zoomStr;
            QuickZoomButton.Content = zoomStr;
            FlipHButton.IsChecked = snap.FlipH;
            NavFlipButton.IsChecked = snap.FlipH;
            QuickFlipButton.IsChecked = snap.FlipH;
            QuickGridButton.IsChecked = snap.ShowGrid;
            PrintTemplateGuidesMenu.IsEnabled = snap.PrintTemplate is not null;
            PrintGuidesVisibleMenuItem.IsChecked = snap.PrintTemplate?.Visible ?? false;
            PrintMaskVisibleMenuItem.IsChecked = snap.PrintTemplate?.ShowTrimMask ?? false;
            TimelapseRecButton.IsChecked = snap.TimelapseRecording;
            NavDpiButton.Content = $"{Math.Round(snap.CanvasDpi)} DPI";

            float rotRounded = MathF.Round(snap.RotationDeg);
            RotationTextButton.Visibility = MathF.Abs(rotRounded) >= 0.5f ? Visibility.Visible : Visibility.Collapsed;
            RotationTextButton.Content = $"{rotRounded:+0;-0;0}°";
            QuickRotButton.Content = $"{rotRounded:+0;-0;0}°";

            NavigatorMetaText.Text = (snap.FlipH, MathF.Abs(rotRounded) >= 0.5f) switch
            {
                (true, true) => $"镜像 · {rotRounded:+0;-0;0}°",
                (true, false) => "已水平镜像",
                (false, true) => $"旋转 {rotRounded:+0;-0;0}°",
                _ => $"{snap.CanvasWidth}×{snap.CanvasHeight}",
            };

            if (snap.CursorDocPos is { Length: >= 2 } cp)
            {
                CursorCoordText.Text = $"({Math.Round(cp[0])}, {Math.Round(cp[1])})";
            }
            else
            {
                CursorCoordText.Text = "(--, --)";
            }

            var activeLayer = snap.Layers.FirstOrDefault(l => l.IsActive || (snap.ActiveLayerId.HasValue && l.Id == snap.ActiveLayerId.Value));
            ActiveLayerStatusText.Text = activeLayer is null ? "" : $"图层：{activeLayer.Name} ({activeLayer.Kind})";

            string gamutTag = snap.DocumentGamut switch
            {
                "display_p3" => "P3",
                "adobe_rgb" => "AdobeRGB",
                "rec2020" => "Rec.2020",
                _ => "sRGB",
            };
            bool proofing = snap.SoftProofProfile != "off";
            ColorGamutButton.Content = proofing
                ? (snap.SoftProofGamutWarning ? $"{gamutTag} · CMYK⚠" : $"{gamutTag} · CMYK")
                : (snap.SoftProofGamutWarning ? $"{gamutTag} · ⚠" : gamutTag);

            if (snap.NavigatorRev != _lastNavigatorRev)
            {
                _lastNavigatorRev = snap.NavigatorRev;
                if (_session.CopyNavigatorBgra() is { } nav)
                {
                    _navigatorBitmap = nav.ToWriteableBitmap(_navigatorBitmap);
                    NavigatorImage.Source = _navigatorBitmap;
                }
            }
        }
        finally
        {
            _suppressUiEvents = false;
        }
    }

    private void SyncColorControls(StudioSnapshot snap)
    {
        string normalizedStyle = Sai2ColorWheel.NormalizeStyle(snap.ColorWheelStyle);
        ColorWheel.WheelStyle = normalizedStyle;
        ColorWheelStyleButton.Content = normalizedStyle switch
        {
            "procreate_disc" => "○",
            "triangle" => "△",
            _ => "□",
        };
        TransparentChipButton.IsChecked = snap.TransparentEraseMode;
        ToolRailTransparentBtn.IsChecked = snap.TransparentEraseMode;

        if (snap.Color.Length >= 3)
        {
            float r = Math.Clamp(snap.Color[0], 0f, 1f);
            float g = Math.Clamp(snap.Color[1], 0f, 1f);
            float b = Math.Clamp(snap.Color[2], 0f, 1f);
            ColorWheel.SyncFromRgb(r, g, b);

            var fg = FloatRgbToColor(r, g, b);
            var fgBrush = new SolidColorBrush(fg);
            FgColorChip.Background = fgBrush;
            ToolRailFgChip.Background = fgBrush;
            string hex = $"#{fg.R:X2}{fg.G:X2}{fg.B:X2}";
            HexTriggerButton.Content = hex;
            HexTabBox.Text = hex;

            SliderH.Value = Math.Round(ColorWheel.Hue * 360f);
            SliderS.Value = Math.Round(ColorWheel.Saturation * 100f);
            SliderV.Value = Math.Round(ColorWheel.Value * 100f);
            SliderHText.Text = $"{Math.Round(ColorWheel.Hue * 360f)}°";
            SliderSText.Text = $"{Math.Round(ColorWheel.Saturation * 100f)}%";
            SliderVText.Text = $"{Math.Round(ColorWheel.Value * 100f)}%";

            SliderR.Value = fg.R;
            SliderG.Value = fg.G;
            SliderB.Value = fg.B;
            SliderRText.Text = fg.R.ToString();
            SliderGText.Text = fg.G.ToString();
            SliderBText.Text = fg.B.ToString();
        }

        if (snap.SecondaryColor.Length >= 3)
        {
            var bg = FloatRgbToColor(snap.SecondaryColor[0], snap.SecondaryColor[1], snap.SecondaryColor[2]);
            var bgBrush = new SolidColorBrush(bg);
            BgColorChip.Background = bgBrush;
            ToolRailBgChip.Background = bgBrush;
        }

        string userSig = string.Join(";", snap.UserSwatches.Select(c => c.Length >= 3 ? $"{c[0]:0.000},{c[1]:0.000},{c[2]:0.000}" : ""));
        if (userSig != _lastUserSwatchesSignature)
        {
            _lastUserSwatchesSignature = userSig;
            RebuildUserSwatches(snap.UserSwatches);
        }

        string recentSig = string.Join(";", snap.RecentColors.Take(8).Select(c => c.Length >= 3 ? $"{c[0]:0.00},{c[1]:0.00},{c[2]:0.00}" : ""));
        if (recentSig != _lastRecentColorsSignature)
        {
            _lastRecentColorsSignature = recentSig;
            RebuildRecentColors(snap.RecentColors);
        }
    }

    private void RebuildRecentColors(List<float[]> recent)
    {
        RecentColorsGrid.Children.Clear();
        RecentColorsGrid.ColumnDefinitions.Clear();
        var items = recent.Where(c => c.Length >= 3).Take(8).ToList();
        RecentColorsSection.Visibility = items.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
        if (items.Count == 0) return;
        for (int i = 0; i < 8; i++)
        {
            RecentColorsGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        }
        for (int i = 0; i < items.Count; i++)
        {
            var c = FloatRgbToColor(items[i][0], items[i][1], items[i][2]);
            var btn = CreateSwatchButton(c);
            Grid.SetColumn(btn, i);
            RecentColorsGrid.Children.Add(btn);
        }
    }

    private void SyncPluginActionsMenu(StudioSnapshot snap)
    {
        string sig = string.Join(";", snap.Plugins.Select(p =>
            $"{p.Id}|{p.Name}|{p.Enabled}|" +
            string.Join(",", p.Actions.Select(a => $"{a.Id}:{a.Label}:{a.Params.Count}"))));
        if (sig == _lastPluginsMenuSignature)
        {
            return;
        }
        _lastPluginsMenuSignature = sig;
        PluginActionsMenu.Items.Clear();

        var installItem = new MenuFlyoutItem { Text = "安装扩展 (.saierext)…" };
        installItem.Click += async (_, _) =>
        {
            string? path = await FileDialogService.PickOpenFileAsync(this, [".saierext", ".json", ".zip"]);
            if (path is not null) _session.InstallPlugin(path);
        };
        var reloadItem = new MenuFlyoutItem { Text = "重新加载扩展" };
        reloadItem.Click += (_, _) => _session.ReloadPlugins();
        PluginActionsMenu.Items.Add(installItem);
        PluginActionsMenu.Items.Add(reloadItem);

        bool hasPluginSection = false;
        foreach (var plugin in snap.Plugins)
        {
            if (plugin.Actions.Count == 0)
            {
                continue;
            }
            PluginActionsMenu.Items.Add(new MenuFlyoutSeparator());
            hasPluginSection = true;
            var capturedPlugin = plugin;
            foreach (var action in plugin.Actions)
            {
                var capturedAction = action;
                var item = new MenuFlyoutItem
                {
                    Text = $"{plugin.Name} · {(action.Params.Count > 0 ? $"{action.Label}…" : action.Label)}",
                    IsEnabled = plugin.Enabled,
                };
                item.Click += async (_, _) =>
                {
                    if (capturedAction.Params.Count == 0)
                    {
                        _session.RunPluginAction(capturedPlugin.Id, capturedAction.Id);
                    }
                    else
                    {
                        await PluginActionDialog.ShowAsync(RootGrid.XamlRoot, capturedPlugin, capturedAction, _session);
                    }
                };
                PluginActionsMenu.Items.Add(item);
            }
        }
        if (!hasPluginSection && snap.Plugins.Count == 0)
        {
            PluginActionsMenu.Items.Add(new MenuFlyoutSeparator());
            PluginActionsMenu.Items.Add(new MenuFlyoutItem { Text = "暂无可用扩展动作", IsEnabled = false });
        }
    }

    private void SyncWorkspaceLayout(WorkspaceLayoutDto layout)
    {
        if (layout.Panels.Count == 0)
        {
            return;
        }

        // Update dock widths only when not actively dragging a splitter
        if (!_draggingLeftOuterSplitter && layout.LeftOuterDockWidth >= 150f)
        {
            LeftOuterDock.Width = Math.Clamp(layout.LeftOuterDockWidth, 160f, 320f);
        }
        if (!_draggingLeftSplitter && layout.LeftDockWidth >= 200f)
        {
            LeftDock.Width = Math.Clamp(layout.LeftDockWidth, 220f, 380f);
        }
        if (!_draggingRightSplitter && layout.RightDockWidth >= 200f)
        {
            RightDock.Width = Math.Clamp(layout.RightDockWidth, 220f, 380f);
        }
        if (!_draggingBrushShelfResize && layout.BrushShelfHeight >= 70f)
        {
            BrushShelfScrollViewer.Height = Math.Clamp(layout.BrushShelfHeight, BrushCatalog.ShelfHeightMin, BrushCatalog.ShelfHeightMax);
        }

        // Update menu checkmarks
        DockMenuLeft.IsChecked = layout.ShowLeftDock;
        DockMenuRight.IsChecked = layout.ShowRightDock;
        bool railRight = string.Equals(layout.ToolStripSide, "right", StringComparison.OrdinalIgnoreCase);
        ToolRailSideMenuItem.IsChecked = railRight;
        ShowStandaloneToolRailMenuItem.IsChecked = layout.ShowToolStrip;
        DeleteCustomWorkspaceItem.IsEnabled = !string.IsNullOrEmpty(layout.ActiveCustomWorkspace);

        bool noCustomActive = string.IsNullOrEmpty(layout.ActiveCustomWorkspace);
        PresetMenuSai2DualLeft.IsChecked = noCustomActive && string.Equals(layout.Preset, "sai2_dual_left", StringComparison.OrdinalIgnoreCase);
        PresetMenuSai2Classic.IsChecked = noCustomActive && string.Equals(layout.Preset, "sai2_classic", StringComparison.OrdinalIgnoreCase);
        PresetMenuCspDualLeft.IsChecked = noCustomActive && string.Equals(layout.Preset, "csp_dual_left", StringComparison.OrdinalIgnoreCase);
        PresetMenuLeftHanded.IsChecked = noCustomActive && string.Equals(layout.Preset, "left_handed", StringComparison.OrdinalIgnoreCase);
        PresetMenuMinimalFocus.IsChecked = noCustomActive && string.Equals(layout.Preset, "minimal_focus", StringComparison.OrdinalIgnoreCase);

        foreach (var p in layout.Panels)
        {
            switch (p.Id)
            {
                case "color_wheel": PanelMenuColor.IsChecked = !p.Hidden; break;
                case "brush_props": PanelMenuBrush.IsChecked = !p.Hidden; break;
                case "navigator": PanelMenuNavigator.IsChecked = !p.Hidden; break;
                case "layers": PanelMenuLayers.IsChecked = !p.Hidden; break;
            }
        }

        // Update dynamic custom workspaces submenu only when changed
        string cwSig = string.Join("|", layout.CustomWorkspaces) + "#" + (layout.ActiveCustomWorkspace ?? "");
        if (cwSig != _lastCustomWorkspacesSignature)
        {
            _lastCustomWorkspacesSignature = cwSig;
            foreach (var oldItem in _dynamicCustomWorkspaceItems)
            {
                CustomWorkspacesMenu.Items.Remove(oldItem);
            }
            _dynamicCustomWorkspaceItems.Clear();
            foreach (string name in layout.CustomWorkspaces)
            {
                string captured = name;
                var item = new ToggleMenuFlyoutItem
                {
                    Text = name,
                    IsChecked = layout.ActiveCustomWorkspace == name,
                };
                item.Click += (_, _) =>
                {
                    if (_focusMode) SetFocusMode(false);
                    _session.ApplyCustomWorkspace(captured);
                };
                CustomWorkspacesMenu.Items.Add(item);
                _dynamicCustomWorkspaceItems.Add(item);
            }
        }

        // Update title-bar quick layout switcher flyout
        string qlSig = $"{layout.Preset}|{cwSig}|{layout.ShowToolStrip}|{layout.ToolStripSide}|{_overlayHollowDocks}|{_focusMode}";
        if (qlSig != _lastQuickLayoutSignature)
        {
            _lastQuickLayoutSignature = qlSig;
            QuickLayoutFlyout.Items.Clear();
            (string Id, string Label)[] presets =
            [
                ("sai2_dual_left", "SAI2 现代双左列 (推荐)"),
                ("sai2_classic", "经典三栏工作台"),
                ("csp_dual_left", "CSP 左双栏"),
                ("left_handed", "左手画师镜像"),
                ("minimal_focus", "极简专注画布"),
            ];
            foreach (var (id, label) in presets)
            {
                var pItem = new ToggleMenuFlyoutItem
                {
                    Text = label,
                    Tag = id,
                    IsChecked = noCustomActive && string.Equals(layout.Preset, id, StringComparison.OrdinalIgnoreCase),
                };
                pItem.Click += OnWorkspacePresetClick;
                QuickLayoutFlyout.Items.Add(pItem);
            }
            if (layout.CustomWorkspaces.Count > 0)
            {
                QuickLayoutFlyout.Items.Add(new MenuFlyoutSeparator());
                foreach (string name in layout.CustomWorkspaces)
                {
                    string captured = name;
                    var cItem = new ToggleMenuFlyoutItem
                    {
                        Text = name,
                        IsChecked = layout.ActiveCustomWorkspace == name,
                    };
                    cItem.Click += (_, _) =>
                    {
                        if (_focusMode) SetFocusMode(false);
                        _session.ApplyCustomWorkspace(captured);
                    };
                    QuickLayoutFlyout.Items.Add(cItem);
                }
            }
            QuickLayoutFlyout.Items.Add(new MenuFlyoutSeparator());
            var toggleRailItem = new ToggleMenuFlyoutItem
            {
                Text = "显示独立工具条",
                IsChecked = layout.ShowToolStrip,
            };
            toggleRailItem.Click += OnToggleStandaloneToolRailClick;
            QuickLayoutFlyout.Items.Add(toggleRailItem);

            var railSideItem = new ToggleMenuFlyoutItem
            {
                Text = "工具条靠右",
                IsChecked = railRight,
            };
            railSideItem.Click += OnToggleToolRailSideClick;
            QuickLayoutFlyout.Items.Add(railSideItem);

            var overlayDocksItem = new ToggleMenuFlyoutItem
            {
                Text = "悬浮镂空面板 (底部透出画布)",
                IsChecked = _overlayHollowDocks,
            };
            overlayDocksItem.Click += OnToggleOverlayHollowDocksClick;
            QuickLayoutFlyout.Items.Add(overlayDocksItem);

            var focusModeItem = new ToggleMenuFlyoutItem
            {
                Text = "专注模式 (Tab)",
                IsChecked = _focusMode,
            };
            focusModeItem.Click += OnToggleFocusClick;
            QuickLayoutFlyout.Items.Add(focusModeItem);

            QuickLayoutFlyout.Items.Add(new MenuFlyoutSeparator());
            var saveItem = new MenuFlyoutItem { Text = "保存当前布局…" };
            saveItem.Click += OnSaveCustomWorkspaceClick;
            QuickLayoutFlyout.Items.Add(saveItem);

            var deleteItem = new MenuFlyoutItem
            {
                Text = "删除当前自定义布局",
                IsEnabled = !noCustomActive,
            };
            deleteItem.Click += OnDeleteCustomWorkspaceClick;
            QuickLayoutFlyout.Items.Add(deleteItem);

            var resetItem = new MenuFlyoutItem { Text = "重置默认布局" };
            resetItem.Click += OnResetWorkspaceLayoutClick;
            QuickLayoutFlyout.Items.Add(resetItem);

            bool layoutDark = _lastMenuIconsDark ?? !IsSystemLightTheme();
            StudioMenuStyler.ApplyToFlyout(QuickLayoutFlyout, layoutDark);
        }

        // Compute structural signature to avoid unnecessary reparenting
        string outerSig = string.Join(",", layout.LeftOuterPanels);
        string sig = $"{layout.ToolStripSide}|{layout.ShowToolStrip}|{layout.ShowLeftDock}|{layout.ShowRightDock}|{layout.LeftDualColumns}|{outerSig}|{_focusMode}|{_overlayHollowDocks}|" +
            string.Join(";", layout.Panels.Select(p => $"{p.Id}:{p.Side}:{p.Floating}:{p.Hidden}:{p.Collapsed}"));

        if (sig != _lastLayoutSignature && _draggingPanel is null)
        {
            _lastLayoutSignature = sig;
            ApplyLayoutStructure(layout);
        }

        // Update floating panel coordinates only when not actively dragging
        if (_draggingPanel is null)
        {
            foreach (var state in layout.Panels)
            {
                if (!state.Floating || state.Hidden || !_panels.TryGetValue(state.Id, out var panel))
                {
                    continue;
                }
                if (state.FloatingRect is { } r)
                {
                    double maxX = Math.Max(40, WorkspaceGrid.ActualWidth - 80);
                    double maxY = Math.Max(40, WorkspaceGrid.ActualHeight - 40);
                    double x = Math.Clamp(r.X, 8, WorkspaceGrid.ActualWidth > 120 ? maxX : Math.Max(8, r.X));
                    double y = Math.Clamp(r.Y, 8, WorkspaceGrid.ActualHeight > 120 ? maxY : Math.Max(8, r.Y));
                    Canvas.SetLeft(panel, x);
                    Canvas.SetTop(panel, y);
                    panel.Width = Math.Clamp(r.Width, 216, 420);
                    panel.Height = state.Collapsed ? double.NaN : Math.Clamp(r.Height, 180, 720);
                }
            }
        }
    }

    private static bool ContainerMatchesOrder(Panel container, IReadOnlyList<StudioDockPanel> desired)
    {
        if (container.Children.Count != desired.Count)
        {
            return false;
        }
        for (int i = 0; i < desired.Count; i++)
        {
            if (!ReferenceEquals(container.Children[i], desired[i]))
            {
                return false;
            }
        }
        return true;
    }

    private void SyncContainerPanels(Panel container, IReadOnlyList<StudioDockPanel> desired)
    {
        if (ContainerMatchesOrder(container, desired))
        {
            return;
        }

        for (int i = container.Children.Count - 1; i >= 0; i--)
        {
            if (container.Children[i] is StudioDockPanel existing && !desired.Contains(existing))
            {
                DetachFromParent(existing);
            }
        }

        // If ordering changed, clear only this container before re-adding in desired order.
        if (!ContainerMatchesOrder(container, desired))
        {
            container.Children.Clear();
            foreach (var p in desired)
            {
                if (p.Parent is not null || VisualTreeHelper.GetParent(p) is not null)
                {
                    DetachFromParent(p);
                }
                if (!container.Children.Contains(p))
                {
                    container.Children.Add(p);
                }
            }
        }
    }

    private void ApplyLayoutStructure(WorkspaceLayoutDto layout)
    {
        ApplyDockModeStyling();

        // Tool rail side & inline tool matrix fallback
        bool railRight = string.Equals(layout.ToolStripSide, "right", StringComparison.OrdinalIgnoreCase);
        bool showStandaloneRail = !_focusMode && layout.ShowToolStrip;
        ToolRail.Visibility = showStandaloneRail ? Visibility.Visible : Visibility.Collapsed;
        Grid.SetColumn(ToolRail, railRight ? 8 : 0);
        ToolRail.BorderThickness = railRight ? new Thickness(1, 0, 0, 0) : new Thickness(0, 0, 1, 0);
        InlineToolStrip.Visibility = showStandaloneRail ? Visibility.Collapsed : Visibility.Visible;
        CanvasQuickBar.Visibility = _focusMode ? Visibility.Collapsed : Visibility.Visible;

        var desiredLeftOuter = new List<StudioDockPanel>();
        var desiredLeftOuterLayers = new List<StudioDockPanel>();
        var desiredLeft = new List<StudioDockPanel>();
        var desiredLeftLayers = new List<StudioDockPanel>();
        var desiredRight = new List<StudioDockPanel>();
        var desiredRightLayers = new List<StudioDockPanel>();
        var desiredFloating = new List<(StudioDockPanel Panel, PanelStateDto State)>();
        var desiredHidden = new List<StudioDockPanel>();
        var targetContainerByPanel = new Dictionary<StudioDockPanel, Panel>();

        int leftOuterDocked = 0;
        int leftDocked = 0;
        int rightDocked = 0;
        bool layersOnLeftOuter = false;
        bool layersOnLeft = false;
        bool layersOnRight = false;
        var outerSet = layout.LeftOuterPanels.ToHashSet(StringComparer.OrdinalIgnoreCase);

        foreach (var state in layout.Panels)
        {
            if (!_panels.TryGetValue(state.Id, out var panel)) continue;

            panel.IsCollapsed = state.Collapsed;
            panel.IsFloating = state.Floating;

            if (state.Hidden || (_focusMode && !state.Floating))
            {
                desiredHidden.Add(panel);
                continue;
            }

            if (state.Floating)
            {
                desiredFloating.Add((panel, state));
                targetContainerByPanel[panel] = FloatingOverlayCanvas;
                continue;
            }

            bool isRight = string.Equals(state.Side, "right", StringComparison.OrdinalIgnoreCase);
            bool isLeftOuter = !isRight && layout.LeftDualColumns && outerSet.Contains(state.Id);
            if (state.Id == "layers" && !state.Collapsed)
            {
                panel.BodyFillsHeight = true;
                if (isRight) { desiredRightLayers.Add(panel); targetContainerByPanel[panel] = RightLayersSlot; layersOnRight = true; rightDocked++; }
                else if (isLeftOuter) { desiredLeftOuterLayers.Add(panel); targetContainerByPanel[panel] = LeftOuterLayersSlot; layersOnLeftOuter = true; leftOuterDocked++; }
                else { desiredLeftLayers.Add(panel); targetContainerByPanel[panel] = LeftLayersSlot; layersOnLeft = true; leftDocked++; }
            }
            else
            {
                panel.BodyFillsHeight = false;
                if (isRight) { desiredRight.Add(panel); targetContainerByPanel[panel] = RightDockStack; rightDocked++; }
                else if (isLeftOuter) { desiredLeftOuter.Add(panel); targetContainerByPanel[panel] = LeftOuterDockStack; leftOuterDocked++; }
                else { desiredLeft.Add(panel); targetContainerByPanel[panel] = LeftDockStack; leftDocked++; }
            }
        }

        // First pass: detach only hidden panels or panels moving to a different container.
        foreach (var panel in desiredHidden)
        {
            DetachFromParent(panel);
            panel.Visibility = Visibility.Collapsed;
        }
        foreach (var (panel, target) in targetContainerByPanel)
        {
            var curParent = (panel.Parent as Panel) ?? (VisualTreeHelper.GetParent(panel) as Panel);
            if (curParent is not null && !ReferenceEquals(curParent, target))
            {
                DetachFromParent(panel);
            }
        }

        // Second pass: incrementally sync dock containers.
        SyncContainerPanels(LeftOuterDockStack, desiredLeftOuter);
        SyncContainerPanels(LeftOuterLayersSlot, desiredLeftOuterLayers);
        SyncContainerPanels(LeftDockStack, desiredLeft);
        SyncContainerPanels(LeftLayersSlot, desiredLeftLayers);
        SyncContainerPanels(RightDockStack, desiredRight);
        SyncContainerPanels(RightLayersSlot, desiredRightLayers);

        foreach (var p in desiredLeftOuter.Concat(desiredLeftOuterLayers).Concat(desiredLeft).Concat(desiredLeftLayers).Concat(desiredRight).Concat(desiredRightLayers))
        {
            p.Visibility = Visibility.Visible;
            p.Width = double.NaN;
            if (_overlayHollowDocks && !p.IsCollapsed)
            {
                if (_winUiPrefs.DockedPanelHeights.TryGetValue(p.PanelId, out double savedH) && double.IsFinite(savedH) && savedH > 0)
                {
                    p.SetCustomDockedHeight(savedH);
                }
                else
                {
                    p.SetCustomDockedHeight(null);
                    p.Height = double.NaN;
                }
            }
            else
            {
                p.SetCustomDockedHeight(null);
                p.Height = double.NaN;
            }
        }

        // Sync floating panels incrementally without disturbing panels that are already floating.
        var floatingSet = desiredFloating.Select(x => x.Panel).ToHashSet();
        for (int i = FloatingOverlayCanvas.Children.Count - 1; i >= 0; i--)
        {
            if (FloatingOverlayCanvas.Children[i] is StudioDockPanel existing && !floatingSet.Contains(existing))
            {
                FloatingOverlayCanvas.Children.RemoveAt(i);
            }
        }
        int floatIdx = 0;
        foreach (var (panel, state) in desiredFloating)
        {
            if (!FloatingOverlayCanvas.Children.Contains(panel))
            {
                if (panel.Parent is not null || VisualTreeHelper.GetParent(panel) is not null)
                {
                    DetachFromParent(panel);
                }
                if (!FloatingOverlayCanvas.Children.Contains(panel))
                {
                    FloatingOverlayCanvas.Children.Add(panel);
                }
            }
            panel.Visibility = Visibility.Visible;
            if (state.FloatingRect is null)
            {
                double curLeft = Canvas.GetLeft(panel);
                double curTop = Canvas.GetTop(panel);
                if (double.IsNaN(curLeft) || double.IsNaN(curTop) || (curLeft == 0 && curTop == 0))
                {
                    Canvas.SetLeft(panel, 310 + floatIdx * 28);
                    Canvas.SetTop(panel, 48 + floatIdx * 28);
                }
            }
            panel.Width = state.FloatingRect is { Width: > 0 } fr ? Math.Clamp(fr.Width, 216, 420) : 244;
            panel.Height = state.Collapsed ? double.NaN : (state.FloatingRect is { Height: > 0 } frh ? Math.Clamp(frh.Height, 180, 720) : 340);
            panel.BodyFillsHeight = state.Id == "layers" && !state.Collapsed;
            Canvas.SetZIndex(panel, _nextFloatingZ++);
            floatIdx++;
        }

        // Update dock row heights so layers fills remaining space cleanly and respects split ratios
        bool hasUpperLeftOuter = LeftOuterDockStack.Children.Count > 0;
        bool hasUpperLeft = LeftDockStack.Children.Count > 0;
        bool hasUpperRight = RightDockStack.Children.Count > 0;
        double dockH = Math.Max(420.0, WorkspaceGrid.ActualHeight - 24.0);

        if (_overlayHollowDocks)
        {
            LeftOuterLayersSlot.Visibility = layersOnLeftOuter ? Visibility.Visible : Visibility.Collapsed;
            LeftOuterVerticalSplitter.Visibility = layersOnLeftOuter && hasUpperLeftOuter ? Visibility.Visible : Visibility.Collapsed;
            LeftOuterVSplitRow.Height = layersOnLeftOuter && hasUpperLeftOuter ? new GridLength(5) : new GridLength(0);
            if (!_draggingLeftOuterVSplitter)
            {
                LeftOuterScrollRow.Height = hasUpperLeftOuter ? GridLength.Auto : new GridLength(0);
            }
            LeftOuterLayersRow.Height = layersOnLeftOuter ? GridLength.Auto : new GridLength(0);

            LeftLayersSlot.Visibility = layersOnLeft ? Visibility.Visible : Visibility.Collapsed;
            LeftVerticalSplitter.Visibility = layersOnLeft && hasUpperLeft ? Visibility.Visible : Visibility.Collapsed;
            LeftVSplitRow.Height = layersOnLeft && hasUpperLeft ? new GridLength(5) : new GridLength(0);
            if (!_draggingLeftVSplitter)
            {
                LeftScrollRow.Height = hasUpperLeft ? GridLength.Auto : new GridLength(0);
            }
            LeftLayersRow.Height = layersOnLeft ? GridLength.Auto : new GridLength(0);

            RightLayersSlot.Visibility = layersOnRight ? Visibility.Visible : Visibility.Collapsed;
            RightVerticalSplitter.Visibility = layersOnRight && hasUpperRight ? Visibility.Visible : Visibility.Collapsed;
            RightVSplitRow.Height = layersOnRight && hasUpperRight ? new GridLength(5) : new GridLength(0);
            if (!_draggingRightVSplitter)
            {
                RightScrollRow.Height = hasUpperRight ? GridLength.Auto : new GridLength(0);
            }
            RightLayersRow.Height = layersOnRight ? GridLength.Auto : new GridLength(0);
        }
        else
        {
            LeftOuterLayersSlot.Visibility = layersOnLeftOuter ? Visibility.Visible : Visibility.Collapsed;
            LeftOuterVerticalSplitter.Visibility = layersOnLeftOuter && hasUpperLeftOuter ? Visibility.Visible : Visibility.Collapsed;
            LeftOuterVSplitRow.Height = layersOnLeftOuter && hasUpperLeftOuter ? new GridLength(5) : new GridLength(0);
            if (layersOnLeftOuter && hasUpperLeftOuter)
            {
                if (!_draggingLeftOuterVSplitter)
                {
                    double h = Math.Clamp(dockH * Math.Clamp(layout.RightSplitRatio, 0.2f, 0.65f), 140.0, 420.0);
                    LeftOuterScrollRow.Height = new GridLength(h);
                }
                LeftOuterLayersRow.Height = new GridLength(1, GridUnitType.Star);
            }
            else
            {
                LeftOuterScrollRow.Height = layersOnLeftOuter ? GridLength.Auto : new GridLength(1, GridUnitType.Star);
                LeftOuterLayersRow.Height = layersOnLeftOuter ? new GridLength(1, GridUnitType.Star) : new GridLength(0);
            }

            LeftLayersSlot.Visibility = layersOnLeft ? Visibility.Visible : Visibility.Collapsed;
            LeftVerticalSplitter.Visibility = layersOnLeft && hasUpperLeft ? Visibility.Visible : Visibility.Collapsed;
            LeftVSplitRow.Height = layersOnLeft && hasUpperLeft ? new GridLength(5) : new GridLength(0);
            if (layersOnLeft && hasUpperLeft)
            {
                if (!_draggingLeftVSplitter)
                {
                    double h = Math.Clamp(dockH * Math.Clamp(layout.LeftSplitRatio, 0.2f, 0.72f), 140.0, 520.0);
                    LeftScrollRow.Height = new GridLength(h);
                }
                LeftLayersRow.Height = new GridLength(1, GridUnitType.Star);
            }
            else
            {
                LeftScrollRow.Height = layersOnLeft ? GridLength.Auto : new GridLength(1, GridUnitType.Star);
                LeftLayersRow.Height = layersOnLeft ? new GridLength(1, GridUnitType.Star) : new GridLength(0);
            }

            RightLayersSlot.Visibility = layersOnRight ? Visibility.Visible : Visibility.Collapsed;
            RightVerticalSplitter.Visibility = layersOnRight && hasUpperRight ? Visibility.Visible : Visibility.Collapsed;
            RightVSplitRow.Height = layersOnRight && hasUpperRight ? new GridLength(5) : new GridLength(0);
            if (layersOnRight && hasUpperRight)
            {
                if (!_draggingRightVSplitter)
                {
                    double h = Math.Clamp(dockH * Math.Clamp(layout.RightSplitRatio, 0.18f, 0.65f), 140.0, 460.0);
                    RightScrollRow.Height = new GridLength(h);
                }
                RightLayersRow.Height = new GridLength(1, GridUnitType.Star);
            }
            else
            {
                RightScrollRow.Height = layersOnRight ? GridLength.Auto : new GridLength(1, GridUnitType.Star);
                RightLayersRow.Height = layersOnRight ? new GridLength(1, GridUnitType.Star) : new GridLength(0);
            }
        }

        bool showLeftOuter = !_focusMode && layout.ShowLeftDock && leftOuterDocked > 0;
        bool showLeft = !_focusMode && layout.ShowLeftDock && leftDocked > 0;
        bool showRight = !_focusMode && layout.ShowRightDock && rightDocked > 0;
        LeftOuterDock.Visibility = showLeftOuter ? Visibility.Visible : Visibility.Collapsed;
        LeftOuterDockSplitter.Visibility = showLeftOuter ? Visibility.Visible : Visibility.Collapsed;
        LeftDock.Visibility = showLeft ? Visibility.Visible : Visibility.Collapsed;
        LeftDockSplitter.Visibility = showLeft ? Visibility.Visible : Visibility.Collapsed;
        RightDock.Visibility = showRight ? Visibility.Visible : Visibility.Collapsed;
        RightDockSplitter.Visibility = showRight ? Visibility.Visible : Visibility.Collapsed;
        TabsBar.Visibility = _focusMode ? Visibility.Collapsed : Visibility.Visible;
        BottomStatusBar.Visibility = _focusMode ? Visibility.Collapsed : Visibility.Visible;
        FocusModeMenuItem.IsChecked = _focusMode;
        TitleExitFocusButton.Visibility = _focusMode ? Visibility.Visible : Visibility.Collapsed;

        SyncOverlayDockMetrics();
        QueueSyncOverlayDockMetrics();
        TryInitialSafeCenter();
    }

    private void OnPanelDockedHeightChanged(StudioDockPanel panel, double? customHeight)
    {
        if (customHeight is { } h && double.IsFinite(h) && h > 0)
        {
            _winUiPrefs.DockedPanelHeights[panel.PanelId] = h;
        }
        else
        {
            _winUiPrefs.DockedPanelHeights.Remove(panel.PanelId);
        }
        _winUiPrefs.Save();
        SyncOverlayDockMetrics();
        QueueSyncOverlayDockMetrics();
    }

    private void ApplyDockModeStyling()
    {
        OverlayHollowDocksMenuItem.IsChecked = _overlayHollowDocks;

        if (_overlayHollowDocks)
        {
            Grid.SetColumn(CanvasHost, 1);
            Grid.SetColumnSpan(CanvasHost, 7);

            foreach (var dock in new[] { LeftOuterDock, LeftDock, RightDock })
            {
                dock.Background = null;
                dock.BorderThickness = new Thickness(0);
                dock.VerticalAlignment = VerticalAlignment.Top;
            }
            LeftOuterDockGrid.Padding = new Thickness(6, 6, 4, 6);
            LeftDockGrid.Padding = new Thickness(4, 6, 4, 6);
            RightDockGrid.Padding = new Thickness(4, 6, 6, 6);
            LeftOuterDockStack.Spacing = 8;
            LeftDockStack.Spacing = 8;
            RightDockStack.Spacing = 8;

            LeftOuterDockScroll.VerticalAlignment = VerticalAlignment.Top;
            LeftDockScroll.VerticalAlignment = VerticalAlignment.Top;
            RightDockScroll.VerticalAlignment = VerticalAlignment.Top;
            LeftOuterLayersSlot.VerticalAlignment = VerticalAlignment.Top;
            LeftLayersSlot.VerticalAlignment = VerticalAlignment.Top;
            RightLayersSlot.VerticalAlignment = VerticalAlignment.Top;
            LeftOuterDockSplitter.VerticalAlignment = VerticalAlignment.Top;
            LeftDockSplitter.VerticalAlignment = VerticalAlignment.Top;
            RightDockSplitter.VerticalAlignment = VerticalAlignment.Top;
        }
        else
        {
            Grid.SetColumn(CanvasHost, 5);
            Grid.SetColumnSpan(CanvasHost, 1);

            var panelBg = LookupStudioBrush("StudioPanelBg");
            var borderBg = LookupStudioBrush("StudioBorderBrush");
            foreach (var dock in new[] { LeftOuterDock, LeftDock, RightDock })
            {
                dock.Background = panelBg;
                dock.BorderBrush = borderBg;
                dock.VerticalAlignment = VerticalAlignment.Stretch;
                dock.MaxHeight = double.PositiveInfinity;
            }
            LeftOuterDock.BorderThickness = new Thickness(0, 0, 1, 0);
            LeftDock.BorderThickness = new Thickness(0, 0, 1, 0);
            RightDock.BorderThickness = new Thickness(1, 0, 0, 0);

            LeftOuterDockGrid.Padding = new Thickness(4);
            LeftDockGrid.Padding = new Thickness(4);
            RightDockGrid.Padding = new Thickness(4);
            LeftOuterDockStack.Spacing = 4;
            LeftDockStack.Spacing = 6;
            RightDockStack.Spacing = 6;

            LeftOuterDockScroll.VerticalAlignment = VerticalAlignment.Stretch;
            LeftDockScroll.VerticalAlignment = VerticalAlignment.Stretch;
            RightDockScroll.VerticalAlignment = VerticalAlignment.Stretch;
            LeftOuterDockScroll.MaxHeight = double.PositiveInfinity;
            LeftDockScroll.MaxHeight = double.PositiveInfinity;
            RightDockScroll.MaxHeight = double.PositiveInfinity;
            LeftOuterLayersSlot.VerticalAlignment = VerticalAlignment.Stretch;
            LeftLayersSlot.VerticalAlignment = VerticalAlignment.Stretch;
            RightLayersSlot.VerticalAlignment = VerticalAlignment.Stretch;

            LeftOuterDockSplitter.VerticalAlignment = VerticalAlignment.Stretch;
            LeftDockSplitter.VerticalAlignment = VerticalAlignment.Stretch;
            RightDockSplitter.VerticalAlignment = VerticalAlignment.Stretch;
            LeftOuterDockSplitter.Height = double.NaN;
            LeftDockSplitter.Height = double.NaN;
            RightDockSplitter.Height = double.NaN;
        }

        foreach (var panel in _panels.Values)
        {
            panel.IsOverlayStyle = _overlayHollowDocks;
            panel.AllowDockedHeightResize = _overlayHollowDocks;
            panel.SetShadowReceiver(CanvasHost);
        }

        UpdateSafeOverlayMargins();
    }

    private void QueueSyncOverlayDockMetrics()
    {
        if (_dockMetricsQueued) return;
        _dockMetricsQueued = true;
        DispatcherQueue.TryEnqueue(() =>
        {
            _dockMetricsQueued = false;
            SyncOverlayDockMetrics();
        });
    }

    private void OnWorkspaceGridSizeChanged(object sender, SizeChangedEventArgs e)
    {
        SyncOverlayDockMetrics();
    }

    private void OnDockColumnSizeChanged(object sender, SizeChangedEventArgs e)
    {
        if (_overlayHollowDocks)
        {
            SyncOverlayDockMetrics();
        }
    }

    private static void SetMaxHeightIfChanged(FrameworkElement el, double target)
    {
        if (double.IsNaN(el.MaxHeight) || Math.Abs(el.MaxHeight - target) > 0.5)
        {
            el.MaxHeight = target;
        }
    }

    private static void SetHeightIfChanged(FrameworkElement el, double target)
    {
        if (double.IsNaN(el.Height) || Math.Abs(el.Height - target) > 0.5)
        {
            el.Height = target;
        }
    }

    private void SyncOverlayDockMetrics()
    {
        double wsH = WorkspaceGrid.ActualHeight;
        if (wsH < 120)
        {
            UpdateSafeOverlayMargins();
            return;
        }

        double maxColH = Math.Max(180.0, wsH - 12.0);
        foreach (var panel in _panels.Values)
        {
            panel.SetMaxDockedResizeHeight(maxColH - 24.0);
        }

        if (_overlayHollowDocks)
        {
            SyncOverlayColumn(LeftOuterDock, LeftOuterDockScroll, LeftOuterDockStack, LeftOuterLayersSlot, _draggingLeftOuterVSplitter, maxColH);
            SyncOverlayColumn(LeftDock, LeftDockScroll, LeftDockStack, LeftLayersSlot, _draggingLeftVSplitter, maxColH);
            SyncOverlayColumn(RightDock, RightDockScroll, RightDockStack, RightLayersSlot, _draggingRightVSplitter, maxColH);

            double loH = LeftOuterDock.Visibility == Visibility.Visible ? Math.Max(0, LeftOuterDock.ActualHeight) : 0;
            double lH = LeftDock.Visibility == Visibility.Visible ? Math.Max(0, LeftDock.ActualHeight) : 0;
            double rH = RightDock.Visibility == Visibility.Visible ? Math.Max(0, RightDock.ActualHeight) : 0;
            SetHeightIfChanged(LeftOuterDockSplitter, loH);
            SetHeightIfChanged(LeftDockSplitter, lH);
            SetHeightIfChanged(RightDockSplitter, rH);
        }

        UpdateSafeOverlayMargins();
    }

    private void SyncOverlayColumn(Border dock, ScrollViewer scroll, StackPanel upperStack, Grid layersSlot, bool draggingVSplit, double maxColH)
    {
        SetMaxHeightIfChanged(dock, maxColH);
        bool hasUpper = upperStack.Children.Count > 0;
        bool hasLayers = layersSlot.Visibility == Visibility.Visible && layersSlot.Children.Count > 0;

        if (!hasLayers)
        {
            SetMaxHeightIfChanged(scroll, Math.Max(140.0, maxColH - 12.0));
            return;
        }

        double upperMax = hasUpper ? Math.Max(120.0, maxColH - 220.0) : 0.0;
        if (!draggingVSplit)
        {
            SetMaxHeightIfChanged(scroll, upperMax);
        }

        double upperH = hasUpper
            ? (scroll.ActualHeight > 20 ? scroll.ActualHeight : Math.Min(upperMax, 240.0))
            : 0.0;
        double remainingH = Math.Max(160.0, maxColH - (hasUpper ? upperH + 17.0 : 12.0));

        if (layersSlot.Children[0] is StudioDockPanel layersPanel && !layersPanel.IsCollapsed && !layersPanel.IsFloating)
        {
            double desiredH = _winUiPrefs.DockedPanelHeights.TryGetValue(layersPanel.PanelId, out double savedH) && double.IsFinite(savedH) && savedH > 0
                ? savedH
                : Math.Min(remainingH, 440.0);
            double clampedH = Math.Clamp(desiredH, 160.0, remainingH);
            SetHeightIfChanged(layersPanel, clampedH);
        }
    }

    private (double LeftInset, double RightInset) GetOverlayDockInsets()
    {
        if (!_overlayHollowDocks || _focusMode)
        {
            return (0, 0);
        }
        double left = 0;
        if (LeftOuterDock.Visibility == Visibility.Visible)
        {
            left += (LeftOuterDock.ActualWidth > 1 ? LeftOuterDock.ActualWidth : LeftOuterDock.Width) + 4.0;
        }
        if (LeftDock.Visibility == Visibility.Visible)
        {
            left += (LeftDock.ActualWidth > 1 ? LeftDock.ActualWidth : LeftDock.Width) + 4.0;
        }
        double right = 0;
        if (RightDock.Visibility == Visibility.Visible)
        {
            right += (RightDock.ActualWidth > 1 ? RightDock.ActualWidth : RightDock.Width) + 4.0;
        }
        double hostW = CanvasHost.ActualWidth;
        if (hostW > 240)
        {
            double maxSum = Math.Max(0, hostW - 240);
            if (left + right > maxSum && left + right > 0)
            {
                double scale = maxSum / (left + right);
                left *= scale;
                right *= scale;
            }
        }
        return (left, right);
    }

    private void UpdateSafeOverlayMargins()
    {
        var (left, right) = GetOverlayDockInsets();
        var cur = CanvasSafeOverlayHost.Margin;
        if (Math.Abs(cur.Left - left) > 0.5 || Math.Abs(cur.Right - right) > 0.5)
        {
            CanvasSafeOverlayHost.Margin = new Thickness(left, 0, right, 0);
        }
    }

    private void FitCanvasToSafeArea()
    {
        _session.CenterCanvas();
        if (!_overlayHollowDocks || _focusMode || _snapshot is null)
        {
            return;
        }
        double vw = CanvasPanel.ActualWidth;
        double vh = CanvasPanel.ActualHeight;
        double cw = _snapshot.CanvasWidth;
        double ch = _snapshot.CanvasHeight;
        if (vw < 80 || vh < 80 || cw <= 0 || ch <= 0)
        {
            return;
        }
        var (leftInset, rightInset) = GetOverlayDockInsets();
        double fullAvailW = Math.Max(200.0, vw - 40.0);
        double fullAvailH = Math.Max(200.0, vh - 40.0);
        double fullFit = Math.Clamp(Math.Min(fullAvailW / cw, fullAvailH / ch), 0.01, 1.5);

        double safeAvailW = Math.Max(200.0, vw - leftInset - rightInset - 40.0);
        double safeFit = Math.Clamp(Math.Min(safeAvailW / cw, fullAvailH / ch), 0.01, 1.5);

        if (fullFit > 0 && Math.Abs(safeFit - fullFit) > 0.001)
        {
            _session.ZoomAt((float)(vw * 0.5), (float)(vh * 0.5), (float)(safeFit / fullFit));
        }
        float panShiftX = (float)((leftInset - rightInset) * 0.5);
        if (Math.Abs(panShiftX) > 0.5f)
        {
            _session.PanBy(panShiftX, 0f);
        }
    }

    private void TryInitialSafeCenter()
    {
        if (_hasInitialSafeCentered || !_session.IsSurfaceAttached || _snapshot is null || CanvasPanel.ActualWidth < 200)
        {
            return;
        }
        _hasInitialSafeCentered = true;
        DispatcherQueue.TryEnqueue(FitCanvasToSafeArea);
    }

    private void SetOverlayHollowDocks(bool enabled)
    {
        if (_overlayHollowDocks == enabled) return;
        _overlayHollowDocks = enabled;
        _winUiPrefs.OverlayHollowDocks = enabled;
        _winUiPrefs.Save();
        _lastLayoutSignature = "";
        _lastQuickLayoutSignature = "";
        if (_snapshot is not null)
        {
            ApplyLayoutStructure(_snapshot.WorkspaceLayout);
        }
        else
        {
            ApplyDockModeStyling();
        }
        DispatcherQueue.TryEnqueue(() =>
        {
            SyncOverlayDockMetrics();
            FitCanvasToSafeArea();
        });
    }

    private void OnToggleOverlayHollowDocksClick(object sender, RoutedEventArgs e) =>
        SetOverlayHollowDocks(!_overlayHollowDocks);

    private void DetachFromParent(FrameworkElement el)
    {
        if (el.Parent is Panel directParent)
        {
            directParent.Children.Remove(el);
        }
        if (VisualTreeHelper.GetParent(el) is Panel visualParent && !ReferenceEquals(visualParent, el.Parent))
        {
            visualParent.Children.Remove(el);
        }
        LeftOuterDockStack.Children.Remove(el);
        LeftOuterLayersSlot.Children.Remove(el);
        LeftDockStack.Children.Remove(el);
        RightDockStack.Children.Remove(el);
        LeftLayersSlot.Children.Remove(el);
        RightLayersSlot.Children.Remove(el);
        FloatingOverlayCanvas.Children.Remove(el);
    }

    private void BringPanelToFront(StudioDockPanel panel)
    {
        if (panel.IsFloating)
        {
            Canvas.SetZIndex(panel, _nextFloatingZ++);
        }
    }

    private void OnPanelDragStarted(StudioDockPanel panel, Point workspacePos, Point offsetInPanel)
    {
        _draggingPanel = panel;
        _dragOffset = offsetInPanel;

        if (!panel.IsFloating)
        {
            DetachFromParent(panel);
            panel.IsFloating = true;
            panel.BodyFillsHeight = panel.PanelId == "layers" && !panel.IsCollapsed;
            panel.Width = Math.Clamp(panel.ActualWidth > 180 ? panel.ActualWidth : 244, 216, 360);
            panel.Height = panel.IsCollapsed ? double.NaN : Math.Clamp(panel.ActualHeight > 120 ? panel.ActualHeight : 320, 180, 620);
            if (!FloatingOverlayCanvas.Children.Contains(panel))
            {
                FloatingOverlayCanvas.Children.Add(panel);
            }
            Canvas.SetZIndex(panel, _nextFloatingZ++);
        }

        UpdateDraggedPanelPosition(panel, workspacePos);
        UpdateDropHints(workspacePos);
    }

    private void OnPanelDragMoved(StudioDockPanel panel, Point workspacePos)
    {
        if (_draggingPanel != panel) return;
        UpdateDraggedPanelPosition(panel, workspacePos);
        UpdateDropHints(workspacePos);
    }

    private string ResolveDockDropTarget(double x, double width)
    {
        double leftRailW = (ToolRail.Visibility == Visibility.Visible && Grid.GetColumn(ToolRail) == 0)
            ? ToolRail.ActualWidth
            : 0.0;
        double rightRailW = (ToolRail.Visibility == Visibility.Visible && Grid.GetColumn(ToolRail) == 8)
            ? ToolRail.ActualWidth
            : 0.0;
        bool outerVisible = LeftOuterDock.Visibility == Visibility.Visible;
        if (outerVisible)
        {
            double outerEdge = leftRailW + LeftOuterDock.ActualWidth + 44.0;
            if (x <= leftRailW + 44.0) return "left_outer";
            if (x <= outerEdge) return "left";
        }
        else
        {
            if (x <= leftRailW + 32.0) return "left_outer";
            if (x <= leftRailW + 76.0) return "left";
        }
        if (x >= width - rightRailW - 52.0) return "right";
        return "";
    }

    private void OnPanelDragCompleted(StudioDockPanel panel, Point workspacePos)
    {
        if (_draggingPanel != panel) return;
        _draggingPanel = null;
        LeftOuterDropHint.Visibility = Visibility.Collapsed;
        LeftDropHint.Visibility = Visibility.Collapsed;
        RightDropHint.Visibility = Visibility.Collapsed;

        double w = Math.Max(1.0, WorkspaceGrid.ActualWidth);
        string target = ResolveDockDropTarget(workspacePos.X, w);
        string panelId = panel.PanelId;
        if (target == "left_outer")
        {
            DispatcherQueue.TryEnqueue(() =>
            {
                _lastLayoutSignature = "";
                _session.DockPanelToLeftOuter(panelId);
            });
            return;
        }
        if (target is "left" or "right")
        {
            DispatcherQueue.TryEnqueue(() =>
            {
                _lastLayoutSignature = "";
                _session.DockPanelToSide(panelId, target);
            });
            return;
        }

        float x = (float)Math.Clamp(Canvas.GetLeft(panel), 8, Math.Max(8, w - 80));
        float y = (float)Math.Clamp(Canvas.GetTop(panel), 8, Math.Max(8, WorkspaceGrid.ActualHeight - 40));
        float pw = (float)Math.Clamp(double.IsNaN(panel.Width) ? panel.ActualWidth : panel.Width, 216, 420);
        float ph = (float)Math.Clamp(double.IsNaN(panel.Height) ? panel.ActualHeight : panel.Height, 180, 720);

        DispatcherQueue.TryEnqueue(() =>
        {
            _lastLayoutSignature = "";
            _session.SetPanelFloating(panelId, true);
            _session.SetFloatingPanelRect(panelId, x, y, pw, ph);
        });
    }

    private void UpdateDraggedPanelPosition(StudioDockPanel panel, Point workspacePos)
    {
        double maxX = Math.Max(8, WorkspaceGrid.ActualWidth - 80);
        double maxY = Math.Max(8, WorkspaceGrid.ActualHeight - 40);
        Canvas.SetLeft(panel, Math.Clamp(workspacePos.X - _dragOffset.X, 4, maxX));
        Canvas.SetTop(panel, Math.Clamp(workspacePos.Y - _dragOffset.Y, 4, maxY));
    }

    private void UpdateDropHints(Point workspacePos)
    {
        double w = WorkspaceGrid.ActualWidth;
        double h = Math.Max(80, WorkspaceGrid.ActualHeight - 16);
        double leftRailW = (ToolRail.Visibility == Visibility.Visible && Grid.GetColumn(ToolRail) == 0)
            ? ToolRail.ActualWidth
            : 0.0;
        double rightRailW = (ToolRail.Visibility == Visibility.Visible && Grid.GetColumn(ToolRail) == 8)
            ? ToolRail.ActualWidth
            : 0.0;
        bool outerVisible = LeftOuterDock.Visibility == Visibility.Visible;
        double outerX = outerVisible ? leftRailW + LeftOuterDock.ActualWidth : leftRailW;
        string target = ResolveDockDropTarget(workspacePos.X, w);

        bool nearLeftOuter = target == "left_outer";
        bool nearLeft = target == "left";
        bool nearRight = target == "right";

        LeftOuterDropHint.Visibility = nearLeftOuter ? Visibility.Visible : Visibility.Collapsed;
        if (nearLeftOuter)
        {
            LeftOuterDropHint.Height = h;
            Canvas.SetLeft(LeftOuterDropHint, leftRailW + 4);
            Canvas.SetTop(LeftOuterDropHint, 8);
        }

        LeftDropHint.Visibility = nearLeft ? Visibility.Visible : Visibility.Collapsed;
        if (nearLeft)
        {
            LeftDropHint.Height = h;
            Canvas.SetLeft(LeftDropHint, outerVisible ? outerX + 6 : leftRailW + 36);
            Canvas.SetTop(LeftDropHint, 8);
        }

        RightDropHint.Visibility = nearRight ? Visibility.Visible : Visibility.Collapsed;
        if (nearRight)
        {
            RightDropHint.Height = h;
            Canvas.SetLeft(RightDropHint, Math.Max(6, w - rightRailW - 46));
            Canvas.SetTop(RightDropHint, 8);
        }
    }

    private void OnPanelResizeCompleted(StudioDockPanel panel, double width, double height)
    {
        float x = (float)(double.IsNaN(Canvas.GetLeft(panel)) ? 24 : Canvas.GetLeft(panel));
        float y = (float)(double.IsNaN(Canvas.GetTop(panel)) ? 24 : Canvas.GetTop(panel));
        _session.SetFloatingPanelRect(panel.PanelId, x, y, (float)width, (float)height);
    }

    // Dock resize splitters
    private bool IsSplitterDragging(object sender) =>
        ReferenceEquals(sender, LeftOuterDockSplitter) ? _draggingLeftOuterSplitter :
        ReferenceEquals(sender, LeftOuterVerticalSplitter) ? _draggingLeftOuterVSplitter :
        ReferenceEquals(sender, LeftDockSplitter) ? _draggingLeftSplitter :
        ReferenceEquals(sender, RightDockSplitter) ? _draggingRightSplitter :
        ReferenceEquals(sender, LeftVerticalSplitter) ? _draggingLeftVSplitter :
        ReferenceEquals(sender, RightVerticalSplitter) && _draggingRightVSplitter;

    private void OnSplitterPointerEntered(object sender, PointerRoutedEventArgs e)
    {
        if (sender is Panel p && Application.Current.Resources.TryGetValue("AccentFillColorDefaultBrush", out object? br) && br is Brush brush)
        {
            p.Background = brush;
            p.Opacity = 0.45;
        }
    }

    private void OnSplitterPointerExited(object sender, PointerRoutedEventArgs e)
    {
        if (!IsSplitterDragging(sender) && sender is Panel p)
        {
            p.Background = new SolidColorBrush(Color.FromArgb(0, 0, 0, 0));
            p.Opacity = 1.0;
        }
    }

    private void OnLeftOuterSplitterPressed(object sender, PointerRoutedEventArgs e)
    {
        if (!LeftOuterDockSplitter.CapturePointer(e.Pointer)) return;
        _draggingLeftOuterSplitter = true;
        _splitterStartX = e.GetCurrentPoint(WorkspaceGrid).Position.X;
        _splitterStartWidth = LeftOuterDock.ActualWidth;
        e.Handled = true;
    }

    private void OnLeftOuterSplitterMoved(object sender, PointerRoutedEventArgs e)
    {
        if (!_draggingLeftOuterSplitter) return;
        double dx = e.GetCurrentPoint(WorkspaceGrid).Position.X - _splitterStartX;
        LeftOuterDock.Width = Math.Clamp(_splitterStartWidth + dx, 160, 320);
        UpdateSafeOverlayMargins();
        e.Handled = true;
    }

    private void OnLeftOuterSplitterReleased(object sender, PointerRoutedEventArgs e)
    {
        if (!_draggingLeftOuterSplitter) return;
        _draggingLeftOuterSplitter = false;
        LeftOuterDockSplitter.ReleasePointerCapture(e.Pointer);
        LeftOuterDockSplitter.Background = new SolidColorBrush(Color.FromArgb(0, 0, 0, 0));
        LeftOuterDockSplitter.Opacity = 1.0;
        _session.SetLeftOuterDockWidth((float)LeftOuterDock.Width);
        UpdateSafeOverlayMargins();
        e.Handled = true;
    }

    private void OnLeftOuterVSplitterPressed(object sender, PointerRoutedEventArgs e)
    {
        if (!LeftOuterVerticalSplitter.CapturePointer(e.Pointer)) return;
        _draggingLeftOuterVSplitter = true;
        _vSplitterStartY = e.GetCurrentPoint(LeftOuterDockGrid).Position.Y;
        _vSplitterStartHeight = LeftOuterDockScroll.ActualHeight;
        e.Handled = true;
    }

    private void OnLeftOuterVSplitterMoved(object sender, PointerRoutedEventArgs e)
    {
        if (!_draggingLeftOuterVSplitter) return;
        double dy = e.GetCurrentPoint(LeftOuterDockGrid).Position.Y - _vSplitterStartY;
        double maxH = _overlayHollowDocks
            ? Math.Max(180.0, WorkspaceGrid.ActualHeight - 220.0)
            : Math.Max(180.0, LeftOuterDockGrid.ActualHeight - 160.0);
        double nextH = Math.Clamp(_vSplitterStartHeight + dy, 120.0, maxH);
        LeftOuterScrollRow.Height = new GridLength(nextH);
        if (_overlayHollowDocks)
        {
            LeftOuterDockScroll.MaxHeight = nextH;
            SyncOverlayDockMetrics();
        }
        e.Handled = true;
    }

    private void OnLeftOuterVSplitterReleased(object sender, PointerRoutedEventArgs e)
    {
        if (!_draggingLeftOuterVSplitter) return;
        _draggingLeftOuterVSplitter = false;
        LeftOuterVerticalSplitter.ReleasePointerCapture(e.Pointer);
        LeftOuterVerticalSplitter.Background = new SolidColorBrush(Color.FromArgb(0, 0, 0, 0));
        LeftOuterVerticalSplitter.Opacity = 1.0;
        double denom = Math.Max(1.0, _overlayHollowDocks ? WorkspaceGrid.ActualHeight : LeftOuterDockGrid.ActualHeight);
        float ratio = (float)Math.Clamp(LeftOuterDockScroll.ActualHeight / denom, 0.2, 0.65);
        _session.SetDockMetrics(rightSplitRatio: ratio);
        if (_overlayHollowDocks)
        {
            SyncOverlayDockMetrics();
        }
        e.Handled = true;
    }

    private void OnLeftSplitterPressed(object sender, PointerRoutedEventArgs e)
    {
        if (!LeftDockSplitter.CapturePointer(e.Pointer)) return;
        _draggingLeftSplitter = true;
        _splitterStartX = e.GetCurrentPoint(WorkspaceGrid).Position.X;
        _splitterStartWidth = LeftDock.ActualWidth;
        e.Handled = true;
    }

    private void OnLeftSplitterMoved(object sender, PointerRoutedEventArgs e)
    {
        if (!_draggingLeftSplitter) return;
        double dx = e.GetCurrentPoint(WorkspaceGrid).Position.X - _splitterStartX;
        LeftDock.Width = Math.Clamp(_splitterStartWidth + dx, 220, 380);
        UpdateSafeOverlayMargins();
        e.Handled = true;
    }

    private void OnLeftSplitterReleased(object sender, PointerRoutedEventArgs e)
    {
        if (!_draggingLeftSplitter) return;
        _draggingLeftSplitter = false;
        LeftDockSplitter.ReleasePointerCapture(e.Pointer);
        LeftDockSplitter.Background = new SolidColorBrush(Color.FromArgb(0, 0, 0, 0));
        LeftDockSplitter.Opacity = 1.0;
        _session.SetDockMetrics(leftWidth: (float)LeftDock.Width);
        UpdateSafeOverlayMargins();
        e.Handled = true;
    }

    private void OnRightSplitterPressed(object sender, PointerRoutedEventArgs e)
    {
        if (!RightDockSplitter.CapturePointer(e.Pointer)) return;
        _draggingRightSplitter = true;
        _splitterStartX = e.GetCurrentPoint(WorkspaceGrid).Position.X;
        _splitterStartWidth = RightDock.ActualWidth;
        e.Handled = true;
    }

    private void OnRightSplitterMoved(object sender, PointerRoutedEventArgs e)
    {
        if (!_draggingRightSplitter) return;
        double dx = e.GetCurrentPoint(WorkspaceGrid).Position.X - _splitterStartX;
        RightDock.Width = Math.Clamp(_splitterStartWidth - dx, 220, 380);
        UpdateSafeOverlayMargins();
        e.Handled = true;
    }

    private void OnRightSplitterReleased(object sender, PointerRoutedEventArgs e)
    {
        if (!_draggingRightSplitter) return;
        _draggingRightSplitter = false;
        RightDockSplitter.ReleasePointerCapture(e.Pointer);
        RightDockSplitter.Background = new SolidColorBrush(Color.FromArgb(0, 0, 0, 0));
        RightDockSplitter.Opacity = 1.0;
        _session.SetDockMetrics(rightWidth: (float)RightDock.Width);
        UpdateSafeOverlayMargins();
        e.Handled = true;
    }

    // Vertical dock splitters (upper panels vs layers)
    private void OnLeftVSplitterPressed(object sender, PointerRoutedEventArgs e)
    {
        if (!LeftVerticalSplitter.CapturePointer(e.Pointer)) return;
        _draggingLeftVSplitter = true;
        _vSplitterStartY = e.GetCurrentPoint(LeftDockGrid).Position.Y;
        _vSplitterStartHeight = LeftDockScroll.ActualHeight;
        e.Handled = true;
    }

    private void OnLeftVSplitterMoved(object sender, PointerRoutedEventArgs e)
    {
        if (!_draggingLeftVSplitter) return;
        double dy = e.GetCurrentPoint(LeftDockGrid).Position.Y - _vSplitterStartY;
        double maxH = _overlayHollowDocks
            ? Math.Max(180.0, WorkspaceGrid.ActualHeight - 220.0)
            : Math.Max(180.0, LeftDockGrid.ActualHeight - 160.0);
        double nextH = Math.Clamp(_vSplitterStartHeight + dy, 120.0, maxH);
        LeftScrollRow.Height = new GridLength(nextH);
        if (_overlayHollowDocks)
        {
            LeftDockScroll.MaxHeight = nextH;
            SyncOverlayDockMetrics();
        }
        e.Handled = true;
    }

    private void OnLeftVSplitterReleased(object sender, PointerRoutedEventArgs e)
    {
        if (!_draggingLeftVSplitter) return;
        _draggingLeftVSplitter = false;
        LeftVerticalSplitter.ReleasePointerCapture(e.Pointer);
        LeftVerticalSplitter.Background = new SolidColorBrush(Color.FromArgb(0, 0, 0, 0));
        LeftVerticalSplitter.Opacity = 1.0;
        double denom = Math.Max(1.0, _overlayHollowDocks ? WorkspaceGrid.ActualHeight : LeftDockGrid.ActualHeight);
        float ratio = (float)Math.Clamp(LeftDockScroll.ActualHeight / denom, 0.2, 0.72);
        _session.SetDockMetrics(leftSplitRatio: ratio);
        if (_overlayHollowDocks)
        {
            SyncOverlayDockMetrics();
        }
        e.Handled = true;
    }

    private void OnRightVSplitterPressed(object sender, PointerRoutedEventArgs e)
    {
        if (!RightVerticalSplitter.CapturePointer(e.Pointer)) return;
        _draggingRightVSplitter = true;
        _vSplitterStartY = e.GetCurrentPoint(RightDockGrid).Position.Y;
        _vSplitterStartHeight = RightDockScroll.ActualHeight;
        e.Handled = true;
    }

    private void OnRightVSplitterMoved(object sender, PointerRoutedEventArgs e)
    {
        if (!_draggingRightVSplitter) return;
        double dy = e.GetCurrentPoint(RightDockGrid).Position.Y - _vSplitterStartY;
        double maxH = _overlayHollowDocks
            ? Math.Max(180.0, WorkspaceGrid.ActualHeight - 220.0)
            : Math.Max(180.0, RightDockGrid.ActualHeight - 160.0);
        double nextH = Math.Clamp(_vSplitterStartHeight + dy, 120.0, maxH);
        RightScrollRow.Height = new GridLength(nextH);
        if (_overlayHollowDocks)
        {
            RightDockScroll.MaxHeight = nextH;
            SyncOverlayDockMetrics();
        }
        e.Handled = true;
    }

    private void OnRightVSplitterReleased(object sender, PointerRoutedEventArgs e)
    {
        if (!_draggingRightVSplitter) return;
        _draggingRightVSplitter = false;
        RightVerticalSplitter.ReleasePointerCapture(e.Pointer);
        RightVerticalSplitter.Background = new SolidColorBrush(Color.FromArgb(0, 0, 0, 0));
        RightVerticalSplitter.Opacity = 1.0;
        double denom = Math.Max(1.0, _overlayHollowDocks ? WorkspaceGrid.ActualHeight : RightDockGrid.ActualHeight);
        float ratio = (float)Math.Clamp(RightDockScroll.ActualHeight / denom, 0.18, 0.65);
        _session.SetDockMetrics(rightSplitRatio: ratio);
        if (_overlayHollowDocks)
        {
            SyncOverlayDockMetrics();
        }
        e.Handled = true;
    }

    // Interactive SAI2 Navigator pan & quick controls
    private void OnNavigatorPointerPressed(object sender, PointerRoutedEventArgs e)
    {
        if (!NavigatorPreviewBorder.CapturePointer(e.Pointer)) return;
        _draggingNavigator = true;
        PanNavigatorFromPoint(e.GetCurrentPoint(NavigatorImage).Position);
        e.Handled = true;
    }

    private void OnNavigatorPointerMoved(object sender, PointerRoutedEventArgs e)
    {
        if (!_draggingNavigator) return;
        PanNavigatorFromPoint(e.GetCurrentPoint(NavigatorImage).Position);
        e.Handled = true;
    }

    private void OnNavigatorPointerReleased(object sender, PointerRoutedEventArgs e)
    {
        if (!_draggingNavigator) return;
        _draggingNavigator = false;
        NavigatorPreviewBorder.ReleasePointerCapture(e.Pointer);
        e.Handled = true;
    }

    private void PanNavigatorFromPoint(Point pt)
    {
        if (_snapshot is null || _snapshot.CanvasWidth == 0 || _snapshot.CanvasHeight == 0) return;
        double w = NavigatorImage.ActualWidth;
        double h = NavigatorImage.ActualHeight;
        if (w <= 1.0 || h <= 1.0) return;
        float u = (float)Math.Clamp(pt.X / w, 0.0, 1.0);
        float v = (float)Math.Clamp(pt.Y / h, 0.0, 1.0);
        _session.PanToDocPoint(u * _snapshot.CanvasWidth, v * _snapshot.CanvasHeight);
    }

    private void OnNavZoomOutClick(object sender, RoutedEventArgs e) => _session.ZoomBy(0.85f);
    private void OnNavZoomInClick(object sender, RoutedEventArgs e) => _session.ZoomBy(1.18f);
    private void OnNavRotateLeftClick(object sender, RoutedEventArgs e) => _session.RotateViewByDeg(-15f);
    private void OnNavRotateRightClick(object sender, RoutedEventArgs e) => _session.RotateViewByDeg(15f);
    private void OnCycleCanvasDpiClick(object sender, RoutedEventArgs e)
    {
        float cur = _snapshot?.CanvasDpi ?? 300f;
        float next = cur < 140f ? 150f : cur < 290f ? 300f : cur < 590f ? 600f : 72f;
        _session.SetCanvasDpi(next);
    }
    private void OnToggleSoftProofClick(object sender, RoutedEventArgs e) => _session.ToggleSoftProof();
    private void OnToggleToolRailSideClick(object sender, RoutedEventArgs e)
    {
        bool currentlyRight = string.Equals(_snapshot?.WorkspaceLayout.ToolStripSide, "right", StringComparison.OrdinalIgnoreCase);
        _lastLayoutSignature = "";
        _session.SetToolStripSide(currentlyRight ? "left" : "right");
    }

    // Draggable Reference & Split Preview cards
    private void OnRefHeaderPressed(object sender, PointerRoutedEventArgs e)
    {
        if (e.OriginalSource is DependencyObject d && IsInsideButton(d)) return;
        if (!((UIElement)sender).CapturePointer(e.Pointer)) return;
        _draggingRefCard = true;
        _refDragStart = e.GetCurrentPoint(WorkspaceGrid).Position;
        _refStartTranslate = new Point(ReferenceCardTransform.X, ReferenceCardTransform.Y);
        e.Handled = true;
    }

    private void OnRefHeaderMoved(object sender, PointerRoutedEventArgs e)
    {
        if (!_draggingRefCard) return;
        Point cur = e.GetCurrentPoint(WorkspaceGrid).Position;
        ReferenceCardTransform.X = _refStartTranslate.X + (cur.X - _refDragStart.X);
        ReferenceCardTransform.Y = _refStartTranslate.Y + (cur.Y - _refDragStart.Y);
        e.Handled = true;
    }

    private void OnRefHeaderReleased(object sender, PointerRoutedEventArgs e)
    {
        if (!_draggingRefCard) return;
        _draggingRefCard = false;
        ((UIElement)sender).ReleasePointerCapture(e.Pointer);
        e.Handled = true;
    }

    private void OnSplitHeaderPressed(object sender, PointerRoutedEventArgs e)
    {
        if (e.OriginalSource is DependencyObject d && IsInsideButton(d)) return;
        if (!((UIElement)sender).CapturePointer(e.Pointer)) return;
        _draggingSplitCard = true;
        _splitDragStart = e.GetCurrentPoint(WorkspaceGrid).Position;
        _splitStartTranslate = new Point(SplitPreviewCardTransform.X, SplitPreviewCardTransform.Y);
        e.Handled = true;
    }

    private void OnSplitHeaderMoved(object sender, PointerRoutedEventArgs e)
    {
        if (!_draggingSplitCard) return;
        Point cur = e.GetCurrentPoint(WorkspaceGrid).Position;
        SplitPreviewCardTransform.X = _splitStartTranslate.X + (cur.X - _splitDragStart.X);
        SplitPreviewCardTransform.Y = _splitStartTranslate.Y + (cur.Y - _splitDragStart.Y);
        e.Handled = true;
    }

    private void OnSplitHeaderReleased(object sender, PointerRoutedEventArgs e)
    {
        if (!_draggingSplitCard) return;
        _draggingSplitCard = false;
        ((UIElement)sender).ReleasePointerCapture(e.Pointer);
        e.Handled = true;
    }

    private static bool IsInsideButton(DependencyObject? node)
    {
        while (node is not null)
        {
            if (node is ButtonBase) return true;
            node = VisualTreeHelper.GetParent(node);
        }
        return false;
    }

    private void SyncToolButtons(string tool)
    {
        ToolPen.IsChecked = tool == "pen";
        ToolBinaryPen.IsChecked = tool == "binary_pen";
        ToolPencil.IsChecked = tool == "pencil";
        ToolMarker.IsChecked = tool == "marker";
        ToolWatercolor.IsChecked = tool == "watercolor";
        ToolAirbrush.IsChecked = tool == "airbrush";
        ToolSmudge.IsChecked = tool == "smudge";
        ToolBlur.IsChecked = tool == "blur";
        ToolLiquify.IsChecked = tool == "liquify";
        ToolEraser.IsChecked = tool == "eraser";
        ToolFill.IsChecked = tool == "flood_fill";
        ToolLassoFill.IsChecked = tool == "lasso_fill";
        ToolGradient.IsChecked = tool == "gradient";
        ToolEyedropper.IsChecked = tool == "eyedropper";
        ToolText.IsChecked = tool == "text";
        ToolSelectRect.IsChecked = tool == "select_rect";
        ToolSelectEllipse.IsChecked = tool == "select_ellipse";
        ToolSelectLasso.IsChecked = tool == "select_lasso";
        ToolMagicWand.IsChecked = tool == "magic_wand";
        ToolSelectionPen.IsChecked = tool == "selection_pen";
        ToolSelectionEraser.IsChecked = tool == "selection_eraser";
        foreach (var (tag, btn) in _inlineToolButtons)
        {
            btn.IsChecked = tag == "brush" ? IsInlineBrushFamilyTool(tool) : tag == tool;
        }
        bool isVector = tool.StartsWith("vector_", StringComparison.Ordinal);
        Brush activeBg = isVector
            ? (LookupStudioBrush("StudioTileActiveBg") ?? new SolidColorBrush(Colors.Transparent))
            : new SolidColorBrush(Colors.Transparent);
        Brush activeBorder = isVector
            ? (LookupStudioBrush("StudioTileActiveBorder") ?? new SolidColorBrush(Colors.Transparent))
            : new SolidColorBrush(Colors.Transparent);
        Thickness borderThick = isVector ? new Thickness(1) : new Thickness(0);
        ToolVectorMenuButton.Background = activeBg;
        ToolVectorMenuButton.BorderBrush = activeBorder;
        ToolVectorMenuButton.BorderThickness = borderThick;
        if (_inlineVectorButton is not null)
        {
            _inlineVectorButton.Background = activeBg;
            _inlineVectorButton.BorderBrush = activeBorder;
            _inlineVectorButton.BorderThickness = borderThick;
        }
    }

    private void SyncBrushControls(StudioSnapshot snap)
    {
        if (IsInlineBrushFamilyTool(snap.Tool))
        {
            _lastInlineBrushTool = snap.Tool;
            _lastInlineBrushCustomPresetId = snap.ActiveCustomPresetId;
        }
        _currentBrushRadius = Math.Clamp(snap.BrushRadius, 0.5f, 256f);
        float diameter = Math.Clamp(_currentBrushRadius * 2f, 1f, 512f);
        BrushSizeSlider.Value = diameter;
        BrushOpacitySlider.Value = Math.Clamp(snap.BrushOpacity * 100f, 1f, 100f);
        BrushHardnessSlider.Value = Math.Clamp(snap.BrushHardness * 100f, 0f, 100f);
        StabilizerSlider.Value = Math.Clamp(snap.StabilizerLevel, (byte)0, (byte)22);
        QuickStabilizerCombo.SelectedIndex = Math.Clamp((int)snap.StabilizerLevel, 0, QuickStabilizerCombo.Items.Count - 1);
        PressureSizeToggle.IsChecked = snap.PressureAffectsSize;
        PressureOpacityToggle.IsChecked = snap.PressureAffectsOpacity;
        KeepOpacityToggle.IsChecked = snap.BrushKeepOpacity;

        BrushStrokePreviewCtrl.Update(
            diameter,
            snap.BrushOpacity,
            snap.BrushHardness,
            snap.BrushMinSize,
            snap.PressureAffectsSize,
            snap.Tool == "binary_pen",
            snap.TransparentEraseMode || snap.Tool == "eraser",
            snap.BrushRoundness,
            snap.BrushScatter,
            snap.BrushTexture,
            !string.IsNullOrEmpty(snap.BrushDualTipId),
            snap.BrushBlending);

        LassoFillFeatherPanel.Visibility = snap.Tool == "lasso_fill" ? Visibility.Visible : Visibility.Collapsed;
        LassoFillFeatherSlider.Value = Math.Clamp(snap.LassoFillFeatherPx, 0f, 32f);

        FloodFillParamsPanel.Visibility = snap.Tool == "flood_fill" ? Visibility.Visible : Visibility.Collapsed;
        FillToleranceSlider.Value = Math.Clamp(snap.FillTolerance * 100f, 1f, 95f);
        FillCloseGapSlider.Value = Math.Clamp(snap.FillCloseGapPx, 0u, 16u);
        FillExpandSlider.Value = Math.Clamp(snap.FillExpandPx, -16, 16);
        SelectComboTag(FillSampleModeCombo, snap.FillSampleMode);

        MagicWandParamsPanel.Visibility = snap.Tool == "magic_wand" ? Visibility.Visible : Visibility.Collapsed;
        WandToleranceSlider.Value = Math.Clamp(snap.WandTolerance * 100f, 1f, 95f);
        WandCloseGapSlider.Value = Math.Clamp(snap.WandCloseGapPx, 0u, 16u);
        WandContiguousToggle.IsChecked = snap.WandContiguous;
        SelectComboTag(WandSampleModeCombo, snap.WandSampleMode);

        LiquifyParamsPanel.Visibility = snap.Tool == "liquify" ? Visibility.Visible : Visibility.Collapsed;
        SelectComboTag(LiquifyModeCombo, snap.LiquifyMode);
        LiquifyStrengthSlider.Value = Math.Clamp(snap.LiquifyStrength * 100f, 5f, 100f);

        GradientParamsPanel.Visibility = snap.Tool == "gradient" ? Visibility.Visible : Visibility.Collapsed;
        GradientRadialToggle.IsChecked = snap.GradientRadial;
        GradientToTransparentToggle.IsChecked = snap.GradientToTransparent;

        CompactBrushMenuItem.IsChecked = snap.Sai2CompactBrushPanel;
        UseSizeMatrixMenuItem.IsChecked = _useSizeMatrix;
        BrushSizeMatrixGrid.Visibility = _useSizeMatrix ? Visibility.Visible : Visibility.Collapsed;
        QuickBrushSizesGrid.Visibility = _useSizeMatrix ? Visibility.Collapsed : Visibility.Visible;
        var extraVis = snap.Sai2CompactBrushPanel ? Visibility.Collapsed : Visibility.Visible;
        WetMediaExpander.Visibility = extraVis;
        DynamicsExpander.Visibility = extraVis;

        SelectComboTag(ColorMixSpaceCombo, snap.BrushColorMixSpace);
        BrushMinSizeSlider.Value = Math.Clamp(snap.BrushMinSize * 100f, 0f, 100f);
        BrushMinDensitySlider.Value = Math.Clamp(snap.BrushMinDensity * 100f, 0f, 100f);
        BrushBlendingSlider.Value = Math.Clamp(snap.BrushBlending * 100f, 0f, 100f);
        BrushPigmentSlider.Value = Math.Clamp(snap.BrushPigmentMix * 100f, 0f, 100f);
        BrushWaterSlider.Value = Math.Clamp(snap.BrushWaterAmount * 100f, 0f, 100f);
        BrushWetEdgeSlider.Value = Math.Clamp(snap.WatercolorWetEdge * 100f, 0f, 100f);
        BrushImpastoSlider.Value = Math.Clamp(snap.BrushImpastoDepth * 100f, 0f, 100f);
        BrushImpastoGlossSlider.Value = Math.Clamp(snap.BrushImpastoGloss * 100f, 0f, 100f);
        ImpastoLightingToggle.IsChecked = snap.ImpastoLightingEnabled;
        ImpastoAzimuthSlider.Value = Math.Clamp(snap.ImpastoLightingAzimuthDeg, 0f, 360f);
        ImpastoElevationSlider.Value = Math.Clamp(snap.ImpastoLightingElevationDeg, 5f, 85f);
        ImpastoStrengthSlider.Value = Math.Clamp(snap.ImpastoLightingStrength * 100f, 0f, 100f);
        ImpastoSpecularSlider.Value = Math.Clamp(snap.ImpastoLightingSpecular * 100f, 0f, 100f);

        BrushRoundnessSlider.Value = Math.Clamp(snap.BrushRoundness * 100f, 5f, 100f);
        float rotDeg = ((snap.BrushRotation * (180f / MathF.PI)) % 360f + 360f) % 360f;
        BrushRotationSlider.Value = rotDeg;
        BrushAngleFollowToggle.IsChecked = snap.BrushAngleFollow;
        BrushScatterSlider.Value = Math.Clamp(snap.BrushScatter * 100f, 0f, 400f);
        BrushSizeJitterSlider.Value = Math.Clamp(snap.BrushSizeJitter * 100f, 0f, 100f);
        BrushAngleJitterSlider.Value = Math.Clamp(snap.BrushAngleJitter * 100f, 0f, 100f);
        BrushTextureStrengthSlider.Value = Math.Clamp(snap.BrushTextureStrength * 100f, 0f, 100f);
        SelectComboTag(BrushTextureCombo, snap.BrushTexture);

        BrushHueJitterSlider.Value = Math.Clamp(snap.BrushHueJitter * 100f, 0f, 100f);
        BrushSatJitterSlider.Value = Math.Clamp(snap.BrushSaturationJitter * 100f, 0f, 100f);
        BrushLightJitterSlider.Value = Math.Clamp(snap.BrushLightnessJitter * 100f, 0f, 100f);
        BrushFgBgJitterSlider.Value = Math.Clamp(snap.BrushFgBgJitter * 100f, 0f, 100f);
        BrushColorPressureShiftSlider.Value = Math.Clamp(snap.BrushColorPressureShift * 100f, 0f, 100f);
        BrushColorVelocityShiftSlider.Value = Math.Clamp(snap.BrushColorVelocityShift * 100f, 0f, 100f);

        BrushTiltSizeSlider.Value = Math.Clamp(snap.BrushTiltSize * 100f, 0f, 200f);
        BrushTiltRoundnessSlider.Value = Math.Clamp(snap.BrushTiltRoundness * 100f, 0f, 100f);
        BrushTiltAngleSlider.Value = Math.Clamp(snap.BrushTiltAngleFollow * 100f, 0f, 100f);
        BrushTiltScatterSlider.Value = Math.Clamp(snap.BrushTiltScatter * 100f, 0f, 200f);
        BrushTiltTexDensitySlider.Value = Math.Clamp(snap.BrushTiltTextureDensity * 100f, 0f, 100f);

        string tipSig = string.Join(";", snap.CustomTips.Select(t => $"{t.Id}:{t.Name}"));
        if (_lastDualTipsSignature is null || tipSig != _lastDualTipsSignature || DualTipCombo.Items.Count == 0)
        {
            _lastDualTipsSignature = tipSig;
            DualTipCombo.Items.Clear();
            DualTipCombo.Items.Add(new ComboBoxItem { Content = "关闭", Tag = "" });
            DualTipCombo.Items.Add(new ComboBoxItem { Content = "猪鬃毛刷", Tag = "bristle" });
            DualTipCombo.Items.Add(new ComboBoxItem { Content = "平头毛刷", Tag = "flat_bristle" });
            DualTipCombo.Items.Add(new ComboBoxItem { Content = "飞溅颗粒", Tag = "speckle" });
            DualTipCombo.Items.Add(new ComboBoxItem { Content = "粗炭笔", Tag = "charcoal_rough" });
            foreach (var tip in snap.CustomTips)
            {
                DualTipCombo.Items.Add(new ComboBoxItem { Content = tip.Name, Tag = tip.Id });
            }
        }
        SelectComboTag(DualTipCombo, snap.BrushDualTipId ?? "");
        SelectComboTag(DualTipBlendCombo, snap.BrushDualTipBlend);
        DualTipScaleSlider.Value = Math.Clamp(snap.BrushDualTipScale * 100f, 10f, 400f);
        DualTipScatterSlider.Value = Math.Clamp(snap.BrushDualTipScatter * 100f, 0f, 200f);
        DualTipRotationSlider.Value = ((snap.BrushDualTipRotation * (180f / MathF.PI)) % 360f + 360f) % 360f;
        DualTipStrengthSlider.Value = Math.Clamp(snap.BrushDualTipStrength * 100f, 0f, 100f);

        // Quick size dots & 4x5 matrix highlight (keep dot fill high-contrast ink in all states!)
        bool effectiveDark = snap.ThemeMode == "system" ? !IsSystemLightTheme() : snap.DarkTheme;
        var inkDotColor = effectiveDark ? Color.FromArgb(235, 232, 236, 244) : Color.FromArgb(235, 28, 32, 40);
        var inkDotBrush = new SolidColorBrush(inkDotColor);
        var activeTextBrush = new SolidColorBrush(StudioIcons.ResolveBrushFamilyAccent("pen", effectiveDark));
        var normalTextBrush = LookupStudioBrush("TextFillColorPrimaryBrush") ?? inkDotBrush;
        var tileBg = LookupStudioBrush("StudioTileBg");
        var tileBorder = LookupStudioBrush("StudioBorderBrush");
        foreach (var (d, btn, dot) in _quickSizeButtons)
        {
            float tol = MathF.Max(0.75f, d * 0.12f);
            bool active = MathF.Abs(diameter - d) <= tol;
            btn.IsChecked = active;
            dot.Fill = inkDotBrush;
            if (!active && tileBg is not null) btn.Background = tileBg;
            if (!active && tileBorder is not null) btn.BorderBrush = tileBorder;
        }
        foreach (var (d, btn, dot, lbl) in _sizeMatrixButtons)
        {
            float tol = MathF.Max(0.45f, d * 0.10f);
            bool active = MathF.Abs(diameter - d) <= tol;
            btn.IsChecked = active;
            dot.Fill = inkDotBrush;
            lbl.Foreground = active ? activeTextBrush : normalTextBrush;
            lbl.FontWeight = active ? Microsoft.UI.Text.FontWeights.SemiBold : Microsoft.UI.Text.FontWeights.Normal;
            lbl.Opacity = active ? 1.0 : 0.72;
            if (!active && tileBg is not null) btn.Background = tileBg;
            if (!active && tileBorder is not null) btn.BorderBrush = tileBorder;
        }

        // Active brush title, badge icon & key stats readout
        string iconKey;
        string iconFamily;
        if (!string.IsNullOrEmpty(snap.ActiveCustomPresetId) &&
            snap.CustomPresets.FirstOrDefault(p => p.Id == snap.ActiveCustomPresetId) is { } activeCustom)
        {
            ActiveBrushTitleText.Text = activeCustom.Name;
            (iconKey, iconFamily) = StudioIcons.ResolveCustomPresetVisual(activeCustom);
        }
        else if (BrushCatalog.FindById(snap.ActiveBuiltinPresetId) is { } activeBuiltin)
        {
            ActiveBrushTitleText.Text = activeBuiltin.Name;
            iconKey = activeBuiltin.IconKey;
            iconFamily = activeBuiltin.Family;
        }
        else
        {
            ActiveBrushTitleText.Text = ToolDisplayName(snap.Tool);
            (iconKey, iconFamily) = StudioIcons.ResolveToolVisual(snap.Tool);
        }
        ActiveBrushMetaText.Text = $"{diameter:0}px · {Math.Round(snap.BrushOpacity * 100f):0}%";
        string activeIconSig = $"{iconKey}|{iconFamily}|{effectiveDark}";
        if (activeIconSig != _lastActiveBrushIconKey)
        {
            _lastActiveBrushIconKey = activeIconSig;
            ActiveBrushIconHost.Content = StudioIcons.CreateBrushBadge(iconKey, iconFamily, effectiveDark, 22);
        }

        var tabs = ResolveBrushShelfTabs(snap);
        if (_selectNewestBrushTabOnNextSync)
        {
            var created = tabs.FirstOrDefault(t => !_knownBrushTabIds.Contains(t.Id));
            if (created is not null)
            {
                _activeBrushShelfTab = created.Id;
                _selectNewestBrushTabOnNextSync = false;
            }
        }
        _knownBrushTabIds = tabs.Select(t => t.Id).ToHashSet(StringComparer.Ordinal);
        if (!tabs.Any(t => t.Id == _activeBrushShelfTab) && tabs.Count > 0)
        {
            _activeBrushShelfTab = tabs[0].Id;
        }

        // Auto-sync shelf tab on external preset change without pulling user away from mixed/custom tabs
        if (snap.ActiveCustomPresetId != _lastSyncedCustomPreset)
        {
            _lastSyncedCustomPreset = snap.ActiveCustomPresetId;
            if (!string.IsNullOrEmpty(snap.ActiveCustomPresetId) &&
                !TabContainsPreset(snap, _activeBrushShelfTab, isBuiltin: false, snap.ActiveCustomPresetId))
            {
                var target = tabs.FirstOrDefault(t => t.Id == BrushCatalog.CustomTabKey && TabContainsPreset(snap, t.Id, isBuiltin: false, snap.ActiveCustomPresetId))
                    ?? tabs.FirstOrDefault(t => TabContainsPreset(snap, t.Id, isBuiltin: false, snap.ActiveCustomPresetId));
                if (target is not null) _activeBrushShelfTab = target.Id;
            }
        }
        if (snap.ActiveBuiltinPresetId != _lastSyncedBuiltinPreset)
        {
            _lastSyncedBuiltinPreset = snap.ActiveBuiltinPresetId;
            if (!string.IsNullOrEmpty(snap.ActiveBuiltinPresetId) &&
                !TabContainsPreset(snap, _activeBrushShelfTab, isBuiltin: true, snap.ActiveBuiltinPresetId))
            {
                var target = tabs.FirstOrDefault(t => TabContainsPreset(snap, t.Id, isBuiltin: true, snap.ActiveBuiltinPresetId));
                if (target is not null) _activeBrushShelfTab = target.Id;
            }
        }

        AddBrushShelfTabBtn.IsEnabled = tabs.Count < BrushCatalog.MaxTabs;
        string tabsSig = $"{effectiveDark}|{_activeBrushShelfTab}|" + string.Join(";", tabs.Select(t => $"{t.Id}:{t.Name}"));
        if (tabsSig != _lastBrushShelfTabsSignature)
        {
            _lastBrushShelfTabsSignature = tabsSig;
            RebuildBrushShelfTabs(tabs);
        }
        string slotSig = snap.BrushShelfSlots.TryGetValue(_activeBrushShelfTab, out var activeSlots)
            ? string.Join(",", activeSlots.Select(s => s ?? "_"))
            : "";
        string shelfSig = $"{effectiveDark}|{_activeBrushShelfTab}|{_brushShelfCols}|{_brushShelfVisibleRows}|{snap.ActiveBuiltinPresetId}|{snap.ActiveCustomPresetId}|{slotSig}|" +
            string.Join(",", tabs.Select(t => $"{t.Id}:{t.Name}")) + "|" +
            string.Join(";", snap.CustomPresets.Select(p => $"{p.Id}:{p.Name}:{p.Group}:{p.Radius:0.#}:{p.BinaryMode}:{p.SortOrder}"));
        if (shelfSig != _lastBrushShelfSignature)
        {
            _lastBrushShelfSignature = shelfSig;
            RebuildBrushShelf(snap, effectiveDark);
        }

        string texSig = $"{snap.ActiveCustomTextureId}|" + string.Join(";", snap.CustomTextures.Select(t => $"{t.Id}:{t.Name}"));
        if (texSig != _lastCustomTexturesSignature)
        {
            _lastCustomTexturesSignature = texSig;
            RebuildCustomTextures(snap);
        }
    }

    private static List<BrushShelfTabDto> ResolveBrushShelfTabs(StudioSnapshot snap)
    {
        if (snap.BrushShelfTabs is { Count: > 0 }) return snap.BrushShelfTabs;
        return BrushCatalog.DefaultTabs
            .Select(t => new BrushShelfTabDto { Id = t.Id, Name = t.Name })
            .ToList();
    }

    private static List<string?> ResolveSlotsForTab(StudioSnapshot snap, string tabKey)
    {
        if (snap.BrushShelfSlots.TryGetValue(tabKey, out var savedSlots) && savedSlots is not null)
        {
            return savedSlots;
        }
        if (tabKey == BrushCatalog.CustomTabKey)
        {
            return snap.CustomPresets.Select(p => (string?)p.Id).ToList();
        }
        if (BrushCatalog.FindGroup(tabKey) is { } grp)
        {
            return grp.Presets.Select(p => (string?)p.Id).ToList();
        }
        return [];
    }

    private static bool TabContainsPreset(StudioSnapshot snap, string tabKey, bool isBuiltin, string presetId)
    {
        foreach (string? raw in ResolveSlotsForTab(snap, tabKey))
        {
            if (raw is null) continue;
            var (entryIsBuiltin, entryId) = BrushCatalog.ParseBrushSlotRef(tabKey, raw);
            if (entryIsBuiltin == isBuiltin && entryId == presetId) return true;
        }
        return false;
    }

    private void OnBrushShelfTabsWheelChanged(object sender, PointerRoutedEventArgs e)
    {
        int delta = e.GetCurrentPoint(BrushShelfTabsScrollViewer).Properties.MouseWheelDelta;
        if (delta == 0) return;
        double target = Math.Max(0.0, BrushShelfTabsScrollViewer.HorizontalOffset - delta * 0.5);
        BrushShelfTabsScrollViewer.ChangeView(target, null, null, false);
        e.Handled = true;
    }

    private void RebuildBrushShelfTabs(List<BrushShelfTabDto> tabs)
    {
        BrushShelfTabsPanel.Children.Clear();
        var softStyle = Application.Current.Resources.TryGetValue("StudioSoftToggleStyle", out object? st) && st is Style s ? s : null;
        var dropBorder = Application.Current.Resources.TryGetValue("AccentFillColorDefaultBrush", out object? ab) && ab is Brush accentBrush
            ? accentBrush
            : LookupStudioBrush("StudioBorderBrush");
        bool canDelete = tabs.Count > 1;

        for (int i = 0; i < tabs.Count; i++)
        {
            var tab = tabs[i];
            int idx = i;
            bool active = _activeBrushShelfTab == tab.Id;

            var ctx = new MenuFlyout();
            var renameItem = new MenuFlyoutItem { Text = "重命名…" };
            renameItem.Click += async (_, _) =>
            {
                string? next = await TextInputDialog.ShowTextAsync(RootGrid.XamlRoot, "重命名笔刷标签页", "标签页名称", tab.Name);
                if (!string.IsNullOrWhiteSpace(next)) _session.RenameBrushShelfTab(tab.Id, next.Trim());
            };
            var leftItem = new MenuFlyoutItem { Text = "左移", IsEnabled = idx > 0 };
            leftItem.Click += (_, _) => _session.ReorderBrushShelfTab(tab.Id, -1);
            var rightItem = new MenuFlyoutItem { Text = "右移", IsEnabled = idx + 1 < tabs.Count };
            rightItem.Click += (_, _) => _session.ReorderBrushShelfTab(tab.Id, 1);
            var compactItem = new MenuFlyoutItem { Text = "紧缩空位" };
            compactItem.Click += (_, _) => _session.CompactBrushShelfTab(tab.Id);
            var resetTabItem = new MenuFlyoutItem { Text = "重置/清空此页" };
            resetTabItem.Click += (_, _) => _session.ResetBrushShelfTab(tab.Id);
            var deleteItem = new MenuFlyoutItem { Text = "删除此标签页", IsEnabled = canDelete };
            deleteItem.Click += (_, _) => _session.DeleteBrushShelfTab(tab.Id);
            var addTabItem = new MenuFlyoutItem { Text = "新建标签页…", IsEnabled = tabs.Count < BrushCatalog.MaxTabs };
            addTabItem.Click += OnAddBrushShelfTabClick;
            var resetAllItem = new MenuFlyoutItem { Text = "恢复默认全部标签页" };
            resetAllItem.Click += OnResetAllBrushShelfTabsClick;

            ctx.Items.Add(renameItem);
            ctx.Items.Add(leftItem);
            ctx.Items.Add(rightItem);
            ctx.Items.Add(new MenuFlyoutSeparator());
            ctx.Items.Add(compactItem);
            ctx.Items.Add(resetTabItem);
            ctx.Items.Add(new MenuFlyoutSeparator());
            ctx.Items.Add(addTabItem);
            ctx.Items.Add(deleteItem);
            ctx.Items.Add(resetAllItem);

            var btn = new ToggleButton
            {
                Style = softStyle,
                Content = tab.Name,
                Tag = tab.Id,
                FontSize = 10.5,
                Padding = new Thickness(7, 2, 7, 2),
                CornerRadius = new CornerRadius(4),
                MinWidth = 0,
                IsChecked = active,
                AllowDrop = true,
                ContextFlyout = ctx,
            };
            ToolTipService.SetToolTip(btn, $"{tab.Name} · 右键管理，可拖入笔刷");
            btn.Click += OnBrushShelfTabClick;
            btn.DragOver += (_, e) =>
            {
                if (!string.IsNullOrEmpty(_draggingBrushShelfRef) && _draggingBrushShelfTab != tab.Id)
                {
                    e.AcceptedOperation = DataPackageOperation.Copy;
                    btn.BorderBrush = dropBorder;
                    btn.BorderThickness = new Thickness(1.5);
                }
                else
                {
                    e.AcceptedOperation = DataPackageOperation.None;
                }
            };
            btn.DragLeave += (_, _) =>
            {
                btn.BorderBrush = null;
                btn.BorderThickness = new Thickness(0);
            };
            btn.Drop += (_, _) =>
            {
                btn.BorderBrush = null;
                btn.BorderThickness = new Thickness(0);
                if (!string.IsNullOrEmpty(_draggingBrushShelfRef) && _draggingBrushShelfTab != tab.Id)
                {
                    string bref = _draggingBrushShelfRef;
                    _draggingBrushShelfTab = "";
                    _draggingBrushShelfFromSlot = -1;
                    _draggingBrushShelfRef = "";
                    _session.AddBrushToShelfTab(tab.Id, bref);
                }
            };
            BrushShelfTabsPanel.Children.Add(btn);
        }
    }

    private async void OnAddBrushShelfTabClick(object sender, RoutedEventArgs e)
    {
        string? name = await TextInputDialog.ShowTextAsync(RootGrid.XamlRoot, "新建笔刷标签页", "标签页名称", "");
        if (!string.IsNullOrWhiteSpace(name))
        {
            _selectNewestBrushTabOnNextSync = true;
            _session.CreateBrushShelfTab(name.Trim());
        }
    }

    private void OnResetAllBrushShelfTabsClick(object sender, RoutedEventArgs e) =>
        _session.ResetAllBrushShelfTabs();

    private void OnBrushShelfScrollSizeChanged(object sender, SizeChangedEventArgs e)
    {
        double innerW = Math.Max(0.0, BrushShelfScrollViewer.ActualWidth - 14.0);
        int cols = BrushCatalog.ComputeAdaptiveColumns(innerW);
        int visibleRows = Math.Max(1, (int)Math.Ceiling((BrushShelfScrollViewer.ActualHeight + BrushCatalog.GridGap) / (BrushCatalog.CellHeight + BrushCatalog.GridGap)));
        if (cols != _brushShelfCols || visibleRows != _brushShelfVisibleRows)
        {
            _brushShelfCols = cols;
            _brushShelfVisibleRows = visibleRows;
            _lastBrushShelfSignature = "";
            if (!_brushShelfRebuildQueued && _snapshot is not null)
            {
                _brushShelfRebuildQueued = true;
                DispatcherQueue.TryEnqueue(() =>
                {
                    _brushShelfRebuildQueued = false;
                    if (_snapshot is not null)
                    {
                        bool effectiveDark = _snapshot.ThemeMode == "system" ? !IsSystemLightTheme() : _snapshot.DarkTheme;
                        RebuildBrushShelf(_snapshot, effectiveDark);
                    }
                });
            }
        }
    }

    private void OnBrushShelfResizePointerEntered(object sender, PointerRoutedEventArgs e)
    {
        if (Application.Current.Resources.TryGetValue("AccentFillColorDefaultBrush", out object? br) && br is Brush accent)
        {
            BrushShelfResizePill.Background = accent;
            BrushShelfResizePill.Opacity = 0.9;
        }
    }

    private void OnBrushShelfResizePointerExited(object sender, PointerRoutedEventArgs e)
    {
        if (!_draggingBrushShelfResize)
        {
            BrushShelfResizePill.Background = LookupStudioBrush("StudioBorderBrush");
            BrushShelfResizePill.Opacity = 0.85;
        }
    }

    private void OnBrushShelfResizePressed(object sender, PointerRoutedEventArgs e)
    {
        if (!BrushShelfResizeHandle.CapturePointer(e.Pointer)) return;
        _draggingBrushShelfResize = true;
        _brushShelfResizeStartY = e.GetCurrentPoint(LeftDockGrid).Position.Y;
        _brushShelfResizeStartHeight = BrushShelfScrollViewer.ActualHeight;
        e.Handled = true;
    }

    private void OnBrushShelfResizeMoved(object sender, PointerRoutedEventArgs e)
    {
        if (!_draggingBrushShelfResize) return;
        double dy = e.GetCurrentPoint(LeftDockGrid).Position.Y - _brushShelfResizeStartY;
        BrushShelfScrollViewer.Height = Math.Clamp(_brushShelfResizeStartHeight + dy, BrushCatalog.ShelfHeightMin, BrushCatalog.ShelfHeightMax);
        e.Handled = true;
    }

    private void OnBrushShelfResizeReleased(object sender, PointerRoutedEventArgs e)
    {
        if (!_draggingBrushShelfResize) return;
        _draggingBrushShelfResize = false;
        BrushShelfResizeHandle.ReleasePointerCapture(e.Pointer);
        BrushShelfResizePill.Background = LookupStudioBrush("StudioBorderBrush");
        BrushShelfResizePill.Opacity = 0.85;
        _session.SetBrushShelfHeight((float)BrushShelfScrollViewer.Height);
        e.Handled = true;
    }

    private void OnBrushShelfResizeDoubleTapped(object sender, DoubleTappedRoutedEventArgs e)
    {
        BrushShelfScrollViewer.Height = BrushCatalog.ShelfHeightDefault;
        _session.SetBrushShelfHeight((float)BrushCatalog.ShelfHeightDefault);
        e.Handled = true;
    }

    private void RebuildBrushShelf(StudioSnapshot snap, bool isDark)
    {
        string tabKey = _activeBrushShelfTab;
        bool isCustom = tabKey == BrushCatalog.CustomTabKey;
        var resolvedSlots = ResolveSlotsForTab(snap, tabKey);
        int occupiedCount = 0;
        foreach (string? raw in resolvedSlots)
        {
            if (raw is null) continue;
            var (entryIsBuiltin, entryId) = BrushCatalog.ParseBrushSlotRef(tabKey, raw);
            if (entryIsBuiltin ? BrushCatalog.FindById(entryId) is not null : snap.CustomPresets.Any(p => p.Id == entryId))
            {
                occupiedCount++;
            }
        }
        BrushShelfGrid.Visibility = Visibility.Visible;
        if (occupiedCount == 0)
        {
            CustomPresetsEmptyHint.Text = isCustom
                ? "暂无自定义预设。点击上方 + 或右键空格保存，或用 ⋯ 导入笔刷包。"
                : !BrushCatalog.IsBuiltinTabId(tabKey)
                    ? "此分类暂无笔刷。右键空格可放入内置/自定义笔刷，或保存当前笔刷至此分类。"
                    : "此分类当前为空。右键空格可添加笔刷，或重置排列。";
            CustomPresetsEmptyHint.Visibility = Visibility.Visible;
        }
        else
        {
            CustomPresetsEmptyHint.Visibility = Visibility.Collapsed;
        }

        var softStyle = Application.Current.Resources.TryGetValue("StudioSoftToggleStyle", out object? st) && st is Style s ? s : null;
        var tileBg = LookupStudioBrush("StudioTileBg");
        var tileBorder = LookupStudioBrush("StudioBorderBrush");
        var emptyBg = new SolidColorBrush(isDark ? Color.FromArgb(24, 255, 255, 255) : Color.FromArgb(14, 0, 0, 0));
        var emptyBorder = new SolidColorBrush(isDark ? Color.FromArgb(30, 255, 255, 255) : Color.FromArgb(26, 0, 0, 0));
        var dropBorder = Application.Current.Resources.TryGetValue("AccentFillColorDefaultBrush", out object? ab) && ab is Brush accentBrush
            ? accentBrush
            : tileBorder;

        int cols = Math.Max(2, _brushShelfCols);
        double shelfHeight = BrushShelfScrollViewer.Height > 0 ? BrushShelfScrollViewer.Height : BrushCatalog.ShelfHeightDefault;
        int displaySlots = BrushCatalog.ComputeDisplaySlotCount(resolvedSlots.Count, cols, shelfHeight);
        int rows = (displaySlots + cols - 1) / cols;

        BrushShelfGrid.Children.Clear();
        BrushShelfGrid.ColumnDefinitions.Clear();
        BrushShelfGrid.RowDefinitions.Clear();
        for (int c = 0; c < cols; c++)
        {
            BrushShelfGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        }
        for (int r = 0; r < rows; r++)
        {
            BrushShelfGrid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(BrushCatalog.CellHeight) });
        }

        FrameworkElement BuildSai2CellContent(string iconKey, string family, string title, bool active)
        {
            var cell = new Grid();
            cell.Children.Add(new TextBlock
            {
                Text = title,
                FontSize = 10.5,
                FontWeight = active ? Microsoft.UI.Text.FontWeights.SemiBold : Microsoft.UI.Text.FontWeights.Normal,
                TextTrimming = TextTrimming.CharacterEllipsis,
                MaxLines = 1,
                HorizontalAlignment = HorizontalAlignment.Left,
                VerticalAlignment = VerticalAlignment.Top,
                Margin = new Thickness(1, 0, 1, 0),
            });
            var badge = StudioIcons.CreateBrushBadge(iconKey, family, isDark, 18);
            badge.HorizontalAlignment = HorizontalAlignment.Right;
            badge.VerticalAlignment = VerticalAlignment.Bottom;
            cell.Children.Add(badge);
            return cell;
        }

        void AppendLayoutMenuItems(MenuFlyout menu, bool includeInsertBefore, int slotIdx, bool canRemoveBlank)
        {
            if (menu.Items.Count > 0) menu.Items.Add(new MenuFlyoutSeparator());
            if (includeInsertBefore)
            {
                var ins = new MenuFlyoutItem { Text = "在此前插入空位" };
                ins.Click += (_, _) => _session.InsertBrushShelfBlankSlot(tabKey, slotIdx);
                menu.Items.Add(ins);
            }
            if (canRemoveBlank)
            {
                var rem = new MenuFlyoutItem { Text = "移除此空位" };
                rem.Click += (_, _) => _session.RemoveBrushShelfBlankSlot(tabKey, slotIdx);
                menu.Items.Add(rem);
            }
            var compact = new MenuFlyoutItem { Text = "紧缩空位" };
            compact.Click += (_, _) => _session.CompactBrushShelfTab(tabKey);
            var reset = new MenuFlyoutItem { Text = "重置排列" };
            reset.Click += (_, _) => _session.ResetBrushShelfTab(tabKey);
            menu.Items.Add(compact);
            menu.Items.Add(reset);
        }

        void WireDropTarget(FrameworkElement target, int targetSlot, Action<bool> setHighlight)
        {
            target.AllowDrop = true;
            target.DragOver += (_, e) =>
            {
                if (_draggingBrushShelfTab == tabKey && _draggingBrushShelfFromSlot >= 0 && _draggingBrushShelfFromSlot != targetSlot)
                {
                    e.AcceptedOperation = DataPackageOperation.Move;
                    setHighlight(true);
                }
                else
                {
                    e.AcceptedOperation = DataPackageOperation.None;
                }
            };
            target.DragLeave += (_, _) => setHighlight(false);
            target.Drop += (_, e) =>
            {
                setHighlight(false);
                if (_draggingBrushShelfTab == tabKey && _draggingBrushShelfFromSlot >= 0 && _draggingBrushShelfFromSlot != targetSlot)
                {
                    int fromSlot = _draggingBrushShelfFromSlot;
                    _draggingBrushShelfTab = "";
                    _draggingBrushShelfFromSlot = -1;
                    _session.MoveBrushShelfSlot(tabKey, fromSlot, targetSlot);
                }
            };
        }

        for (int slotIdx = 0; slotIdx < displaySlots; slotIdx++)
        {
            int capturedSlot = slotIdx;
            string? slotRaw = slotIdx < resolvedSlots.Count ? resolvedSlots[slotIdx] : null;
            BuiltinBrushEntry? builtinEntry = null;
            CustomBrushPresetDto? customEntry = null;
            if (slotRaw is not null)
            {
                var (isBuiltinRef, refId) = BrushCatalog.ParseBrushSlotRef(tabKey, slotRaw);
                if (isBuiltinRef)
                    builtinEntry = BrushCatalog.FindById(refId);
                else
                    customEntry = snap.CustomPresets.FirstOrDefault(p => p.Id == refId);
            }
            var allTabs = ResolveBrushShelfTabs(snap);

            void AppendQuickAddSubmenu(MenuFlyout menu, string brushRef)
            {
                var others = allTabs.Where(t => t.Id != tabKey).ToList();
                if (others.Count == 0) return;
                var addSub = new MenuFlyoutSubItem { Text = "添加到标签页" };
                foreach (var targetTab in others)
                {
                    var item = new MenuFlyoutItem { Text = targetTab.Name };
                    string tid = targetTab.Id;
                    item.Click += (_, _) => _session.AddBrushToShelfTab(tid, brushRef);
                    addSub.Items.Add(item);
                }
                menu.Items.Add(addSub);
            }

            if (builtinEntry is not null)
            {
                bool active = snap.ActiveCustomPresetId is null && snap.ActiveBuiltinPresetId == builtinEntry.Id;
                string capturedId = builtinEntry.Id;
                string brushRef = BrushCatalog.FormatBrushRef(true, capturedId);
                var ctx = new MenuFlyout();
                var saveItem = new MenuFlyoutItem { Text = "存为自定义预设…" };
                saveItem.Click += OnSaveBrushPresetClick;
                var resetItem = new MenuFlyoutItem { Text = "重置笔刷默认参数" };
                resetItem.Click += OnResetBrushClick;
                ctx.Items.Add(saveItem);
                ctx.Items.Add(resetItem);
                ctx.Items.Add(new MenuFlyoutSeparator());
                AppendQuickAddSubmenu(ctx, brushRef);
                var removeFromTab = new MenuFlyoutItem { Text = "从此标签页移出" };
                removeFromTab.Click += (_, _) => _session.RemoveBrushFromShelfTab(tabKey, capturedSlot);
                ctx.Items.Add(removeFromTab);
                AppendLayoutMenuItems(ctx, includeInsertBefore: true, capturedSlot, canRemoveBlank: false);

                var btn = new ToggleButton
                {
                    Style = softStyle,
                    Background = tileBg,
                    BorderBrush = tileBorder,
                    BorderThickness = new Thickness(1),
                    Content = BuildSai2CellContent(builtinEntry.IconKey, builtinEntry.Family, builtinEntry.Name, active),
                    IsChecked = active,
                    HorizontalAlignment = HorizontalAlignment.Stretch,
                    VerticalAlignment = VerticalAlignment.Stretch,
                    HorizontalContentAlignment = HorizontalAlignment.Stretch,
                    VerticalContentAlignment = VerticalAlignment.Stretch,
                    Padding = new Thickness(4, 3, 4, 3),
                    MinWidth = 0,
                    MinHeight = 0,
                    CornerRadius = new CornerRadius(5),
                    ContextFlyout = ctx,
                    CanDrag = true,
                };
                ToolTipService.SetToolTip(btn, $"{builtinEntry.Name} · {builtinEntry.Trait}");
                btn.Click += (_, _) => _session.SelectBuiltinBrushPreset(capturedId);
                btn.DragStarting += (_, e) =>
                {
                    _draggingBrushShelfTab = tabKey;
                    _draggingBrushShelfFromSlot = capturedSlot;
                    _draggingBrushShelfRef = brushRef;
                    e.Data.RequestedOperation = DataPackageOperation.Move | DataPackageOperation.Copy;
                    e.Data.SetText($"saier-brush-slot:{tabKey}:{capturedSlot}:{brushRef}");
                };
                btn.DropCompleted += (_, _) =>
                {
                    _draggingBrushShelfTab = "";
                    _draggingBrushShelfFromSlot = -1;
                    _draggingBrushShelfRef = "";
                };
                var normalBorder = tileBorder;
                WireDropTarget(btn, capturedSlot, hi =>
                {
                    btn.BorderBrush = hi ? dropBorder : normalBorder;
                    btn.BorderThickness = new Thickness(hi ? 1.5 : 1);
                });
                Grid.SetRow(btn, slotIdx / cols);
                Grid.SetColumn(btn, slotIdx % cols);
                BrushShelfGrid.Children.Add(btn);
            }
            else if (customEntry is not null)
            {
                bool active = snap.ActiveCustomPresetId == customEntry.Id;
                int pos = snap.CustomPresets.FindIndex(p => p.Id == customEntry.Id);
                int count = snap.CustomPresets.Count;
                string brushRef = BrushCatalog.FormatBrushRef(false, customEntry.Id);
                var (iconKey, family) = StudioIcons.ResolveCustomPresetVisual(customEntry);
                string meta = $"{Math.Round(customEntry.Radius * 2f)}px{(customEntry.BinaryMode ? " · 二值" : "")}";
                var ctx = BuildCustomPresetContextMenu(customEntry, pos > 0, pos >= 0 && pos + 1 < count);
                ctx.Items.Add(new MenuFlyoutSeparator());
                AppendQuickAddSubmenu(ctx, brushRef);
                if (!isCustom)
                {
                    var removeFromTab = new MenuFlyoutItem { Text = "从此标签页移出" };
                    removeFromTab.Click += (_, _) => _session.RemoveBrushFromShelfTab(tabKey, capturedSlot);
                    ctx.Items.Add(removeFromTab);
                }
                AppendLayoutMenuItems(ctx, includeInsertBefore: true, capturedSlot, canRemoveBlank: false);

                var btn = new ToggleButton
                {
                    Style = softStyle,
                    Background = tileBg,
                    BorderBrush = tileBorder,
                    BorderThickness = new Thickness(1),
                    Content = BuildSai2CellContent(iconKey, family, customEntry.Name, active),
                    IsChecked = active,
                    HorizontalAlignment = HorizontalAlignment.Stretch,
                    VerticalAlignment = VerticalAlignment.Stretch,
                    HorizontalContentAlignment = HorizontalAlignment.Stretch,
                    VerticalContentAlignment = VerticalAlignment.Stretch,
                    Padding = new Thickness(4, 3, 4, 3),
                    MinWidth = 0,
                    MinHeight = 0,
                    CornerRadius = new CornerRadius(5),
                    ContextFlyout = ctx,
                    CanDrag = true,
                };
                ToolTipService.SetToolTip(btn, $"{customEntry.Name} · {meta}");
                btn.Click += (_, _) => _session.SelectCustomBrushPreset(customEntry.Id);
                btn.DragStarting += (_, e) =>
                {
                    _draggingBrushShelfTab = tabKey;
                    _draggingBrushShelfFromSlot = capturedSlot;
                    _draggingBrushShelfRef = brushRef;
                    e.Data.RequestedOperation = DataPackageOperation.Move | DataPackageOperation.Copy;
                    e.Data.SetText($"saier-brush-slot:{tabKey}:{capturedSlot}:{brushRef}");
                };
                btn.DropCompleted += (_, _) =>
                {
                    _draggingBrushShelfTab = "";
                    _draggingBrushShelfFromSlot = -1;
                    _draggingBrushShelfRef = "";
                };
                var normalBorder = tileBorder;
                WireDropTarget(btn, capturedSlot, hi =>
                {
                    btn.BorderBrush = hi ? dropBorder : normalBorder;
                    btn.BorderThickness = new Thickness(hi ? 1.5 : 1);
                });
                Grid.SetRow(btn, slotIdx / cols);
                Grid.SetColumn(btn, slotIdx % cols);
                BrushShelfGrid.Children.Add(btn);
            }
            else
            {
                var ctx = new MenuFlyout();
                var placeSub = new MenuFlyoutSubItem { Text = "放入现有笔刷" };
                foreach (var grp in BrushCatalog.Groups)
                {
                    var grpSub = new MenuFlyoutSubItem { Text = grp.Label };
                    foreach (var entry in grp.Presets)
                    {
                        var item = new MenuFlyoutItem { Text = entry.Name };
                        string bref = BrushCatalog.FormatBrushRef(true, entry.Id);
                        item.Click += (_, _) => _session.AddBrushToShelfTab(tabKey, bref, capturedSlot);
                        grpSub.Items.Add(item);
                    }
                    placeSub.Items.Add(grpSub);
                }
                if (snap.CustomPresets.Count > 0)
                {
                    var customSub = new MenuFlyoutSubItem { Text = "自定义预设" };
                    foreach (var preset in snap.CustomPresets)
                    {
                        var item = new MenuFlyoutItem { Text = preset.Name };
                        string bref = BrushCatalog.FormatBrushRef(false, preset.Id);
                        item.Click += (_, _) => _session.AddBrushToShelfTab(tabKey, bref, capturedSlot);
                        customSub.Items.Add(item);
                    }
                    placeSub.Items.Add(customSub);
                }
                ctx.Items.Add(placeSub);

                var saveHere = new MenuFlyoutItem { Text = "保存当前笔刷至此格" };
                saveHere.Click += (_, _) => _session.SaveCustomBrushPresetAtSlot(capturedSlot, tabKey);
                ctx.Items.Add(saveHere);
                AppendLayoutMenuItems(ctx, includeInsertBefore: false, capturedSlot, canRemoveBlank: slotIdx < resolvedSlots.Count);

                var cell = new Border
                {
                    Background = emptyBg,
                    BorderBrush = emptyBorder,
                    BorderThickness = new Thickness(1),
                    CornerRadius = new CornerRadius(5),
                    ContextFlyout = ctx,
                };
                ToolTipService.SetToolTip(cell, "空白格位：可拖入笔刷，或右键放入现有笔刷 / 保存当前笔刷");
                WireDropTarget(cell, capturedSlot, hi =>
                {
                    cell.BorderBrush = hi ? dropBorder : emptyBorder;
                    cell.BorderThickness = new Thickness(hi ? 1.5 : 1);
                });
                Grid.SetRow(cell, slotIdx / cols);
                Grid.SetColumn(cell, slotIdx % cols);
                BrushShelfGrid.Children.Add(cell);
            }
        }
    }

    private MenuFlyout BuildCustomPresetContextMenu(CustomBrushPresetDto preset, bool canMoveUp, bool canMoveDown)
    {
        var menu = new MenuFlyout();
        var rename = new MenuFlyoutItem { Text = "重命名…" };
        rename.Click += async (_, _) =>
        {
            string? next = await TextInputDialog.ShowTextAsync(RootGrid.XamlRoot, "重命名笔刷预设", "预设名称", preset.Name);
            if (!string.IsNullOrWhiteSpace(next)) _session.RenameCustomBrushPreset(preset.Id, next.Trim());
        };
        var setGroup = new MenuFlyoutItem { Text = "设置分组…" };
        setGroup.Click += async (_, _) =>
        {
            string? next = await TextInputDialog.ShowTextAsync(RootGrid.XamlRoot, "设置笔刷分组", "留空则取消分组", preset.Group ?? "");
            if (next is not null) _session.SetCustomBrushPresetGroup(preset.Id, string.IsNullOrWhiteSpace(next) ? null : next.Trim());
        };
        var dup = new MenuFlyoutItem { Text = "复制预设" };
        dup.Click += (_, _) => _session.DuplicateCustomBrushPreset(preset.Id);
        var up = new MenuFlyoutItem { Text = "上移", IsEnabled = canMoveUp };
        up.Click += (_, _) => _session.ReorderCustomBrushPreset(preset.Id, -1);
        var down = new MenuFlyoutItem { Text = "下移", IsEnabled = canMoveDown };
        down.Click += (_, _) => _session.ReorderCustomBrushPreset(preset.Id, 1);
        var del = new MenuFlyoutItem { Text = "永久删除预设" };
        del.Click += (_, _) => _session.DeleteCustomBrushPreset(preset.Id);
        menu.Items.Add(rename);
        menu.Items.Add(setGroup);
        menu.Items.Add(dup);
        menu.Items.Add(new MenuFlyoutSeparator());
        menu.Items.Add(up);
        menu.Items.Add(down);
        menu.Items.Add(new MenuFlyoutSeparator());
        menu.Items.Add(del);
        return menu;
    }

    private void RebuildCustomTextures(StudioSnapshot snap)
    {
        CustomTexturesPanel.Children.Clear();
        CustomTexturesSection.Visibility = snap.CustomTextures.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
        foreach (var tex in snap.CustomTextures)
        {
            string id = tex.Id;
            var btn = new ToggleButton
            {
                Content = tex.Name,
                IsChecked = snap.ActiveCustomTextureId == id,
                HorizontalAlignment = HorizontalAlignment.Stretch,
                HorizontalContentAlignment = HorizontalAlignment.Left,
                FontSize = 10.5,
                Padding = new Thickness(7, 3, 6, 3),
                BorderThickness = new Thickness(0),
            };
            btn.Click += (_, _) => _session.SelectCustomBrushTexture(id);
            CustomTexturesPanel.Children.Add(btn);
        }
    }

    private static string ToolDisplayName(string tool) => tool switch
    {
        "pen" => "钢笔",
        "binary_pen" => "二值笔",
        "pencil" => "铅笔",
        "marker" => "马克笔",
        "watercolor" => "水彩",
        "airbrush" => "喷枪",
        "smudge" => "涂抹 / 混色",
        "blur" => "模糊",
        "liquify" => "液化",
        "eraser" => "橡皮",
        "flood_fill" => "油漆桶",
        "lasso_fill" => "套索填充",
        "gradient" => "渐变",
        "eyedropper" => "吸管",
        "text" => "文字",
        "select_rect" => "矩形选区",
        "select_ellipse" => "椭圆选区",
        "select_lasso" => "套索选区",
        "magic_wand" => "魔棒",
        "selection_pen" => "选区笔",
        "selection_eraser" => "选区擦",
        "vector_curve" => "矢量曲线",
        "vector_line" => "矢量直线",
        "vector_edit" => "控制点编辑",
        "vector_pressure" => "矢量压感",
        "vector_eraser" => "矢量交点橡皮",
        _ => tool,
    };

    private static string BuildMemoryStatsSignature(MemoryStatsDto? m) =>
        m is null
            ? ""
            : $"{m.ActiveCanvasCpuBytes}:{m.ActiveCanvasCompressedBytes}:{m.ActiveCanvasDiskBytes}:{m.ActiveCanvasTiles}:{m.AllCanvasesCpuBytes}:{m.AllCanvasesCompressedBytes}:{m.AllCanvasesDiskBytes}:{m.AllCanvasesTiles}";

    private static string FormatMemoryBytes(ulong bytes)
    {
        if (bytes < 1024UL)
        {
            return $"{bytes} B";
        }
        double kb = bytes / 1024.0;
        if (kb < 1024.0)
        {
            return kb < 10.0 ? $"{kb:0.0} KB" : $"{Math.Round(kb):0} KB";
        }
        double mb = kb / 1024.0;
        if (mb < 1024.0)
        {
            return mb < 10.0 ? $"{mb:0.0} MB" : $"{Math.Round(mb):0} MB";
        }
        double gb = mb / 1024.0;
        return $"{gb:0.0} GB";
    }

    private void UpdateMemoryStatusDisplay()
    {
        long workingSet = Environment.WorkingSet;
        ulong processBytes = workingSet > 0 ? (ulong)workingSet : 0UL;
        var sys = SystemMemoryInfo.Query();
        var mem = _snapshot?.MemoryStats;

        ulong activeCpu = mem?.ActiveCanvasCpuBytes ?? 0UL;
        ulong activeLz4 = mem?.ActiveCanvasCompressedBytes ?? 0UL;
        ulong activeDisk = mem?.ActiveCanvasDiskBytes ?? 0UL;
        ulong activeTiles = mem?.ActiveCanvasTiles ?? 0UL;
        ulong activeCanvasRam = activeCpu + activeLz4;

        ulong allCpu = mem?.AllCanvasesCpuBytes ?? 0UL;
        ulong allLz4 = mem?.AllCanvasesCompressedBytes ?? 0UL;
        ulong allDisk = mem?.AllCanvasesDiskBytes ?? 0UL;
        ulong allTiles = mem?.AllCanvasesTiles ?? 0UL;
        ulong allCanvasesRam = allCpu + allLz4;

        double processPct = sys.Valid && sys.TotalPhysicalBytes > 0
            ? (double)processBytes / sys.TotalPhysicalBytes * 100.0
            : 0.0;
        uint systemLoadPct = sys.Valid ? sys.MemoryLoadPercent : 0U;
        double canvasSharePct = processBytes > 0
            ? (double)allCanvasesRam / processBytes * 100.0
            : 0.0;

        string pctText = !sys.Valid
            ? "--%"
            : processPct > 0.0 && processPct < 1.0
                ? "<1%"
                : $"{Math.Round(processPct):0}%";
        string diskSuffix = allDisk > 0 ? $" · 暂存 {FormatMemoryBytes(allDisk)}" : "";
        MemoryStatusText.Text = $"画布 {FormatMemoryBytes(activeCanvasRam)} · 内存 {FormatMemoryBytes(processBytes)} ({pctText}){diskSuffix}";

        const double trackWidth = 38.0;
        double sysFillW = sys.Valid
            ? Math.Clamp(trackWidth * (systemLoadPct / 100.0), 0.0, trackWidth)
            : 0.0;
        double procFillW = sys.Valid
            ? Math.Clamp(trackWidth * (processPct / 100.0), processBytes > 0 ? 2.0 : 0.0, trackWidth)
            : 2.0;
        MemoryMeterSystemFill.Width = sysFillW;
        MemoryMeterProcessFill.Width = procFillW;

        bool isDanger = systemLoadPct >= 88U || processPct >= 70.0;
        bool isWarning = !isDanger && (systemLoadPct >= 75U || processPct >= 50.0);
        string fillKey = isDanger
            ? "StudioDangerBrush"
            : isWarning
                ? "StudioWarningBrush"
                : "StudioMeterNormalBrush";
        var fillBrush = LookupStudioBrush(fillKey);
        if (fillBrush is not null)
        {
            MemoryMeterSystemFill.Background = fillBrush;
            MemoryMeterProcessFill.Background = fillBrush;
        }
        if (isDanger || isWarning)
        {
            if (fillBrush is not null)
            {
                MemoryStatusText.Foreground = fillBrush;
            }
        }
        else
        {
            MemoryStatusText.ClearValue(TextBlock.ForegroundProperty);
        }

        var lines = new List<string>
        {
            $"当前画布瓦片：{FormatMemoryBytes(activeCanvasRam)}（CPU 常驻 {FormatMemoryBytes(activeCpu)} · LZ4 压缩 {FormatMemoryBytes(activeLz4)} · {activeTiles} 块）",
        };
        int tabCount = _snapshot?.Tabs.Count ?? 1;
        if (tabCount > 1 || allCanvasesRam != activeCanvasRam || allDisk != activeDisk)
        {
            lines.Add($"全部标签画布（{tabCount} 个）：{FormatMemoryBytes(allCanvasesRam)}（共 {allTiles} 块，占进程约 {canvasSharePct:0.0}%）");
        }
        else if (processBytes > 0)
        {
            lines.Add($"画布占进程内存：约 {canvasSharePct:0.0}%");
        }
        lines.Add(allDisk > 0
            ? $"磁盘暂存溢出：{FormatMemoryBytes(allDisk)}"
            : "磁盘暂存溢出：无");
        if (sys.Valid)
        {
            lines.Add($"进程内存：{FormatMemoryBytes(processBytes)} / {FormatMemoryBytes(sys.TotalPhysicalBytes)}（{pctText}）");
            lines.Add($"系统内存负载：{systemLoadPct}%（可用 {FormatMemoryBytes(sys.AvailablePhysicalBytes)}）");
        }
        else
        {
            lines.Add($"进程内存：{FormatMemoryBytes(processBytes)}");
        }
        ToolTipService.SetToolTip(MemoryStatusPanel, string.Join("\n", lines));
    }

    private void SyncTabs(StudioSnapshot snap)
    {
        string themeKey = RootGrid?.ActualTheme == ElementTheme.Dark ? "Dark" : "Light";
        string tabSig = $"{themeKey}||" + string.Join("|", snap.Tabs.Select(t => $"{t.Id}:{t.Index}:{t.Title}:{t.Dirty}:{t.Active}"));
        if (tabSig == _lastTabsSignature)
        {
            return;
        }
        _lastTabsSignature = tabSig;
        TabsPanel.Children.Clear();
        var softStyle = Application.Current.Resources.TryGetValue("StudioSoftToggleStyle", out object? st) && st is Style s ? s : null;
        var warningBrush = LookupStudioBrush("StudioWarningBrush");
        bool multiTab = snap.Tabs.Count > 1;
        for (int i = 0; i < snap.Tabs.Count; i++)
        {
            var tab = snap.Tabs[i];
            int idx = tab.Index;
            var tabGrid = new Grid();
            var titleBlock = new TextBlock
            {
                Text = tab.Title,
                FontSize = 11.5,
                MaxWidth = 180,
                TextTrimming = TextTrimming.CharacterEllipsis,
                VerticalAlignment = VerticalAlignment.Center,
            };

            object btnContent;
            Thickness btnPadding;
            if (!multiTab)
            {
                var singleContent = new StackPanel
                {
                    Orientation = Orientation.Horizontal,
                    Spacing = 6,
                    VerticalAlignment = VerticalAlignment.Center,
                };
                singleContent.Children.Add(titleBlock);
                if (tab.Dirty)
                {
                    singleContent.Children.Add(new Microsoft.UI.Xaml.Shapes.Ellipse
                    {
                        Width = 6,
                        Height = 6,
                        Fill = warningBrush,
                        VerticalAlignment = VerticalAlignment.Center,
                        IsHitTestVisible = false,
                    });
                }
                btnContent = singleContent;
                btnPadding = new Thickness(10, 2, tab.Dirty ? 8 : 10, 2);
            }
            else
            {
                btnContent = titleBlock;
                btnPadding = new Thickness(10, 2, 24, 2);
            }

            var switchBtn = new ToggleButton
            {
                Style = softStyle,
                Content = btnContent,
                IsChecked = tab.Active,
                FontSize = 11.5,
                Padding = btnPadding,
                Height = 24,
                CornerRadius = new CornerRadius(5),
            };
            ToolTipService.SetToolTip(switchBtn, tab.Dirty ? $"{tab.Title}（未保存）" : tab.Title);
            switchBtn.Click += (_, _) => _session.SwitchDocumentTab(idx);
            tabGrid.Children.Add(switchBtn);

            if (multiTab)
            {
                var actionSlot = new Grid
                {
                    Width = 16,
                    Height = 16,
                    HorizontalAlignment = HorizontalAlignment.Right,
                    VerticalAlignment = VerticalAlignment.Center,
                    Margin = new Thickness(0, 0, 5, 0),
                };
                var dirtyDot = new Microsoft.UI.Xaml.Shapes.Ellipse
                {
                    Width = 6,
                    Height = 6,
                    Fill = warningBrush,
                    HorizontalAlignment = HorizontalAlignment.Center,
                    VerticalAlignment = VerticalAlignment.Center,
                    IsHitTestVisible = false,
                    Visibility = tab.Dirty ? Visibility.Visible : Visibility.Collapsed,
                };
                var closeBtn = new Button
                {
                    Content = "×",
                    FontSize = 11,
                    Width = 16,
                    Height = 16,
                    Padding = new Thickness(0),
                    Background = new SolidColorBrush(Color.FromArgb(0, 0, 0, 0)),
                    BorderThickness = new Thickness(0),
                    CornerRadius = new CornerRadius(3),
                    Visibility = (!tab.Dirty && tab.Active) ? Visibility.Visible : Visibility.Collapsed,
                };
                ToolTipService.SetToolTip(closeBtn, "关闭标签页");
                closeBtn.Click += async (_, _) => await CloseTabWithPromptAsync(tab);
                actionSlot.Children.Add(dirtyDot);
                actionSlot.Children.Add(closeBtn);
                tabGrid.Children.Add(actionSlot);

                bool isDirty = tab.Dirty;
                bool isActive = tab.Active;
                tabGrid.PointerEntered += (_, _) =>
                {
                    dirtyDot.Visibility = Visibility.Collapsed;
                    closeBtn.Visibility = Visibility.Visible;
                };
                tabGrid.PointerExited += (_, _) =>
                {
                    dirtyDot.Visibility = isDirty ? Visibility.Visible : Visibility.Collapsed;
                    closeBtn.Visibility = (!isDirty && isActive) ? Visibility.Visible : Visibility.Collapsed;
                };
            }
            TabsPanel.Children.Add(tabGrid);
        }
    }

    private void SyncLayers(StudioSnapshot snap)
    {
        if (_isDraggingLayer)
        {
            return;
        }
        bool refreshThumbs = snap.ThumbnailsRev != _lastThumbnailsRev;
        if (refreshThumbs) _lastThumbnailsRev = snap.ThumbnailsRev;

        var liveIds = snap.Layers.Select(l => l.Id).ToHashSet();
        foreach (ulong stale in _layerThumbs.Keys.Where(id => !liveIds.Contains(id)).ToList())
        {
            _layerThumbs.Remove(stale);
            _layerThumbRevs.Remove(stale);
        }

        for (int i = _layerRows.Count - 1; i >= 0; i--)
        {
            if (!liveIds.Contains(_layerRows[i].Id))
            {
                _layerRows.RemoveAt(i);
            }
        }

        bool effectiveDark = snap.ThemeMode == "system" ? !IsSystemLightTheme() : snap.DarkTheme;
        int selectedIndex = -1;
        for (int i = 0; i < snap.Layers.Count; i++)
        {
            var l = snap.Layers[i];
            bool needThumbCopy = !_layerThumbs.ContainsKey(l.Id)
                || !_layerThumbRevs.TryGetValue(l.Id, out ulong prevRev)
                || prevRev != l.ThumbnailRev
                || (refreshThumbs && l.ThumbnailRev == 0);
            if (needThumbCopy)
            {
                if (_session.CopyLayerThumbnailBgra(l.Id) is { } thumb)
                {
                    _layerThumbs[l.Id] = thumb.ToWriteableBitmap(_layerThumbs.GetValueOrDefault(l.Id));
                    _layerThumbRevs[l.Id] = l.ThumbnailRev;
                }
            }

            WriteableBitmap? layerThumb = _layerThumbs.GetValueOrDefault(l.Id);
            if (i < _layerRows.Count && _layerRows[i].Id == l.Id)
            {
                _layerRows[i].UpdateFrom(l, layerThumb, effectiveDark);
            }
            else
            {
                int existingIdx = -1;
                for (int j = i + 1; j < _layerRows.Count; j++)
                {
                    if (_layerRows[j].Id == l.Id)
                    {
                        existingIdx = j;
                        break;
                    }
                }
                if (existingIdx >= 0)
                {
                    _layerRows.Move(existingIdx, i);
                    _layerRows[i].UpdateFrom(l, layerThumb, effectiveDark);
                }
                else
                {
                    var row = new LayerRowViewModel { Id = l.Id };
                    row.UpdateFrom(l, layerThumb, effectiveDark);
                    _layerRows.Insert(i, row);
                }
            }

            if (l.IsActive || (snap.ActiveLayerId.HasValue && l.Id == snap.ActiveLayerId.Value))
            {
                selectedIndex = i;
            }
        }

        if (selectedIndex >= 0 && selectedIndex < _layerRows.Count)
        {
            if (LayerListView.SelectedIndex != selectedIndex)
            {
                LayerListView.SelectedIndex = selectedIndex;
            }
            var active = _layerRows[selectedIndex];
            LayerOpacitySlider.Value = Math.Clamp(active.Opacity * 100f, 0f, 100f);
            LockAlphaButton.IsChecked = active.LockAlpha;
            ClippingButton.IsChecked = active.ClippingMask;
            LayerLockedButton.IsChecked = active.Locked;
            SelectionSourceButton.IsChecked = active.SelectionSource;
            SelectComboTag(LayerBlendCombo, active.BlendMode);
        }
    }

    private void SyncContextualOverlays(StudioSnapshot snap)
    {
        TransformBar.Visibility = snap.FreeTransformActive ? Visibility.Visible : Visibility.Collapsed;
        if (snap.FreeTransformActive)
        {
            SelectComboTag(TransformModeCombo, snap.TransformMode);
        }
        ProposalBar.Visibility = snap.ActiveProposalId is not null ? Visibility.Visible : Visibility.Collapsed;

        // On-Canvas Inline IME Text Edit Overlay & Bar
        if (snap.TextEditOverlay is { } textOv)
        {
            bool justOpened = _activeTextEditLayerId != textOv.LayerId;
            _activeTextEditLayerId = textOv.LayerId;
            TextEditBar.Visibility = Visibility.Visible;

            string fontsSig = string.Join("|", snap.SystemFonts.Take(120));
            if (fontsSig != _lastSystemFontsSignature)
            {
                _lastSystemFontsSignature = fontsSig;
                TextFontFamilyCombo.Items.Clear();
                foreach (string f in snap.SystemFonts.Take(120))
                {
                    TextFontFamilyCombo.Items.Add(f);
                }
            }
            if (!string.IsNullOrEmpty(textOv.FontFamily) && TextFontFamilyCombo.Items.Contains(textOv.FontFamily))
            {
                TextFontFamilyCombo.SelectedItem = textOv.FontFamily;
            }
            TextFontSizeSlider.Value = Math.Clamp(textOv.FontSize, 8f, 240f);
            TextBoldToggle.IsChecked = textOv.FontWeight >= 600;
            TextItalicToggle.IsChecked = textOv.Italic;
            TextVerticalToggle.IsChecked = textOv.Vertical;
            TextOutlineSlider.Value = Math.Clamp(textOv.OutlineWidth, 0f, 24f);

            if (textOv.ImeRectScreen.Length >= 4)
            {
                Canvas.SetLeft(CanvasImeInputBox, Math.Max(0, textOv.ImeRectScreen[0]));
                Canvas.SetTop(CanvasImeInputBox, Math.Max(0, textOv.ImeRectScreen[1]));
                CanvasImeInputBox.Height = Math.Clamp(textOv.ImeRectScreen[3], 14, 120);
            }
            CanvasImeInputBox.Visibility = Visibility.Visible;
            if (justOpened)
            {
                CanvasImeInputBox.Text = "";
                DispatcherQueue.TryEnqueue(() => CanvasImeInputBox.Focus(FocusState.Programmatic));
            }
        }
        else if (_activeTextEditLayerId is not null)
        {
            _activeTextEditLayerId = null;
            _imeComposing = false;
            TextEditBar.Visibility = Visibility.Collapsed;
            CanvasImeInputBox.Visibility = Visibility.Collapsed;
            CanvasImeInputBox.Text = "";
        }

        ReferenceCard.Visibility = snap.RefImage.Visible ? Visibility.Visible : Visibility.Collapsed;
        if (!snap.RefImage.Loaded)
        {
            ReferenceImage.Source = null;
            _referenceBitmap = null;
            _lastRefRev = 0;
        }
        else if (snap.RefImage.Visible && snap.RefImage.Rev != _lastRefRev)
        {
            if (_session.CopyReferenceImageBgra() is { } img)
            {
                _referenceBitmap = img.ToWriteableBitmap(_referenceBitmap);
                ReferenceImage.Source = _referenceBitmap;
                _lastRefRev = snap.RefImage.Rev;
            }
            else
            {
                ReferenceImage.Source = null;
                StatusText.Text = "参考图预览加载失败（图片过大或格式不受支持）";
            }
        }

        bool showSplit = snap.SplitPreview.Mode != "off";
        SplitPreviewCard.Visibility = showSplit ? Visibility.Visible : Visibility.Collapsed;
        if (showSplit && snap.SplitPreview.Rev != _lastSplitRev)
        {
            _lastSplitRev = snap.SplitPreview.Rev;
            if (_session.CopySplitPreviewBgra() is { } img)
            {
                _splitBitmap = img.ToWriteableBitmap(_splitBitmap);
                SplitPreviewImage.Source = _splitBitmap;
            }
        }

        if (snap.ReplayMode)
        {
            TimelineBar.Visibility = Visibility.Visible;
            TimelineLabel.Text = $"回放 {Math.Round(snap.ReplayProgress * 100f)}%";
            AnimAddFrameBtn.Visibility = Visibility.Collapsed;
            AnimOnionBtn.Visibility = Visibility.Collapsed;
            ReplaySlider.Visibility = Visibility.Visible;
            ReplaySlider.Value = Math.Clamp(snap.ReplayProgress, 0f, 1f);
        }
        else if (snap.Animation.Enabled)
        {
            TimelineBar.Visibility = Visibility.Visible;
            TimelineLabel.Text = $"动画 {snap.Animation.CurrentFrame + 1}/{Math.Max(1, snap.Animation.FrameCount)}";
            AnimAddFrameBtn.Visibility = Visibility.Visible;
            AnimOnionBtn.Visibility = Visibility.Visible;
            ReplaySlider.Visibility = Visibility.Collapsed;
        }
        else
        {
            TimelineBar.Visibility = Visibility.Collapsed;
        }

        if (!string.IsNullOrEmpty(snap.ExternalConflictPath))
        {
            _activeInfoBarKind = "conflict";
            _lastUpdateBannerSignature = "";
            _lastCrashBannerSummary = "";
            ContextInfoBar.ActionButton = null;
            ContextInfoBar.Content = null;
            ContextInfoBar.Severity = InfoBarSeverity.Warning;
            ContextInfoBar.Title = "检测到外部文件修改";
            ContextInfoBar.Message = Path.GetFileName(snap.ExternalConflictPath);
            ContextInfoBar.IsOpen = true;
        }
        else if (snap.AiCleanupRunning)
        {
            _activeInfoBarKind = "ai_running";
            _lastUpdateBannerSignature = "";
            _lastCrashBannerSummary = "";
            ContextInfoBar.ActionButton = null;
            ContextInfoBar.Content = null;
            ContextInfoBar.Severity = InfoBarSeverity.Informational;
            ContextInfoBar.Title = "AI 线稿清理运行中";
            ContextInfoBar.Message = snap.AiCleanupStatusText ?? "";
            ContextInfoBar.IsOpen = true;
        }
        else if (snap.Update.ShowBanner)
        {
            var u = snap.Update;
            string sig = $"{u.Status}|{u.LatestVersion}|{u.AssetName}|{u.AssetSizeLabel}|{u.DownloadedBytes}|{u.DownloadTotalBytes}|{u.InstallerPath}|{u.ReleaseUrl}|{u.Error}";
            if (_activeInfoBarKind != "update" || sig != _lastUpdateBannerSignature)
            {
                _activeInfoBarKind = "update";
                _lastUpdateBannerSignature = sig;
                _lastCrashBannerSummary = "";
                ApplyUpdateInfoBar(u);
            }
            ContextInfoBar.IsOpen = true;
        }
        else if (!string.IsNullOrEmpty(snap.PendingCrashSummary))
        {
            if (_activeInfoBarKind != "crash" || _lastCrashBannerSummary != snap.PendingCrashSummary)
            {
                _activeInfoBarKind = "crash";
                _lastUpdateBannerSignature = "";
                _lastCrashBannerSummary = snap.PendingCrashSummary!;
                var reportBtn = new Button { Content = "一键反馈崩溃" };
                reportBtn.Click += async (_, _) => await FeedbackDialog.ShowAsync(RootGrid.XamlRoot, _snapshot, _session, presetCrash: true);
                ContextInfoBar.ActionButton = reportBtn;
                ContextInfoBar.Content = null;
                ContextInfoBar.Severity = InfoBarSeverity.Warning;
                ContextInfoBar.Title = "检测到上次运行异常退出";
                ContextInfoBar.Message = snap.PendingCrashSummary;
            }
            ContextInfoBar.IsOpen = true;
        }
        else if (!string.IsNullOrEmpty(snap.AiCleanupError))
        {
            _activeInfoBarKind = "ai_error";
            _lastUpdateBannerSignature = "";
            _lastCrashBannerSummary = "";
            ContextInfoBar.ActionButton = null;
            ContextInfoBar.Content = null;
            ContextInfoBar.Severity = InfoBarSeverity.Error;
            ContextInfoBar.Title = "AI 任务失败";
            ContextInfoBar.Message = snap.AiCleanupError;
            ContextInfoBar.IsOpen = true;
        }
        else
        {
            _activeInfoBarKind = "";
            _lastUpdateBannerSignature = "";
            _lastCrashBannerSummary = "";
            ContextInfoBar.ActionButton = null;
            ContextInfoBar.Content = null;
            ContextInfoBar.IsOpen = false;
        }
    }

    private void ApplyUpdateInfoBar(UpdateDto u)
    {
        string ver = string.IsNullOrWhiteSpace(u.LatestVersion) ? "" : $"v{u.LatestVersion.TrimStart('v')}";
        var accentStyle = Application.Current.Resources.TryGetValue("AccentButtonStyle", out object? st) && st is Style s ? s : null;
        ContextInfoBar.ActionButton = null;
        ContextInfoBar.Content = null;

        switch (u.Status)
        {
            case "available":
            {
                ContextInfoBar.Severity = InfoBarSeverity.Informational;
                ContextInfoBar.Title = string.IsNullOrEmpty(ver) ? "发现新版本" : $"发现新版本 {ver}";
                ContextInfoBar.Message = !string.IsNullOrWhiteSpace(u.AssetSizeLabel)
                    ? $"安装包大小约 {u.AssetSizeLabel}，可在后台下载并自动校验完整性。"
                    : "可在后台下载并自动校验完整性。";
                if (!string.IsNullOrEmpty(u.AssetName))
                {
                    var dlBtn = new Button { Content = "下载更新", Style = accentStyle };
                    dlBtn.Click += (_, _) => _session.DownloadUpdate();
                    ContextInfoBar.ActionButton = dlBtn;
                }
                else if (!string.IsNullOrEmpty(u.ReleaseUrl))
                {
                    string relUrl = u.ReleaseUrl!;
                    var viewBtn = new Button { Content = "查看发布页", Style = accentStyle };
                    viewBtn.Click += (_, _) => AboutDialog.OpenExternalUrl(relUrl);
                    ContextInfoBar.ActionButton = viewBtn;
                }
                ContextInfoBar.Content = BuildUpdateSecondaryActions(u, showReveal: false);
                break;
            }
            case "downloading":
            {
                ContextInfoBar.Severity = InfoBarSeverity.Informational;
                ContextInfoBar.Title = string.IsNullOrEmpty(ver) ? "正在下载更新…" : $"正在下载更新 {ver}";
                var prog = new ProgressBar { MinWidth = 260, HorizontalAlignment = HorizontalAlignment.Stretch };
                if (u.DownloadTotalBytes is ulong total && total > 0)
                {
                    ulong done = u.DownloadedBytes ?? 0;
                    prog.IsIndeterminate = false;
                    prog.Maximum = total;
                    prog.Value = Math.Min(done, total);
                    double pct = Math.Min(100.0, done * 100.0 / total);
                    ContextInfoBar.Message = $"{StudioIcons.FormatByteSize(done)} / {StudioIcons.FormatByteSize(total)} ({pct:F0}%)";
                }
                else
                {
                    prog.IsIndeterminate = true;
                    ContextInfoBar.Message = u.DownloadedBytes is ulong doneOnly && doneOnly > 0
                        ? $"已下载 {StudioIcons.FormatByteSize(doneOnly)}…"
                        : "正在连接下载源…";
                }
                ContextInfoBar.Content = new Border { Padding = new Thickness(0, 0, 0, 8), Child = prog };
                break;
            }
            case "verifying":
            {
                ContextInfoBar.Severity = InfoBarSeverity.Informational;
                ContextInfoBar.Title = string.IsNullOrEmpty(ver) ? "正在校验安装包…" : $"正在校验 {ver} 安装包…";
                ContextInfoBar.Message = "正在进行 SHA-256 完整性校验，请稍候。";
                ContextInfoBar.Content = new Border
                {
                    Padding = new Thickness(0, 0, 0, 8),
                    Child = new ProgressBar { MinWidth = 260, IsIndeterminate = true, HorizontalAlignment = HorizontalAlignment.Stretch },
                };
                break;
            }
            case "ready_to_install":
            {
                bool isExe = !string.IsNullOrEmpty(u.InstallerPath) && u.InstallerPath.EndsWith(".exe", StringComparison.OrdinalIgnoreCase);
                string capturedPath = u.InstallerPath ?? "";
                ContextInfoBar.Severity = InfoBarSeverity.Success;
                ContextInfoBar.Title = string.IsNullOrEmpty(ver) ? "更新已就绪" : $"新版本 {ver} 已下载就绪";
                ContextInfoBar.Message = isExe
                    ? "已完成 SHA-256 校验，点击「安装并重启」即可自动退出并启动安装程序。"
                    : "已完成 SHA-256 校验，请打开安装包完成更新。";
                var instBtn = new Button { Content = isExe ? "安装并重启" : "打开安装包", Style = accentStyle };
                instBtn.Click += (_, _) => TriggerInstallDownloadedUpdate(capturedPath);
                ContextInfoBar.ActionButton = instBtn;
                ContextInfoBar.Content = BuildUpdateSecondaryActions(u, showReveal: !string.IsNullOrWhiteSpace(capturedPath));
                break;
            }
            case "download_failed":
            {
                ContextInfoBar.Severity = InfoBarSeverity.Error;
                ContextInfoBar.Title = string.IsNullOrEmpty(ver) ? "更新下载失败" : $"{ver} 下载失败";
                ContextInfoBar.Message = string.IsNullOrWhiteSpace(u.Error) ? "网络异常或校验未通过，请重试。" : u.Error;
                if (!string.IsNullOrEmpty(u.AssetName))
                {
                    var retryBtn = new Button { Content = "重试下载", Style = accentStyle };
                    retryBtn.Click += (_, _) => _session.DownloadUpdate();
                    ContextInfoBar.ActionButton = retryBtn;
                }
                ContextInfoBar.Content = BuildUpdateSecondaryActions(u, showReveal: false);
                break;
            }
            case "failed":
            default:
            {
                ContextInfoBar.Severity = InfoBarSeverity.Warning;
                ContextInfoBar.Title = "检查更新失败";
                ContextInfoBar.Message = string.IsNullOrWhiteSpace(u.Error) ? "无法获取最新版本信息，请稍后重试。" : u.Error;
                var retryBtn = new Button { Content = "重试", Style = accentStyle };
                retryBtn.Click += (_, _) => _session.CheckForUpdates();
                ContextInfoBar.ActionButton = retryBtn;
                ContextInfoBar.Content = BuildUpdateSecondaryActions(u, showReveal: false);
                break;
            }
        }
    }

    private StackPanel BuildUpdateSecondaryActions(UpdateDto u, bool showReveal)
    {
        var row = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            Spacing = 6,
            Margin = new Thickness(0, 0, 0, 8),
        };
        if (showReveal && !string.IsNullOrWhiteSpace(u.InstallerPath))
        {
            string path = u.InstallerPath!;
            var revealBtn = new Button { Content = "打开所在文件夹", FontSize = 11.5, Padding = new Thickness(8, 3, 8, 3) };
            revealBtn.Click += (_, _) => RevealFileInExplorer(path);
            row.Children.Add(revealBtn);
        }
        if (!string.IsNullOrEmpty(u.ReleaseUrl))
        {
            string relUrl = u.ReleaseUrl!;
            var notesBtn = new Button { Content = "更新日志", FontSize = 11.5, Padding = new Thickness(8, 3, 8, 3) };
            notesBtn.Click += (_, _) => AboutDialog.OpenExternalUrl(relUrl);
            row.Children.Add(notesBtn);
        }
        if (!string.IsNullOrEmpty(u.LatestVersion) && u.Status is "available" or "download_failed")
        {
            string skipVer = u.LatestVersion!;
            var skipBtn = new Button { Content = "跳过此版本", FontSize = 11.5, Padding = new Thickness(8, 3, 8, 3) };
            skipBtn.Click += (_, _) => _session.SkipUpdateVersion(skipVer);
            row.Children.Add(skipBtn);
        }
        var settingsBtn = new Button { Content = "更新设置…", FontSize = 11.5, Padding = new Thickness(8, 3, 8, 3) };
        settingsBtn.Click += async (_, _) => await OpenSettingsHubAsync("plugins_updates");
        row.Children.Add(settingsBtn);
        return row;
    }

    internal static void RevealFileInExplorer(string? path)
    {
        if (string.IsNullOrWhiteSpace(path)) return;
        try
        {
            if (File.Exists(path))
            {
                Process.Start(new ProcessStartInfo("explorer.exe", $"/select,\"{path}\"") { UseShellExecute = true });
            }
            else
            {
                string? dir = Path.GetDirectoryName(path);
                if (!string.IsNullOrEmpty(dir) && Directory.Exists(dir))
                {
                    Process.Start(new ProcessStartInfo("explorer.exe", $"\"{dir}\"") { UseShellExecute = true });
                }
            }
        }
        catch
        {
            // Ignore shell launch failures on restricted environments.
        }
    }

    internal void TriggerInstallDownloadedUpdate(string? installerPath)
    {
        if (!string.IsNullOrWhiteSpace(installerPath) && File.Exists(installerPath))
        {
            if (installerPath.EndsWith(".exe", StringComparison.OrdinalIgnoreCase))
            {
                _pendingUpdateInstallerPath = installerPath;
                PostMessageW(WinRT.Interop.WindowNative.GetWindowHandle(this), 0x0010, 0, 0);
            }
            else
            {
                RevealFileInExplorer(installerPath);
            }
            return;
        }
        _session.LaunchDownloadedUpdate();
    }

    private void ApplyTitleBarTheme(bool dark)
    {
        var tb = AppWindow.TitleBar;
        if (dark)
        {
            tb.ButtonForegroundColor = Color.FromArgb(255, 240, 242, 246);
            tb.ButtonHoverForegroundColor = Color.FromArgb(255, 255, 255, 255);
            tb.ButtonHoverBackgroundColor = Color.FromArgb(28, 255, 255, 255);
            tb.ButtonPressedBackgroundColor = Color.FromArgb(44, 255, 255, 255);
            tb.ButtonInactiveForegroundColor = Color.FromArgb(255, 140, 146, 158);
        }
        else
        {
            tb.ButtonForegroundColor = Color.FromArgb(255, 29, 30, 34);
            tb.ButtonHoverForegroundColor = Color.FromArgb(255, 0, 0, 0);
            tb.ButtonHoverBackgroundColor = Color.FromArgb(18, 0, 0, 0);
            tb.ButtonPressedBackgroundColor = Color.FromArgb(32, 0, 0, 0);
            tb.ButtonInactiveForegroundColor = Color.FromArgb(255, 120, 122, 130);
        }
    }

    private static Color FloatRgbToColor(float r, float g, float b) => Color.FromArgb(
        255,
        (byte)Math.Clamp(Math.Round(r * 255f), 0, 255),
        (byte)Math.Clamp(Math.Round(g * 255f), 0, 255),
        (byte)Math.Clamp(Math.Round(b * 255f), 0, 255));

    private static void SelectComboTag(ComboBox combo, string tag)
    {
        for (int i = 0; i < combo.Items.Count; i++)
        {
            if (combo.Items[i] is ComboBoxItem item && item.Tag is string t && t == tag)
            {
                combo.SelectedIndex = i;
                return;
            }
        }
    }

    // Drag-and-drop files onto canvas
    private void OnCanvasDragOver(object sender, DragEventArgs e)
    {
        if (e.DataView.Contains(StandardDataFormats.StorageItems))
        {
            e.AcceptedOperation = DataPackageOperation.Copy;
        }
    }

    private async void OnCanvasDrop(object sender, DragEventArgs e)
    {
        if (!e.DataView.Contains(StandardDataFormats.StorageItems)) return;
        var items = await e.DataView.GetStorageItemsAsync();
        foreach (var item in items)
        {
            if (!string.IsNullOrEmpty(item.Path)) _session.DropFile(item.Path);
        }
    }

    // Canvas pointer forwarding
    private void OnCanvasPointerPressed(object sender, PointerRoutedEventArgs e) => _canvasInput.HandlePointerPressed(e);
    private void OnCanvasPointerMoved(object sender, PointerRoutedEventArgs e) => _canvasInput.HandlePointerMoved(e);
    private void OnCanvasPointerReleased(object sender, PointerRoutedEventArgs e) => _canvasInput.HandlePointerReleased(e);
    private void OnCanvasPointerExited(object sender, PointerRoutedEventArgs e) => _canvasInput.HandlePointerExited();
    private void OnCanvasPointerWheelChanged(object sender, PointerRoutedEventArgs e) => _canvasInput.HandlePointerWheelChanged(e);

    // Keyboard shortcuts (shell bindings + active keymap preset forwarding)
    private void OnRootPreviewKeyDown(object sender, KeyRoutedEventArgs e)
    {
        if (_activeTextEditLayerId is not null
            || IsTextInputFocused()
            || HasOpenModalDialog()
            || HasOpenLightDismissPopup())
        {
            return;
        }

        if (e.Key == VirtualKey.Space)
        {
            _canvasInput.SpaceHeld = true;
            e.Handled = true;
            return;
        }

        bool ctrl = InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Control).HasFlag(Windows.UI.Core.CoreVirtualKeyStates.Down);
        bool shift = InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Shift).HasFlag(Windows.UI.Core.CoreVirtualKeyStates.Down);
        bool alt = InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Menu).HasFlag(Windows.UI.Core.CoreVirtualKeyStates.Down);

        if (e.Key == VirtualKey.Tab && !ctrl && !shift && !alt)
        {
            if (!e.KeyStatus.WasKeyDown)
            {
                ToggleFocusMode();
            }
            e.Handled = true;
            return;
        }

        if (e.Key == VirtualKey.Escape
            && !ctrl && !shift && !alt
            && !e.KeyStatus.WasKeyDown
            && _focusMode
            && _snapshot?.FreeTransformActive != true
            && _snapshot?.HasActiveVectorCurve != true
            && _snapshot?.HasSelection != true)
        {
            SetFocusMode(false);
            e.Handled = true;
        }
    }

    private void OnRootKeyDown(object sender, KeyRoutedEventArgs e)
    {
        if (IsTextInputFocused()) return;
        // Modal on-canvas text edit: never allow Delete/Backspace or single-letter shortcuts to hit layers/tools.
        if (_activeTextEditLayerId is not null)
        {
            if (e.Key == VirtualKey.Escape)
            {
                _session.CancelTextEdit();
                e.Handled = true;
            }
            return;
        }

        bool ctrl = InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Control).HasFlag(Windows.UI.Core.CoreVirtualKeyStates.Down);
        bool shift = InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Shift).HasFlag(Windows.UI.Core.CoreVirtualKeyStates.Down);
        bool alt = InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Menu).HasFlag(Windows.UI.Core.CoreVirtualKeyStates.Down);
        if (e.Key == VirtualKey.Space) { _canvasInput.SpaceHeld = true; e.Handled = true; return; }
        if (e.Key == VirtualKey.Enter)
        {
            if (_snapshot?.FreeTransformActive == true) { _session.CommitFreeTransform(); e.Handled = true; return; }
            if (_snapshot?.HasActiveVectorCurve == true) { _session.CommitActiveVectorCurve(); e.Handled = true; return; }
        }
        if (e.Key == VirtualKey.Escape)
        {
            if (_snapshot?.FreeTransformActive == true) { _session.CancelFreeTransform(); e.Handled = true; return; }
            if (_snapshot?.HasActiveVectorCurve == true) { _session.CancelActiveVectorCurve(); e.Handled = true; return; }
            if (_snapshot?.HasSelection == true) { _session.Deselect(); e.Handled = true; return; }
            if (_focusMode) { SetFocusMode(false); e.Handled = true; return; }
        }

        // Shell-owned save dialog binding
        if (ctrl && e.Key == VirtualKey.S)
        {
            _ = SaveProjectAsync(forceSaveAs: shift);
            e.Handled = true;
            return;
        }
        if (!ctrl && e.Key == VirtualKey.F5) { ToggleLeftDockOrExitFocus(); e.Handled = true; return; }
        if (!ctrl && e.Key == VirtualKey.F6) { ToggleRightDockOrExitFocus(); e.Handled = true; return; }

        // Forward to Rust keymap engine so SAI2 / Saier / CSP / Photoshop presets take effect.
        string? code = MapVirtualKeyToCode(e.Key);
        if (code is not null && _session.TriggerKeyChord(code, ctrl, shift, alt, (ulong)Environment.TickCount64))
        {
            e.Handled = true;
            return;
        }

        if (ctrl)
        {
            switch (e.Key)
            {
                case VirtualKey.Z: if (shift) _session.Redo(); else _session.Undo(); e.Handled = true; break;
                case VirtualKey.Y: _session.Redo(); e.Handled = true; break;
                case VirtualKey.T: _session.BeginFreeTransform(); e.Handled = true; break;
                case VirtualKey.A: _session.SelectAll(); e.Handled = true; break;
                case VirtualKey.D: _session.Deselect(); e.Handled = true; break;
                case VirtualKey.Number0: FitCanvasToSafeArea(); e.Handled = true; break;
                case VirtualKey.Number1: _session.ZoomActualPixels(); e.Handled = true; break;
            }
            return;
        }

        switch (e.Key)
        {
            case VirtualKey.Home: FitCanvasToSafeArea(); break;
            case VirtualKey.Delete:
            case VirtualKey.Back: _session.ClearActiveLayerOrSelection(); break;
            case (VirtualKey)219: _session.SetBrushRadius(Math.Max(0.5f, _currentBrushRadius - 1.5f)); break;
            case (VirtualKey)221: _session.SetBrushRadius(Math.Min(256f, _currentBrushRadius + 1.5f)); break;
        }
    }

    private void OnRootKeyUp(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key == VirtualKey.Space) _canvasInput.SpaceHeld = false;
        string? code = MapVirtualKeyToCode(e.Key);
        if (code is not null)
        {
            _session.KeyUpCode(code, (ulong)Environment.TickCount64);
        }
    }

    private static string? MapVirtualKeyToCode(VirtualKey key) => key switch
    {
        >= VirtualKey.A and <= VirtualKey.Z => ((char)('a' + (key - VirtualKey.A))).ToString(),
        >= VirtualKey.Number0 and <= VirtualKey.Number9 => ((char)('0' + (key - VirtualKey.Number0))).ToString(),
        (VirtualKey)219 => "bracket_left",
        (VirtualKey)221 => "bracket_right",
        VirtualKey.Delete => "delete",
        VirtualKey.Back => "backspace",
        VirtualKey.Home => "home",
        VirtualKey.Left => "left",
        VirtualKey.Right => "right",
        VirtualKey.Up => "up",
        VirtualKey.Down => "down",
        _ => null,
    };

    private void ToggleFocusMode() => SetFocusMode(!_focusMode);

    private void SetFocusMode(bool enabled)
    {
        _focusMode = enabled;
        QuickFocusButton.IsChecked = _focusMode;
        FocusModeMenuItem.IsChecked = _focusMode;
        TitleExitFocusButton.Visibility = _focusMode ? Visibility.Visible : Visibility.Collapsed;
        if (_focusMode)
        {
            ShowFocusModeToast();
        }
        else
        {
            HideFocusModeToast();
        }
        _lastLayoutSignature = "";
        _lastQuickLayoutSignature = "";
        if (_snapshot is not null)
        {
            SyncWorkspaceLayout(_snapshot.WorkspaceLayout);
        }
        FocusCanvasSink();
    }

    private void ShowFocusModeToast()
    {
        FocusModeToast.Visibility = Visibility.Visible;
        if (_focusToastTimer is null)
        {
            _focusToastTimer = DispatcherQueue.CreateTimer();
            _focusToastTimer.IsRepeating = false;
            _focusToastTimer.Interval = TimeSpan.FromSeconds(2.5);
            _focusToastTimer.Tick += (_, _) => HideFocusModeToast();
        }
        _focusToastTimer.Stop();
        _focusToastTimer.Start();
    }

    private void HideFocusModeToast()
    {
        _focusToastTimer?.Stop();
        FocusModeToast.Visibility = Visibility.Collapsed;
    }

    private void ToggleLeftDockOrExitFocus()
    {
        if (_focusMode)
        {
            SetFocusMode(false);
            if (_snapshot?.WorkspaceLayout.ShowLeftDock != true)
            {
                _session.ToggleLeftDock();
            }
            return;
        }
        _session.ToggleLeftDock();
    }

    private void ToggleRightDockOrExitFocus()
    {
        if (_focusMode)
        {
            SetFocusMode(false);
            if (_snapshot?.WorkspaceLayout.ShowRightDock != true)
            {
                _session.ToggleRightDock();
            }
            return;
        }
        _session.ToggleRightDock();
    }

    // Tool, color & brush handlers
    private void OnToolClick(object sender, RoutedEventArgs e)
    {
        if (sender is not ToggleButton btn || btn.Tag is not string tool) return;
        if (tool == "brush")
        {
            if (IsInlineBrushFamilyTool(_currentTool))
            {
                btn.IsChecked = true;
                return;
            }
            if (!string.IsNullOrEmpty(_lastInlineBrushCustomPresetId) &&
                _snapshot?.CustomPresets.Any(p => p.Id == _lastInlineBrushCustomPresetId) == true)
            {
                _session.SelectCustomBrushPreset(_lastInlineBrushCustomPresetId);
            }
            else
            {
                _session.SelectTool(_lastInlineBrushTool);
            }
            return;
        }
        if (tool == _currentTool)
        {
            btn.IsChecked = true;
            return;
        }
        _session.SelectTool(tool);
    }

    private void OnToolMenuClick(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement el && el.Tag is string tool) _session.SelectTool(tool);
    }

    private void OnBrushShelfTabClick(object sender, RoutedEventArgs e)
    {
        if (sender is not ToggleButton btn || btn.Tag is not string tab) return;
        _activeBrushShelfTab = tab;
        if (_snapshot is not null)
        {
            bool effectiveDark = _snapshot.ThemeMode == "system" ? !IsSystemLightTheme() : _snapshot.DarkTheme;
            RebuildBrushShelfTabs(ResolveBrushShelfTabs(_snapshot));
            _lastBrushShelfTabsSignature = "";
            _lastBrushShelfSignature = "";
            RebuildBrushShelf(_snapshot, effectiveDark);
        }
    }

    private async void OnOpenBrushMarketplaceClick(object sender, RoutedEventArgs e)
    {
        if (Content?.XamlRoot is not XamlRoot xamlRoot) return;
        bool isDark = RootGrid.ActualTheme == ElementTheme.Dark;
        await BrushMarketplaceDialog.ShowAsync(
            xamlRoot,
            _session,
            _snapshot,
            isDark,
            () => _activeBrushShelfTab = BrushCatalog.CustomTabKey);
    }

    private async void OnImportBrushFileClick(object sender, RoutedEventArgs e)
    {
        string? path = await FileDialogService.PickOpenFileAsync(this, ".saierbrush", ".saierbrushes", ".abr", ".ini", ".bmp", ".png");
        if (path is not null)
        {
            _activeBrushShelfTab = BrushCatalog.CustomTabKey;
            _session.ImportBrushPackageFromPath(path);
        }
    }

    private async void OnImportSai2FolderClick(object sender, RoutedEventArgs e)
    {
        string? dir = await FileDialogService.PickFolderAsync(this);
        if (dir is not null)
        {
            _activeBrushShelfTab = BrushCatalog.CustomTabKey;
            _session.ImportBrushPackageFromPath(dir);
        }
    }

    private async void OnExportBrushFileClick(object sender, RoutedEventArgs e)
    {
        string? path = await FileDialogService.PickSaveFileAsync(this, "brush", "Saier Brush Package", ".saierbrush");
        if (path is not null) _session.ExportBrushPackageToPath(path);
    }

    private void OnToggleCompactBrushClick(object sender, RoutedEventArgs e)
    {
        if (_snapshot is not null) _session.SetSai2CompactBrushPanel(!_snapshot.Sai2CompactBrushPanel);
    }

    private void OnToggleSizeMatrixClick(object sender, RoutedEventArgs e)
    {
        _useSizeMatrix = !_useSizeMatrix;
        UseSizeMatrixMenuItem.IsChecked = _useSizeMatrix;
        BrushSizeMatrixGrid.Visibility = _useSizeMatrix ? Visibility.Visible : Visibility.Collapsed;
        QuickBrushSizesGrid.Visibility = _useSizeMatrix ? Visibility.Collapsed : Visibility.Visible;
    }

    private void OnToggleStandaloneToolRailClick(object sender, RoutedEventArgs e)
    {
        bool current = _snapshot?.WorkspaceLayout.ShowToolStrip ?? false;
        _session.SetShowToolStrip(!current);
    }

    private void OnQuickStabilizerChanged(object sender, SelectionChangedEventArgs e)
    {
        if (!_initialized || _suppressUiEvents) return;
        if (QuickStabilizerCombo.SelectedItem is ComboBoxItem item && item.Tag is int lv)
        {
            _session.SetStabilizerLevel((byte)Math.Clamp(lv, 0, 22));
        }
    }

    private void OnSelectThemeModeClick(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement el && el.Tag is string mode)
        {
            _session.SetThemeMode(mode, IsSystemLightTheme());
        }
    }

    private void OnSelectIconStyleClick(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement el && el.Tag is string style)
        {
            SetFluentColoredIcons(string.Equals(style, "fluent_color", StringComparison.OrdinalIgnoreCase));
        }
    }

    private void SetFluentColoredIcons(bool enabled)
    {
        _fluentColoredIcons = enabled;
        _winUiPrefs.FluentColoredIcons = enabled;
        _winUiPrefs.Save();
        string themeMode = string.IsNullOrEmpty(_snapshot?.ThemeMode) ? "system" : _snapshot!.ThemeMode;
        bool effectiveDark = themeMode == "system" ? !IsSystemLightTheme() : _snapshot?.DarkTheme == true;
        ApplyAllIconStyles(effectiveDark, force: true);
    }

    private async void OnOpenOnboardingClick(object sender, RoutedEventArgs e)
    {
        if (_snapshot is not null && RootGrid.XamlRoot is not null)
        {
            await WorkspaceOnboardingDialog.ShowAsync(this, RootGrid.XamlRoot, _snapshot, _session, IsSystemLightTheme);
        }
    }

    private void OnClearCustomTextureClick(object sender, RoutedEventArgs e) => _session.SelectCustomBrushTexture(null);

    private void OnColorTabClick(object sender, RoutedEventArgs e)
    {
        if (sender is not ToggleButton btn || btn.Tag is not string tab) return;
        ColorTabWheel.IsChecked = tab == "wheel";
        ColorTabSliders.IsChecked = tab == "sliders";
        ColorTabSwatches.IsChecked = tab == "swatches";
        ColorWheelTabView.Visibility = tab == "wheel" ? Visibility.Visible : Visibility.Collapsed;
        ColorSlidersTabView.Visibility = tab == "sliders" ? Visibility.Visible : Visibility.Collapsed;
        ColorSwatchesTabView.Visibility = tab == "swatches" ? Visibility.Visible : Visibility.Collapsed;
    }

    private void OnCycleColorWheelStyleClick(object sender, RoutedEventArgs e)
    {
        string next = Sai2ColorWheel.NextStyle(_snapshot?.ColorWheelStyle ?? ColorWheel.WheelStyle);
        ColorWheel.WheelStyle = next;
        _session.SetColorWheelStyle(next);
    }

    private void OnWheelColorPicked(float r, float g, float b)
    {
        if (!_initialized || _suppressUiEvents) return;
        _session.SetColor(r, g, b);
    }

    private void OnWheelStyleRequested(string style) => _session.SetColorWheelStyle(style);

    private void OnHsvSliderChanged(object sender, RangeBaseValueChangedEventArgs e)
    {
        if (!_initialized || _suppressUiEvents) return;
        float h = (float)(SliderH.Value / 360.0);
        float s = (float)(SliderS.Value / 100.0);
        float v = (float)(SliderV.Value / 100.0);
        SliderHText.Text = $"{Math.Round(SliderH.Value)}°";
        SliderSText.Text = $"{Math.Round(SliderS.Value)}%";
        SliderVText.Text = $"{Math.Round(SliderV.Value)}%";
        var (r, g, b) = Sai2ColorWheel.HsvToRgb(h, s, v);
        _session.SetColor(r, g, b);
    }

    private void OnRgbSliderChanged(object sender, RangeBaseValueChangedEventArgs e)
    {
        if (!_initialized || _suppressUiEvents) return;
        SliderRText.Text = ((int)Math.Round(SliderR.Value)).ToString();
        SliderGText.Text = ((int)Math.Round(SliderG.Value)).ToString();
        SliderBText.Text = ((int)Math.Round(SliderB.Value)).ToString();
        _session.SetColor((float)(SliderR.Value / 255.0), (float)(SliderG.Value / 255.0), (float)(SliderB.Value / 255.0));
    }

    private void OnApplyHexFlyoutClick(object sender, RoutedEventArgs e) => ApplyHexString(HexFlyoutBox.Text);
    private void OnApplyHexTabClick(object sender, RoutedEventArgs e) => ApplyHexString(HexTabBox.Text);
    private void OnHexBoxKeyDown(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key == VirtualKey.Enter && sender is TextBox tb)
        {
            ApplyHexString(tb.Text);
            e.Handled = true;
        }
    }

    private void ApplyHexString(string? raw)
    {
        string s = (raw ?? "").Trim().TrimStart('#');
        if (s.Length == 3)
        {
            s = $"{s[0]}{s[0]}{s[1]}{s[1]}{s[2]}{s[2]}";
        }
        if (s.Length != 6 ||
            !byte.TryParse(s[..2], System.Globalization.NumberStyles.HexNumber, null, out byte r) ||
            !byte.TryParse(s[2..4], System.Globalization.NumberStyles.HexNumber, null, out byte g) ||
            !byte.TryParse(s[4..6], System.Globalization.NumberStyles.HexNumber, null, out byte b))
        {
            return;
        }
        _session.SetColor(r / 255f, g / 255f, b / 255f);
        HexTriggerButton.Flyout?.Hide();
    }

    private void OnSwapColorsClick(object sender, RoutedEventArgs e) => _session.SwapColors();
    private void OnTransparentColorClick(object sender, RoutedEventArgs e) => _session.ToggleTransparentColor();
    private void OnSaveSwatchClick(object sender, RoutedEventArgs e)
    {
        if (_snapshot is not null) _session.AddUserSwatch(_snapshot.Color);
    }

    private void OnSaveBrushPresetClick(object sender, RoutedEventArgs e)
    {
        if (_snapshot is not null)
        {
            var tabs = ResolveBrushShelfTabs(_snapshot);
            if (!BrushCatalog.IsBuiltinTabId(_activeBrushShelfTab) || !tabs.Any(t => t.Id == BrushCatalog.CustomTabKey))
            {
                var slots = ResolveSlotsForTab(_snapshot, _activeBrushShelfTab);
                int firstEmpty = slots.FindIndex(s => s is null);
                int targetSlot = firstEmpty >= 0 ? firstEmpty : slots.Count;
                _session.SaveCustomBrushPresetAtSlot(targetSlot, _activeBrushShelfTab);
                return;
            }
        }
        _activeBrushShelfTab = BrushCatalog.CustomTabKey;
        _session.SaveCustomBrushPreset();
    }
    private void OnResetBrushClick(object sender, RoutedEventArgs e) => _session.ResetActiveBrushToDefault();
    private void OnBrushSizeSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushRadius((float)(value * 0.5)); }
    private void OnLassoFillFeatherSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetLassoFillFeather((float)value); }
    private void OnBrushMinSizeSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushMinSize((float)(value / 100.0)); }
    private void OnBrushOpacitySliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushOpacity((float)(value / 100.0)); }
    private void OnBrushHardnessSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushHardness((float)(value / 100.0)); }
    private void OnStabilizerSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetStabilizerLevel((byte)Math.Round(value)); }
    private void OnPressureSizeClick(object sender, RoutedEventArgs e) { if (!_initialized || _suppressUiEvents) return; _session.SetPressureAffectsSize(PressureSizeToggle.IsChecked == true); }
    private void OnPressureOpacityClick(object sender, RoutedEventArgs e) { if (!_initialized || _suppressUiEvents) return; _session.SetPressureAffectsOpacity(PressureOpacityToggle.IsChecked == true); }
    private void OnBrushBlendingSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushBlending((float)(value / 100.0)); }
    private void OnBrushPigmentSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushPigmentMix((float)(value / 100.0)); }
    private void OnBrushWaterSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushWaterAmount((float)(value / 100.0)); }
    private void OnBrushWetEdgeSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetWatercolorWetEdge((float)(value / 100.0)); }
    private void OnBrushImpastoSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushImpastoDepth((float)(value / 100.0)); }
    private void OnKeepOpacityClick(object sender, RoutedEventArgs e) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushKeepOpacity(KeepOpacityToggle.IsChecked == true); }
    private void OnBrushRoundnessSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushRoundness((float)(value / 100.0)); }
    private void OnBrushScatterSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushScatter((float)(value / 100.0)); }
    private void OnBrushSizeJitterSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushSizeJitter((float)(value / 100.0)); }
    private void OnBrushTextureStrengthSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushTextureStrength((float)(value / 100.0)); }
    private void OnBrushTextureChanged(object sender, SelectionChangedEventArgs e)
    {
        if (!_initialized || _suppressUiEvents) return;
        if (BrushTextureCombo.SelectedItem is ComboBoxItem item && item.Tag is string tex) _session.SetBrushTexture(tex);
    }

    // Tool context, SAI2 color mix space, impasto lighting, advanced dynamics & dual brush
    private void OnFillToleranceSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetFillTolerance((float)(value / 100.0)); }
    private void OnFillCloseGapSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetFillCloseGap((uint)Math.Max(0, Math.Round(value))); }
    private void OnFillExpandSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetFillExpand((int)Math.Round(value)); }
    private void OnFillSampleModeChanged(object sender, SelectionChangedEventArgs e) { if (!_initialized || _suppressUiEvents) return; if (FillSampleModeCombo.SelectedItem is ComboBoxItem item && item.Tag is string m) _session.SetFillSampleMode(m); }
    private void OnWandToleranceSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetWandTolerance((float)(value / 100.0)); }
    private void OnWandCloseGapSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetWandCloseGap((uint)Math.Max(0, Math.Round(value))); }
    private void OnWandContiguousClick(object sender, RoutedEventArgs e) { if (!_initialized || _suppressUiEvents) return; _session.SetWandContiguous(WandContiguousToggle.IsChecked == true); }
    private void OnWandSampleModeChanged(object sender, SelectionChangedEventArgs e) { if (!_initialized || _suppressUiEvents) return; if (WandSampleModeCombo.SelectedItem is ComboBoxItem item && item.Tag is string m) _session.SetWandSampleMode(m); }
    private void OnLiquifyModeChanged(object sender, SelectionChangedEventArgs e) { if (!_initialized || _suppressUiEvents) return; if (LiquifyModeCombo.SelectedItem is ComboBoxItem item && item.Tag is string m) _session.SetLiquifyMode(m); }
    private void OnLiquifyStrengthSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetLiquifyStrength((float)(value / 100.0)); }
    private void OnGradientRadialClick(object sender, RoutedEventArgs e) { if (!_initialized || _suppressUiEvents) return; _session.SetGradientRadial(GradientRadialToggle.IsChecked == true); }
    private void OnGradientToTransparentClick(object sender, RoutedEventArgs e) { if (!_initialized || _suppressUiEvents) return; _session.SetGradientToTransparent(GradientToTransparentToggle.IsChecked == true); }
    private void OnColorMixSpaceChanged(object sender, SelectionChangedEventArgs e) { if (!_initialized || _suppressUiEvents) return; if (ColorMixSpaceCombo.SelectedItem is ComboBoxItem item && item.Tag is string s) _session.SetBrushColorMixSpace(s); }
    private void OnBrushImpastoGlossSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushImpastoGloss((float)(value / 100.0)); }
    private void OnImpastoLightingChanged(object sender, RoutedEventArgs e) => PushImpastoLighting();
    private void OnImpastoLightingSliderChanged(double value) => PushImpastoLighting();
    private void PushImpastoLighting()
    {
        if (!_initialized || _suppressUiEvents) return;
        _session.SetImpastoLighting(
            ImpastoLightingToggle.IsChecked == true,
            (float)ImpastoAzimuthSlider.Value,
            (float)ImpastoElevationSlider.Value,
            (float)(ImpastoStrengthSlider.Value / 100.0),
            (float)(ImpastoSpecularSlider.Value / 100.0));
    }
    private void OnBrushMinDensitySliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushMinDensity((float)(value / 100.0)); }
    private void OnBrushRotationSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushRotation((float)(value * Math.PI / 180.0)); }
    private void OnBrushAngleFollowClick(object sender, RoutedEventArgs e) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushAngleFollow(BrushAngleFollowToggle.IsChecked == true); }
    private void OnBrushAngleJitterSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushAngleJitter((float)(value / 100.0)); }
    private void OnBrushHueJitterSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushHueJitter((float)(value / 100.0)); }
    private void OnBrushSatJitterSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushSaturationJitter((float)(value / 100.0)); }
    private void OnBrushLightJitterSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushLightnessJitter((float)(value / 100.0)); }
    private void OnBrushFgBgJitterSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushFgBgJitter((float)(value / 100.0)); }
    private void OnBrushColorPressureShiftSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushColorPressureShift((float)(value / 100.0)); }
    private void OnBrushColorVelocityShiftSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushColorVelocityShift((float)(value / 100.0)); }
    private void OnBrushTiltSizeSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushTiltSize((float)(value / 100.0)); }
    private void OnBrushTiltRoundnessSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushTiltRoundness((float)(value / 100.0)); }
    private void OnBrushTiltAngleSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushTiltAngleFollow((float)(value / 100.0)); }
    private void OnBrushTiltScatterSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushTiltScatter((float)(value / 100.0)); }
    private void OnBrushTiltTexDensitySliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushTiltTextureDensity((float)(value / 100.0)); }
    private void OnDualTipChanged(object sender, SelectionChangedEventArgs e)
    {
        if (!_initialized || _suppressUiEvents) return;
        if (DualTipCombo.SelectedItem is ComboBoxItem item && item.Tag is string id)
        {
            _session.SetBrushDualTipId(string.IsNullOrEmpty(id) ? null : id);
        }
    }
    private void OnDualTipBlendChanged(object sender, SelectionChangedEventArgs e) { if (!_initialized || _suppressUiEvents) return; if (DualTipBlendCombo.SelectedItem is ComboBoxItem item && item.Tag is string b) _session.SetBrushDualTipBlend(b); }
    private void OnDualTipScaleSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushDualTipScale((float)(value / 100.0)); }
    private void OnDualTipScatterSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushDualTipScatter((float)(value / 100.0)); }
    private void OnDualTipRotationSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushDualTipRotation((float)(value * Math.PI / 180.0)); }
    private void OnDualTipStrengthSliderChanged(double value) { if (!_initialized || _suppressUiEvents) return; _session.SetBrushDualTipStrength((float)(value / 100.0)); }

    // On-Canvas Inline IME Text Editing
    private void OnCanvasImeCompositionStarted(TextBox sender, TextCompositionStartedEventArgs args) => _imeComposing = true;
    private void OnCanvasImeCompositionChanged(TextBox sender, TextCompositionChangedEventArgs args)
    {
        if (_activeTextEditLayerId is null) return;
        _imeComposing = true;
        _session.TextEditPreedit(sender.Text, args.StartIndex, args.Length);
    }
    private void OnCanvasImeCompositionEnded(TextBox sender, TextCompositionEndedEventArgs args)
    {
        if (_activeTextEditLayerId is null) return;
        _imeComposing = false;
        string committed = sender.Text;
        _session.TextEditPreedit("", 0, 0);
        if (!string.IsNullOrEmpty(committed))
        {
            _session.TextEditInsert(committed);
        }
        sender.Text = "";
    }
    private void OnCanvasImeTextChanging(TextBox sender, TextBoxTextChangingEventArgs args)
    {
        if (_activeTextEditLayerId is null || _imeComposing || string.IsNullOrEmpty(sender.Text)) return;
        string text = sender.Text;
        sender.Text = "";
        _session.TextEditInsert(text);
    }
    private void OnCanvasImePreviewKeyDown(object sender, KeyRoutedEventArgs e)
    {
        if (_activeTextEditLayerId is null || _imeComposing) return;
        bool shift = InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Shift).HasFlag(Windows.UI.Core.CoreVirtualKeyStates.Down);
        bool ctrl = InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Control).HasFlag(Windows.UI.Core.CoreVirtualKeyStates.Down);
        if (ctrl && e.Key == VirtualKey.Enter) { _session.CommitTextEdit(); e.Handled = true; return; }
        if (ctrl && e.Key == VirtualKey.A) { _session.TextEditKey("select_all"); e.Handled = true; return; }
        if (ctrl && e.Key == VirtualKey.Z) { if (shift) _session.Redo(); else _session.Undo(); e.Handled = true; return; }
        if (ctrl && e.Key == VirtualKey.Y) { _session.Redo(); e.Handled = true; return; }
        string? keyName = e.Key switch
        {
            VirtualKey.Back => "backspace",
            VirtualKey.Delete => "delete",
            VirtualKey.Enter => "enter",
            VirtualKey.Left => "left",
            VirtualKey.Right => "right",
            VirtualKey.Up => "up",
            VirtualKey.Down => "down",
            VirtualKey.Home => "home",
            VirtualKey.End => "end",
            _ => null,
        };
        if (keyName is not null)
        {
            _session.TextEditKey(keyName, shift);
            e.Handled = true;
        }
        else if (e.Key == VirtualKey.Escape)
        {
            _session.CancelTextEdit();
            e.Handled = true;
        }
    }
    private void RestoreImeFocusIfEditing()
    {
        if (_activeTextEditLayerId is not null)
        {
            DispatcherQueue.TryEnqueue(() =>
            {
                if (_activeTextEditLayerId is not null)
                {
                    CanvasImeInputBox.Focus(FocusState.Programmatic);
                }
            });
        }
    }
    private void OnTextEditFontChanged(object sender, SelectionChangedEventArgs e)
    {
        if (!_initialized || _suppressUiEvents || _activeTextEditLayerId is null) return;
        if (TextFontFamilyCombo.SelectedItem is string f) _session.UpdateActiveTextEditSpec(fontFamily: f);
        RestoreImeFocusIfEditing();
    }
    private void OnTextEditFontSizeChanged(double value)
    {
        if (!_initialized || _suppressUiEvents || _activeTextEditLayerId is null) return;
        _session.UpdateActiveTextEditSpec(fontSize: (float)value);
        RestoreImeFocusIfEditing();
    }
    private void OnTextEditStyleToggled(object sender, RoutedEventArgs e)
    {
        if (!_initialized || _suppressUiEvents || _activeTextEditLayerId is null) return;
        _session.UpdateActiveTextEditSpec(
            fontWeight: TextBoldToggle.IsChecked == true ? (ushort)700 : (ushort)400,
            italic: TextItalicToggle.IsChecked == true,
            vertical: TextVerticalToggle.IsChecked == true);
        RestoreImeFocusIfEditing();
    }
    private void OnTextEditOutlineChanged(double value)
    {
        if (!_initialized || _suppressUiEvents || _activeTextEditLayerId is null) return;
        _session.UpdateActiveTextEditSpec(outlineWidth: (float)value);
        RestoreImeFocusIfEditing();
    }
    private void OnTextEditCommitClick(object sender, RoutedEventArgs e) => _session.CommitTextEdit();
    private void OnTextEditCancelClick(object sender, RoutedEventArgs e) => _session.CancelTextEdit();
    private void OnTransformModeChanged(object sender, SelectionChangedEventArgs e)
    {
        if (!_initialized || _suppressUiEvents) return;
        if (TransformModeCombo.SelectedItem is ComboBoxItem item && item.Tag is string m) _session.SetTransformMode(m);
    }
    private void OnAddRulerLayerClick(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement el && el.Tag is string kind) _session.AddRulerLayer(kind);
    }

    // Workspace layout menu handlers
    private void OnTogglePanelHiddenClick(object sender, RoutedEventArgs e)
    {
        if (sender is ToggleMenuFlyoutItem item && item.Tag is string panelId)
        {
            if (_focusMode && item.IsChecked)
            {
                SetFocusMode(false);
            }
            _session.SetPanelHidden(panelId, !item.IsChecked);
        }
    }
    private void OnToggleLeftDockClick(object sender, RoutedEventArgs e) => ToggleLeftDockOrExitFocus();
    private void OnToggleRightDockClick(object sender, RoutedEventArgs e) => ToggleRightDockOrExitFocus();
    private void OnWorkspacePresetClick(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement el && el.Tag is string preset)
        {
            if (_focusMode)
            {
                SetFocusMode(false);
            }
            _lastLayoutSignature = "";
            _session.SetWorkspacePreset(preset);
        }
    }
    private async void OnSaveCustomWorkspaceClick(object sender, RoutedEventArgs e)
    {
        string defaultName = !string.IsNullOrWhiteSpace(_snapshot?.WorkspaceLayout.ActiveCustomWorkspace)
            ? _snapshot.WorkspaceLayout.ActiveCustomWorkspace
            : "我的绘画布局";
        string? name = await TextInputDialog.ShowTextAsync(RootGrid.XamlRoot, "保存自定义布局", "输入布局名称…", defaultName, "保存");
        if (!string.IsNullOrWhiteSpace(name))
        {
            _session.SaveCustomWorkspace(name.Trim());
        }
    }
    private void OnDeleteCustomWorkspaceClick(object sender, RoutedEventArgs e)
    {
        if (_snapshot?.WorkspaceLayout.ActiveCustomWorkspace is { Length: > 0 } name)
        {
            _session.DeleteCustomWorkspace(name);
        }
    }
    private void OnResetWorkspaceLayoutClick(object sender, RoutedEventArgs e)
    {
        if (_focusMode)
        {
            SetFocusMode(false);
        }
        _winUiPrefs.DockedPanelHeights.Clear();
        _winUiPrefs.Save();
        _lastLayoutSignature = "";
        _session.ResetWorkspaceLayout();
    }

    // Layers
    private void OnAddLayerClick(object sender, RoutedEventArgs e) => _session.AddRasterLayer();
    private void OnAddVectorLayerClick(object sender, RoutedEventArgs e) => _session.AddVectorLayer();
    private void OnAddGroupLayerClick(object sender, RoutedEventArgs e) => _session.AddGroupLayer();
    private void OnAddAdjustmentLayerClick(object sender, RoutedEventArgs e) { if (sender is FrameworkElement el && el.Tag is string k) _session.AddAdjustmentLayer(k); }
    private async void OnAddTextLayerClick(object sender, RoutedEventArgs e)
    {
        string? text = await TextInputDialog.ShowTextAsync(RootGrid.XamlRoot, "新建文字图层", "输入文字内容…", "文字");
        if (text is not null) _session.AddTextLayer(text);
    }
    private void OnDeleteLayerClick(object sender, RoutedEventArgs e) { if (_snapshot?.ActiveLayerId is ulong id) _session.DeleteLayer(id); }
    private void OnDuplicateLayerClick(object sender, RoutedEventArgs e) { if (_snapshot?.ActiveLayerId is ulong id) _session.DuplicateLayer(id); }
    private void OnMoveLayerUpClick(object sender, RoutedEventArgs e) { if (_snapshot?.ActiveLayerId is ulong id) _session.MoveLayerUp(id); }
    private void OnMoveLayerDownClick(object sender, RoutedEventArgs e) { if (_snapshot?.ActiveLayerId is ulong id) _session.MoveLayerDown(id); }
    private void OnMergeDownClick(object sender, RoutedEventArgs e) { if (_snapshot?.ActiveLayerId is ulong id) _session.MergeLayerDown(id); }
    private async void OnRenameLayerClick(object sender, RoutedEventArgs e)
    {
        if (_snapshot?.ActiveLayerId is not ulong id) return;
        string? cur = _snapshot.Layers.FirstOrDefault(l => l.Id == id)?.Name ?? "";
        string? next = await TextInputDialog.ShowTextAsync(RootGrid.XamlRoot, "重命名图层", "图层名称", cur);
        if (next is not null) _session.RenameLayer(id, next);
    }
    private void OnToggleMaskPresenceClick(object sender, RoutedEventArgs e)
    {
        if (_snapshot?.ActiveLayerId is not ulong id) return;
        var active = _snapshot.Layers.FirstOrDefault(l => l.Id == id);
        if (active?.HasMask == true) _session.DeleteLayerMask(id); else _session.AddLayerMask(id);
    }
    private void OnClearLayerClick(object sender, RoutedEventArgs e)
    {
        if (_snapshot?.ActiveLayerId is ulong id) _session.ClearLayer(id);
    }
    private void OnLayerSelectionChanged(object sender, SelectionChangedEventArgs e) { if (!_initialized || _suppressUiEvents || LayerListView.SelectedItem is not LayerRowViewModel row) return; _session.SelectLayer(row.Id); }
    private void OnLayerVisibleToggle(object sender, RoutedEventArgs e)
    {
        if (!_initialized || _suppressUiEvents || sender is not Button btn || btn.Tag is not ulong id) return;
        var row = _layerRows.FirstOrDefault(r => r.Id == id);
        if (row is not null) _session.SetLayerVisible(id, !row.Visible);
    }
    private void OnLayerTargetToggle(object sender, RoutedEventArgs e)
    {
        if (!_initialized || _suppressUiEvents || sender is not Button btn || btn.Tag is not ulong id) return;
        var row = _layerRows.FirstOrDefault(r => r.Id == id);
        if (row is null) return;
        if (row.Locked) _session.SetLayerLocked(id, false);
        else _session.SelectLayerMulti(id, additive: true, range: false);
    }
    private void OnLayerGroupCollapseToggle(object sender, RoutedEventArgs e)
    {
        if (!_initialized || _suppressUiEvents || sender is not Button btn || btn.Tag is not ulong id) return;
        _session.ToggleGroupCollapsed(id);
    }
    private void OnLayerOpacitySliderChanged(double value) { if (!_initialized || _suppressUiEvents || _snapshot?.ActiveLayerId is not ulong id) return; _session.SetLayerOpacity(id, (float)(value / 100.0)); }
    private void OnLayerBlendChanged(object sender, SelectionChangedEventArgs e) { if (!_initialized || _suppressUiEvents || _snapshot?.ActiveLayerId is not ulong id) return; if (LayerBlendCombo.SelectedItem is ComboBoxItem item && item.Tag is string m) _session.SetLayerBlendMode(id, m); }
    private void OnToggleLockAlphaClick(object sender, RoutedEventArgs e) { if (!_initialized || _suppressUiEvents || _snapshot?.ActiveLayerId is not ulong id) return; _session.SetLayerLockAlpha(id, LockAlphaButton.IsChecked == true); }
    private void OnToggleClippingClick(object sender, RoutedEventArgs e) { if (!_initialized || _suppressUiEvents || _snapshot?.ActiveLayerId is not ulong id) return; _session.SetLayerClipping(id, ClippingButton.IsChecked == true); }
    private void OnToggleLayerLockedClick(object sender, RoutedEventArgs e) { if (!_initialized || _suppressUiEvents || _snapshot?.ActiveLayerId is not ulong id) return; _session.SetLayerLocked(id, LayerLockedButton.IsChecked == true); }
    private void OnToggleSelectionSourceClick(object sender, RoutedEventArgs e) { if (!_initialized || _suppressUiEvents || _snapshot?.ActiveLayerId is not ulong id) return; _session.SetLayerSelectionSource(id, SelectionSourceButton.IsChecked == true); }

    private bool IsLayerDescendantOf(ulong candidateId, ulong ancestorId)
    {
        ulong? current = candidateId;
        for (int guard = 0; guard < 64 && current is ulong id; guard++)
        {
            if (id == ancestorId) return true;
            LayerRowViewModel? row = _layerRows.FirstOrDefault(r => r.Id == id);
            if (row is null) break;
            current = row.ParentId;
        }
        return false;
    }

    private void SetLayerDropIndicator(int rowIndex, LayerDropIndicator indicator)
    {
        if (_layerDropIndicatorRowIndex == rowIndex && _layerDropIndicator == indicator) return;
        if (_layerDropIndicatorRowIndex >= 0 && _layerDropIndicatorRowIndex < _layerRows.Count && _layerDropIndicatorRowIndex != rowIndex)
        {
            _layerRows[_layerDropIndicatorRowIndex].DropIndicator = LayerDropIndicator.None;
        }
        _layerDropIndicatorRowIndex = rowIndex;
        _layerDropIndicator = indicator;
        if (rowIndex >= 0 && rowIndex < _layerRows.Count)
        {
            _layerRows[rowIndex].DropIndicator = indicator;
        }
    }

    private void ClearLayerDropIndicator()
    {
        if (_layerDropIndicatorRowIndex >= 0 && _layerDropIndicatorRowIndex < _layerRows.Count)
        {
            _layerRows[_layerDropIndicatorRowIndex].DropIndicator = LayerDropIndicator.None;
        }
        _layerDropIndicatorRowIndex = -1;
        _layerDropIndicator = LayerDropIndicator.None;
    }

    private bool TryResolveLayerDropTarget(
        DragEventArgs e,
        ulong draggedId,
        out int indicatorRowIdx,
        out ulong actionTargetId,
        out LayerDropIndicator mode,
        out string caption)
    {
        indicatorRowIdx = -1;
        actionTargetId = 0;
        mode = LayerDropIndicator.None;
        caption = "";

        if (_layerRows.Count == 0) return false;

        Point listPos = e.GetPosition(LayerListView);
        int hitIdx = -1;
        double hitFraction = 0.5;
        int firstRealized = -1;
        double firstTop = double.MaxValue;
        int lastRealized = -1;
        double lastBottom = double.MinValue;

        for (int i = 0; i < _layerRows.Count; i++)
        {
            if (LayerListView.ContainerFromIndex(i) is not ListViewItem container) continue;
            double height = container.ActualHeight;
            if (height <= 0) continue;

            Point topLeft = container.TransformToVisual(LayerListView).TransformPoint(new Point(0, 0));
            double top = topLeft.Y;
            double bottom = top + height;
            if (top < firstTop) { firstTop = top; firstRealized = i; }
            if (bottom > lastBottom) { lastBottom = bottom; lastRealized = i; }

            Point posInItem = e.GetPosition(container);
            if (posInItem.Y >= 0 && posInItem.Y <= height)
            {
                hitIdx = i;
                hitFraction = Math.Clamp(posInItem.Y / height, 0.0, 1.0);
                break;
            }
        }

        if (hitIdx >= 0)
        {
            LayerRowViewModel target = _layerRows[hitIdx];
            if (target.Id == draggedId || IsLayerDescendantOf(target.Id, draggedId))
            {
                return false;
            }
            indicatorRowIdx = hitIdx;
            actionTargetId = target.Id;
            if (target.IsGroup)
            {
                bool hasVisibleChildBelow = hitIdx + 1 < _layerRows.Count && _layerRows[hitIdx + 1].ParentId == target.Id;
                if (hitFraction < 0.25)
                {
                    mode = LayerDropIndicator.Above;
                    caption = $"移到「{target.Name}」上方";
                }
                else if (hasVisibleChildBelow || hitFraction <= 0.75)
                {
                    mode = LayerDropIndicator.IntoGroup;
                    caption = $"移入图层组「{target.Name}」";
                }
                else
                {
                    mode = LayerDropIndicator.Below;
                    caption = $"移到「{target.Name}」下方";
                }
            }
            else
            {
                if (hitFraction < 0.5)
                {
                    mode = LayerDropIndicator.Above;
                    caption = "移动到上方";
                }
                else
                {
                    mode = LayerDropIndicator.Below;
                    caption = "移动到下方";
                }
            }
            return true;
        }

        if (firstRealized >= 0 && listPos.Y < firstTop)
        {
            LayerRowViewModel firstRow = _layerRows[firstRealized];
            if (firstRow.Id == draggedId || IsLayerDescendantOf(firstRow.Id, draggedId)) return false;
            indicatorRowIdx = firstRealized;
            actionTargetId = firstRow.Id;
            mode = LayerDropIndicator.Above;
            caption = "移动到最顶层";
            return true;
        }

        if (lastRealized >= 0 && listPos.Y > lastBottom)
        {
            LayerRowViewModel lastRow = _layerRows[lastRealized];
            if (lastRow.Depth > 0)
            {
                LayerRowViewModel? lastRoot = _layerRows.LastOrDefault(r => r.Depth == 0);
                if (lastRoot is null || lastRoot.Id == draggedId || IsLayerDescendantOf(lastRoot.Id, draggedId)) return false;
                indicatorRowIdx = lastRealized;
                actionTargetId = lastRoot.Id;
                mode = LayerDropIndicator.BelowRoot;
                caption = "移出图层组并放到最底层";
                return true;
            }
            if (lastRow.Id == draggedId || IsLayerDescendantOf(lastRow.Id, draggedId)) return false;
            indicatorRowIdx = lastRealized;
            actionTargetId = lastRow.Id;
            mode = LayerDropIndicator.Below;
            caption = "移动到最底层";
            return true;
        }

        return false;
    }

    private void OnLayerDragItemsStarting(object sender, DragItemsStartingEventArgs e)
    {
        if (e.Items.FirstOrDefault() is LayerRowViewModel row)
        {
            _isDraggingLayer = true;
            _draggedLayerId = row.Id;
            _layerDropTargetId = null;
            ClearLayerDropIndicator();
            e.Data.RequestedOperation = DataPackageOperation.Move;
            e.Data.SetText($"saier-layer:{row.Id}");
        }
    }

    private void OnLayerListDragOver(object sender, DragEventArgs e)
    {
        if (_draggedLayerId is ulong draggedId &&
            TryResolveLayerDropTarget(e, draggedId, out int indicatorRowIdx, out ulong actionTargetId, out LayerDropIndicator mode, out string caption))
        {
            e.AcceptedOperation = DataPackageOperation.Move;
            if (e.DragUIOverride is { } uiOverride)
            {
                uiOverride.IsCaptionVisible = true;
                uiOverride.IsGlyphVisible = false;
                uiOverride.IsContentVisible = true;
                uiOverride.Caption = caption;
            }
            _layerDropTargetId = actionTargetId;
            SetLayerDropIndicator(indicatorRowIdx, mode);
            e.Handled = true;
        }
        else
        {
            e.AcceptedOperation = DataPackageOperation.None;
            _layerDropTargetId = null;
            ClearLayerDropIndicator();
        }
    }

    private void OnLayerListDragLeave(object sender, DragEventArgs e)
    {
        _layerDropTargetId = null;
        ClearLayerDropIndicator();
    }

    private void OnLayerListDrop(object sender, DragEventArgs e)
    {
        ulong? maybeDraggedId = _draggedLayerId;
        ulong? targetId = null;
        LayerDropIndicator mode = LayerDropIndicator.None;

        if (maybeDraggedId is ulong draggedId)
        {
            if (TryResolveLayerDropTarget(e, draggedId, out _, out ulong resolvedTargetId, out LayerDropIndicator resolvedMode, out _))
            {
                targetId = resolvedTargetId;
                mode = resolvedMode;
            }
            else if (_layerDropTargetId is ulong cachedTargetId && _layerDropIndicator != LayerDropIndicator.None)
            {
                targetId = cachedTargetId;
                mode = _layerDropIndicator;
            }
        }

        ClearLayerDropIndicator();
        _layerDropTargetId = null;
        _draggedLayerId = null;
        _isDraggingLayer = false;

        if (maybeDraggedId is ulong dId && targetId is ulong tId && mode != LayerDropIndicator.None)
        {
            switch (mode)
            {
                case LayerDropIndicator.IntoGroup:
                    _session.MoveLayerIntoGroup(dId, tId);
                    break;
                case LayerDropIndicator.Above:
                    _session.ReorderLayer(dId, tId, placeAbove: true);
                    break;
                case LayerDropIndicator.Below:
                case LayerDropIndicator.BelowRoot:
                    _session.ReorderLayer(dId, tId, placeAbove: false);
                    break;
            }
            e.Handled = true;
        }
        else if (_snapshot is not null)
        {
            SyncLayers(_snapshot);
        }
    }

    private void OnLayerDragItemsCompleted(ListViewBase sender, DragItemsCompletedEventArgs args)
    {
        ClearLayerDropIndicator();
        _layerDropTargetId = null;
        _draggedLayerId = null;
        _isDraggingLayer = false;
        if (_snapshot is not null) SyncLayers(_snapshot);
    }

    private void OnLayerListDoubleTapped(object sender, DoubleTappedRoutedEventArgs e)
    {
        if (e.OriginalSource is FrameworkElement src && src.DataContext is LayerRowViewModel row && row.KindId == "text")
        {
            _session.BeginTextEdit(row.Id);
            e.Handled = true;
        }
    }

    private void OnLayerListRightTapped(object sender, RightTappedRoutedEventArgs e)
    {
        if (e.OriginalSource is not FrameworkElement src || src.DataContext is not LayerRowViewModel row) return;
        _session.SelectLayer(row.Id);
        var menu = new MenuFlyout();

        var rename = new MenuFlyoutItem { Text = "重命名图层…" };
        rename.Click += async (_, _) =>
        {
            string? next = await TextInputDialog.ShowTextAsync(RootGrid.XamlRoot, "重命名图层", "图层名称", row.Name);
            if (!string.IsNullOrWhiteSpace(next)) _session.RenameLayer(row.Id, next.Trim());
        };
        var dup = new MenuFlyoutItem { Text = "复制图层" };
        dup.Click += (_, _) => _session.DuplicateLayer(row.Id);
        var mergeDown = new MenuFlyoutItem { Text = "向下合并" };
        mergeDown.Click += (_, _) => _session.MergeLayerDown(row.Id);
        var clear = new MenuFlyoutItem { Text = "清空图层" };
        clear.Click += (_, _) => _session.ClearLayer(row.Id);
        var selAlpha = new MenuFlyoutItem { Text = "按不透明度创建选区" };
        selAlpha.Click += (_, _) => _session.SelectLayerOpacity(row.Id);
        var toggleMask = new MenuFlyoutItem { Text = row.HasMask ? "移除蒙版" : "添加蒙版" };
        toggleMask.Click += (_, _) => { if (row.HasMask) _session.DeleteLayerMask(row.Id); else _session.AddLayerMask(row.Id); };
        var editMask = new MenuFlyoutItem { Text = "切换蒙版编辑", IsEnabled = row.HasMask };
        editMask.Click += (_, _) => _session.ToggleEditLayerMask(row.Id);
        var del = new MenuFlyoutItem { Text = "删除图层" };
        del.Click += (_, _) => _session.DeleteLayer(row.Id);

        menu.Items.Add(rename);
        menu.Items.Add(dup);
        menu.Items.Add(mergeDown);
        menu.Items.Add(clear);
        menu.Items.Add(new MenuFlyoutSeparator());
        menu.Items.Add(selAlpha);
        menu.Items.Add(toggleMask);
        menu.Items.Add(editMask);
        bool addedGroupMenu = false;
        if (row.Depth > 0)
        {
            var unnest = new MenuFlyoutItem { Text = "移出图层组" };
            unnest.Click += (_, _) => _session.MoveLayerOutOfGroup(row.Id);
            menu.Items.Add(new MenuFlyoutSeparator());
            menu.Items.Add(unnest);
            addedGroupMenu = true;
        }
        var eligibleGroups = _layerRows
            .Where(g => g.IsGroup && g.Id != row.Id && row.ParentId != g.Id && !IsLayerDescendantOf(g.Id, row.Id))
            .ToList();
        if (eligibleGroups.Count == 1)
        {
            var grp = eligibleGroups[0];
            if (!addedGroupMenu) menu.Items.Add(new MenuFlyoutSeparator());
            var nest = new MenuFlyoutItem { Text = $"移入图层组「{grp.Name}」" };
            nest.Click += (_, _) => _session.MoveLayerIntoGroup(row.Id, grp.Id);
            menu.Items.Add(nest);
        }
        else if (eligibleGroups.Count > 1)
        {
            if (!addedGroupMenu) menu.Items.Add(new MenuFlyoutSeparator());
            var nestSub = new MenuFlyoutSubItem { Text = "移入图层组" };
            foreach (var grp in eligibleGroups)
            {
                ulong targetGrpId = grp.Id;
                var grpItem = new MenuFlyoutItem { Text = grp.Name };
                grpItem.Click += (_, _) => _session.MoveLayerIntoGroup(row.Id, targetGrpId);
                nestSub.Items.Add(grpItem);
            }
            menu.Items.Add(nestSub);
        }
        if (row.KindId == "vector")
        {
            var rast = new MenuFlyoutItem { Text = "栅格化矢量图层" };
            rast.Click += (_, _) => _session.RasterizeVectorLayer(row.Id);
            menu.Items.Add(rast);
        }
        else if (row.KindId == "text")
        {
            var editCanvas = new MenuFlyoutItem { Text = "画布内编辑文字" };
            editCanvas.Click += (_, _) => _session.BeginTextEdit(row.Id);
            menu.Items.Add(editCanvas);
            var rast = new MenuFlyoutItem { Text = "栅格化文字图层" };
            rast.Click += (_, _) => _session.RasterizeTextLayer(row.Id);
            menu.Items.Add(rast);
        }
        else if (row.KindId == "ruler")
        {
            var focusRuler = new MenuFlyoutItem { Text = "聚焦编辑此尺子" };
            focusRuler.Click += (_, _) => _session.FocusRulerLayer(row.Id);
            menu.Items.Add(focusRuler);
        }
        menu.Items.Add(new MenuFlyoutSeparator());
        menu.Items.Add(del);
        menu.ShowAt(LayerListView, e.GetPosition(LayerListView));
        e.Handled = true;
    }

    // Menu actions: Edit, Image, Selection, Filters, View, Window
    private void OnUndoClick(object sender, RoutedEventArgs e) => _session.Undo();
    private void OnRedoClick(object sender, RoutedEventArgs e) => _session.Redo();
    private void OnCutClick(object sender, RoutedEventArgs e) => _session.CutSelection();
    private void OnCopyClick(object sender, RoutedEventArgs e) => _session.CopySelection();
    private void OnPasteClick(object sender, RoutedEventArgs e) => _session.PasteClipboard();
    private void OnClearActiveClick(object sender, RoutedEventArgs e) => _session.ClearActiveLayerOrSelection();
    private void OnBeginTransformClick(object sender, RoutedEventArgs e) => _session.BeginFreeTransform();
    private void OnTransformFlipHClick(object sender, RoutedEventArgs e) => _session.FlipTransformHorizontal();
    private void OnTransformFlipVClick(object sender, RoutedEventArgs e) => _session.FlipTransformVertical();
    private void OnTransformRotate90Click(object sender, RoutedEventArgs e) => _session.TransformRotateByDeg(90f);
    private void OnTransformCommitClick(object sender, RoutedEventArgs e) => _session.CommitFreeTransform();
    private void OnTransformCancelClick(object sender, RoutedEventArgs e) => _session.CancelFreeTransform();
    private async void OnAiCleanupPromptClick(object sender, RoutedEventArgs e)
    {
        string? prompt = await TextInputDialog.ShowTextAsync(RootGrid.XamlRoot, "AI 线稿清理", "输入清理指令…", "清理并统一干净线稿", "开始");
        if (prompt is not null) _session.StartAiLineartCleanup(prompt);
    }
    private void OnVectorizeLayerClick(object sender, RoutedEventArgs e) => _session.VectorizeActiveLayer();
    private void OnProposalAcceptClick(object sender, RoutedEventArgs e) => _session.ProposalAccept();
    private void OnProposalForkClick(object sender, RoutedEventArgs e) => _session.ProposalFork();
    private void OnProposalRejectClick(object sender, RoutedEventArgs e) => _session.ProposalReject();
    private void OnFlipDocHClick(object sender, RoutedEventArgs e) => _session.FlipCanvasDocumentHorizontal();
    private void OnFlipDocVClick(object sender, RoutedEventArgs e) => _session.FlipCanvasDocumentVertical();
    private void OnRotateDoc90Click(object sender, RoutedEventArgs e) => _session.RotateCanvasDocument90Cw();
    private void OnCropToSelectionClick(object sender, RoutedEventArgs e) => _session.CropToSelection();
    private void OnDryActiveLayerClick(object sender, RoutedEventArgs e) => _session.DryActiveLayer();
    private void OnDryAllLayersClick(object sender, RoutedEventArgs e) => _session.DryAllLayers();
    private void OnSelectAllClick(object sender, RoutedEventArgs e) => _session.SelectAll();
    private void OnDeselectClick(object sender, RoutedEventArgs e) => _session.Deselect();
    private void OnInvertSelectionClick(object sender, RoutedEventArgs e) => _session.InvertSelection();
    private void OnSelectLayerOpacityClick(object sender, RoutedEventArgs e) { if (_snapshot?.ActiveLayerId is ulong id) _session.SelectLayerOpacity(id); }
    private void OnExpandSelectionClick(object sender, RoutedEventArgs e) => _session.ExpandSelection(2);
    private void OnContractSelectionClick(object sender, RoutedEventArgs e) => _session.ContractSelection(2);
    private void OnFeatherSelectionClick(object sender, RoutedEventArgs e) => _session.FeatherSelection(4);
    private void OnFillSelectionClick(object sender, RoutedEventArgs e) => _session.FillSelection();
    private void OnStrokeSelectionClick(object sender, RoutedEventArgs e) => _session.StrokeSelection(2f);
    private void OnFilterInvertClick(object sender, RoutedEventArgs e) => _session.ApplyInvertColors();
    private void OnGradientPresetClick(object sender, RoutedEventArgs e) { if (sender is FrameworkElement el && el.Tag is string p) _session.ApplyPosterGradientMapPreset(p); }
    private async void OnFilterHslClick(object sender, RoutedEventArgs e) => await FilterDialogs.ShowHueSaturationAsync(RootGrid.XamlRoot, _session);
    private async void OnFilterBcClick(object sender, RoutedEventArgs e) => await FilterDialogs.ShowBrightnessContrastAsync(RootGrid.XamlRoot, _session);
    private async void OnFilterLevelsClick(object sender, RoutedEventArgs e) => await FilterDialogs.ShowLevelsAsync(RootGrid.XamlRoot, _session);
    private async void OnFilterBlurClick(object sender, RoutedEventArgs e) => await FilterDialogs.ShowGaussianBlurAsync(RootGrid.XamlRoot, _session);
    private async void OnFilterOutlineClick(object sender, RoutedEventArgs e) => await FilterDialogs.ShowOutlineStrokeAsync(RootGrid.XamlRoot, _session, _snapshot?.Color ?? [0f, 0f, 0f, 1f]);
    private async void OnFilterDropShadowClick(object sender, RoutedEventArgs e) => await FilterDialogs.ShowDropShadowAsync(RootGrid.XamlRoot, _session);
    private async void OnFilterGrainClick(object sender, RoutedEventArgs e) => await FilterDialogs.ShowFilmGrainAsync(RootGrid.XamlRoot, _session);
    private async void OnFilterChromaticClick(object sender, RoutedEventArgs e) => await FilterDialogs.ShowChromaticAberrationAsync(RootGrid.XamlRoot, _session);
    private async void OnFilterHalftoneClick(object sender, RoutedEventArgs e) => await FilterDialogs.ShowHalftoneDotsAsync(RootGrid.XamlRoot, _session);

    private void OnFitCanvasClick(object sender, RoutedEventArgs e) => FitCanvasToSafeArea();
    private void OnActualPixelsClick(object sender, RoutedEventArgs e) => _session.ZoomActualPixels();
    private void OnFlipHClick(object sender, RoutedEventArgs e) => _session.ToggleFlipHorizontal();
    private void OnResetRotationClick(object sender, RoutedEventArgs e) => _session.ResetRotation();
    private void OnToggleGridClick(object sender, RoutedEventArgs e) => _session.ToggleGrid();
    private void OnTogglePrintGuidesClick(object sender, RoutedEventArgs e) => _session.TogglePrintTemplateGuides();
    private void OnTogglePrintMaskClick(object sender, RoutedEventArgs e) => _session.TogglePrintTemplateMask();
    private void OnClearPrintTemplateClick(object sender, RoutedEventArgs e) => _session.ClearPrintTemplate();
    private void OnToggleFocusClick(object sender, RoutedEventArgs e) => ToggleFocusMode();
    private void OnExitFocusClick(object sender, RoutedEventArgs e) => SetFocusMode(false);
    private void OnToggleThemeClick(object sender, RoutedEventArgs e) => _session.ToggleTheme();
    private void OnSymmetryModeClick(object sender, RoutedEventArgs e) { if (sender is FrameworkElement el && el.Tag is string m) _session.SetSymmetryMode(m); }
    private void OnSplitViewModeClick(object sender, RoutedEventArgs e) { if (sender is FrameworkElement el && el.Tag is string m) _session.SetSplitViewMode(m); }
    private void OnToggleSplitGrayscaleClick(object sender, RoutedEventArgs e) => _session.ToggleSplitGrayscale();
    private void OnToggleReferenceClick(object sender, RoutedEventArgs e) => _session.ToggleReferenceWindow();
    private async void OnLoadReferenceClick(object sender, RoutedEventArgs e)
    {
        string? path = await FileDialogService.PickOpenFileAsync(this, ".png", ".jpg", ".jpeg", ".webp", ".bmp");
        if (path is not null) _session.LoadReferenceImage(path);
    }
    private void OnRefFlipClick(object sender, RoutedEventArgs e) => _session.ToggleReferenceFlipH();
    private void OnRefGrayClick(object sender, RoutedEventArgs e) => _session.ToggleReferenceGrayscale();
    private void OnToggleAnimationClick(object sender, RoutedEventArgs e) => _session.ToggleAnimationTimeline();
    private void OnToggleReplayClick(object sender, RoutedEventArgs e) => _session.ToggleReplayMode();
    private void OnToggleTimelapseClick(object sender, RoutedEventArgs e) => _session.ToggleTimelapseRecording();
    private void OnTimelinePlayClick(object sender, RoutedEventArgs e)
    {
        if (_snapshot?.ReplayMode == true) _session.ToggleReplayPlaying();
        else _session.ToggleAnimationPlayback();
    }
    private void OnAnimAddFrameClick(object sender, RoutedEventArgs e) => _session.AddAnimationFrame();
    private void OnAnimOnionClick(object sender, RoutedEventArgs e) => _session.ToggleOnionSkin();
    private void OnReplayProgressChanged(object sender, RangeBaseValueChangedEventArgs e) { if (!_initialized || _suppressUiEvents) return; _session.SetReplayProgress((float)e.NewValue); }
    private void OnTimelineCloseClick(object sender, RoutedEventArgs e)
    {
        if (_snapshot?.ReplayMode == true) _session.ToggleReplayMode();
        else _session.ToggleAnimationTimeline();
    }
    private void OnCheckUpdatesClick(object sender, RoutedEventArgs e) => _session.CheckForUpdates();
    private void OnContextInfoBarClosed(InfoBar sender, InfoBarClosedEventArgs args)
    {
        if (args.Reason != InfoBarCloseReason.CloseButton) return;
        string kind = _activeInfoBarKind;
        _activeInfoBarKind = "";
        _lastUpdateBannerSignature = "";
        _lastCrashBannerSummary = "";
        if (kind == "update") _session.DismissUpdateBanner();
        else if (kind == "conflict") _session.DismissExternalConflict();
        else if (kind == "crash") _session.DismissCrashNotice();
    }

    // Dialog hubs
    private async void OnWelcomeHubClick(object sender, RoutedEventArgs e)
    {
        if (_snapshot is not null) await WelcomeHubDialog.ShowAsync(this, RootGrid.XamlRoot, _snapshot, _session, IsSystemLightTheme);
    }
    private async void OnSettingsHubClick(object sender, RoutedEventArgs e)
    {
        await OpenSettingsHubAsync("input_layout");
    }
    private async Task OpenSettingsHubAsync(string initialSection = "input_layout")
    {
        if (_snapshot is null) return;
        await StudioSettingsDialog.ShowAsync(
            this,
            RootGrid.XamlRoot,
            _snapshot,
            _session,
            _winUiPrefs,
            IsSystemLightTheme,
            initialSection: initialSection,
            fluentColoredIcons: _fluentColoredIcons,
            onFluentColoredIconsChanged: SetFluentColoredIcons,
            overlayHollowDocks: _overlayHollowDocks,
            onOverlayHollowDocksChanged: SetOverlayHollowDocks,
            onInstallUpdate: TriggerInstallDownloadedUpdate);
    }
    private async void OnShortcutsClick(object sender, RoutedEventArgs e) => await ShortcutsDialog.ShowAsync(RootGrid.XamlRoot);
    private async void OnAboutClick(object sender, RoutedEventArgs e) => await AboutDialog.ShowAsync(RootGrid.XamlRoot, _snapshot, _session);
    private void OnOpenDocsClick(object sender, RoutedEventArgs e) => AboutDialog.OpenExternalUrl(AboutDialog.DocsUrl);
    private async void OnOpenFeedbackClick(object sender, RoutedEventArgs e) => await FeedbackDialog.ShowAsync(RootGrid.XamlRoot, _snapshot, _session);
    private async void OnExportDiagnosticsClick(object sender, RoutedEventArgs e)
    {
        var picker = new Windows.Storage.Pickers.FileSavePicker { SuggestedFileName = $"saier-diagnostics-{DateTimeOffset.UtcNow.ToUnixTimeSeconds()}.json" };
        picker.FileTypeChoices.Add("JSON 诊断包", new List<string> { ".json" });
        picker.FileTypeChoices.Add("文本诊断报告", new List<string> { ".txt" });
        WinRT.Interop.InitializeWithWindow.Initialize(picker, WinRT.Interop.WindowNative.GetWindowHandle(this));
        var file = await picker.PickSaveFileAsync();
        if (file is null) return;
        bool ok = _session.ExportDiagnosticsFile(file.Path);
        _activeInfoBarKind = "diagnostics_export";
        _lastUpdateBannerSignature = "";
        _lastCrashBannerSummary = "";
        ContextInfoBar.ActionButton = null;
        ContextInfoBar.Content = null;
        ContextInfoBar.Severity = ok ? InfoBarSeverity.Success : InfoBarSeverity.Error;
        ContextInfoBar.Title = ok ? "已导出诊断日志" : "导出诊断日志失败";
        ContextInfoBar.Message = ok ? file.Path : "请检查目标目录写入权限。";
        ContextInfoBar.IsOpen = true;
    }
    private void OnOpenAppDataDirClick(object sender, RoutedEventArgs e) => AboutDialog.OpenAppDataDirectory();
    private void OnExitAppClick(object sender, RoutedEventArgs e) =>
        PostMessageW(WinRT.Interop.WindowNative.GetWindowHandle(this), 0x0010, 0, 0);
    private async void OnNewPrintTemplateCanvasClick(object sender, RoutedEventArgs e) =>
        await NewCanvasTemplateDialog.ShowAsync(RootGrid.XamlRoot, _session);
    private async void OnOpenPrintMockup3dClick(object sender, RoutedEventArgs e) =>
        await PrintMockup3DDialog.ShowAsync(RootGrid.XamlRoot, _session, RootGrid.ActualTheme == ElementTheme.Dark);
    private async void OnNewCustomCanvasClick(object sender, RoutedEventArgs e)
    {
        var size = await TextInputDialog.ShowCanvasSizeAsync(RootGrid.XamlRoot, "新建画布", 2048, 2048, showAnchor: false);
        if (size is { } s) _session.NewDocumentTab(s.Width, s.Height);
    }
    private async void OnResizeCanvasClick(object sender, RoutedEventArgs e)
    {
        var size = await TextInputDialog.ShowCanvasSizeAsync(RootGrid.XamlRoot, "调整画布尺寸", _snapshot?.CanvasWidth ?? 1024, _snapshot?.CanvasHeight ?? 1024);
        if (size is { } s) _session.ResizeCanvas(s.Width, s.Height, s.AnchorCenter);
    }

    // File dialogs & tabs
    private void OnNewTabClick(object sender, RoutedEventArgs e) => _session.NewDocumentTab(1024, 1024);
    private async Task CloseTabWithPromptAsync(DocumentTabDto tab)
    {
        var liveTab = _snapshot?.Tabs.FirstOrDefault(t => t.Id == tab.Id) ?? tab;
        if (liveTab.Dirty)
        {
            var choice = await UnsavedChangesDialog.ShowAsync(RootGrid.XamlRoot, $"关闭前是否保存「{liveTab.Title}」？", "如果不保存，此标签页的更改将会丢失。");
            if (choice == UnsavedChangesChoice.Cancel) return;
            if (choice == UnsavedChangesChoice.Save && !await SaveProjectAsync(forceSaveAs: false, targetTabId: liveTab.Id, expectedGeneration: liveTab.DocumentGeneration))
            {
                return;
            }
        }
        var current = _snapshot?.Tabs.FirstOrDefault(t => t.Id == tab.Id);
        if (current is not null)
        {
            _session.CloseDocumentTab(current.Index);
        }
    }
    private async void OnOpenProjectClick(object sender, RoutedEventArgs e)
    {
        string? path = await FileDialogService.PickOpenFileAsync(this, ".saier", ".psd", ".sai2", ".png", ".jpg", ".jpeg", ".webp", ".bmp");
        if (path is not null) _session.OpenExternalFile(path);
    }
    private async void OnImportImageLayerClick(object sender, RoutedEventArgs e)
    {
        string? path = await FileDialogService.PickOpenFileAsync(this, ".png", ".jpg", ".jpeg", ".webp", ".bmp");
        if (path is not null) _session.ImportImageAsLayer(path);
    }
    private async void OnSaveProjectClick(object sender, RoutedEventArgs e) => await SaveProjectAsync(forceSaveAs: false);
    private async void OnSaveProjectAsClick(object sender, RoutedEventArgs e) => await SaveProjectAsync(forceSaveAs: true);
    private async Task<bool> SaveProjectAsync(bool forceSaveAs, ulong? targetTabId = null, ulong? expectedGeneration = null)
    {
        var activeTab = _snapshot?.Tabs.FirstOrDefault(t => t.Active);
        ulong? tabId = targetTabId ?? activeTab?.Id;
        ulong? gen = expectedGeneration ?? _snapshot?.Tabs.FirstOrDefault(t => t.Id == tabId)?.DocumentGeneration;
        bool isTargetActive = activeTab is not null && tabId == activeTab.Id;

        bool ok;
        if (!forceSaveAs && isTargetActive && !string.IsNullOrWhiteSpace(_snapshot?.CurrentProjectPath))
        {
            ok = _session.SaveProject(tabId, gen);
        }
        else
        {
            string suggestedName = _snapshot?.Tabs.FirstOrDefault(t => t.Id == tabId)?.Title ?? "untitled";
            if (suggestedName.EndsWith(".saier", StringComparison.OrdinalIgnoreCase))
            {
                suggestedName = suggestedName[..^6];
            }
            string? path = await FileDialogService.PickSaveFileAsync(this, suggestedName, "Saier Project", ".saier");
            if (path is null) return false;
            ok = _session.SaveProjectAs(path, tabId, gen);
        }

        var postTab = tabId is ulong id ? _snapshot?.Tabs.FirstOrDefault(t => t.Id == id) : null;
        bool isClean = postTab is not null ? !postTab.Dirty : _snapshot?.HasUnsavedChanges != true;
        if (!ok || !isClean)
        {
            _activeInfoBarKind = "save_error";
            _lastUpdateBannerSignature = "";
            ContextInfoBar.ActionButton = null;
            ContextInfoBar.Content = null;
            ContextInfoBar.Severity = InfoBarSeverity.Error;
            ContextInfoBar.Title = "保存失败";
            ContextInfoBar.Message = string.IsNullOrWhiteSpace(_snapshot?.StatusMessage)
                ? "无法写入目标文件，请检查路径权限或磁盘空间。"
                : _snapshot!.StatusMessage;
            ContextInfoBar.IsOpen = true;
            return false;
        }
        return true;
    }
    private async void OnExportPngClick(object sender, RoutedEventArgs e)
    {
        string? path = await FileDialogService.PickSaveFileAsync(this, "artwork", "PNG Image", ".png");
        if (path is not null) _session.ExportPng(path);
    }
    private async void OnExportPsdClick(object sender, RoutedEventArgs e)
    {
        string? path = await FileDialogService.PickSaveFileAsync(this, "artwork", "Adobe Photoshop PSD", ".psd");
        if (path is not null) _session.ExportPsd(path);
    }
    private async void OnExportTimelapseClick(object sender, RoutedEventArgs e)
    {
        string? path = await FileDialogService.PickSaveFileAsync(this, "timelapse", "MP4 Video", ".mp4");
        if (path is not null) _session.ExportTimelapseMp4(path);
    }
    private async void OnExportTrajectoryJsonClick(object sender, RoutedEventArgs e)
    {
        string? path = await FileDialogService.PickSaveFileAsync(this, "artwork.saier.trajectory", "Saier Trajectory JSON", ".json");
        if (path is not null) _session.ExportTrajectoryJson(path);
    }
    private async void OnImportTrajectoryReplayClick(object sender, RoutedEventArgs e)
    {
        string? path = await FileDialogService.PickOpenFileAsync(this, ".json");
        if (path is not null) _session.ImportTrajectoryJsonForReplay(path);
    }
    private async void OnImportTrajectoryRedrawClick(object sender, RoutedEventArgs e)
    {
        string? path = await FileDialogService.PickOpenFileAsync(this, ".json");
        if (path is not null) _session.ImportTrajectoryJsonRedraw(path);
    }

    // Window lifecycle
    private async void OnAppWindowClosing(AppWindow sender, AppWindowClosingEventArgs args)
    {
        bool anyDirty = _snapshot is not null && (_snapshot.HasUnsavedChanges || _snapshot.Tabs.Any(t => t.Dirty));
        if (_allowClose || !anyDirty)
        {
            PrepareForShutdown();
            return;
        }
        args.Cancel = true;
        if (_closingPromptOpen) return;
        _closingPromptOpen = true;
        try
        {
            var dirtyTabs = _snapshot!.Tabs.Where(t => t.Dirty).ToList();
            string msg = dirtyTabs.Count > 1
                ? $"有 {dirtyTabs.Count} 个未保存的标签页，关闭前是否全部保存？"
                : "如果不保存，当前画布的更改将会丢失。";
            var choice = await UnsavedChangesDialog.ShowAsync(RootGrid.XamlRoot, "退出前是否保存更改？", msg);
            if (choice == UnsavedChangesChoice.Save)
            {
                if (dirtyTabs.Count == 0)
                {
                    if (!await SaveProjectAsync(forceSaveAs: false))
                    {
                        _pendingUpdateInstallerPath = null;
                        return;
                    }
                }
                else
                {
                    foreach (var tab in dirtyTabs)
                    {
                        var liveTab = _snapshot?.Tabs.FirstOrDefault(t => t.Id == tab.Id);
                        if (liveTab is null || !liveTab.Dirty) continue;
                        if (!await SaveProjectAsync(forceSaveAs: false, targetTabId: liveTab.Id, expectedGeneration: liveTab.DocumentGeneration))
                        {
                            _pendingUpdateInstallerPath = null;
                            return;
                        }
                    }
                }
                _allowClose = true;
                Close();
            }
            else if (choice == UnsavedChangesChoice.DontSave)
            {
                _allowClose = true;
                Close();
            }
            else
            {
                _pendingUpdateInstallerPath = null;
            }
        }
        finally { _closingPromptOpen = false; }
    }

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool ShowWindow(nint hWnd, int nCmdShow);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool IsIconic(nint hWnd);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool SetForegroundWindow(nint hWnd);

    [LibraryImport("user32.dll", EntryPoint = "PostMessageW")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool PostMessageW(nint hWnd, uint msg, nint wParam, nint lParam);

    public void HandleExternalLaunchPaths(string[] paths)
    {
        DispatcherQueue.TryEnqueue(() =>
        {
            foreach (string path in paths)
            {
                if (!string.IsNullOrWhiteSpace(path) && File.Exists(path))
                {
                    _session.OpenExternalFile(path);
                }
            }
            nint hwnd = WinRT.Interop.WindowNative.GetWindowHandle(this);
            if (hwnd != 0)
            {
                if (IsIconic(hwnd)) ShowWindow(hwnd, 9); // SW_RESTORE
                SetForegroundWindow(hwnd);
            }
            AppWindow.MoveInZOrderAtTop();
        });
    }

    private async Task PrepareForShutdownAsync()
    {
        if (_shutdownPrepared)
        {
            return;
        }
        SmokeTestRunner.Trace(_smokeOptions, "prepare_shutdown_async_start");
        var input = _independentInput;
        _independentInput = null;
        if (input is not null)
        {
            await input.DisposeAsync();
        }
        SmokeTestRunner.Trace(_smokeOptions, "independent_input_disposed");
        PrepareForShutdown();
    }

    private void PrepareForShutdown()
    {
        if (_shutdownPrepared)
        {
            return;
        }
        _shutdownPrepared = true;
        _focusToastTimer?.Stop();
        SmokeTestRunner.Trace(_smokeOptions, "prepare_shutdown_start");
        _uiSettings.ColorValuesChanged -= OnSystemColorValuesChanged;
        Activated -= OnWindowActivated;
        if (_renderingHooked)
        {
            CompositionTarget.Rendering -= OnCompositionRendering;
            _renderingHooked = false;
        }
        if (!_smokeOptions.Enabled && _snapshot is not null && (_snapshot.HasUnsavedChanges || _snapshot.Tabs.Any(t => t.Dirty)))
        {
            _session.AutosaveIfDirty();
        }
        _canvasInput.CancelActiveInteraction();
        _independentInput?.Dispose();
        _independentInput = null;
        _wintabService.Dispose();
        SmokeTestRunner.Trace(_smokeOptions, "before_detach_surface");
        _session.DetachSurface();
        SmokeTestRunner.Trace(_smokeOptions, "after_detach_surface");
        _session.Dispose();
        SmokeTestRunner.Trace(_smokeOptions, "after_session_dispose");
    }

    private void OnWindowClosed(object sender, WindowEventArgs args)
    {
        SmokeTestRunner.Trace(_smokeOptions, "on_window_closed_enter");
        PrepareForShutdown();
        SmokeTestRunner.CleanupTempAppData(_smokeOptions);
        (Application.Current as App)?.ShutdownSingleInstance();
        SmokeTestRunner.Trace(_smokeOptions, "on_window_closed_exit");

        if (!string.IsNullOrWhiteSpace(_pendingUpdateInstallerPath) && File.Exists(_pendingUpdateInstallerPath))
        {
            try
            {
                Process.Start(new ProcessStartInfo(_pendingUpdateInstallerPath) { UseShellExecute = true });
            }
            catch
            {
                // Ignore installer spawn failures during exit.
            }
        }
    }
}
