using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;

namespace SaierWin.Interop;

/// <summary>
/// Unmanaged COM proxy for <c>ISwapChainPanelNative</c> that intercepts
/// <c>SetSwapChain</c> calls from <c>wgpu-hal</c> DX12 so we can apply
/// <c>IDXGISwapChain2::SetMatrixTransform</c> with the inverse of the
/// <c>SwapChainPanel</c>'s composition scale under PerMonitorV2 HiDPI.
/// </summary>
internal sealed unsafe class SwapChainPanelDpiProxy
{
    private const int S_OK = 0;
    private const int E_NOINTERFACE = unchecked((int)0x80004002);
    private const int E_POINTER = unchecked((int)0x80004003);
    private const int E_FAIL = unchecked((int)0x80004005);

    private static readonly Guid IidIUnknown = new("00000000-0000-0000-c000-000000000046");
    private static readonly Guid IidSwapChainPanelNative = new("63aad0b8-7c24-40ff-85a8-640d944cc325");
    // Verified in Windows SDK 10.0.26100.0 shared/dxgi1_3.h line 2259.
    private static readonly Guid IidIdxgiSwapChain2 = new("a8be2ac4-199f-4946-b331-79599fb98de7");

    [StructLayout(LayoutKind.Sequential)]
    private struct DxgiMatrix3x2F
    {
        public float M11;
        public float M12;
        public float M21;
        public float M22;
        public float M31;
        public float M32;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct NativeProxy
    {
        public nint* Vtbl;
        public int RefCount;
        public nint StateHandle;
    }

    private static readonly nint* SharedVtbl = CreateVtbl();

    private readonly object _lock = new();
    private nint _realPanelNative;
    private nint _swapChain2;
    private float _scaleX;
    private float _scaleY;

    public nint NativePtr { get; }

    public SwapChainPanelDpiProxy(nint realPanelNative, float scaleX, float scaleY)
    {
        ArgumentOutOfRangeException.ThrowIfEqual(realPanelNative, 0);
        Marshal.AddRef(realPanelNative);
        _realPanelNative = realPanelNative;
        _scaleX = MathF.Max(0.5f, scaleX);
        _scaleY = MathF.Max(0.5f, scaleY);

        var proxy = (NativeProxy*)NativeMemory.Alloc((nuint)sizeof(NativeProxy));
        proxy->Vtbl = SharedVtbl;
        proxy->RefCount = 1;
        proxy->StateHandle = GCHandle.ToIntPtr(GCHandle.Alloc(this));
        NativePtr = (nint)proxy;
    }

    public void UpdateScale(float scaleX, float scaleY)
    {
        lock (_lock)
        {
            _scaleX = MathF.Max(0.5f, scaleX);
            _scaleY = MathF.Max(0.5f, scaleY);
            ApplyMatrixLocked();
        }
    }

    public void ReleaseSwapChain()
    {
        lock (_lock)
        {
            if (_realPanelNative != 0)
            {
                try
                {
                    // Disassociate the DXGI swapchain from the WinUI SwapChainPanel before wgpu drops it.
                    var setSwapChainFn = (delegate* unmanaged[Stdcall]<nint, nint, int>)(*(nint**)_realPanelNative)[3];
                    _ = setSwapChainFn(_realPanelNative, 0);
                }
                catch
                {
                    // Ignore panel teardown errors when the visual tree is already gone.
                }
            }
            if (_swapChain2 != 0)
            {
                Marshal.Release(_swapChain2);
                _swapChain2 = 0;
            }
        }
    }

    private int OnSetSwapChain(nint swapChain)
    {
        lock (_lock)
        {
            if (_realPanelNative == 0)
            {
                return E_FAIL;
            }

            // ISwapChainPanelNative::SetSwapChain is vtable slot 3.
            var setSwapChainFn = (delegate* unmanaged[Stdcall]<nint, nint, int>)(*(nint**)_realPanelNative)[3];
            int hr = setSwapChainFn(_realPanelNative, swapChain);
            if (hr < 0)
            {
                return hr;
            }

            if (_swapChain2 != 0)
            {
                Marshal.Release(_swapChain2);
                _swapChain2 = 0;
            }

            if (swapChain != 0)
            {
                Guid iid = IidIdxgiSwapChain2;
                int qhr = Marshal.QueryInterface(swapChain, in iid, out nint sc2);
                if (qhr >= 0 && sc2 != 0)
                {
                    _swapChain2 = sc2;
                    ApplyMatrixLocked();
                }
            }

            return hr;
        }
    }

