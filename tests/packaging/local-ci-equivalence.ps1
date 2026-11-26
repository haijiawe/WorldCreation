#requires -Version 7.0
<#
.SYNOPSIS
    Executes the commands of the five GitHub Actions jobs in .github/workflows/ci.yml
    locally on Windows and records a real exit code for every step.

.DESCRIPTION
    This repository has no git remote, so GitHub has never run .github/workflows/ci.yml
    and there is no way to obtain a "CI green" signal on this machine. Pretending local
    commands are that signal would be exactly the fake evidence AGENTS.md forbids.

    What this script does instead is narrower and honest: it reads the same commands the
    workflow runs, executes their Windows equivalents here, and reports per-job exit
    codes. The output is labelled LOCAL EQUIVALENCE, never CI green. What it cannot
    prove is listed in the summary and in tests/packaging/README.md:

      * the four ubuntu-latest jobs would run on Linux. The commands themselves are
        portable (cargo, pnpm, just), but nothing here proves the Linux toolchain,
        filesystem case sensitivity, path separators or the action runners behave the
        same;
      * `pnpm install --frozen-lockfile` runs here against an existing node_modules and
        a warm pnpm store, not against a clean cache like CI;
      * the pinned third-party actions (actions/checkout, setup-rust-toolchain,
        Swatinem/rust-cache, pnpm/action-setup, actions/setup-node,
        extractions/setup-just, actions/upload-artifact) are not executed at all, so
        their versions and behaviour stay unverified;
      * matrix/runner images, job timeouts, concurrency cancellation and artifact
        upload are CI features this script does not reproduce;
      * the desktop job needs an interactive Windows session; this script runs the same
        tests/smoke/e2e-smoke.ps1 the workflow runs, but a headless session fails here
        for the same reason it would fail on a runner, and that is a real result.

.PARAMETER Jobs
    Subset of jobs to run: rust, node, contracts, boundaries, desktop. Default: all five
    in workflow order.

.PARAMETER SkipInstall
    Skip the `pnpm install --frozen-lockfile` steps. Use only when the caller knows the
    workspace is already installed; omitting the check is recorded as skipped.

.PARAMETER TimeoutSeconds
    Multiplier-free per-step budgets: rust steps 1800, node steps 900, contracts and
    boundaries 900, desktop build+smoke 1800.

.PARAMETER CargoTargetDir
    CARGO_TARGET_DIR for the cargo steps. Defaults to <repo>\.tmp\target-k7-ci, kept
    separate from CARGO_TARGET_DIR defaults so this script does not contend with a
    concurrent release/packaging build or another agent's target directory.

.OUTPUTS
    Exit codes: 0 = every executed step exited 0, 1 = at least one step failed (the
    assertion), 2 = missing precondition (repo file, tool on PATH), 3 = a step exceeded
    its budget. Writes a markdown table to <repo>\.tmp\packaging\local-ci-equivalence.md
    and prints one summary line starting with
    `LOCAL CI EQUIVALENCE: PASS` or `LOCAL CI EQUIVALENCE: FAIL`.

.EXAMPLE
    pwsh -NoProfile -File tests/packaging/local-ci-equivalence.ps1

.EXAMPLE
    pwsh -NoProfile -File tests/packaging/local-ci-equivalence.ps1 -Jobs rust,node,contracts,boundaries
