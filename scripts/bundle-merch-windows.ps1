[CmdletBinding()]
param(
    [switch]$Release,
    [switch]$NoBuild,
    [switch]$SelfContained,
    [switch]$NoTrim,
    [switch]$Zip,
    [switch]$Installer,
    [switch]$PrepareSigning,
    [switch]$UsePreparedBinaries,
    [string]$Version = ''
)

$ErrorActionPreference = 'Stop'
$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoRoot = (Resolve-Path (Join-Path $ScriptDir '..')).Path
Push-Location $RepoRoot

$prevRustflags = $env:RUSTFLAGS
try {
    if ($PrepareSigning -and (!$Installer -or $Zip -or $UsePreparedBinaries)) {
        throw 'Use -PrepareSigning with -Installer only'
    }
    if ($UsePreparedBinaries -and (!$NoBuild -or !$Installer)) {
        throw 'Use -UsePreparedBinaries with -NoBuild -Installer'
    }

    $Config = if ($Release) { 'Release' } else { 'Debug' }
    $Profile = if ($Release) { 'release' } else { 'debug' }

    if ([string]::IsNullOrWhiteSpace($Version)) {
        $cargoToml = Get-Content (Join-Path $RepoRoot 'Cargo.toml') -Raw
        if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
            $Version = $Matches[1]
        } else {
            $Version = '0.1.0'
        }
    }
    $verCore = ($Version -split '[-+]')[0]

    $rawOutDir = Join-Path $RepoRoot "apps\merch-windows\bin\x64\$Config\net10.0-windows10.0.19041.0\win-x64"
    $publishDir = Join-Path $rawOutDir 'publish'

    if (-not $NoBuild) {
        $useStaticCrt = $Release -or $SelfContained
        if ($useStaticCrt) {
            if ([string]::IsNullOrWhiteSpace($env:RUSTFLAGS)) {
                $env:RUSTFLAGS = '-C target-feature=+crt-static'
            } elseif ($env:RUSTFLAGS -notmatch '(^|\s)target-feature=[^\s]*\+crt-static') {
                $env:RUSTFLAGS = "$($env:RUSTFLAGS) -C target-feature=+crt-static"
            }
        }
        $cargoArgs = @('build', '-p', 'saier-merch-ffi')
        if ($Release) { $cargoArgs += '--release' }
        Write-Host "Building saier-merch-ffi ($Profile, staticCrt=$useStaticCrt)..."
        & cargo @cargoArgs
        if ($LASTEXITCODE -ne 0) { throw "cargo build -p saier-merch-ffi failed ($LASTEXITCODE)" }

        if (Test-Path $publishDir) { Remove-Item -Recurse -Force $publishDir }

        $useTrim = $Release -and $SelfContained -and (-not $NoTrim)
        $dotnetArgs = @(
            'publish',
            'apps/merch-windows/SaierMerchWin.csproj',
            '-c', $Config,
            '-r', 'win-x64',
            '-p:Platform=x64',
            "-p:Version=$verCore",
            "-p:SelfContained=$($SelfContained.IsPresent.ToString().ToLowerInvariant())",
            '-o', $publishDir
        )
        if ($useTrim) {
            $dotnetArgs += '-p:PublishTrimmed=true'
        }
        Write-Host "Publishing SaierMerchWin ($Config, SelfContained=$SelfContained, Trimmed=$useTrim, Version=$Version)..."
        & dotnet @dotnetArgs
        if ($LASTEXITCODE -ne 0) { throw "dotnet publish failed ($LASTEXITCODE)" }

        # Ensure required WinUI 3 XBF/PRI assets are copied into the flat publish directory.
        foreach ($xamlAsset in @('SaierMerchWin.pri', 'App.xbf', 'MainWindow.xbf')) {
            $pubAsset = Join-Path $publishDir $xamlAsset
            if (-not (Test-Path -LiteralPath $pubAsset -PathType Leaf)) {
                $parentAsset = Join-Path $rawOutDir $xamlAsset
                if (Test-Path -LiteralPath $parentAsset -PathType Leaf) {
                    Copy-Item -LiteralPath $parentAsset -Destination $pubAsset -Force
                } else {
                    throw "Required WinUI 3 asset missing from publish output and build dir: $xamlAsset"
                }
            }
        }
    }

    $exePath = Join-Path $publishDir 'SaierMerchWin.exe'
    $ffiDll = Join-Path $publishDir 'saier_merch_ffi.dll'
    if (-not (Test-Path -LiteralPath $exePath -PathType Leaf)) {
        throw "Built SaierMerchWin binary not found at $exePath"
    }
    if (-not (Test-Path -LiteralPath $ffiDll -PathType Leaf)) {
        $fallbackFfi = Join-Path $RepoRoot "target\$Profile\saier_merch_ffi.dll"
        if (Test-Path -LiteralPath $fallbackFfi -PathType Leaf) {
            Copy-Item -LiteralPath $fallbackFfi -Destination $ffiDll -Force
        } else {
            throw "saier_merch_ffi.dll not found at $ffiDll or $fallbackFfi"
        }
    }

    # Verify Release executable targets Windows GUI subsystem (2).
    if ($Release) {
        $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($exePath))
        try {
            $reader.BaseStream.Position = 0x3c
            $peOffset = $reader.ReadUInt32()
            $reader.BaseStream.Position = $peOffset
            if ($reader.ReadUInt32() -ne 0x4550) { throw 'Invalid PE signature in SaierMerchWin.exe' }
            $reader.BaseStream.Position = $peOffset + 24 + 68
            if ($reader.ReadUInt16() -ne 2) {
                throw 'Expected Windows GUI subsystem (2) binary for SaierMerchWin.exe'
            }
        } finally {
            $reader.Dispose()
        }
    }

    $baseName = 'YunMerch-windows-x86_64'
    $distDir = Join-Path $RepoRoot 'dist'
    $signingDir = Join-Path $distDir 'signing\merch-desktop'
    $signingManifestPath = Join-Path $distDir 'signing\merch-desktop-manifest.json'
    $symbolsDir = Join-Path $distDir 'symbols\merch-windows'
    $uninstaller = Join-Path $signingDir 'Uninstall.exe'
    $stageDir = Join-Path $distDir $baseName
    $ownedPeFiles = @('SaierMerchWin.exe', 'SaierMerchWin.dll', 'saier_merch_ffi.dll')

    if ($Release) {
        $pubPdb = Join-Path $publishDir 'SaierMerchWin.pdb'
        if (Test-Path -LiteralPath $pubPdb -PathType Leaf) {
            New-Item -ItemType Directory -Force -Path $symbolsDir | Out-Null
            Copy-Item -LiteralPath $pubPdb -Destination (Join-Path $symbolsDir 'SaierMerchWin.pdb') -Force
        }
    }

    if (Test-Path $stageDir) { Remove-Item -Recurse -Force $stageDir }
    New-Item -ItemType Directory -Force -Path $stageDir | Out-Null
    Copy-Item -Path (Join-Path $publishDir '*') -Destination $stageDir -Recurse -Force

    # Stage pinned CRT-free Microsoft DXC (dxcompiler.dll + dxil.dll) and licenses
    # for both -PrepareSigning and -NoBuild -UsePreparedBinaries so releases never
    # fall back to legacy FXC (d3dcompiler_47.dll). Keep Microsoft DLLs outside $ownedPeFiles.
    $dxcDir = (& (Join-Path $ScriptDir 'ensure-merch-dxc.ps1') | Select-Object -Last 1).Trim()
    foreach ($dxcFile in @('dxcompiler.dll', 'dxil.dll', 'LICENSE-DXC-MS.txt', 'LICENSE-DXC-LLVM.txt')) {
        $srcDxc = Join-Path $dxcDir $dxcFile
        if (-not (Test-Path -LiteralPath $srcDxc -PathType Leaf)) {
            throw "Missing verified DXC asset: $srcDxc"
        }
        Copy-Item -LiteralPath $srcDxc -Destination (Join-Path $stageDir $dxcFile) -Force
    }

    if ($UsePreparedBinaries) {
        if (-not (Test-Path -LiteralPath $signingManifestPath -PathType Leaf)) {
            throw "Prepared signing manifest missing: $signingManifestPath"
        }
        $manifest = Get-Content -LiteralPath $signingManifestPath -Raw | ConvertFrom-Json
        if ($manifest.version -ne $Version -or (($manifest.files -join ',') -ne ($ownedPeFiles -join ','))) {
            throw "Prepared signing manifest mismatch at $signingManifestPath (expected version=$Version files=$($ownedPeFiles -join ','))"
        }
        foreach ($pe in $ownedPeFiles) {
            $signedCandidate = Join-Path $signingDir $pe
            if (-not (Test-Path -LiteralPath $signedCandidate -PathType Leaf)) {
                throw "Prepared signing binary missing: $signedCandidate"
            }
            Copy-Item -LiteralPath $signedCandidate -Destination (Join-Path $stageDir $pe) -Force
        }
    }

    $icoOut = Join-Path $stageDir 'AppIcon.ico'
    if (-not (Test-Path -LiteralPath $icoOut -PathType Leaf)) {
        $repoIco = Join-Path $RepoRoot 'apps\merch-windows\Assets\AppIcon.ico'
        if (Test-Path -LiteralPath $repoIco -PathType Leaf) {
            Copy-Item -LiteralPath $repoIco -Destination $icoOut -Force
        }
    }

    if ($Release) {
        Get-ChildItem -LiteralPath $stageDir -Recurse -File -Filter '*.pdb' |
            Remove-Item -Force -ErrorAction Stop
        $leftoverPdbs = @(Get-ChildItem -LiteralPath $stageDir -Recurse -File -Filter '*.pdb')
        if ($leftoverPdbs.Count -gt 0) {
            throw "Failed to strip PDB files from staged package: $($leftoverPdbs.FullName -join ', ')"
        }
        foreach ($diagPattern in @('createdump.exe', 'mscordaccore*.dll', 'mscordbi.dll', 'Microsoft.DiaSymReader.Native.amd64.dll', 'clrgcexp.dll', 'clretwrc.dll', 'msquic.dll')) {
            Get-ChildItem -LiteralPath $stageDir -File -Filter $diagPattern -ErrorAction SilentlyContinue |
                Remove-Item -Force -ErrorAction SilentlyContinue
        }

        $keptLocales = @('en-US', 'en', 'zh-CN', 'zh-Hans')
        Get-ChildItem -LiteralPath $stageDir -Directory | ForEach-Object {
            if ($_.Name -match '^[a-z]{2,3}(-[A-Za-z0-9]+)+$' -and ($keptLocales -notcontains $_.Name)) {
                Remove-Item -LiteralPath $_.FullName -Recurse -Force
            }
        }

        $dupIco = Join-Path $stageDir 'Assets\AppIcon.ico'
        if (Test-Path -LiteralPath $dupIco -PathType Leaf) {
            Remove-Item -LiteralPath $dupIco -Force
        }
    }

    $runtimeNote = if ($SelfContained) {
        'Self-contained build: includes .NET Runtime and Windows App SDK (no prerequisites required).'
    } else {
        'Framework-dependent build: requires .NET 10 Desktop Runtime (x64).'
    }
    $readmeContent = @(
        '云打样 · YunMerch (Windows x64 Native WinUI 3 + DX12)'
        "Version: $Version"
        $runtimeNote
        ''
        'Quick Start / 快速开始:'
        '1. Run SaierMerchWin.exe (keep saier_merch_ffi.dll and all runtime files in the same folder).'
        '   双击运行 SaierMerchWin.exe（请保持 saier_merch_ffi.dll 及全部运行库与主程序在同一目录）。'
        '2. Supports drag-and-drop and single-instance launch for .saiermerch projects and PNG/JPG/WebP images.'
        '   支持拖入或双击打开 .saiermerch 工程文件与 PNG/JPG/WebP 图片（自动路由至已有窗口）。'
        ''
        'Homepage / 官网与下载: https://www.yunle.fun/apps/yunmerch'
        'Web Trial / 在线试玩: https://saier.yunle.fun/merch/'
    )
    [System.IO.File]::WriteAllLines((Join-Path $stageDir 'README.txt'), $readmeContent, [System.Text.UTF8Encoding]::new($false))

    foreach ($req in @(
        'SaierMerchWin.exe',
        'SaierMerchWin.pri',
        'App.xbf',
        'MainWindow.xbf',
        'saier_merch_ffi.dll',
        'dxcompiler.dll',
        'dxil.dll',
        'LICENSE-DXC-MS.txt',
        'LICENSE-DXC-LLVM.txt',
        'AppIcon.ico',
        'AppLogo.png',
        'README.txt',
        'Assets\DemoArt\yun-alpha-compressed.webp',
        'Assets\DemoArt\yun-good-alpha-compressed.png',
        'Assets\DemoArt\yun-good-with-bg.jpg'
    )) {
        if (-not (Test-Path -LiteralPath (Join-Path $stageDir $req) -PathType Leaf)) {
            throw "Required bundle asset missing: $req"
        }
    }
    Write-Host "Staged YunMerch WinUI 3 bundle at: $stageDir"

    if ($Zip) {
        $zipOut = Join-Path $distDir "$baseName.zip"
        if (Test-Path $zipOut) { Remove-Item -Force $zipOut }
        $sevenZip = Get-Command '7z.exe', '7z' -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty Source
        if (-not $sevenZip -and (Test-Path 'C:\Program Files\7-Zip\7z.exe')) {
            $sevenZip = 'C:\Program Files\7-Zip\7z.exe'
        }
        if ($sevenZip) {
            & $sevenZip 'a' '-tzip' '-mx=9' $zipOut "$stageDir\*" | Out-Null
            if ($LASTEXITCODE -ne 0) {
                throw "7z failed to create Windows zip archive at $zipOut (exit code $LASTEXITCODE)"
            }
        } else {
            Add-Type -AssemblyName System.IO.Compression.FileSystem
            [System.IO.Compression.ZipFile]::CreateFromDirectory(
                $stageDir,
                $zipOut,
                [System.IO.Compression.CompressionLevel]::SmallestSize,
                $false
            )
        }
        if (-not (Test-Path -LiteralPath $zipOut -PathType Leaf)) {
            throw "Failed to create Windows zip archive at $zipOut"
        }
        Write-Host "Packaged YunMerch portable zip: $zipOut"
    }

    if ($Installer) {
        $makensis = Get-Command 'makensis.exe' -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source
        if (-not $makensis) {
            foreach ($cand in @(
                'C:\Program Files (x86)\NSIS\makensis.exe',
                'C:\Program Files\NSIS\makensis.exe',
                'C:\ProgramData\chocolatey\bin\makensis.exe',
                (Join-Path $env:USERPROFILE 'scoop\shims\makensis.exe')
            )) {
                if (Test-Path $cand) { $makensis = $cand; break }
            }
        }
        if (-not $makensis) {
            throw 'makensis.exe not found. Install NSIS (e.g. winget install NSIS.NSIS) or run in CI with choco install nsis.'
        }

        $verParts = @($verCore.Split('.') | ForEach-Object { [int]($_) })
        while ($verParts.Count -lt 4) { $verParts += 0 }
        $viVersion = ($verParts[0..3] -join '.')

        $uninstListPath = Join-Path $distDir 'merch-uninstall-files.nsh'
        $allFiles = Get-ChildItem -LiteralPath $stageDir -Recurse -File | Sort-Object FullName
        $allDirs = Get-ChildItem -LiteralPath $stageDir -Recurse -Directory | Sort-Object { $_.FullName.Length } -Descending
        $uninstLines = [System.Collections.Generic.List[string]]::new()
        foreach ($f in $allFiles) {
            $rel = $f.FullName.Substring($stageDir.Length).TrimStart('\')
            $uninstLines.Add("Delete `"`$INSTDIR\$rel`"")
        }
        foreach ($d in $allDirs) {
            $rel = $d.FullName.Substring($stageDir.Length).TrimStart('\')
            $uninstLines.Add("RMDir `"`$INSTDIR\$rel`"")
        }
        [System.IO.File]::WriteAllLines($uninstListPath, $uninstLines, [System.Text.UTF8Encoding]::new($false))

        $nsiPath = Join-Path $ScriptDir 'windows-merch-installer.nsi'
        $installerOut = Join-Path $distDir "$baseName-setup.exe"
        if (Test-Path $installerOut) { Remove-Item -Force $installerOut }

        $defines = @()
        if ($PrepareSigning) {
            if (Test-Path $signingDir) { Remove-Item -Recurse -Force $signingDir }
            if (Test-Path -LiteralPath $signingManifestPath -PathType Leaf) {
                Remove-Item -LiteralPath $signingManifestPath -Force
            }
            New-Item -ItemType Directory -Force -Path $signingDir | Out-Null
            foreach ($pe in $ownedPeFiles) {
                $src = Join-Path $stageDir $pe
                if (Test-Path -LiteralPath $src -PathType Leaf) {
                    Copy-Item -LiteralPath $src -Destination (Join-Path $signingDir $pe) -Force
                }
            }
            $manifestObj = [ordered]@{
                version = $Version
                files = $ownedPeFiles
            }
            $manifestJson = $manifestObj | ConvertTo-Json -Depth 3
            [System.IO.File]::WriteAllText($signingManifestPath, $manifestJson, [System.Text.UTF8Encoding]::new($false))
            $installerOut = Join-Path $distDir 'signing\merch-prepare.exe'
            $defines += "/DEXPORT_UNINSTALLER=$uninstaller"
        } elseif ($UsePreparedBinaries) {
            if (-not (Test-Path -LiteralPath $uninstaller -PathType Leaf)) {
                throw "Prepared Uninstall.exe missing at $uninstaller"
            }
            $defines += "/DIMPORT_UNINSTALLER=$uninstaller"
        }

        try {
            & $makensis `
                '/INPUTCHARSET' 'UTF8' `
                "/DAPP_VERSION=$Version" `
                "/DAPP_VI_VERSION=$viVersion" `
                "/DSTAGE_DIR=$stageDir" `
                "/DOUT_FILE=$installerOut" `
                "/DUNINSTALL_LIST=$uninstListPath" `
                @defines `
                $nsiPath
            if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $installerOut -PathType Leaf)) {
                throw "YunMerch NSIS installer build failed with exit code $LASTEXITCODE"
            }
            if ($PrepareSigning) {
                Remove-Item -LiteralPath $installerOut -Force
                if (-not (Test-Path -LiteralPath $uninstaller -PathType Leaf)) {
                    throw 'NSIS did not export Uninstall.exe'
                }
                Write-Host "Prepared signing inputs at: $signingDir"
            } else {
                Write-Host "Packaged YunMerch NSIS installer: $installerOut"
            }
        }
        finally {
            Remove-Item -LiteralPath $uninstListPath -Force -ErrorAction SilentlyContinue
        }
    }
}
finally {
    if ($null -eq $prevRustflags) {
        Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue
    } else {
        $env:RUSTFLAGS = $prevRustflags
    }
    Pop-Location
}
