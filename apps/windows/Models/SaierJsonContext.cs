using System.Text.Json.Serialization;
using SaierWin.Services;

namespace SaierWin.Models;

[JsonSourceGenerationOptions(WriteIndented = false)]
[JsonSerializable(typeof(StudioSnapshot))]
[JsonSerializable(typeof(SelectionOverlayDto))]
[JsonSerializable(typeof(List<PrintTemplatePresetDto>), TypeInfoPropertyName = "PrintTemplatePresets")]
[JsonSerializable(typeof(PrintTemplateSpecDto))]
[JsonSerializable(typeof(WinUiPreferences))]
[JsonSerializable(typeof(CloudSnapshotExportDto))]
[JsonSerializable(typeof(RemoteHeadlessStatusDto))]
[JsonSerializable(typeof(RemoteProposalReview))]
[JsonSerializable(typeof(RemoteHeadlessErrorDto))]
internal sealed partial class SaierJsonContext : JsonSerializerContext;

[JsonSourceGenerationOptions(WriteIndented = true)]
[JsonSerializable(typeof(WinUiPreferences))]
internal sealed partial class SaierIndentedJsonContext : JsonSerializerContext;
