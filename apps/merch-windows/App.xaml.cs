using Microsoft.UI.Xaml;
using SaierMerchWin.Services;

namespace SaierMerchWin;

public sealed partial class App : Application
{
    private Window? _window;

    public App()
    {
        InitializeComponent();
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

        _window = new MainWindow();
        _window.Activate();
    }

    private static void RunSmokeTest()
    {
        using var session = new MerchSession();
        if (session.Templates.Count != 21)
        {
            throw new InvalidOperationException($"Expected 21 templates, got {session.Templates.Count}");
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
