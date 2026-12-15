[CmdletBinding()]
param(
    [switch]$Release,
    [switch]$Candidate,
    [switch]$NoBuild,
    [switch]$Zip,
    [switch]$Installer,
    [switch]$Run,
    [switch]$PrepareSigning,
    [switch]$UsePreparedBinaries,
    [string]$Version = '',
    [string]$Sdl3Dir = '',
    [string]$Sdl3Version = '3.4.22'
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
    $Profile = if ($Release) { 'release' } else { 'debug' }

    if ([string]::IsNullOrWhiteSpace($Version)) {
        $cargoToml = Get-Content (Join-Path $RepoRoot 'Cargo.toml') -Raw
        if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
            $Version = $Matches[1]
        } else {
            $Version = '0.1.0'
        }
    }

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
    $env:LIB = if ([string]::IsNullOrWhiteSpace($env:LIB)) { $sdlLibDir } else { "$sdlLibDir;$env:LIB" }
    $nativeFlag = "-L native=$sdlLibDir"
    if ([string]::IsNullOrWhiteSpace($env:RUSTFLAGS)) {
        $env:RUSTFLAGS = $nativeFlag
    } elseif ($env:RUSTFLAGS -notlike "*$sdlLibDir*") {
        $env:RUSTFLAGS = "$($env:RUSTFLAGS) $nativeFlag"
    }

    $buildScriptOutDir = $null
    if (-not $NoBuild) {
        $env:SAIER_STUDIO_VERSION = $Version
        $cargoArgs = @('build', '-p', 'saier-studio', '--features', 'desktop', '--bin', 'saier-studio', '--message-format=json-render-diagnostics')
        if ($Release) {
            $cargoArgs += '--release'
        }
        Write-Host "Building saier-studio ($Profile)..."
        & cargo @cargoArgs | ForEach-Object {
            if ($_ -and $_.StartsWith('{')) {
                try {
                    $msg = $_ | ConvertFrom-Json -ErrorAction Stop
                    if ($msg.reason -eq 'build-script-executed' -and $msg.package_id -match '(?:^|[/#])saier-studio(?:[@# ]|$)' -and $msg.out_dir) {
                        $buildScriptOutDir = $msg.out_dir
                    }
                } catch {
                    # Ignore non-JSON lines if any
                }
            }
        }
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build failed with exit code $LASTEXITCODE"
        }
    }

    $targetBinDir = Join-Path $RepoRoot "target\$Profile"
    $exePath = Join-Path $targetBinDir 'saier-studio.exe'
    if (-not (Test-Path $exePath)) {
        throw "Built binary not found at $exePath"
    }

    # Keep SDL3.dll beside target/<profile>/saier-studio.exe so local `cargo run` / `-Run` works immediately.
    Copy-Item -Path $sdlDll -Destination (Join-Path $targetBinDir 'SDL3.dll') -Force

    $distDir = Join-Path $RepoRoot 'dist'
    if ($Candidate) {
        $distDir = Join-Path $distDir "candidate-$(Get-Date -Format yyyyMMdd-HHmmss)-$PID"
        New-Item -ItemType Directory -Path $distDir | Out-Null
    }
    $signingDir = Join-Path $distDir 'signing\desktop'
    $uninstaller = Join-Path $signingDir 'Uninstall.exe'
    $stageDir = Join-Path $distDir 'Saier-Studio-windows-x86_64'
    if ($Zip -or $Installer) {
        if (Test-Path $stageDir) {
            Remove-Item -Recurse -Force $stageDir
        }
        New-Item -ItemType Directory -Force -Path $stageDir | Out-Null

        $appBinary = if ($UsePreparedBinaries) { Join-Path $signingDir 'saier-studio.exe' } else { $exePath }
        Copy-Item -Path $appBinary -Destination (Join-Path $stageDir 'saier-studio.exe') -Force
        # Cargo tests can replace target/release/saier-studio.exe with the headless
        # binary after the desktop build releases its lock. Check the staged copy.
        if ($Release) {
            $reader = [IO.BinaryReader]::new([IO.File]::OpenRead((Join-Path $stageDir 'saier-studio.exe')))
            try {
                $reader.BaseStream.Position = 0x3c
                $peOffset = $reader.ReadUInt32()
                $reader.BaseStream.Position = $peOffset
                if ($reader.ReadUInt32() -ne 0x4550) { throw 'Invalid Windows PE signature' }
                # COFF header + signature (24 bytes), then Subsystem at optional header offset 68.
                $reader.BaseStream.Position = $peOffset + 24 + 68
                if ($reader.ReadUInt16() -ne 2) {
                    throw 'Expected a Windows GUI release binary. Rebuild with the desktop feature before packaging.'
                }
            } finally {
                $reader.Dispose()
            }
        }
        Copy-Item -Path $sdlDll -Destination (Join-Path $stageDir 'SDL3.dll') -Force

        $icoOut = Join-Path $stageDir 'AppIcon.ico'
        $icoSrcPath = $null
        if ($buildScriptOutDir) {
            $iconCandidate = Join-Path $buildScriptOutDir 'AppIcon.ico'
            if (Test-Path $iconCandidate) {
                $icoSrcPath = $iconCandidate
            }
        }
        if (-not $icoSrcPath) {
            $buildRoot = Join-Path $RepoRoot "target\$Profile\build"
            if (Test-Path $buildRoot) {
                $icoSrc = Get-ChildItem -Path $buildRoot -Recurse -Filter 'AppIcon.ico' -File -ErrorAction SilentlyContinue |
                    Where-Object { $_.FullName -match '[/\\]saier-studio[-/\\]' } |
                    Sort-Object LastWriteTime -Descending |
                    Select-Object -First 1
                if ($icoSrc) {
                    $icoSrcPath = $icoSrc.FullName
                }
            }
        }
        if (-not $icoSrcPath) {
            throw "AppIcon.ico not found from cargo OUT_DIR or under target\$Profile\build\. Re-run without -NoBuild to generate it."
        }
        Copy-Item -Path $icoSrcPath -Destination $icoOut -Force

        $readmeContent = @(
            '云绘 · Saier Studio (Windows x64 Desktop Client)'
            "Version: $Version"
            ''
            'Quick Start / 快速开始:'
            '1. Double-click saier-studio.exe (keep SDL3.dll in the same folder).'
            '   双击运行 saier-studio.exe（请保持 SDL3.dll 与主程序在同一目录）。'
            '2. Switch UI language (简体中文 / English) via the top bar badge or Settings popover.'
            '   可通过顶部栏语言按钮或设置面板随时切换 简体中文 / English 界面。'
            '3. Open .saier, .sai2, .saierbrush, .psd, or image files by dragging onto the window or double-clicking in Explorer (single-instance tab routing).'
            '   支持将 .saier / .sai2 工程、.saierbrush 笔刷包、.psd 或图片拖入窗口，或在资源管理器双击自动路由到已打开窗口的新标签页。'
            '4. Press W for Pressure Watercolor. Use light pressure to pick up color, then press harder to apply pigment.'
            '   按 W 选择压感水彩，在已有颜色上轻压取色，逐渐加压上色。'
            ''
            'Homepage & releases / 官网与下载: https://www.yunle.fun/apps/saier'
        )
        [System.IO.File]::WriteAllLines((Join-Path $stageDir 'README.txt'), $readmeContent, [System.Text.UTF8Encoding]::new($false))
        Write-Host "Staged Windows bundle at: $stageDir"
    }

    if ($Zip) {
        $zipOut = Join-Path $distDir 'Saier-Studio-windows-x86_64.zip'
        if (Test-Path $zipOut) {
            Remove-Item -Force $zipOut
        }
        Compress-Archive -Path "$stageDir\*" -DestinationPath $zipOut
        if (-not (Test-Path $zipOut)) {
            throw 'Failed to create Windows zip archive'
        }
        Write-Host "Packaged Windows portable zip: $zipOut"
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
                if (Test-Path $cand) {
                    $makensis = $cand
                    break
                }
            }
        }
        if (-not $makensis) {
            throw 'makensis.exe not found. Install NSIS (e.g. winget install NSIS.NSIS) or run in CI with nsis-dev/setup-nsis.'
        }

        $verCore = ($Version -split '[-+]')[0]
        $verParts = @($verCore.Split('.') | ForEach-Object { [int]($_) })
        while ($verParts.Count -lt 4) {
            $verParts += 0
        }
        $viVersion = ($verParts[0..3] -join '.')

        $nsiPath = Join-Path $ScriptDir 'windows-installer.nsi'
        $installerOut = Join-Path $distDir 'Saier-Studio-windows-x86_64-setup.exe'
        if (Test-Path $installerOut) {
            Remove-Item -Force $installerOut
        }

        # Sign the application and NSIS uninstaller together before creating the final installer.
        $defines = @()
        if ($PrepareSigning) {
            New-Item -ItemType Directory -Force -Path $signingDir | Out-Null
            Remove-Item -LiteralPath $uninstaller -ErrorAction SilentlyContinue
            Copy-Item -LiteralPath $exePath -Destination $signingDir -Force
            $installerOut = Join-Path $distDir 'signing\prepare.exe'
            $defines += "/DEXPORT_UNINSTALLER=$uninstaller"
        } elseif ($UsePreparedBinaries) {
            $defines += "/DIMPORT_UNINSTALLER=$uninstaller"
        }

        & $makensis `
            '/INPUTCHARSET' 'UTF8' `
            "/DAPP_VERSION=$Version" `
            "/DAPP_VI_VERSION=$viVersion" `
            "/DSTAGE_DIR=$stageDir" `
            "/DOUT_FILE=$installerOut" `
            @defines `
            $nsiPath
        if ($LASTEXITCODE -ne 0 -or -not (Test-Path $installerOut)) {
            throw "NSIS installer build failed with exit code $LASTEXITCODE"
        }
        if ($PrepareSigning) {
            Remove-Item -LiteralPath $installerOut
            if (!(Test-Path -LiteralPath $uninstaller -PathType Leaf)) { throw 'NSIS did not export Uninstall.exe' }
        } else {
            Write-Host "Packaged Windows NSIS installer: $installerOut"
        }
    }

    if ($Run) {
        Write-Host "Launching $exePath..."
        & $exePath
    }
}
finally {
    Pop-Location
}
