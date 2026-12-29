using System.Text.Json;

namespace SaierMerchWin.Services;

/// <summary>
/// NativeAOT-safe cross-document user preferences persisted at
/// <c>%LOCALAPPDATA%\SaierMerch\preferences.json</c> using zero-reflection JSON.
/// </summary>
internal sealed class MerchPreferencesStore
{
    public string AppearanceMode { get; set; } = "system";
    public bool SoundFeedbackEnabled { get; set; }
    public bool ShowGestureGuides { get; set; } = true;
    public HashSet<string> LearnedGuideKeys { get; set; } = new(StringComparer.Ordinal);
    public bool PreflightGateOnPrintExport { get; set; } = true;
    public string DefaultImportFitMode { get; set; } = "cover";
    public string DefaultBleedFillMode { get; set; } = "none";
    public bool IncludeAudioInVideoExport { get; set; } = true;

    private static string PreferencesPath =>
        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "SaierMerch", "preferences.json");

    public static string NormalizeAppearanceMode(string? value) =>
        value is "light" or "dark" ? value : "system";

    public static string NormalizeImportFitMode(string? value) =>
        value == "contain" ? "contain" : "cover";

    public static string NormalizeBleedFillMode(string? value) =>
        value is "mirror" or "edge" ? value : "none";

    public static MerchPreferencesStore Load()
    {
        var store = new MerchPreferencesStore();
        try
        {
            if (!File.Exists(PreferencesPath))
            {
                return store;
            }
            using var doc = JsonDocument.Parse(File.ReadAllText(PreferencesPath));
            var root = doc.RootElement;
            if (root.TryGetProperty("appearanceMode", out var am))
            {
                store.AppearanceMode = NormalizeAppearanceMode(am.GetString());
            }
            if (root.TryGetProperty("soundFeedbackEnabled", out var sf) && sf.ValueKind is JsonValueKind.True or JsonValueKind.False)
            {
                store.SoundFeedbackEnabled = sf.GetBoolean();
            }
            if (root.TryGetProperty("showGestureGuides", out var sg) && sg.ValueKind is JsonValueKind.True or JsonValueKind.False)
            {
                store.ShowGestureGuides = sg.GetBoolean();
            }
            if (root.TryGetProperty("learnedGuideKeys", out var lk) && lk.ValueKind == JsonValueKind.Array)
            {
                foreach (var item in lk.EnumerateArray())
                {
                    if (item.ValueKind == JsonValueKind.String)
                    {
                        string? key = item.GetString();
                        if (!string.IsNullOrEmpty(key))
                        {
                            store.LearnedGuideKeys.Add(key);
                        }
                    }
                }
            }
            if (root.TryGetProperty("preflightGateOnPrintExport", out var pg) && pg.ValueKind is JsonValueKind.True or JsonValueKind.False)
            {
                store.PreflightGateOnPrintExport = pg.GetBoolean();
            }
            if (root.TryGetProperty("defaultImportFitMode", out var fit))
            {
                store.DefaultImportFitMode = NormalizeImportFitMode(fit.GetString());
            }
            if (root.TryGetProperty("defaultBleedFillMode", out var bf))
            {
                store.DefaultBleedFillMode = NormalizeBleedFillMode(bf.GetString());
            }
            if (root.TryGetProperty("includeAudioInVideoExport", out var ia) && ia.ValueKind is JsonValueKind.True or JsonValueKind.False)
            {
                store.IncludeAudioInVideoExport = ia.GetBoolean();
            }
        }
        catch
        {
            // Keep defaults when preferences file is missing or unreadable.
        }
        return store;
    }

    public void Save()
    {
        try
        {
            string? dir = Path.GetDirectoryName(PreferencesPath);
            if (!string.IsNullOrEmpty(dir))
            {
                Directory.CreateDirectory(dir);
            }
            using var ms = new MemoryStream();
            using (var w = new Utf8JsonWriter(ms, new JsonWriterOptions { Indented = true }))
            {
                w.WriteStartObject();
                w.WriteString("appearanceMode", NormalizeAppearanceMode(AppearanceMode));
                w.WriteBoolean("soundFeedbackEnabled", SoundFeedbackEnabled);
                w.WriteBoolean("showGestureGuides", ShowGestureGuides);
                w.WritePropertyName("learnedGuideKeys");
                w.WriteStartArray();
                foreach (string key in LearnedGuideKeys.OrderBy(k => k, StringComparer.Ordinal))
                {
                    w.WriteStringValue(key);
                }
                w.WriteEndArray();
                w.WriteBoolean("preflightGateOnPrintExport", PreflightGateOnPrintExport);
                w.WriteString("defaultImportFitMode", NormalizeImportFitMode(DefaultImportFitMode));
                w.WriteString("defaultBleedFillMode", NormalizeBleedFillMode(DefaultBleedFillMode));
                w.WriteBoolean("includeAudioInVideoExport", IncludeAudioInVideoExport);
                w.WriteEndObject();
            }
            File.WriteAllBytes(PreferencesPath, ms.ToArray());
        }
        catch
        {
            // Ignore write errors so the active session remains usable.
        }
    }

    public void ResetToDefaults()
    {
        AppearanceMode = "system";
        SoundFeedbackEnabled = false;
        ShowGestureGuides = true;
        LearnedGuideKeys.Clear();
        PreflightGateOnPrintExport = true;
        DefaultImportFitMode = "cover";
        DefaultBleedFillMode = "none";
        IncludeAudioInVideoExport = true;
        Save();
    }
}
