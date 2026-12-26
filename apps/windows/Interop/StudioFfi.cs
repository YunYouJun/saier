using System.Runtime.InteropServices;
using System.Runtime.InteropServices.WindowsRuntime;
using System.Text;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media.Imaging;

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

internal readonly record struct BgraImageBuffer(byte[] Pixels, int Width, int Height)
{
    // A missing frame must leave the last rendered preview intact.
    public static bool TryUpdatePreview(Image target, BgraImageBuffer? frame)
    {
        if (frame is not { } pixels) return false;
        var bitmap = pixels.ToWriteableBitmap(target.Source as WriteableBitmap);
        if (!ReferenceEquals(target.Source, bitmap)) target.Source = bitmap;
        return true;
    }

    public WriteableBitmap ToWriteableBitmap(WriteableBitmap? existing = null)
    {
        var bmp = existing is not null && existing.PixelWidth == Width && existing.PixelHeight == Height
            ? existing
            : new WriteableBitmap(Width, Height);
        using var stream = bmp.PixelBuffer.AsStream();
        stream.Position = 0;
        stream.Write(Pixels, 0, Pixels.Length);
        bmp.Invalidate();
        return bmp;
    }
}

internal static partial class StudioFfi
{
    private const string LibName = "saier_studio_ffi.dll";

    // ISwapChainPanelNative IID expected by wgpu-hal DX12 SwapChainPanel surface.
    private static readonly Guid SwapChainPanelNativeIid = new("63aad0b8-7c24-40ff-85a8-640d944cc325");

    [LibraryImport(LibName)]
    internal static partial void saier_studio_install_panic_hook();

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial void saier_studio_record_log(string level, string source, string message);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial void saier_studio_record_shell_crash(string source, string message, string detail);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial nint saier_studio_collect_diagnostics_v2_json(nint handle, string platform, string build);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool saier_studio_export_diagnostics_file(nint handle, string path);

    internal static string CollectDiagnosticsV2Json(nint handle, string platform, string build)
    {
        if (handle == 0) return "";
        nint ptr = saier_studio_collect_diagnostics_v2_json(handle, platform, build);
        if (ptr == 0) return "";
        try
        {
            return Marshal.PtrToStringUTF8(ptr) ?? "";
        }
        finally
        {
            saier_studio_free_string(ptr);
        }
    }

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial nint saier_studio_export_cloud_snapshot_json(nint handle, string requestJson);

    internal static string ExportCloudSnapshotJson(nint handle, string requestJson)
    {
        if (handle == 0) return "";
        nint ptr = saier_studio_export_cloud_snapshot_json(handle, requestJson);
        if (ptr == 0) return "";
        try
        {
            return Marshal.PtrToStringUTF8(ptr) ?? "";
        }
        finally
        {
            saier_studio_free_string(ptr);
        }
    }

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
    internal static partial void saier_studio_rotate_by(nint handle, float deltaRad);

    [LibraryImport(LibName)]
    internal static partial void saier_studio_set_rotation(nint handle, float rad);

    [LibraryImport(LibName)]
    internal static partial void saier_studio_center_canvas(nint handle);

    [LibraryImport(LibName)]
    internal static partial ulong saier_studio_get_state_revision(nint handle);

    [LibraryImport(LibName)]
    internal static partial ulong saier_studio_get_presented_frames(nint handle);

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
    internal static partial bool saier_studio_request_autosave_if_dirty(nint handle);

