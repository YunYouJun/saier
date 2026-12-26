using System.Diagnostics;
using System.Net;
using System.Net.Http;
using System.Net.Sockets;
using System.Text;
using System.Text.Json;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media.Imaging;
using SaierWin.Controls;
using SaierWin.Dialogs;
using SaierWin.Interop;
using SaierWin.Models;
using Windows.Storage.Pickers;
using Yunle.Support;

namespace SaierWin.Services;

internal sealed record SmokeTestOptions(bool Enabled, string? ReportPath, long StartTimestamp)
{
    public static SmokeTestOptions Disabled { get; } = new(false, null, 0);

    public string? CreatedTempAppDataDir { get; init; }

    public static (SmokeTestOptions Options, string[] RemainingArgs) Parse(string[] rawArgs)
    {
        bool enabled = false;
        string? reportPath = null;
        var remaining = new List<string>(rawArgs.Length);

        for (int i = 0; i < rawArgs.Length; i++)
        {
            string arg = rawArgs[i];
            if (string.Equals(arg, "--smoke-test", StringComparison.Ordinal))
            {
                enabled = true;
            }
            else if (string.Equals(arg, "--smoke-report", StringComparison.Ordinal))
            {
                if (i + 1 < rawArgs.Length)
                {
                    reportPath = rawArgs[++i];
                }
            }
            else if (arg.StartsWith("--smoke-report=", StringComparison.Ordinal))
            {
                reportPath = arg["--smoke-report=".Length..];
            }
            else
            {
                remaining.Add(arg);
            }
        }

        long startTimestamp = enabled ? Stopwatch.GetTimestamp() : 0;
        return (new SmokeTestOptions(enabled, string.IsNullOrWhiteSpace(reportPath) ? null : reportPath, startTimestamp), remaining.ToArray());
    }
}

internal sealed record SmokeFunctionalResults(
    bool PreferencesRoundtripOk,
    bool PickerChoicesOk,
    bool SupportMockOk,
    bool HttpLoopbackOk,
    string Error);

internal sealed record SmokeTestReport(
    bool Ok,
    string AppVersion,
    bool XamlLoaded,
    bool FfiHandleValid,
    bool SurfaceAttached,
    ulong RenderedFrames,
    double FirstFrameMs,
    long FirstFrameUnixMs,
    uint CanvasWidth,
    uint CanvasHeight,
    int LayerCount,
    bool LayerTemplateRealized,
    bool BrushRadiusRoundtripOk,
    bool OnboardingDialogOk,
    bool PreferencesRoundtripOk,
    bool PickerChoicesOk,
    bool SupportMockOk,
    bool HttpLoopbackOk,
    string GpuBackend,
    string GpuAdapter,
    double ElapsedMs,
    string Error);

internal static partial class SmokeTestRunner
{
    public static SmokeTestOptions EnsureIsolatedAppData(SmokeTestOptions options)
    {
        if (!options.Enabled)
        {
            return options;
        }
        Environment.SetEnvironmentVariable("SAIER_DISABLE_AUTO_UPDATE", "1");
        string? existing = Environment.GetEnvironmentVariable("SAIER_APP_DATA_DIR");
        if (!string.IsNullOrWhiteSpace(existing))
        {
            if (Directory.Exists(existing) && Directory.EnumerateFileSystemEntries(existing).Any())
            {
                throw new InvalidOperationException(
                    $"SAIER_APP_DATA_DIR must be empty or unset in --smoke-test mode: {existing}");
            }
            Directory.CreateDirectory(existing);
            return options;
        }
        string tempDir = Path.Combine(Path.GetTempPath(), $"saier-smoke-{Guid.NewGuid():N}");
        Directory.CreateDirectory(tempDir);
        Environment.SetEnvironmentVariable("SAIER_APP_DATA_DIR", tempDir);
        return options with { CreatedTempAppDataDir = tempDir };
    }

