using System.Net;
using System.Net.Http.Headers;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace SaierWin.Services;

internal sealed record SupportFeedbackSession(string Kind, string CsrfToken, CookieContainer Cookies);

internal sealed record SupportFeedbackContact(
    [property: JsonPropertyName("channel")] string Channel,
    [property: JsonPropertyName("value")] string Value);

internal sealed record SupportFeedbackContext(
    [property: JsonPropertyName("source")] string Source,
    [property: JsonPropertyName("version")] string Version);

internal sealed record SupportFeedbackRequest(
    [property: JsonPropertyName("productId")] string ProductId,
    [property: JsonPropertyName("category")] string Category,
    [property: JsonPropertyName("description")] string Description,
    [property: JsonPropertyName("contact")]
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    SupportFeedbackContact? Contact,
    [property: JsonPropertyName("context")] SupportFeedbackContext Context);

internal sealed record SupportFeedbackReceipt(
    [property: JsonPropertyName("id")] string Id,
    [property: JsonPropertyName("productId")] string ProductId,
    [property: JsonPropertyName("status")] string Status,
    [property: JsonPropertyName("createdAt")] string CreatedAt,
    [property: JsonPropertyName("ticketId")] string? TicketId,
    [property: JsonPropertyName("ticketUrl")] string? TicketUrl);

internal sealed class SupportFeedbackException(string message, int statusCode = 0, string? code = null) : Exception(message)
{
    public int StatusCode { get; } = statusCode;
    public string? Code { get; } = code;
}

/// <summary>
/// Direct HTTPS client for YunLeFun Support private feedback tickets and schema v2 diagnostics.
/// Uses an ephemeral cookie container, rejects redirects, and never logs ticket URLs or contents.
/// </summary>
internal static class SupportFeedbackClient
{
    public const string SupportOrigin = "https://support.yunle.fun";
    public const string ProductId = "saier";
    public const string Source = "saier-windows";
    private const string GuestCookieName = "__Host-ylf-support-guest";
    private static readonly Uri BaseUri = new(SupportOrigin);

    public static string BuildWebSupportUrl(string? version = null, string? errorCode = null)
    {
        var sb = new StringBuilder($"{SupportOrigin}/contact?v=1&product={ProductId}&type=ticket&source={Source}");
        if (!string.IsNullOrWhiteSpace(version))
        {
            sb.Append("&appVersion=").Append(Uri.EscapeDataString(version.Trim().TrimStart('v')));
        }
        if (!string.IsNullOrWhiteSpace(errorCode))
        {
            sb.Append("&errorCode=").Append(Uri.EscapeDataString(errorCode.Trim()));
        }
        return sb.ToString();
    }

    public static bool IsSafeTicketUrl(string? url)
    {
        if (string.IsNullOrWhiteSpace(url) || url.Length > 8192) return false;
        if (!Uri.TryCreate(url, UriKind.Absolute, out var uri)) return false;
        return uri.Scheme == Uri.UriSchemeHttps
            && string.Equals(uri.Host, BaseUri.Host, StringComparison.OrdinalIgnoreCase)
            && uri.AbsolutePath.StartsWith("/tickets/", StringComparison.Ordinal)
            && string.IsNullOrEmpty(uri.UserInfo)
            && string.IsNullOrEmpty(uri.Query);
    }

    public static async Task<SupportFeedbackSession> ConnectGuestAsync(CancellationToken ct = default)
    {
        var cookies = new CookieContainer();
        using var client = CreateClient(cookies);
        using var req = CreateJsonPost("/api/v1/feedback/guest", "{}", csrfToken: null, idempotencyKey: null);
        using var res = await client.SendAsync(req, ct).ConfigureAwait(false);
        string body = await res.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
        if (!res.IsSuccessStatusCode)
        {
            throw CreateHttpError(res.StatusCode, body, "无法连接云乐坊支持中心，请稍后重试。");
        }

        using var doc = JsonDocument.Parse(body);
        string kind = doc.RootElement.TryGetProperty("kind", out var k) ? k.GetString() ?? "" : "";
        string csrf = doc.RootElement.TryGetProperty("csrfToken", out var c) ? c.GetString() ?? "" : "";
        var cookieList = cookies.GetCookies(BaseUri);
        if (kind != "guest" || string.IsNullOrWhiteSpace(csrf) || cookieList[GuestCookieName] is null)
        {
            throw new SupportFeedbackException("支持中心会话初始化异常，请稍后重试或改用网页提交。", (int)res.StatusCode);
        }
        return new SupportFeedbackSession(kind, csrf, cookies);
    }