#>
[CmdletBinding()]
param(
    [string[]] $Jobs = @('rust', 'node', 'contracts', 'boundaries', 'desktop'),
    [switch]   $SkipInstall,
    [string]   $CargoTargetDir
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$ExitPass     = 0
$ExitAssert   = 1
$ExitPrecond  = 2
$ExitTimeout  = 3

$RepoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
$WorkDir  = Join-Path $RepoRoot '.tmp\packaging'
$LogDir   = Join-Path $WorkDir 'ci-logs'
$Report   = Join-Path $WorkDir 'local-ci-equivalence.md'

if ([string]::IsNullOrWhiteSpace($CargoTargetDir)) { $CargoTargetDir = Join-Path $RepoRoot '.tmp\target-k7-ci' }
if (-not [System.IO.Path]::IsPathRooted($CargoTargetDir)) { $CargoTargetDir = Join-Path $RepoRoot $CargoTargetDir }

function Write-Section { param([string] $Text) Write-Host ''; Write-Host "== $Text" -ForegroundColor Cyan }
function Write-Note    { param([string] $Text) Write-Host "   $Text" }

<#
.SYNOPSIS
    Runs one step body in a child pwsh with a hard timeout and captured output.
.DESCRIPTION
    The child process is required for the timeout: a hung cargo or pnpm must fail with
    the timeout exit code instead of hanging the operator's shell. Bodies are written to
    a file so quoting differences between -Command strings cannot change behaviour.
#>
function Invoke-Step {
    param(
        [Parameter(Mandatory)] [string] $Job,
        [Parameter(Mandatory)] [string] $Name,
        [Parameter(Mandatory)] [string] $Body,
        [Parameter(Mandatory)] [int]    $TimeoutS
    )

    $slug = ("{0}-{1}" -f $Job, $Name) -replace '[^A-Za-z0-9\.\-]+', '-'
    $stepFile = Join-Path $WorkDir "step-$slug.ps1"
    $stdout = Join-Path $LogDir "$slug.log"
    $stderr = Join-Path $LogDir "$slug.err.log"
    $preamble = @(
        'Set-StrictMode -Version Latest'
        "`$env:CARGO_TARGET_DIR = '$CargoTargetDir'"
        "`$env:CARGO_TERM_COLOR = 'never'"
        "`$env:RUST_BACKTRACE = '1'"
        "`$env:CARGO_INCREMENTAL = '0'"
        "Set-Location -LiteralPath '$RepoRoot'"
        $Body
    ) -join [Environment]::NewLine
    Set-Content -LiteralPath $stepFile -Value $preamble -Encoding utf8NoBOM

    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $proc = Start-Process -FilePath (Get-Process -Id $PID).Path -ArgumentList @('-NoProfile', '-File', $stepFile) -PassThru `
        -RedirectStandardOutput $stdout -RedirectStandardError $stderr -WorkingDirectory $RepoRoot
    $timedOut = $false
    if (-not $proc.WaitForExit($TimeoutS * 1000)) {
        $timedOut = $true
        try { $proc.Kill($true) } catch { }
        [void] $proc.WaitForExit(15000)
    }
    $sw.Stop()
    # Reading ExitCode can transiently fail right after the process object is torn
    # down under load; retry, and never silently turn "unknown" into "failed".
    $code = $null
    if (-not $timedOut) {
        for ($attempt = 0; $attempt -lt 10 -and $null -eq $code; $attempt++) {
            try { $code = $proc.ExitCode } catch { Start-Sleep -Milliseconds 200 }
        }
    }
    return [pscustomobject]@{
        Job = $Job; Name = $Name; ExitCode = $code; TimedOut = $timedOut
        Reason = $(if ($timedOut) { 'timeout' } elseif ($null -eq $code) { 'exit-code-unavailable' } else { 'ok' })
        Seconds = [math]::Round($sw.Elapsed.TotalSeconds, 1)
        Log = $stdout; ErrLog = $stderr
    }
}

function Get-Tail {
    param([string] $Path, [int] $Lines = 15)
    if (-not (Test-Path -LiteralPath $Path)) { return '<no output>' }
    $all = @(Get-Content -LiteralPath $Path -ErrorAction SilentlyContinue)
    if ($all.Count -eq 0) { return '<no output>' }
    return ((@($all | Select-Object -Last $Lines)) -join [Environment]::NewLine)
}

# ---------------------------------------------------------------------------
# preconditions: repo files and tools the workflow installs on the runner
# ---------------------------------------------------------------------------

Write-Section 'context'
Write-Note "repo:        $RepoRoot"
Write-Note "cargo target: $CargoTargetDir"
Write-Note "pwsh:        $($PSVersionTable.PSVersion)"
Write-Note "os:          $([System.Environment]::OSVersion.VersionString)"
Write-Note 'scope note:  EXIT CODES ARE LOCAL EQUIVALENCE, NOT A GITHUB ACTIONS RESULT'

Write-Section 'preconditions'
$workflow = Join-Path $RepoRoot '.github\workflows\ci.yml'
if (-not (Test-Path -LiteralPath $workflow -PathType Leaf)) {
    Write-Host "LOCAL CI EQUIVALENCE: FAIL exit=$ExitPrecond reason=missing-precondition detail='$workflow not found'" -ForegroundColor Red
    exit $ExitPrecond
}
foreach ($tool in @('cargo', 'node', 'pnpm', 'just', 'git')) {
    $cmd = Get-Command $tool -ErrorAction SilentlyContinue
    if ($null -eq $cmd) {
        Write-Host "LOCAL CI EQUIVALENCE: FAIL exit=$ExitPrecond reason=missing-precondition detail='$tool is not on PATH (CI installs it as a workflow step)'" -ForegroundColor Red
        exit $ExitPrecond
    }
    Write-Note ("{0}: {1}" -f $tool, $cmd.Source)
}
New-Item -ItemType Directory -Force -Path $WorkDir, $LogDir | Out-Null

# ---------------------------------------------------------------------------
# the five jobs, transcribed from .github/workflows/ci.yml
# ---------------------------------------------------------------------------

$installStep = if ($SkipInstall) { '' } else { 'pnpm install --frozen-lockfile; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }' }

$jobOrder = @('rust', 'node', 'contracts', 'boundaries', 'desktop')
$unknown = @($Jobs | Where-Object { $jobOrder -notcontains $_ })
if ($unknown.Count -gt 0) {
    Write-Host "LOCAL CI EQUIVALENCE: FAIL exit=$ExitPrecond reason=bad-argument detail='unknown job(s): $($unknown -join ', ')'" -ForegroundColor Red
    exit $ExitPrecond
}
$selected = @($jobOrder | Where-Object { $Jobs -contains $_ })

$plan = [ordered]@{
    rust       = @(
        @{ Name = 'toolchain-pin'; Timeout = 120; Body = @'
$want = (Select-String -LiteralPath 'rust-toolchain.toml' -Pattern '^channel\s*=\s*"(.*)"').Matches[0].Groups[1].Value
$got = (& rustc --version).Split(' ')[1]
"rust-toolchain.toml: '$want' | rustc: '$got'"
if ([string]::IsNullOrEmpty($want) -or $want -ne $got) { Write-Host "::error::rustc $got does not match the pinned channel '$want'"; exit 1 }
'@ }
        @{ Name = 'no-committed-mirror'; Timeout = 60; Body = @'
foreach ($candidate in @('.cargo/config.toml', '.cargo/config')) {
    if (-not (Test-Path -LiteralPath $candidate -PathType Leaf)) { continue }
    $hit = Select-String -LiteralPath $candidate -Pattern 'replace-with|rsproxy|registry\.(mirror|index)' -Quiet
    if ($hit) { Write-Host "::error file=$candidate::this file redirects the cargo registry; CI must build against the public registry"; exit 1 }
}
'no committed cargo registry mirror'
'@ }
        @{ Name = 'rustfmt';      Timeout = 300; Body = 'cargo fmt --all --check; exit $LASTEXITCODE' }
        @{ Name = 'clippy';       Timeout = 1800; Body = 'cargo clippy --all-targets --all-features -- -D warnings; exit $LASTEXITCODE' }
        @{ Name = 'cargo-test';   Timeout = 1800; Body = 'cargo test --all-targets; exit $LASTEXITCODE' }
    )
    node       = @(
        @{ Name = 'frozen-install'; Timeout = 900; Body = $installStep }
        @{ Name = 'assert-scripts'; Timeout = 300; Body = 'node .github/scripts/assert-workspace-scripts.mjs typecheck lint test; exit $LASTEXITCODE' }
        @{ Name = 'typecheck';      Timeout = 900; Body = 'pnpm -r run typecheck; exit $LASTEXITCODE' }
        @{ Name = 'lint';           Timeout = 900; Body = 'pnpm -r run lint; exit $LASTEXITCODE' }
        @{ Name = 'test';           Timeout = 900; Body = 'pnpm -r run test; exit $LASTEXITCODE' }
    )
    contracts  = @(
        @{ Name = 'preflight';      Timeout = 60; Body = @'
foreach ($tool in @('just','pwsh','git','cargo')) {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { Write-Host "::error::$tool is required by 'just check-generated' but is not on PATH"; exit 1 }
}
'@ }
        @{ Name = 'check-generated'; Timeout = 900; Body = 'just check-generated; exit $LASTEXITCODE' }
    )
    boundaries = @(
        @{ Name = 'preflight';       Timeout = 60; Body = @'
foreach ($tool in @('just','pwsh','cargo')) {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { Write-Host "::error::$tool is required by 'just check-boundaries' but is not on PATH"; exit 1 }
}
'@ }
        @{ Name = 'check-boundaries'; Timeout = 900; Body = 'just check-boundaries; exit $LASTEXITCODE' }
    )
    desktop    = @(
        @{ Name = 'frozen-install'; Timeout = 900; Body = $installStep }
        # The workflow prints these before the build; they are diagnostics, not a gate.
        @{ Name = 'session-webview2'; Timeout = 120; Body = @'
$sessionId = (Get-Process -Id $PID).SessionId
"runner session id: $sessionId (0 means a services session with no desktop)"
$webview = Get-ItemProperty 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}' -ErrorAction SilentlyContinue
if ($webview) { "WebView2 runtime: $($webview.pv)" } else { "WebView2 runtime: not found in the usual registry location" }
exit 0
'@ }
        # The workflow runs `e2e-smoke.ps1 -Build -TimeoutSeconds 300` and lets the script
        # discover the executable it just built. That discovery is ambiguous here because
        # this run isolated its build into -CargoTargetDir while a stale default-target
        # build also exists on this machine; a clean CI runner has exactly one. So the same
        # build plus the same assertions are run with the produced exe named explicitly.
        # This narrows nothing: -Build still builds, and -ExePath still has to exist.
        @{ Name = 'build-and-e2e-smoke'; Timeout = 1800; Body = @"
pwsh -NoProfile -File tests/smoke/e2e-smoke.ps1 -Build -ExePath '$CargoTargetDir\debug\studio-host.exe' -TimeoutSeconds 300; exit `$LASTEXITCODE
"@ }
    )
}

