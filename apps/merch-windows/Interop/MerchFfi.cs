using System.Runtime.InteropServices;
using Microsoft.UI.Xaml.Controls;

namespace SaierMerchWin.Interop;

/// <summary>
/// C-ABI mirror of <c>SaierMerchFrameEvents</c> in <c>saier_merch_ffi.h</c>.
/// </summary>
[StructLayout(LayoutKind.Sequential)]
internal struct SaierMerchFrameEvents
{
    public double PoseAmount;
    public double PoseVelocity;
    public double StarX;
    public byte StarTouchingRaw;
    public byte StarImpactTriggeredRaw;
    public double PeelDelta;
    public int AudioCue;

    public readonly bool StarTouching => StarTouchingRaw != 0;
    public readonly bool StarImpactTriggered => StarImpactTriggeredRaw != 0;
}

/// <summary>
/// C-ABI mirror of <c>SaierMerchCameraPose</c> in <c>saier_merch_ffi.h</c>.
/// </summary>
[StructLayout(LayoutKind.Sequential)]
internal struct SaierMerchCameraPose
{
    public float YawRad;
    public float PitchRad;
    public float Zoom;
    public byte PlayingRaw;

    public readonly bool Playing => PlayingRaw != 0;
}

/// <summary>
/// Zero-reflection <see cref="LibraryImportAttribute"/> P/Invoke bindings for <c>saier_merch_ffi.dll</c>.
/// Matches every symbol in <c>crates/saier-merch-ffi/include/saier_merch_ffi.h</c>.
/// </summary>
internal static partial class MerchFfi
{
    private const string LibName = "saier_merch_ffi.dll";

    // ISwapChainPanelNative IID expected by wgpu-hal DX12 SwapChainPanel surface.
    private static readonly Guid SwapChainPanelNativeIid = new("63aad0b8-7c24-40ff-85a8-640d944cc325");

    [LibraryImport(LibName)]
    internal static partial nint merch_engine_create();

    [LibraryImport(LibName)]
    internal static partial void merch_engine_destroy(nint handle);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool merch_attach_metal_layer(
        nint handle,
        nint caMetalLayer,
        uint pixelW,
        uint pixelH);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool merch_attach_swapchain_panel(
        nint handle,
        nint swapchainPanel,
        uint pixelW,
        uint pixelH);

    [LibraryImport(LibName)]
    internal static partial void merch_detach_surface(nint handle);

    [LibraryImport(LibName)]
    internal static partial void merch_resize_viewport(nint handle, uint pixelW, uint pixelH);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool merch_render_frame(nint handle);

    [LibraryImport(LibName)]
    internal static partial ulong merch_get_presented_frames(nint handle);

    [LibraryImport(LibName)]
    internal static partial ulong merch_get_state_revision(nint handle);

    [LibraryImport(LibName)]
    internal static partial nint merch_copy_state_json(nint handle);

    [LibraryImport(LibName)]
    internal static partial nint merch_copy_templates_json();

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial nint merch_dispatch_command_json(nint handle, string commandJson);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static unsafe partial bool merch_set_artwork_rgba(
        nint handle,
        byte* rgba,
        uint width,
        uint height,
        string name);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static unsafe partial bool merch_set_foil_mask_rgba(
        nint handle,
        byte* rgba,
        uint width,
        uint height);

    [LibraryImport(LibName)]
    internal static partial void merch_clear_foil_mask(nint handle);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static unsafe partial bool merch_set_text_overlay_rgba(
        nint handle,
        byte* rgba,
        uint width,
        uint height);

    [LibraryImport(LibName)]
    internal static partial void merch_clear_text_overlay(nint handle);

    [LibraryImport(LibName)]
    internal static partial void merch_pan_artwork(nint handle, double dxFrac, double dyFrac);

    [LibraryImport(LibName)]
    internal static partial void merch_zoom_artwork(nint handle, double factor);

    [LibraryImport(LibName)]
    internal static partial void merch_rotate_artwork(nint handle, double deltaDeg);

    [LibraryImport(LibName)]
    internal static partial void merch_commit_gesture(nint handle);

    [LibraryImport(LibName)]
    internal static partial void merch_set_camera(nint handle, float yawRad, float pitchRad, float zoom);

    [LibraryImport(LibName)]
    internal static partial void merch_set_styling_yaw(nint handle, double yawDeg);

    [LibraryImport(LibName)]
    internal static partial void merch_set_compare_tilt(nint handle, float degrees);

