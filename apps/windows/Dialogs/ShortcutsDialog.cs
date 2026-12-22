using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace SaierWin.Dialogs;

/// <summary>
/// Clean, scannable keyboard shortcut reference dialog for WinUI 3 Saier Studio.
/// </summary>
internal static class ShortcutsDialog
{
    private static readonly (string Category, (string Key, string Action)[] Items)[] Sections =
    [
        ("绘制与工具", [
            ("B / P / E", "钢笔 / 铅笔 / 橡皮"),
            ("I / G / T", "吸管 / 油漆桶 / 文字"),
            ("M / L / W", "矩形选区 / 套索 / 魔棒"),
            ("[ / ]", "缩小 / 放大笔刷直径"),
            ("Ctrl + Alt + 左右拖动", "画布上实时缩放笔径"),
            ("画布右键 / 笔侧键", "快速吸色"),
            ("X / C", "互换前背景色 / 透明色擦除"),
        ]),
        ("画布与视图", [
            ("Space + 拖动 / 中键", "临时抓手平移画布"),
            ("Alt + Space + 拖动", "平滑旋转画布"),
            ("Ctrl + Space + 拖动", "平滑缩放画布"),
            ("滚轮", "以指针为中心缩放"),
            ("Ctrl + 0 / Home", "适应画布并居中"),
            ("Ctrl + 1", "实际像素 (100%)"),
            ("H / R", "水平翻转视图 / 角度归零"),
            ("Tab / Esc", "切换 / 退出专注模式（隐藏侧栏）"),
            ("F5 / F6", "显示或隐藏左侧栏 / 右侧栏"),
        ]),
        ("编辑与文件", [
            ("Ctrl + Z / Ctrl + Y", "撤销 / 重做（支持 Ctrl+Shift+Z）"),
            ("Delete / Backspace", "清空当前图层或选区"),
            ("Ctrl + T", "自由变换"),
            ("Ctrl + A / Ctrl + D", "全选 / 取消选区"),
            ("Ctrl + S / Ctrl + Shift + S", "保存 / 另存为 (.saier)"),
        ]),
    ];

    public static async Task ShowAsync(XamlRoot xamlRoot)
    {
        var stack = new StackPanel { Spacing = 12, MinWidth = 420 };
        foreach (var (category, items) in Sections)
        {
            stack.Children.Add(new TextBlock
            {
                Text = category,
                FontSize = 12.5,
                FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
                Opacity = 0.9,
            });
            var grid = new Grid { RowSpacing = 5, ColumnSpacing = 12 };
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(168) });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            for (int i = 0; i < items.Length; i++)
            {
                grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
                var keyBadge = new Border
                {
                    Padding = new Thickness(7, 2, 7, 2),
                    CornerRadius = new CornerRadius(4),
                    HorizontalAlignment = HorizontalAlignment.Left,
                    Background = Application.Current.Resources.TryGetValue("StudioChromeBg", out object? bg) && bg is Brush b ? b : null,
                    Child = new TextBlock
                    {
                        Text = items[i].Key,
                        FontFamily = new FontFamily("Consolas"),
                        FontSize = 11,
                    },
                };
                var desc = new TextBlock
                {
                    Text = items[i].Action,
                    FontSize = 12,
                    Opacity = 0.82,
                    VerticalAlignment = VerticalAlignment.Center,
                };
                Grid.SetRow(keyBadge, i);
                Grid.SetColumn(keyBadge, 0);
                Grid.SetRow(desc, i);
                Grid.SetColumn(desc, 1);
                grid.Children.Add(keyBadge);
                grid.Children.Add(desc);
            }
            stack.Children.Add(grid);
        }

        var dialog = new ContentDialog
        {
            XamlRoot = xamlRoot,
            Title = "快捷键速查",
            Content = new ScrollViewer { Content = stack, MaxHeight = 460 },
            CloseButtonText = "关闭",
        };
        await dialog.ShowAsync();
    }
}
