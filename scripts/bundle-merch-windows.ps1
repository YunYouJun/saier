[CmdletBinding()]
param(
    [switch]$Release,
    [switch]$SelfContained,
    [switch]$Zip
)

$ErrorActionPreference = 'Stop'
$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoRoot = (Resolve-Path (Join-Path $ScriptDir '..')).Path
Push-Location $RepoRoot

try {
    $Config = if ($Release) { 'Release' } else { 'Debug' }
    $Profile = if ($Release) { 'release' } else { 'debug' }

    $env:RUSTFLAGS = if ($Release -or $SelfContained) { '-C target-feature=+crt-static' } else { $env:RUSTFLAGS }
    $cargoArgs = @('build', '-p', 'saier-merch-ffi')
    if ($Release) { $cargoArgs += '--release' }
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) { throw "cargo build -p saier-merch-ffi failed ($LASTEXITCODE)" }

    $publishDir = Join-Path $RepoRoot "target\bundle\SaierMerch-win-x64"
    if (Test-Path $publishDir) { Remove-Item -Recurse -Force $publishDir }

    $dotnetArgs = @(
        'publish',
        'apps/merch-windows/SaierMerchWin.csproj',
        '-c', $Config,
        '-r', 'win-x64',
        '-p:Platform=x64',
        "-p:SelfContained=$($SelfContained.IsPresent.ToString().ToLowerInvariant())",
        '-o', $publishDir
    )
    & dotnet @dotnetArgs
    if ($LASTEXITCODE -ne 0) { throw "dotnet publish failed ($LASTEXITCODE)" }

    if ($Zip) {
        $zipPath = Join-Path $RepoRoot "target\bundle\SaierMerch-windows-x86_64.zip"
        if (Test-Path $zipPath) { Remove-Item -Force $zipPath }
        Compress-Archive -Path "$publishDir\*" -DestinationPath $zipPath
        Write-Host "Packaged $zipPath"
    }
    Write-Host "Bundled $publishDir ($Profile)"
}
finally {
    Pop-Location
}
