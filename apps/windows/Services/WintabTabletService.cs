using System.Runtime.InteropServices;
using Windows.System;

namespace SaierWin.Services;

/// <summary>
/// Provides Win32 tablet integration for the WinUI 3 host:
/// 1) Always suppresses Windows Ink press-and-hold ring, tap ripples, barrel feedback, and flicks
///    on the main HWND via <c>MicrosoftTabletPenServiceProperty</c>.
/// 2) When the user explicitly selects the legacy <c>wintab</c> backend, dynamically loads
///    <c>wintab32.dll</c> from System32, maps output space explicitly to virtual-desktop physical
///    pixels (handling multi-monitor origins and inverted Y), reads device-specific pressure caps
///    and button masks, and emits unified <see cref="CanvasPointerPacket"/> structs.
/// </summary>
internal sealed unsafe partial class WintabTabletService : IDisposable
{
    private const uint LoadLibrarySearchSystem32 = 0x0000_0800;

    private const int SmXVirtualScreen = 76;
    private const int SmYVirtualScreen = 77;
    private const int SmCxVirtualScreen = 78;
    private const int SmCyVirtualScreen = 79;

    private static readonly nuint TabletFeedbackMask =
        0x0000_0001u | // TABLET_DISABLE_PRESSANDHOLD
        0x0000_0008u | // TABLET_DISABLE_PENTAPFEEDBACK
        0x0000_0010u | // TABLET_DISABLE_PENBARRELFEEDBACK
        0x0000_0200u | // TABLET_DISABLE_TOUCHUIFORCEOFF
        0x0000_8000u | // TABLET_DISABLE_TOUCHSWITCH
        0x0001_0000u | // TABLET_DISABLE_FLICKS
        0x0008_0000u;  // TABLET_DISABLE_SMOOTHSCROLLING

    private const uint WtiDefSysCtx = 4;
    private const uint WtiDevices = 100;
    private const uint DvcNPressure = 15;
    private const uint CxoSystem = 0x0001;

    private const uint PkStatus = 0x0002;
    private const uint PkTime = 0x0004;
    private const uint PkButtons = 0x0040;
    private const uint PkX = 0x0080;
    private const uint PkY = 0x0100;
    private const uint PkNormalPressure = 0x0400;
    private const uint PktDataMask = PkStatus | PkTime | PkButtons | PkX | PkY | PkNormalPressure;
    private const uint TpsInvert = 0x0010;
    private const uint WintabPointerId = 0x7FFF_0001u;

