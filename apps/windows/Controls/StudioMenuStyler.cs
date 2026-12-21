using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;

namespace SaierWin.Controls;

/// <summary>
/// Recursively assigns consistent Fluent 2 semantic icons to WinUI 3 <see cref="MenuBar"/>,
/// <see cref="MenuFlyout"/>, and <see cref="MenuFlyoutSubItem"/> entries.
/// Skips <see cref="ToggleMenuFlyoutItem"/> so native checkmarks are never overwritten.
/// </summary>
internal static class StudioMenuStyler
{
    public static void ApplyToMenuBar(MenuBar? menuBar, bool isDark)
    {
        if (menuBar is null) return;
        foreach (var barItem in menuBar.Items)
        {
            ApplyToItems(barItem.Items, isDark);
        }
    }

    public static void ApplyToFlyout(FlyoutBase? flyout, bool isDark)
    {
        if (flyout is MenuFlyout mf)
        {
            ApplyToItems(mf.Items, isDark);
        }
    }

    public static void ApplyToItems(IList<MenuFlyoutItemBase> items, bool isDark)
    {
        foreach (var item in items)
        {
            if (item is ToggleMenuFlyoutItem || item is MenuFlyoutSeparator)
            {
                continue;
            }

            if (item is MenuFlyoutSubItem subItem)
            {
                if (ResolveIcon(subItem.Text) is { } subSpec)
                {
                    subItem.Icon = StudioSemanticPalette.CreateMenuIcon(subSpec.Glyph, subSpec.Role, isDark);
                }
                ApplyToItems(subItem.Items, isDark);
                continue;
            }

            if (item is MenuFlyoutItem menuItem && ResolveIcon(menuItem.Text) is { } spec)
            {
                menuItem.Icon = StudioSemanticPalette.CreateMenuIcon(spec.Glyph, spec.Role, isDark);
            }
        }
    }

