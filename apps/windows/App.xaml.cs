using System.IO;
using System.IO.Pipes;
using System.Text;
using Microsoft.UI.Xaml;
using SaierWin.Interop;
using SaierWin.Services;

namespace SaierWin;

public partial class App : Application
{
    private const string SingleInstanceMutexName = "Local\\YunLeFun.SaierWin.SingleInstance";
    private const string OpenFilePipeName = "YunLeFun.SaierWin.OpenFilePipe";
    private const string ActivateSentinel = "__ACTIVATE__";

    private readonly SmokeTestOptions _smokeOptions;
    private readonly string[] _remainingArgs;
    private Mutex? _instanceMutex;
    private CancellationTokenSource? _pipeCts;
    private MainWindow? _window;

    public App()
    {
        (_smokeOptions, _remainingArgs) = SmokeTestOptions.Parse(Environment.GetCommandLineArgs().Skip(1).ToArray());
        try
        {
            _smokeOptions = SmokeTestRunner.EnsureIsolatedAppData(_smokeOptions);
        }
        catch (Exception ex)
        {
            SmokeTestRunner.WriteErrorReport(_smokeOptions.ReportPath, _smokeOptions.StartTimestamp, ex.Message);
            Environment.Exit(1);
        }
        UnhandledException += OnUnhandledException;
        AppDomain.CurrentDomain.UnhandledException += OnAppDomainUnhandledException;
        try
        {
            StudioFfi.saier_studio_install_panic_hook();
        }
        catch
        {
            // Ignore FFI panic hook failures before XAML initialization completes.
        }
        InitializeComponent();
    }

    private void OnUnhandledException(object sender, Microsoft.UI.Xaml.UnhandledExceptionEventArgs e)
    {
        string message = e.Message ?? "Unhandled exception";
        string detail = e.Exception?.ToString() ?? "";
        RecordCrash("winui.unhandled", message, detail);
        if (_smokeOptions.Enabled)
        {
            SmokeTestRunner.WriteErrorReport(_smokeOptions.ReportPath, _smokeOptions.StartTimestamp, $"winui.unhandled: {message}\n{detail}");
            Environment.Exit(1);
        }
    }

    private void OnAppDomainUnhandledException(object sender, System.UnhandledExceptionEventArgs e)
    {
        string detail = e.ExceptionObject is Exception ex ? ex.ToString() : (e.ExceptionObject?.ToString() ?? "");
        string message = e.ExceptionObject is Exception exMsg ? exMsg.Message : "Unhandled AppDomain exception";
        RecordCrash("dotnet.unhandled", message, detail);
        if (_smokeOptions.Enabled)
        {
            SmokeTestRunner.WriteErrorReport(_smokeOptions.ReportPath, _smokeOptions.StartTimestamp, $"dotnet.unhandled: {message}\n{detail}");
            Environment.Exit(1);
        }
    }

    private static void RecordCrash(string source, string message, string detail)
    {
        try
        {
            StudioFfi.saier_studio_record_shell_crash(source, message, detail);
        }
        catch
        {
            try
            {
                string? overrideDir = Environment.GetEnvironmentVariable("SAIER_APP_DATA_DIR");
                string appDir = !string.IsNullOrWhiteSpace(overrideDir)
                    ? overrideDir
                    : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "Saier");
                string crashDir = Path.Combine(appDir, "crashes");
                Directory.CreateDirectory(crashDir);
                string logPath = Path.Combine(crashDir, $"crash-{DateTimeOffset.UtcNow.ToUnixTimeSeconds()}-{Environment.ProcessId}.log");
                string entry = $"Saier Studio Crash Report\nPanic: {message}\nLocation: {source}\nBacktrace:\n{detail}\n";
                File.WriteAllText(logPath, entry);
                File.WriteAllText(Path.Combine(crashDir, "last_unseen_crash.txt"), Path.GetFileName(logPath));
            }
            catch
            {
                // Ignore logging failures during crash handling.
            }
        }
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        var startupPaths = _remainingArgs
            .Where(a => !string.IsNullOrWhiteSpace(a) && !a.StartsWith('-') && File.Exists(a))
            .Select(Path.GetFullPath)
            .ToArray();

        if (_smokeOptions.Enabled)
        {
            _window = new MainWindow(startupPaths, _smokeOptions);
            _window.Activate();
            return;
        }

        try
        {
            _instanceMutex = new Mutex(initiallyOwned: true, SingleInstanceMutexName, out bool isPrimary);
            if (!isPrimary)
            {
                if (ForwardToPrimaryInstance(startupPaths))
                {
                    Environment.Exit(0);
                    return;
                }
                // Primary pipe was unavailable after retries; fall through and open standalone
                // so the user's double-clicked file is never silently dropped.
            }
        }
        catch
        {
            // Continue standalone if mutex creation fails in a restricted sandbox.
        }

        _window = new MainWindow(startupPaths);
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
            // Ignore shutdown races.
        }

        try
        {
            _instanceMutex?.ReleaseMutex();
        }
        catch
        {
            // Ignore if mutex ownership was not held.
        }
        finally
        {
            _instanceMutex?.Dispose();
            _instanceMutex = null;
        }
    }

    private static bool ForwardToPrimaryInstance(string[] paths)
    {
        for (int attempt = 0; attempt < 10; attempt++)
        {
            try
            {
                using var client = new NamedPipeClientStream(".", OpenFilePipeName, PipeDirection.Out);
                client.Connect(500);
                using var writer = new StreamWriter(client, new UTF8Encoding(false), leaveOpen: false);
                if (paths.Length == 0)
                {
                    writer.WriteLine(ActivateSentinel);
                }
                else
                {
                    foreach (string p in paths)
                    {
                        writer.WriteLine(p);
                    }
                }
                writer.Flush();
                return true;
            }
            catch (TimeoutException)
            {
                // Primary instance may still be initializing its pipe listener during cold start.
            }
            catch (IOException)
            {
                Thread.Sleep(200);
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
                var received = new List<string>();
                while (await reader.ReadLineAsync(ct).ConfigureAwait(false) is { } line)
                {
                    if (!string.IsNullOrWhiteSpace(line) && line != ActivateSentinel && File.Exists(line))
                    {
                        received.Add(line);
                    }
                }
                _window?.HandleExternalLaunchPaths(received.ToArray());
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
}
