[CmdletBinding()]
param(
    [string]$CacheRoot = '',
    [switch]$Force
)

$ErrorActionPreference = 'Stop'

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoRoot = (Resolve-Path (Join-Path $ScriptDir '..')).Path

$DxcVersion = 'v1.9.2609'
$DxcUrl = 'https://github.com/microsoft/DirectXShaderCompiler/releases/download/v1.9.2609/dxc_2026_09_29.zip'
$DxcSha256 = 'AD31B1FC8443175D204F77A611FDB3EF2EC42759BDC2F1167368DE24A4A7E7F1'

$baseCache = if (-not [string]::IsNullOrWhiteSpace($CacheRoot)) {
    $CacheRoot
} elseif (-not [string]::IsNullOrWhiteSpace($env:SAIER_DXC_CACHE_DIR)) {
    $env:SAIER_DXC_CACHE_DIR
} elseif (-not [string]::IsNullOrWhiteSpace($env:RUNNER_TEMP)) {
    Join-Path $env:RUNNER_TEMP 'saier-dxc-cache'
} else {
    Join-Path $RepoRoot 'target\dxc-cache'
}

$hashPrefix = $DxcSha256.Substring(0, 12).ToLowerInvariant()
$extractDir = Join-Path $baseCache "dxc-$DxcVersion-$hashPrefix"
$zipPath = Join-Path $baseCache "dxc-$DxcVersion.zip"

$entryMap = [ordered]@{
    'bin/x64/dxcompiler.dll' = 'dxcompiler.dll'
    'bin/x64/dxil.dll'       = 'dxil.dll'
    'LICENSE-MS.txt'         = 'LICENSE-DXC-MS.txt'
    'LICENSE-LLVM.txt'       = 'LICENSE-DXC-LLVM.txt'
}

function Test-PeAmd64([string]$Path) {
    $stream = [IO.File]::OpenRead($Path)
    $reader = [IO.BinaryReader]::new($stream)
    try {
        if ($stream.Length -lt 0x40) { return $false }
        if ($reader.ReadUInt16() -ne 0x5A4D) { return $false } # MZ
        $stream.Position = 0x3C
        $peOffset = $reader.ReadUInt32()
        if ($peOffset + 6 -gt $stream.Length) { return $false }
        $stream.Position = $peOffset
        if ($reader.ReadUInt32() -ne 0x4550) { return $false } # PE\0\0
        $machine = $reader.ReadUInt16()
        return $machine -eq 0x8664 # AMD64
    }
    finally {
        $reader.Dispose()
        $stream.Dispose()
    }
}

function Assert-VerifiedDxcDir([string]$Dir) {
    foreach ($name in $entryMap.Values) {
        $full = Join-Path $Dir $name
        if (-not (Test-Path -LiteralPath $full -PathType Leaf) -or (Get-Item -LiteralPath $full).Length -le 0) {
            throw "Missing or empty DXC asset: $full"
        }
    }
    foreach ($dll in @('dxcompiler.dll', 'dxil.dll')) {
        $dllPath = Join-Path $Dir $dll
        if (-not (Test-PeAmd64 $dllPath)) {
            throw "DXC binary is not AMD64 (0x8664): $dllPath"
        }
        $sig = Get-AuthenticodeSignature -LiteralPath $dllPath
        if ($sig.Status -ne 'Valid') {
            throw "DXC Authenticode signature check failed for $dllPath (status=$($sig.Status): $($sig.StatusMessage))"
        }
        $subject = if ($null -ne $sig.SignerCertificate) { $sig.SignerCertificate.Subject } else { '' }
        if ($subject -notmatch 'Microsoft') {
            throw "DXC Authenticode signer is not Microsoft for $dllPath (subject='$subject')"
        }
    }
}

$needsExtract = $Force.IsPresent
if (-not $needsExtract) {
    try {
        Assert-VerifiedDxcDir $extractDir
    }
    catch {
        $needsExtract = $true
    }
}

