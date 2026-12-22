# Saier Studio for Windows (WinUI 3 + DX12 SwapChainPanel)

Native Windows 11 desktop shell built with **WinUI 3 (Fluent 2)** and **`saier_studio_ffi.dll`**, sharing the same Rust painting engine and `wgpu` renderer protocol as `apps/macos`.

Design spec: [`docs/design/windows-native.md`](../../docs/design/windows-native.md).

## Prerequisites

- .NET 10 SDK (`dotnet`)
- Rust toolchain (`cargo`) targeting `x86_64-pc-windows-msvc`

## Build & Run

```powershell
# 1. Build the Rust C-ABI DX12 bridge DLL
cargo build -p saier-studio-ffi

# 2. Build the unpackaged WinUI 3 shell (copies saier_studio_ffi.dll automatically)
dotnet build apps/windows/SaierWin.csproj -c Debug -p:Platform=x64

# 3. Launch
.\apps\windows\bin\x64\Debug\net10.0-windows10.0.19041.0\win-x64\SaierWin.exe

# Optional: run isolated headless smoke check against a built/published binary
$env:SAIER_APP_DATA_DIR = "$env:TEMP\saier-smoke-appdata"
$env:SAIER_DISABLE_AUTO_UPDATE = "1"
.\apps\windows\bin\x64\Release\net10.0-windows10.0.19041.0\win-x64\publish\SaierWin.exe --smoke-test --smoke-report "$env:TEMP\saier-smoke-report.json"

# Optional: offline restore or opt-in NativeAOT self-contained packaging
.\scripts\run-windows-native.ps1 -Release -Offline
.\scripts\bundle-windows-native.ps1 -Release -SelfContained -Aot -Zip
```

> NativeAOT (`-Aot`) requires Visual Studio Build Tools with the C++ desktop workload (MSVC linker) on Windows x64. Default release bundles continue to ship `PublishTrimmed=true` until AOT size/startup benchmarks satisfy the graduation threshold in `docs/design/windows-native.md`.
