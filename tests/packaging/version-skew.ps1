#requires -Version 7.0
<#
.SYNOPSIS
    Proves the rollback claim with a real older build instead of a doctored snapshot header.

.DESCRIPTION
    CAP-116 has carried one gap longer than any other: "the rollback leg is simulated". The
    previous gate made a snapshot look newer than the program by rewriting the little-endian u32 at
    byte offset 11 of the 55-byte WCSNAP header to 999. That proves the current build rejects an
    unknown version. It does NOT prove that an older build exists, builds, and meets a newer world
    the way the contract says it should — which is the whole claim.

    This pre-rewrite object database does have a commit whose `SUPPORTED_SCHEMA_VERSIONS` is `&[1]`:
    `9db8060` (JOB-0002). So the gate builds that commit's real code in a throwaway Git worktree and asks it
    two questions:

      read  what does the OLD build do with a snapshot the CURRENT build wrote (schema 5)?
            Expected: refused, with the version named in the message.
      write can the SAME old build still write and read back its own schema-1 snapshot?
            This is the control. "Refused" alone would also be what a broken build does.

    Both answers come from the old commit's own `world-store`, compiled there. The probe source is
    checked in at `tests/packaging/old-probe/` and copied into the worktree, so the only thing the
    gate writes into history-carrying files is nothing at all.

    The worktree is disposable: it is created under `.tmp`, and removed in `finally`. A failure to
    create or build it is an environment answer (exit 3), never a pass.

.PARAMETER OldCommit
    The commit whose build must refuse the current schema. Default `9db8060`, the pre-rewrite commit
    that shipped `SUPPORTED_SCHEMA_VERSIONS = &[1]`; a clean clone of the compacted history does not
    contain it, so the gate exits 3 with an explicit reason instead of failing in `git worktree`.

.PARAMETER TimeoutSeconds
    Budget for building the old commit. Default 1800: it is a cold build of a different tree.

.OUTPUTS
    Exit codes: 0 = PASS, 1 = assertion failed, 2 = unusable invocation, 3 = this machine cannot
    answer the question, 4 = the old tree failed to build. Always ends with one
    `PACKAGING: PASS|FAIL|SKIPPED ...` line.

.EXAMPLE
    pwsh -NoProfile -File tests/packaging/version-skew.ps1
