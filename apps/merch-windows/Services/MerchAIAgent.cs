using System.Net.Http.Headers;
using System.Text;
using System.Text.Json;
using System.Text.RegularExpressions;
using SaierMerchWin.Models;

namespace SaierMerchWin.Services;

internal sealed record MerchAIQuickPrompt(string Id, string Title, string Prompt);

internal sealed record MerchAIAction(string Kind, string Key = "", string StringValue = "", double DoubleValue = 0, bool BoolValue = false, string Label = "");

internal sealed record MerchAIExecutionRecord(
    string Prompt,
    string Summary,
    IReadOnlyList<string> Steps,
    int UndoStepsCount,
    string? PreflightSummary,
    bool UsedCloudLlm);

internal sealed class MerchAIConfig
{
    public string ApiKey { get; set; } = "";
    public string BaseUrl { get; set; } = MerchAIAgent.DefaultBaseUrl;
    public string Model { get; set; } = MerchAIAgent.DefaultModel;

    private static string ConfigPath =>
        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "SaierMerch", "ai-config.json");

    public static MerchAIConfig Load()
    {
        try
        {
            if (!File.Exists(ConfigPath))
            {
                return new MerchAIConfig();
            }
            using var doc = JsonDocument.Parse(File.ReadAllText(ConfigPath));
            var root = doc.RootElement;
            return new MerchAIConfig
            {
                ApiKey = root.TryGetProperty("apiKey", out var k) ? k.GetString() ?? "" : "",
                BaseUrl = root.TryGetProperty("baseUrl", out var u) ? u.GetString() ?? MerchAIAgent.DefaultBaseUrl : MerchAIAgent.DefaultBaseUrl,
                Model = root.TryGetProperty("model", out var m) ? m.GetString() ?? MerchAIAgent.DefaultModel : MerchAIAgent.DefaultModel,
            };
        }
        catch
        {
            return new MerchAIConfig();
        }
    }

    public void Save()
    {
        string? dir = Path.GetDirectoryName(ConfigPath);
        if (!string.IsNullOrEmpty(dir))
        {
            Directory.CreateDirectory(dir);
        }
        using var ms = new MemoryStream();
        using (var w = new Utf8JsonWriter(ms))
        {
            w.WriteStartObject();
            w.WriteString("apiKey", ApiKey.Trim());
            w.WriteString("baseUrl", string.IsNullOrWhiteSpace(BaseUrl) ? MerchAIAgent.DefaultBaseUrl : BaseUrl.Trim());
            w.WriteString("model", string.IsNullOrWhiteSpace(Model) ? MerchAIAgent.DefaultModel : Model.Trim());
            w.WriteEndObject();
        }
        File.WriteAllBytes(ConfigPath, ms.ToArray());
    }
}

/// <summary>
/// Zero-reflection NativeAOT-safe hybrid AI Operations engine for Windows:
/// instant offline Chinese/English intent planner + optional OpenAI-compatible / DeepSeek cloud planner.
/// Mirrors <c>MerchAIAgent.swift</c> on Apple platforms.
/// </summary>
internal static class MerchAIAgent
{
    public const string DefaultBaseUrl = "https://api.deepseek.com/chat/completions";
    public const string DefaultModel = "deepseek-chat";

    private static readonly HttpClient SharedHttp = new() { Timeout = TimeSpan.FromSeconds(25) };

    public static readonly IReadOnlyList<MerchAIQuickPrompt> QuickPrompts =
    [
        new("standee3d", "15cm 镭射立牌 + 3D", "换成15cm立牌，开启镭射烫金，切到3D样机"),
        new("heartbadge", "心形磨砂烫金吧唧", "换成心形吧唧，磨砂表面，烫金，切到实物预览"),
        new("booth", "一键同人摊位图", "一键配好同人摊位图"),
        new("compare", "硬币对比尺寸", "切到尺寸对比，使用新版硬币"),
        new("preflight", "诊断印前问题", "检查印前问题"),
        new("motion", "撕贴纸动态试玩", "切到动态试玩，撕贴纸，播放"),
    ];

    public static readonly HashSet<string> AllowedCommands = new(StringComparer.Ordinal)
    {
        "select_template",
        "set_view_mode",
        "set_transform",
        "fit_artwork",
        "set_styling",
        "reset_styling",
        "set_poster",
        "set_motion",
        "set_motion_playing",
        "reset_motion",
        "set_compare",
        "set_compare_tilt",
        "set_thickness",
        "reset_thickness",
        "set_theme",
        "set_soft_proof",
        "set_die_cut",
        "toggle_guide",
        "update_spec",
        "reset_spec",
        "undo",
        "redo",
    };

    private static readonly string[] ClauseSeparators =
    [
        "，", ",", "。", "；", ";", "、", "然后", "并且", "同时", "并", "再", " then ", " and ",
    ];