    public static void Trace(SmokeTestOptions options, string phase)
    {
        if (!options.Enabled || string.IsNullOrWhiteSpace(options.ReportPath))
        {
            return;
        }
        try
        {
            string tracePath = options.ReportPath + ".trace.log";
            File.AppendAllText(tracePath, $"{DateTimeOffset.UtcNow:O} {phase}\n");
        }
        catch
        {
            // Never fail smoke test because of optional trace breadcrumbs.
        }
    }

    public static void CleanupTempAppData(SmokeTestOptions options)
    {
        if (string.IsNullOrWhiteSpace(options.CreatedTempAppDataDir))
        {
            return;
        }
        try
        {
            Directory.Delete(options.CreatedTempAppDataDir, recursive: true);
        }
        catch
        {
            // Ignore best-effort temp cleanup failures on shutdown.
        }
    }
    private sealed partial class SmokeMockSupportHandler : HttpMessageHandler
    {
        public string? CapturedBody { get; private set; }

        protected override async Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
        {
            CapturedBody = request.Content is null
                ? ""
                : await request.Content.ReadAsStringAsync(cancellationToken).ConfigureAwait(false);
            const string body = "{\"receipt\":{\"id\":\"fb_smoke_001\",\"productId\":\"saier\",\"status\":\"open\",\"ticketId\":\"tk_smoke_001\"}}";
            return new HttpResponseMessage(HttpStatusCode.OK)
            {
                Content = new StringContent(body, Encoding.UTF8, "application/json"),
            };
        }
    }

    private static void CheckSearchAndPresetMatching()
    {
        var artwork = new RecentArtworkDto { Title = "春日 Sketch", Path = @"C:\Artwork\Drafts\01.saier" };
        if (!WelcomeHubDialog.MatchesRecentArtwork(artwork, "")
            || !WelcomeHubDialog.MatchesRecentArtwork(artwork, "春日 sKe")
            || !WelcomeHubDialog.MatchesRecentArtwork(artwork, @"DRAFTS\01")
            || WelcomeHubDialog.MatchesRecentArtwork(artwork, "missing"))
        {
            throw new InvalidOperationException("Recent artwork title or path search failed");
        }

        var preset = new CustomBrushPresetDto { Name = "草丛" };
        if (StudioIcons.ResolveCustomPresetVisual(preset) != ("foliage", "foliage"))
            throw new InvalidOperationException("Single-character brush keyword did not match");
        preset.Name = "水彩铅笔";
        if (StudioIcons.ResolveCustomPresetVisual(preset) != ("watercolor", "watercolor"))
            throw new InvalidOperationException("Brush keyword priority changed");
    }

    private static void CheckPreviewFrames()
    {
        var image = new Image();
        using var catalog = JsonDocument.Parse(StudioFfi.GetBrushMarketplaceCuratedJson());
        string package = catalog.RootElement.GetProperty("entries")[0].GetProperty("packageJson").GetString()!;
        var frame = StudioFfi.RenderBrushPackagePreviewBgra(package, 220, 56, true);
        if (!BgraImageBuffer.TryUpdatePreview(image, frame)
            || image.Source is not WriteableBitmap { PixelWidth: 220, PixelHeight: 56 } first
            || BgraImageBuffer.TryUpdatePreview(image, null)
            || !ReferenceEquals(image.Source, first)
            || !BgraImageBuffer.TryUpdatePreview(image, frame)
            || !ReferenceEquals(image.Source, first))
        {
            throw new InvalidOperationException("Missing or repeated preview frames must preserve the bitmap");
        }
        var resized = new BgraImageBuffer([0, 0, 255, 255], 1, 1);
        if (!BgraImageBuffer.TryUpdatePreview(image, resized)
            || image.Source is not WriteableBitmap { PixelWidth: 1, PixelHeight: 1 })
        {
            throw new InvalidOperationException("Preview bitmap was not resized");
        }
    }

