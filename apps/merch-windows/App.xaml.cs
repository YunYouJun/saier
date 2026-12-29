using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.Json;
using Microsoft.UI.Xaml;
using SaierMerchWin.Models;
using SaierMerchWin.Services;
using Windows.Graphics.Imaging;
using Windows.Storage.Streams;

namespace SaierMerchWin;

public sealed partial class App : Application
{
    private const string SingleInstanceMutexName = "Local\\YunLeFun.YunMerch.SingleInstance";
    private const string OpenFilePipeName = "YunLeFun.YunMerch.OpenFilePipe";
    private const string ActivateSentinel = "__ACTIVATE__";

    private Mutex? _instanceMutex;
    private CancellationTokenSource? _pipeCts;
    private MainWindow? _window;

    [LibraryImport("kernel32.dll", StringMarshalling = StringMarshalling.Utf16)]
    private static partial nint GetModuleHandleW(string lpModuleName);

    [LibraryImport("kernel32.dll", SetLastError = true)]
    private static unsafe partial uint GetModuleFileNameW(nint hModule, char* lpFilename, uint nSize);

    public App()
    {
        UnhandledException += (_, e) => LogCrash("UnhandledException", e.Message, e.Exception?.ToString() ?? "");
        AppDomain.CurrentDomain.UnhandledException += (_, e) =>
        {
            string message = (e.ExceptionObject as Exception)?.Message ?? "Unhandled AppDomain exception";
            LogCrash("AppDomain.UnhandledException", message, e.ExceptionObject?.ToString() ?? "");
        };
        InitializeComponent();
    }

    private static void LogCrash(string source, string message, string detail)
    {
        try
        {
            string logDir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "SaierMerch");
            Directory.CreateDirectory(logDir);
            File.AppendAllText(
                Path.Combine(logDir, "crash.log"),
                $"[{DateTimeOffset.Now:O}] {source}: {message}\n{detail}\n\n");
        }
        catch
        {
        }
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        var cmdArgs = Environment.GetCommandLineArgs();
        if (cmdArgs.Contains("--smoke-test", StringComparer.OrdinalIgnoreCase))
        {
            string? smokeReportPath = ParseSmokeReportPath(cmdArgs);
            _ = RunSmokeTestAsync(smokeReportPath);
            return;
        }

        string? initialFilePath = cmdArgs
            .Skip(1)
            .FirstOrDefault(a => !string.IsNullOrWhiteSpace(a) && !a.StartsWith('-'));
        if (!string.IsNullOrWhiteSpace(initialFilePath))
        {
            try
            {
                initialFilePath = Path.GetFullPath(initialFilePath);
            }
            catch
            {
                initialFilePath = null;
            }
        }

        try
        {
            _instanceMutex = new Mutex(initiallyOwned: true, SingleInstanceMutexName, out bool isPrimary);
            if (!isPrimary)
            {
                if (ForwardToPrimaryInstance(initialFilePath))
                {
                    Environment.Exit(0);
                    return;
                }
            }
        }
        catch
        {
            // Continue standalone if mutex creation fails in a restricted sandbox.
        }

        _window = new MainWindow(initialFilePath);
        _window.Activate();