    public static List<MerchAIAction> PlanLocally(
        string prompt,
        MerchStateSnapshot state,
        IReadOnlyList<MerchTemplatePreset> templates)
    {
        string trimmed = prompt.Trim();
        if (string.IsNullOrEmpty(trimmed))
        {
            return [];
        }

        var actions = new List<MerchAIAction>();
        string lowered = trimmed.ToLowerInvariant();

        if (lowered.Contains("一键") && (lowered.Contains("摊位") || lowered.Contains("海报") || lowered.Contains("宣传")))
        {
            actions.Add(new MerchAIAction("poster_scene", StringValue: "bag", Label: "帆布包"));
            string palette = lowered.Contains('蓝') || lowered.Contains("sky") ? "sky"
                : lowered.Contains("燕麦") ? "oat" : "sakura";
            actions.Add(new MerchAIAction("poster_palette", StringValue: palette));
            actions.Add(new MerchAIAction("poster_shape", StringValue: "portrait"));
            if (string.IsNullOrWhiteSpace(state.Poster.Title))
            {
                actions.Add(new MerchAIAction("poster_title", StringValue: "小云的晴天"));
            }
            actions.Add(new MerchAIAction("view_mode", StringValue: "booth", Label: "同人摊位"));
        }

        foreach (string rawClause in trimmed.Split(ClauseSeparators, StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries))
        {
            string c = rawClause.Trim();
            if (string.IsNullOrEmpty(c)) continue;
            string lc = c.ToLowerInvariant();

            if (TryExtractNamed(c, ["标题改成", "标题设为", "标题改为", "标题叫", "标题是", "标题:", "标题："], out string title))
            {
                actions.Add(new MerchAIAction("poster_title", StringValue: title));
                continue;
            }
            if (TryExtractNamed(c, ["署名改成", "署名设为", "作者改成", "作者设为", "署名:", "署名：", "作者:", "作者："], out string author))
            {
                actions.Add(new MerchAIAction("poster_author", StringValue: author));
                continue;
            }

            if (MatchTemplate(lc, templates) is { } tpl)
            {
                actions.Add(new MerchAIAction("select_template", StringValue: tpl.Spec.Id, Label: tpl.Spec.NameZh));
            }

            if (lc.Contains("3d") || lc.Contains("样机") || lc.Contains("立体") || lc.Contains("mockup"))
                actions.Add(new MerchAIAction("view_mode", StringValue: "mockup3d", Label: "3D 样机"));
            else if (lc.Contains("实物") || (lc.Contains("预览") && !lc.Contains("打印")) || lc.Contains("showcase"))
                actions.Add(new MerchAIAction("view_mode", StringValue: "showcase", Label: "实物预览"));
            else if (lc.Contains("摊位") || lc.Contains("海报") || lc.Contains("展示图") || lc.Contains("booth"))
                actions.Add(new MerchAIAction("view_mode", StringValue: "booth", Label: "同人摊位"));
            else if (lc.Contains("对比") || lc.Contains("比大小") || lc.Contains("compare"))
                actions.Add(new MerchAIAction("view_mode", StringValue: "compare", Label: "尺寸对比"));
            else if (lc.Contains("动态") || lc.Contains("试玩") || lc.Contains("动效") || lc.Contains("motion"))
                actions.Add(new MerchAIAction("view_mode", StringValue: "motion", Label: "互动试玩"));
            else if (lc.Contains("平面") || lc.Contains("flat"))
                actions.Add(new MerchAIAction("view_mode", StringValue: "flat", Label: "平面设计"));

            if (lc.Contains("镭射") || lc.Contains("全息") || lc.Contains("holo"))
                actions.Add(new MerchAIAction("finish", StringValue: "holo", Label: "幻彩"));
            else if (lc.Contains("磨砂") || lc.Contains("哑光") || lc.Contains("matte"))
                actions.Add(new MerchAIAction("finish", StringValue: "matte", Label: "磨砂"));
            else if (lc.Contains("光面") || lc.Contains("亮面") || (lc.Contains("gloss") && !lc.Contains("高光")))
                actions.Add(new MerchAIAction("finish", StringValue: "gloss", Label: "亮面"));

            if (lc.Contains("取消烫印") || lc.Contains("不要烫印") || lc.Contains("无烫印") || lc.Contains("移除烫印"))
                actions.Add(new MerchAIAction("foil", StringValue: "none", Label: "无"));
            else if (lc.Contains("玫瑰金") || lc.Contains("rose"))
                actions.Add(new MerchAIAction("foil", StringValue: "rose", Label: "玫瑰金"));
            else if (lc.Contains("烫银") || lc.Contains("银箔") || lc.Contains("silver"))
                actions.Add(new MerchAIAction("foil", StringValue: "silver", Label: "烫银"));
            else if (lc.Contains("烫金") || lc.Contains("金箔") || lc.Contains("gold"))
                actions.Add(new MerchAIAction("foil", StringValue: "gold", Label: "烫金"));

            if (lc.Contains("重置工艺")) actions.Add(new MerchAIAction("reset_styling"));
            if (lc.Contains("关闭阴影") || lc.Contains("无阴影")) actions.Add(new MerchAIAction("shadow", BoolValue: false));
            else if (lc.Contains("开启阴影") || lc.Contains("打开阴影")) actions.Add(new MerchAIAction("shadow", BoolValue: true));
            if (lc.Contains("关闭扣环") || lc.Contains("无扣环") || lc.Contains("去掉扣环")) actions.Add(new MerchAIAction("ring", BoolValue: false));
            else if (lc.Contains("开启扣环") || lc.Contains("打开扣环") || lc.Contains("加扣环")) actions.Add(new MerchAIAction("ring", BoolValue: true));
            if (lc.Contains("关闭软打样") || lc.Contains("取消软打样")) actions.Add(new MerchAIAction("soft_proof", BoolValue: false));
            else if (lc.Contains("软打样") || lc.Contains("cmyk")) actions.Add(new MerchAIAction("soft_proof", BoolValue: true));

            if (TryExtractNumber(lc, @"(?:光线|光照|光影|yaw)\D{0,4}(-?\d+(?:\.\d+)?)", out double yaw))
                actions.Add(new MerchAIAction("yaw", DoubleValue: Math.Clamp(yaw, -45, 45)));
            if (TryExtractNumber(lc, @"(?:高光|光泽)\D{0,4}(\d+(?:\.\d+)?)", out double gloss))
                actions.Add(new MerchAIAction("gloss", DoubleValue: Math.Clamp(gloss, 0, 100)));

            if (lc.Contains("铺满") || lc.Contains("cover")) actions.Add(new MerchAIAction("fit", StringValue: "cover", Label: "铺满画布"));
            else if (lc.Contains("适应") || lc.Contains("contain")) actions.Add(new MerchAIAction("fit", StringValue: "contain", Label: "适应画布"));
            else if (lc.Contains("居中") || lc.Contains("center")) actions.Add(new MerchAIAction("fit", StringValue: "center", Label: "居中"));
            else if (lc.Contains("重置图片") || lc.Contains("重置位置")) actions.Add(new MerchAIAction("fit", StringValue: "reset", Label: "重置图片变换"));

            if (TryExtractNumber(lc, @"(?:缩放|大小|尺寸)\D{0,3}(\d+(?:\.\d+)?)\s*%", out double pct))
                actions.Add(new MerchAIAction("scale", DoubleValue: Math.Clamp(pct / 100.0, 0.2, 4.0)));
            else if (lc.Contains("放大")) actions.Add(new MerchAIAction("scale_by", DoubleValue: 1.18));
            else if (lc.Contains("缩小")) actions.Add(new MerchAIAction("scale_by", DoubleValue: 0.84));
            if (TryExtractNumber(lc, @"(?:旋转|rotate)\D{0,3}(-?\d+(?:\.\d+)?)", out double rot))
                actions.Add(new MerchAIAction("rotation", DoubleValue: Math.Clamp(rot, -180, 180)));

            if (TryExtractNumber(lc, @"(?:成品宽|宽度|宽)\D{0,3}(\d+(?:\.\d+)?)", out double sw))
                actions.Add(new MerchAIAction("spec_num", Key: "trim_width_mm", DoubleValue: Math.Max(5, sw), Label: "宽度"));
            if (TryExtractNumber(lc, @"(?:成品高|高度|高)\D{0,3}(\d+(?:\.\d+)?)", out double sh))
                actions.Add(new MerchAIAction("spec_num", Key: "trim_height_mm", DoubleValue: Math.Max(5, sh), Label: "高度"));
            if (TryExtractNumber(lc, @"(?:出血)\D{0,3}(\d+(?:\.\d+)?)", out double bleed))
                actions.Add(new MerchAIAction("spec_num", Key: "bleed_mm", DoubleValue: Math.Max(0, bleed), Label: "出血"));
            if (TryExtractNumber(lc, @"(?:安全区|安全边距)\D{0,3}(\d+(?:\.\d+)?)", out double safe))
                actions.Add(new MerchAIAction("spec_num", Key: "safe_margin_mm", DoubleValue: Math.Max(0, safe), Label: "安全区"));
            if (TryExtractNumber(lc, @"(?:圆角)\D{0,3}(\d+(?:\.\d+)?)", out double rad))
                actions.Add(new MerchAIAction("spec_num", Key: "corner_radius_mm", DoubleValue: Math.Max(0, rad), Label: "圆角"));
            if (TryExtractNumber(lc, @"(?:dpi)\D{0,3}(\d+(?:\.\d+)?)", out double dpi))
                actions.Add(new MerchAIAction("spec_num", Key: "dpi", DoubleValue: Math.Clamp(Math.Round(dpi), 72, 600), Label: "DPI"));
            if (TryExtractNumber(lc, @"(?:厚度)\D{0,3}(\d+(?:\.\d+)?)", out double thick))
                actions.Add(new MerchAIAction("thickness", DoubleValue: Math.Clamp(thick, 0.1, 10.0)));
            else if (lc.Contains("恢复厚度")) actions.Add(new MerchAIAction("reset_thickness"));

            if (lc.Contains("取消透明背景") || lc.Contains("白底")) actions.Add(new MerchAIAction("transparent_bg", BoolValue: false));
            else if (lc.Contains("透明背景")) actions.Add(new MerchAIAction("transparent_bg", BoolValue: true));
            if (lc.Contains("关闭刀线") || lc.Contains("关闭刀模")) actions.Add(new MerchAIAction("die_cut", BoolValue: false));
            else if (lc.Contains("开启刀线") || lc.Contains("自动刀线") || lc.Contains("自动刀模")) actions.Add(new MerchAIAction("die_cut", BoolValue: true));

            (string Role, string Keyword)[] guides =
            [
                ("bleed", "出血线"), ("trim", "裁切线"), ("safe", "安全线"),
                ("fold", "折线"), ("punch", "挂孔"), ("slot", "插槽"),
            ];
            foreach (var (role, kw) in guides)
            {
                if (lc.Contains($"切换{kw}") || lc.Contains($"隐藏{kw}") || lc.Contains($"显示{kw}"))
                    actions.Add(new MerchAIAction("toggle_guide", Key: role, Label: kw));
            }

            if (lc.Contains("痛包") || lc.Contains("帆布包") || lc.Contains("包包")) actions.Add(new MerchAIAction("poster_scene", StringValue: "bag", Label: "帆布包"));
            else if (lc.Contains("背卡") || lc.Contains("陈列") || lc.Contains("桌面")) actions.Add(new MerchAIAction("poster_scene", StringValue: "card", Label: "背卡陈列"));
            if (lc.Contains("樱花") || lc.Contains('粉')) actions.Add(new MerchAIAction("poster_palette", StringValue: "sakura", Label: "樱花粉"));
            else if (lc.Contains("星空") || lc.Contains("天蓝") || lc.Contains('蓝')) actions.Add(new MerchAIAction("poster_palette", StringValue: "sky", Label: "晴空蓝"));
            else if (lc.Contains("燕麦") || lc.Contains("奶茶")) actions.Add(new MerchAIAction("poster_palette", StringValue: "oat", Label: "燕麦杏"));
            if (lc.Contains("竖版") || lc.Contains("竖图")) actions.Add(new MerchAIAction("poster_shape", StringValue: "portrait", Label: "竖版"));
            else if (lc.Contains("方图") || lc.Contains("正方形")) actions.Add(new MerchAIAction("poster_shape", StringValue: "square", Label: "方图"));

            if (lc.Contains("旧版硬币") || lc.Contains("1999")) actions.Add(new MerchAIAction("compare_ref", StringValue: "coin1999", Label: "1999 版一元硬币"));
            else if (lc.Contains("新版硬币") || lc.Contains("2019") || lc.Contains("硬币")) actions.Add(new MerchAIAction("compare_ref", StringValue: "coin2019", Label: "2019 版一元硬币"));
            else if (lc.Contains("银行卡") || lc.Contains("信用卡")) actions.Add(new MerchAIAction("compare_ref", StringValue: "bank_card", Label: "银行卡 (ID-1)"));
            if (lc.Contains("正面") || lc.Contains("平放")) actions.Add(new MerchAIAction("compare_angle", StringValue: "front", Label: "正面"));
            else if (lc.Contains("侧面")) actions.Add(new MerchAIAction("compare_angle", StringValue: "side", Label: "侧面 90°"));
            else if (lc.Contains("倾斜") || lc.Contains("斜视")) actions.Add(new MerchAIAction("compare_angle", StringValue: "tilted", Label: "斜视 60°"));
            if (TryExtractNumber(lc, @"(?:视角|俯角|倾角)\D{0,3}(\d+(?:\.\d+)?)", out double tilt))
                actions.Add(new MerchAIAction("compare_tilt", DoubleValue: Math.Clamp(tilt, 0, 90)));

            if (lc.Contains("撕贴纸") || lc.Contains("剥离") || lc.Contains("peel")) actions.Add(new MerchAIAction("motion_action", StringValue: "peel", Label: "揭贴纸"));
            else if (lc.Contains("拆包装") || lc.Contains("撕袋") || lc.Contains("开袋") || lc.Contains("open")) actions.Add(new MerchAIAction("motion_action", StringValue: "open", Label: "拆包装"));
            else if (lc.Contains("撕票") || lc.Contains("tear")) actions.Add(new MerchAIAction("motion_action", StringValue: "tear", Label: "撕卡片"));
            else if (lc.Contains("摇摇乐") || lc.Contains("流沙") || lc.Contains("胶囊") || lc.Contains("爱心摇") || lc.Contains("shaker")) actions.Add(new MerchAIAction("motion_action", StringValue: "shaker", Label: "摇摇乐"));
            else if (lc.Contains("晃动") || lc.Contains("摇晃") || lc.Contains("swing")) actions.Add(new MerchAIAction("motion_action", StringValue: "swing", Label: "摇挂件"));
            if (lc.Contains("关闭随形") || lc.Contains("矩形轮廓")) actions.Add(new MerchAIAction("motion_cutout", BoolValue: false));
            else if (lc.Contains("随形轮廓") || lc.Contains("开启随形")) actions.Add(new MerchAIAction("motion_cutout", BoolValue: true));
            if (lc.Contains("暂停")) actions.Add(new MerchAIAction("motion_play", BoolValue: false));
            else if (lc.Contains("播放")) actions.Add(new MerchAIAction("motion_play", BoolValue: true));
            if (lc.Contains("重置动画")) actions.Add(new MerchAIAction("reset_motion"));
            if (lc.Contains("关闭音效") || lc.Contains("静音")) actions.Add(new MerchAIAction("feedback", BoolValue: false));
            else if (lc.Contains("开启音效") || lc.Contains("打开音效")) actions.Add(new MerchAIAction("feedback", BoolValue: true));

            if (lc.Contains("暗色") || lc.Contains("深色") || lc.Contains("夜间") || lc.Contains("dark")) actions.Add(new MerchAIAction("theme", StringValue: "dark"));
            else if (lc.Contains("浅色") || lc.Contains("亮色") || lc.Contains("雾白") || lc.Contains("light")) actions.Add(new MerchAIAction("theme", StringValue: "light"));

            if (lc.Contains("重做") || lc.Contains("redo")) actions.Add(new MerchAIAction("redo"));
            else if (lc.Contains("撤销") || lc.Contains("undo")) actions.Add(new MerchAIAction("undo"));

            if (lc.Contains("印前") || lc.Contains("诊断") || lc.Contains("体检") || (lc.Contains("检查") && !lc.Contains("对比")))
                actions.Add(new MerchAIAction("preflight"));

            if (lc.Contains("导出") || lc.Contains("保存"))
            {
                if (lc.Contains("3d") || lc.Contains("样机")) actions.Add(new MerchAIAction("export", StringValue: "mockup3d", Label: "3D 样机图 PNG"));
                else if (lc.Contains("展示图") || lc.Contains("海报") || lc.Contains("摊位")) actions.Add(new MerchAIAction("export", StringValue: "poster", Label: "同人摊位展示图 PNG"));
                else if (lc.Contains("svg") || lc.Contains("线稿")) actions.Add(new MerchAIAction("export", StringValue: "svg", Label: "模板线稿 SVG"));
                else if (lc.Contains("成品") || lc.Contains("裁切")) actions.Add(new MerchAIAction("export", StringValue: "trim", Label: "成品图 PNG"));
                else if (lc.Contains("校对")) actions.Add(new MerchAIAction("export", StringValue: "proof", Label: "校对图 PNG"));
                else if (lc.Contains("mp4") || lc.Contains("视频")) actions.Add(new MerchAIAction("export", StringValue: "video", Label: "动态视频 MP4"));
                else if (lc.Contains("工程") || lc.Contains("saiermerch")) actions.Add(new MerchAIAction("export", StringValue: "project", Label: "工程文件 .saiermerch"));
                else actions.Add(new MerchAIAction("export", StringValue: "print", Label: "印刷稿 PNG"));
            }
        }

        // Deduplicate consecutive identical actions
        var dedup = new List<MerchAIAction>(actions.Count);
        foreach (var a in actions)
        {
            if (dedup.Count == 0 || dedup[^1] != a)
            {
                dedup.Add(a);
            }
        }
        return dedup;
    }

