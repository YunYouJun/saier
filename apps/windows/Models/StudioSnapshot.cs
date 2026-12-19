using System.Text.Json.Serialization;

namespace SaierWin.Models;

internal sealed class StudioSnapshot
{
    [JsonPropertyName("revision")]
    public ulong Revision { get; set; }

    [JsonPropertyName("canvas_width")]
    public uint CanvasWidth { get; set; }

    [JsonPropertyName("canvas_height")]
    public uint CanvasHeight { get; set; }

    [JsonPropertyName("has_unsaved_changes")]
    public bool HasUnsavedChanges { get; set; }

    [JsonPropertyName("current_project_path")]
    public string? CurrentProjectPath { get; set; }

    [JsonPropertyName("tool")]
    public string Tool { get; set; } = "pen";

    [JsonPropertyName("brush_radius")]
    public float BrushRadius { get; set; } = 8f;

    [JsonPropertyName("brush_opacity")]
    public float BrushOpacity { get; set; } = 1f;

    [JsonPropertyName("brush_hardness")]
    public float BrushHardness { get; set; } = 0.85f;

    [JsonPropertyName("color")]
    public float[] Color { get; set; } = [0.1f, 0.1f, 0.12f, 1f];

    [JsonPropertyName("zoom")]
    public float Zoom { get; set; } = 1f;

    [JsonPropertyName("flip_h")]
    public bool FlipH { get; set; }

    [JsonPropertyName("dark_theme")]
    public bool DarkTheme { get; set; }

    [JsonPropertyName("can_undo")]
    public bool CanUndo { get; set; }

    [JsonPropertyName("can_redo")]
    public bool CanRedo { get; set; }

    [JsonPropertyName("active_layer_id")]
    public ulong? ActiveLayerId { get; set; }

    [JsonPropertyName("navigator_rev")]
    public ulong NavigatorRev { get; set; }

    [JsonPropertyName("layers")]
    public List<LayerItemDto> Layers { get; set; } = [];
}

internal sealed class LayerItemDto
{
    [JsonPropertyName("id")]
    public ulong Id { get; set; }

    [JsonPropertyName("name")]
    public string Name { get; set; } = "";

    [JsonPropertyName("visible")]
    public bool Visible { get; set; } = true;

    [JsonPropertyName("opacity")]
    public float Opacity { get; set; } = 1f;

    [JsonPropertyName("blend_mode")]
    public string BlendMode { get; set; } = "normal";

    [JsonPropertyName("clipping_mask")]
    public bool ClippingMask { get; set; }

    [JsonPropertyName("lock_alpha")]
    public bool LockAlpha { get; set; }

    [JsonPropertyName("is_active")]
    public bool IsActive { get; set; }
}
