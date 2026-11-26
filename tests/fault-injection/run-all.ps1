#requires -Version 7.0
<#
.SYNOPSIS
    Runs the three WorldCreation save-path crash windows in sequence, each in its own
    fresh directory under .tmp/fault-injection/, and prints a per-window PASS/FAIL
    summary.

.DESCRIPTION
    Windows (see README.md and jobs/JOB-0004-simulation-slice/contract.md S1):

      1. window-1-mid-snapshot-write   the process is killed inside write_snapshot,
                                       while the snapshot temp file exists and before
                                       the rename/pointer commit.
      2. window-2-orphan-window        the snapshot bytes are durable but the index
                                       still points at the previous generation.
      3. window-3-post-commit          the pointer commit completed; the new
                                       generation and its predecessor must both be
                                       readable.

    Each window is executed by kill-at-window.ps1, which kills a real live process with
    Stop-Process -Force and then verifies the result in a fresh process. This script
    only orchestrates: it cleans directories, builds the harness once, runs the three
    windows, and aggregates exit codes.

    Exit codes: 0 = every window passed, 1 = at least one window failed,
                2 = build or setup failure.

.PARAMETER Repeat
    Run the whole three-window sequence this many times (flakiness check). Every
    repetition must pass.

.PARAMETER NegativeControl
    Instead of the three windows, run window 1 with its verification pointed at a
    directory the writer never touched. The kill-at-window script MUST then fail;
    this script reports PASS only if it does (proof the suite is not vacuously green).
    The leaked world directory from that run is left for inspection.

.PARAMETER SkipBuild
    Do not run `cargo build -p fault-harness` first (use an existing binary).

.EXAMPLE
    pwsh -NoProfile -File tests/fault-injection/run-all.ps1

.EXAMPLE
    pwsh -NoProfile -File tests/fault-injection/run-all.ps1 -Repeat 3

.EXAMPLE
    pwsh -NoProfile -File tests/fault-injection/run-all.ps1 -NegativeControl
#>
[CmdletBinding()]
param(
    [ValidateRange(1, 20)]
    [int]$Repeat = 1,

    [switch]$NegativeControl,

    [switch]$SkipBuild,

    [ValidateRange(1, 200)]
    [int]$Iterations = 6,

    [ValidateRange(2, 1000)]
    [int]$KillGeneration = 3,

    # Window 1 only: the filler is what makes the snapshot large enough that the
    # temp file is observable for long enough to kill inside write_snapshot.
    [ValidateRange(64, 262144)]
    [int]$PayloadKib = 16384,

    [ValidateRange(100, 600000)]
    [int]$OrphanWindowMs = 800,

    [ValidateRange(100, 600000)]
    [int]$AfterCommitMs = 800
)

Set-StrictMode -Version 3.0
$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$scriptDir = $PSScriptRoot
$killScript = Join-Path $scriptDir 'kill-at-window.ps1'
$workRoot = Join-Path $repoRoot '.tmp\fault-injection'
$logRoot = Join-Path $workRoot 'logs'

if (-not $env:CARGO_TARGET_DIR) {
    $env:CARGO_TARGET_DIR = Join-Path $repoRoot '.tmp\target-main'
}
$harnessExe = Join-Path $env:CARGO_TARGET_DIR 'debug\fault-harness.exe'

New-Item -ItemType Directory -Force -Path $workRoot | Out-Null
New-Item -ItemType Directory -Force -Path $logRoot | Out-Null

$script:failures = [System.Collections.Generic.List[string]]::new()

function Invoke-Window {
    param(
        [string]$Name,
        [string[]]$Arguments,
        [int]$ExpectedExitCode = 0
    )
    $worldDir = $null
    $logPath = Join-Path $logRoot "$Name.log"
    Write-Host ''
    Write-Host "=== $Name ==="

    $output = & pwsh -NoProfile -File $killScript @Arguments 2>&1
    $exitCode = $LASTEXITCODE
    $text = ($output | ForEach-Object { "$_" })
    Set-Content -LiteralPath $logPath -Value $text -Encoding utf8

    foreach ($line in $text) {
        if ($line -match '^window ' -or
            $line -match '^evidence=' -or
            $line -match '^failed_check=' -or
            $line -match '^window_result=' -or
            $line -match '^\s+verify\| (verify=|check=.*result=FAIL|failed_check=|index saves=)') {
            Write-Host "  $line"
        }
    }
    Write-Host "  log=$logPath"

    if ($exitCode -eq $ExpectedExitCode) {
        Write-Host "$Name result=PASS (exit $exitCode)"
        return $true
    }
    Write-Host "$Name result=FAIL (exit $exitCode, expected $ExpectedExitCode)"
    $script:failures.Add("$Name exited $exitCode (expected $ExpectedExitCode)")
    return $false
}

function Get-WindowSpec {
    param([string]$Name, [string]$KillAt, [string]$ExtraArgs)
    return [pscustomobject]@{
        Name      = $Name
        KillAt    = $KillAt
        ExtraArgs = $ExtraArgs
    }
}

$specs = @(
    (Get-WindowSpec -Name 'window-1-mid-snapshot-write' -KillAt 'write-start' -ExtraArgs ''),
    (Get-WindowSpec -Name 'window-2-orphan-window' -KillAt 'write-done' -ExtraArgs ''),
    (Get-WindowSpec -Name 'window-3-post-commit' -KillAt 'save-done' -ExtraArgs '')
)