    public static MerchAIExecutionRecord Execute(
        string prompt,
        IReadOnlyList<MerchAIAction> actions,
        MerchSession session,
        Action<string>? onExport = null,
        Action? onOpenPreflight = null,
        Action<string>? onThemeChanged = null,
        Action<bool>? onFeedbackChanged = null)
    {
        var steps = new List<string>();
        int undoSteps = 0;

        foreach (var a in actions)
        {
            switch (a.Kind)
            {
                case "select_template":
                    bool wasDemo = session.IsDemoMode;
                    ulong revBefore = session.State.StateRevision;
                    session.SelectTemplate(a.StringValue);
                    steps.Add($"切换模板为「{a.Label}」");
                    if (wasDemo) undoSteps = 0;
                    else if (session.State.StateRevision != revBefore && session.State.CanUndo) undoSteps++;
                    break;
                case "view_mode":
                    session.SetViewMode(a.StringValue);
                    steps.Add($"切换视图为「{a.Label}」");
                    break;
                case "finish":
                    var s1 = session.State.Styling;
                    s1.Finish = a.StringValue;
                    session.SetStyling(s1);
                    steps.Add($"表面工艺设为「{a.Label}」");
                    break;
                case "foil":
                    var s2 = session.State.Styling;
                    s2.Foil = a.StringValue;
                    session.SetStyling(s2);
                    steps.Add($"烫印工艺设为「{a.Label}」");
                    break;
                case "yaw":
                    var s3 = session.State.Styling;
                    s3.Yaw = a.DoubleValue;
                    session.SetStyling(s3);
                    steps.Add($"光线角度设为 {(int)Math.Round(a.DoubleValue)}°");
                    break;
                case "gloss":
                    var s4 = session.State.Styling;
                    s4.Gloss = a.DoubleValue;
                    session.SetStyling(s4);
                    steps.Add($"高光强度设为 {(int)Math.Round(a.DoubleValue)}%");
                    break;
                case "shadow":
                    var s5 = session.State.Styling;
                    s5.Shadow = a.BoolValue;
                    session.SetStyling(s5);
                    steps.Add(a.BoolValue ? "开启投影阴影" : "关闭投影阴影");
                    break;
                case "ring":
                    var s6 = session.State.Styling;
                    s6.Ring = a.BoolValue;
                    session.SetStyling(s6);
                    steps.Add(a.BoolValue ? "显示金属扣环" : "隐藏金属扣环");
                    break;
                case "reset_styling":
                    session.ResetStyling();
                    steps.Add("重置工艺与材质");
                    break;
                case "fit":
                    session.FitArtwork(a.StringValue);
                    steps.Add($"图片{a.Label}");
                    undoSteps++;
                    break;
                case "scale":
                    var t1 = session.State.Transform;
                    t1.Scale = a.DoubleValue;
                    session.SetTransform(t1, live: false);
                    steps.Add($"图片缩放至 {(int)Math.Round(a.DoubleValue * 100)}%");
                    undoSteps++;
                    break;
                case "scale_by":
                    session.ZoomArtwork(a.DoubleValue);
                    session.CommitGesture();
                    steps.Add(a.DoubleValue >= 1 ? "放大图片" : "缩小图片");
                    undoSteps++;
                    break;
                case "rotation":
                    var t2 = session.State.Transform;
                    t2.Rotation = a.DoubleValue;
                    session.SetTransform(t2, live: false);
                    steps.Add($"图片旋转至 {(int)Math.Round(a.DoubleValue)}°");
                    undoSteps++;
                    break;
                case "spec_num":
                    session.UpdateSpecNumber(a.Key, a.DoubleValue);
                    steps.Add($"{a.Label}设为 {a.DoubleValue:F1}");
                    undoSteps++;
                    break;
                case "transparent_bg":
                    session.UpdateSpecBool("transparent_background", a.BoolValue);
                    steps.Add(a.BoolValue ? "开启透明背景" : "关闭透明背景");
                    undoSteps++;
                    break;
                case "die_cut":
                    session.SetDieCut(a.BoolValue);
                    steps.Add(a.BoolValue ? "开启自动刀模线" : "关闭自动刀模线");
                    undoSteps++;
                    break;
                case "soft_proof":
                    session.SetSoftProof(a.BoolValue);
                    steps.Add(a.BoolValue ? "开启 CMYK 软打样" : "关闭 CMYK 软打样");
                    break;
                case "toggle_guide":
                    session.ToggleGuide(a.Key);
                    steps.Add($"切换{a.Label}显示");
                    undoSteps++;
                    break;
                case "poster_scene":
                    var p1 = session.State.Poster;
                    p1.Scene = a.StringValue;
                    session.SetPoster(p1);
                    steps.Add($"摊位场景设为「{a.Label}」");
                    break;
                case "poster_palette":
                    var p2 = session.State.Poster;
                    p2.Palette = a.StringValue;
                    session.SetPoster(p2);
                    steps.Add($"摊位配色设为「{a.StringValue}」");
                    break;
                case "poster_shape":
                    var p3 = session.State.Poster;
                    p3.Shape = a.StringValue;
                    session.SetPoster(p3);
                    steps.Add($"展示画幅设为「{a.StringValue}」");
                    break;
                case "poster_title":
                    var p4 = session.State.Poster;
                    p4.Title = a.StringValue;
                    session.SetPoster(p4);
                    steps.Add($"标题设为「{a.StringValue}」");
                    break;
                case "poster_author":
                    var p5 = session.State.Poster;
                    p5.Author = a.StringValue;
                    session.SetPoster(p5);
                    steps.Add($"署名设为「{a.StringValue}」");
                    break;
                case "compare_ref":
                    session.SetCompare(a.StringValue, session.State.CompareAngle);
                    steps.Add($"对比参照物设为「{a.Label}」");
                    break;
                case "compare_angle":
                    session.SetCompare(session.State.CompareRef, a.StringValue);
                    steps.Add($"对比角度设为「{a.Label}」");
                    break;
                case "compare_tilt":
                    session.SetCompareTilt(a.DoubleValue);
                    steps.Add($"对比视角设为 {(int)Math.Round(a.DoubleValue)}°");
                    break;
                case "thickness":
                    session.SetThickness(a.DoubleValue);
                    steps.Add($"厚度设为 {a.DoubleValue:F2} mm");
                    break;
                case "reset_thickness":
                    session.ResetThickness();
                    steps.Add("恢复示例厚度");
                    break;
                case "motion_action":
                    var m1 = session.State.Motion;
                    m1.Action = a.StringValue;
                    session.SetMotion(m1);
                    steps.Add($"互动玩法设为「{a.Label}」");
                    break;
                case "motion_cutout":
                    var m2 = session.State.Motion;
                    m2.Cutout = a.BoolValue;
                    session.SetMotion(m2);
                    steps.Add(a.BoolValue ? "启用随形轮廓" : "使用模板外框轮廓");
                    break;
                case "motion_play":
                    session.SetMotionPlaying(a.BoolValue);
                    steps.Add(a.BoolValue ? "开始播放动态" : "暂停播放动态");
                    break;
                case "reset_motion":
                    session.ResetMotion();
                    steps.Add("重置动态试玩");
                    break;
                case "feedback":
                    session.FeedbackEnabled = a.BoolValue;
                    onFeedbackChanged?.Invoke(a.BoolValue);
                    steps.Add(a.BoolValue ? "开启互动音效" : "关闭互动音效");
                    break;
                case "theme":
                    session.SetTheme(a.StringValue);
                    onThemeChanged?.Invoke(a.StringValue);
                    steps.Add($"外观切换为「{(a.StringValue == "dark" ? "夜间" : "雾白")}」");
                    break;
                case "undo":
                    session.Undo();
                    steps.Add("撤销上一步");
                    break;
                case "redo":
                    session.Redo();
                    steps.Add("重做下一步");
                    break;
                case "preflight":
                    onOpenPreflight?.Invoke();
                    steps.Add("已打开印前检查报告");
                    break;
                case "export":
                    onExport?.Invoke(a.StringValue);
                    steps.Add($"触发导出：{a.Label}");
                    break;
            }
        }

        string summary = steps.Count == 0
            ? "未识别到可执行指令，请尝试更具体的描述或配置云端模型。"
            : $"已执行 {steps.Count} 项操作";

        return new MerchAIExecutionRecord(
            prompt,
            summary,
            steps,
            undoSteps,
            FormatPreflightSummary(session.State.Preflight),
            UsedCloudLlm: false);
    }