    [LibraryImport(LibName)]
    internal static partial void saier_studio_autosave_if_dirty(nint handle);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool saier_studio_copy_layer_thumbnail_rgba(
        nint handle,
        ulong layerId,
        nint outBuf,
        nuint bufLen,
        out uint outW,
        out uint outH);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool saier_studio_copy_navigator_rgba(
        nint handle,
        nint outBuf,
        nuint bufLen,
        out uint outW,
        out uint outH);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool saier_studio_get_reference_image_size(
        nint handle,
        out uint outW,
        out uint outH);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool saier_studio_copy_reference_image_rgba(
        nint handle,
        nint outBuf,
        nuint bufLen,
        out uint outW,
        out uint outH);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool saier_studio_get_split_preview_size(
        nint handle,
        out uint outW,
        out uint outH);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool saier_studio_copy_split_preview_rgba(
        nint handle,
        nint outBuf,
        nuint bufLen,
        out uint outW,
        out uint outH);

    [LibraryImport(LibName)]
    internal static partial void saier_studio_free_string(nint ptr);

    [LibraryImport(LibName)]
    internal static partial float saier_studio_get_brush_cursor_radius_px(nint handle);

    [LibraryImport(LibName)]
    internal static partial ulong saier_studio_get_selection_overlay_revision(nint handle);

    [LibraryImport(LibName)]
    internal static partial nint saier_studio_copy_selection_overlay_json(nint handle);

    [LibraryImport(LibName)]
    internal static partial void saier_studio_draw_straight_line_to(
        nint handle,
        float sx,
        float sy,
        float pressure,
        double timestampMs);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static unsafe partial bool saier_studio_sample_color_at(
        nint handle,
        float sx,
        float sy,
        float* outRgba4);

    [LibraryImport(LibName)]
    internal static partial void saier_studio_set_eyedropper_loupe(
        nint handle,
        [MarshalAs(UnmanagedType.U1)] bool active,
        float sx,
        float sy,
        float r,
        float g,
        float b,
        float a);

