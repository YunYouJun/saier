namespace SaierWin.Models;

internal sealed record BuiltinBrushEntry(string Id, string Name, string Trait, string IconKey, string Family);

internal sealed record BuiltinBrushGroup(string TabKey, string Label, string Title, BuiltinBrushEntry[] Presets);

/// <summary>
/// Built-in brush shelf catalog ported from <c>crates/saier-studio/src/ui_egui.rs</c>
/// (<c>BUILTIN_BRUSH_GROUPS</c>) so WinUI 3 provides identical 1-click access to all calibrated
/// SAI2 Classic, Sketch, Watercolor, Impasto, and FX presets.
/// </summary>
internal static class BrushCatalog
{
    public const string CustomTabKey = "custom";
    public const int MaxTabs = 16;

    public static readonly (string Id, string Name)[] DefaultTabs =
    [
        ("classic", "经典"),
        ("sketch", "线稿"),
        ("watercolor", "水彩"),
        ("impasto", "厚涂"),
        ("effects", "特效"),
        (CustomTabKey, "自定"),
    ];

    public static bool IsBuiltinTabId(string? tabId) => tabId is
        "classic" or "sketch" or "watercolor" or "impasto" or "effects" or CustomTabKey;

    public const double ShelfHeightMin = 76.0;
    public const double ShelfHeightMax = 420.0;
    public const double ShelfHeightDefault = 128.0;
    public const double CellHeight = 44.0;
    public const double GridGap = 3.0;
    public const double MinCellWidth = 58.0;
    public const int MaxSlots = 256;

    /// <summary>
    /// Computes adaptive column count (2..6) for a brush shelf of <paramref name="availWidth"/> DIPs.
    /// Matches <c>compute_brush_grid_columns</c> in <c>crates/saier-studio/src/prefs.rs</c>.
    /// </summary>
    public static int ComputeAdaptiveColumns(double availWidth)
    {
        if (!double.IsFinite(availWidth) || availWidth <= 0.0) return 2;
        int raw = (int)Math.Floor((availWidth + GridGap) / (MinCellWidth + GridGap));
        return Math.Clamp(raw, 2, 6);
    }

    /// <summary>
    /// Computes rendered slot count (including trailing empty rows) to fill the scroll box.
    /// Matches <c>compute_brush_display_slot_count</c> in <c>crates/saier-studio/src/prefs.rs</c>.
    /// </summary>
    public static int ComputeDisplaySlotCount(int resolvedLen, int cols, double shelfHeight, double cellHeight = CellHeight, double rowGap = GridGap)
    {
        cols = Math.Max(1, cols);
        int occupiedRows = resolvedLen <= 0 ? 1 : (resolvedLen + cols - 1) / cols;
        double step = Math.Max(1.0, cellHeight + rowGap);
        int visibleRows = double.IsFinite(shelfHeight) && shelfHeight > 0.0
            ? Math.Max(1, (int)Math.Ceiling((shelfHeight + rowGap) / step))
            : 1;
        int totalRows = Math.Max(Math.Max(occupiedRows + 1, visibleRows), 3);
        return Math.Min(totalRows * cols, MaxSlots);
    }

    public static readonly (float DiameterPx, double DotRadius)[] QuickBrushDiameters =
    [
        (2f, 1.8),
        (4f, 2.5),
        (8f, 3.3),
        (14f, 4.2),
        (24f, 5.2),
        (40f, 6.4),
        (72f, 7.6),
        (128f, 9.0),
    ];

    /// <summary>
    /// Classic 4×5 SAI2 progressive brush size dot matrix (20 sizes from 1 px to 400 px).
    /// </summary>
    public static readonly (float DiameterPx, double DotRadius)[] Sai2SizeMatrix =
    [
        (1f, 1.2), (2f, 1.5), (3f, 1.8), (4f, 2.1), (5f, 2.4),
        (6f, 2.7), (8f, 3.0), (10f, 3.4), (12f, 3.7), (16f, 4.1),
        (20f, 4.5), (25f, 4.9), (30f, 5.3), (40f, 5.7), (50f, 6.1),
        (60f, 6.4), (80f, 6.7), (100f, 7.0), (200f, 7.3), (400f, 7.6),
    ];

