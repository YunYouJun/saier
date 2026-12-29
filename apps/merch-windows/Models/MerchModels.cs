using System.Diagnostics.CodeAnalysis;
using System.Text.Json.Serialization;

namespace SaierMerchWin.Models;

internal sealed class MerchPunchHole
{
    [JsonPropertyName("offset_top_mm")]
    public double OffsetTopMm { get; set; }

    [JsonPropertyName("diameter_mm")]
    public double DiameterMm { get; set; }
}

internal sealed class MerchStandeeSlot
{
    [JsonPropertyName("width_mm")]
    public double WidthMm { get; set; }

    [JsonPropertyName("height_mm")]
    public double HeightMm { get; set; }
}

internal sealed class MerchCutPolicy
{
    [JsonPropertyName("default_mode")]
    public string DefaultMode { get; set; } = "fixed";

    [JsonPropertyName("allow_alpha")]
    public bool AllowAlpha { get; set; }

    [JsonPropertyName("margin_mm")]
    public double? MarginMm { get; set; }
}

[DynamicallyAccessedMembers(DynamicallyAccessedMemberTypes.PublicProperties)]
internal sealed class MerchTemplateSpec
{
    [JsonPropertyName("schema")]
    public string Schema { get; set; } = "saier.print-template.v1";

    [JsonPropertyName("id")]
    public string Id { get; set; } = "badge_58_circle";

    [JsonPropertyName("name_zh")]
    public string NameZh { get; set; } = "";

    [JsonPropertyName("name_en")]
    public string NameEn { get; set; } = "";

    [JsonPropertyName("note_zh")]
    public string? NoteZh { get; set; }

    [JsonPropertyName("note_en")]
    public string? NoteEn { get; set; }

    [JsonPropertyName("category")]
    public string Category { get; set; } = "badge";

    [JsonPropertyName("shape")]
    public string Shape { get; set; } = "circle";

    [JsonPropertyName("trim_width_mm")]
    public double TrimWidthMm { get; set; } = 58;

    [JsonPropertyName("trim_height_mm")]
    public double TrimHeightMm { get; set; } = 58;

    [JsonPropertyName("bleed_mm")]
    public double BleedMm { get; set; } = 6;

    [JsonPropertyName("safe_margin_mm")]
    public double SafeMarginMm { get; set; } = 5;

    [JsonPropertyName("safe_margin_bottom_mm")]
    public double? SafeMarginBottomMm { get; set; }

    [JsonPropertyName("corner_radius_mm")]
    public double CornerRadiusMm { get; set; }

    [JsonPropertyName("spine_width_mm")]
    public double? SpineWidthMm { get; set; }

    [JsonPropertyName("punch_hole_mm")]
    public MerchPunchHole? PunchHoleMm { get; set; }

    [JsonPropertyName("standee_slot_mm")]
    public MerchStandeeSlot? StandeeSlotMm { get; set; }

    [JsonPropertyName("cut_policy")]
    public MerchCutPolicy? CutPolicy { get; set; }

    [JsonPropertyName("dpi")]
    public double Dpi { get; set; } = 350;

    [JsonPropertyName("transparent_background")]
    public bool TransparentBackground { get; set; }

    [JsonPropertyName("recommended_soft_proof")]
    public string RecommendedSoftProof { get; set; } = "japan_color_2001_coated";

    [JsonPropertyName("visible")]
    public bool Visible { get; set; } = true;

    [JsonPropertyName("show_trim_mask")]
    public bool ShowTrimMask { get; set; }

    [JsonPropertyName("mask_opacity")]
    public double MaskOpacity { get; set; } = 0.42;

    [JsonIgnore]
    public bool AllowsAlphaDieCut => CutPolicy?.AllowAlpha ?? (Category == "acrylic");

    [JsonIgnore]
    public bool IsDieCutSticker => Category == "paper" && AllowsAlphaDieCut;
}

[DynamicallyAccessedMembers(DynamicallyAccessedMemberTypes.PublicProperties)]
internal sealed class MerchTemplateCatalogMeta
{
    [JsonPropertyName("family_id")]
    public string FamilyId { get; set; } = "";

    [JsonPropertyName("family_name_zh")]
    public string FamilyNameZh { get; set; } = "";

    [JsonPropertyName("family_name_en")]
    public string FamilyNameEn { get; set; } = "";

    [JsonPropertyName("variant_label_zh")]
    public string VariantLabelZh { get; set; } = "";

    [JsonPropertyName("variant_label_en")]
    public string VariantLabelEn { get; set; } = "";

    [JsonPropertyName("tags")]
    public List<string> Tags { get; set; } = [];

    [JsonPropertyName("sort_order")]
    public int SortOrder { get; set; }

    [JsonPropertyName("is_family_default")]
    public bool IsFamilyDefault { get; set; }

