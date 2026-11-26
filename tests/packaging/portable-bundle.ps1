#requires -Version 7.0
<#
.SYNOPSIS
    Assembles a portable WorldCreation Studio folder and proves it runs from there.

.DESCRIPTION
    The portable package is the third gap on CAP-116 that can be closed on a machine with
    no signing certificate and no update server: "unzip and run" is a claim about where the
    product keeps its worlds, and it can be observed.

    What the host promised and did not do: `tests/packaging/lib/evidence-common.ps1` has
    listed `WORLDCREATION_DATA_DIR` among "every variable the product reads" since the
    clean-machine gate was written, and the clean-machine leg strips it so a
    machine-wide override cannot leak into a setup that is supposed to be untouched. The
    host never read it, so stripping it was a no-op and there was no portable mode at all.
    JOB-0050 gave the variable its meaning: environment override, then a `portable.marker`
    next to the executable (data lives in `.\data`), then Tauri's per-user app data
    directory.

    This gate asserts behaviour, not documentation:

      leg 1  a folder holding the host and a `portable.marker` runs, and the readiness line
             reports `data_dir` inside that folder. The front end then completes a real IPC
             round-trip (`list_worlds ok`), which is what proves the directory is usable
             rather than merely printed;
      leg 2  the same folder with `WORLDCREATION_DATA_DIR` set reports THAT directory, so an
             explicit choice outranks the marker;
      leg 3  the same folder WITHOUT the marker falls back to the per-user directory, which
             is what keeps "portable" a mode instead of a permanent global change.

    The per-user directory is fingerprinted around legs 1 and 2 and must be byte-for-byte
    unchanged: a portable run that quietly writes to `%APPDATA%` anyway is the exact defect
    this gate exists to catch, and "it reported the portable path" alone would not catch it.

    Mutations mutate the product, not the script. `-Mutation drop-environment` and
    `-Mutation drop-marker` each remove one branch of the precedence and must turn a
    specific leg red; the source is restored byte-for-byte afterwards.

.PARAMETER TimeoutSeconds
    Budget for the Tauri build. Default 1800: a cold Rust release build of the Tauri
    dependency tree is minutes, not seconds.

.PARAMETER ReadyTimeoutSeconds
    Budget for the host to print its readiness line, and separately for the front end to
    complete its first IPC command. Default 120.

.PARAMETER TargetDir
    Cargo target directory. Defaults to CARGO_TARGET_DIR when set, else
    `<repo>\.tmp\target-k7` (shared with the other packaging gates).

.PARAMETER LogDir
    Where step and host logs land. Default `<repo>\.tmp\packaging\logs`.

.PARAMETER SkipBuild
    Reuse the executable already in the target directory instead of rebuilding. The
    freshness of that binary is then the caller's problem, and the gate says so in its
    output rather than implying it was built here.

.PARAMETER Mutation
    none (default), drop-environment, or drop-marker. Each mutation edits
    `apps/studio/src-tauri/src/lib.rs`, rebuilds, and runs only the leg that must fail.

.OUTPUTS
    Exit codes: 0 = PASS, 1 = assertion failed, 2 = missing artifact/precondition,
    3 = environment cannot answer the question, 4 = build failure. Always prints exactly
    one summary line starting with `PACKAGING: PASS` or `PACKAGING: FAIL`.

.EXAMPLE
    pwsh -NoProfile -File tests/packaging/portable-bundle.ps1

.EXAMPLE
    pwsh -NoProfile -File tests/packaging/portable-bundle.ps1 -Mutation drop-marker