    public static void UndoLast(int steps, MerchSession session)
    {
        for (int i = 0; i < steps && session.State.CanUndo; i++)
        {
            session.Undo();
        }
    }

    public static string FormatPreflightSummary(MerchPreflightReport? p)
    {
        if (p is null) return "暂无印前检查数据";
        return p.TotalIssueCount == 0
            ? $"印前通过（{p.Resolution.EffectivePpi:F0} PPI / 出血 {p.Bleed.Mm:F1} mm）"
            : $"发现 {p.TotalIssueCount} 项提醒（{p.Resolution.EffectivePpi:F0} PPI / 出血 {p.Bleed.Mm:F1} mm）";
    }

    public static async Task<(string Summary, List<string> CommandJsonList)> PlanWithLlmAsync(
        string prompt,
        MerchSession session,
        MerchAIConfig config)
    {
        string url = string.IsNullOrWhiteSpace(config.BaseUrl) ? DefaultBaseUrl : config.BaseUrl.Trim();
        string model = string.IsNullOrWhiteSpace(config.Model) ? DefaultModel : config.Model.Trim();
        string tplLines = string.Join("\n", session.Templates.Select(t => $"{t.Spec.Id}: {t.Spec.NameZh}"));
        string sysPrompt =
            "你是「云打样 (YunMerch)」的 AI 操作助手。输出严格 JSON 对象：\n" +
            "{\"summary\":\"简短中文总结\",\"commands\":[{\"cmd\":\"...\"}]}\n" +
            "允许 cmd: select_template, set_view_mode(flat|showcase|mockup3d|booth|compare|motion), fit_artwork(cover|contain|center|reset), " +
            "set_transform, set_styling(finish:gloss|matte|holo, foil:none|gold|silver|rose), reset_styling, " +
            "set_poster(scene:card|bag, palette:sakura|sky|oat, shape:square|portrait), set_motion(action:peel|open|tear|swing|shaker), " +
            "set_motion_playing, reset_motion, set_compare(reference:coin2019|coin1999|bank_card, angle:front|tilted|side), " +
            "set_compare_tilt, set_thickness, reset_thickness, set_theme, set_soft_proof, set_die_cut, toggle_guide, update_spec, reset_spec, undo, redo。\n" +
            $"可用模板：\n{tplLines}\n当前状态：\n{session.RawStateJson()}";

        using var ms = new MemoryStream();
        using (var w = new Utf8JsonWriter(ms))
        {
            w.WriteStartObject();
            w.WriteString("model", model);
            w.WriteNumber("temperature", 0);
            w.WriteStartObject("response_format");
            w.WriteString("type", "json_object");
            w.WriteEndObject();
            w.WriteStartArray("messages");
            w.WriteStartObject();
            w.WriteString("role", "system");
            w.WriteString("content", sysPrompt);
            w.WriteEndObject();
            w.WriteStartObject();
            w.WriteString("role", "user");
            w.WriteString("content", prompt);
            w.WriteEndObject();
            w.WriteEndArray();
            w.WriteEndObject();
        }

        using var req = new HttpRequestMessage(HttpMethod.Post, url)
        {
            Content = new ByteArrayContent(ms.ToArray()),
        };
        req.Content.Headers.ContentType = new MediaTypeHeaderValue("application/json");
        req.Headers.Authorization = new AuthenticationHeaderValue("Bearer", config.ApiKey.Trim());

        using var resp = await SharedHttp.SendAsync(req);
        if (!resp.IsSuccessStatusCode)
        {
            throw new InvalidOperationException($"云端模型返回错误状态码：{(int)resp.StatusCode}。");
        }
        string raw = await resp.Content.ReadAsStringAsync();
        using var outer = JsonDocument.Parse(raw);
        string? content = outer.RootElement
            .GetProperty("choices")[0]
            .GetProperty("message")
            .GetProperty("content")
            .GetString();
        if (string.IsNullOrWhiteSpace(content))
        {
            throw new InvalidOperationException("云端模型未返回内容。");
        }

        using var inner = JsonDocument.Parse(content);
        var root = inner.RootElement;
        string summary = root.TryGetProperty("summary", out var sEl) ? sEl.GetString() ?? "已完成云端指令规划" : "已完成云端指令规划";
        var commands = new List<string>();
        if (root.TryGetProperty("commands", out var arr) && arr.ValueKind == JsonValueKind.Array)
        {
            foreach (var item in arr.EnumerateArray())
            {
                if (item.ValueKind == JsonValueKind.Object &&
                    item.TryGetProperty("cmd", out var cmdEl) &&
                    cmdEl.GetString() is { } cmdName &&
                    AllowedCommands.Contains(cmdName))
                {
                    commands.Add(item.GetRawText());
                }
            }
        }
        return (summary, commands);
    }