    [LibraryImport(LibName)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool saier_studio_hit_test_ruler_handle(
        nint handle,
        float sx,
        float sy);

    internal static bool AttachSwapChainPanel(
        nint handle,
        SwapChainPanel panel,
        uint pixelW,
        uint pixelH,
        float logicalW,
        float logicalH,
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

            // wgpu-hal calls AddRef via `to_owned()`, so releasing our temporary refs below is safe.
            bool attached = saier_studio_attach_swapchain_panel(
                handle,
                proxy.NativePtr,
                pixelW,
                pixelH,
                logicalW,
                logicalH);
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

    internal static string? CopySelectionOverlayJson(nint handle)
    {
        nint ptr = saier_studio_copy_selection_overlay_json(handle);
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

    private delegate bool RgbaCopyFunc(nint buf, nuint len, out uint outW, out uint outH);

    /// <summary>
    /// Shared RGBA8-to-BGRA8 conversion helper used by Navigator, Layer Thumbnails,
    /// Reference Image, and Split Preview bitmaps.
    /// </summary>
    private static BgraImageBuffer? CopyRgbaAsBgra(int maxBytes, RgbaCopyFunc copier)
    {
        if (maxBytes <= 0)
        {
            return null;
        }

        nint buf = Marshal.AllocHGlobal(maxBytes);
        try
        {
            if (!copier(buf, (nuint)maxBytes, out uint w, out uint h) || w == 0 || h == 0)
            {
                return null;
            }
            int byteCount = checked((int)((ulong)w * h * 4UL));
            if (byteCount > maxBytes)
            {
                return null;
            }
            byte[] pixels = new byte[byteCount];
            Marshal.Copy(buf, pixels, 0, byteCount);
            for (int i = 0; i < byteCount; i += 4)
            {
                (pixels[i], pixels[i + 2]) = (pixels[i + 2], pixels[i]);
            }
            return new BgraImageBuffer(pixels, (int)w, (int)h);
        }
        finally
        {
            Marshal.FreeHGlobal(buf);
        }
    }

    internal static BgraImageBuffer? CopyNavigatorBgra(nint handle)
        => CopyRgbaAsBgra(256 * 256 * 4, (nint b, nuint l, out uint w, out uint h) =>
            saier_studio_copy_navigator_rgba(handle, b, l, out w, out h));

    internal static BgraImageBuffer? CopyLayerThumbnailBgra(nint handle, ulong layerId)
        => CopyRgbaAsBgra(128 * 128 * 4, (nint b, nuint l, out uint w, out uint h) =>
            saier_studio_copy_layer_thumbnail_rgba(handle, layerId, b, l, out w, out h));

    internal static BgraImageBuffer? CopyReferenceImageBgra(nint handle)
    {
        if (!saier_studio_get_reference_image_size(handle, out uint w, out uint h) || w == 0 || h == 0)
        {
            return null;
        }
        ulong bytes = (ulong)w * h * 4UL;
        // Accept up to 8192x8192 RGBA (~256 MiB) and downsample to max 1024px long edge for the floating card.
        if (bytes > 256UL * 1024UL * 1024UL)
        {
            return null;
        }
        var raw = CopyRgbaAsBgra((int)bytes, (nint b, nuint l, out uint ow, out uint oh) =>
            saier_studio_copy_reference_image_rgba(handle, b, l, out ow, out oh));
        if (raw is not { } img)
        {
            return null;
        }
        const int maxEdge = 1024;
        if (img.Width <= maxEdge && img.Height <= maxEdge)
        {
            return img;
        }
        double scale = Math.Min((double)maxEdge / img.Width, (double)maxEdge / img.Height);
        int dstW = Math.Max(1, (int)Math.Round(img.Width * scale));
        int dstH = Math.Max(1, (int)Math.Round(img.Height * scale));
        byte[] dst = new byte[dstW * dstH * 4];
        for (int y = 0; y < dstH; y++)
        {
            int sy = Math.Min(img.Height - 1, (int)((y + 0.5) * img.Height / dstH));
            for (int x = 0; x < dstW; x++)
            {
                int sx = Math.Min(img.Width - 1, (int)((x + 0.5) * img.Width / dstW));
                int srcIdx = (sy * img.Width + sx) * 4;
                int dstIdx = (y * dstW + x) * 4;
                dst[dstIdx] = img.Pixels[srcIdx];
                dst[dstIdx + 1] = img.Pixels[srcIdx + 1];
                dst[dstIdx + 2] = img.Pixels[srcIdx + 2];
                dst[dstIdx + 3] = img.Pixels[srcIdx + 3];
            }
        }
        return new BgraImageBuffer(dst, dstW, dstH);
    }

    [LibraryImport(LibName)]
    internal static partial nint saier_studio_print_templates_json();

    [LibraryImport(LibName)]
    internal static partial nint saier_studio_brush_marketplace_curated_json();

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    internal static partial nint saier_studio_brush_marketplace_fetch_json(
        string? bearerToken,
        string? expectedUid);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    [return: MarshalAs(UnmanagedType.I1)]
    internal static partial bool saier_studio_render_brush_package_preview_rgba(
        string packageJson,
        uint width,
        uint height,
        [MarshalAs(UnmanagedType.I1)] bool darkMode,
        nint outBuf,
        nuint bufLen);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    [return: MarshalAs(UnmanagedType.I1)]
    internal static partial bool saier_studio_render_print_mockup_3d_rgba_v2(
        nint handle,
        string preset,
        string finish,
        float yaw,
        float pitch,
        float spineMm,
        [MarshalAs(UnmanagedType.I1)] bool softProof,
        [MarshalAs(UnmanagedType.I1)] bool darkMode,
        float timeSec,
        [MarshalAs(UnmanagedType.I1)] bool acrylicDieCut,
        uint acrylicPrintMode,
        [MarshalAs(UnmanagedType.I1)] bool acrylicGlare,
        float acrylicMarginMm,
        uint width,
        uint height,
        nint outBuf,
        nuint bufLen);

    internal static string GetBrushMarketplaceCuratedJson()
    {
        nint ptr = saier_studio_brush_marketplace_curated_json();
        if (ptr == 0) return "{\"entries\":[],\"offline\":true,\"needsLogin\":false}";
        try
        {
            return Marshal.PtrToStringUTF8(ptr) ?? "{\"entries\":[],\"offline\":true,\"needsLogin\":false}";
        }
        finally
        {
            saier_studio_free_string(ptr);
        }
    }

    internal static string FetchBrushMarketplaceJson(string? bearerToken, string? expectedUid)
    {
        nint ptr = saier_studio_brush_marketplace_fetch_json(bearerToken, expectedUid);
        if (ptr == 0) return GetBrushMarketplaceCuratedJson();
        try
        {
            return Marshal.PtrToStringUTF8(ptr) ?? GetBrushMarketplaceCuratedJson();
        }
        finally
        {
            saier_studio_free_string(ptr);
        }
    }

    internal static unsafe BgraImageBuffer? RenderBrushPackagePreviewBgra(
        string packageJson,
        uint width,
        uint height,
        bool darkMode)
    {
        ulong byteLen = (ulong)width * height * 4UL;
        if (width == 0 || height == 0 || byteLen > 4UL * 1024UL * 1024UL)
        {
            return null;
        }
        byte[] buf = new byte[(int)byteLen];
        fixed (byte* ptr = buf)
        {
            if (!saier_studio_render_brush_package_preview_rgba(packageJson, width, height, darkMode, (nint)ptr, (nuint)buf.Length))
            {
                return null;
            }
        }
        for (int i = 0; i < buf.Length; i += 4)
        {
            (buf[i], buf[i + 2]) = (buf[i + 2], buf[i]);
        }
        return new BgraImageBuffer(buf, (int)width, (int)height);
    }

    internal static unsafe BgraImageBuffer? RenderPrintMockup3dBgra(
        nint handle,
        string preset,
        string finish,
        float yaw,
        float pitch,
        float spineMm,
        bool softProof,
        bool darkMode,
        float timeSec,
        bool acrylicDieCut,
        uint acrylicPrintMode,
        bool acrylicGlare,
        float acrylicMarginMm,
        uint width,
        uint height)
    {
        if (handle == 0 || width == 0 || height == 0)
        {
            return null;
        }
        ulong byteLen = (ulong)width * height * 4UL;
        if (byteLen > 16UL * 1024UL * 1024UL)
        {
            return null;
        }
        byte[] buf = new byte[(int)byteLen];
        fixed (byte* ptr = buf)
        {
            if (!saier_studio_render_print_mockup_3d_rgba_v2(
                handle,
                preset,
                finish,
                yaw,
                pitch,
                spineMm,
                softProof,
                darkMode,
                timeSec,
                acrylicDieCut,
                acrylicPrintMode,
                acrylicGlare,
                acrylicMarginMm,
                width,
                height,
                (nint)ptr,
                (nuint)buf.Length))
            {
                return null;
            }
        }
        for (int i = 0; i < buf.Length; i += 4)
        {
            (buf[i], buf[i + 2]) = (buf[i + 2], buf[i]);
        }
        return new BgraImageBuffer(buf, (int)width, (int)height);
    }

    internal static string GetPrintTemplatesJson()
    {
        nint ptr = saier_studio_print_templates_json();
        if (ptr == 0) return "[]";
        try
        {
            return Marshal.PtrToStringUTF8(ptr) ?? "[]";
        }
        finally
        {
            saier_studio_free_string(ptr);
        }
    }

    internal static BgraImageBuffer? CopySplitPreviewBgra(nint handle)
    {
        if (!saier_studio_get_split_preview_size(handle, out uint w, out uint h) || w == 0 || h == 0)
        {
            return null;
        }
        ulong bytes = (ulong)w * h * 4UL;
        if (bytes > 16UL * 1024UL * 1024UL)
        {
            return null;
        }
        return CopyRgbaAsBgra((int)bytes, (nint b, nuint l, out uint ow, out uint oh) =>
            saier_studio_copy_split_preview_rgba(handle, b, l, out ow, out oh));
    }
}