    public static readonly BuiltinBrushGroup[] Groups =
    [
        new("classic", "经典", "SAI2 经典 8 笔",
        [
            new("sai_gpen", "赛璐璐 G 笔", "锐利线稿", "pen", "pen"),
            new("sai2_pencil", "SAI2 铅笔", "颗粒素描", "pencil", "pencil"),
            new("sai2_watercolor", "压感水彩", "湿混过渡", "watercolor", "watercolor"),
            new("sai_watercolor_blend", "柔边水彩混色", "柔边混色", "watercolor", "blur"),
            new("sai2_marker", "SAI2 马克笔", "平滑叠色", "marker", "marker"),
            new("sai2_airbrush", "SAI2 喷枪", "柔雾渐变", "airbrush", "airbrush"),
            new("sai2_blur", "SAI2 模糊笔", "边缘柔化", "blur", "blur"),
            new("binary_pen", "二值笔", "无抗锯齿像素", "binary_pen", "binary"),
        ]),
        new("sketch", "线稿", "起稿与线稿",
        [
            new("sketch_pencil", "软铅起稿笔", "轻盈起稿", "pencil", "pencil"),
            new("sai_gpen", "赛璐璐 G 笔", "锐利线稿", "pen", "pen"),
            new("charcoal", "炭笔", "粗颗粒炭条", "charcoal", "charcoal"),
            new("crayon", "蜡笔", "蜡质干擦", "crayon", "crayon"),
        ]),
        new("watercolor", "水彩", "平涂与水彩",
        [
            new("sai2_watercolor", "压感水彩", "压感混色", "watercolor", "watercolor"),
            new("sai_watercolor_blend", "柔边水彩混色", "柔边混色", "watercolor", "blur"),
            new("watercolor", "纸纹水彩", "冷压纸纹", "watercolor", "watercolor"),
            new("pigment_watercolor", "光学水彩", "颜料光学混色", "watercolor", "marker"),
            new("wet_watercolor", "湿水彩晕染", "水痕晕染", "watercolor", "watercolor"),
        ]),
        new("impasto", "厚涂", "不透明厚涂",
        [
            new("square_gouache", "方头水粉", "方头遮盖", "gouache", "oil"),
            new("pigment_oil", "光学油画", "颜料油画", "oil", "oil"),
            new("impasto_oil", "厚涂油画", "堆叠肌理", "oil", "oil"),
            new("palette_knife", "油画刮刀", "刀锋刮涂", "knife", "knife"),
            new("bristle", "鬃毛刷", "多毛束刷痕", "bristle", "oil"),
            new("flat_bristle", "扁头鬃毛刷", "宽扁排刷", "bristle", "knife"),
        ]),
        new("effects", "特效", "双笔刷与特效",
        [
            new("dry_ink_brush", "枯笔飞白", "飞白枯锋", "dry_ink", "ink"),
            new("dual_chalk", "双笔刷粉笔", "双笔尖粉笔", "chalk", "effects"),
            new("foliage_dynamics", "彩叶动力学", "散射叶脉", "foliage", "foliage"),
        ]),
    ];

    public static BuiltinBrushGroup? FindGroup(string tabKey) =>
        Groups.FirstOrDefault(g => g.TabKey == tabKey);

    public static BuiltinBrushEntry? FindById(string? id)
    {
        if (string.IsNullOrEmpty(id)) return null;
        foreach (var group in Groups)
        {
            foreach (var entry in group.Presets)
            {
                if (entry.Id == id) return entry;
            }
        }
        return null;
    }

    public static (bool IsBuiltin, string Id) ParseBrushSlotRef(string tabId, string raw)
    {
        if (raw.StartsWith("builtin:", StringComparison.Ordinal))
            return (true, raw["builtin:".Length..]);
        if (raw.StartsWith("custom:", StringComparison.Ordinal))
            return (false, raw["custom:".Length..]);
        if (tabId == CustomTabKey)
            return (false, raw);
        return FindById(raw) is not null ? (true, raw) : (false, raw);
    }

    public static string FormatBrushRef(bool isBuiltin, string id) =>
        isBuiltin ? $"builtin:{id}" : $"custom:{id}";

    public static string? FindTabForPreset(string? id)
    {
        if (string.IsNullOrEmpty(id)) return null;
        foreach (var group in Groups)
        {
            if (group.Presets.Any(e => e.Id == id)) return group.TabKey;
        }
        return null;
    }
}
