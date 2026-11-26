<#
.SYNOPSIS
    Runs the C1 performance baseline and measures the harness's peak working set.

.DESCRIPTION
    The Rust harness cannot read its own peak RSS portably, so this wrapper does it the blunt
    way: it runs `perf-baseline` once while sampling `Get-Process -Id <pid>` every 200 ms,
    keeps the largest working set it saw, and then runs the measurement a second time with
    `--rss-peak-mib <peak>` so the number appears in the harness's own JSON.

    Two runs are needed because a process cannot report its own peak after it has exited (and
    sampling from inside the process is exactly what the harness must not do — it would perturb
    the timings it is measuring). The harness's stdout is JSONL, so this script keeps its own
    output on stderr: stdout is *only* the harness report.

    If no sample could be taken, the script prints `rss_peak_mib=null` and passes no
    `--rss-peak-mib`; it never prints `0`, because a zero peak is a fabricated measurement.

    The script exits with the harness's exit code (2 = bad command line, 1 = measurement
    failed, 0 = measured). It never treats "over budget" as failure — the recorder only reports.

.PARAMETER HarnessArgs
    Arguments forwarded verbatim to `perf-baseline` on both runs, e.g.
    `-HarnessArgs --beings,50,--ticks,50` or `./run-baseline.ps1 --beings 50 --ticks 50`.

.EXAMPLE
    pwsh -NoProfile -File tests/performance/run-baseline.ps1

.EXAMPLE
    pwsh -NoProfile -File tests/performance/run-baseline.ps1 --beings 200 --ticks 200 --human
#>
[CmdletBinding()]
param(
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]] $HarnessArgs = @()
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$SampleIntervalMs = 200

function Write-Wrapper {
    param([string] $Message)
    # stderr, so stdout stays pure JSONL from the harness
    [Console]::Error.WriteLine("[run-baseline] $Message")
}

# --- locate the workspace and the binary -------------------------------------------------------

$scriptDirectory = $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($scriptDirectory)) {
    $scriptDirectory = (Get-Location).Path
}
# tests/performance -> tests -> workspace root
$workspaceRoot = Split-Path -Parent (Split-Path -Parent $scriptDirectory)

if (-not $env:CARGO_TARGET_DIR) {
    $env:CARGO_TARGET_DIR = Join-Path $workspaceRoot '.tmp\target-main'
}
$targetDirectory = $env:CARGO_TARGET_DIR
$scratchDirectory = Join-Path $workspaceRoot '.tmp\perf'
if (-not (Test-Path -LiteralPath $scratchDirectory)) {
    New-Item -ItemType Directory -Path $scratchDirectory -Force | Out-Null
}

$cargoArguments = @('build', '--quiet', '--release', '-p', 'perf-baseline')
Write-Wrapper "building: cargo $($cargoArguments -join ' ') (CARGO_TARGET_DIR=$targetDirectory)"
& cargo @cargoArguments
if ($LASTEXITCODE -ne 0) {
    Write-Wrapper "cargo build failed with exit code $LASTEXITCODE"
    exit $LASTEXITCODE
}

$executable = Join-Path $targetDirectory 'release\perf-baseline.exe'
if (-not (Test-Path -LiteralPath $executable)) {
    Write-Wrapper "the built harness was not found at $executable"
    exit 1
}

# --- phase 1: sampling run ---------------------------------------------------------------------

$sampleStdout = Join-Path $scratchDirectory ("wrapper-sampling-{0}.out" -f $PID)
$sampleStderr = Join-Path $scratchDirectory ("wrapper-sampling-{0}.err" -f $PID)

$peakBytes = [int64] 0
$sampleCount = 0
$samplingFailed = $false

Write-Wrapper "phase 1/2: sampling the working set every ${SampleIntervalMs} ms"
try {
    $process = Start-Process -FilePath $executable -ArgumentList $HarnessArgs `
        -NoNewWindow -PassThru `
        -RedirectStandardOutput $sampleStdout -RedirectStandardError $sampleStderr
    while ($true) {
        try {
            if ($process.HasExited) { break }
        }
        catch {
            break
        }
        try {
            $sampled = Get-Process -Id $process.Id -ErrorAction Stop
            $workingSet = [int64] $sampled.WorkingSet64
            $sampleCount++
            if ($workingSet -gt $peakBytes) { $peakBytes = $workingSet }
        }
        catch {
            # The process may exit between HasExited and Get-Process; that is not a failure,
            # it just means this interval has no sample.
        }
        Start-Sleep -Milliseconds $SampleIntervalMs
    }
    $process.WaitForExit()
    $samplingExitCode = $process.ExitCode
}
catch {
    $samplingFailed = $true
    $samplingExitCode = 1
    Write-Wrapper "sampling run failed: $($_.Exception.Message)"
}

if (Test-Path -LiteralPath $sampleStderr) {
    $diagnostics = Get-Content -LiteralPath $sampleStderr -ErrorAction SilentlyContinue
    if ($diagnostics) {
        foreach ($line in $diagnostics) { Write-Wrapper "harness(stderr): $line" }
    }
}
Remove-Item -LiteralPath $sampleStdout, $sampleStderr -ErrorAction SilentlyContinue

if (-not $samplingFailed -and $samplingExitCode -ne 0) {
    Write-Wrapper "the sampling run exited with code $samplingExitCode; forwarding it"
    exit $samplingExitCode
}

# --- the peak, or an honest null ---------------------------------------------------------------

$peakMiB = $null
if ($sampleCount -gt 0 -and $peakBytes -gt 0) {
    $peakMiB = [math]::Round($peakBytes / 1MB, 3)
    Write-Wrapper ("samples={0} rss_peak_mib={1}" -f $sampleCount, $peakMiB)
}
else {
    Write-Wrapper ("samples={0} rss_peak_mib=null (no working-set sample could be taken)" -f $sampleCount)
}

# --- phase 2: reporting run --------------------------------------------------------------------

$reportArguments = @($HarnessArgs)
if ($null -ne $peakMiB) {
    $reportArguments += @('--rss-peak-mib', [string] $peakMiB)
}
Write-Wrapper "phase 2/2: reporting run (stdout is the harness JSONL)"
& $executable @reportArguments
$harnessExitCode = $LASTEXITCODE

if ($null -ne $peakMiB) {
    Write-Wrapper ("summary: rss_peak_mib={0} samples={1} exit={2}" -f $peakMiB, $sampleCount, $harnessExitCode)
}
else {
    Write-Wrapper ("summary: rss_peak_mib=null samples={0} exit={1}" -f $sampleCount, $harnessExitCode)
}

exit $harnessExitCode