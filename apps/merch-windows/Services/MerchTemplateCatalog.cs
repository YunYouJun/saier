using System.Text;
using System.Text.RegularExpressions;
using SaierMerchWin.Models;

namespace SaierMerchWin.Services;

internal sealed record MerchTemplateFamily(
    string FamilyId,
    string Category,
    string FamilyNameZh,
    string FamilyNameEn,
    MerchTemplatePreset DefaultPreset,
    List<MerchTemplatePreset> Variants,
    int SortOrder);

internal sealed record MerchTemplateSearchMatch(
    MerchTemplatePreset Preset,
    int Score,
    string? MatchedTag);

internal sealed record MerchTemplateMotionHint(
    string Action,
    string LabelZh,
    string HintZh);

/// <summary>
/// Shared catalog normalization, family grouping, search ranking, and motion hint helpers
/// mirroring <c>packages/print/src/printCatalog.ts</c> and <c>MerchTemplateCatalog.swift</c>.
/// NativeAOT safe (zero reflection).
/// </summary>
internal static partial class MerchTemplateCatalog
{
    private static readonly (string Short, string Full)[] ShortCjkSynonyms =
    [
        ("方", "方形"),
        ("圆", "圆形"),
        ("心", "心形"),
    ];

    [GeneratedRegex(@"(\d+(?:\.\d+)?)\s*x\s*(\d+(?:\.\d+)?)\s*(cm|mm)?")]
    private static partial Regex DimPairCompactRegex();

    [GeneratedRegex(@"(\d+(?:\.\d+)?)\s+(cm|mm|dpi|k|开)\b")]
    private static partial Regex UnitCompactRegex();

    [GeneratedRegex(@"\d+(?:\.\d+)?x\d+(?:\.\d+)?(?:cm|mm)?|[ab][45](?!\d)|\d+(?:\.\d+)?(?:cm|mm|dpi|k|开)?|[\u4e00-\u9fff]+|[a-z]+")]
    private static partial Regex TokenSplitRegex();

    [GeneratedRegex(@"^(\d+(?:\.\d+)?)x(\d+(?:\.\d+)?)cm$")]
    private static partial Regex CmPairRegex();

    [GeneratedRegex(@"^(\d+(?:\.\d+)?)cm$")]
    private static partial Regex CmSingleRegex();

    [GeneratedRegex(@"^(\d+(?:\.\d+)?)mm$")]
    private static partial Regex MmSingleRegex();

    [GeneratedRegex(@"^(\d+(?:\.\d+)?)x(\d+(?:\.\d+)?)mm$")]
    private static partial Regex MmPairRegex();

