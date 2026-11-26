# perf-baseline 批次 measurement gate: coverage matrix + a same-machine release A/B.
#
# Run through `just test-performance`. Not part of `verify` (several minutes, two optimised
# profiles). Raw JSONL stays under .tmp/perf-gate/ and is not committed; the summary that is
# committed lives in jobs/perf-baseline-w0-w1-w2/evidence/.
#
# It measures, it does not judge: an over-budget stage keeps exit 0, exactly like the harness
# (docs/10 搂4). Exit 1 means a measurement failed, 2 means bad flags.

param(
    [int] $Beings = 1000,
    [int] $Ticks = 1000,
    [int] $CoverageTicks = 200,
    [int] $Runs = 3
)

$ErrorActionPreference = 'Stop'

# <repo>/tests/performance/run-ab.ps1 -> three levels up is the repository root.
$repo = Split-Path -Parent (Split-Path -Parent (Split-Path -Parent $PSCommandPath))
$outDir = Join-Path $repo '.tmp/perf-gate'
New-Item -ItemType Directory -Force -Path $outDir | Out-Null

function Invoke-Side {
    param([string] $Name, [string[]] $ProfileArgs)

    Write-Host "== ${Name}: build =="
    $build = [Diagnostics.Stopwatch]::StartNew()
    & cargo build @ProfileArgs -p perf-baseline
    if ($LASTEXITCODE -ne 0) {
        Write-Error "$Name build failed with exit $LASTEXITCODE"
        exit 1
    }
    $build.Stop()
    Write-Host ("== {0}: build took {1:N1} s ==" -f $Name, $build.Elapsed.TotalSeconds)

    for ($i = 1; $i -le $Runs; $i++) {
        $path = Join-Path $outDir "$Name-$i.jsonl"
        Write-Host "== ${Name}: run $i/$Runs -> ${path} =="
        # P7：把本次真实在跑的 profile 名告诉被测进程，否则报告只能写 debug/release
        # 两档，A/B 两侧的 JSONL 会带着同一个 "profile":"release" 标签，事后分不清。
        $env:PERF_PROFILE = $Name
        & cargo run --quiet @ProfileArgs -p perf-baseline -- `
            --beings $Beings --ticks $Ticks --coverage-ticks $CoverageTicks --json |
            Set-Content -Path $path -Encoding utf8
        Remove-Item Env:PERF_PROFILE -ErrorAction SilentlyContinue
        if ($LASTEXITCODE -ne 0) {
            Write-Error "$Name run $i failed with exit $LASTEXITCODE"
            exit 1
        }
    }
    Write-Host ("BUILD_SECONDS {0} {1:N1}" -f $Name, $build.Elapsed.TotalSeconds)
}

Invoke-Side -Name 'release' -ProfileArgs @('--release')
Invoke-Side -Name 'release-perf' -ProfileArgs @('--profile', 'release-perf')

Write-Host ''
Write-Host "raw JSONL: $outDir"
Write-Host 'Summarise with the medians in jobs/perf-baseline-w0-w1-w2/evidence/w2-ab-summary.md;'
Write-Host 'the file states the machine, profile, input scale, warmup and repeat count the numbers need.'
exit 0