if ($needsExtract) {
    New-Item -ItemType Directory -Force -Path $baseCache | Out-Null

    $zipValid = $false
    if (-not $Force -and (Test-Path -LiteralPath $zipPath -PathType Leaf)) {
        $existingHash = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToUpperInvariant()
        if ($existingHash -eq $DxcSha256) {
            $zipValid = $true
        } else {
            [Console]::Error.WriteLine("[ensure-merch-dxc] Cached archive hash mismatch ($existingHash); re-downloading.")
            Remove-Item -LiteralPath $zipPath -Force | Out-Null
        }
    }

    if (-not $zipValid) {
        $tmpZip = "$zipPath.part"
        $downloaded = $false
        $lastErr = $null
        for ($attempt = 1; $attempt -le 3; $attempt++) {
            try {
                [Console]::Error.WriteLine("[ensure-merch-dxc] Downloading DXC $DxcVersion (attempt $attempt/3)...")
                if (Test-Path -LiteralPath $tmpZip -PathType Leaf) {
                    Remove-Item -LiteralPath $tmpZip -Force | Out-Null
                }
                Invoke-WebRequest -Uri $DxcUrl -OutFile $tmpZip -UseBasicParsing
                $downloaded = $true
                break
            }
            catch {
                $lastErr = $_
                [Console]::Error.WriteLine("[ensure-merch-dxc] Download attempt $attempt failed: $($_.Exception.Message)")
                if ($attempt -lt 3) {
                    Start-Sleep -Seconds (2 * $attempt)
                }
            }
        }
        if (-not $downloaded) {
            throw "Failed to download DXC $DxcVersion from ${DxcUrl}: $lastErr"
        }
        $actualHash = (Get-FileHash -LiteralPath $tmpZip -Algorithm SHA256).Hash.ToUpperInvariant()
        if ($actualHash -ne $DxcSha256) {
            Remove-Item -LiteralPath $tmpZip -Force -ErrorAction SilentlyContinue | Out-Null
            throw "DXC SHA-256 mismatch for $DxcUrl (expected $DxcSha256, got $actualHash)"
        }
        Move-Item -LiteralPath $tmpZip -Destination $zipPath -Force | Out-Null
    }

    $tmpDir = "$extractDir.tmp-$([Guid]::NewGuid().ToString('N'))"
    New-Item -ItemType Directory -Force -Path $tmpDir | Out-Null
    Add-Type -AssemblyName System.IO.Compression.FileSystem | Out-Null
    $zip = [System.IO.Compression.ZipFile]::OpenRead($zipPath)
    try {
        $lookup = @{}
        foreach ($entry in $zip.Entries) {
            $norm = $entry.FullName.Replace('\', '/')
            if ($entryMap.Contains($norm)) {
                $lookup[$norm] = $entry
            }
        }
        foreach ($key in $entryMap.Keys) {
            if (-not $lookup.ContainsKey($key)) {
                throw "Expected entry '$key' missing from DXC archive $zipPath"
            }
            $dest = Join-Path $tmpDir $entryMap[$key]
            [System.IO.Compression.ZipFileExtensions]::ExtractToFile($lookup[$key], $dest, $true) | Out-Null
        }
    }
    finally {
        $zip.Dispose()
    }

    try {
        Assert-VerifiedDxcDir $tmpDir
    }
    catch {
        Remove-Item -LiteralPath $tmpDir -Recurse -Force -ErrorAction SilentlyContinue | Out-Null
        throw
    }

    if (Test-Path -LiteralPath $extractDir) {
        Remove-Item -LiteralPath $extractDir -Recurse -Force | Out-Null
    }
    Move-Item -LiteralPath $tmpDir -Destination $extractDir -Force | Out-Null
    [Console]::Error.WriteLine("[ensure-merch-dxc] Verified DXC $DxcVersion ready at $extractDir")
}

Write-Output $extractDir
