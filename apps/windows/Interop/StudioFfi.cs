using System.Runtime.InteropServices;
using System.Text;
using Microsoft.UI.Xaml.Controls;

namespace SaierWin.Interop;

[StructLayout(LayoutKind.Sequential)]
internal struct SaierViewportState
{
    public ulong ViewportRevision;
    public float Zoom;
    public float RotationDeg;
    public float PanX;
    public float PanY;
    public byte FlipHRaw;
    public byte HasViewportOverlaysRaw;

    public readonly bool FlipH => FlipHRaw != 0;
    public readonly bool HasViewportOverlays => HasViewportOverlaysRaw != 0;
}

internal static partial class StudioFfi
{
    private const string LibName = "saier_studio_ffi.dll";

    // ISwapChainPanelNative IID expected by wgpu-hal DX12 SwapChainPanel surface.
    private static readonly Guid SwapChainPanelNativeIid = new("63aad0b8-7c24-40ff-85a8-640d944cc325");

    [LibraryImport(LibName)]
    internal static partial void saier_studio_install_panic_hook();

    [LibraryImport(LibName)]
    internal static partial nint saier_studio_create();

    [LibraryImport(LibName)]
    internal static partial void saier_studio_destroy(nint handle);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool saier_studio_attach_swapchain_panel(
        nint handle,
        nint swapchainPanel,
        uint pixelW,
        uint pixelH,
        float logicalW,
        float logicalH);

    [LibraryImport(LibName)]
    internal static partial void saier_studio_detach_surface(nint handle);

    [LibraryImport(LibName)]
    internal static partial void saier_studio_resize_viewport(
        nint handle,
        uint pixelW,
        uint pixelH,
        float logicalW,
        float logicalH);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool saier_studio_render_frame(nint handle);

    [LibraryImport(LibName)]
    internal static partial void saier_studio_pointer_begin(
        nint handle,
        float sx,
        float sy,
        float pressure,
        double timestampMs);

    [LibraryImport(LibName)]
    internal static partial void saier_studio_pointer_move(
        nint handle,
        float sx,
        float sy,
        float pressure,
        double timestampMs);

    [LibraryImport(LibName)]
    internal static partial void saier_studio_pointer_end(nint handle);

    [LibraryImport(LibName)]
    internal static partial void saier_studio_pointer_hover(nint handle, float sx, float sy);

    [LibraryImport(LibName)]
    internal static partial void saier_studio_pointer_leave(nint handle);

    [LibraryImport(LibName)]
    internal static partial float saier_studio_map_pen_pressure(nint handle, float raw);

    [LibraryImport(LibName)]
    internal static partial void saier_studio_set_pen_tilt(nint handle, float tiltXDeg, float tiltYDeg);

    [LibraryImport(LibName)]
    internal static partial void saier_studio_set_modifiers(
        nint handle,
        [MarshalAs(UnmanagedType.U1)] bool shift,
        [MarshalAs(UnmanagedType.U1)] bool alt,
        [MarshalAs(UnmanagedType.U1)] bool ctrl,
        [MarshalAs(UnmanagedType.U1)] bool cmd,
        [MarshalAs(UnmanagedType.U1)] bool space);

    [LibraryImport(LibName)]
    internal static partial void saier_studio_pan_by(nint handle, float dx, float dy);

    [LibraryImport(LibName)]
    internal static partial void saier_studio_zoom_at(nint handle, float sx, float sy, float factor);

    [LibraryImport(LibName)]
    internal static partial void saier_studio_center_canvas(nint handle);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool saier_studio_sample_color_at(
        nint handle,
        float sx,
        float sy,
        out float outRgba4);

    [LibraryImport(LibName)]
    internal static partial ulong saier_studio_get_state_revision(nint handle);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool saier_studio_get_viewport_state(nint handle, out SaierViewportState outState);

    [LibraryImport(LibName)]
    internal static partial nint saier_studio_copy_state_json(nint handle);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool saier_studio_dispatch_command_json(nint handle, nint jsonUtf8);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool saier_studio_poll_background(nint handle);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool saier_studio_copy_navigator_rgba(
        nint handle,
        nint outBuf,
        nuint bufLen,
        out uint outW,
        out uint outH);

    [LibraryImport(LibName)]
    internal static partial void saier_studio_free_string(nint ptr);

    internal static (byte[] Bgra, int Width, int Height)? CopyNavigatorBgra(nint handle)
    {
        const int maxBytes = 256 * 256 * 4;
        nint buf = Marshal.AllocHGlobal(maxBytes);
        try
        {
            if (!saier_studio_copy_navigator_rgba(handle, buf, (nuint)maxBytes, out uint w, out uint h) || w == 0 || h == 0)
            {
                return null;
            }
            int byteCount = checked((int)(w * h * 4));
            if (byteCount > maxBytes)
            {
                return null;
            }
            byte[] pixels = new byte[byteCount];
            Marshal.Copy(buf, pixels, 0, byteCount);
            // Convert RGBA8 from Rust engine into BGRA8 expected by WinUI 3 WriteableBitmap.
            for (int i = 0; i < byteCount; i += 4)
            {
                (pixels[i], pixels[i + 2]) = (pixels[i + 2], pixels[i]);
            }
            return (pixels, (int)w, (int)h);
        }
        finally
        {
            Marshal.FreeHGlobal(buf);
        }
    }

    internal static bool AttachSwapChainPanel(
        nint handle,
        SwapChainPanel panel,
        uint pixelW,
        uint pixelH,
        float logicalW,
        float logicalH)
    {
        if (handle == 0 || pixelW == 0 || pixelH == 0)
        {
            return false;
        }

        nint iunk = WinRT.MarshalInspectable<SwapChainPanel>.FromManaged(panel);
        if (iunk == 0)
        {
            return false;
        }

        nint panelNative = 0;
        try
        {
            Guid iid = SwapChainPanelNativeIid;
            int hr = Marshal.QueryInterface(iunk, in iid, out panelNative);
            if (hr < 0 || panelNative == 0)
            {
                return false;
            }

            // wgpu-hal calls AddRef via `to_owned()`, so releasing our temporary refs below is safe.
            return saier_studio_attach_swapchain_panel(
                handle,
                panelNative,
                pixelW,
                pixelH,
                logicalW,
                logicalH);
        }
        finally
        {
            if (panelNative != 0)
            {
                Marshal.Release(panelNative);
            }
            Marshal.Release(iunk);
        }
    }

    internal static string? CopyStateJson(nint handle)
    {
        nint ptr = saier_studio_copy_state_json(handle);
        if (ptr == 0)
        {
            return null;
        }

        try
        {
            return Marshal.PtrToStringUTF8(ptr);
        }
        finally
        {
            saier_studio_free_string(ptr);
        }
    }

    internal static bool DispatchCommandJson(nint handle, string json)
    {
        int byteCount = Encoding.UTF8.GetByteCount(json);
        nint ptr = Marshal.AllocHGlobal(byteCount + 1);
        try
        {
            unsafe
            {
                var span = new Span<byte>((void*)ptr, byteCount + 1);
                int written = Encoding.UTF8.GetBytes(json, span);
                span[written] = 0;
            }
            return saier_studio_dispatch_command_json(handle, ptr);
        }
        finally
        {
            Marshal.FreeHGlobal(ptr);
        }
    }
}