    private static (string Glyph, StudioSemanticRole Role)? ResolveIcon(string? rawText)
    {
        if (string.IsNullOrWhiteSpace(rawText)) return null;
        string text = rawText.Trim();

        // App menu & Help
        if (text.StartsWith("关于云绘", StringComparison.Ordinal)) return ("\uE946", StudioSemanticRole.Primary);
        if (text.StartsWith("检查更新", StringComparison.Ordinal)) return ("\uE895", StudioSemanticRole.Positive);
        if (text.StartsWith("欢迎页与最近画稿", StringComparison.Ordinal)) return ("\uE80F", StudioSemanticRole.Media);
        if (text.StartsWith("工作室设置", StringComparison.Ordinal)) return ("\uE713", StudioSemanticRole.Primary);
        if (text.StartsWith("快捷键速查", StringComparison.Ordinal)) return ("\uE765", StudioSemanticRole.Layer);
        if (text.StartsWith("在线使用文档", StringComparison.Ordinal)) return ("\uE8F1", StudioSemanticRole.Media);
        if (text.StartsWith("反馈问题", StringComparison.Ordinal)) return ("\uEBE8", StudioSemanticRole.Amber);
        if (text.StartsWith("打开数据与日志目录", StringComparison.Ordinal)) return ("\uE8B7", StudioSemanticRole.Amber);
        if (text.StartsWith("退出", StringComparison.Ordinal)) return ("\uE7E8", StudioSemanticRole.Danger);

        // File
        if (text.StartsWith("新建画布", StringComparison.Ordinal) || text.StartsWith("新建自定义画布", StringComparison.Ordinal))
            return ("\uE710", StudioSemanticRole.Positive);
        if (text.StartsWith("打开工程", StringComparison.Ordinal)) return ("\uE8E5", StudioSemanticRole.Media);
        if (text.StartsWith("导入", StringComparison.Ordinal)) return ("\uE8B5", StudioSemanticRole.Media);
        if (text.StartsWith("保存", StringComparison.Ordinal)
            || text.StartsWith("另存为", StringComparison.Ordinal)
            || text.StartsWith("存为自定义预设", StringComparison.Ordinal))
            return ("\uE74E", StudioSemanticRole.Positive);
        if (text.StartsWith("导出延时摄影", StringComparison.Ordinal)) return ("\uE714", StudioSemanticRole.Orange);
        if (text.StartsWith("导出", StringComparison.Ordinal)) return ("\uEDE1", StudioSemanticRole.Orange);

        // Edit
        if (text.StartsWith("撤销", StringComparison.Ordinal)) return ("\uE7A7", StudioSemanticRole.Neutral);
        if (text.StartsWith("重做", StringComparison.Ordinal)) return ("\uE7A6", StudioSemanticRole.Neutral);
        if (text.StartsWith("剪切", StringComparison.Ordinal)) return ("\uE8C6", StudioSemanticRole.Neutral);
        if (text.StartsWith("复制图层", StringComparison.Ordinal)) return ("\uE8C8", StudioSemanticRole.Media);
        if (text.StartsWith("复制", StringComparison.Ordinal)) return ("\uE8C8", StudioSemanticRole.Neutral);
        if (text.StartsWith("粘贴", StringComparison.Ordinal)) return ("\uE77F", StudioSemanticRole.Neutral);
        if (text.StartsWith("清空图层", StringComparison.Ordinal)) return ("\uE75C", StudioSemanticRole.Rose);
        if (text.StartsWith("自由变换", StringComparison.Ordinal)) return ("\uE740", StudioSemanticRole.Primary);
        if (text.StartsWith("AI 线稿清理", StringComparison.Ordinal)) return ("\uE734", StudioSemanticRole.View);
        if (text.StartsWith("当前层矢量化", StringComparison.Ordinal)) return ("\uEC4E", StudioSemanticRole.Primary);

        // Image
        if (text.StartsWith("调整画布尺寸", StringComparison.Ordinal)) return ("\uE799", StudioSemanticRole.Layer);
        if (text.StartsWith("裁剪至选区", StringComparison.Ordinal)) return ("\uE7A8", StudioSemanticRole.Layer);
        if (text.StartsWith("画布水平翻转", StringComparison.Ordinal) || text.StartsWith("画布垂直翻转", StringComparison.Ordinal))
            return ("\uE8AB", StudioSemanticRole.View);
        if (text.StartsWith("顺时针旋转", StringComparison.Ordinal)) return ("\uE7AD", StudioSemanticRole.View);
        if (text.StartsWith("烘干", StringComparison.Ordinal)) return ("\uE706", StudioSemanticRole.Amber);

        // Layers
        if (text.StartsWith("新建栅格图层", StringComparison.Ordinal)) return ("\uE710", StudioSemanticRole.Positive);
        if (text.StartsWith("新建矢量图层", StringComparison.Ordinal)) return ("\uEC4E", StudioSemanticRole.Primary);
        if (text.StartsWith("新建图层组", StringComparison.Ordinal)) return ("\uE8B7", StudioSemanticRole.Amber);
        if (text.StartsWith("新建文字图层", StringComparison.Ordinal)) return ("\uE8D2", StudioSemanticRole.Neutral);
        if (text.StartsWith("新建尺子图层", StringComparison.Ordinal)) return ("\uECC6", StudioSemanticRole.View);
        if (text.StartsWith("新建调整图层", StringComparison.Ordinal)) return ("\uE790", StudioSemanticRole.Color);
        if (text.StartsWith("重命名图层", StringComparison.Ordinal)) return ("\uE8AC", StudioSemanticRole.Neutral);
        if (text.StartsWith("向下合并", StringComparison.Ordinal)) return ("\uE81E", StudioSemanticRole.Layer);
        if (text.StartsWith("添加 / 移除蒙版", StringComparison.Ordinal)) return ("\uE727", StudioSemanticRole.Color);
        if (text.StartsWith("删除", StringComparison.Ordinal)) return ("\uE74D", StudioSemanticRole.Danger);

        // Ruler sub-items
        if (text.Contains("透视", StringComparison.Ordinal)
            || text.Contains("平行线尺子", StringComparison.Ordinal)
            || text.Contains("椭圆尺子", StringComparison.Ordinal)
            || text.Contains("同心圆尺子", StringComparison.Ordinal)
            || text.Contains("辐射线尺子", StringComparison.Ordinal))
            return ("\uECC6", StudioSemanticRole.View);

        // Selection
        if (text.StartsWith("全选", StringComparison.Ordinal)) return ("\uE8B3", StudioSemanticRole.Layer);
        if (text.StartsWith("取消选区", StringComparison.Ordinal)) return ("\uE8E6", StudioSemanticRole.Neutral);
        if (text.StartsWith("反选", StringComparison.Ordinal)) return ("\uE8AB", StudioSemanticRole.Layer);
        if (text.StartsWith("按图层不透明度创建选区", StringComparison.Ordinal)) return ("\uE721", StudioSemanticRole.Layer);
        if (text.StartsWith("扩展", StringComparison.Ordinal)) return ("\uE740", StudioSemanticRole.Media);
        if (text.StartsWith("收缩", StringComparison.Ordinal)) return ("\uE73F", StudioSemanticRole.Media);
        if (text.StartsWith("羽化", StringComparison.Ordinal)) return ("\uE9CA", StudioSemanticRole.Media);
        if (text.StartsWith("填充选区", StringComparison.Ordinal)) return ("\uE790", StudioSemanticRole.Color);
        if (text.StartsWith("描边选区", StringComparison.Ordinal)) return ("\uE70F", StudioSemanticRole.Primary);

        // Filters & adjustments
        if (text.StartsWith("色相 / 饱和度", StringComparison.Ordinal)
            || text.StartsWith("亮度 / 对比度", StringComparison.Ordinal)
            || text.StartsWith("色阶", StringComparison.Ordinal)
            || text.StartsWith("渐变映射预设", StringComparison.Ordinal)
            || text == "落日余晖" || text == "赛博蓝紫" || text == "单色版画")
            return ("\uE790", StudioSemanticRole.Color);
        if (text == "反相") return ("\uE793", StudioSemanticRole.Color);
        if (text.StartsWith("高斯模糊", StringComparison.Ordinal)
            || text.StartsWith("轮廓描边", StringComparison.Ordinal)
            || text.StartsWith("投影", StringComparison.Ordinal)
            || text.StartsWith("胶片颗粒", StringComparison.Ordinal)
            || text.StartsWith("色差偏移", StringComparison.Ordinal)
            || text.StartsWith("网点半色调", StringComparison.Ordinal))
            return ("\uE9CA", StudioSemanticRole.Color);
        if (text.StartsWith("扩展与线稿动作", StringComparison.Ordinal)) return ("\uEA86", StudioSemanticRole.Positive);

        // View
        if (text.StartsWith("适应画布", StringComparison.Ordinal)) return ("\uE740", StudioSemanticRole.View);
        if (text.StartsWith("实际像素", StringComparison.Ordinal)) return ("\uE9A6", StudioSemanticRole.View);
        if (text.StartsWith("水平翻转视图", StringComparison.Ordinal)) return ("\uE8AB", StudioSemanticRole.View);
        if (text.StartsWith("重置视图旋转", StringComparison.Ordinal)) return ("\uE777", StudioSemanticRole.Neutral);
        if (text.StartsWith("切换网格", StringComparison.Ordinal)) return ("\uE80A", StudioSemanticRole.View);
        if (text.StartsWith("对称辅助", StringComparison.Ordinal)
            || text.StartsWith("水平对称", StringComparison.Ordinal)
            || text.StartsWith("垂直对称", StringComparison.Ordinal)
            || text.StartsWith("四象限对称", StringComparison.Ordinal)
            || text.StartsWith("径向对称", StringComparison.Ordinal))
            return ("\uE8AB", StudioSemanticRole.View);
        if (text.StartsWith("分屏明度预览", StringComparison.Ordinal)
            || text.StartsWith("画布预览", StringComparison.Ordinal)
            || text.StartsWith("镜像对照", StringComparison.Ordinal))
            return ("\uE89F", StudioSemanticRole.View);
        if (text.StartsWith("切换灰度检查", StringComparison.Ordinal)) return ("\uE793", StudioSemanticRole.Neutral);
        if (text.StartsWith("专注模式", StringComparison.Ordinal)) return ("\uE740", StudioSemanticRole.Primary);

        // Window, layout & dock panel menus
        if (text.StartsWith("面板显示", StringComparison.Ordinal) || text.StartsWith("停靠到", StringComparison.Ordinal))
            return ("\uE8A9", StudioSemanticRole.Layer);
        if (text.StartsWith("工作区预设", StringComparison.Ordinal) || text.StartsWith("自定义布局", StringComparison.Ordinal))
            return ("\uE737", StudioSemanticRole.Layer);
        if (text.StartsWith("初始布局与外观引导", StringComparison.Ordinal)) return ("\uE897", StudioSemanticRole.Primary);
        if (text.StartsWith("参考图浮窗", StringComparison.Ordinal)) return ("\uE91B", StudioSemanticRole.Media);
        if (text.StartsWith("逐帧动画时间轴", StringComparison.Ordinal)) return ("\uE714", StudioSemanticRole.Orange);
        if (text.StartsWith("延时摄影回放", StringComparison.Ordinal)) return ("\uE768", StudioSemanticRole.View);
        if (text.StartsWith("开启 / 停止延时录制", StringComparison.Ordinal)) return ("\uE7C8", StudioSemanticRole.Danger);
        if (text.StartsWith("切换浮窗模式", StringComparison.Ordinal)) return ("\uE8A7", StudioSemanticRole.View);
        if (text.StartsWith("隐藏此面板", StringComparison.Ordinal)) return ("\uED1A", StudioSemanticRole.Neutral);

        // Brush shelf flyout
        if (text.StartsWith("新建笔刷分类", StringComparison.Ordinal)) return ("\uE710", StudioSemanticRole.Positive);
        if (text.StartsWith("重置", StringComparison.Ordinal) || text.StartsWith("恢复默认", StringComparison.Ordinal))
            return ("\uE777", StudioSemanticRole.Amber);

        // Sub-item neutral "关闭"
        if (text == "关闭") return ("\uE711", StudioSemanticRole.Neutral);

        return null;
    }
}
