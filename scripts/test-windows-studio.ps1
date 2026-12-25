[CmdletBinding()]
param(
    [switch]$SkipClippy,
    [switch]$IncludeGpu
)

$ErrorActionPreference = 'Stop'

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoRoot = (Resolve-Path (Join-Path $ScriptDir '..')).Path
Push-Location $RepoRoot

try {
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

    if (-not $SkipClippy) {
        Invoke-CargoStep -Label 'Clippy (saier-studio)' -CargoArgs @(
            'clippy', '-p', 'saier-studio', '--all-targets', '--', '-D', 'warnings'
        )
    }

    Invoke-CargoStep -Label 'Storage hard-link & atomic tests (saier-storage)' -CargoArgs @(
        'test', '-p', 'saier-storage', '--test', 'storage_tests'
    )

    Invoke-CargoStep -Label 'MediaFoundation MP4 & timelapse tests (saier-timelapse)' -CargoArgs @(
        'test', '-p', 'saier-timelapse', '--tests'
    )

    Invoke-CargoStep -Label 'Studio unit & host tests (saier-studio --lib --bins)' -CargoArgs @(
        'test', '-p', 'saier-studio', '--lib', '--bins'
    )

    # Discover new integration suites automatically. GPU benchmarks require a real adapter.
    $integrationArgs = @('test', '-p', 'saier-studio')
    Get-ChildItem -Path 'crates/saier-studio/tests' -File -Filter '*.rs' |
        Where-Object { $_.BaseName -ne 'perf_tests' } |
        Sort-Object Name |
        ForEach-Object { $integrationArgs += @('--test', $_.BaseName) }
    # Several suites construct hardware devices. Avoid concurrent driver initialization
    # on high-core-count Windows hosts while respecting explicit test runner settings.
    if (-not $env:RUST_TEST_THREADS) { $integrationArgs += @('--', '--test-threads=2') }
    Invoke-CargoStep -Label 'Studio integration tests (saier-studio)' -CargoArgs $integrationArgs

    if ($IncludeGpu) {
        Invoke-CargoStep -Label 'GPU parity tests (saier-gpu)' -CargoArgs @(
            'test', '-p', 'saier-gpu', '--tests'
        )

        Invoke-CargoStep -Label 'Studio GPU & hot-path perf tests (saier-studio)' -CargoArgs @(
            'test', '-p', 'saier-studio', '--test', 'perf_tests', '--', '--nocapture'
        )
    }

    Write-Host 'All Windows Saier Studio checks passed.'
}
finally {
    Pop-Location
}