    public static string Normalize(string raw)
    {
        if (string.IsNullOrWhiteSpace(raw)) return "";
        string nfkc = raw.Normalize(NormalizationForm.FormKC).ToLowerInvariant()
            .Replace('×', 'x')
            .Replace('*', 'x')
            .Replace('✕', 'x')
            .Replace('✖', 'x');
        var parts = nfkc.Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries);
        return string.Join(' ', parts);
    }

    public static List<string> Tokenize(string raw)
    {
        string norm = Normalize(raw);
        if (norm.Length == 0) return [];
        string compact = DimPairCompactRegex().Replace(norm, "$1x$2$3");
        compact = UnitCompactRegex().Replace(compact, "$1$2");

        var output = new List<string>();
        foreach (string part in compact.Split(' ', StringSplitOptions.RemoveEmptyEntries))
        {
            var matches = TokenSplitRegex().Matches(part);
            if (matches.Count == 0)
            {
                output.Add(part);
            }
            else
            {
                foreach (Match m in matches)
                {
                    output.Add(m.Value);
                }
            }
        }
        return output;
    }

    private static bool IsAsciiDigit(char c) => c is >= '0' and <= '9';

    private static bool HasNumericBoundary(string haystack, string needle)
    {
        if (needle.Length == 0 || needle.Length > haystack.Length) return false;
        bool startsDigit = IsAsciiDigit(needle[0]);
        bool endsDigit = IsAsciiDigit(needle[^1]);
        int start = 0;
        while (start <= haystack.Length - needle.Length)
        {
            int idx = haystack.IndexOf(needle, start, StringComparison.Ordinal);
            if (idx < 0) return false;
            bool prevOk = !startsDigit || idx == 0 || !IsAsciiDigit(haystack[idx - 1]);
            int after = idx + needle.Length;
            bool nextOk = !endsDigit || after >= haystack.Length || !IsAsciiDigit(haystack[after]);
            if (prevOk && nextOk) return true;
            start = idx + 1;
        }
        return false;
    }

    private static bool TrySafeRoundedInt(double value, out int result)
    {
        if (!double.IsFinite(value) || value < 0 || value > 1_000_000)
        {
            result = 0;
            return false;
        }
        result = (int)Math.Round(value);
        return true;
    }

    private static List<string> ExpandDimensionToken(string token)
    {
        var list = new List<string> { token };
        var cmPair = CmPairRegex().Match(token);
        if (cmPair.Success &&
            double.TryParse(cmPair.Groups[1].Value, System.Globalization.NumberStyles.Float, System.Globalization.CultureInfo.InvariantCulture, out double d1) &&
            double.TryParse(cmPair.Groups[2].Value, System.Globalization.NumberStyles.Float, System.Globalization.CultureInfo.InvariantCulture, out double d2))
        {
            if (TrySafeRoundedInt(d1 * 10, out int w) && TrySafeRoundedInt(d2 * 10, out int h))
            {
                list.Add($"{w}x{h}");
                list.Add($"{w}x{h}mm");
            }
            return list;
        }
        var cmSingle = CmSingleRegex().Match(token);
        if (cmSingle.Success &&
            double.TryParse(cmSingle.Groups[1].Value, System.Globalization.NumberStyles.Float, System.Globalization.CultureInfo.InvariantCulture, out double c1))
        {
            if (TrySafeRoundedInt(c1 * 10, out int mm))
            {
                list.Add($"{mm}mm");
            }
            return list;
        }
        var mmSingle = MmSingleRegex().Match(token);
        if (mmSingle.Success &&
            double.TryParse(mmSingle.Groups[1].Value, System.Globalization.NumberStyles.Float, System.Globalization.CultureInfo.InvariantCulture, out double m1) &&
            double.IsFinite(m1) && m1 >= 10 && m1 <= 1_000_000 && Math.Abs(m1 % 10) < 1e-6 &&
            TrySafeRoundedInt(m1 / 10, out int cm))
        {
            list.Add($"{cm}cm");
            return list;
        }
        var mmPair = MmPairRegex().Match(token);
        if (mmPair.Success)
        {
            list.Add($"{mmPair.Groups[1].Value}x{mmPair.Groups[2].Value}");
        }
        return list;
    }

    private static bool MatchesField(string field, string token)
    {
        if (field.Length == 0) return false;
        foreach (string v in ExpandDimensionToken(token))
        {
            if (v.Any(IsAsciiDigit))
            {
                if (HasNumericBoundary(field, v)) return true;
            }
            else if (field.Contains(v, StringComparison.Ordinal))
            {
                return true;
            }
        }
        foreach (var (shortForm, fullForm) in ShortCjkSynonyms)
        {
            if (token == shortForm && field.Contains(fullForm, StringComparison.Ordinal))
            {
                return true;
            }
        }
        return false;
    }

    public static List<MerchTemplateFamily> GroupByFamily(IReadOnlyList<MerchTemplatePreset> presets, string? category = null)
    {
        var buckets = new Dictionary<string, List<MerchTemplatePreset>>(StringComparer.Ordinal);
        foreach (var preset in presets)
        {
            if (!string.IsNullOrEmpty(category) && category != "all" && preset.Spec.Category != category)
            {
                continue;
            }
            string fid = preset.Catalog?.FamilyId is { Length: > 0 } id ? id : preset.Spec.Id;
            if (!buckets.TryGetValue(fid, out var list))
            {
                list = [];
                buckets[fid] = list;
            }
            list.Add(preset);
        }

        var families = new List<MerchTemplateFamily>(buckets.Count);
        foreach (var (fid, list) in buckets)
        {
            list.Sort((a, b) => (a.Catalog?.SortOrder ?? 999).CompareTo(b.Catalog?.SortOrder ?? 999));
            var def = list.FirstOrDefault(p => p.Catalog?.IsFamilyDefault == true) ?? list[0];
            int minSort = list.Min(p => p.Catalog?.SortOrder ?? 999);
            families.Add(new MerchTemplateFamily(
                fid,
                def.Spec.Category,
                def.Catalog?.FamilyNameZh is { Length: > 0 } fnz ? fnz : def.Spec.NameZh,
                def.Catalog?.FamilyNameEn is { Length: > 0 } fne ? fne : def.Spec.NameEn,
                def,
                list,
                minSort));
        }

        families.Sort((a, b) => a.SortOrder.CompareTo(b.SortOrder));
        return families;
    }

    public static List<MerchTemplateSearchMatch> Search(IReadOnlyList<MerchTemplatePreset> presets, string query, string? category = null)
    {
        string normQuery = Normalize(query);
        var tokens = Tokenize(query);
        var scoped = (!string.IsNullOrEmpty(category) && category != "all")
            ? presets.Where(p => p.Spec.Category == category).ToList()
            : presets.ToList();
        if (tokens.Count == 0)
        {
            return scoped.Select((p, i) => new MerchTemplateSearchMatch(p, 1000 - i, null)).ToList();
        }

        var results = new List<MerchTemplateSearchMatch>();
        foreach (var preset in scoped)
        {
            var s = preset.Spec;
            var meta = preset.Catalog;
            string idNorm = Normalize(s.Id);
            string nameZh = Normalize(s.NameZh);
            string nameEn = Normalize(s.NameEn);
            string familyZh = Normalize(meta?.FamilyNameZh ?? "");
            string familyEn = Normalize(meta?.FamilyNameEn ?? "");
            string variantZh = Normalize(meta?.VariantLabelZh ?? "");
            string variantEn = Normalize(meta?.VariantLabelEn ?? "");
            string noteZh = Normalize(s.NoteZh ?? "");
            string noteEn = Normalize(s.NoteEn ?? "");
            int tw = (int)Math.Round(s.TrimWidthMm);
            int th = (int)Math.Round(s.TrimHeightMm);
            int dpi = (int)Math.Round(s.Dpi);
            string dims = $"{tw}x{th} {tw}x{th}mm {dpi}dpi";
            var tags = meta?.Tags ?? [];
            var tagsNorm = tags.Select(Normalize).ToList();

            int score = 0;
            bool matchedAll = true;
            string? matchedTag = null;

            if (idNorm == normQuery) score += 1000;
            else if (nameZh == normQuery || nameEn == normQuery) score += 800;

            foreach (string token in tokens)
            {
                int tokenScore = 0;
                if (MatchesField(nameZh, token) || MatchesField(nameEn, token))
                {
                    tokenScore = 100;
                }
                else if (MatchesField(variantZh, token) || MatchesField(variantEn, token))
                {
                    tokenScore = 90;
                }
                else if (MatchesField(dims, token))
                {
                    tokenScore = 85;
                }
                else if (MatchesField(familyZh, token) || MatchesField(familyEn, token))
                {
                    tokenScore = 75;
                }
                else
                {
                    int tagIdx = tagsNorm.FindIndex(t => MatchesField(t, token));
                    if (tagIdx >= 0)
                    {
                        tokenScore = 60;
                        string rawTag = tags[tagIdx];
                        string normTag = tagsNorm[tagIdx];
                        if (matchedTag is null && !nameZh.Contains(normTag, StringComparison.Ordinal) && !familyZh.Contains(normTag, StringComparison.Ordinal))
                        {
                            matchedTag = rawTag;
                        }
                    }
                    else if (MatchesField(idNorm, token))
                    {
                        tokenScore = 40;
                    }
                    else if (MatchesField(noteZh, token) || MatchesField(noteEn, token))
                    {
                        tokenScore = 15;
                    }
                }

                if (tokenScore == 0)
                {
                    matchedAll = false;
                    break;
                }
                score += tokenScore;
            }

            if (matchedAll)
            {
                results.Add(new MerchTemplateSearchMatch(preset, score, matchedTag));
            }
        }

        results.Sort((a, b) =>
        {
            int cmp = b.Score.CompareTo(a.Score);
            if (cmp != 0) return cmp;
            return (a.Preset.Catalog?.SortOrder ?? 999).CompareTo(b.Preset.Catalog?.SortOrder ?? 999);
        });
        return results;
    }

    public static MerchTemplateMotionHint? GetMotionHint(string query)
    {
        string norm = Normalize(query);
        if (norm.Length == 0) return null;
        if (norm.Contains("摇摇乐", StringComparison.Ordinal) || norm.Contains("流沙", StringComparison.Ordinal) || norm.Contains("shaker", StringComparison.Ordinal))
        {
            return new MerchTemplateMotionHint("shaker", "进入互动试玩 · 水晶心形摇摇乐", "当前为互动展示效果，可倾斜摇晃体验珠粒碰撞");
        }
        if (norm.Contains("揭贴纸", StringComparison.Ordinal) || norm.Contains("撕贴纸", StringComparison.Ordinal) || norm.Contains("贴纸", StringComparison.Ordinal) || norm.Contains("sticker", StringComparison.Ordinal))
        {
            return new MerchTemplateMotionHint("peel", "直接体验「揭贴纸」互动试玩", "选中上方模切贴纸模板后，可拖动体验揭起卷边效果");
        }
        return null;
    }

    public static bool IsSpecCustomized(MerchTemplateSpec spec, MerchTemplatePreset? preset)
    {
        if (preset is null) return false;
        var b = preset.Spec;
        return Math.Abs(spec.TrimWidthMm - b.TrimWidthMm) > 0.01
            || Math.Abs(spec.TrimHeightMm - b.TrimHeightMm) > 0.01
            || Math.Abs(spec.BleedMm - b.BleedMm) > 0.01
            || Math.Abs(spec.SafeMarginMm - b.SafeMarginMm) > 0.01
            || Math.Abs((spec.SafeMarginBottomMm ?? -1) - (b.SafeMarginBottomMm ?? -1)) > 0.01
            || Math.Abs(spec.CornerRadiusMm - b.CornerRadiusMm) > 0.01
            || Math.Abs((spec.SpineWidthMm ?? -1) - (b.SpineWidthMm ?? -1)) > 0.01
            || Math.Abs(spec.Dpi - b.Dpi) > 0.1
            || spec.TransparentBackground != b.TransparentBackground
            || Math.Abs((spec.CutPolicy?.MarginMm ?? -1) - (b.CutPolicy?.MarginMm ?? -1)) > 0.01
            || Math.Abs((spec.PunchHoleMm?.DiameterMm ?? -1) - (b.PunchHoleMm?.DiameterMm ?? -1)) > 0.01
            || Math.Abs((spec.PunchHoleMm?.OffsetTopMm ?? -1) - (b.PunchHoleMm?.OffsetTopMm ?? -1)) > 0.01
            || Math.Abs((spec.StandeeSlotMm?.WidthMm ?? -1) - (b.StandeeSlotMm?.WidthMm ?? -1)) > 0.01
            || Math.Abs((spec.StandeeSlotMm?.HeightMm ?? -1) - (b.StandeeSlotMm?.HeightMm ?? -1)) > 0.01;
    }

    public static string MotionLabel(string action) => action switch
    {
        "peel" => "揭贴纸",
        "open" => "拆包装",
        "tear" => "撕卡片",
        "swing" => "摇挂件",
        "shaker" => "摇摇乐",
        _ => "互动试玩",
    };
}
