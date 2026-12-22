using System.Globalization;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.System;
using Windows.UI;

namespace SaierWin.Controls;

/// <summary>
/// Compact 22px Fluent 2 filled numeric slider inspired by SAI2's high-density parameter bars.
/// Supports horizontal drag anywhere on the track, wheel step nudging, and double-tap inline edit.
/// </summary>
public sealed partial class CompactValueSlider : Grid
{
    private readonly Border _well;
    private readonly Canvas _fillHost;
    private readonly Border _fillBar;
    private readonly Border _edgeLine;
    private readonly TextBlock _labelText;
    private readonly TextBlock _valueText;
    private readonly TextBox _editBox;

    private string _label = "";
    private double _minimum;
    private double _maximum = 100.0;
    private double _value;
    private double _step = 1.0;
    private string _suffix = "";
    private int _decimalPlaces;
    private double _nonlinearPower = 1.0;
    private Func<double, string>? _customFormatter;

    private bool _dragging;
    private bool _hovered;
    private bool _editing;
    private double _lastFillHostW = -1.0;
    private double _lastFillHostH = -1.0;
    private double _lastFillW = -1.0;

    public string Label
    {
        get => _label;
        set
        {
            _label = value ?? "";
            _labelText.Text = _label;
        }
    }

    public double Minimum
    {
        get => _minimum;
        set
        {
            _minimum = value;
            UpdateVisuals();
        }
    }

    public double Maximum
    {
        get => _maximum;
        set
        {
            _maximum = Math.Max(value, _minimum + 0.0001);
            UpdateVisuals();
        }
    }

    public double Value
    {
        get => _value;
        set
        {
            double clamped = ClampAndSnap(value);
            if (Math.Abs(_value - clamped) < 1e-6)
            {
                UpdateVisuals();
                return;
            }
            _value = clamped;
            UpdateVisuals();
        }
    }

    public double Step
    {
        get => _step;
        set => _step = value > 0 ? value : 1.0;
    }

    public string Suffix
    {
        get => _suffix;
        set
        {
            _suffix = value ?? "";
            UpdateVisuals();
        }
    }

    public int DecimalPlaces
    {
        get => _decimalPlaces;
        set
        {
            _decimalPlaces = Math.Clamp(value, 0, 3);
            UpdateVisuals();
        }
    }

    public double NonlinearPower
    {
        get => _nonlinearPower;
        set
        {
            _nonlinearPower = value > 0.1 ? value : 1.0;
            UpdateVisuals();
        }
    }

    public Func<double, string>? CustomFormatter
    {
        get => _customFormatter;
        set
        {
            _customFormatter = value;
            UpdateVisuals();
        }
    }

    /// <summary>
    /// Fired only on interactive user edits (drag, wheel, or inline commit), never on programmatic <see cref="Value"/> sets.
    /// </summary>
    public event Action<double>? ValueChanged;

    public CompactValueSlider()
    {
        Height = 22;
        MinWidth = 72;

        _well = new Border
        {
            CornerRadius = new CornerRadius(4),
            BorderThickness = new Thickness(1),
            IsHitTestVisible = true,
        };

        var inner = new Grid();

        _fillHost = new Canvas
        {
            Clip = new RectangleGeometry(),
            IsHitTestVisible = false,
        };
        _fillBar = new Border
        {
            CornerRadius = new CornerRadius(3, 0, 0, 3),
            Opacity = 0.14,
            IsHitTestVisible = false,
            Visibility = Visibility.Collapsed,
        };
        _edgeLine = new Border
        {
            Height = 2,
            CornerRadius = new CornerRadius(0, 1, 0, 3),
            Opacity = 0.72,
            IsHitTestVisible = false,
            Visibility = Visibility.Collapsed,
        };
        _fillHost.Children.Add(_fillBar);
        _fillHost.Children.Add(_edgeLine);
        inner.Children.Add(_fillHost);

        var textGrid = new Grid
        {
            Padding = new Thickness(7, 0, 7, 0),
            IsHitTestVisible = false,
        };
        textGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        textGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        _labelText = new TextBlock
        {
            FontSize = 11,
            Opacity = 0.84,
            VerticalAlignment = VerticalAlignment.Center,
            TextTrimming = TextTrimming.CharacterEllipsis,
        };
        _valueText = new TextBlock
        {
            FontSize = 10.5,
            FontFamily = new FontFamily("Cascadia Mono, Consolas"),
            Opacity = 0.88,
            VerticalAlignment = VerticalAlignment.Center,
            Margin = new Thickness(6, 0, 0, 0),
        };
        Grid.SetColumn(_valueText, 1);
        textGrid.Children.Add(_labelText);
        textGrid.Children.Add(_valueText);
        inner.Children.Add(textGrid);

        _editBox = new TextBox
        {
            Visibility = Visibility.Collapsed,
            FontSize = 11,
            FontFamily = new FontFamily("Cascadia Mono, Consolas"),
            Padding = new Thickness(6, 0, 6, 0),
            MinHeight = 20,
            Height = 20,
            VerticalAlignment = VerticalAlignment.Center,
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(3),
        };
        _editBox.KeyDown += OnEditBoxKeyDown;
        _editBox.LostFocus += (_, _) => CommitInlineEdit();
        inner.Children.Add(_editBox);

        _well.Child = inner;
        Children.Add(_well);

        _fillHost.SizeChanged += (_, _) => UpdateFillGeometry();
        ActualThemeChanged += (_, _) => ApplyThemeBrushes();
        PointerEntered += (_, _) => { _hovered = true; ApplyFillEmphasis(); };
        PointerExited += (_, _) => { _hovered = false; ApplyFillEmphasis(); };
        PointerPressed += OnSliderPointerPressed;
        PointerMoved += OnSliderPointerMoved;
        PointerReleased += OnSliderPointerReleased;
        PointerCanceled += OnSliderPointerReleased;
        PointerCaptureLost += OnSliderPointerReleased;
        PointerWheelChanged += OnSliderPointerWheelChanged;
        DoubleTapped += OnSliderDoubleTapped;

        ApplyThemeBrushes();
        UpdateVisuals();
    }