    private static void CheckProposalReview()
    {
        var status = new RemoteHeadlessStatusDto { HasActiveProposal = true, ActiveProposalId = "proposal/alpha", Revision = 17 };
        var review = RemoteProposalReview.FromPreview(status, "17")
            ?? throw new InvalidOperationException("Matching proposal preview was not reviewable");
        using var json = JsonSerializer.SerializeToDocument(review, SaierJsonContext.Default.RemoteProposalReview);
        if (json.RootElement.GetProperty("proposal_id").GetString() != status.ActiveProposalId
            || json.RootElement.GetProperty("expected_revision").GetUInt64() != status.Revision)
        {
            throw new InvalidOperationException("Proposal request did not identify the displayed revision");
        }
        foreach (string? header in new string?[] { null, "18", "invalid" })
        {
            try
            {
                RemoteProposalReview.FromPreview(status, header);
            }
            catch (InvalidOperationException)
            {
                continue;
            }
            throw new InvalidOperationException("An unverified proposal preview was reviewable");
        }
        status.HasActiveProposal = false;
        if (RemoteProposalReview.FromPreview(status, "17") is not null)
        {
            throw new InvalidOperationException("Main branch preview was reviewable");
        }
    }

    private static void CheckPrintTemplateRoundtrip(StudioSession session)
    {
        var draft = session.GetPrintTemplatePresets()
            .FirstOrDefault(p => p.Spec.Id == "badge_58_circle")?.Spec.Clone()
            ?? throw new InvalidOperationException("Built-in badge template missing from the print catalog");
        // A non-default value distinguishes the edited command from the preset and DTO defaults.
        draft.BleedMm = 4.5f;
        session.NewDocumentTabWithTemplate(256, 256, draft.Dpi, draft.TransparentBackground,
            draft, enableSoftProof: true, title: draft.NameZh);
        session.SyncState(force: true);
        var snapshot = session.LatestSnapshot;
        if (snapshot?.PrintTemplate is not { Id: "badge_58_circle", BleedMm: 4.5f })
        {
            throw new InvalidOperationException("Edited print template did not round-trip through the native document");
        }
        session.CloseDocumentTab(snapshot.ActiveTabIndex);
    }

    public static async Task<SmokeFunctionalResults> RunFunctionalChecksAsync(string appVersion, StudioSession studioSession)
    {
        // Exercise WinUI and the native session before any background continuations.
        CheckSearchAndPresetMatching();
        CheckPreviewFrames();
        CheckProposalReview();
        CheckPrintTemplateRoundtrip(studioSession);
        var errors = new List<string>();
        bool prefsOk = false;
        bool pickerOk = false;
        bool supportMockOk = false;
        bool httpLoopbackOk = false;

        try
        {
            if (string.IsNullOrWhiteSpace(Environment.GetEnvironmentVariable("SAIER_APP_DATA_DIR")))
            {
                throw new InvalidOperationException("SAIER_APP_DATA_DIR must be isolated before running smoke preferences test");
            }
            var prefs = new WinUiPreferences
            {
                FluentColoredIcons = true,
                OverlayHollowDocks = false,
                DockedPanelHeights = new Dictionary<string, double> { ["layers"] = 312.5 },
            };
            prefs.Save();
            var loaded = WinUiPreferences.Load();
            prefsOk = loaded.FluentColoredIcons
                && !loaded.OverlayHollowDocks
                && loaded.DockedPanelHeights.TryGetValue("layers", out double h)
                && Math.Abs(h - 312.5) < 0.01;
            if (!prefsOk)
            {
                errors.Add("preferences round-trip mismatch");
            }
        }
        catch (Exception ex)
        {
            errors.Add($"preferences: {ex.Message}");
        }

        try
        {
            var picker = new FileSavePicker();
            picker.FileTypeChoices.Add("JSON 诊断包", new List<string> { ".json" });
            picker.FileTypeChoices.Add("文本诊断报告", new List<string> { ".txt" });
            pickerOk = picker.FileTypeChoices.Count == 2;
            if (!pickerOk)
            {
                errors.Add("picker FileTypeChoices count mismatch");
            }
        }
        catch (Exception ex)
        {
            errors.Add($"picker: {ex.Message}");
        }

        try
        {
            var mockHandler = new SmokeMockSupportHandler();
            var client = new SupportFeedbackClient(handlerFactory: _ => mockHandler);
            var session = new SupportFeedbackSession("guest", "smoke-csrf-token", new CookieContainer());
            var payload = new SupportFeedbackSubmission(
                ProductId: "saier",
                Category: "problem",
                Description: "Windows smoke test payload verification.",
                Contact: new SupportFeedbackContact("email", "smoke@example.invalid"),
                Context: new SupportFeedbackContext("saier-windows", string.IsNullOrWhiteSpace(appVersion) ? "0.1.0" : appVersion));
            var receipt = await client.SubmitPrivateFeedbackAsync(session, payload, "smoke-idem-key-0001").ConfigureAwait(false);
            string body = mockHandler.CapturedBody ?? "";
            supportMockOk = receipt.Id == "fb_smoke_001"
                && receipt.ProductId == "saier"
                && receipt.TicketId == "tk_smoke_001"
                && body.Contains("\"productId\":\"saier\"", StringComparison.Ordinal);
            if (!supportMockOk)
            {
                errors.Add("support mock receipt or serialized body mismatch");
            }
        }
        catch (Exception ex)
        {
            errors.Add($"support_mock: {ex.Message}");
        }

        try
        {
            httpLoopbackOk = await RunLoopbackHttpCheckAsync().ConfigureAwait(false);
            if (!httpLoopbackOk)
            {
                errors.Add("loopback HTTP response mismatch");
            }
        }
        catch (Exception ex)
        {
            errors.Add($"http_loopback: {ex.Message}");
        }

        return new SmokeFunctionalResults(prefsOk, pickerOk, supportMockOk, httpLoopbackOk, string.Join("; ", errors));
    }