# ---- build once -----------------------------------------------------------
if (-not $SkipBuild) {
    Write-Host "build cargo build -p fault-harness (CARGO_TARGET_DIR=$env:CARGO_TARGET_DIR)"
    Push-Location $repoRoot
    try {
        $buildOutput = & cargo build -p fault-harness 2>&1
        $buildExit = $LASTEXITCODE
    } finally {
        Pop-Location
    }
    if ($buildExit -ne 0) {
        $buildOutput | ForEach-Object { Write-Host "  cargo| $_" }
        Write-Host 'result=FAIL reason=harness build failed'
        exit 2
    }
    Write-Host 'build ok'
}
if (-not (Test-Path -LiteralPath $harnessExe -PathType Leaf)) {
    Write-Host "result=FAIL reason=harness binary missing at $harnessExe (run: cargo build -p fault-harness)"
    exit 2
}

if ($NegativeControl) {
    $name = 'negative-control-verify-unwritten-dir'
    $worldDir = Join-Path $workRoot "$name-world"
    $unwritten = Join-Path $workRoot "$name-unwritten"
    foreach ($dir in @($worldDir, $unwritten)) {
        if (Test-Path -LiteralPath $dir) { Remove-Item -LiteralPath $dir -Recurse -Force }
        New-Item -ItemType Directory -Force -Path $dir | Out-Null
    }
    $arguments = @(
        '-KillAt', 'write-start',
        '-KillGeneration', "$KillGeneration",
        '-Iterations', "$Iterations",
        '-PayloadKib', "$PayloadKib",
        '-WorldDir', $worldDir,
        '-HarnessExe', $harnessExe,
        '-VerifyWorldDirOverride', $unwritten
    )
    Write-Host 'negative control: window-1 verification is pointed at a directory the writer never wrote.'
    Write-Host 'the suite must FAIL here; a PASS would mean the check is vacuous.'
    $ok = Invoke-Window -Name $name -Arguments $arguments -ExpectedExitCode 1
    if ($ok) {
        Write-Host ''
        Write-Host 'result=PASS negative_control=rejected_bad_verification_target'
        exit 0
    }
    Write-Host ''
    Write-Host 'result=FAIL negative_control=accepted_bad_verification_target'
    exit 1
}

# ---- the three windows ----------------------------------------------------
$allPassed = $true
$windowResults = @{}
$windowRuns = @{}
foreach ($spec in $specs) {
    $windowResults[$spec.Name] = 'PASS'
    $windowRuns[$spec.Name] = 0
}
for ($rep = 1; $rep -le $Repeat; $rep++) {
    if ($Repeat -gt 1) { Write-Host ''; Write-Host "repetition $rep/$Repeat" }
    foreach ($spec in $specs) {
        $name = if ($Repeat -gt 1) { "$($spec.Name)-run$rep" } else { $spec.Name }
        $worldDir = Join-Path $workRoot $name
        if (Test-Path -LiteralPath $worldDir) { Remove-Item -LiteralPath $worldDir -Recurse -Force }
        New-Item -ItemType Directory -Force -Path $worldDir | Out-Null

        $arguments = [System.Collections.Generic.List[string]]::new()
        $arguments.Add('-KillAt'); $arguments.Add($spec.KillAt)
        $arguments.Add('-KillGeneration'); $arguments.Add("$KillGeneration")
        $arguments.Add('-Iterations'); $arguments.Add("$Iterations")
        $arguments.Add('-WorldDir'); $arguments.Add($worldDir)
        $arguments.Add('-HarnessExe'); $arguments.Add($harnessExe)
        switch ($spec.KillAt) {
            'write-start' {
                $arguments.Add('-PayloadKib'); $arguments.Add("$PayloadKib")
            }
            'write-done' {
                $arguments.Add('-PayloadKib'); $arguments.Add('64')
                $arguments.Add('-OrphanWindowMs'); $arguments.Add("$OrphanWindowMs")
            }
            'save-done' {
                $arguments.Add('-PayloadKib'); $arguments.Add('64')
                $arguments.Add('-AfterCommitMs'); $arguments.Add("$AfterCommitMs")
            }
        }

        $passed = Invoke-Window -Name $name -Arguments @($arguments) -ExpectedExitCode 0
        $windowRuns[$spec.Name] = $windowRuns[$spec.Name] + 1
        if (-not $passed) {
            $allPassed = $false
            $windowResults[$spec.Name] = 'FAIL'
        }
    }
}

Write-Host ''
Write-Host '--- per-window summary ---'
foreach ($spec in $specs) {
    $status = $windowResults[$spec.Name]
    if ($windowRuns[$spec.Name] -eq 0) { $status = 'NOT-RUN' }
    Write-Host "summary $($spec.Name)=$status runs=$($windowRuns[$spec.Name])"
}

if (-not $allPassed -or $script:failures.Count -gt 0) {
    foreach ($failure in $script:failures) { Write-Host "failed_window=$failure" }
    Write-Host "result=FAIL windows=0/3 repeats=$Repeat"
    exit 1
}

Write-Host "result=PASS windows=3/3 repeats=$Repeat"
exit 0