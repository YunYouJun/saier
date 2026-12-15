[CmdletBinding()]
param(
    [switch]$SkipClippy,
    [switch]$IncludeGpu,
    [string]$Sdl3Dir = '',
    [string]$Sdl3Version = '3.4.22'
)

$ErrorActionPreference = 'Stop'

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoRoot = (Resolve-Path (Join-Path $ScriptDir '..')).Path
Push-Location $RepoRoot

try {
    function Find-Sdl3LibDir {
        param([string]$Root)
        if ([string]::IsNullOrWhiteSpace($Root) -or -not (Test-Path $Root)) {
            return $null
        }
        $lib = Get-ChildItem -Path $Root -Recurse -Filter 'SDL3.lib' -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -match '[/\\]lib[/\\]x64[/\\]SDL3\.lib$' } |
            Select-Object -First 1
        if ($lib) {
            return $lib.Directory.FullName
        }
        $direct = Join-Path $Root 'SDL3.lib'
        if (Test-Path $direct) {
            return (Resolve-Path $Root).Path
        }
        return $null
    }

    function Invoke-CargoStep {
        param(
            [string]$Label,
            [string[]]$CargoArgs
        )
        Write-Host "==> $Label"
        & cargo @CargoArgs
        if ($LASTEXITCODE -ne 0) {
            throw "Step '$Label' failed with exit code $LASTEXITCODE"
        }
    }

    $sdlCacheRoot = Join-Path $RepoRoot 'target\sdl3-vc'
    $sdlLibDir = Find-Sdl3LibDir -Root $Sdl3Dir
    if (-not $sdlLibDir) {
        $sdlLibDir = Find-Sdl3LibDir -Root $env:SDL3_DIR
    }
    if (-not $sdlLibDir) {
        $sdlLibDir = Find-Sdl3LibDir -Root $sdlCacheRoot
    }

    if (-not $sdlLibDir) {
        New-Item -ItemType Directory -Force -Path $sdlCacheRoot | Out-Null
        $zipUrl = "https://github.com/libsdl-org/SDL/releases/download/release-$Sdl3Version/SDL3-devel-$Sdl3Version-VC.zip"

        $zipPath = Join-Path $sdlCacheRoot 'sdl3-vc.zip'
        Write-Host "Downloading SDL3 VC package: $zipUrl"
        Invoke-WebRequest -Uri $zipUrl -OutFile $zipPath
        Expand-Archive -Path $zipPath -DestinationPath $sdlCacheRoot -Force
        Remove-Item -Force $zipPath -ErrorAction SilentlyContinue

        $sdlLibDir = Find-Sdl3LibDir -Root $sdlCacheRoot
        if (-not $sdlLibDir) {
            throw "Could not find lib\x64\SDL3.lib inside downloaded SDL3 VC archive at $sdlCacheRoot"
        }
    }

    $sdlDll = Join-Path $sdlLibDir 'SDL3.dll'
    if (-not (Test-Path $sdlDll)) {
        throw "SDL3.dll missing beside $sdlLibDir"
    }

    Write-Host "Using SDL3 MSVC libs: $sdlLibDir"
    if ([string]::IsNullOrWhiteSpace($env:LIB)) {
        $env:LIB = $sdlLibDir
    } elseif (-not ($env:LIB.Split(';') -contains $sdlLibDir)) {
        $env:LIB = "$sdlLibDir;$env:LIB"
    }
    $nativeFlag = "-L native=$sdlLibDir"
    if ([string]::IsNullOrWhiteSpace($env:RUSTFLAGS)) {
        $env:RUSTFLAGS = $nativeFlag
    } elseif ($env:RUSTFLAGS -notlike "*$sdlLibDir*") {
        $env:RUSTFLAGS = "$($env:RUSTFLAGS) $nativeFlag"
    }
    if ([string]::IsNullOrWhiteSpace($env:PATH)) {
        $env:PATH = $sdlLibDir
    } elseif (-not ($env:PATH.Split(';') -contains $sdlLibDir)) {
        $env:PATH = "$sdlLibDir;$env:PATH"
    }

    if (-not $SkipClippy) {
        Invoke-CargoStep -Label 'Clippy (saier-studio --features desktop)' -CargoArgs @(
            'clippy', '-p', 'saier-studio', '--features', 'desktop', '--all-targets', '--', '-D', 'warnings'
        )
    }

    Invoke-CargoStep -Label 'Storage hard-link & atomic tests (saier-storage)' -CargoArgs @(
        'test', '-p', 'saier-storage', '--test', 'storage_tests'
    )

    Invoke-CargoStep -Label 'MediaFoundation MP4 & timelapse tests (saier-timelapse)' -CargoArgs @(
        'test', '-p', 'saier-timelapse', '--tests'
    )

    Invoke-CargoStep -Label 'Desktop unit & Win32 host tests (saier-studio --lib --bins)' -CargoArgs @(
        'test', '-p', 'saier-studio', '--features', 'desktop', '--lib', '--bins'
    )

    # Discover new integration suites automatically. GPU benchmarks require a real adapter.
    $integrationArgs = @('test', '-p', 'saier-studio', '--features', 'desktop')
    Get-ChildItem -Path 'crates/saier-studio/tests' -File -Filter '*.rs' |
        Where-Object { $_.BaseName -ne 'perf_tests' } |
        Sort-Object Name |
        ForEach-Object { $integrationArgs += @('--test', $_.BaseName) }
    # Several suites construct hardware devices. Avoid concurrent driver initialization
    # on high-core-count Windows hosts while respecting explicit test runner settings.
    if (-not $env:RUST_TEST_THREADS) { $integrationArgs += @('--', '--test-threads=2') }
    Invoke-CargoStep -Label 'Desktop integration tests (saier-studio)' -CargoArgs $integrationArgs

    if ($IncludeGpu) {
        Invoke-CargoStep -Label 'GPU parity tests (saier-gpu)' -CargoArgs @(
            'test', '-p', 'saier-gpu', '--tests'
        )

        Invoke-CargoStep -Label 'Studio GPU & hot-path perf tests (saier-studio)' -CargoArgs @(
            'test', '-p', 'saier-studio', '--features', 'desktop', '--test', 'perf_tests', '--', '--nocapture'
        )
    }

    Write-Host 'All Windows Saier Studio checks passed.'
}
finally {
    Pop-Location
}
