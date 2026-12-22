using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using SaierWin.Models;
using SaierWin.Services;
using Windows.UI;

namespace SaierWin.Dialogs;

/// <summary>
/// Bounded native WinUI 3 parameter form dialog for declarative <c>.saierext</c> plugin actions
/// (ADR D20 Red Line #4), mirroring <c>PluginActionParameterSheet</c> on macOS.
/// </summary>
internal static class PluginActionDialog
{
    public static async Task ShowAsync(
        XamlRoot xamlRoot,
        PluginDto plugin,
        PluginActionDto action,
        StudioSession session)
    {
        var doubleValues = new Dictionary<string, double>();
        var intValues = new Dictionary<string, int>();
        var boolValues = new Dictionary<string, bool>();
        var stringValues = new Dictionary<string, string>();
        var colorValues = new Dictionary<string, double[]>();
        var resetControls = new List<Action>();
        bool resetting = false;

        var panel = new StackPanel { Spacing = 10, MinWidth = 360, Padding = new Thickness(0, 4, 8, 4) };
        if (!string.IsNullOrEmpty(action.Description))
        {
            panel.Children.Add(new TextBlock
            {
                Text = action.Description,
                FontSize = 11.5,
                Opacity = 0.72,
                TextWrapping = TextWrapping.Wrap,
            });
        }

        foreach (var param in action.Params)
        {
            var group = new StackPanel { Spacing = 4 };
            switch (param.Kind)
            {
                case "number":
                {
                    double lo = param.Min ?? 0.0;
                    double hi = Math.Max(lo + 0.001, param.Max ?? 1.0);
                    double step = Math.Max(0.001, param.Step ?? ((hi - lo) / 100.0));
                    double defVal = Math.Clamp(param.GetDefaultDouble(lo), lo, hi);
                    string unit = param.Unit ?? "";
                    string fmt = step >= 1.0 ? "0" : "0.##";
                    doubleValues[param.Id] = defVal;

                    var valText = new TextBlock
                    {
                        Text = $"{defVal.ToString(fmt)}{unit}",
                        FontSize = 11.5,
                        Opacity = 0.75,
                        HorizontalAlignment = HorizontalAlignment.Right,
                    };
                    var header = new Grid();
                    header.Children.Add(new TextBlock { Text = param.Label, FontSize = 12 });
                    header.Children.Add(valText);

                    var slider = new Slider
                    {
                        Minimum = lo,
                        Maximum = hi,
                        Value = defVal,
                        StepFrequency = step,
                    };
                    string pid = param.Id;
                    slider.ValueChanged += (_, e) =>
                    {
                        if (resetting) return;
                        doubleValues[pid] = e.NewValue;
                        valText.Text = $"{e.NewValue.ToString(fmt)}{unit}";
                    };
                    resetControls.Add(() =>
                    {
                        doubleValues[pid] = defVal;
                        slider.Value = defVal;
                        valText.Text = $"{defVal.ToString(fmt)}{unit}";
                    });
                    group.Children.Add(header);
                    group.Children.Add(slider);
                    break;
                }
                case "int":
                {
                    int lo = (int)Math.Round(param.Min ?? 0.0);
                    int hi = Math.Max(lo + 1, (int)Math.Round(param.Max ?? 100.0));
                    int defVal = Math.Clamp(param.GetDefaultInt(lo), lo, hi);
                    string unit = param.Unit ?? "";
                    intValues[param.Id] = defVal;

                    var valText = new TextBlock
                    {
                        Text = $"{defVal}{unit}",
                        FontSize = 11.5,
                        Opacity = 0.75,
                        HorizontalAlignment = HorizontalAlignment.Right,
                    };
                    var header = new Grid();
                    header.Children.Add(new TextBlock { Text = param.Label, FontSize = 12 });
                    header.Children.Add(valText);

                    var slider = new Slider
                    {
                        Minimum = lo,
                        Maximum = hi,
                        Value = defVal,
                        StepFrequency = 1.0,
                    };
                    string pid = param.Id;
                    slider.ValueChanged += (_, e) =>
                    {
                        if (resetting) return;
                        int v = (int)Math.Round(e.NewValue);
                        intValues[pid] = v;
                        valText.Text = $"{v}{unit}";
                    };
                    resetControls.Add(() =>
                    {
                        intValues[pid] = defVal;
                        slider.Value = defVal;
                        valText.Text = $"{defVal}{unit}";
                    });
                    group.Children.Add(header);
                    group.Children.Add(slider);
                    break;
                }
                case "bool":
                {
                    bool defVal = param.GetDefaultBool(false);
                    boolValues[param.Id] = defVal;
                    var sw = new ToggleSwitch { Header = param.Label, IsOn = defVal };
                    string pid = param.Id;
                    sw.Toggled += (_, _) =>
                    {
                        if (resetting) return;
                        boolValues[pid] = sw.IsOn;
                    };
                    resetControls.Add(() =>
                    {
                        boolValues[pid] = defVal;
                        sw.IsOn = defVal;
                    });
                    group.Children.Add(sw);
                    break;
                }
                case "enum":
                {
                    string fallbackOpt = param.Options.FirstOrDefault()?.Value ?? "";
                    string defVal = param.GetDefaultString(fallbackOpt);
                    stringValues[param.Id] = defVal;
                    group.Children.Add(new TextBlock { Text = param.Label, FontSize = 12 });
                    var combo = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
                    ComboBoxItem? defaultItem = null;
                    foreach (var opt in param.Options)
                    {
                        var item = new ComboBoxItem { Content = opt.Label, Tag = opt.Value };
                        combo.Items.Add(item);
                        if (opt.Value == defVal)
                        {
                            defaultItem = item;
                        }
                    }
                    if (defaultItem is not null)
                    {
                        combo.SelectedItem = defaultItem;
                    }
                    else if (combo.Items.Count > 0)
                    {
                        combo.SelectedIndex = 0;
                        if (combo.SelectedItem is ComboBoxItem firstItem && firstItem.Tag is string firstVal)
                        {
                            defVal = firstVal;
                            stringValues[param.Id] = firstVal;
                        }
                    }
                    string pid = param.Id;
                    var capturedDefault = defaultItem ?? (combo.Items.Count > 0 ? combo.Items[0] as ComboBoxItem : null);
                    combo.SelectionChanged += (_, _) =>
                    {
                        if (resetting) return;
                        if (combo.SelectedItem is ComboBoxItem sel && sel.Tag is string v)
                        {
                            stringValues[pid] = v;
                        }
                    };
                    resetControls.Add(() =>
                    {
                        stringValues[pid] = defVal;
                        if (capturedDefault is not null)
                        {
                            combo.SelectedItem = capturedDefault;
                        }
                    });
                    group.Children.Add(combo);
                    break;
                }
                case "color":
                {
                    double[] defRgba = param.GetDefaultColorRgba();
                    double[] curRgba = [defRgba[0], defRgba[1], defRgba[2], defRgba[3]];
                    colorValues[param.Id] = curRgba;

                    var swatch = new Border
                    {
                        Height = 20,
                        CornerRadius = new CornerRadius(4),
                        BorderThickness = new Thickness(1),
                        BorderBrush = new SolidColorBrush(Color.FromArgb(64, 128, 128, 128)),
                        Background = new SolidColorBrush(RgbaToColor(curRgba)),
                    };
                    group.Children.Add(new TextBlock { Text = param.Label, FontSize = 12 });
                    group.Children.Add(swatch);

                    string[] labels = ["R", "G", "B", "A"];
                    var channelSliders = new Slider[4];
                    var channelTexts = new TextBlock[4];
                    string pid = param.Id;
                    for (int c = 0; c < 4; c++)
                    {
                        int ch = c;
                        var chText = new TextBlock
                        {
                            Text = $"{curRgba[ch]:0.00}",
                            FontSize = 11,
                            Opacity = 0.72,
                            Width = 36,
                            TextAlignment = TextAlignment.Right,
                            VerticalAlignment = VerticalAlignment.Center,
                        };
                        var chSlider = new Slider
                        {
                            Minimum = 0.0,
                            Maximum = 1.0,
                            Value = curRgba[ch],
                            StepFrequency = 0.01,
                        };
                        chSlider.ValueChanged += (_, e) =>
                        {
                            if (resetting) return;
                            curRgba[ch] = Math.Clamp(e.NewValue, 0.0, 1.0);
                            colorValues[pid] = curRgba;
                            chText.Text = $"{curRgba[ch]:0.00}";
                            swatch.Background = new SolidColorBrush(RgbaToColor(curRgba));
                        };
                        var row = new Grid { ColumnSpacing = 8 };
                        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(16) });
                        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(40) });
                        var lbl = new TextBlock { Text = labels[ch], FontSize = 11, VerticalAlignment = VerticalAlignment.Center };
                        Grid.SetColumn(lbl, 0);
                        Grid.SetColumn(chSlider, 1);
                        Grid.SetColumn(chText, 2);
                        row.Children.Add(lbl);
                        row.Children.Add(chSlider);
                        row.Children.Add(chText);
                        group.Children.Add(row);
                        channelSliders[ch] = chSlider;
                        channelTexts[ch] = chText;
                    }
                    resetControls.Add(() =>
                    {
                        for (int ch = 0; ch < 4; ch++)
                        {
                            curRgba[ch] = defRgba[ch];
                            channelSliders[ch].Value = defRgba[ch];
                            channelTexts[ch].Text = $"{defRgba[ch]:0.00}";
                        }
                        colorValues[pid] = curRgba;
                        swatch.Background = new SolidColorBrush(RgbaToColor(curRgba));
                    });
                    break;
                }
                case "text":
                {
                    string defVal = param.GetDefaultString("");
                    int maxLen = Math.Clamp((int)Math.Round(param.Max ?? 128.0), 1, 256);
                    stringValues[param.Id] = defVal;
                    group.Children.Add(new TextBlock { Text = param.Label, FontSize = 12 });
                    var tb = new TextBox
                    {
                        Text = defVal,
                        MaxLength = maxLen,
                        PlaceholderText = param.Label,
                    };
                    string pid = param.Id;
                    tb.TextChanged += (_, _) =>
                    {
                        if (resetting) return;
                        stringValues[pid] = tb.Text;
                    };
                    resetControls.Add(() =>
                    {
                        stringValues[pid] = defVal;
                        tb.Text = defVal;
                    });
                    group.Children.Add(tb);
                    break;
                }
                default:
                    continue;
            }

            if (!string.IsNullOrEmpty(param.Description))
            {
                group.Children.Add(new TextBlock
                {
                    Text = param.Description,
                    FontSize = 11,
                    Opacity = 0.68,
                    TextWrapping = TextWrapping.Wrap,
                });
            }
            panel.Children.Add(group);
        }

        var resetBtn = new Button
        {
            Content = "重置默认",
            Margin = new Thickness(0, 4, 0, 0),
        };
        resetBtn.Click += (_, _) =>
        {
            resetting = true;
            try
            {
                foreach (var fn in resetControls) fn();
            }
            finally
            {
                resetting = false;
            }
        };
        panel.Children.Add(resetBtn);

        var dialog = new ContentDialog
        {
            XamlRoot = xamlRoot,
            Title = $"{action.Label} · {plugin.Name}",
            Content = new ScrollViewer { MaxHeight = 420, Content = panel },
            PrimaryButtonText = "运行",
            CloseButtonText = "取消",
            DefaultButton = ContentDialogButton.Primary,
        };

        if (await dialog.ShowAsync() == ContentDialogResult.Primary)
        {
            var payload = new Dictionary<string, object?>();
            foreach (var param in action.Params)
            {
                switch (param.Kind)
                {
                    case "number":
                        payload[param.Id] = doubleValues.GetValueOrDefault(param.Id, param.GetDefaultDouble(param.Min ?? 0.0));
                        break;
                    case "int":
                        payload[param.Id] = intValues.GetValueOrDefault(param.Id, param.GetDefaultInt((int)Math.Round(param.Min ?? 0.0)));
                        break;
                    case "bool":
                        payload[param.Id] = boolValues.GetValueOrDefault(param.Id, param.GetDefaultBool(false));
                        break;
                    case "enum":
                        payload[param.Id] = stringValues.GetValueOrDefault(param.Id, param.GetDefaultString(param.Options.FirstOrDefault()?.Value ?? ""));
                        break;
                    case "color":
                        var rgba = colorValues.GetValueOrDefault(param.Id, param.GetDefaultColorRgba());
                        payload[param.Id] = new[] { rgba[0], rgba[1], rgba[2], rgba[3] };
                        break;
                    case "text":
                        payload[param.Id] = stringValues.GetValueOrDefault(param.Id, param.GetDefaultString(""));
                        break;
                }
            }
            session.RunPluginAction(plugin.Id, action.Id, payload);
        }
    }

    private static Color RgbaToColor(double[] rgba) => Color.FromArgb(
        (byte)Math.Clamp(Math.Round(rgba[3] * 255.0), 0.0, 255.0),
        (byte)Math.Clamp(Math.Round(rgba[0] * 255.0), 0.0, 255.0),
        (byte)Math.Clamp(Math.Round(rgba[1] * 255.0), 0.0, 255.0),
        (byte)Math.Clamp(Math.Round(rgba[2] * 255.0), 0.0, 255.0));
}
