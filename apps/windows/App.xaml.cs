using System.IO;
using System.IO.Pipes;
using System.Text;
using Microsoft.UI.Xaml;
using SaierWin.Interop;

namespace SaierWin;

public partial class App : Application
{
    private const string SingleInstanceMutexName = "Local\\YunLeFun.SaierWin.SingleInstance";
    private const string OpenFilePipeName = "YunLeFun.SaierWin.OpenFilePipe";
    private const string ActivateSentinel = "__ACTIVATE__";

    private Mutex? _instanceMutex;
    private CancellationTokenSource? _pipeCts;
    private MainWindow? _window;

    public App()
    {
        InitializeComponent();
        UnhandledException += OnUnhandledException;
        StudioFfi.saier_studio_install_panic_hook();
    }

    private static void OnUnhandledException(object sender, Microsoft.UI.Xaml.UnhandledExceptionEventArgs e)
    {
        try
        {
            string logPath = Path.Combine(Path.GetTempPath(), "SaierWin_crash.log");
            string entry = $"[{DateTimeOffset.Now:O}] {e.Message}{Environment.NewLine}{e.Exception}{Environment.NewLine}{Environment.NewLine}";
            File.AppendAllText(logPath, entry);
        }
        catch
        {
            // Ignore logging failures during crash handling.
        }
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        var startupPaths = Environment.GetCommandLineArgs()
            .Skip(1)
            .Where(a => !string.IsNullOrWhiteSpace(a) && !a.StartsWith('-') && File.Exists(a))
            .Select(Path.GetFullPath)
            .ToArray();

        try
        {
            _instanceMutex = new Mutex(initiallyOwned: true, SingleInstanceMutexName, out bool isPrimary);
            if (!isPrimary)
            {
                ForwardToPrimaryInstance(startupPaths);
                Environment.Exit(0);
                return;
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

    private static void ForwardToPrimaryInstance(string[] paths)
    {
        try
        {
            using var client = new NamedPipeClientStream(".", OpenFilePipeName, PipeDirection.Out);
            client.Connect(800);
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
        }
        catch
        {
            // Primary instance may be exiting; ignore forwarding error.
        }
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
