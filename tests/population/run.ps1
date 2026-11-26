# Runs the JOB-0017 population gate and reports how long it took.
#
# `just` executes each recipe line in a fresh shell, so the stopwatch cannot live in the
# justfile: it has to live here, next to the command it times. The exit code of the gate is
# this script's exit code, so `just test-population` fails exactly when the test binary fails.
#
# No wall-clock reading enters the simulation: this stopwatch only measures the harness.

$ErrorActionPreference = 'Continue'

$manifest = Join-Path $PSScriptRoot 'Cargo.toml'
$target = Join-Path $PSScriptRoot '..\..\.tmp\target-population'
$env:CARGO_TARGET_DIR = [System.IO.Path]::GetFullPath($target)

$stopwatch = [Diagnostics.Stopwatch]::StartNew()
cargo test --manifest-path $manifest -- --nocapture
$code = $LASTEXITCODE
$stopwatch.Stop()

Write-Host ("test-population: {0:N1} s wall, exit {1}" -f $stopwatch.Elapsed.TotalSeconds, $code)
exit $code
