using System.Runtime.InteropServices;

namespace SaierWin.Interop;

internal readonly record struct SystemMemorySnapshot(
    bool Valid,
    uint MemoryLoadPercent,
    ulong TotalPhysicalBytes,
    ulong AvailablePhysicalBytes);

internal static partial class SystemMemoryInfo
{
    [StructLayout(LayoutKind.Sequential)]
    private struct MemoryStatusEx
    {
        public uint dwLength;
        public uint dwMemoryLoad;
        public ulong ullTotalPhys;
        public ulong ullAvailPhys;
        public ulong ullTotalPageFile;
        public ulong ullAvailPageFile;
        public ulong ullTotalVirtual;
        public ulong ullAvailVirtual;
        public ulong ullAvailExtendedVirtual;
    }

    [LibraryImport("kernel32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool GlobalMemoryStatusEx(ref MemoryStatusEx lpBuffer);

    public static SystemMemorySnapshot Query()
    {
        var status = new MemoryStatusEx
        {
            dwLength = (uint)Marshal.SizeOf<MemoryStatusEx>(),
        };
        if (!GlobalMemoryStatusEx(ref status) || status.ullTotalPhys == 0)
        {
            return default;
        }
        return new SystemMemorySnapshot(
            Valid: true,
            MemoryLoadPercent: status.dwMemoryLoad,
            TotalPhysicalBytes: status.ullTotalPhys,
            AvailablePhysicalBytes: status.ullAvailPhys);
    }
}
