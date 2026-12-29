using System.IO.Pipes;
using System.Text;
using Microsoft.UI.Xaml;
using SaierMerchWin.Services;

namespace SaierMerchWin;

public sealed partial class App : Application
{
    private const string SingleInstanceMutexName = "Local\\YunLeFun.YunMerch.SingleInstance";
    private const string OpenFilePipeName = "YunLeFun.YunMerch.OpenFilePipe";
    private const string ActivateSentinel = "__ACTIVATE__";

    private Mutex? _instanceMutex;
    private CancellationTokenSource? _pipeCts;
    private MainWindow? _window;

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
            RunSmokeTest();
            Environment.Exit(0);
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

    private static void RunSmokeTest()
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
}