    private static async Task<bool> RunLoopbackHttpCheckAsync()
    {
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        int port = ((IPEndPoint)listener.LocalEndpoint).Port;
        using var serverCts = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        Task serverTask = Task.Run(async () =>
        {
            try
            {
                using var tcp = await listener.AcceptTcpClientAsync(serverCts.Token).ConfigureAwait(false);
                using var stream = tcp.GetStream();
                byte[] reqBuf = new byte[1024];
                int total = 0;
                while (total < reqBuf.Length)
                {
                    int read = await stream.ReadAsync(reqBuf.AsMemory(total), serverCts.Token).ConfigureAwait(false);
                    if (read <= 0) break;
                    total += read;
                    if (Encoding.ASCII.GetString(reqBuf, 0, total).Contains("\r\n\r\n", StringComparison.Ordinal))
                    {
                        break;
                    }
                }
                byte[] resp = Encoding.ASCII.GetBytes(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}");
                await stream.WriteAsync(resp, serverCts.Token).ConfigureAwait(false);
                await stream.FlushAsync(serverCts.Token).ConfigureAwait(false);
            }
            catch (OperationCanceledException)
            {
                // Bounded smoke server timeout.
            }
            catch (ObjectDisposedException)
            {
                // Listener stopped during teardown.
            }
        });

        try
        {
            using var handler = new SocketsHttpHandler { UseProxy = false };
            using var http = new HttpClient(handler) { Timeout = TimeSpan.FromSeconds(5) };
            string responseBody = await http.GetStringAsync($"http://127.0.0.1:{port}/health").ConfigureAwait(false);
            return string.Equals(responseBody, "{\"ok\":true}", StringComparison.Ordinal);
        }
        finally
        {
            serverCts.Cancel();
            listener.Stop();
            try
            {
                await serverTask.ConfigureAwait(false);
            }
            catch
            {
                // Ignore server teardown exceptions after client result is already captured.
            }
        }
    }

    public static (string Backend, string Adapter) ExtractGpuDiagnostics(string diagnosticsV2Json)
    {
        if (string.IsNullOrWhiteSpace(diagnosticsV2Json))
        {
            return ("unknown", "unknown");
        }
        try
        {
            using var doc = JsonDocument.Parse(diagnosticsV2Json);
            if (doc.RootElement.ValueKind == JsonValueKind.Object
                && doc.RootElement.TryGetProperty("environment", out var envEl)
                && envEl.ValueKind == JsonValueKind.Object)
            {
                string backend = envEl.TryGetProperty("gpu_backend", out var bEl) && bEl.ValueKind == JsonValueKind.String
                    ? (bEl.GetString() ?? "unknown")
                    : "unknown";
                string adapter = envEl.TryGetProperty("gpu_adapter", out var aEl) && aEl.ValueKind == JsonValueKind.String
                    ? (aEl.GetString() ?? "unknown")
                    : "unknown";
                return (backend, adapter);
            }
        }
        catch
        {
            // Ignore malformed diagnostics JSON in smoke metadata extraction.
        }
        return ("unknown", "unknown");
    }