    [LibraryImport(LibName)]
    internal static partial SaierMerchFrameEvents merch_motion_scrub(
        nint handle,
        double amount,
        double angle,
        double side);

    [LibraryImport(LibName)]
    internal static partial SaierMerchFrameEvents merch_motion_tick(nint handle, double dtSecs);

    [LibraryImport(LibName)]
    internal static partial void merch_motion_set_dragging(
        nint handle,
        [MarshalAs(UnmanagedType.U1)] bool dragging);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool merch_motion_is_active(nint handle);

    [LibraryImport(LibName)]
    internal static partial SaierMerchCameraPose merch_turntable_tick(nint handle, double dtSecs);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool merch_export_sheet_png(
        nint handle,
        string kind,
        out nint outPtr,
        out nuint outLen);

    [LibraryImport(LibName)]
    internal static partial nint merch_export_guide_svg(nint handle);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool merch_export_print_bundle_zip(
        nint handle,
        out nint outPtr,
        out nuint outLen);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool merch_export_print_pdf(
        nint handle,
        [MarshalAs(UnmanagedType.U1)] bool cmyk,
        out nint outPtr,
        out nuint outLen);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool merch_export_print_psd(
        nint handle,
        [MarshalAs(UnmanagedType.U1)] bool cmyk,
        out nint outPtr,
        out nuint outLen);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial nint merch_copy_delivery_filename(nint handle, string kind);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool merch_render_motion_frame_rgba(
        nint handle,
        double timeSecs,
        uint width,
        uint height,
        out nint outPtr,
        out nuint outLen,
        out SaierMerchFrameEvents outEvents);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool merch_render_turntable_frame_rgba(
        nint handle,
        double phase,
        uint width,
        uint height,
        out nint outPtr,
        out nuint outLen);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool merch_save_project_bytes(
        nint handle,
        out nint outPtr,
        out nuint outLen);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static unsafe partial bool merch_load_project_bytes(
        nint handle,
        byte* data,
        nuint len);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool merch_export_stage_png(
        nint handle,
        string viewMode,
        uint width,
        uint height,
        out nint outPtr,
        out nuint outLen);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool merch_synthesize_cue_pcm(
        int cueId,
        double amount,
        out nint outPtr,
        out nuint outLen);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool merch_synthesize_soundtrack_pcm(
        nint handle,
        out nint outPtr,
        out nuint outLen);

    [LibraryImport(LibName)]
    internal static partial void merch_free_string(nint ptr);

    [LibraryImport(LibName)]
    internal static partial void merch_free_bytes(nint ptr, nuint len);

    [LibraryImport(LibName)]
    internal static partial void merch_free_f32(nint ptr, nuint len);

    internal static string TakeOwnedString(nint ptr)
    {
        if (ptr == 0)
        {
            return "";
        }
        try
        {
            return Marshal.PtrToStringUTF8(ptr) ?? "";
        }
        finally
        {
            merch_free_string(ptr);
        }
    }

    internal static byte[] TakeOwnedBytes(nint ptr, nuint len)
    {
        if (ptr == 0 || len == 0)
        {
            return [];
        }
        try
        {
            var result = new byte[(int)len];
            Marshal.Copy(ptr, result, 0, result.Length);
            return result;
        }
        finally
        {
            merch_free_bytes(ptr, len);
        }
    }

    internal static bool AttachSwapChainPanel(
        nint handle,
        SwapChainPanel panel,
        uint pixelW,
        uint pixelH,
        float scaleX,
        float scaleY,
        out SwapChainPanelDpiProxy? dpiProxy)
    {
        dpiProxy = null;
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
        SwapChainPanelDpiProxy? proxy = null;
        try
        {
            Guid iid = SwapChainPanelNativeIid;
            int hr = Marshal.QueryInterface(iunk, in iid, out panelNative);
            if (hr < 0 || panelNative == 0)
            {
                return false;
            }

            proxy = new SwapChainPanelDpiProxy(panelNative, scaleX, scaleY);
            bool attached = merch_attach_swapchain_panel(handle, proxy.NativePtr, pixelW, pixelH);
            if (attached)
            {
                dpiProxy = proxy;
            }
            return attached;
        }
        finally
        {
            if (proxy is not null)
            {
                Marshal.Release(proxy.NativePtr);
            }
            if (panelNative != 0)
            {
                Marshal.Release(panelNative);
            }
            Marshal.Release(iunk);
        }
    }
}