    public static MerchAIExecutionRecord ExecuteValidatedCommands(
        string prompt,
        string summary,
        IReadOnlyList<string> commandJsonList,
        MerchSession session,
        Action<string>? onThemeChanged = null)
    {
        var steps = new List<string>();
        int undoSteps = 0;
        foreach (string cmdJson in commandJsonList)
        {
            using var doc = JsonDocument.Parse(cmdJson);
            string cmd = doc.RootElement.GetProperty("cmd").GetString() ?? "";
            if (!AllowedCommands.Contains(cmd)) continue;
            ulong revBefore = session.State.StateRevision;
            if (session.DispatchRawCommandJson(cmdJson))
            {
                steps.Add(cmd);
                if (cmd == "set_theme" && doc.RootElement.TryGetProperty("theme", out var themeEl) && themeEl.ValueKind == JsonValueKind.String)
                {
                    string? nextTheme = themeEl.GetString();
                    if (nextTheme is "light" or "dark")
                    {
                        onThemeChanged?.Invoke(nextTheme);
                    }
                }
                bool changed = session.State.StateRevision != revBefore;
                if (changed && cmd is "select_template" or "fit_artwork" or "set_transform" or "update_spec" or "reset_spec" or "set_die_cut" or "toggle_guide")
                {
                    undoSteps++;
                }
            }
        }
        return new MerchAIExecutionRecord(
            prompt,
            steps.Count == 0 ? "云端未返回可执行的有效指令" : summary,
            steps,
            undoSteps,
            FormatPreflightSummary(session.State.Preflight),
            UsedCloudLlm: true);
    }