$results = [System.Collections.Generic.List[object]]::new()

foreach ($job in $selected) {
    Write-Section "job: $job"
    foreach ($step in $plan[$job]) {
        if ([string]::IsNullOrWhiteSpace($step.Body)) {
            Write-Note ("{0}: skipped (-SkipInstall)" -f $step.Name)
            $results.Add([pscustomobject]@{ Job = $job; Name = $step.Name; ExitCode = 'skipped'; TimedOut = $false; Seconds = 0; Log = '' })
            continue
        }
        Write-Note ("running {0} (budget {1}s)" -f $step.Name, $step.Timeout)
        $r = Invoke-Step -Job $job -Name $step.Name -Body $step.Body -TimeoutS $step.Timeout
        $results.Add($r)
        $mark = if ($r.ExitCode -eq 0) { 'ok  ' } else { 'FAIL' }
        Write-Host ("   [{0}] exit={1} {2}s log={3}" -f $mark, $r.ExitCode, $r.Seconds, $r.Log)
        if ($r.ExitCode -ne 0) {
            Write-Host '   --- output tail ---'
            Write-Host (Get-Tail -Path $r.Log -Lines 20)
            $errTail = Get-Tail -Path $r.ErrLog -Lines 10
            if ($errTail -ne '<no output>') { Write-Host $errTail }
        }
    }
}