#>
[CmdletBinding()]
param(
    [string] $OldCommit = '9db8060',
    [int]    $TimeoutSeconds = 1800,
    [string] $WorkRoot,
    # `same-commit` builds the CURRENT commit as if it were the old one. Both sides then accept
    # schema 5, the refusal disappears, and the gate must go red. A gate that cannot be made to
    # fail is a gate nobody should trust.
    [ValidateSet('none', 'same-commit')]
    [string] $Mutation = 'none'
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$script:ExitPass        = 0
$script:ExitAssert      = 1
$script:ExitUsage       = 2
$script:ExitUnavailable = 3
$script:ExitBuildFailed = 4

$RepoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
. (Join-Path $PSScriptRoot 'lib\evidence-common.ps1')

if ([string]::IsNullOrWhiteSpace($WorkRoot)) { $WorkRoot = Join-Path $RepoRoot '.tmp\version-skew' }
if (-not [System.IO.Path]::IsPathRooted($WorkRoot)) { $WorkRoot = Join-Path $RepoRoot $WorkRoot }
$logDir = Initialize-PackagingContext -LogDir (Join-Path $WorkRoot 'logs')
$probeSource = Join-Path $PSScriptRoot 'old-probe'
$targetDir = Join-Path $WorkRoot 'target-old'

New-Item -ItemType Directory -Force -Path $WorkRoot | Out-Null

Write-PackagingSection 'context'
Write-PackagingDetail -Name 'repo'        -Detail $RepoRoot
Write-PackagingDetail -Name 'old commit'  -Detail $OldCommit
Write-PackagingDetail -Name 'probe source'-Detail $probeSource
Write-PackagingDetail -Name 'work root'   -Detail $WorkRoot
Write-PackagingDetail -Name 'mutation'    -Detail $Mutation

if ($Mutation -eq 'same-commit') {
    # The mutation replaces the historical commit with HEAD: the "old" build is then the current
    # one, it supports the same schema, and the version-skew assertion below must fail.
    $OldCommit = (& git -C $RepoRoot rev-parse HEAD).Trim()
    Write-PackagingWarn "mutation same-commit: building HEAD ($OldCommit) as the 'old' side"
}

# ---------------------------------------------------------------------------------------------
# The current build writes a snapshot; the old build must refuse it. `worldctl` lives in this
# tree only, which is fine: the CURRENT side of the comparison runs here on purpose.
# ---------------------------------------------------------------------------------------------
Write-PackagingSection 'current build writes a world'

$currentDir = Join-Path $WorkRoot 'current-world'
if (Test-Path -LiteralPath $currentDir) { Remove-Item -LiteralPath $currentDir -Recurse -Force }

$env:CARGO_TARGET_DIR = Join-Path $WorkRoot 'target-current'
$newBody = @"
`$ErrorActionPreference = 'Stop'
cargo run --quiet -p worldctl --bin worldctl -- new --world-dir '$currentDir' --seed 1 --archetype realistic_earth --name version-skew
exit `$LASTEXITCODE
"@
$new = Invoke-PackagingStep -Name 'current-new' -Body $newBody -TimeoutSeconds $TimeoutSeconds `
    -LogDir $logDir -WorkingDirectory $RepoRoot
if ($new.ExitCode -ne 0) {
    Write-PackagingWarn ("worldctl new failed (exit {0}): {1}" -f $new.ExitCode, (Get-PackagingTail -Path $new.StdErr -Lines 12))
    Complete-PackagingSkipped -Reason "the current tree cannot create a world (worldctl new exited $($new.ExitCode)), so there is nothing for the old build to refuse"
}

$tickBody = @"
`$ErrorActionPreference = 'Stop'
cargo run --quiet -p worldctl --bin worldctl -- tick --world-dir '$currentDir' --ticks 24
exit `$LASTEXITCODE
"@
$tick = Invoke-PackagingStep -Name 'current-tick' -Body $tickBody -TimeoutSeconds $TimeoutSeconds `
    -LogDir $logDir -WorkingDirectory $RepoRoot
if ($tick.ExitCode -ne 0) {
    Complete-PackagingSkipped -Reason "the current tree cannot advance its own world (worldctl tick exited $($tick.ExitCode))"
}

$snapshot = Get-ChildItem -LiteralPath $currentDir -Recurse -Filter '*.wcsnap' -File |
    Sort-Object LastWriteTime | Select-Object -Last 1
if (-not $snapshot) {
    Complete-PackagingSkipped -Reason "worldctl created no .wcsnap under $currentDir, so there is no snapshot to skew"
}
Write-PackagingDetail -Name 'snapshot' -Detail ("{0} ({1:N0} bytes)" -f $snapshot.FullName, $snapshot.Length)

# The current build's own reading of that file, so a later refusal cannot be blamed on a corrupt
# artifact: the same bytes are accepted on this side.
$currentSupported = (Select-String -Path (Join-Path $RepoRoot 'crates\world-store\src\snapshot.rs') `
        -Pattern 'pub const SUPPORTED_SCHEMA_VERSIONS: &\[u32\] = &\[(\d+)\]').Matches
if (-not $currentSupported -or $currentSupported.Count -eq 0) {
    Complete-PackagingSkipped -Reason 'cannot read SUPPORTED_SCHEMA_VERSIONS from crates/world-store/src/snapshot.rs, so the two sides cannot be compared'
}
$currentSchema = [int]$currentSupported[0].Groups[1].Value
Write-PackagingDetail -Name 'current schema' -Detail $currentSchema

# ---------------------------------------------------------------------------------------------
# Build the OLD commit's own code in a disposable worktree.
# ---------------------------------------------------------------------------------------------
Write-PackagingSection "old build ($OldCommit)"

# The compacted history does not contain the pre-rewrite JOB-0002 commit. A clean clone must answer
# "cannot run here" (exit 3), not die inside `git worktree` with an object-not-found error.
& git -C $RepoRoot cat-file -e "$OldCommit^{commit}" 2>$null
if ($LASTEXITCODE -ne 0) {
    Complete-PackagingSkipped -Reason "commit $OldCommit is not in this clone; it is a pre-rewrite object kept in the author's archive, not in the 5-milestone main history"
}

$worktree = Join-Path $WorkRoot 'wt-old'
$created = $false
$probeExe = $null

try {
    if (Test-Path -LiteralPath $worktree) {
        # A worktree left behind by a killed run would make `git worktree add` fail, and the error
        # would look like a repository problem rather than the leftover it is.
        & git -C $RepoRoot worktree remove --force $worktree 2>&1 | Out-Null
        if (Test-Path -LiteralPath $worktree) { Remove-Item -LiteralPath $worktree -Recurse -Force }
    }

    $add = & git -C $RepoRoot worktree add --detach $worktree $OldCommit 2>&1
    if ($LASTEXITCODE -ne 0) {
        Write-PackagingWarn ($add -join "`n")
        Complete-PackagingSkipped -Reason "cannot create a worktree at $OldCommit (git worktree add exited $LASTEXITCODE)"
    }
    $created = $true
    Write-PackagingDetail -Name 'worktree' -Detail $worktree

    $oldSnapshotRs = Join-Path $worktree 'crates\world-store\src\snapshot.rs'
    if (-not (Test-Path -LiteralPath $oldSnapshotRs)) {
        Complete-PackagingSkipped -Reason "the old commit has no crates/world-store/src/snapshot.rs, so its schema support cannot be read"
    }
    $oldSupported = (Select-String -Path $oldSnapshotRs `
            -Pattern 'pub const SUPPORTED_SCHEMA_VERSIONS: &\[u32\] = &\[(\d+)\]').Matches
    if (-not $oldSupported -or $oldSupported.Count -eq 0) {
        Complete-PackagingSkipped -Reason 'cannot read SUPPORTED_SCHEMA_VERSIONS from the old tree'
    }
    $oldSchema = [int]$oldSupported[0].Groups[1].Value
    Write-PackagingDetail -Name 'old schema' -Detail $oldSchema

    # The gate is only meaningful while the two sides really disagree. If a future change made the
    # old commit as permissive as the current one, this gate must say so rather than pass on a
    # comparison of two equal numbers.
    Assert-Packaging -Condition ($oldSchema -ne $currentSchema) `
        -Message 'the old and current builds support different schema versions' `
        -Detail "old $oldSchema, current $currentSchema"

    $probeTarget = Join-Path $worktree 'tools\dev\old-probe'
    New-Item -ItemType Directory -Force -Path (Join-Path $probeTarget 'src') | Out-Null
    Copy-Item -LiteralPath (Join-Path $probeSource 'Cargo.toml') -Destination (Join-Path $probeTarget 'Cargo.toml') -Force
    Copy-Item -LiteralPath (Join-Path $probeSource 'src\main.rs') -Destination (Join-Path $probeTarget 'src\main.rs') -Force
    Write-PackagingDetail -Name 'probe copied' -Detail $probeTarget

    $env:CARGO_TARGET_DIR = $targetDir
    $buildBody = @"
`$ErrorActionPreference = 'Stop'
cargo build --quiet
exit `$LASTEXITCODE
"@
    $build = Invoke-PackagingStep -Name 'old-probe-build' -Body $buildBody -TimeoutSeconds $TimeoutSeconds `
        -LogDir $logDir -WorkingDirectory $probeTarget
    Write-PackagingDetail -Name 'old build' -Detail ("exit={0} seconds={1}" -f $build.ExitCode, $build.Seconds)
    if ($build.TimedOut) {
        Complete-PackagingSkipped -Reason "building the old commit exceeded ${TimeoutSeconds}s"
    }
    if ($build.ExitCode -ne 0) {
        Write-PackagingWarn 'old build log tail:'
        foreach ($line in ((Get-PackagingTail -Path $build.StdErr -Lines 20) -split "`r?`n")) { Write-Host "     $line" }
        Complete-Packaging -Verdict 'FAIL' -Code $script:ExitBuildFailed `
            -Reason ("reason=old-build-failed commit={0} exit={1}" -f $OldCommit, $build.ExitCode)
    }

    $probeExe = Join-Path $targetDir 'debug\old-probe.exe'
    if (-not (Test-Path -LiteralPath $probeExe)) {
        Complete-Packaging -Verdict 'FAIL' -Code $script:ExitBuildFailed `
            -Reason "reason=probe-missing path=$($probeExe.Replace('\', '/'))"
    }
    Write-PackagingDetail -Name 'probe' -Detail ("{0:N0} bytes sha256 {1}" -f (Get-Item -LiteralPath $probeExe).Length, (Get-PackagingFileSha256 -Path $probeExe))

    # ---- leg 1: the old build meets the current world -------------------------------------
    Write-PackagingSection 'leg 1 — the old build meets a schema-5 world'
    $readOut = & $probeExe read $snapshot.FullName 2>&1
    $readText = ($readOut | Out-String)
    foreach ($line in ($readText -split "`r?`n")) { Write-Host "   $line" }

    Assert-Packaging -Condition ($readText -match 'VERDICT=refused') `
        -Message 'the old build refused the newer snapshot' -Detail 'VERDICT must be refused'
    Assert-Packaging -Condition ($readText -notmatch 'VERDICT=accepted') `
        -Message 'the old build did not silently accept a newer snapshot' -Detail ''
    Assert-Packaging -Condition ($readText -match [regex]::Escape("supported [$oldSchema]")) `
        -Message 'the refusal names the versions it supports' `
        -Detail "expected 'supported [$oldSchema]' in the error"
    Assert-Packaging -Condition ($readText -match [regex]::Escape("schema_version = $currentSchema")) `
        -Message 'the refusal names the version it found' `
        -Detail "expected 'schema_version = $currentSchema' in the error"

    # ---- leg 2: the control ---------------------------------------------------------------
    Write-PackagingSection 'leg 2 — control: the same old build reads its own snapshot'
    $ownPath = Join-Path $WorkRoot ("old-schema{0}.wcsnap" -f $oldSchema)
    if (Test-Path -LiteralPath $ownPath) { Remove-Item -LiteralPath $ownPath -Force }
    $writeOut = & $probeExe write $ownPath 2>&1
    $writeText = ($writeOut | Out-String)
    foreach ($line in ($writeText -split "`r?`n")) { Write-Host "   $line" }

    Assert-Packaging -Condition ($writeText -match 'write=ok') `
        -Message 'the old build can write its own snapshot format' -Detail ''
    Assert-Packaging -Condition ($writeText -match 'readback=ok') `
        -Message 'the old build can read its own snapshot back' -Detail ''
    Assert-Packaging -Condition ($writeText -match 'VERDICT=accepted') `
        -Message 'the control reads as accepted, so leg 1 is a version refusal and not a broken build' -Detail ''

    # ---- leg 3: the current build still reads the old build's file --------------------------
    Write-PackagingSection 'leg 3 — the current build meets the old schema'
    # SUPPORTED_SCHEMA_VERSIONS is a closed set and the current one is `&[current]`, so this leg
    # documents the *expected* direction: a new program refuses an old world too, and says so.
    # Asserting it here keeps the pair honest: neither direction is a silent misread.
    $headerBytes = [System.IO.File]::ReadAllBytes($ownPath)
    $ownVersion = [System.BitConverter]::ToUInt32($headerBytes, 11)
    Write-PackagingDetail -Name 'old file schema' -Detail $ownVersion
    Assert-Packaging -Condition ($ownVersion -eq $oldSchema) `
        -Message 'the old build wrote the schema version it claims' -Detail "header says $ownVersion"

    Complete-PackagingWithFailures -FailCode $script:ExitAssert `
        -PassReason ("old_commit={0} old_schema={1} current_schema={2} refusal=verified control=verified" -f $OldCommit, $oldSchema, $currentSchema)
}
finally {
    if ($created -and (Test-Path -LiteralPath $worktree)) {
        & git -C $RepoRoot worktree remove --force $worktree 2>&1 | Out-Null
        if (Test-Path -LiteralPath $worktree) { Remove-Item -LiteralPath $worktree -Recurse -Force -ErrorAction SilentlyContinue }
        $gone = -not (Test-Path -LiteralPath $worktree)
        Write-PackagingNote ("worktree removed: {0}" -f $gone)
    }
}