    public static void WriteErrorReport(string? reportPath, long startTimestamp, string error)
    {
        double elapsedMs = startTimestamp > 0 ? Stopwatch.GetElapsedTime(startTimestamp).TotalMilliseconds : 0;
        _ = WriteReport(
            reportPath,
            new SmokeTestReport(
                Ok: false,
                AppVersion: "",
                XamlLoaded: false,
                FfiHandleValid: false,
                SurfaceAttached: false,
                RenderedFrames: 0,
                FirstFrameMs: 0,
                FirstFrameUnixMs: 0,
                CanvasWidth: 0,
                CanvasHeight: 0,
                LayerCount: 0,
                LayerTemplateRealized: false,
                BrushRadiusRoundtripOk: false,
                OnboardingDialogOk: false,
                PreferencesRoundtripOk: false,
                PickerChoicesOk: false,
                SupportMockOk: false,
                HttpLoopbackOk: false,
                GpuBackend: "unknown",
                GpuAdapter: "unknown",
                ElapsedMs: elapsedMs,
                Error: error));
    }

    public static bool WriteReport(string? reportPath, SmokeTestReport report)
    {
        if (string.IsNullOrWhiteSpace(reportPath))
        {
            return true;
        }
        try
        {
            string fullPath = Path.GetFullPath(reportPath);
            string? dir = Path.GetDirectoryName(fullPath);
            if (!string.IsNullOrEmpty(dir))
            {
                Directory.CreateDirectory(dir);
            }

            using var stream = new MemoryStream();
            using (var writer = new Utf8JsonWriter(stream, new JsonWriterOptions { Indented = true }))
            {
                writer.WriteStartObject();
                writer.WriteBoolean("ok", report.Ok);
                writer.WriteString("app_version", report.AppVersion);
                writer.WriteBoolean("xaml_loaded", report.XamlLoaded);
                writer.WriteBoolean("ffi_handle_valid", report.FfiHandleValid);
                writer.WriteBoolean("surface_attached", report.SurfaceAttached);
                writer.WriteNumber("rendered_frames", report.RenderedFrames);
                writer.WriteNumber("first_frame_ms", Math.Round(report.FirstFrameMs, 2));
                writer.WriteNumber("first_frame_unix_ms", report.FirstFrameUnixMs);
                writer.WriteNumber("canvas_width", report.CanvasWidth);
                writer.WriteNumber("canvas_height", report.CanvasHeight);
                writer.WriteNumber("layer_count", report.LayerCount);
                writer.WriteBoolean("layer_template_realized", report.LayerTemplateRealized);
                writer.WriteBoolean("brush_radius_roundtrip_ok", report.BrushRadiusRoundtripOk);
                writer.WriteBoolean("onboarding_dialog_ok", report.OnboardingDialogOk);
                writer.WriteBoolean("preferences_roundtrip_ok", report.PreferencesRoundtripOk);
                writer.WriteBoolean("picker_choices_ok", report.PickerChoicesOk);
                writer.WriteBoolean("support_mock_ok", report.SupportMockOk);
                writer.WriteBoolean("http_loopback_ok", report.HttpLoopbackOk);
                writer.WriteString("gpu_backend", report.GpuBackend);
                writer.WriteString("gpu_adapter", report.GpuAdapter);
                writer.WriteNumber("elapsed_ms", Math.Round(report.ElapsedMs, 2));
                writer.WriteString("error", report.Error);
                writer.WriteEndObject();
            }
            File.WriteAllBytes(fullPath, stream.ToArray());
            return true;
        }
        catch
        {
            return false;
        }
    }
}
