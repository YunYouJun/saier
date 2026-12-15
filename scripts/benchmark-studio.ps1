# Run each workload in a fresh process so peak RSS excludes Cargo and earlier cases.
param([ValidateRange(1, 100)][int]$Runs = 3, [switch]$Soak)
$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '..')
try {
    $build = cargo test --locked --release -p saier-studio --test studio_tests --no-run --message-format=json-render-diagnostics
    if ($LASTEXITCODE) { throw 'Studio test build failed' }
    $binary = $build | ConvertFrom-Json | Where-Object {
        $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'studio_tests' -and $_.executable
    } | Select-Object -ExpandProperty executable -Last 1
    if (!$binary) { throw 'Missing studio_tests executable' }

    $cases = if ($Soak) { 'm13_02_long_session' } else { 'm12_08_large_canvas_incremental_draft', 'm13_01_large_canvas_8k' }
    $results = @(foreach ($run in 1..$Runs) {
        foreach ($case in $cases) {
            $info = [Diagnostics.ProcessStartInfo]::new($binary, "--ignored --exact $case --nocapture")
            $info.UseShellExecute = $false
            $info.RedirectStandardOutput = $true
            $process = [Diagnostics.Process]::Start($info)
            try {
                $output = $process.StandardOutput.ReadToEndAsync()
                $peak = 0L
                $timer = [Diagnostics.Stopwatch]::StartNew()
                $trace = [Collections.Generic.List[object]]::new()
                while (!$process.WaitForExit(20)) {
                    $process.Refresh()
                    $peak = [Math]::Max($peak, $process.PeakWorkingSet64)
                    if ($Soak -and $timer.ElapsedMilliseconds -ge $trace.Count * 250) {
                        $trace.Add(@{ ms = $timer.ElapsedMilliseconds; bytes = $process.WorkingSet64 })
                    }
                }
                $log = $output.GetAwaiter().GetResult()
                if ($process.ExitCode -ne 0 -or $log -notmatch '(?m)^SAIER_BENCH (.+)$') {
                    throw "Benchmark $case failed or produced no measurement. $log"
                }
                $row = $Matches[1] | ConvertFrom-Json
                $row | Add-Member run $run
                $row | Add-Member peak_working_set_bytes $peak
                if ($Soak) { $row | Add-Member working_set $trace }
                Write-Host "Run $run $case peak $([math]::Round($peak / 1MB)) MiB"
                $row
            } finally {
                $process.Dispose()
            }
        }
    })
    $report = [ordered]@{
        schema = 2
        revision = git rev-parse HEAD
        dirty = [bool](git status --porcelain)
        os = [Environment]::OSVersion.VersionString
        cpu = $env:PROCESSOR_IDENTIFIER
        rustc = rustc --version
        samples = $results
    }
    $dir = New-Item -ItemType Directory -Force -Path target/studio-bench
    $path = Join-Path $dir.FullName "$(Get-Date -Format yyyyMMdd-HHmmss)-$PID.json"
    $report | ConvertTo-Json -Depth 6 | Set-Content -Encoding utf8 $path
    Write-Host "Report saved to $path"
} finally {
    Pop-Location
}