    public static async Task<SupportFeedbackReceipt> SubmitPrivateFeedbackAsync(
        SupportFeedbackSession session,
        SupportFeedbackRequest payload,
        string idempotencyKey,
        CancellationToken ct = default)
    {
        string json = JsonSerializer.Serialize(payload);
        using var client = CreateClient(session.Cookies);
        using var req = CreateJsonPost("/api/v1/private-feedback", json, session.CsrfToken, idempotencyKey);
        using var res = await client.SendAsync(req, ct).ConfigureAwait(false);
        string body = await res.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
        if (!res.IsSuccessStatusCode)
        {
            throw CreateHttpError(res.StatusCode, body, "反馈提交失败，请重试或改用网页提交。");
        }

        using var doc = JsonDocument.Parse(body);
        if (!doc.RootElement.TryGetProperty("receipt", out var receiptEl))
        {
            throw new SupportFeedbackException("提交结果未确认，请保留当前内容后重试。", (int)res.StatusCode);
        }
        var receipt = receiptEl.Deserialize<SupportFeedbackReceipt>();
        if (receipt is null || string.IsNullOrWhiteSpace(receipt.Id) || receipt.ProductId != payload.ProductId)
        {
            throw new SupportFeedbackException("提交回执格式异常，请稍后重试。", (int)res.StatusCode);
        }
        return receipt;
    }

    public static async Task AttachDiagnosticsAsync(
        SupportFeedbackSession session,
        string ticketId,
        string diagnosticsJson,
        CancellationToken ct = default)
    {
        if (string.IsNullOrWhiteSpace(ticketId))
        {
            throw new SupportFeedbackException("缺少工单编号，无法上传诊断日志。");
        }
        using var client = CreateClient(session.Cookies);
        string path = $"/api/v1/tickets/{Uri.EscapeDataString(ticketId)}/diagnostics";
        using var req = CreateJsonPost(path, diagnosticsJson, session.CsrfToken, idempotencyKey: null);
        using var res = await client.SendAsync(req, ct).ConfigureAwait(false);
        string body = await res.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
        if (!res.IsSuccessStatusCode)
        {
            throw CreateHttpError(res.StatusCode, body, "诊断日志上传失败，工单已创建，可重试上传。");
        }
    }

    private static HttpClient CreateClient(CookieContainer cookies)
    {
        var handler = new HttpClientHandler
        {
            AllowAutoRedirect = false,
            UseCookies = true,
            CookieContainer = cookies,
        };
        return new HttpClient(handler)
        {
            BaseAddress = BaseUri,
            Timeout = TimeSpan.FromSeconds(20),
        };
    }

    private static HttpRequestMessage CreateJsonPost(string relativePath, string json, string? csrfToken, string? idempotencyKey)
    {
        var req = new HttpRequestMessage(HttpMethod.Post, relativePath)
        {
            Content = new StringContent(json, Encoding.UTF8, "application/json"),
        };
        req.Headers.Accept.Add(new MediaTypeWithQualityHeaderValue("application/json"));
        req.Headers.TryAddWithoutValidation("Origin", SupportOrigin);
        if (!string.IsNullOrWhiteSpace(csrfToken))
        {
            req.Headers.TryAddWithoutValidation("x-csrf-token", csrfToken);
        }
        if (!string.IsNullOrWhiteSpace(idempotencyKey))
        {
            req.Headers.TryAddWithoutValidation("idempotency-key", idempotencyKey);
        }
        return req;
    }

    private static SupportFeedbackException CreateHttpError(HttpStatusCode status, string body, string fallback)
    {
        string? code = null;
        try
        {
            using var doc = JsonDocument.Parse(body);
            if (doc.RootElement.TryGetProperty("code", out var c)) code = c.GetString();
        }
        catch
        {
            // Ignore non-JSON error responses.
        }

        string msg = status switch
        {
            HttpStatusCode.TooManyRequests => "操作过于频繁，请稍后再试。",
            HttpStatusCode.Unauthorized or HttpStatusCode.Forbidden => "支持中心会话校验失败，请重新打开反馈窗口。",
            HttpStatusCode.BadRequest => "请检查描述内容（5–4000 字）和联系方式格式。",
            _ => fallback,
        };
        return new SupportFeedbackException(msg, (int)status, code);
    }
}
