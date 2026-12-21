using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Windows.UI;

namespace SaierWin.Controls;

/// <summary>
/// Single source of truth for semantic accent roles across the Windows native studio:
/// menus, settings categories, dock panels, dialogs, brush badges, and optional colored tool icons.
/// </summary>
internal enum StudioSemanticRole
{
    /// <summary>Creation, brush, vector, primary actions, settings.</summary>
    Primary,
    /// <summary>Color wheel, filters, visual effects, gradients, masks.</summary>
    Color,
    /// <summary>Layers, selection structure, layout, workspace.</summary>
    Layer,
    /// <summary>View, navigator, AI assist, eyedropper, blending.</summary>
    View,
    /// <summary>New items, save, software updates, extensions, ready state.</summary>
    Positive,
    /// <summary>Open/import files, watercolor, fill, recent artworks.</summary>
    Media,
    /// <summary>Pencil, charcoal, layer groups, light mode, drafts/warnings.</summary>
    Amber,
    /// <summary>Blender 3D bridge, oil/impasto, export, animation timeline.</summary>
    Orange,
    /// <summary>Eraser, crayon, clear canvas/layer content.</summary>
    Rose,
    /// <summary>Delete, discard, quit, recording, errors.</summary>
    Danger,
    /// <summary>Undo/redo, clipboard, neutral geometric tools, miscellaneous.</summary>
    Neutral,
}

internal static class StudioSemanticPalette
{
    public static Color GetAccent(StudioSemanticRole role, bool isDark) => role switch
    {
        StudioSemanticRole.Primary => isDark ? Color.FromArgb(255, 96, 165, 250) : Color.FromArgb(255, 37, 99, 235),
        StudioSemanticRole.Color => isDark ? Color.FromArgb(255, 192, 132, 252) : Color.FromArgb(255, 147, 51, 234),
        StudioSemanticRole.Layer => isDark ? Color.FromArgb(255, 129, 140, 248) : Color.FromArgb(255, 79, 70, 229),
        StudioSemanticRole.View => isDark ? Color.FromArgb(255, 45, 212, 191) : Color.FromArgb(255, 13, 148, 136),
        StudioSemanticRole.Positive => isDark ? Color.FromArgb(255, 74, 222, 128) : Color.FromArgb(255, 22, 163, 74),
        StudioSemanticRole.Media => isDark ? Color.FromArgb(255, 56, 189, 248) : Color.FromArgb(255, 2, 132, 199),
        StudioSemanticRole.Amber => isDark ? Color.FromArgb(255, 251, 191, 36) : Color.FromArgb(255, 217, 119, 6),
        StudioSemanticRole.Orange => isDark ? Color.FromArgb(255, 251, 146, 60) : Color.FromArgb(255, 234, 88, 12),
        StudioSemanticRole.Rose => isDark ? Color.FromArgb(255, 244, 114, 182) : Color.FromArgb(255, 219, 39, 119),
        StudioSemanticRole.Danger => isDark ? Color.FromArgb(255, 248, 113, 113) : Color.FromArgb(255, 220, 38, 38),
        StudioSemanticRole.Neutral => isDark ? Color.FromArgb(255, 148, 163, 184) : Color.FromArgb(255, 71, 85, 105),
        _ => isDark ? Color.FromArgb(255, 96, 165, 250) : Color.FromArgb(255, 37, 99, 235),
    };

    public static Color GetInkColor(StudioSemanticRole role, bool isDark)
    {
        Color accent = GetAccent(role, isDark);
        if (isDark || role == StudioSemanticRole.Neutral)
        {
            return accent;
        }
        return Darken(accent, 0.84);
    }

    public static SolidColorBrush GetInkBrush(StudioSemanticRole role, bool isDark) =>
        new(GetInkColor(role, isDark));

    public static FontIcon CreateMenuIcon(string glyph, StudioSemanticRole role, bool isDark, double fontSize = 14) =>
        new()
        {
            Glyph = glyph,
            FontSize = fontSize,
            Foreground = GetInkBrush(role, isDark),
        };

    private static Color Darken(Color c, double factor) => Color.FromArgb(
        c.A,
        (byte)Math.Clamp((int)(c.R * factor), 0, 255),
        (byte)Math.Clamp((int)(c.G * factor), 0, 255),
        (byte)Math.Clamp((int)(c.B * factor), 0, 255));
}
