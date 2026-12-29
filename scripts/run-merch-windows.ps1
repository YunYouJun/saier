[CmdletBinding()]
param(
    [switch]$Release,
    [switch]$NoRun,
    [switch]$NoBuild
)

$ErrorActionPreference = 'Stop'
$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoRoot = (Resolve-Path (Join-Path $ScriptDir '..')).Path
Push-Location $RepoRoot

try {
    $Config = if ($Release) { 'Release' } else { 'Debug' }
    if (-not $NoBuild) {
        $cargoArgs = @('build', '-p', 'saier-merch-ffi')
        if ($Release) { $cargoArgs += '--release' }
        Write-Host "Building saier-merch-ffi ($Config)..."
        & cargo @cargoArgs
        if ($LASTEXITCODE -ne 0) { throw "cargo build -p saier-merch-ffi failed ($LASTEXITCODE)" }

        Write-Host "Building SaierMerchWin ($Config)..."
        & dotnet build 'apps/merch-windows/SaierMerchWin.csproj' -c $Config -p:Platform=x64
        if ($LASTEXITCODE -ne 0) { throw "dotnet build failed ($LASTEXITCODE)" }
    }

    $exePath = Join-Path $RepoRoot "apps\merch-windows\bin\x64\$Config\net10.0-windows10.0.19041.0\win-x64\SaierMerchWin.exe"
    if (-not (Test-Path $exePath)) { throw "Built binary not found: $exePath" }

    $exeDir = Split-Path -Parent $exePath
    $dxcDir = (& (Join-Path $ScriptDir 'ensure-merch-dxc.ps1') | Select-Object -Last 1).Trim()
    foreach ($dxcFile in @('dxcompiler.dll', 'dxil.dll')) {
        Copy-Item -LiteralPath (Join-Path $dxcDir $dxcFile) -Destination (Join-Path $exeDir $dxcFile) -Force
    }

    if (-not $NoRun) {
        Start-Process -FilePath $exePath -WorkingDirectory $exeDir
    }
}
finally {
    Pop-Location
}
