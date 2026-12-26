using System.Net.Http.Headers;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;
using SaierWin.Models;

namespace SaierWin.Services;

internal sealed class CloudSnapshotExportDto
{
    [JsonPropertyName("ok")]
    public bool Ok { get; set; }

    [JsonPropertyName("error")]
    public string? Error { get; set; }

    [JsonPropertyName("staging_dir")]
    public string StagingDir { get; set; } = "";

    [JsonPropertyName("staging_path")]
    public string StagingPath { get; set; } = "";

    [JsonPropertyName("suggested_title")]
    public string SuggestedTitle { get; set; } = "";

    [JsonPropertyName("size_bytes")]
    public ulong SizeBytes { get; set; }
}

internal sealed class RemoteHeadlessStatusDto
{
    [JsonPropertyName("ok")]
    public bool Ok { get; set; }

    [JsonPropertyName("protocol")]
    public string Protocol { get; set; } = "";

    [JsonPropertyName("version")]
    public string Version { get; set; } = "";

    [JsonPropertyName("os")]
    public string Os { get; set; } = "";

    [JsonPropertyName("arch")]
    public string Arch { get; set; } = "";

    [JsonPropertyName("gpu_backend")]
    public string GpuBackend { get; set; } = "";

    [JsonPropertyName("gpu_adapter")]
    public string GpuAdapter { get; set; } = "";

    [JsonPropertyName("revision")]
    public ulong Revision { get; set; }

    [JsonPropertyName("canvas_width")]
    public uint CanvasWidth { get; set; }

    [JsonPropertyName("canvas_height")]
    public uint CanvasHeight { get; set; }

    [JsonPropertyName("layer_count")]
    public int LayerCount { get; set; }

    [JsonPropertyName("has_active_proposal")]
    public bool HasActiveProposal { get; set; }

    [JsonPropertyName("active_proposal_id")]
    public string? ActiveProposalId { get; set; }

    [JsonPropertyName("trajectory_stroke_count")]
    public int TrajectoryStrokeCount { get; set; }
}

internal sealed record RemoteProposalReview(
    [property: JsonPropertyName("proposal_id")] string ProposalId,
    [property: JsonPropertyName("expected_revision")] ulong ExpectedRevision)
{
    public static RemoteProposalReview? FromPreview(RemoteHeadlessStatusDto status, string? revisionHeader)
    {
        if (!ulong.TryParse(revisionHeader, out var revision) || revision != status.Revision)
        {
            throw new InvalidOperationException("远端预览版本已变化或不可用，请刷新后重试。");
        }
        if (!status.HasActiveProposal) return null;
        if (string.IsNullOrWhiteSpace(status.ActiveProposalId))
        {
            throw new InvalidOperationException("远端未提供提案 ID，请刷新后重试。");
        }
        return new RemoteProposalReview(status.ActiveProposalId, revision);
    }
}

internal sealed class RemoteHeadlessErrorDto
{
    [JsonPropertyName("error")]
    public string? Error { get; set; }
}

/// <summary>
/// AOT/Trimming-safe HTTP/1.1 client for connecting WinUI 3 to a Linux headless
/// <c>saier-studio serve</c> worker node while keeping painting local on DX12.
/// </summary>
internal static class RemoteHeadlessClient
{
    private static readonly HttpClient SharedHttp = new()
    {
        Timeout = TimeSpan.FromSeconds(20),
    };

    private static string NormalizeBaseUrl(string raw)
    {
        string trimmed = raw.Trim().TrimEnd('/');
        if (!Uri.TryCreate(trimmed, UriKind.Absolute, out Uri? uri)
            || (uri.Scheme != Uri.UriSchemeHttp && uri.Scheme != Uri.UriSchemeHttps))
        {
            throw new InvalidOperationException("节点地址须以 http:// 或 https:// 开头");
        }
        return trimmed;
    }

