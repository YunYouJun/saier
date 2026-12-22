using System.IO;
using System.IO.Pipes;
using System.Runtime.InteropServices;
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
    private const uint MbOkIconErrorTopmost = 0x00040010u;

    [LibraryImport("user32.dll", EntryPoint = "MessageBoxW", StringMarshalling = StringMarshalling.Utf16)]
    private static partial int MessageBoxW(nint hWnd, string text, string caption, uint type);

    private readonly SmokeTestOptions _smokeOptions;
    private readonly string[] _remainingArgs;
    private int _fatalDialogShown;
    private Exception? _ffiInitError;
    private Mutex? _instanceMutex;
    private CancellationTokenSource? _pipeCts;
    private MainWindow? _window;

    private bool IsHeadlessTest =>
        _smokeOptions.Enabled
        || string.Equals(Environment.GetEnvironmentVariable("SAIER_HEADLESS_TEST"), "1", StringComparison.Ordinal);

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
        catch (Exception ex)
        {
            _ffiInitError = ex;
        }
        InitializeComponent();
    }

    private void OnUnhandledException(object sender, Microsoft.UI.Xaml.UnhandledExceptionEventArgs e)
    {
        string message = e.Message ?? "Unhandled exception";
        string detail = e.Exception?.ToString() ?? "";
        string? crashLocation = RecordCrash("winui.unhandled", message, detail);
        if (_smokeOptions.Enabled)
        {
            SmokeTestRunner.WriteErrorReport(_smokeOptions.ReportPath, _smokeOptions.StartTimestamp, $"winui.unhandled: {message}\n{detail}");
            Environment.Exit(1);
        }
        ShowFatalErrorDialogIfInteractive("winui.unhandled", message, e.Exception, crashLocation);
    }

    private void OnAppDomainUnhandledException(object sender, System.UnhandledExceptionEventArgs e)
    {
        var ex = e.ExceptionObject as Exception;
        string detail = ex?.ToString() ?? (e.ExceptionObject?.ToString() ?? "");
        string message = ex?.Message ?? "Unhandled AppDomain exception";
        string? crashLocation = RecordCrash("dotnet.unhandled", message, detail);
        if (_smokeOptions.Enabled)
        {
            SmokeTestRunner.WriteErrorReport(_smokeOptions.ReportPath, _smokeOptions.StartTimestamp, $"dotnet.unhandled: {message}\n{detail}");
            Environment.Exit(1);
        }
        ShowFatalErrorDialogIfInteractive("dotnet.unhandled", message, ex, crashLocation);
    }

    private void ReportFatalStartupError(string source, Exception ex)
    {
        string message = ex.Message;
        string detail = ex.ToString();
        string? crashLocation = RecordCrash(source, message, detail);
        if (_smokeOptions.Enabled)
        {
            SmokeTestRunner.WriteErrorReport(_smokeOptions.ReportPath, _smokeOptions.StartTimestamp, $"{source}: {message}\n{detail}");
        }
        ShowFatalErrorDialogIfInteractive(source, message, ex, crashLocation);
    }

    private void ShowFatalErrorDialogIfInteractive(string source, string message, Exception? ex, string? crashLocation)
    {
        if (IsHeadlessTest || Interlocked.Exchange(ref _fatalDialogShown, 1) != 0)
        {
            return;
        }

        string headline = ex is DllNotFoundException or BadImageFormatException
            ? "无法加载核心本地运行库（saier_studio_ffi.dll 或系统运行库）。\n请确认已将压缩包完整解压到普通文件夹，且所有文件保留在同一目录内后重试。\n\nFailed to load a required native library. Please extract the entire archive into a folder and keep all files together."
            : $"程序在启动或运行期间遇到致命错误（{source}）。\n{(ex is not null ? ex.GetType().Name + ": " : "")}{message}";

        string body = string.IsNullOrWhiteSpace(crashLocation)
            ? headline
            : $"{headline}\n\n崩溃日志位置：\n{crashLocation}";

        try
        {
            _ = MessageBoxW(0, body, "云绘 (Saier Studio) 启动失败", MbOkIconErrorTopmost);
        }
        catch
        {
            // Ignore dialog display failures in headless or restricted environments.
        }
    }

    private static string ResolveCrashDir()
    {
        string? overrideDir = Environment.GetEnvironmentVariable("SAIER_APP_DATA_DIR");
        string appDir = !string.IsNullOrWhiteSpace(overrideDir)
            ? overrideDir
            : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "Saier");
        return Path.Combine(appDir, "crashes");
    }

    private static string? RecordCrash(string source, string message, string detail)
    {
        string crashDir = ResolveCrashDir();
        try
        {
            StudioFfi.saier_studio_record_shell_crash(source, message, detail);
            try
            {
                string? latest = Directory.Exists(crashDir)
                    ? Directory.EnumerateFiles(crashDir, "crash-*.log")
                        .OrderByDescending(File.GetLastWriteTimeUtc)
                        .FirstOrDefault()
                    : null;
                return latest ?? crashDir;
            }
            catch
            {
                return crashDir;
            }
        }
        catch
        {
            try
            {
                Directory.CreateDirectory(crashDir);
                string logPath = Path.Combine(crashDir, $"crash-{DateTimeOffset.UtcNow.ToUnixTimeSeconds()}-{Environment.ProcessId}.log");
                string entry = $"Saier Studio Crash Report\nPanic: {message}\nLocation: {source}\nBacktrace:\n{detail}\n";
                File.WriteAllText(logPath, entry);
                File.WriteAllText(Path.Combine(crashDir, "last_unseen_crash.txt"), Path.GetFileName(logPath));
                return logPath;
            }
            catch
            {
                return null;
            }
        }
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        if (_ffiInitError is not null)
        {
            ReportFatalStartupError("ffi.load", _ffiInitError);
            Environment.Exit(1);
            return;
        }

        var startupPaths = _remainingArgs
            .Where(a => !string.IsNullOrWhiteSpace(a) && !a.StartsWith('-') && File.Exists(a))
            .Select(Path.GetFullPath)
            .ToArray();

        if (_smokeOptions.Enabled)
        {
            try
            {
                _window = new MainWindow(startupPaths, _smokeOptions);
                _window.Activate();
            }
            catch (Exception ex)
            {
                ReportFatalStartupError("winui.launch", ex);
                Environment.Exit(1);
            }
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

        try
        {
            _window = new MainWindow(startupPaths);
            _window.Activate();
        }
        catch (Exception ex)
        {
            ReportFatalStartupError("winui.launch", ex);
            Environment.Exit(1);
            return;
        }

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