# ---------------------------------------------------------------------------
# report
# ---------------------------------------------------------------------------

$failed    = @($results | Where-Object { $_.ExitCode -ne 0 -and $_.ExitCode -ne 'skipped' })
$timedOut  = @($results | Where-Object { $_.TimedOut })

$lines = [System.Collections.Generic.List[string]]::new()
$lines.Add('# Local CI equivalence (NOT a GitHub Actions run)')
$lines.Add('')
$lines.Add(("Generated: {0:u} by tests/packaging/local-ci-equivalence.ps1" -f (Get-Date).ToUniversalTime()))
$lines.Add('')
$lines.Add(("Machine: {0}; pwsh {1}; repo {2}" -f [System.Environment]::OSVersion.VersionString, $PSVersionTable.PSVersion, $RepoRoot))
$lines.Add('')
$lines.Add('These are the commands from .github/workflows/ci.yml executed on Windows. Exit codes are')
$lines.Add('real; they are local equivalence, not a remote CI result (the repository has no remote).')
$lines.Add('')
$lines.Add('| job | step | exit | seconds | log |')
$lines.Add('|---|---|---|---|---|')
foreach ($r in $results) {
    $lines.Add(("| {0} | {1} | {2} | {3} | {4} |" -f $r.Job, $r.Name, $r.ExitCode, $r.Seconds, $(if ($r.Log) { Split-Path -Leaf $r.Log } else { '-' })))
}
$lines.Add('')
$lines.Add('Not equivalent to CI: ubuntu-latest runners, clean-cache frozen install, third-party action')
$lines.Add('versions, runner images, job timeouts, concurrency cancellation, artifact upload.')
Set-Content -LiteralPath $Report -Value ($lines -join [Environment]::NewLine) -Encoding utf8NoBOM

Write-Section 'summary'
Write-Note "report: $Report"
Write-Note 'this table is LOCAL EQUIVALENCE; only a real remote run proves the GitHub workflow'

if ($timedOut.Count -gt 0) {
    Write-Host ("LOCAL CI EQUIVALENCE: FAIL exit={0} reason=timeout detail='{1}'" -f $ExitTimeout, (@($timedOut | ForEach-Object { "$($_.Job)/$($_.Name)" }) -join ', ')) -ForegroundColor Red
    exit $ExitTimeout
}
if ($failed.Count -gt 0) {
    Write-Host ("LOCAL CI EQUIVALENCE: FAIL exit={0} reason=step-failed detail='{1}'" -f $ExitAssert, (@($failed | ForEach-Object { "$($_.Job)/$($_.Name)=$($_.ExitCode)" }) -join ', ')) -ForegroundColor Red
    exit $ExitAssert
}
Write-Host ("LOCAL CI EQUIVALENCE: PASS jobs={0} steps={1}" -f ($selected -join ','), $results.Count) -ForegroundColor Green
exit $ExitPass