    [JsonPropertyName("recommended_motion")]
    public string? RecommendedMotion { get; set; }
}

[DynamicallyAccessedMembers(DynamicallyAccessedMemberTypes.PublicProperties)]
internal sealed class MerchTemplatePreset
{
    [JsonPropertyName("spec")]
    public MerchTemplateSpec Spec { get; set; } = new();

    [JsonPropertyName("recommended_width_px")]
    public int RecommendedWidthPx { get; set; }

    [JsonPropertyName("recommended_height_px")]
    public int RecommendedHeightPx { get; set; }

    [JsonPropertyName("catalog")]
    public MerchTemplateCatalogMeta? Catalog { get; set; }

    public string CompactDimensionsLabel
    {
        get
        {
            double fullW = Spec.SpineWidthMm is { } sp ? Spec.TrimWidthMm * 2 + sp : Spec.TrimWidthMm;
            return $"{(int)Math.Round(fullW)}×{(int)Math.Round(Spec.TrimHeightMm)} mm";
        }
    }
}

internal sealed class MerchArtworkTransform
{
    [JsonPropertyName("offsetX")]
    public double OffsetX { get; set; }

    [JsonPropertyName("offsetY")]
    public double OffsetY { get; set; }

    [JsonPropertyName("scale")]
    public double Scale { get; set; } = 1.0;

    [JsonPropertyName("rotation")]
    public double Rotation { get; set; }
}

internal sealed class MerchStyling
{
    [JsonPropertyName("finish")]
    public string Finish { get; set; } = "gloss";

    [JsonPropertyName("foil")]
    public string Foil { get; set; } = "none";

    [JsonPropertyName("shadow")]
    public bool Shadow { get; set; } = true;

    [JsonPropertyName("ring")]
    public bool Ring { get; set; } = true;

    [JsonPropertyName("yaw")]
    public double Yaw { get; set; } = -12;

    [JsonPropertyName("gloss")]
    public double Gloss { get; set; } = 68;
}

internal sealed class MerchPosterSettings
{
    [JsonPropertyName("scene")]
    public string Scene { get; set; } = "card";

    [JsonPropertyName("palette")]
    public string Palette { get; set; } = "sakura";

    [JsonPropertyName("shape")]
    public string Shape { get; set; } = "portrait";

    [JsonPropertyName("title")]
    public string Title { get; set; } = "";

    [JsonPropertyName("author")]
    public string Author { get; set; } = "";
}

internal sealed class MerchMotionPrefs
{
    [JsonPropertyName("action")]
    public string Action { get; set; } = "peel";

    [JsonPropertyName("cutout")]
    public bool Cutout { get; set; } = true;

    [JsonPropertyName("videoShape")]
    public string VideoShape { get; set; } = "portrait";
}

internal sealed class MerchTurntablePrefs
{
    [JsonPropertyName("preset")]
    public string Preset { get; set; } = "turntable";

    [JsonPropertyName("speed")]
    public string Speed { get; set; } = "medium";

    [JsonPropertyName("videoShape")]
    public string VideoShape { get; set; } = "portrait";
}

internal sealed class MerchMotionPose
{
    [JsonPropertyName("amount")]
    public double Amount { get; set; }

    [JsonPropertyName("velocity")]
    public double Velocity { get; set; }

    [JsonPropertyName("angle")]
    public double Angle { get; set; } = 0.72;

    [JsonPropertyName("side")]
    public double Side { get; set; } = 1.0;

    [JsonPropertyName("time")]
    public double Time { get; set; }
}

internal sealed class MerchResolutionReport
{
    [JsonPropertyName("effectivePpi")]
    public double EffectivePpi { get; set; }

    [JsonPropertyName("targetDpi")]
    public double TargetDpi { get; set; }

    [JsonPropertyName("recommendedDpi")]
    public double RecommendedDpi { get; set; }

    [JsonPropertyName("issues")]
    public List<string> Issues { get; set; } = [];
}

internal sealed class MerchBleedReport
{
    [JsonPropertyName("mm")]
    public double Mm { get; set; }

    [JsonPropertyName("recommendedMm")]
    public double RecommendedMm { get; set; }

    [JsonPropertyName("fullBleed")]
    public bool FullBleed { get; set; }

    [JsonPropertyName("issues")]
    public List<string> Issues { get; set; } = [];
}

internal sealed class MerchSafeReport
{
    [JsonPropertyName("mm")]
    public double Mm { get; set; }

    [JsonPropertyName("bottomMm")]
    public double BottomMm { get; set; }

    [JsonPropertyName("checkedSilhouette")]
    public bool CheckedSilhouette { get; set; }

    [JsonPropertyName("issues")]
    public List<string> Issues { get; set; } = [];
}