    private void ApplyThemeBrushes()
    {
        string themeKey = ActualTheme == ElementTheme.Dark ? "Dark" : "Light";
        Brush? wellBrush = LookupThemeBrush(themeKey, "StudioWellBg");
        Brush? borderBrush = LookupThemeBrush(themeKey, "StudioBorderBrush");
        Brush? accentBrush = Application.Current.Resources.TryGetValue("AccentFillColorDefaultBrush", out object? ab) && ab is Brush b
            ? b
            : new SolidColorBrush(Color.FromArgb(255, 37, 99, 235));

        if (wellBrush is not null) _well.Background = wellBrush;
        if (borderBrush is not null) _well.BorderBrush = borderBrush;
        _fillBar.Background = accentBrush;
        _edgeLine.Background = accentBrush;
        ApplyFillEmphasis();
    }

    private void ApplyFillEmphasis()
    {
        _fillBar.Opacity = (_dragging || _hovered) ? 0.22 : 0.14;
        _edgeLine.Opacity = _dragging ? 0.95 : (_hovered ? 0.85 : 0.68);
    }

    private static Brush? LookupThemeBrush(string themeKey, string key)
    {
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

    private double ClampAndSnap(double raw)
    {
        double clamped = Math.Clamp(raw, _minimum, _maximum);
        if (_step > 0)
        {
            double steps = Math.Round((clamped - _minimum) / _step);
            clamped = Math.Clamp(_minimum + steps * _step, _minimum, _maximum);
        }
        return clamped;
    }

    private double ValueToNormalized(double value)
    {
        double span = Math.Max(0.0001, _maximum - _minimum);
        double linear = Math.Clamp((value - _minimum) / span, 0.0, 1.0);
        if (Math.Abs(_nonlinearPower - 1.0) < 1e-3) return linear;
        return Math.Pow(linear, 1.0 / _nonlinearPower);
    }

    private double NormalizedToValue(double norm)
    {
        double n = Math.Clamp(norm, 0.0, 1.0);
        double curved = Math.Abs(_nonlinearPower - 1.0) < 1e-3 ? n : Math.Pow(n, _nonlinearPower);
        return ClampAndSnap(_minimum + curved * (_maximum - _minimum));
    }

    private string FormatValue()
    {
        if (_customFormatter is not null)
        {
            return _customFormatter(_value);
        }
        string num = _decimalPlaces == 0
            ? Math.Round(_value).ToString("0", CultureInfo.InvariantCulture)
            : _value.ToString($"F{_decimalPlaces}", CultureInfo.InvariantCulture);
        return string.IsNullOrEmpty(_suffix) ? num : $"{num}{_suffix}";
    }

    private void UpdateVisuals()
    {
        string formatted = FormatValue();
        if (_valueText.Text != formatted)
        {
            _valueText.Text = formatted;
        }
        UpdateFillGeometry();
    }

    private void UpdateFillGeometry()
    {
        double w = Math.Max(0.0, _fillHost.ActualWidth);
        double h = Math.Max(0.0, _fillHost.ActualHeight);
        if (w <= 0.0 || h <= 0.0)
        {
            if (_fillBar.Visibility != Visibility.Collapsed) _fillBar.Visibility = Visibility.Collapsed;
            if (_edgeLine.Visibility != Visibility.Collapsed) _edgeLine.Visibility = Visibility.Collapsed;
            _lastFillHostW = w;
            _lastFillHostH = h;
            _lastFillW = -1.0;
            return;
        }

        bool sizeChanged = Math.Abs(w - _lastFillHostW) > 1e-3 || Math.Abs(h - _lastFillHostH) > 1e-3;
        if (sizeChanged && _fillHost.Clip is RectangleGeometry clip)
        {
            clip.Rect = new Windows.Foundation.Rect(0, 0, w, h);
        }

        double norm = ValueToNormalized(_value);
        double fillW = Math.Clamp(w * norm, 0.0, w);
        bool fillChanged = Math.Abs(fillW - _lastFillW) > 1e-3;
        if (!sizeChanged && !fillChanged)
        {
            return;
        }

        _lastFillHostW = w;
        _lastFillHostH = h;
        _lastFillW = fillW;

        Canvas.SetLeft(_fillBar, 0);
        Canvas.SetTop(_fillBar, 0);
        _fillBar.Width = fillW;
        _fillBar.Height = h;
        _fillBar.Visibility = fillW > 0.1 ? Visibility.Visible : Visibility.Collapsed;

        Canvas.SetLeft(_edgeLine, 0);
        Canvas.SetTop(_edgeLine, Math.Max(0.0, h - 2.0));
        _edgeLine.Width = fillW;
        _edgeLine.Visibility = fillW >= 2.0 ? Visibility.Visible : Visibility.Collapsed;
    }

    private void SetFromPointerX(double x)
    {
        double hostW = _fillHost.ActualWidth > 1.0 ? _fillHost.ActualWidth : Math.Max(1.0, ActualWidth - 2.0);
        double usableW = Math.Max(1.0, hostW - 2.0);
        double norm = Math.Clamp((x - 2.0) / usableW, 0.0, 1.0);
        double next = NormalizedToValue(norm);
        if (Math.Abs(next - _value) > 1e-6)
        {
            _value = next;
            UpdateVisuals();
            ValueChanged?.Invoke(_value);
        }
    }

    private void OnSliderPointerPressed(object sender, PointerRoutedEventArgs e)
    {
        if (_editing) return;
        var pt = e.GetCurrentPoint(this);
        if (!pt.Properties.IsLeftButtonPressed) return;
        if (!CapturePointer(e.Pointer)) return;
        _dragging = true;
        ApplyFillEmphasis();
        SetFromPointerX(pt.Position.X);
        e.Handled = true;
    }

    private void OnSliderPointerMoved(object sender, PointerRoutedEventArgs e)
    {
        if (!_dragging) return;
        SetFromPointerX(e.GetCurrentPoint(this).Position.X);
        e.Handled = true;
    }

    private void OnSliderPointerReleased(object sender, PointerRoutedEventArgs e)
    {
        if (!_dragging) return;
        _dragging = false;
        ApplyFillEmphasis();
        ReleasePointerCapture(e.Pointer);
        e.Handled = true;
    }

    private void OnSliderPointerWheelChanged(object sender, PointerRoutedEventArgs e)
    {
        if (_editing) return;
        int delta = e.GetCurrentPoint(this).Properties.MouseWheelDelta;
        if (delta == 0) return;
        double mult = e.KeyModifiers.HasFlag(VirtualKeyModifiers.Shift) ? 5.0 : 1.0;
        double next = ClampAndSnap(_value + Math.Sign(delta) * _step * mult);
        if (Math.Abs(next - _value) > 1e-6)
        {
            _value = next;
            UpdateVisuals();
            ValueChanged?.Invoke(_value);
        }
        e.Handled = true;
    }

    private void OnSliderDoubleTapped(object sender, DoubleTappedRoutedEventArgs e)
    {
        _dragging = false;
        _editing = true;
        _editBox.Text = _decimalPlaces == 0
            ? Math.Round(_value).ToString("0", CultureInfo.InvariantCulture)
            : _value.ToString($"F{_decimalPlaces}", CultureInfo.InvariantCulture);
        _editBox.Visibility = Visibility.Visible;
        _editBox.Focus(FocusState.Programmatic);
        _editBox.SelectAll();
        e.Handled = true;
    }

    private void OnEditBoxKeyDown(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key == VirtualKey.Enter)
        {
            CommitInlineEdit();
            e.Handled = true;
        }
        else if (e.Key == VirtualKey.Escape)
        {
            _editing = false;
            _editBox.Visibility = Visibility.Collapsed;
            e.Handled = true;
        }
    }

    private void CommitInlineEdit()
    {
        if (!_editing) return;
        _editing = false;
        _editBox.Visibility = Visibility.Collapsed;
        string raw = _editBox.Text.Trim().TrimEnd('%');
        if (double.TryParse(raw, NumberStyles.Float, CultureInfo.InvariantCulture, out double parsed))
        {
            double next = ClampAndSnap(parsed);
            if (Math.Abs(next - _value) > 1e-6)
            {
                _value = next;
                UpdateVisuals();
                ValueChanged?.Invoke(_value);
            }
        }
    }
}