        _pipeCts = new CancellationTokenSource();
        _ = ListenForExternalLaunchesAsync(_pipeCts.Token);
    }

    internal void ShutdownSingleInstance()
    {
        try
        {
            _pipeCts?.Cancel();
            _pipeCts?.Dispose();
            _pipeCts = null;
        }
        catch
        {
        }

        try
        {
            _instanceMutex?.ReleaseMutex();
        }
        catch
        {
        }
        finally
        {
            _instanceMutex?.Dispose();
            _instanceMutex = null;
        }
    }

    private static bool ForwardToPrimaryInstance(string? filePath)
    {
        for (int attempt = 0; attempt < 3; attempt++)
        {
            try
            {
                using var client = new NamedPipeClientStream(".", OpenFilePipeName, PipeDirection.Out);
                client.Connect(500);
                using var writer = new StreamWriter(client, new UTF8Encoding(false), leaveOpen: false);
                writer.WriteLine(string.IsNullOrWhiteSpace(filePath) ? ActivateSentinel : filePath);
                writer.Flush();
                return true;
            }
            catch (TimeoutException)
            {
                // Primary instance may still be initializing its pipe listener during cold start.
            }
            catch (IOException)
            {
                Thread.Sleep(150);
            }
            catch
            {
                return false;
            }
        }
        return false;
    }

    private async Task ListenForExternalLaunchesAsync(CancellationToken ct)
    {
        while (!ct.IsCancellationRequested)
        {
            try
            {
                await using var server = new NamedPipeServerStream(
                    OpenFilePipeName,
                    PipeDirection.In,
                    maxNumberOfServerInstances: 4,
                    PipeTransmissionMode.Byte,
                    PipeOptions.Asynchronous);
                await server.WaitForConnectionAsync(ct).ConfigureAwait(false);

                using var reader = new StreamReader(server, Encoding.UTF8);
                string? line = await reader.ReadLineAsync(ct).ConfigureAwait(false);
                var window = _window;
                if (window is null)
                {
                    continue;
                }

                window.DispatcherQueue.TryEnqueue(() =>
                {
                    window.BringToForeground();
                    if (!string.IsNullOrWhiteSpace(line) &&
                        !string.Equals(line, ActivateSentinel, StringComparison.Ordinal))
                    {
                        _ = window.OpenExternalFileAsync(line);
                    }
                });
            }
            catch (OperationCanceledException)
            {
                break;
            }
            catch
            {
                try
                {
                    await Task.Delay(120, ct).ConfigureAwait(false);
                }
                catch (OperationCanceledException)
                {
                    break;
                }
            }
        }
    }

    private static string? ParseSmokeReportPath(string[] cmdArgs)
    {
        for (int i = 0; i < cmdArgs.Length; i++)
        {
            string arg = cmdArgs[i];
            if (string.Equals(arg, "--smoke-report", StringComparison.OrdinalIgnoreCase) && i + 1 < cmdArgs.Length)
            {
                return cmdArgs[i + 1];
            }
            if (arg.StartsWith("--smoke-report=", StringComparison.OrdinalIgnoreCase))
            {
                return arg["--smoke-report=".Length..];
            }
        }
        return null;
    }

    private static unsafe string? TryGetLoadedModulePath(string moduleName)
    {
        nint hMod = GetModuleHandleW(moduleName);
        if (hMod == 0)
        {
            return null;
        }
        char[] buf = new char[1024];
        fixed (char* pBuf = buf)
        {
            uint len = GetModuleFileNameW(hMod, pBuf, (uint)buf.Length);
            if (len == 0 || len >= buf.Length)
            {
                return null;
            }
            return new string(buf, 0, (int)len);
        }
    }

    private static byte[] MakeGradientArtwork(uint w, uint h)
    {
        var art = new byte[checked((int)(w * h * 4))];
        for (uint y = 0; y < h; y++)
        {
            float fy = y / (float)Math.Max(1u, h - 1);
            for (uint x = 0; x < w; x++)
            {
                float fx = x / (float)Math.Max(1u, w - 1);
                float dx = fx - 0.5f;
                float dy = fy - 0.48f;
                float r = Math.Clamp(108f * (1f - fy) + 245f * fy, 0f, 255f);
                float g = Math.Clamp(176f * (1f - fy) + 184f * fy, 0f, 255f);
                float b = Math.Clamp(242f * (1f - fy) + 214f * fy, 0f, 255f);
                float star = ((MathF.Abs(dx) < 0.03f && MathF.Abs(dy) < 0.14f) ||
                              (MathF.Abs(dy) < 0.03f && MathF.Abs(dx) < 0.14f))
                    ? 0.75f
                    : 0f;
                int off = (int)((y * w + x) * 4);
                art[off] = (byte)(r * (1f - star) + 255f * star);
                art[off + 1] = (byte)(g * (1f - star) + 248f * star);
                art[off + 2] = (byte)(b * (1f - star) + 220f * star);
                art[off + 3] = 255;
            }
        }
        return art;
    }

    private static (byte Min, byte Max) ComputeLumaRange(byte[] rgba)
    {
        byte lo = 255;
        byte hi = 0;
        for (int i = 0; i + 3 < rgba.Length; i += 4)
        {
            byte l = (byte)((rgba[i] * 54 + rgba[i + 1] * 183 + rgba[i + 2] * 19) >> 8);
            if (l < lo) lo = l;
            if (l > hi) hi = l;
        }
        return (lo, hi);
    }

    private static int CountDifferingChannels(byte[] a, byte[] b)
    {
        int n = Math.Min(a.Length, b.Length);
        int diff = 0;
        for (int i = 0; i < n; i++)
        {
            if (Math.Abs(a[i] - b[i]) > 8)
            {
                diff++;
            }
        }
        return diff;
    }

    private static void WriteSmokeReport(
        string? reportPath,
        bool ok,
        string? compilerPath,
        bool compilerAppLocal,
        int[] flatCenterRgb,
        bool peelContrastOk,
        bool motionFramesDistinct,
        bool surfaceAttached,
        ulong presentedFrames,
        string error)
    {
        if (string.IsNullOrWhiteSpace(reportPath))
        {
            return;
        }
        try
        {
            string? dir = Path.GetDirectoryName(Path.GetFullPath(reportPath));
            if (!string.IsNullOrEmpty(dir))
            {
                Directory.CreateDirectory(dir);
            }
            using var ms = new MemoryStream();
            using (var writer = new Utf8JsonWriter(ms))
            {
                writer.WriteStartObject();
                writer.WriteBoolean("ok", ok);
                writer.WriteString("compilerPath", compilerPath ?? "");
                writer.WriteBoolean("compilerAppLocal", compilerAppLocal);
                writer.WriteStartArray("flatCenterRgb");
                foreach (int ch in flatCenterRgb)
                {
                    writer.WriteNumberValue(ch);
                }
                writer.WriteEndArray();
                writer.WriteBoolean("peelContrastOk", peelContrastOk);
                writer.WriteBoolean("motionFramesDistinct", motionFramesDistinct);
                writer.WriteBoolean("surfaceAttached", surfaceAttached);
                writer.WriteNumber("presentedFrames", presentedFrames);
                writer.WriteString("error", error);
                writer.WriteEndObject();
            }
            File.WriteAllBytes(reportPath, ms.ToArray());
        }
        catch (Exception ex)
        {
            LogCrash("WriteSmokeReport", ex.Message, ex.ToString());
        }
    }

    private static void RunCpuSmokeChecks()
    {
        using var session = new MerchSession();
        if (session.Templates.Count != 28)
        {
            throw new InvalidOperationException($"Expected 28 templates, got {session.Templates.Count}");
        }
        if (session.Templates[0].Spec.Id != "badge_58_circle")
        {
            throw new InvalidOperationException($"Expected first template badge_58_circle, got {session.Templates[0].Spec.Id}");
        }
        if (session.Templates.Any(t => t.Catalog is null))
        {
            throw new InvalidOperationException("One or more templates missing catalog metadata");
        }
        session.SelectTemplate("acrylic_keychain_6cm");
        session.UpdateDpi(72);
        string svg = session.ExportGuideSvg();
        if (!svg.Contains("data-role=\"punch\"", StringComparison.Ordinal))
        {
            throw new InvalidOperationException("Guide SVG missing punch hole path");
        }
        byte[]? png = session.ExportSheetPng("print");
        if (png is null || png.Length < 8)
        {
            throw new InvalidOperationException("PNG export returned empty output");
        }
        byte[]? archive = session.SaveProjectBytes();
        if (archive is null || archive.Length < 22)
        {
            throw new InvalidOperationException("Project save returned empty output");
        }
        using var restored = new MerchSession();
        if (!restored.LoadProjectBytes(archive))
        {
            throw new InvalidOperationException("Project reload failed");
        }
    }

    private async Task RunSmokeTestAsync(string? reportPath)
    {
        bool ok = false;
        string? compilerPath = null;
        bool compilerAppLocal = false;
        int[] flatCenterRgb = [0, 0, 0];
        bool flatMidgrayOk = false;
        bool peelContrastOk = false;
        bool motionFramesDistinct = false;
        bool surfaceAttached = false;
        ulong presentedFrames = 0;
        var errors = new List<string>();

        try
        {
            RunCpuSmokeChecks();

            using (var gpuSession = new MerchSession())
            {
                // 1. Flat midgray check (catches FXC background-only corruption and double-gamma regressions).
                gpuSession.SelectTemplate("paper_postcard");
                gpuSession.UpdateSpecBool("visible", false);
                gpuSession.UpdateSpecBool("show_trim_mask", false);
                var gray = new byte[64 * 64 * 4];
                for (int i = 0; i < gray.Length; i += 4)
                {
                    gray[i] = 128;
                    gray[i + 1] = 128;
                    gray[i + 2] = 128;
                    gray[i + 3] = 255;
                }
                if (!gpuSession.SetArtworkRgba(gray, 64, 64, "smoke-gray.png"))
                {
                    throw new InvalidOperationException("Failed to upload midgray smoke artwork");
                }
                byte[]? flatPng = gpuSession.ExportStagePng("flat", 200, 200);
                if (flatPng is null || flatPng.Length < 8)
                {
                    errors.Add("flat stage PNG export returned null/empty");
                }
                else
                {
                    using var stream = new InMemoryRandomAccessStream();
                    using (var writer = new DataWriter(stream.GetOutputStreamAt(0)))
                    {
                        writer.WriteBytes(flatPng);
                        _ = await writer.StoreAsync();
                        _ = await writer.FlushAsync();
                        _ = writer.DetachStream();
                    }
                    stream.Seek(0);
                    var decoder = await BitmapDecoder.CreateAsync(stream);
                    var pixelData = await decoder.GetPixelDataAsync(
                        BitmapPixelFormat.Rgba8,
                        BitmapAlphaMode.Straight,
                        new BitmapTransform(),
                        ExifOrientationMode.IgnoreExifOrientation,
                        ColorManagementMode.DoNotColorManage);
                    byte[] rgba = pixelData.DetachPixelData();
                    int center = ((int)(decoder.PixelHeight / 2) * (int)decoder.PixelWidth + (int)(decoder.PixelWidth / 2)) * 4;
                    if (center + 2 < rgba.Length)
                    {
                        flatCenterRgb = [rgba[center], rgba[center + 1], rgba[center + 2]];
                        flatMidgrayOk = flatCenterRgb.All(ch => ch >= 125 && ch <= 131);
                        if (!flatMidgrayOk)
                        {
                            errors.Add($"flat midgray out of range 125..=131: [{string.Join(",", flatCenterRgb)}]");
                        }
                    }
                    else
                    {
                        errors.Add("flat decoded image buffer too small");
                    }
                }

                // 2. Motion checks across peel, open, and shaker pipelines.
                gpuSession.SelectTemplate("badge_58_circle");
                byte[] gradArt = MakeGradientArtwork(128, 128);
                if (!gpuSession.SetArtworkRgba(gradArt, 128, 128, "smoke-grad.png"))
                {
                    errors.Add("Failed to upload gradient smoke artwork");
                }
                else
                {
                    bool allDistinct = true;
                    const uint mw = 320;
                    const uint mh = 240;
                    const int expectedLen = (int)(mw * mh * 4);
                    foreach (string action in new[] { "peel", "open", "shaker" })
                    {
                        gpuSession.SetMotion(new MerchMotionPrefs
                        {
                            Action = action,
                            Cutout = true,
                            VideoShape = "square",
                        });
                        byte[]? f0 = gpuSession.RenderMotionFrameRgba(0.0, mw, mh);
                        byte[]? f1 = gpuSession.RenderMotionFrameRgba(1.5, mw, mh);
                        if (f0 is null || f1 is null || f0.Length != expectedLen || f1.Length != expectedLen)
                        {
                            allDistinct = false;
                            errors.Add($"motion '{action}' render returned invalid buffer");
                            continue;
                        }
                        var (lo0, hi0) = ComputeLumaRange(f0);
                        var (lo1, hi1) = ComputeLumaRange(f1);
                        bool contrastOk = (hi0 - lo0 > 60) && (hi1 - lo1 > 60);
                        if (action == "peel")
                        {
                            peelContrastOk = contrastOk;
                        }
                        if (!contrastOk)
                        {
                            allDistinct = false;
                            errors.Add($"motion '{action}' lacks contrast ({lo0}..{hi0}, {lo1}..{hi1})");
                        }
                        int diff = CountDifferingChannels(f0, f1);
                        if (diff <= 400)
                        {
                            allDistinct = false;
                            errors.Add($"motion '{action}' frames barely differ ({diff} channels)");
                        }
                    }
                    motionFramesDistinct = allDistinct;
                }

                // 3. Verify dxcompiler.dll was loaded from the app-local directory while the renderer is alive.
                compilerPath = TryGetLoadedModulePath("dxcompiler.dll");
                string expectedDxc = Path.GetFullPath(Path.Combine(AppContext.BaseDirectory, "dxcompiler.dll"));
                if (!string.IsNullOrWhiteSpace(compilerPath))
                {
                    compilerAppLocal = string.Equals(
                        Path.GetFullPath(compilerPath),
                        expectedDxc,
                        StringComparison.OrdinalIgnoreCase);
                }
                if (!compilerAppLocal)
                {
                    errors.Add($"dxcompiler.dll not loaded from app-local directory (loaded='{compilerPath ?? "<none>"}', expected='{expectedDxc}')");
                }
            }

            // 4. Real WinUI SwapChainPanel presentation check.
            _window = new MainWindow();
            _window.Activate();
            var deadline = DateTime.UtcNow.AddSeconds(20);
            while (DateTime.UtcNow < deadline)
            {
                (surfaceAttached, presentedFrames) = _window.EnsureSmokeSurfaceAndPresent();
                if (surfaceAttached && presentedFrames >= 1)
                {
                    break;
                }
                if (!compilerAppLocal)
                {
                    break;
                }
                await Task.Delay(50);
            }
            if (!surfaceAttached || presentedFrames < 1)
            {
                errors.Add($"SwapChainPanel did not present a frame (attached={surfaceAttached}, presentedFrames={presentedFrames})");
            }

            ok = compilerAppLocal
                && flatMidgrayOk
                && peelContrastOk
                && motionFramesDistinct
                && surfaceAttached
                && presentedFrames >= 1
                && errors.Count == 0;
        }
        catch (Exception ex)
        {
            ok = false;
            errors.Add(ex.ToString());
            LogCrash("RunSmokeTestAsync", ex.Message, ex.ToString());
        }

        WriteSmokeReport(
            reportPath,
            ok,
            compilerPath,
            compilerAppLocal,
            flatCenterRgb,
            peelContrastOk,
            motionFramesDistinct,
            surfaceAttached,
            presentedFrames,
            string.Join(" | ", errors));

        try
        {
            _window?.Close();
        }
        catch
        {
        }
        Environment.Exit(ok ? 0 : 1);
    }
}