#>
[CmdletBinding()]
param(
    [int]    $TimeoutSeconds = 1800,
    [int]    $ReadyTimeoutSeconds = 120,
    [string] $TargetDir,
    [string] $LogDir,
    [switch] $SkipBuild,
    [ValidateSet('none', 'drop-environment', 'drop-marker')]
    [string] $Mutation = 'none'
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$script:ExitPass        = 0
$script:ExitAssert      = 1
$script:ExitNoArtifact  = 2
$script:ExitUnavailable = 3
$script:ExitBuildFailed = 4

$RepoRoot  = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
$StudioDir = Join-Path $RepoRoot 'apps\studio'
$TauriConf = Join-Path $StudioDir 'src-tauri\tauri.conf.json'
$HostSource = Join-Path $StudioDir 'src-tauri\src\lib.rs'
$WorkRoot  = Join-Path $RepoRoot '.tmp\packaging'
$PortableRoot = Join-Path $WorkRoot 'portable'

if ([string]::IsNullOrWhiteSpace($LogDir)) { $LogDir = Join-Path $WorkRoot 'logs' }
if (-not [System.IO.Path]::IsPathRooted($LogDir)) { $LogDir = Join-Path $RepoRoot $LogDir }

. (Join-Path $PSScriptRoot 'lib\evidence-common.ps1')

# This gate builds a RELEASE host, while `tests/smoke/e2e-smoke.ps1` looks for a DEBUG one in
# whichever target directory `CARGO_TARGET_DIR` names. Sharing that directory leaves both
# `debug\studio-host.exe` and `release\studio-host.exe` in one tree, and the smoke test then
# refuses with `ambiguous-artifact` — measured, not theorised. So this gate defaults to its own
# directory and never inherits CARGO_TARGET_DIR; pass -TargetDir to share one on purpose.
if ([string]::IsNullOrWhiteSpace($TargetDir)) {
    $TargetDir = Join-Path $RepoRoot '.tmp\target-portable'
}
if (-not [System.IO.Path]::IsPathRooted($TargetDir)) { $TargetDir = Join-Path $RepoRoot $TargetDir }
Initialize-PackagingContext -LogDir $LogDir | Out-Null
$product = Get-PackagingProductInfo -TauriConf $TauriConf

Write-PackagingSection 'portable package'
Write-PackagingDetail -Name 'repo'      -Detail $RepoRoot
Write-PackagingDetail -Name 'target'    -Detail $TargetDir
Write-PackagingDetail -Name 'product'   -Detail "$($product.ProductName) $($product.Version)"
Write-PackagingDetail -Name 'identifier'-Detail $product.Identifier
Write-PackagingDetail -Name 'mutation'  -Detail $Mutation

# ---------------------------------------------------------------------------------------------
# The mutation edits the product. The pristine text is held in memory and written back in the
# `finally`, so a crash mid-run cannot leave a mutated source behind.
# ---------------------------------------------------------------------------------------------

$script:PortableHostSourceOriginal = $null
$script:PortableHostSourceTimestamp = $null
$script:PortableMutated = $false
$script:PortablePerUserExistedBefore = $true

function Set-PortableMutation {
    param([string]$Path, [string]$Kind)
    $text = [System.IO.File]::ReadAllText($Path)
    # The precedence call is the only place the three inputs meet, so both mutations are
    # single-argument edits there: dropping a branch cannot be done by deleting code that
    # four tests also reference.
    $pattern = '(?s)(data_dir_choice\(\s*base\.as_deref\(\),\s*)(env_override\.as_deref\(\)|None)(,\s*)(portable_marker|false)'
    $m = [regex]::Match($text, $pattern)
    if (-not $m.Success) { return $false }
    $replacement = switch ($Kind) {
        'drop-environment' { $m.Groups[1].Value + 'None' + $m.Groups[3].Value + $m.Groups[4].Value }
        'drop-marker'      { $m.Groups[1].Value + $m.Groups[2].Value + $m.Groups[3].Value + 'false' }
        default            { $null }
    }
    if (-not $replacement -or $replacement -eq $m.Value) { return $false }
    $script:PortableHostSourceOriginal = $text
    $script:PortableHostSourceTimestamp = (Get-Item -LiteralPath $Path).LastWriteTimeUtc
    [System.IO.File]::WriteAllText($Path, $text.Replace($m.Value, $replacement), (New-Object System.Text.UTF8Encoding($false)))
    $script:PortableMutated = $true
    return $true
}

function Restore-PortableMutation {
    if (-not $script:PortableMutated) { return }
    $encoder = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($HostSource, $script:PortableHostSourceOriginal, $encoder)
    # The timestamp is part of "restored". Two gates downstream judge freshness by mtime, so a
    # byte-identical file that is newer than the artifacts built from it makes them refuse the
    # tree over a mutation that no longer exists.
    if ($null -ne $script:PortableHostSourceTimestamp) {
        (Get-Item -LiteralPath $HostSource).LastWriteTimeUtc = $script:PortableHostSourceTimestamp
    }
    $script:PortableMutated = $false
    $restored = [System.IO.File]::ReadAllText($HostSource)
    $stampOk = ($null -eq $script:PortableHostSourceTimestamp) -or
        ((Get-Item -LiteralPath $HostSource).LastWriteTimeUtc -eq $script:PortableHostSourceTimestamp)
    Write-PackagingNote ("mutation restored: lib.rs byte-identical: {0} timestamp-restored: {1}" -f `
        ($restored -eq $script:PortableHostSourceOriginal), $stampOk)
}

# ---------------------------------------------------------------------------------------------
# Launch helper. `Start-PackagingApp` stops at the readiness line, which is exactly right for the
# installer gate (it asks which directory was resolved) and too early for this one, which also
# needs the first IPC command to complete: that is what proves the directory can be opened.
# ---------------------------------------------------------------------------------------------

function Read-PortableLog {
    param([string[]]$Paths)
    $parts = foreach ($path in $Paths) {
        if (Test-Path -LiteralPath $path) {
            try { Get-Content -LiteralPath $path -Raw -ErrorAction Stop } catch { '' }
        }
    }
    return (@($parts) -join "`n")
}

function Stop-PortableProcess {
    param([System.Diagnostics.Process]$Process)
    try {
        if (-not $Process.HasExited) {
            $Process.Kill($true)
            $null = $Process.WaitForExit(10000)
        }
    } catch {
        Write-PackagingWarn "could not kill pid $($Process.Id): $($_.Exception.Message)"
    }
}

function Invoke-PortableHost {
    param(
        [Parameter(Mandatory)][string]$ExePath,
        [Parameter(Mandatory)][string]$WorkingDirectory,
        [Parameter(Mandatory)][string]$Label,
        [hashtable]$Environment
    )

    $stdout = New-PackagingLogPath -Stem "portable-$Label-stdout"
    $stderr = New-PackagingLogPath -Stem "portable-$Label-stderr"

    $saved = @{}
    if ($Environment) {
        foreach ($key in @($Environment.Keys)) {
            $saved[$key] = [Environment]::GetEnvironmentVariable($key, 'Process')
            $value = $Environment[$key]
            if ($null -eq $value) { Remove-Item -LiteralPath "Env:$key" -ErrorAction SilentlyContinue }
            else { Set-Item -LiteralPath "Env:$key" -Value ([string]$value) }
        }
    }
    try {
        $proc = Start-Process -FilePath $ExePath -WorkingDirectory $WorkingDirectory -PassThru `
            -RedirectStandardOutput $stdout -RedirectStandardError $stderr
    } finally {
        foreach ($key in @($saved.Keys)) {
            $value = $saved[$key]
            if ($null -eq $value) { Remove-Item -LiteralPath "Env:$key" -ErrorAction SilentlyContinue }
            else { Set-Item -LiteralPath "Env:$key" -Value ([string]$value) }
        }
    }

    $readyLine   = $null
    $commandLine = $null
    $exitedEarly = $false
    $deadline = (Get-Date).AddSeconds($ReadyTimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 250
        $text = Read-PortableLog -Paths @($stdout, $stderr)
        if ($text) {
            foreach ($line in ($text -split "`r?`n")) {
                if (-not $readyLine -and $line -match 'studio: ready') { $readyLine = $line.Trim() }
                if (-not $commandLine -and $line -match '(get_app_info|list_worlds|projection_query) (ok|failed)') {
                    $commandLine = $line.Trim()
                }
            }
        }
        if ($readyLine -and $commandLine) { break }
        if ($proc.HasExited) { $exitedEarly = $true; break }
    }

    $dataDir = $null
    if ($readyLine) {
        $m = [regex]::Match($readyLine, 'data_dir=(?<v>.+?)(?:\s+log_file=.*)?$')
        if ($m.Success) { $dataDir = $m.Groups['v'].Value.Trim() }
    }

    $exitCode = $null
    if ($proc.HasExited) { try { $exitCode = [int]$proc.ExitCode } catch { $exitCode = $null } }
    Stop-PortableProcess -Process $proc

    return [pscustomobject]@{
        Label       = $Label
        Ready       = [bool]$readyLine
        ReadyLine   = $readyLine
        DataDir     = $dataDir
        CommandLine = $commandLine
        CommandOk   = ($commandLine -match ' ok ')
        ExitedEarly = $exitedEarly
        ExitCode    = $exitCode
        StdOut      = $stdout
        StdErr      = $stderr
    }
}

function Show-PortableFailure {
    param([pscustomobject]$Run)
    $tail = Get-PackagingTail -Path $Run.StdOut -Lines 25
    Write-PackagingWarn "leg $($Run.Label) log tail:"
    foreach ($line in ($tail -split "`r?`n")) { Write-Host "     $line" }
}

# ---------------------------------------------------------------------------------------------
# Build (or reuse) the executable the portable folder will ship.
# ---------------------------------------------------------------------------------------------

$hostExe = Join-Path $TargetDir ("release\{0}" -f $product.HostExeName)

Write-PackagingSection 'host executable'

if ($SkipBuild) {
    Write-PackagingWarn 'reusing the executable already in the target directory (-SkipBuild); it was not built by this run'
} else {
    # A plain `cargo build` is not enough: it produces the dev binary that loads devUrl and
    # renders ERR_CONNECTION_REFUSED. `--no-bundle` is the same production build the installer
    # uses, minus the NSIS step this gate does not need.
    $env:CARGO_TARGET_DIR = $TargetDir
    $body = @'
$ErrorActionPreference = 'Stop'
pnpm --dir apps/studio exec tauri build --no-bundle
exit $LASTEXITCODE
'@
    $build = Invoke-PackagingStep -Name 'portable-build' -Body $body -TimeoutSeconds $TimeoutSeconds `
        -LogDir $LogDir -WorkingDirectory $RepoRoot
    Write-PackagingDetail -Name 'build' -Detail ("exit={0} seconds={1}" -f $build.ExitCode, $build.Seconds)

    if ($build.TimedOut) {
        Complete-Packaging -Verdict 'FAIL' -Code $script:ExitUnavailable `
            -Reason ("reason=build-timeout after={0}s budget={1}s" -f $build.Seconds, $TimeoutSeconds)
    }
    $buildLog = (Read-PortableLog -Paths @($build.StdOut, $build.StdErr))
    if ($build.ExitCode -ne 0) {
        Write-PackagingWarn 'build log tail:'
        foreach ($line in ((Get-PackagingTail -Path $build.StdErr -Lines 25) -split "`r?`n")) { Write-Host "     $line" }
        Complete-Packaging -Verdict 'FAIL' -Code $script:ExitBuildFailed `
            -Reason ("reason=build-failed exit={0}" -f $build.ExitCode)
    }
    if ($buildLog -notmatch 'Compiling studio-host') {
        # Comparing or shipping a cached executable would prove nothing about the source in
        # front of the reader, and saying so is cheaper than a later archaeology session.
        Complete-Packaging -Verdict 'FAIL' -Code $script:ExitNoArtifact `
            -Reason "reason=not-rebuilt detail='the build log never mentions Compiling studio-host'"
    }
}

if (-not (Test-Path -LiteralPath $hostExe)) {
    Complete-Packaging -Verdict 'FAIL' -Code $script:ExitNoArtifact `
        -Reason ("reason=no-executable path={0}" -f ($hostExe.Replace('\', '/')))
}

$hostInfo = Get-Item -LiteralPath $hostExe
Write-PackagingDetail -Name 'host' -Detail ("{0:N0} bytes sha256 {1}" -f $hostInfo.Length, (Get-PackagingFileSha256 -Path $hostExe))
$touchTime = $hostInfo.LastWriteTime

# ---------------------------------------------------------------------------------------------
# Assemble the portable folder: the executable plus the marker. Nothing else is copied, and
# that is the point — the package is small enough to read.
# ---------------------------------------------------------------------------------------------

$stamp = (Get-Date).ToUniversalTime().ToString('yyyyMMddTHHmmssZ')
$portable = Join-Path $PortableRoot ("worldcreation-portable-{0}" -f $stamp)
$portableData = Join-Path $portable 'data'
$marker = Join-Path $portable 'portable.marker'

if ($Mutation -ne 'none') {
    if (-not (Set-PortableMutation -Path $HostSource -Kind $Mutation)) {
        Complete-Packaging -Verdict 'FAIL' -Code $script:ExitUnavailable `
            -Reason ("reason=mutation-not-applied mutation={0} detail='data_dir_choice call site not found'" -f $Mutation)
    }
    Write-PackagingNote "mutation applied: $Mutation"
}

try {
    if ($Mutation -ne 'none') {
        # The mutated source needs its own build; reusing the pristine executable would make
        # the mutation invisible.
        $env:CARGO_TARGET_DIR = $TargetDir
        $body = @'
$ErrorActionPreference = 'Stop'
pnpm --dir apps/studio exec tauri build --no-bundle
exit $LASTEXITCODE
'@
        $rebuild = Invoke-PackagingStep -Name "portable-build-$Mutation" -Body $body -TimeoutSeconds $TimeoutSeconds `
            -LogDir $LogDir -WorkingDirectory $RepoRoot
        if ($rebuild.ExitCode -ne 0) {
            Complete-Packaging -Verdict 'FAIL' -Code $script:ExitBuildFailed `
                -Reason ("reason=mutation-build-failed mutation={0} exit={1}" -f $Mutation, $rebuild.ExitCode)
        }
        $hostInfo = Get-Item -LiteralPath $hostExe
        Write-PackagingNote ("mutated host: {0:N0} bytes, written {1:HH:mm:ss} (pristine was {2:HH:mm:ss})" -f `
            $hostInfo.Length, $hostInfo.LastWriteTime, $touchTime)
    }

    New-Item -ItemType Directory -Force -Path $portable | Out-Null
    Copy-Item -LiteralPath $hostExe -Destination (Join-Path $portable $product.HostExeName) -Force
    $portableExe = Join-Path $portable $product.HostExeName
    [System.IO.File]::WriteAllText($marker, "This file makes the folder next to it a portable WorldCreation Studio install.`nThe program keeps its worlds in .\data instead of %APPDATA%.`nDelete this file to use the per-user location again.`n", (New-Object System.Text.UTF8Encoding($false)))

    Write-PackagingSection 'the portable folder'
    Write-PackagingDetail -Name 'folder' -Detail $portable
    foreach ($entry in @(Get-ChildItem -LiteralPath $portable -Force | Sort-Object Name)) {
        Write-PackagingDetail -Name $entry.Name -Detail ("{0:N0} bytes" -f $entry.Length)
    }

    # The per-user directory is fingerprinted before the first launch: a portable run that also
    # writes there is the failure this whole gate is about, and "it printed the portable path"
    # cannot see it.
    $perUserDir = Join-Path $env:APPDATA $product.Identifier
    $perUserExistedBefore = Test-Path -LiteralPath $perUserDir
    $script:PortablePerUserExistedBefore = $perUserExistedBefore
    $perUserBefore = Get-PackagingTreeFingerprint -Path $perUserDir
    Write-PackagingDetail -Name 'per-user dir' -Detail $perUserDir

    $altData = Join-Path $WorkRoot ("alt-data-{0}" -f $stamp)

    $failuresBefore = (Get-PackagingFailures).Count

    # ---- leg 1: portable folder, no environment override -------------------------------------
    Write-PackagingSection 'leg 1 — the folder runs, and its data lands beside it'
    $leg1 = Invoke-PortableHost -ExePath $portableExe -WorkingDirectory $portable -Label 'portable'
    Write-PackagingDetail -Name 'ready' -Detail $leg1.Ready
    Write-PackagingDetail -Name 'data_dir' -Detail ("{0}" -f $leg1.DataDir)
    Write-PackagingDetail -Name 'command' -Detail ("{0}" -f $leg1.CommandLine)

    Assert-Packaging -Condition $leg1.Ready -Message 'the host printed its readiness line' `
        -Detail ("exited_early={0} exit={1}" -f $leg1.ExitedEarly, $leg1.ExitCode)
    if (-not $leg1.Ready) { Show-PortableFailure -Run $leg1 }
    Assert-PackagingText -Message 'the resolved data dir is the one beside the executable' `
        -Actual $leg1.DataDir -Expected $portableData
    Assert-Packaging -Condition $leg1.CommandOk -Message 'the front end completed an IPC round-trip' `
        -Detail ("command='{0}'" -f $leg1.CommandLine)

    $portableDataExists = Test-Path -LiteralPath $portableData
    $portableFileCount = if ($portableDataExists) { @(Get-ChildItem -LiteralPath $portableData -Recurse -File -Force).Count } else { 0 }
    Assert-Packaging -Condition $portableDataExists -Message 'the portable data directory exists' `
        -Detail ("path={0} files={1}" -f $portableData, $portableFileCount)

    $perUserAfterLeg1 = Get-PackagingTreeFingerprint -Path $perUserDir
    $perUserChanges = @(Compare-PackagingFingerprint -Before $perUserBefore -After $perUserAfterLeg1)
    Assert-Packaging -Condition ($perUserChanges.Count -eq 0) `
        -Message 'the per-user directory was not touched by the portable run' `
        -Detail (($perUserChanges -join '; '))

    # ---- leg 2: the environment outranks the marker ------------------------------------------
    Write-PackagingSection 'leg 2 — an explicit WORLDCREATION_DATA_DIR wins'
    $leg2 = Invoke-PortableHost -ExePath $portableExe -WorkingDirectory $portable -Label 'env' `
        -Environment @{ WORLDCREATION_DATA_DIR = $altData }
    Write-PackagingDetail -Name 'ready' -Detail $leg2.Ready
    Write-PackagingDetail -Name 'data_dir' -Detail ("{0}" -f $leg2.DataDir)

    Assert-Packaging -Condition $leg2.Ready -Message 'the host printed its readiness line with the override set' `
        -Detail ("exited_early={0} exit={1}" -f $leg2.ExitedEarly, $leg2.ExitCode)
    if (-not $leg2.Ready) { Show-PortableFailure -Run $leg2 }
    Assert-PackagingText -Message 'the environment variable decided the data dir' `
        -Actual $leg2.DataDir -Expected $altData

    $perUserAfterLeg2 = Get-PackagingTreeFingerprint -Path $perUserDir
    $perUserChanges2 = @(Compare-PackagingFingerprint -Before $perUserBefore -After $perUserAfterLeg2)
    Assert-Packaging -Condition ($perUserChanges2.Count -eq 0) `
        -Message 'the per-user directory was not touched by the overridden run' `
        -Detail (($perUserChanges2 -join '; '))

    # ---- leg 3: without the marker it is not portable ----------------------------------------
    Write-PackagingSection 'leg 3 — without the marker the ordinary location is used'
    Remove-Item -LiteralPath $marker -Force
    $leg3 = Invoke-PortableHost -ExePath $portableExe -WorkingDirectory $portable -Label 'no-marker'
    Write-PackagingDetail -Name 'ready' -Detail $leg3.Ready
    Write-PackagingDetail -Name 'data_dir' -Detail ("{0}" -f $leg3.DataDir)

    Assert-Packaging -Condition $leg3.Ready -Message 'the host printed its readiness line without the marker' `
        -Detail ("exited_early={0} exit={1}" -f $leg3.ExitedEarly, $leg3.ExitCode)
    if (-not $leg3.Ready) { Show-PortableFailure -Run $leg3 }
    Assert-PackagingText -Message 'the per-user directory is used when no marker exists' `
        -Actual $leg3.DataDir -Expected $perUserDir

    $failuresAfter = (Get-PackagingFailures).Count
    $legFailures = $failuresAfter - $failuresBefore
    Write-PackagingDetail -Name 'assertions' -Detail ("{0} failed" -f $failuresAfter)

    # A mutation driver reads this verdict like any other run, so the reason names the leg it
    # was supposed to break: 'exit 1' alone would not tell a reader whether the right thing broke.
    if ($Mutation -ne 'none') {
        $tail = if ($legFailures -gt 0) { 'mutation-detected' } else { 'mutation-survived' }
        Complete-PackagingWithFailures -FailCode $script:ExitAssert `
            -PassReason ("mutation={0} {1} detail='a mutation that survives means this gate does not test what it claims'" -f $Mutation, $tail)
    }

    Complete-PackagingWithFailures -FailCode $script:ExitAssert `
        -PassReason ("portable_dir={0} host_sha256={1} per_user_untouched=true legs=3" -f `
            ($portable.Replace('\', '/')), (Get-PackagingFileSha256 -Path $portableExe))
}
finally {
    Restore-PortableMutation
    if ($Mutation -ne 'none' -and (Test-Path -LiteralPath $hostExe)) {
        # The mutated executable must not outlive the run. It is newer than the pristine
        # sources, so the e2e freshness check would bless it and the next gate would
        # validate a binary nobody can reproduce from the tree in front of them.
        Remove-Item -LiteralPath $hostExe -Force
        Write-PackagingNote 'removed the mutated executable: a -Mutation run leaves no artifact behind'
    }
    $perUserDirFinal = Join-Path $env:APPDATA $product.Identifier
    if ($script:PortablePerUserExistedBefore -eq $false -and (Test-Path -LiteralPath $perUserDirFinal)) {
        $left = @(Get-ChildItem -LiteralPath $perUserDirFinal -Recurse -Force -ErrorAction SilentlyContinue)
        if ($left.Count -eq 0) {
            Remove-Item -LiteralPath $perUserDirFinal -Force -ErrorAction SilentlyContinue
            Write-PackagingNote 'removed the per-user directory this gate created (it was empty)'
        } else {
            Write-PackagingWarn ("leaving {0} behind: it holds {1} item(s) the run wrote" -f $perUserDirFinal, $left.Count)
        }
    }
}
