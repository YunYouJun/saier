using System.Text.Json;
using System.Text.Json.Serialization;
using SaierWin.Models;

namespace SaierWin.Services;

/// <summary>
/// Lightweight persisted preferences specific to the WinUI 3 shell.
/// </summary>
internal sealed class WinUiPreferences
{
    private const string FileName = "windows-ui-prefs.json";

    [JsonPropertyName("fluent_colored_icons")]
    public bool FluentColoredIcons { get; set; } = false;

    [JsonPropertyName("overlay_hollow_docks")]
    public bool OverlayHollowDocks { get; set; } = true;

    [JsonPropertyName("docked_panel_heights")]
    public Dictionary<string, double> DockedPanelHeights { get; set; } = [];

    [JsonPropertyName("remote_headless_url")]
    public string RemoteHeadlessUrl { get; set; } = "http://127.0.0.1:47393";

    public static string ResolveFilePath()
    {
        string? overrideDir = Environment.GetEnvironmentVariable("SAIER_APP_DATA_DIR");
        string dir = !string.IsNullOrWhiteSpace(overrideDir)
            ? overrideDir
            : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "Saier");
        return Path.Combine(dir, FileName);
    }

    public static WinUiPreferences Load()
    {
        try
        {
            string path = ResolveFilePath();
            if (!File.Exists(path)) return new WinUiPreferences();
            string json = File.ReadAllText(path);
            var prefs = JsonSerializer.Deserialize(json, SaierJsonContext.Default.WinUiPreferences) ?? new WinUiPreferences();
            prefs.DockedPanelHeights ??= [];
            return prefs;
        }
        catch
        {
            return new WinUiPreferences();
        }
    }

    public void Save()
    {
        try
        {
            string path = ResolveFilePath();
            string? dir = Path.GetDirectoryName(path);
            if (!string.IsNullOrEmpty(dir))
            {
                Directory.CreateDirectory(dir);
            }
            string json = JsonSerializer.Serialize(this, SaierIndentedJsonContext.Default.WinUiPreferences);
            File.WriteAllText(path, json);
        }
        catch
        {
            // Ignore shell preference persistence failures so UI never crashes.
        }
    }
}