    private static bool TryExtractNamed(string clause, string[] prefixes, out string value)
    {
        foreach (string prefix in prefixes)
        {
            int idx = clause.IndexOf(prefix, StringComparison.OrdinalIgnoreCase);
            if (idx >= 0)
            {
                string v = clause[(idx + prefix.Length)..].Trim().Trim('"', '\'', '“', '”', '‘', '’', '「', '」', '『', '』');
                if (!string.IsNullOrEmpty(v))
                {
                    value = v;
                    return true;
                }
            }
        }
        value = "";
        return false;
    }

    private static bool TryExtractNumber(string text, string pattern, out double value)
    {
        var match = Regex.Match(text, pattern, RegexOptions.IgnoreCase);
        if (match.Success && double.TryParse(match.Groups[1].Value, System.Globalization.NumberStyles.Float, System.Globalization.CultureInfo.InvariantCulture, out value))
        {
            return true;
        }
        value = 0;
        return false;
    }

    private static MerchTemplatePreset? MatchTemplate(string clause, IReadOnlyList<MerchTemplatePreset> templates)
    {
        string norm = MerchTemplateCatalog.Normalize(clause);
        bool isPureMotion = norm.Contains("撕贴纸", StringComparison.Ordinal)
            || norm.Contains("揭贴纸", StringComparison.Ordinal)
            || norm.Contains("拆包装", StringComparison.Ordinal)
            || norm.Contains("撕袋", StringComparison.Ordinal)
            || norm.Contains("撕票", StringComparison.Ordinal)
            || norm.Contains("摇摇乐", StringComparison.Ordinal)
            || norm.Contains("流沙", StringComparison.Ordinal);
        if (isPureMotion && !norm.Contains("切换", StringComparison.Ordinal) && !norm.Contains("换成", StringComparison.Ordinal) && !norm.Contains("改成", StringComparison.Ordinal))
        {
            return null;
        }

        var exact = templates.FirstOrDefault(t =>
            norm.Contains(MerchTemplateCatalog.Normalize(t.Spec.NameZh), StringComparison.Ordinal) ||
            norm.Contains(MerchTemplateCatalog.Normalize(t.Spec.NameEn), StringComparison.Ordinal) ||
            norm.Contains(t.Spec.Id.ToLowerInvariant(), StringComparison.Ordinal));
        if (exact is not null) return exact;

        bool wantsSticker = norm.Contains("模切贴纸", StringComparison.Ordinal)
            || norm.Contains("不干胶", StringComparison.Ordinal)
            || norm.Contains("sticker", StringComparison.Ordinal)
            || (norm.Contains("贴纸", StringComparison.Ordinal) && !norm.Contains("揭贴纸", StringComparison.Ordinal) && !norm.Contains("撕贴纸", StringComparison.Ordinal));
        bool wantsKeychain = norm.Contains("挂件", StringComparison.Ordinal) || norm.Contains("钥匙扣", StringComparison.Ordinal) || norm.Contains("挂饰", StringComparison.Ordinal) || norm.Contains("吊坠", StringComparison.Ordinal) || norm.Contains("keychain", StringComparison.Ordinal) || norm.Contains("charm", StringComparison.Ordinal);
        bool wantsStandee = norm.Contains("立牌", StringComparison.Ordinal) || norm.Contains("standee", StringComparison.Ordinal);
        bool wantsBadge = norm.Contains("吧唧", StringComparison.Ordinal) || norm.Contains("徽章", StringComparison.Ordinal) || norm.Contains("badge", StringComparison.Ordinal);
        bool isPosterOrVideoShapeClause = norm.Contains("海报", StringComparison.Ordinal)
            || norm.Contains("展示图", StringComparison.Ordinal)
            || norm.Contains("视频", StringComparison.Ordinal)
            || norm.Contains("1:1", StringComparison.Ordinal)
            || norm.Contains("方图", StringComparison.Ordinal)
            || norm.Contains("竖图", StringComparison.Ordinal);
        bool wantsSquare = norm.Contains("方吧唧", StringComparison.Ordinal)
            || norm.Contains("方章", StringComparison.Ordinal)
            || ((!isPosterOrVideoShapeClause || wantsBadge) && (norm.Contains("方形", StringComparison.Ordinal) || norm.Contains("square", StringComparison.Ordinal)));
        bool wantsRect = norm.Contains("长方", StringComparison.Ordinal) || norm.Contains("矩形", StringComparison.Ordinal) || norm.Contains("65x40", StringComparison.Ordinal) || norm.Contains("rect", StringComparison.Ordinal);
        bool wantsHeart = norm.Contains("心形", StringComparison.Ordinal) || norm.Contains("爱心", StringComparison.Ordinal) || norm.Contains("heart", StringComparison.Ordinal);
        bool wants5cm = Regex.IsMatch(norm, @"(?<![\d.])5\s*(?:cm|厘米)(?![\d.%])");
        bool wants6cm = Regex.IsMatch(norm, @"(?<![\d.])6\s*(?:cm|厘米)(?![\d.%])");
        bool wants8cm = Regex.IsMatch(norm, @"(?<![\d.])8\s*(?:cm|厘米)(?![\d.%])");
        bool wants10cm = Regex.IsMatch(norm, @"(?<![\d.])10\s*(?:cm|厘米)(?![\d.%])");
        bool wants15cm = Regex.IsMatch(norm, @"(?<![\d.])15\s*(?:cm|厘米)(?![\d.%])");
        bool wants18cm = Regex.IsMatch(norm, @"(?<![\d.])18\s*(?:cm|厘米)(?![\d.%])");
        bool wants44 = Regex.IsMatch(norm, @"(?<![\d.])44\s*(?:mm|毫米)?(?![\d.%])");
        bool wants58 = Regex.IsMatch(norm, @"(?<![\d.])58\s*(?:mm|毫米)?(?![\d.%])");
        bool wants75 = Regex.IsMatch(norm, @"(?<![\d.])75\s*(?:mm|毫米)?(?![\d.%])");

        MerchTemplatePreset? ById(string id) => templates.FirstOrDefault(t => t.Spec.Id == id);

        string compact = norm.Replace(" ", "", StringComparison.Ordinal);
        bool hasEditKeyword = norm.Contains("旋转", StringComparison.Ordinal)
            || norm.Contains("角度", StringComparison.Ordinal)
            || norm.Contains("度", StringComparison.Ordinal)
            || norm.Contains("缩放", StringComparison.Ordinal)
            || norm.Contains("放大", StringComparison.Ordinal)
            || norm.Contains("缩小", StringComparison.Ordinal)
            || norm.Contains("宽度", StringComparison.Ordinal)
            || norm.Contains("高度", StringComparison.Ordinal)
            || norm.Contains("出血", StringComparison.Ordinal)
            || norm.Contains("安全", StringComparison.Ordinal)
            || norm.Contains("圆角", StringComparison.Ordinal)
            || norm.Contains("书脊", StringComparison.Ordinal)
            || norm.Contains("孔径", StringComparison.Ordinal)
            || norm.Contains("孔心", StringComparison.Ordinal)
            || norm.Contains("槽宽", StringComparison.Ordinal)
            || norm.Contains("厚度", StringComparison.Ordinal)
            || norm.Contains("dpi", StringComparison.Ordinal)
            || norm.Contains("ppi", StringComparison.Ordinal);
        bool hasTemplateSwitchIntent = norm.Contains("切换", StringComparison.Ordinal)
            || norm.Contains("换成", StringComparison.Ordinal)
            || norm.Contains("改成", StringComparison.Ordinal)
            || norm.Contains("做个", StringComparison.Ordinal)
            || norm.Contains("做一个", StringComparison.Ordinal)
            || norm.Contains("要一个", StringComparison.Ordinal);

        // 1. Explicit product + size combinations first.
        if (wantsSticker)
        {
            if (wants5cm) return ById("paper_sticker_5cm");
            return ById("paper_sticker_7cm");
        }
        if (wantsKeychain)
        {
            if (wants5cm) return ById("acrylic_keychain_5cm");
            if (wants8cm) return ById("acrylic_keychain_8cm");
            return ById("acrylic_keychain_6cm");
        }
        if (wantsStandee)
        {
            if (wants10cm || norm.Contains("小立牌", StringComparison.Ordinal)) return ById("acrylic_standee_10cm");
            if (wants18cm || norm.Contains("大立牌", StringComparison.Ordinal)) return ById("acrylic_standee_18cm");
            return ById("acrylic_standee_15cm");
        }

        // 2. Explicit paper & book products.
        if (norm.Contains("饭制小卡", StringComparison.Ordinal) || norm.Contains("55x85", StringComparison.Ordinal) || norm.Contains("photocard", StringComparison.Ordinal)) return ById("paper_photocard_55x85");
        if (norm.Contains("透卡", StringComparison.Ordinal) || norm.Contains("63x88", StringComparison.Ordinal) || norm.Contains("clear card", StringComparison.Ordinal)) return ById("paper_clear_card");
        if (norm.Contains("拍立得", StringComparison.Ordinal) || norm.Contains("小卡", StringComparison.Ordinal) || norm.Contains("polaroid", StringComparison.Ordinal)) return ById("paper_polaroid");
        if (norm.Contains("激光票", StringComparison.Ordinal) || norm.Contains("镭射票", StringComparison.Ordinal) || norm.Contains("票根", StringComparison.Ordinal) || norm.Contains("ticket", StringComparison.Ordinal)) return ById("paper_laser_ticket");
        if (norm.Contains("长色纸", StringComparison.Ordinal) || norm.Contains("长条色纸", StringComparison.Ordinal)) return ById("paper_shikishi_long");
        if (norm.Contains("色纸", StringComparison.Ordinal) || norm.Contains("小色纸", StringComparison.Ordinal) || norm.Contains("shikishi", StringComparison.Ordinal)) return ById("paper_shikishi_small");
        if (norm.Contains("明信片", StringComparison.Ordinal) || norm.Contains("postcard", StringComparison.Ordinal)) return ById("paper_postcard");
        if (compact.Contains("b5封面", StringComparison.Ordinal) || compact.Contains("b5封", StringComparison.Ordinal) || compact.Contains("b5展开", StringComparison.Ordinal)) return ById("book_b5_cover_spread");
        if (compact.Contains("b5黑白", StringComparison.Ordinal) || compact.Contains("b5漫画", StringComparison.Ordinal) || compact.Contains("600dpi", StringComparison.Ordinal)) return ById("book_b5_manga_600");
        if (compact.Contains("b5", StringComparison.Ordinal)) return ById("book_b5_color_page");
        if (compact.Contains("a5封面", StringComparison.Ordinal) || compact.Contains("a5封", StringComparison.Ordinal) || compact.Contains("a5展开", StringComparison.Ordinal)) return ById("book_a5_cover_spread");
        if (compact.Contains("a5", StringComparison.Ordinal) || norm.Contains("同人本", StringComparison.Ordinal)) return ById("book_a5_page");
        if (compact.Contains("a4", StringComparison.Ordinal) || norm.Contains("画集", StringComparison.Ordinal) || norm.Contains("artbook", StringComparison.Ordinal)) return ById("book_a4_artbook");
        if (compact.Contains("16k", StringComparison.Ordinal) || compact.Contains("16开", StringComparison.Ordinal)) return ById("book_16k_page");

        // 3. Badge shape / size rules.
        if (wantsHeart) return ById("badge_57x52_heart");
        if (wantsRect) return ById("badge_65x40_rect");
        if (wantsSquare) return ById("badge_58_square");
        bool allowBareBadgeSize = !hasEditKeyword && (wantsBadge || hasTemplateSwitchIntent || norm.Contains("mm", StringComparison.Ordinal) || norm.Contains("毫米", StringComparison.Ordinal));
        if (allowBareBadgeSize && wants44) return ById("badge_44_circle");
        if (allowBareBadgeSize && wants75) return ById("badge_75_circle");
        if (allowBareBadgeSize && wants58) return ById("badge_58_circle");
        if (wantsBadge) return ById("badge_58_circle");

        // 4. Bare size fallbacks last.
        if (!hasEditKeyword)
        {
            if (wants18cm) return ById("acrylic_standee_18cm");
            if (wants15cm) return ById("acrylic_standee_15cm");
            if (wants10cm) return ById("acrylic_standee_10cm");
            if (wants8cm) return ById("acrylic_keychain_8cm");
            if (wants6cm) return ById("acrylic_keychain_6cm");
            if (wants5cm) return ById("acrylic_keychain_5cm");
        }

        var hits = MerchTemplateCatalog.Search(templates, clause);
        if (hits.Count > 0 && (hits.Count == 1 || hits[0].Score >= hits[1].Score + 40))
        {
            return hits[0].Preset;
        }
        return null;
    }
}