    private void ApplyMatrixLocked()
    {
        if (_swapChain2 == 0)
        {
            return;
        }

        DxgiMatrix3x2F matrix = new()
        {
            M11 = 1f / _scaleX,
            M12 = 0f,
            M21 = 0f,
            M22 = 1f / _scaleY,
            M31 = 0f,
            M32 = 0f,
        };

        // IDXGISwapChain2::SetMatrixTransform is vtable slot 34 (verified in dxgi1_3.h).
        var setMatrixFn = (delegate* unmanaged[Stdcall]<nint, DxgiMatrix3x2F*, int>)(*(nint**)_swapChain2)[34];
        _ = setMatrixFn(_swapChain2, &matrix);
    }

    private void OnNativeFinalRelease()
    {
        lock (_lock)
        {
            if (_swapChain2 != 0)
            {
                Marshal.Release(_swapChain2);
                _swapChain2 = 0;
            }
            if (_realPanelNative != 0)
            {
                Marshal.Release(_realPanelNative);
                _realPanelNative = 0;
            }
        }
    }

    private static nint* CreateVtbl()
    {
        var vtbl = (nint*)NativeMemory.Alloc((nuint)(4 * sizeof(nint)));
        vtbl[0] = (nint)(delegate* unmanaged[Stdcall]<nint, Guid*, nint*, int>)&QueryInterfaceImpl;
        vtbl[1] = (nint)(delegate* unmanaged[Stdcall]<nint, uint>)&AddRefImpl;
        vtbl[2] = (nint)(delegate* unmanaged[Stdcall]<nint, uint>)&ReleaseImpl;
        vtbl[3] = (nint)(delegate* unmanaged[Stdcall]<nint, nint, int>)&SetSwapChainImpl;
        return vtbl;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvStdcall)])]
    private static int QueryInterfaceImpl(nint self, Guid* riid, nint* ppvObject)
    {
        if (ppvObject is null || riid is null)
        {
            return E_POINTER;
        }

        if (*riid == IidIUnknown || *riid == IidSwapChainPanelNative)
        {
            *ppvObject = self;
            var proxy = (NativeProxy*)self;
            Interlocked.Increment(ref proxy->RefCount);
            return S_OK;
        }

        *ppvObject = 0;
        return E_NOINTERFACE;
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvStdcall)])]
    private static uint AddRefImpl(nint self)
    {
        var proxy = (NativeProxy*)self;
        return (uint)Interlocked.Increment(ref proxy->RefCount);
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvStdcall)])]
    private static uint ReleaseImpl(nint self)
    {
        var proxy = (NativeProxy*)self;
        int remaining = Interlocked.Decrement(ref proxy->RefCount);
        if (remaining == 0)
        {
            nint statePtr = proxy->StateHandle;
            if (statePtr != 0)
            {
                var gc = GCHandle.FromIntPtr(statePtr);
                if (gc.Target is SwapChainPanelDpiProxy state)
                {
                    try
                    {
                        state.OnNativeFinalRelease();
                    }
                    catch
                    {
                        // Never unwind exceptions across unmanaged COM boundary.
                    }
                }
                gc.Free();
            }
            NativeMemory.Free(proxy);
        }
        return (uint)Math.Max(0, remaining);
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvStdcall)])]
    private static int SetSwapChainImpl(nint self, nint swapChain)
    {
        var proxy = (NativeProxy*)self;
        if (proxy->StateHandle == 0)
        {
            return E_FAIL;
        }
        var gc = GCHandle.FromIntPtr(proxy->StateHandle);
        if (gc.Target is not SwapChainPanelDpiProxy state)
        {
            return E_FAIL;
        }
        try
        {
            return state.OnSetSwapChain(swapChain);
        }
        catch
        {
            return E_FAIL;
        }
    }
}
