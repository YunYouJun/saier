using Microsoft.UI.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.Foundation;
using Windows.UI;

namespace SaierWin.Controls;

/// <summary>
/// Classic SAI2-style restrained collapsible panel container that seamlessly lives in either
/// a side dock or the floating overlay canvas. Supports dragging the slim 28px header bar to
/// detach/reposition/dock panels and resizing via the bottom-right grip when floating.
/// </summary>
public sealed class StudioDockPanel : Grid
{
    private readonly Border _chromeBorder;
    private readonly Grid _rootGrid;
    private readonly CursorSurface _headerBar;
    private readonly ContentPresenter _headerIconHost;
    private readonly TextBlock _titleText;
    private readonly FontIcon _collapseIcon;
    private readonly FontIcon _floatIcon;
    private readonly Button _floatButton;
    private readonly ScrollViewer _bodyScroll;
    private readonly Border _bodyHost;
    private readonly CursorSurface _bottomResizeGrip;
    private readonly Border _bottomResizePill;
    private readonly CursorSurface _resizeGrip;
    private readonly MenuFlyout? _panelMenu;

    private string _panelId = "";
    private string _title = "";
    private bool _isFloating;
    private bool _isCollapsed;
    private bool _isOverlayStyle;
    private bool _allowDockedHeightResize;
    private double? _customDockedHeight;
    private double _maxDockedResizeHeight = 760.0;
    private ThemeShadow? _themeShadow;
    private UIElement? _shadowReceiver;

    private bool _headerPressed;
    private bool _dragging;
    private UIElement? _dragCaptureHost;
    private Point _dragPressWorkspacePos;
    private Point _dragOffsetInPanel;
    private UIElement? _dragCoordSpace;

    private bool _resizingBottom;
    private double _bottomResizeStartY;
    private double _bottomResizeStartHeight;

    private bool _resizing;
    private Point _resizeStartPos;
    private double _resizeStartWidth;
    private double _resizeStartHeight;

    public string PanelId
    {
        get => _panelId;
        set => _panelId = value ?? "";
    }

    public string Title
    {
        get => _title;
        set
        {
            _title = value ?? "";
            _titleText.Text = _title;
        }
    }

    public UIElement? PanelBody
    {
        get => _bodyHost.Child;
        set => _bodyHost.Child = value;
    }

    public bool IsFloating
    {
        get => _isFloating;
        set
        {
            if (_isFloating == value) return;
            _isFloating = value;
            ApplyChromeState();
        }
    }

    public bool IsCollapsed
    {
        get => _isCollapsed;
        set
        {
            if (_isCollapsed == value) return;
            _isCollapsed = value;
            ApplyChromeState();
        }
    }

    public bool IsOverlayStyle
    {
        get => _isOverlayStyle;
        set
        {
            if (_isOverlayStyle == value) return;
            _isOverlayStyle = value;
            ApplyChromeState();
        }
    }

    public bool AllowDockedHeightResize
    {
        get => _allowDockedHeightResize;
        set
        {
            if (_allowDockedHeightResize == value) return;
            _allowDockedHeightResize = value;
            ApplyChromeState();
        }
    }

    public double? CustomDockedHeight => _customDockedHeight;

    private bool _bodyFillsHeight;
    public bool BodyFillsHeight
    {
        get => _bodyFillsHeight;
        set
        {
            _bodyFillsHeight = value;
            UpdateBodyScrollMode();
        }
    }

    public void SetShadowReceiver(UIElement? receiver)
    {
        _shadowReceiver = receiver;
        ApplyElevationState();
    }

    public void SetMaxDockedResizeHeight(double maxHeight)
    {
        _maxDockedResizeHeight = Math.Max(180.0, maxHeight);
    }

    public void SetCustomDockedHeight(double? height)
    {
        _customDockedHeight = height is { } h && double.IsFinite(h) && h > 0
            ? Math.Clamp(h, 136.0, Math.Max(180.0, _maxDockedResizeHeight))
            : null;
        if (!_isFloating && !_isCollapsed)
        {
            Height = _customDockedHeight ?? double.NaN;
        }
        UpdateBodyScrollMode();
    }

