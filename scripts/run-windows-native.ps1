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
    $Profile = if ($Release) { 'release' } else { 'debug' }

    if (-not $NoBuild) {
        $cargoArgs = @('build', '-p', 'saier-studio-ffi')
        if ($Release) {
            $cargoArgs += '--release'
        }
        Write-Host "Building saier-studio-ffi ($Profile)..."
        & cargo @cargoArgs
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build -p saier-studio-ffi failed with exit code $LASTEXITCODE"
        }

        $dotnetArgs = @(
            'build',
            'apps/windows/SaierWin.csproj',
            '-c', $Config,
            '-p:Platform=x64'
        )
        $localNuget = Join-Path $env:USERPROFILE '.nuget\packages'
        if ((Test-Path (Join-Path $localNuget 'microsoft.windowsappsdk.winui')) -and
            (Test-Path (Join-Path $localNuget 'microsoft.windowsappsdk.dwrite')) -and
            (Test-Path (Join-Path $localNuget 'microsoft.windowsappsdk.runtime')) -and
            (Test-Path (Join-Path $localNuget 'microsoft.windows.sdk.buildtools'))) {
            $dotnetArgs += @('--source', $localNuget)
        }
        Write-Host "Building SaierWin ($Config)..."
        & dotnet @dotnetArgs
        if ($LASTEXITCODE -ne 0) {
            throw "dotnet build failed with exit code $LASTEXITCODE"
        }
    }

    $exePath = Join-Path $RepoRoot "apps\windows\bin\x64\$Config\net10.0-windows10.0.19041.0\win-x64\SaierWin.exe"
    if (-not (Test-Path $exePath)) {
        throw "Built binary not found at $exePath"
    }

    if (-not $NoRun) {
        Write-Host "Launching $exePath..."
        Start-Process -FilePath $exePath -WorkingDirectory (Split-Path -Parent $exePath)
    }
}
finally {
    Pop-Location
}