internal sealed class MerchCutReport
{
    [JsonPropertyName("kind")]
    public string Kind { get; set; } = "template";

    [JsonPropertyName("tabWidthMm")]
    public double? TabWidthMm { get; set; }

    [JsonPropertyName("issues")]
    public List<string> Issues { get; set; } = [];
}

internal sealed class MerchPreflightReport
{
    [JsonPropertyName("resolution")]
    public MerchResolutionReport Resolution { get; set; } = new();

    [JsonPropertyName("bleed")]
    public MerchBleedReport Bleed { get; set; } = new();

    [JsonPropertyName("safe")]
    public MerchSafeReport Safe { get; set; } = new();

    [JsonPropertyName("cut")]
    public MerchCutReport Cut { get; set; } = new();

    public int TotalIssueCount =>
        Resolution.Issues.Count + Bleed.Issues.Count + Safe.Issues.Count + Cut.Issues.Count;
}

internal sealed class MerchStateSnapshot
{
    [JsonPropertyName("stateRevision")]
    public ulong StateRevision { get; set; }

    [JsonPropertyName("spec")]
    public MerchTemplateSpec Spec { get; set; } = new();

    [JsonPropertyName("pixelSize")]
    public int[] PixelSize { get; set; } = [965, 965];

    [JsonPropertyName("transform")]
    public MerchArtworkTransform Transform { get; set; } = new();

    [JsonPropertyName("hiddenGuides")]
    public List<string> HiddenGuides { get; set; } = [];

    [JsonPropertyName("dieCutEnabled")]
    public bool DieCutEnabled { get; set; } = true;

    [JsonPropertyName("bleedFill")]
    public string BleedFill { get; set; } = "none";

    [JsonPropertyName("canUndo")]
    public bool CanUndo { get; set; }

    [JsonPropertyName("canRedo")]
    public bool CanRedo { get; set; }

    [JsonPropertyName("hasArtwork")]
    public bool HasArtwork { get; set; }

    [JsonPropertyName("artworkName")]
    public string ArtworkName { get; set; } = "";

    [JsonPropertyName("artworkSize")]
    public int[] ArtworkSize { get; set; } = [0, 0];

    [JsonPropertyName("artworkHasTransparency")]
    public bool ArtworkHasTransparency { get; set; }

    [JsonPropertyName("hasFoilMask")]
    public bool HasFoilMask { get; set; }

    [JsonPropertyName("hasTextOverlay")]
    public bool HasTextOverlay { get; set; }

    [JsonPropertyName("thicknessMm")]
    public double ThicknessMm { get; set; } = 3.0;

    [JsonPropertyName("exampleThickness")]
    public bool ExampleThickness { get; set; } = true;

    [JsonPropertyName("viewMode")]
    public string ViewMode { get; set; } = "flat";

    [JsonPropertyName("theme")]
    public string Theme { get; set; } = "light";

    [JsonPropertyName("styling")]
    public MerchStyling Styling { get; set; } = new();

    [JsonPropertyName("poster")]
    public MerchPosterSettings Poster { get; set; } = new();

    [JsonPropertyName("motion")]
    public MerchMotionPrefs Motion { get; set; } = new();

    [JsonPropertyName("motionPlaying")]
    public bool MotionPlaying { get; set; }

    [JsonPropertyName("motionPose")]
    public MerchMotionPose MotionPose { get; set; } = new();

    [JsonPropertyName("turntable")]
    public MerchTurntablePrefs Turntable { get; set; } = new();

    [JsonPropertyName("turntablePlaying")]
    public bool TurntablePlaying { get; set; }

    [JsonPropertyName("turntablePhase")]
    public double TurntablePhase { get; set; }

    [JsonPropertyName("compareRef")]
    public string CompareRef { get; set; } = "coin2019";

    [JsonPropertyName("compareAngle")]
    public string CompareAngle { get; set; } = "tilted";

    [JsonPropertyName("compareTiltDeg")]
    public float CompareTiltDeg { get; set; } = 60.0f;

    [JsonPropertyName("softProof")]
    public bool SoftProof { get; set; }

    [JsonPropertyName("cameraYaw")]
    public float CameraYaw { get; set; } = -0.45f;

    [JsonPropertyName("cameraPitch")]
    public float CameraPitch { get; set; } = 0.18f;

    [JsonPropertyName("zoom")]
    public float Zoom { get; set; } = 1.0f;

    [JsonPropertyName("preflight")]
    public MerchPreflightReport? Preflight { get; set; }
}

[JsonSerializable(typeof(MerchStateSnapshot))]
[JsonSerializable(typeof(List<MerchTemplatePreset>))]
[JsonSerializable(typeof(MerchTemplateCatalogMeta))]
[JsonSerializable(typeof(MerchCutPolicy))]
internal sealed partial class MerchJsonContext : JsonSerializerContext;