    public event Action<StudioDockPanel, Point, Point>? DragStarted;
    public event Action<StudioDockPanel, Point>? DragMoved;
    public event Action<StudioDockPanel, Point>? DragCompleted;
    public event Action<StudioDockPanel, double, double>? ResizeCompleted;
    public event Action<StudioDockPanel, double?>? DockedHeightChanged;
    public event Action<StudioDockPanel>? CollapseToggled;
    public event Action<StudioDockPanel>? FloatToggled;
    public event Action<StudioDockPanel, string>? DockSideRequested;
    public event Action<StudioDockPanel>? HideRequested;
    public event Action<StudioDockPanel>? Activated;

    public StudioDockPanel()
    {
        _chromeBorder = new Border
        {
            CornerRadius = new CornerRadius(6),
            BorderThickness = new Thickness(1),
        };
        Children.Add(_chromeBorder);
        ApplyThemeBrushes();
        ActualThemeChanged += (_, _) => ApplyThemeBrushes();

        _rootGrid = new Grid();
        _rootGrid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(26) });
        _rootGrid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });

        // Slim 26px header bar
        _headerBar = new CursorSurface
        {
            CursorShape = InputSystemCursorShape.SizeAll,
            Padding = new Thickness(7, 0, 3, 0),
            Background = new SolidColorBrush(Color.FromArgb(0, 0, 0, 0)),
        };
        _headerBar.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        _headerBar.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        var titleStack = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            Spacing = 5,
            VerticalAlignment = VerticalAlignment.Center,
            IsHitTestVisible = false,
        };
        titleStack.Children.Add(new FontIcon
        {
            Glyph = "\uE784",
            FontSize = 9,
            Opacity = 0.42,
            VerticalAlignment = VerticalAlignment.Center,
        });
        _headerIconHost = new ContentPresenter
        {
            Visibility = Visibility.Collapsed,
            VerticalAlignment = VerticalAlignment.Center,
            IsHitTestVisible = false,
        };
        titleStack.Children.Add(_headerIconHost);
        _titleText = new TextBlock
        {
            FontSize = 11.5,
            FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
            Opacity = 0.88,
            VerticalAlignment = VerticalAlignment.Center,
        };
        titleStack.Children.Add(_titleText);
        Grid.SetColumn(titleStack, 0);
        _headerBar.Children.Add(titleStack);

        var actionStack = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            Spacing = 1,
            VerticalAlignment = VerticalAlignment.Center,
        };

        _collapseIcon = new FontIcon { Glyph = "\uE70E", FontSize = 9.5 };
        var collapseBtn = CreateMicroButton(_collapseIcon, "折叠 / 展开");
        collapseBtn.Click += (_, _) => CollapseToggled?.Invoke(this);
        actionStack.Children.Add(collapseBtn);

        _floatIcon = new FontIcon { Glyph = "\uE8A7", FontSize = 9.5 };
        _floatButton = CreateMicroButton(_floatIcon, "浮窗 / 停靠");
        _floatButton.Click += (_, _) => FloatToggled?.Invoke(this);
        actionStack.Children.Add(_floatButton);

        var moreBtn = CreateMicroButton(new FontIcon { Glyph = "\uE712", FontSize = 10 }, "面板选项");
        _panelMenu = BuildPanelMenu();
        StudioMenuStyler.ApplyToFlyout(_panelMenu, ActualTheme == ElementTheme.Dark);
        moreBtn.Flyout = _panelMenu;
        actionStack.Children.Add(moreBtn);

        var actionHost = new CursorSurface
        {
            CursorShape = InputSystemCursorShape.Arrow,
            VerticalAlignment = VerticalAlignment.Center,
        };
        actionHost.Children.Add(actionStack);
        Grid.SetColumn(actionHost, 1);
        _headerBar.Children.Add(actionHost);

        Grid.SetRow(_headerBar, 0);
        _rootGrid.Children.Add(_headerBar);

        _bodyHost = new Border { Padding = new Thickness(6, 2, 6, 6) };
        _bodyScroll = new ScrollViewer
        {
            HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
            HorizontalScrollMode = ScrollMode.Disabled,
            VerticalScrollBarVisibility = ScrollBarVisibility.Disabled,
            VerticalScrollMode = ScrollMode.Disabled,
            Content = _bodyHost,
        };
        Grid.SetRow(_bodyScroll, 1);
        _rootGrid.Children.Add(_bodyScroll);

        // Docked bottom-edge resize handle (visible in overlay mode when expanded)
        _bottomResizePill = new Border
        {
            Width = 28,
            Height = 2.5,
            CornerRadius = new CornerRadius(1.5),
            HorizontalAlignment = HorizontalAlignment.Center,
            VerticalAlignment = VerticalAlignment.Center,
            Opacity = 0.0,
            IsHitTestVisible = false,
        };
        _bottomResizeGrip = new CursorSurface
        {
            CursorShape = InputSystemCursorShape.SizeNorthSouth,
            Height = 7,
            HorizontalAlignment = HorizontalAlignment.Stretch,
            VerticalAlignment = VerticalAlignment.Bottom,
            Margin = new Thickness(12, 0, 12, 0),
            Background = new SolidColorBrush(Color.FromArgb(0, 0, 0, 0)),
            Visibility = Visibility.Collapsed,
        };
        _bottomResizeGrip.Children.Add(_bottomResizePill);
        ToolTipService.SetToolTip(_bottomResizeGrip, "拖拽调整面板高度（双击恢复自动高度）");
        Grid.SetRow(_bottomResizeGrip, 1);
        _rootGrid.Children.Add(_bottomResizeGrip);

        // Bottom-right resize grip (visible only when floating and expanded)
        _resizeGrip = new CursorSurface
        {
            CursorShape = InputSystemCursorShape.SizeNorthwestSoutheast,
            Width = 14,
            Height = 14,
            HorizontalAlignment = HorizontalAlignment.Right,
            VerticalAlignment = VerticalAlignment.Bottom,
            Background = new SolidColorBrush(Color.FromArgb(0, 0, 0, 0)),
            Visibility = Visibility.Collapsed,
        };
        _resizeGrip.Children.Add(new FontIcon
        {
            Glyph = "\uE74B",
            FontSize = 7,
            Opacity = 0.42,
            HorizontalAlignment = HorizontalAlignment.Right,
            VerticalAlignment = VerticalAlignment.Bottom,
            Margin = new Thickness(0, 0, 2, 2),
            IsHitTestVisible = false,
            RenderTransform = new RotateTransform { Angle = -45, CenterX = 3.5, CenterY = 3.5 },
        });
        Grid.SetRow(_resizeGrip, 1);
        _rootGrid.Children.Add(_resizeGrip);

        _chromeBorder.Child = _rootGrid;

        // Wire interactions
        PointerPressed += (_, _) => Activated?.Invoke(this);
        _headerBar.PointerPressed += OnHeaderPointerPressed;
        _headerBar.DoubleTapped += (_, _) => CollapseToggled?.Invoke(this);

        _bottomResizeGrip.PointerEntered += (_, _) => _bottomResizePill.Opacity = _resizingBottom ? 0.85 : 0.55;
        _bottomResizeGrip.PointerExited += (_, _) => { if (!_resizingBottom) _bottomResizePill.Opacity = 0.0; };
        _bottomResizeGrip.PointerPressed += OnBottomResizePointerPressed;
        _bottomResizeGrip.PointerMoved += OnBottomResizePointerMoved;
        _bottomResizeGrip.PointerReleased += OnBottomResizePointerReleased;
        _bottomResizeGrip.PointerCanceled += OnBottomResizePointerReleased;
        _bottomResizeGrip.PointerCaptureLost += OnBottomResizePointerReleased;
        _bottomResizeGrip.DoubleTapped += OnBottomResizeDoubleTapped;

        _resizeGrip.PointerPressed += OnResizePointerPressed;
        _resizeGrip.PointerMoved += OnResizePointerMoved;
        _resizeGrip.PointerReleased += OnResizePointerReleased;
        _resizeGrip.PointerCanceled += OnResizePointerReleased;
        _resizeGrip.PointerCaptureLost += OnResizePointerReleased;

        ApplyChromeState();
    }

    public void SetDragCoordinateSpace(UIElement space) => _dragCoordSpace = space;

    public Point DragOffsetInPanel => _dragOffsetInPanel;

    public void SetFluentIconStyle(bool colored, bool isDark)
    {
        if (colored && !string.IsNullOrWhiteSpace(_panelId))
        {
            _headerIconHost.Content = StudioIcons.CreatePanelBadge(_panelId, isDark, 16);
            _headerIconHost.Visibility = Visibility.Visible;
        }
        else
        {
            _headerIconHost.Content = null;
            _headerIconHost.Visibility = Visibility.Collapsed;
        }
    }

    private static Button CreateMicroButton(UIElement content, string tooltip)
    {
        var btn = new Button
        {
            Width = 22,
            Height = 22,
            Padding = new Thickness(0),
            Background = new SolidColorBrush(Color.FromArgb(0, 0, 0, 0)),
            BorderThickness = new Thickness(0),
            Content = content,
        };
        ToolTipService.SetToolTip(btn, tooltip);
        return btn;
    }

    private MenuFlyout BuildPanelMenu()
    {
        var menu = new MenuFlyout();

        var dockLeftOuter = new MenuFlyoutItem { Text = "停靠到最左列 (导航/图层)" };
        dockLeftOuter.Click += (_, _) => DockSideRequested?.Invoke(this, "left_outer");
        menu.Items.Add(dockLeftOuter);

        var dockLeft = new MenuFlyoutItem { Text = "停靠到内左列 (色彩/笔刷)" };
        dockLeft.Click += (_, _) => DockSideRequested?.Invoke(this, "left");
        menu.Items.Add(dockLeft);

        var dockRight = new MenuFlyoutItem { Text = "停靠到右侧栏" };
        dockRight.Click += (_, _) => DockSideRequested?.Invoke(this, "right");
        menu.Items.Add(dockRight);

        menu.Items.Add(new MenuFlyoutSeparator());

        var toggleFloat = new MenuFlyoutItem { Text = "切换浮窗模式" };
        toggleFloat.Click += (_, _) => FloatToggled?.Invoke(this);
        menu.Items.Add(toggleFloat);

        var hide = new MenuFlyoutItem { Text = "隐藏此面板" };
        hide.Click += (_, _) => HideRequested?.Invoke(this);
        menu.Items.Add(hide);

        return menu;
    }

    private void UpdateBodyScrollMode()
    {
        if (_bodyScroll is null || _rootGrid is null) return;
        bool hasExplicitHeight = !_isCollapsed && (_isFloating || _bodyFillsHeight || _customDockedHeight.HasValue);
        _rootGrid.RowDefinitions[1].Height = hasExplicitHeight
            ? new GridLength(1, GridUnitType.Star)
            : GridLength.Auto;
        bool enableScroll = !_isCollapsed && !_bodyFillsHeight && (_isFloating || _customDockedHeight.HasValue);
        _bodyScroll.VerticalScrollBarVisibility = enableScroll ? ScrollBarVisibility.Auto : ScrollBarVisibility.Disabled;
        _bodyScroll.VerticalScrollMode = enableScroll ? ScrollMode.Auto : ScrollMode.Disabled;
    }

    private void ApplyElevationState()
    {
        if (_chromeBorder is null) return;
        if (_isFloating || _isOverlayStyle)
        {
            _themeShadow ??= new ThemeShadow();
            if (_shadowReceiver is not null)
            {
                try
                {
                    if (!_themeShadow.Receivers.Contains(_shadowReceiver))
                    {
                        _themeShadow.Receivers.Add(_shadowReceiver);
                    }
                }
                catch
                {
                    // Receiver may not be attached to the visual tree yet.
                }
            }
            _chromeBorder.Shadow = _themeShadow;
            _chromeBorder.Translation = new System.Numerics.Vector3(0f, 0f, _isFloating ? 28f : 16f);
        }
        else
        {
            _chromeBorder.Shadow = null;
            _chromeBorder.Translation = System.Numerics.Vector3.Zero;
        }
    }

    private void ApplyChromeState()
    {
        _bodyScroll.Visibility = _isCollapsed ? Visibility.Collapsed : Visibility.Visible;
        _collapseIcon.Glyph = _isCollapsed ? "\uE70D" : "\uE70E";
        _floatIcon.Glyph = _isFloating ? "\uE89F" : "\uE8A7";
        ToolTipService.SetToolTip(_floatButton, _isFloating ? "停靠回侧栏" : "弹出为浮窗");
        _bottomResizeGrip.Visibility = !_isFloating && !_isCollapsed && _allowDockedHeightResize ? Visibility.Visible : Visibility.Collapsed;
        _resizeGrip.Visibility = _isFloating && !_isCollapsed ? Visibility.Visible : Visibility.Collapsed;
        _chromeBorder.CornerRadius = new CornerRadius(_isFloating || _isOverlayStyle ? 8 : 6);
        ApplyElevationState();
        UpdateBodyScrollMode();
        ApplyThemeBrushes();
    }

    private void ApplyThemeBrushes()
    {
        bool isDark = ActualTheme == ElementTheme.Dark;
        StudioMenuStyler.ApplyToFlyout(_panelMenu, isDark);
        _bottomResizePill.Background = isDark
            ? new SolidColorBrush(Color.FromArgb(200, 255, 255, 255))
            : new SolidColorBrush(Color.FromArgb(160, 24, 26, 32));
        // Keep cards opaque Neutral Gray in both floating & overlay styles so color perception is unaffected.
        const string bgKey = "StudioCardBg";
        string themeKey = isDark ? "Dark" : "Light";
        if (Application.Current.Resources.ThemeDictionaries.TryGetValue(themeKey, out object? tdObj) && tdObj is ResourceDictionary td)
        {
            if (td.TryGetValue(bgKey, out object? bg) && bg is Brush bgBrush)
            {
                _chromeBorder.Background = bgBrush;
            }
            if (td.TryGetValue("StudioBorderBrush", out object? br) && br is Brush brBrush)
            {
                _chromeBorder.BorderBrush = brBrush;
            }
            return;
        }
        if (Application.Current.Resources.TryGetValue(bgKey, out object? fbg) && fbg is Brush fbgBrush)
        {
            _chromeBorder.Background = fbgBrush;
        }
        if (Application.Current.Resources.TryGetValue("StudioBorderBrush", out object? fbr) && fbr is Brush fbrBrush)
        {
            _chromeBorder.BorderBrush = fbrBrush;
        }
    }

    private void AttachDragCaptureHost(UIElement captureHost)
    {
        DetachDragCaptureHost(pointer: null);
        _dragCaptureHost = captureHost;
        captureHost.PointerMoved += OnHeaderPointerMoved;
        captureHost.PointerReleased += OnHeaderPointerReleased;
        captureHost.PointerCanceled += OnHeaderPointerReleased;
        captureHost.PointerCaptureLost += OnHeaderPointerReleased;
    }

    private void DetachDragCaptureHost(Pointer? pointer)
    {
        var host = _dragCaptureHost;
        if (host is null)
        {
            return;
        }
        _dragCaptureHost = null;
        host.PointerMoved -= OnHeaderPointerMoved;
        host.PointerReleased -= OnHeaderPointerReleased;
        host.PointerCanceled -= OnHeaderPointerReleased;
        host.PointerCaptureLost -= OnHeaderPointerReleased;
        if (pointer is not null)
        {
            try
            {
                host.ReleasePointerCapture(pointer);
            }
            catch
            {
                // Capture may already have been released.
            }
        }
    }

    private void OnHeaderPointerPressed(object sender, PointerRoutedEventArgs e)
    {
        var pt = e.GetCurrentPoint(_dragCoordSpace ?? _headerBar);
        if (!pt.Properties.IsLeftButtonPressed)
        {
            return;
        }
        // Ignore clicks originating from header buttons
        if (IsDescendantOfButton(e.OriginalSource as DependencyObject))
        {
            return;
        }

        Activated?.Invoke(this);
        UIElement captureHost = _dragCoordSpace ?? _headerBar;
        AttachDragCaptureHost(captureHost);
        if (!captureHost.CapturePointer(e.Pointer))
        {
            DetachDragCaptureHost(pointer: null);
            return;
        }
        _headerPressed = true;
        _dragging = false;
        _dragPressWorkspacePos = pt.Position;
        _dragOffsetInPanel = e.GetCurrentPoint(this).Position;
        e.Handled = true;
    }

    private void OnHeaderPointerMoved(object sender, PointerRoutedEventArgs e)
    {
        if (!_headerPressed)
        {
            return;
        }
        Point pos = e.GetCurrentPoint(_dragCoordSpace ?? _headerBar).Position;
        if (!_dragging)
        {
            double dx = pos.X - _dragPressWorkspacePos.X;
            double dy = pos.Y - _dragPressWorkspacePos.Y;
            double threshold = _isFloating ? 2.0 : 8.0;
            if (dx * dx + dy * dy < threshold * threshold)
            {
                return;
            }
            _dragging = true;
            // Capture lives on WorkspaceGrid, which never leaves the visual tree during reparenting.
            DragStarted?.Invoke(this, pos, _dragOffsetInPanel);
        }
        DragMoved?.Invoke(this, pos);
        e.Handled = true;
    }

    private void OnHeaderPointerReleased(object sender, PointerRoutedEventArgs e)
    {
        if (!_headerPressed)
        {
            return;
        }
        bool wasDragging = _dragging;
        Point pos = e.GetCurrentPoint(_dragCoordSpace ?? _headerBar).Position;
        _headerPressed = false;
        _dragging = false;
        DetachDragCaptureHost(e.Pointer);
        if (wasDragging)
        {
            DragCompleted?.Invoke(this, pos);
            e.Handled = true;
        }
    }

    private void OnBottomResizePointerPressed(object sender, PointerRoutedEventArgs e)
    {
        if (_isFloating || _isCollapsed || !_allowDockedHeightResize) return;
        var pt = e.GetCurrentPoint(_dragCoordSpace ?? this);
        if (!pt.Properties.IsLeftButtonPressed) return;
        Activated?.Invoke(this);
        _resizingBottom = true;
        _bottomResizeStartY = pt.Position.Y;
        _bottomResizeStartHeight = double.IsNaN(Height) || Height <= 0 ? ActualHeight : Height;
        _bottomResizePill.Opacity = 0.85;
        _bottomResizeGrip.CapturePointer(e.Pointer);
        e.Handled = true;
    }

    private void OnBottomResizePointerMoved(object sender, PointerRoutedEventArgs e)
    {
        if (!_resizingBottom) return;
        Point pos = e.GetCurrentPoint(_dragCoordSpace ?? this).Position;
        double nh = Math.Clamp(_bottomResizeStartHeight + (pos.Y - _bottomResizeStartY), 136.0, Math.Max(180.0, _maxDockedResizeHeight));
        _customDockedHeight = nh;
        Height = nh;
        UpdateBodyScrollMode();
        e.Handled = true;
    }

    private void OnBottomResizePointerReleased(object sender, PointerRoutedEventArgs e)
    {
        if (!_resizingBottom) return;
        _resizingBottom = false;
        _bottomResizePill.Opacity = 0.0;
        _bottomResizeGrip.ReleasePointerCapture(e.Pointer);
        DockedHeightChanged?.Invoke(this, _customDockedHeight);
        e.Handled = true;
    }

    private void OnBottomResizeDoubleTapped(object sender, DoubleTappedRoutedEventArgs e)
    {
        if (_isFloating || _isCollapsed || !_allowDockedHeightResize) return;
        _customDockedHeight = null;
        Height = double.NaN;
        UpdateBodyScrollMode();
        DockedHeightChanged?.Invoke(this, null);
        e.Handled = true;
    }

    private void OnResizePointerPressed(object sender, PointerRoutedEventArgs e)
    {
        if (!_isFloating) return;
        var pt = e.GetCurrentPoint(_dragCoordSpace ?? this);
        if (!pt.Properties.IsLeftButtonPressed) return;
        Activated?.Invoke(this);
        _resizing = true;
        _resizeStartPos = pt.Position;
        _resizeStartWidth = double.IsNaN(Width) || Width <= 0 ? ActualWidth : Width;
        _resizeStartHeight = double.IsNaN(Height) || Height <= 0 ? ActualHeight : Height;
        _resizeGrip.CapturePointer(e.Pointer);
        e.Handled = true;
    }

    private void OnResizePointerMoved(object sender, PointerRoutedEventArgs e)
    {
        if (!_resizing) return;
        Point pos = e.GetCurrentPoint(_dragCoordSpace ?? this).Position;
        double nw = Math.Clamp(_resizeStartWidth + (pos.X - _resizeStartPos.X), 216.0, 420.0);
        double nh = Math.Clamp(_resizeStartHeight + (pos.Y - _resizeStartPos.Y), 180.0, 720.0);
        Width = nw;
        Height = nh;
        e.Handled = true;
    }

    private void OnResizePointerReleased(object sender, PointerRoutedEventArgs e)
    {
        if (!_resizing) return;
        _resizing = false;
        _resizeGrip.ReleasePointerCapture(e.Pointer);
        ResizeCompleted?.Invoke(this,
            double.IsNaN(Width) || Width <= 0 ? ActualWidth : Width,
            double.IsNaN(Height) || Height <= 0 ? ActualHeight : Height);
        e.Handled = true;
    }

    private static bool IsDescendantOfButton(DependencyObject? node)
    {
        while (node is not null)
        {
            if (node is Button)
            {
                return true;
            }
            node = VisualTreeHelper.GetParent(node);
        }
        return false;
    }
}
