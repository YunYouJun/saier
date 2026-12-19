using Microsoft.UI.Xaml;
using SaierWin.Interop;

namespace SaierWin;

public partial class App : Application
{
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
            string logPath = System.IO.Path.Combine(System.IO.Path.GetTempPath(), "SaierWin_crash.log");
            string entry = $"[{DateTimeOffset.Now:O}] {e.Message}{Environment.NewLine}{e.Exception}{Environment.NewLine}{Environment.NewLine}";
            System.IO.File.AppendAllText(logPath, entry);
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
            .Where(a => !string.IsNullOrWhiteSpace(a) && !a.StartsWith('-') && System.IO.File.Exists(a))
            .ToArray();
        _window = new MainWindow(startupPaths);
        _window.Activate();
    }
}