    [StructLayout(LayoutKind.Sequential)]
    private struct WtAxis
    {
        public int Min;
        public int Max;
        public uint Units;
        public uint Resolution;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct LogContextW
    {
        public unsafe fixed ushort LcName[40];
        public uint LcOptions;
        public uint LcStatus;
        public uint LcLocks;
        public uint LcMsgBase;
        public uint LcDevice;
        public uint LcPktRate;
        public uint LcPktData;
        public uint LcPktMode;
        public uint LcMoveMask;
        public uint LcBtnDnMask;
        public uint LcBtnUpMask;
        public int LcInOrgX;
        public int LcInOrgY;
        public int LcInOrgZ;
        public int LcInExtX;
        public int LcInExtY;
        public int LcInExtZ;
        public int LcOutOrgX;
        public int LcOutOrgY;
        public int LcOutOrgZ;
        public int LcOutExtX;
        public int LcOutExtY;
        public int LcOutExtZ;
        public uint LcSensX;
        public uint LcSensY;
        public uint LcSensZ;
        public int LcSysMode;
        public int LcSysOrgX;
        public int LcSysOrgY;
        public int LcSysExtX;
        public int LcSysExtY;
        public uint LcSysSensX;
        public uint LcSysSensY;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct WintabPacket
    {
        public uint PkStatus;
        public uint PkTime;
        public uint PkButtons;
        public int PkX;
        public int PkY;
        public uint PkNormalPressure;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct WinPoint
    {
        public int X;
        public int Y;
    }

    [LibraryImport("user32.dll", StringMarshalling = StringMarshalling.Utf16, SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool SetPropW(nint hwnd, string lpString, nint hData);

    [LibraryImport("user32.dll", StringMarshalling = StringMarshalling.Utf16)]
    private static partial nint RemovePropW(nint hwnd, string lpString);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool ScreenToClient(nint hwnd, ref WinPoint lpPoint);

    [LibraryImport("user32.dll")]
    private static partial int GetSystemMetrics(int nIndex);

    [LibraryImport("kernel32.dll", StringMarshalling = StringMarshalling.Utf16, SetLastError = true)]
    private static partial nint LoadLibraryExW(string lpFileName, nint hFile, uint dwFlags);

    [LibraryImport("kernel32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool FreeLibrary(nint hModule);

    [LibraryImport("kernel32.dll", StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint GetProcAddress(nint hModule, string procName);

    private readonly nint _hwnd;
    private bool _propInstalled;
    private nint _module;
    private nint _hctx;
    private LogContextW _activeCtx;
    private delegate* unmanaged[Stdcall]<nint, int> _wtClose;
    private delegate* unmanaged[Stdcall]<nint, int, nint, int> _wtPacketsGet;
    private delegate* unmanaged[Stdcall]<nint, int, int> _wtOverlap;
    private int _pressureMin;
    private int _pressureMax = 1024;
    private string _activePref = "auto";
    private bool _inContact;
    private readonly WintabPacket[] _packetBuffer = new WintabPacket[64];

    public bool IsWintabActive => _hctx != 0;
    public bool IsInContact => _hctx != 0 && _inContact;

    public WintabTabletService(nint hwnd)
    {
        _hwnd = hwnd;
        if (_hwnd != 0)
        {
            _propInstalled = SetPropW(_hwnd, "MicrosoftTabletPenServiceProperty", (nint)TabletFeedbackMask);
        }
    }

    public void SetBackendPreference(string pref)
    {
        string normalized = string.IsNullOrWhiteSpace(pref) ? "auto" : pref.ToLowerInvariant();
        if (normalized == _activePref)
        {
            return;
        }
        _activePref = normalized;
        if (normalized == "wintab")
        {
            TryOpenWintab();
        }
        else
        {
            CloseWintab();
        }
    }

    public void PollAndDispatch(
        Func<double, double, (bool Inside, double X, double Y)> clientPxToCanvasDip,
        Action<CanvasPointerPacket> dispatchPacket)
    {
        if (_hctx == 0 || _wtPacketsGet == null)
        {
            return;
        }

        int count;
        fixed (WintabPacket* ptr = _packetBuffer)
        {
            count = _wtPacketsGet(_hctx, _packetBuffer.Length, (nint)ptr);
        }
        if (count <= 0)
        {
            return;
        }

        int vLeft = GetSystemMetrics(SmXVirtualScreen);
        int vTop = GetSystemMetrics(SmYVirtualScreen);
        int vWidth = Math.Max(1, GetSystemMetrics(SmCxVirtualScreen));
        int vHeight = Math.Max(1, GetSystemMetrics(SmCyVirtualScreen));

        for (int i = 0; i < count; i++)
        {
            var pkt = _packetBuffer[i];
            var (screenX, screenY) = MapPacketToScreenPixels(pkt.PkX, pkt.PkY, vLeft, vTop, vWidth, vHeight);
            var clientPt = new WinPoint { X = screenX, Y = screenY };
            ScreenToClient(_hwnd, ref clientPt);
            var (inside, cx, cy) = clientPxToCanvasDip(clientPt.X, clientPt.Y);

            bool isEraser = (pkt.PkStatus & TpsInvert) != 0;
            bool tipButton = (pkt.PkButtons & 0x01u) != 0;
            bool barrelButton = (pkt.PkButtons & 0x06u) != 0;
            float span = Math.Max(1f, _pressureMax - _pressureMin);
            float normPressure = Math.Clamp((pkt.PkNormalPressure - _pressureMin) / span, 0f, 1f);
            bool contactNow = tipButton || barrelButton || pkt.PkNormalPressure > (uint)Math.Max(0, _pressureMin);

            var sample = new CanvasPointerSample
            {
                X = cx,
                Y = cy,
                Pressure = normPressure,
                TimestampMs = pkt.PkTime,
                IsPen = true,
                IsEraser = isEraser,
                IsBarrelPressed = barrelButton,
                IsLeftPressed = tipButton || (!barrelButton && contactNow),
                IsRightPressed = barrelButton,
            };

            if (contactNow && !_inContact)
            {
                if (!inside)
                {
                    continue;
                }
                _inContact = true;
                dispatchPacket(new CanvasPointerPacket
                {
                    Kind = CanvasPointerKind.Pressed,
                    PointerId = WintabPointerId,
                    KeyModifiers = VirtualKeyModifiers.None,
                    Current = sample,
                });
            }
            else if (contactNow && _inContact)
            {
                dispatchPacket(new CanvasPointerPacket
                {
                    Kind = CanvasPointerKind.Moved,
                    PointerId = WintabPointerId,
                    KeyModifiers = VirtualKeyModifiers.None,
                    Current = sample,
                });
            }
            else if (!contactNow && _inContact)
            {
                _inContact = false;
                dispatchPacket(new CanvasPointerPacket
                {
                    Kind = CanvasPointerKind.Released,
                    PointerId = WintabPointerId,
                    KeyModifiers = VirtualKeyModifiers.None,
                    Current = sample,
                });
            }
            else if (inside)
            {
                dispatchPacket(new CanvasPointerPacket
                {
                    Kind = CanvasPointerKind.Moved,
                    PointerId = WintabPointerId,
                    KeyModifiers = VirtualKeyModifiers.None,
                    Current = sample,
                });
            }
        }
    }

    private (int ScreenX, int ScreenY) MapPacketToScreenPixels(
        int pkX, int pkY, int vLeft, int vTop, int vWidth, int vHeight)
    {
        int outOrgX = _activeCtx.LcOutOrgX;
        int outOrgY = _activeCtx.LcOutOrgY;
        int outExtX = _activeCtx.LcOutExtX;
        int outExtY = _activeCtx.LcOutExtY;

        if (outExtX == 0 || outExtY == 0)
        {
            return (pkX, pkY);
        }

        int sysOrgX = _activeCtx.LcSysExtX != 0 ? _activeCtx.LcSysOrgX : vLeft;
        int sysOrgY = _activeCtx.LcSysExtY != 0 ? _activeCtx.LcSysOrgY : vTop;
        int sysExtX = _activeCtx.LcSysExtX != 0 ? _activeCtx.LcSysExtX : vWidth;
        int sysExtY = _activeCtx.LcSysExtY != 0 ? _activeCtx.LcSysExtY : vHeight;

        double nx = outExtX > 0
            ? (double)(pkX - outOrgX) / outExtX
            : 1.0 - (double)(pkX - outOrgX) / Math.Abs(outExtX);
        // Wintab with negative LcOutExtY uses top-down Y; positive LcOutExtY is bottom-up.
        double ny = outExtY < 0
            ? (double)(pkY - outOrgY) / Math.Abs(outExtY)
            : 1.0 - (double)(pkY - outOrgY) / outExtY;

        int sx = (int)Math.Round(sysOrgX + Math.Clamp(nx, -0.5, 1.5) * sysExtX);
        int sy = (int)Math.Round(sysOrgY + Math.Clamp(ny, -0.5, 1.5) * sysExtY);
        return (sx, sy);
    }

    public void OnWindowActivated(bool active)
    {
        if (active && _hctx != 0)
        {
            if (_wtOverlap != null) _ = _wtOverlap(_hctx, 1);
        }
        else if (!active)
        {
            _inContact = false;
        }
    }

    private void TryOpenWintab()
    {
        if (_hctx != 0 || _hwnd == 0)
        {
            return;
        }
        try
        {
            _module = LoadLibraryExW("wintab32.dll", 0, LoadLibrarySearchSystem32);
            if (_module == 0)
            {
                return;
            }

            var pInfo = GetProcAddress(_module, "WTInfoW");
            var pOpen = GetProcAddress(_module, "WTOpenW");
            var pGetCtx = GetProcAddress(_module, "WTGetW");
            var pClose = GetProcAddress(_module, "WTClose");
            var pGet = GetProcAddress(_module, "WTPacketsGet");
            var pQSet = GetProcAddress(_module, "WTQueueSizeSet");
            var pOverlap = GetProcAddress(_module, "WTOverlap");
            if (pInfo == 0 || pOpen == 0 || pClose == 0 || pGet == 0)
            {
                CloseWintab();
                return;
            }

            var wtInfo = (delegate* unmanaged[Stdcall]<uint, uint, nint, uint>)pInfo;
            var wtOpen = (delegate* unmanaged[Stdcall]<nint, LogContextW*, int, nint>)pOpen;
            var wtGetCtx = (delegate* unmanaged[Stdcall]<nint, LogContextW*, int>)pGetCtx;
            _wtClose = (delegate* unmanaged[Stdcall]<nint, int>)pClose;
            _wtPacketsGet = (delegate* unmanaged[Stdcall]<nint, int, nint, int>)pGet;
            _wtOverlap = (delegate* unmanaged[Stdcall]<nint, int, int>)pOverlap;

            LogContextW ctx = default;
            if (wtInfo(WtiDefSysCtx, 0, (nint)(&ctx)) == 0)
            {
                CloseWintab();
                return;
            }

            // Explicitly configure top-down Y and virtual-screen mapping matching windows_tablet.rs.
            ctx.LcOptions |= CxoSystem;
            ctx.LcPktData = PktDataMask;
            ctx.LcPktMode = 0;
            ctx.LcMoveMask = PktDataMask;
            ctx.LcBtnDnMask = uint.MaxValue;
            ctx.LcBtnUpMask = uint.MaxValue;
            ctx.LcSysMode = 0;
            ctx.LcSysOrgX = GetSystemMetrics(SmXVirtualScreen);
            ctx.LcSysOrgY = GetSystemMetrics(SmYVirtualScreen);
            ctx.LcSysExtX = Math.Max(1, GetSystemMetrics(SmCxVirtualScreen));
            ctx.LcSysExtY = Math.Max(1, GetSystemMetrics(SmCyVirtualScreen));
            if (ctx.LcInExtX != 0 && ctx.LcInExtY != 0)
            {
                int signX = ctx.LcOutExtX < 0 ? -1 : 1;
                ctx.LcOutOrgX = 0;
                ctx.LcOutOrgY = 0;
                ctx.LcOutExtX = Math.Max(1, Math.Abs(ctx.LcInExtX)) * signX;
                ctx.LcOutExtY = -Math.Max(1, Math.Abs(ctx.LcInExtY));
            }
            else if (ctx.LcOutExtY > 0)
            {
                ctx.LcOutExtY = -ctx.LcOutExtY;
            }

            // Query pressure range from the actual device assigned to this context.
            WtAxis pressureAxis = default;
            uint devCat = WtiDevices + ctx.LcDevice;
            if (wtInfo(devCat, DvcNPressure, (nint)(&pressureAxis)) != 0 && pressureAxis.Max > pressureAxis.Min)
            {
                _pressureMin = pressureAxis.Min;
                _pressureMax = pressureAxis.Max;
            }

            _hctx = wtOpen(_hwnd, &ctx, 1);
            if (_hctx == 0)
            {
                CloseWintab();
                return;
            }

            // Read back the driver's effective live LogContextW so coordinate mapping matches reality.
            LogContextW liveCtx = ctx;
            if (wtGetCtx != null && wtGetCtx(_hctx, &liveCtx) != 0)
            {
                _activeCtx = liveCtx;
            }
            else
            {
                _activeCtx = ctx;
            }

            if (pQSet != 0)
            {
                var wtQueueSizeSet = (delegate* unmanaged[Stdcall]<nint, int, int>)pQSet;
                _ = wtQueueSizeSet(_hctx, 128);
            }
            if (_wtOverlap != null) _ = _wtOverlap(_hctx, 1);
        }
        catch
        {
            CloseWintab();
        }
    }

    private void CloseWintab()
    {
        _inContact = false;
        _activeCtx = default;
        if (_hctx != 0)
        {
            try { if (_wtClose != null) _ = _wtClose(_hctx); } catch { /* ignore */ }
            _hctx = 0;
        }
        _wtClose = null;
        _wtPacketsGet = null;
        _wtOverlap = null;
        if (_module != 0)
        {
            try { FreeLibrary(_module); } catch { /* ignore */ }
            _module = 0;
        }
    }

    public void Dispose()
    {
        CloseWintab();
        if (_propInstalled && _hwnd != 0)
        {
            RemovePropW(_hwnd, "MicrosoftTabletPenServiceProperty");
            _propInstalled = false;
        }
    }
}