    private static HttpRequestMessage CreateRequest(HttpMethod method, string baseUrl, string path, string? token)
    {
        var req = new HttpRequestMessage(method, NormalizeBaseUrl(baseUrl) + path)
        {
            Version = new Version(1, 1),
            VersionPolicy = HttpVersionPolicy.RequestVersionOrLower,
        };
        if (!string.IsNullOrWhiteSpace(token))
        {
            req.Headers.Authorization = new AuthenticationHeaderValue("Bearer", token.Trim());
        }
        return req;
    }

    private static async Task EnsureSuccessAsync(HttpResponseMessage resp, CancellationToken ct)
    {
        if (resp.IsSuccessStatusCode) return;
        string body = await resp.Content.ReadAsStringAsync(ct);
        try
        {
            var err = JsonSerializer.Deserialize(body, SaierJsonContext.Default.RemoteHeadlessErrorDto);
            if (!string.IsNullOrWhiteSpace(err?.Error))
            {
                throw new InvalidOperationException(err.Error);
            }
        }
        catch (JsonException)
        {
            // Fall through to status code message.
        }
        throw new InvalidOperationException($"HTTP {(int)resp.StatusCode} {resp.ReasonPhrase}");
    }

    public static async Task<RemoteHeadlessStatusDto> GetStatusAsync(
        string baseUrl,
        string? token,
        CancellationToken ct = default)
    {
        using var req = CreateRequest(HttpMethod.Get, baseUrl, "/v1/status", token);
        using var resp = await SharedHttp.SendAsync(req, ct);
        await EnsureSuccessAsync(resp, ct);
        string json = await resp.Content.ReadAsStringAsync(ct);
        return JsonSerializer.Deserialize(json, SaierJsonContext.Default.RemoteHeadlessStatusDto)
            ?? throw new InvalidOperationException("远端返回了空状态响应");
    }

    public static async Task<(byte[] Png, RemoteProposalReview? Review)> GetPreviewPngAsync(
        string baseUrl,
        string? token,
        RemoteHeadlessStatusDto status,
        CancellationToken ct = default)
    {
        string branch = status.HasActiveProposal ? "proposal" : "main";
        using var req = CreateRequest(HttpMethod.Get, baseUrl, $"/v1/preview?max_dim=512&branch={branch}", token);
        using var resp = await SharedHttp.SendAsync(req, ct);
        await EnsureSuccessAsync(resp, ct);
        string? revision = resp.Headers.TryGetValues("X-Saier-Revision", out var values) ? values.SingleOrDefault() : null;
        var review = RemoteProposalReview.FromPreview(status, revision);
        return (await resp.Content.ReadAsByteArrayAsync(ct), review);
    }

    public static async Task<byte[]> DownloadProjectAsync(
        string baseUrl,
        string? token,
        CancellationToken ct = default)
    {
        using var req = CreateRequest(HttpMethod.Get, baseUrl, "/v1/project", token);
        using var resp = await SharedHttp.SendAsync(req, ct);
        await EnsureSuccessAsync(resp, ct);
        return await resp.Content.ReadAsByteArrayAsync(ct);
    }

    public static async Task UploadProjectAsync(
        string baseUrl,
        string? token,
        byte[] projectBytes,
        CancellationToken ct = default)
    {
        using var req = CreateRequest(HttpMethod.Post, baseUrl, "/v1/project", token);
        req.Content = new ByteArrayContent(projectBytes);
        req.Content.Headers.ContentType = new MediaTypeHeaderValue("application/octet-stream");
        using var resp = await SharedHttp.SendAsync(req, ct);
        await EnsureSuccessAsync(resp, ct);
    }

    public static async Task ReviewProposalAsync(
        string baseUrl,
        string? token,
        RemoteProposalReview review,
        bool accept,
        CancellationToken ct = default)
    {
        string path = accept ? "/v1/proposal/accept" : "/v1/proposal/discard";
        using var req = CreateRequest(HttpMethod.Post, baseUrl, path, token);
        string json = JsonSerializer.Serialize(review, SaierJsonContext.Default.RemoteProposalReview);
        req.Content = new StringContent(json, Encoding.UTF8, "application/json");
        using var resp = await SharedHttp.SendAsync(req, ct);
        await EnsureSuccessAsync(resp, ct);
    }
}
