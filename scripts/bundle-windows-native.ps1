[CmdletBinding()]
param(
    [switch]$Release,
    [switch]$NoBuild,
    [switch]$Zip,
    [switch]$Installer,
    [switch]$SelfContained,
    [switch]$NoTrim,
    [switch]$Aot,
    [switch]$Offline,
    [switch]$CanonicalName,
    [switch]$PrepareSigning,
    [switch]$UsePreparedBinaries,
    [switch]$Run,
    [string]$Version = ''
)

$ErrorActionPreference = 'Stop'

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoRoot = (Resolve-Path (Join-Path $ScriptDir '..')).Path
Push-Location $RepoRoot

try {
    if ($PrepareSigning -and (!$Installer -or $Zip -or $UsePreparedBinaries)) {
        throw 'Use -PrepareSigning with -Installer only'
    }
    if ($UsePreparedBinaries -and (!$NoBuild -or !$Installer)) {
        throw 'Use -UsePreparedBinaries with -NoBuild -Installer'
    }
    if ($Aot -and (-not $Release -or -not $SelfContained)) {
        throw 'Use -Aot with -Release -SelfContained'
    }
    if ($Aot -and $NoTrim) {
        throw 'Cannot combine -Aot with -NoTrim'
    }
    if ($Aot -and $Installer) {
        throw 'Experimental -Aot packaging supports -Zip only until trimmed-to-AOT NSIS migration is implemented'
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

    $flavor = if ($Aot) { 'aot' } else { 'trimmed' }
    $rawOutDir = Join-Path $RepoRoot "apps\windows\bin\x64\$Config\net10.0-windows10.0.19041.0\win-x64"
    $publishDir = Join-Path $rawOutDir $(if ($Aot) { 'publish-aot' } else { 'publish' })

    if (-not $NoBuild) {
        $env:SAIER_STUDIO_VERSION = $Version
        $cargoArgs = @('build', '-p', 'saier-studio-ffi')
        if ($Release) {
            $cargoArgs += '--release'
        }
        $useStaticCrt = $Release -or $SelfContained
        $prevRustflags = $env:RUSTFLAGS
        try {
            if ($useStaticCrt) {
                if ([string]::IsNullOrWhiteSpace($env:RUSTFLAGS)) {
                    $env:RUSTFLAGS = '-C target-feature=+crt-static'
                } elseif ($env:RUSTFLAGS -notmatch '(^|\s)target-feature=[^\s]*\+crt-static') {
                    $env:RUSTFLAGS = "$($env:RUSTFLAGS) -C target-feature=+crt-static"
                }
            }
            Write-Host "Building saier-studio-ffi ($Profile, staticCrt=$useStaticCrt)..."
            & cargo @cargoArgs
            if ($LASTEXITCODE -ne 0) {
                throw "cargo build -p saier-studio-ffi failed with exit code $LASTEXITCODE"
            }
        }
        finally {
            if ($null -eq $prevRustflags) {
                Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue
            } else {
                $env:RUSTFLAGS = $prevRustflags
            }
        }

        $verCore = ($Version -split '[-+]')[0]
        $useTrim = $Release -and $SelfContained -and (-not $NoTrim)
        $dotnetArgs = @(
            'publish',
            'apps/windows/SaierWin.csproj',
            '-c', $Config,
            '-r', 'win-x64',
            '-p:Platform=x64',
            "-p:Version=$verCore",
            "-p:SelfContained=$($SelfContained.IsPresent.ToString().ToLowerInvariant())",
            '-o', $publishDir
        )
        if ($Aot) {
            $dotnetArgs += '-p:PublishAot=true'
        } elseif ($useTrim) {
            $dotnetArgs += '-p:PublishTrimmed=true'
        }
        if ($Offline) {
            $localNuget = Join-Path $env:USERPROFILE '.nuget\packages'
            if (-not (Test-Path $localNuget)) {
                throw "Offline NuGet cache not found at $localNuget"
            }
            $dotnetArgs += @('--source', $localNuget)
        }
        Write-Host "Publishing SaierWin WinUI 3 ($Config, SelfContained=$SelfContained, Flavor=$flavor, Trimmed=$useTrim, Aot=$Aot)..."
        & dotnet @dotnetArgs
        if ($LASTEXITCODE -ne 0) {
            throw "dotnet publish failed with exit code $LASTEXITCODE"
        }

        foreach ($xamlAsset in @('SaierWin.pri', 'App.xbf', 'MainWindow.xbf')) {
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

    $buildOutDir = $publishDir
    $exePath = Join-Path $buildOutDir 'SaierWin.exe'
    $ffiDll = Join-Path $buildOutDir 'saier_studio_ffi.dll'
    if (-not (Test-Path $exePath)) {
        throw "Built SaierWin binary not found at $exePath"
    }
    if (-not (Test-Path $ffiDll)) {
        $fallbackFfi = Join-Path $RepoRoot "target\$Profile\saier_studio_ffi.dll"
        if (Test-Path $fallbackFfi) {
            Copy-Item -Path $fallbackFfi -Destination $ffiDll -Force
        } else {
            throw "saier_studio_ffi.dll not found at $ffiDll or $fallbackFfi"
        }
    }

    # Verify Release executable targets the Windows GUI subsystem (2).
    if ($Release) {
        $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($exePath))
        try {
            $reader.BaseStream.Position = 0x3c
            $peOffset = $reader.ReadUInt32()
            $reader.BaseStream.Position = $peOffset
            if ($reader.ReadUInt32() -ne 0x4550) { throw 'Invalid Windows PE signature in SaierWin.exe' }
            $reader.BaseStream.Position = $peOffset + 24 + 68
            if ($reader.ReadUInt16() -ne 2) {
                throw 'Expected a Windows GUI subsystem (2) binary for SaierWin.exe'
            }
        } finally {
            $reader.Dispose()
        }
    }

    $baseName = if ($CanonicalName) { 'Saier-Studio-windows-x86_64' } else { 'Saier-Studio-WinUI-windows-x86_64' }
    if ($Aot) {
        $baseName = "$baseName-aot"
    }
    $distDir = Join-Path $RepoRoot 'dist'
    $signingDir = Join-Path $distDir $(if ($Aot) { 'signing\desktop-aot' } else { 'signing\desktop' })
    $signingManifestPath = Join-Path $distDir $(if ($Aot) { 'signing\desktop-aot-manifest.json' } else { 'signing\desktop-manifest.json' })
    $symbolsDir = Join-Path $distDir $(if ($Aot) { 'symbols\windows-aot' } else { 'symbols\windows' })
    $uninstaller = Join-Path $signingDir 'Uninstall.exe'
    $stageDir = Join-Path $distDir $baseName
    $ownedPeFiles = if ($Aot) { @('SaierWin.exe', 'saier_studio_ffi.dll') } else { @('SaierWin.exe', 'SaierWin.dll', 'saier_studio_ffi.dll') }

    if ($Release) {
        $pubPdb = Join-Path $publishDir 'SaierWin.pdb'
        if (Test-Path -LiteralPath $pubPdb -PathType Leaf) {
            New-Item -ItemType Directory -Force -Path $symbolsDir | Out-Null
            Copy-Item -LiteralPath $pubPdb -Destination (Join-Path $symbolsDir 'SaierWin.pdb') -Force
        }
    }

    if ($Zip -or $Installer) {
        if (Test-Path $stageDir) {
            Remove-Item -Recurse -Force $stageDir
        }
        New-Item -ItemType Directory -Force -Path $stageDir | Out-Null
        Copy-Item -Path (Join-Path $buildOutDir '*') -Destination $stageDir -Recurse -Force

        if ($UsePreparedBinaries) {
            if (-not (Test-Path -LiteralPath $signingManifestPath -PathType Leaf)) {
                throw "Prepared signing manifest missing: $signingManifestPath"
            }
            $manifest = Get-Content -LiteralPath $signingManifestPath -Raw | ConvertFrom-Json
            if ($manifest.flavor -ne $flavor -or $manifest.version -ne $Version -or (($manifest.files -join ',') -ne ($ownedPeFiles -join ','))) {
                throw "Prepared signing manifest mismatch at $signingManifestPath (expected flavor=$flavor version=$Version files=$($ownedPeFiles -join ','))"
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
        if (-not (Test-Path $icoOut)) {
            $repoIco = Join-Path $RepoRoot 'apps\windows\Assets\AppIcon.ico'
            if (Test-Path $repoIco) {
                Copy-Item -Path $repoIco -Destination $icoOut -Force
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
            $assetsDir = Join-Path $stageDir 'Assets'
            if ((Test-Path -LiteralPath $assetsDir -PathType Container) -and
                ((Get-ChildItem -LiteralPath $assetsDir -Force | Measure-Object).Count -eq 0)) {
                Remove-Item -LiteralPath $assetsDir -Force
            }
        }

        $runtimeNote = if ($SelfContained) {
            'Self-contained build: includes .NET Runtime and Windows App SDK (no prerequisites required).'
        } else {
            'Framework-dependent build: requires .NET 10 Desktop Runtime (x64).'
        }
        $readmeContent = @(
            '云绘 · Saier Studio (Windows x64 Native WinUI 3 + DX12)'
            "Version: $Version"
            $runtimeNote
            ''
            'Quick Start / 快速开始:'
            '1. Run SaierWin.exe (keep saier_studio_ffi.dll and all runtime files in the same folder).'
            '   双击运行 SaierWin.exe（请保持 saier_studio_ffi.dll 及全部运行库与主程序在同一目录）。'
            '2. Supports drag-and-drop and single-instance file launch for .saier, .sai2, .psd, .saierbrush, and images.'
            '   支持拖入或双击打开 .saier / .sai2 / .psd / .saierbrush 与图片文件（自动路由至已有窗口）。'
            ''
            'Homepage & releases / 官网与下载: https://www.yunle.fun/apps/saier'
        )
        [System.IO.File]::WriteAllLines((Join-Path $stageDir 'README.txt'), $readmeContent, [System.Text.UTF8Encoding]::new($false))
        Write-Host "Staged WinUI 3 bundle at: $stageDir"
    }

    if ($Zip) {
        $zipOut = Join-Path $distDir "$baseName.zip"
        if (Test-Path $zipOut) {
            Remove-Item -Force $zipOut
        }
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
        if (-not (Test-Path $zipOut)) {
            throw "Failed to create Windows zip archive at $zipOut"
        }
        Write-Host "Packaged WinUI 3 portable zip: $zipOut"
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
            throw 'makensis.exe not found. Install NSIS (e.g. winget install NSIS.NSIS) or run in CI with nsis-dev/setup-nsis.'
        }

        $verCore = ($Version -split '[-+]')[0]
        $verParts = @($verCore.Split('.') | ForEach-Object { [int]($_) })
        while ($verParts.Count -lt 4) { $verParts += 0 }
        $viVersion = ($verParts[0..3] -join '.')

        $uninstListPath = Join-Path $distDir 'winui-uninstall-files.nsh'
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

        $nsiPath = Join-Path $ScriptDir 'windows-winui-installer.nsi'
        $installerOut = Join-Path $distDir "$baseName-setup.exe"
        if (Test-Path $installerOut) {
            Remove-Item -Force $installerOut
        }

        $defines = @()
        if ($PrepareSigning) {
            if (Test-Path $signingDir) {
                Remove-Item -Recurse -Force $signingDir
            }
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
                flavor = $flavor
                version = $Version
                files = $ownedPeFiles
            }
            $manifestJson = $manifestObj | ConvertTo-Json -Depth 3
            [System.IO.File]::WriteAllText($signingManifestPath, $manifestJson, [System.Text.UTF8Encoding]::new($false))
            $installerOut = Join-Path $distDir $(if ($Aot) { 'signing\prepare-aot.exe' } else { 'signing\prepare.exe' })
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
            if ($LASTEXITCODE -ne 0 -or -not (Test-Path $installerOut)) {
                throw "WinUI 3 NSIS installer build failed with exit code $LASTEXITCODE"
            }
            if ($PrepareSigning) {
                Remove-Item -LiteralPath $installerOut -Force
                if (-not (Test-Path -LiteralPath $uninstaller -PathType Leaf)) {
                    throw 'NSIS did not export Uninstall.exe'
                }
                Write-Host "Prepared signing inputs at: $signingDir"
            } else {
                Write-Host "Packaged WinUI 3 NSIS installer: $installerOut"
            }
        }
        finally {
            Remove-Item -LiteralPath $uninstListPath -Force -ErrorAction SilentlyContinue
        }
    }

    if ($Run) {
        Write-Host "Launching $exePath..."
        Start-Process -FilePath $exePath -WorkingDirectory $buildOutDir
    }
}
finally {
    Pop-Location
}
