#requires -Version 7.0
<#
.SYNOPSIS
    Kill a live `fault-harness` process at one of the three save-path windows, then
    verify in a *separate* process that the save index still resolves to a readable,
    hash-matching generation.

.DESCRIPTION
    Three windows, mirroring jobs/JOB-0004-simulation-slice/contract.md S1 and
    docs/04-contracts-and-verification.md section 8:

      write-start  the process dies inside SaveSink::write_snapshot, i.e. after the
                   snapshot temp file exists but before the snapshot bytes are
                   renamed into place and before any pointer commit.
      write-done   the snapshot bytes are durable on disk but the index still points
                   at the previous generation (deliberate `--orphan-window-ms` sleep
                   inside the harness's sink decorator; test-only, see README).
      save-done    the pointer commit completed (the harness then idles in a
                   deliberate `--after-commit-ms` quiet period); the new generation
                   and the previous one must both still be readable.

    After the kill this script starts a SECOND process (`fault-harness --verify`)
    that opens the index from scratch and asserts:
      * latest_save (and previous_save) exist and read back with a matching payload hash,
      * the world decodes and its state hash equals the indexed payload hash,
      * the generation that the killed process was working on is either absent
        (windows 1 and 2: the old generation is still authoritative) or complete
        and readable with its predecessor (window 3),
      * leftover temp files / orphan snapshot bytes left by the crash are detected.

    Exit codes: 0 = invariant held and the kill landed in the requested window,
                1 = failure (invariant broken, or the kill missed the window),
                2 = usage/setup problem (missing harness binary, bad parameters).

.PARAMETER KillAt
    Which stdout marker to kill at: write-start | write-done | save-done.

.PARAMETER KillGeneration
    The save generation the kill must hit. Must be >= 2 for write-start/write-done
    so that a previous generation exists to be authoritative.

.PARAMETER WorldDir
    Fresh world directory. The harness refuses to write into a directory that
    already holds a save index, so the caller owns cleaning this up.

.PARAMETER HarnessExe
    Path to fault-harness.exe. Defaults to $env:CARGO_TARGET_DIR\debug\fault-harness.exe
    or <repo>\.tmp\target-main\debug\fault-harness.exe.

.PARAMETER PayloadKib
    Size of the deterministic filler in the world name, in KiB. Widens the
    write_snapshot window (window 1) so the kill reliably lands inside it.

.PARAMETER OrphanWindowMs
    Deliberate sleep the harness performs *after* the snapshot bytes are durable and
    *before* it returns from write_snapshot, i.e. before the pointer commit. Widens
    window 2. Test-only.

.PARAMETER AfterCommitMs
    Deliberate sleep after commit_pointer returned. Widens window 3. Test-only.

.PARAMETER VerifyWorldDirOverride
    Point the verification process at a DIFFERENT directory than the one the harness
    wrote. Used for the negative control: verification must then fail and this
    script must exit 1.

.EXAMPLE
    pwsh -NoProfile -File tests/fault-injection/kill-at-window.ps1 `
        -KillAt write-start -KillGeneration 3 -PayloadKib 8192 `
        -WorldDir .tmp/fault-injection/w1

.EXAMPLE
    # Negative control: verification is pointed at a directory nothing ever wrote.
    pwsh -NoProfile -File tests/fault-injection/kill-at-window.ps1 `
        -KillAt write-start -KillGeneration 3 -PayloadKib 8192 `
        -WorldDir .tmp/fault-injection/neg -VerifyWorldDirOverride .tmp/fault-injection/neg-unwritten
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('write-start', 'write-done', 'save-done')]
    [string]$KillAt,

    [ValidateRange(1, 1000)]
    [int]$KillGeneration = 3,

    [Parameter(Mandatory = $true)]
    [string]$WorldDir,

    [string]$HarnessExe,

    [ValidateRange(1, 200)]
    [int]$Iterations = 6,

    [ValidateRange(0, 262144)]
    [int]$PayloadKib = 4096,

    [ValidateRange(0, 600000)]
    [int]$OrphanWindowMs = 0,

    [ValidateRange(0, 600000)]
    [int]$AfterCommitMs = 0,

    [ValidateRange(5, 600)]
    [int]$MarkerTimeoutSec = 60,

    # Milliseconds to sleep between temp-file polls. 0 spins with Thread.Sleep(0);
    # do NOT set 1, because Start-Sleep -Milliseconds 1 is quantised to the ~15.6ms
    # Windows timer tick and would make the window-1 kill miss its target.
    [ValidateRange(0, 50)]
    [int]$PollMs = 0,

    [string]$VerifyWorldDirOverride,

    [switch]$Quiet,

    [switch]$NoClean
)

Set-StrictMode -Version 3.0
$ErrorActionPreference = 'Stop'

# The snapshot container is a 55-byte header plus the payload (format v1).
$SnapshotHeaderLen = 55

$script:failures = [System.Collections.Generic.List[string]]::new()

function Add-Failure {
    param([string]$Message)
    $script:failures.Add($Message)
    Write-Host "failed_check=$Message"
}

function Write-Evidence {
    param([string]$Name, [string]$Value)
    Write-Host "evidence=$Name=$Value"
}

# Resolves a user-supplied path against the repository root, leaving an already
# absolute path untouched (Join-Path would happily glue the root onto a rooted
# path and produce something like D:\repo\D:\repo\.tmp\...).
function Resolve-RepoPath {
    param([string]$Path, [string]$RepoRoot)
    if ([System.IO.Path]::IsPathRooted($Path)) {
        return [System.IO.Path]::GetFullPath($Path)
    }
    return [System.IO.Path]::GetFullPath((Join-Path $RepoRoot $Path))
}

function Resolve-HarnessExe {
    param([string]$Explicit, [string]$RepoRoot)
    if ($Explicit) {
        if (-not (Test-Path -LiteralPath $Explicit -PathType Leaf)) {
            throw "harness binary not found: $Explicit (build it with: cargo build -p fault-harness)"
        }
        return (Resolve-Path -LiteralPath $Explicit).Path
    }
    $candidates = [System.Collections.Generic.List[string]]::new()
    if ($env:CARGO_TARGET_DIR) {
        $candidates.Add((Join-Path $env:CARGO_TARGET_DIR 'debug\fault-harness.exe'))
    }
    $candidates.Add((Join-Path $RepoRoot '.tmp\target-main\debug\fault-harness.exe'))
    $candidates.Add((Join-Path $RepoRoot 'target\debug\fault-harness.exe'))
    foreach ($candidate in $candidates) {
        if (Test-Path -LiteralPath $candidate -PathType Leaf) {
            return (Resolve-Path -LiteralPath $candidate).Path
        }
    }
    throw "harness binary not found (looked at: $($candidates -join ', ')); build it with: cargo build -p fault-harness"
}

# Parses a harness progress line such as
#   t_ms=23 phase=write-done generation=1 payload_len=1105 hash=b067...
# into a hashtable. Values never contain spaces.
function ConvertFrom-Marker {
    param([string]$Line)
    $fields = @{}
    foreach ($token in ($Line -split '\s+')) {
        $eq = $token.IndexOf('=')
        if ($eq -gt 0) {
            $fields[$token.Substring(0, $eq)] = $token.Substring($eq + 1)
        }
    }
    return $fields
}

# Snapshot temp files live next to the target as `.<name>.tmp-<pid>-<counter>`;
# a SIGKILL leaves them behind because the cleanup runs on the error path only.
function Get-SnapshotTempFiles {
    param([string]$SnapshotRoot)
    if (-not (Test-Path -LiteralPath $SnapshotRoot -PathType Container)) { return @() }
    try {
        $found = [System.IO.Directory]::GetFiles($SnapshotRoot, '*', [System.IO.SearchOption]::AllDirectories)
    } catch {
        # The writer may be creating/removing directories under us; a transient
        # enumeration failure just means "not visible yet, try again".
        return @()
    }
    $temps = @()
    foreach ($path in $found) {
        $name = [System.IO.Path]::GetFileName($path)
        if ($name.StartsWith('.') -and $name.Contains('.tmp-')) { $temps += $path }
    }
    return $temps
}

# Returns the first snapshot temp file under the root, or $null. Deliberately
# allocation-light and single-pass: it runs inside the window-1 spin loop where
# every millisecond between "temp file visible" and "Stop-Process" counts.
function Find-SnapshotTempFile {
    param([string]$SnapshotRoot)
    if (-not (Test-Path -LiteralPath $SnapshotRoot -PathType Container)) { return $null }
    try {
        $found = [System.IO.Directory]::GetFiles($SnapshotRoot, '*', [System.IO.SearchOption]::AllDirectories)
    } catch {
        return $null
    }
    foreach ($path in $found) {
        $name = [System.IO.Path]::GetFileName($path)
        if ($name.Length -gt 0 -and $name[0] -eq '.' -and $name.Contains('.tmp-')) { return $path }
    }
    return $null
}

function Invoke-HarnessVerify {
    param(
        [string]$Exe,
        [string[]]$Arguments,
        [int]$TimeoutSec
    )
    $psi = [System.Diagnostics.ProcessStartInfo]::new()
    $psi.FileName = $Exe
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.CreateNoWindow = $true
    foreach ($argument in $Arguments) { [void]$psi.ArgumentList.Add($argument) }

    $process = [System.Diagnostics.Process]::new()
    $process.StartInfo = $psi
    [void]$process.Start()
    $stdoutTask = $process.StandardOutput.ReadToEndAsync()
    $stderrTask = $process.StandardError.ReadToEndAsync()
    if (-not $process.WaitForExit($TimeoutSec * 1000)) {
        try { $process.Kill($true) } catch { }
        throw "verification process did not exit within ${TimeoutSec}s"
    }
    $process.WaitForExit()
    [void]$stdoutTask.Wait(5000)
    [void]$stderrTask.Wait(5000)
    return [pscustomobject]@{
        ExitCode = $process.ExitCode
        Stdout   = $stdoutTask.Result
        Stderr   = $stderrTask.Result
    }
}

# ---------------------------------------------------------------------------
# main
# ---------------------------------------------------------------------------

try {
    $repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
    $exe = Resolve-HarnessExe -Explicit $HarnessExe -RepoRoot $repoRoot

    if ($KillAt -ne 'save-done' -and $KillGeneration -lt 2) {
        throw "-KillGeneration must be >= 2 for -KillAt $KillAt so that a previous generation exists to stay authoritative"
    }

    $worldDirFull = Resolve-RepoPath -Path $WorldDir -RepoRoot $repoRoot
    if (-not $NoClean) {
        if (Test-Path -LiteralPath $worldDirFull) { Remove-Item -LiteralPath $worldDirFull -Recurse -Force }
    }
    New-Item -ItemType Directory -Force -Path $worldDirFull | Out-Null

    $verifyDir = $worldDirFull
    if ($VerifyWorldDirOverride) {
        $verifyDir = Resolve-RepoPath -Path $VerifyWorldDirOverride -RepoRoot $repoRoot
    }

    Write-Host "window kill_at=$KillAt generation=$KillGeneration world_dir=$worldDirFull"
    Write-Evidence 'harness_exe' $exe
    Write-Evidence 'payload_kib' "$PayloadKib"
    Write-Evidence 'iterations' "$Iterations"

    $writerArgs = [System.Collections.Generic.List[string]]::new()
    $writerArgs.Add('--world-dir')
    $writerArgs.Add($worldDirFull)
    $writerArgs.Add('--iterations')
    $writerArgs.Add("$Iterations")
    $writerArgs.Add('--payload-kib')
    $writerArgs.Add("$PayloadKib")
    if ($OrphanWindowMs -gt 0) {
        $writerArgs.Add('--orphan-window-ms')
        $writerArgs.Add("$OrphanWindowMs")
    }
    if ($AfterCommitMs -gt 0) {
        $writerArgs.Add('--after-commit-ms')
        $writerArgs.Add("$AfterCommitMs")
    }

    $psi = [System.Diagnostics.ProcessStartInfo]::new()
    $psi.FileName = $exe
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.CreateNoWindow = $true
    $psi.WorkingDirectory = $repoRoot
    foreach ($argument in $writerArgs) { [void]$psi.ArgumentList.Add($argument) }

    $writer = [System.Diagnostics.Process]::new()
    $writer.StartInfo = $psi
    [void]$writer.Start()
    $stderrTask = $writer.StandardError.ReadToEndAsync()
    $reader = $writer.StandardOutput

    Write-Evidence 'writer_pid' "$($writer.Id)"

    $lines = [System.Collections.Generic.List[string]]::new()
    $saveHashes = @{}      # generation -> payload hash printed by phase=save-done
    $writeHashes = @{}     # generation -> payload hash printed by phase=write-done
    $tMs = @{}             # "phase:generation" -> harness t_ms
    $sawPhaseForTarget = @{}   # phase -> $true when seen for KillGeneration
    $killed = $false
    $killSignal = [System.Diagnostics.Stopwatch]::new()
    $killToExitMs = -1
    $markerReadToKillMs = -1
    $tempFilesAtKill = @()
    $tempBytesAtKill = -1
    $expectedSnapshotBytes = -1
    $worldIdHex = $null
    $finishedNormally = $false
    $harnessWriteStartedAt = -1

    $deadline = [DateTime]::UtcNow.AddSeconds($MarkerTimeoutSec)
    $pending = $reader.ReadLineAsync()

    while ($true) {
        if ($null -eq $pending) { break }
        if (-not $pending.Wait(250)) {
            if (-not $killed -and [DateTime]::UtcNow -gt $deadline) {
                Add-Failure "timed out after ${MarkerTimeoutSec}s waiting for phase=$KillAt generation=$KillGeneration"
                break
            }
            continue
        }
        $line = $pending.Result
        if ($null -eq $line) { break }
        $pending = $reader.ReadLineAsync()

        $lines.Add($line)
        if (-not $Quiet) { Write-Host "  harness| $line" }

        $marker = ConvertFrom-Marker -Line $line
        if (-not $marker.ContainsKey('phase')) {
            if ($marker.ContainsKey('world_id')) { $worldIdHex = $marker['world_id'] }
            if ($line -match 'harness=finished') { $finishedNormally = $true }
            continue
        }

        $phase = $marker['phase']
        $generation = if ($marker.ContainsKey('generation')) { [int]$marker['generation'] } else { 0 }
        $key = "${phase}:${generation}"
        if ($marker.ContainsKey('t_ms')) { $tMs[$key] = [int]$marker['t_ms'] }
        if ($phase -eq 'save-done' -and $marker.ContainsKey('hash')) { $saveHashes[$generation] = $marker['hash'] }
        if ($phase -eq 'write-done' -and $marker.ContainsKey('hash')) { $writeHashes[$generation] = $marker['hash'] }
        if ($phase -eq 'write-start' -and $generation -eq $KillGeneration -and $marker.ContainsKey('payload_len')) {
            $expectedSnapshotBytes = [int]$marker['payload_len'] + $SnapshotHeaderLen
        }

        if ($killed) { continue }
        if ($phase -eq $KillAt -and $generation -eq $KillGeneration) {
            $sawPhaseForTarget[$phase] = $true
            $triggerAt = [System.Diagnostics.Stopwatch]::StartNew()

            if ($KillAt -eq 'write-start') {
                # A snapshot temp file is created before the bytes are written and
                # removed only once the rename succeeds, so its presence pins the
                # process inside write_snapshot (after the pointer target exists as a
                # file, before anything is committed). Kill the instant we see it, with
                # no extra work in between: on Windows the directory entry size is
                # updated when the WriteFile completes, so every microsecond spent
                # between observing the temp file and Stop-Process eats into the
                # remaining window before the rename.
                $snapshotRoot = Join-Path $worldDirFull 'snapshots'
                $pollSw = [System.Diagnostics.Stopwatch]::StartNew()
                $tempSeenAt = $null
                while ($pollSw.Elapsed.TotalSeconds -lt $MarkerTimeoutSec) {
                    $tempSeenAt = Find-SnapshotTempFile -SnapshotRoot $snapshotRoot
                    if ($tempSeenAt) { break }
                    if ($writer.HasExited) { break }
                    if ($PollMs -gt 0) {
                        Start-Sleep -Milliseconds $PollMs
                    } else {
                        [System.Threading.Thread]::Sleep(0)
                    }
                }
                $pollSw.Stop()
                Write-Evidence 'temp_file_poll_ms' ("{0:F2}" -f $pollSw.Elapsed.TotalMilliseconds)
                if (-not $tempSeenAt) {
                    Add-Failure "never observed a snapshot temp file under $snapshotRoot; the writer finished the write before the kill could land (increase -PayloadKib)"
                } else {
                    Write-Evidence 'temp_file_seen_at' $tempSeenAt
                    $tempFilesAtKill = @($tempSeenAt)
                }
            } elseif ($KillAt -eq 'write-done') {
                if ($OrphanWindowMs -le 0) {
                    Add-Failure 'window 2 needs -OrphanWindowMs > 0 so the process is still alive between write-done and commit-start'
                }
            } elseif ($KillAt -eq 'save-done') {
                if ($AfterCommitMs -le 0) {
                    Add-Failure 'window 3 needs -AfterCommitMs > 0 so the process is still alive after the commit'
                }
            }

            $markerReadToKillMs = $triggerAt.Elapsed.TotalMilliseconds
            $killSignal.Start()
            try {
                Stop-Process -Id $writer.Id -Force -ErrorAction Stop
                $killed = $true
            } catch {
                Add-Failure "Stop-Process failed: $($_.Exception.Message)"
            }
            if (-not $writer.WaitForExit(10000)) {
                Add-Failure 'writer process did not exit within 10s of Stop-Process -Force'
            }
            $killSignal.Stop()
            $killToExitMs = $killSignal.Elapsed.TotalMilliseconds
            $markerReadToKillMs = $markerReadToKillMs
            if ($killed) {
                Write-Evidence 'kill_marker' "phase=$KillAt generation=$KillGeneration"
                Write-Evidence 'marker_read_to_kill_ms' ("{0:F2}" -f $markerReadToKillMs)
                Write-Evidence 'kill_to_exit_ms' ("{0:F2}" -f $killToExitMs)
                if ($KillAt -eq 'write-start') {
                    # The process is dead, so the leftover temp file is frozen at the
                    # size it had when the kill landed: that is the write progress.
                    $tempFilesAtKill = @(Get-SnapshotTempFiles -SnapshotRoot (Join-Path $worldDirFull 'snapshots'))
                    if ($tempFilesAtKill.Count -gt 0) {
                        $tempBytesAtKill = (Get-Item -LiteralPath $tempFilesAtKill[0]).Length
                    }
                }
            }
        }
    }

    # Drain whatever the writer had already buffered before it died.
    $drainDeadline = [DateTime]::UtcNow.AddSeconds(10)
    while ([DateTime]::UtcNow -lt $drainDeadline) {
        $extra = $reader.ReadLineAsync()
        if (-not $extra.Wait(200)) { break }
        $trailing = $extra.Result
        if ($null -eq $trailing) { break }
        $lines.Add($trailing)
        if (-not $Quiet) { Write-Host "  harness| $trailing" }
        $marker = ConvertFrom-Marker -Line $trailing
        if ($marker.ContainsKey('phase')) {
            $phase = $marker['phase']
            $generation = if ($marker.ContainsKey('generation')) { [int]$marker['generation'] } else { 0 }
            if ($phase -eq 'save-done' -and $marker.ContainsKey('hash')) { $saveHashes[$generation] = $marker['hash'] }
            if ($phase -eq 'write-done' -and $marker.ContainsKey('hash')) { $writeHashes[$generation] = $marker['hash'] }
        }
    }

    [void]$stderrTask.Wait(5000)
    $writerStderr = $stderrTask.Result
    if (-not $killed) {
        if ($writer.HasExited) {
            Add-Failure "the writer exited on its own (exit code $($writer.ExitCode)) before the kill; the window was not hit"
        } else {
            Add-Failure 'the writer was never killed'
        }
    }
    if ($killed) {
        Write-Evidence 'harness_exit_code' "$($writer.ExitCode)"
    }
    if ($writerStderr) {
        foreach ($stderrLine in ($writerStderr -split "`r?`n")) {
            if ($stderrLine) { Write-Host "  harness-err| $stderrLine" }
        }
    }
    if ($finishedNormally) {
        Add-Failure 'the writer reached harness=finished, so the kill missed the requested window'
    }

    # ---- window validity: did the kill actually land inside the window? ----
    $sawWriteStart = [bool]($lines | Where-Object { $_ -match "phase=write-start generation=$KillGeneration(\s|$)" } | Select-Object -First 1)
    $sawWriteDone = [bool]($lines | Where-Object { $_ -match "phase=write-done generation=$KillGeneration(\s|$)" } | Select-Object -First 1)
    $sawCommitStart = [bool]($lines | Where-Object { $_ -match "phase=commit-start generation=$KillGeneration(\s|$)" } | Select-Object -First 1)
    $sawCommitDone = [bool]($lines | Where-Object { $_ -match "phase=commit-done generation=$KillGeneration(\s|$)" } | Select-Object -First 1)
    $sawSaveDone = [bool]($lines | Where-Object { $_ -match "phase=save-done generation=$KillGeneration(\s|$)" } | Select-Object -First 1)
    $next = $KillGeneration + 1
    $sawNextWriteStart = [bool]($lines | Where-Object { $_ -match "phase=write-start generation=$next(\s|$)" } | Select-Object -First 1)

    Write-Evidence 'markers_seen' "write_start=$sawWriteStart write_done=$sawWriteDone commit_start=$sawCommitStart commit_done=$sawCommitDone save_done=$sawSaveDone next_write_start=$sawNextWriteStart"

    switch ($KillAt) {
        'write-start' {
            if (-not $sawWriteStart) { Add-Failure "never saw phase=write-start generation=$KillGeneration" }
            if ($sawWriteDone) { Add-Failure "phase=write-done generation=$KillGeneration appeared before the kill: the process had already finished writing the snapshot, so this is not window 1 (increase -PayloadKib)" }
            if ($sawCommitStart) { Add-Failure "phase=commit-start generation=$KillGeneration appeared before the kill: the pointer commit had begun, so this is not window 1" }
            if ($tempFilesAtKill.Count -eq 0) { Add-Failure 'no snapshot temp file was present at kill time' }
            if ($tempFilesAtKill.Count -gt 0) {
                Write-Evidence 'temp_file_left_on_disk' "$($tempFilesAtKill[0])"
                if ($tempBytesAtKill -ge 0) {
                    Write-Evidence 'temp_bytes_left_on_disk' "$tempBytesAtKill"
                }
                if ($expectedSnapshotBytes -gt 0 -and $tempBytesAtKill -ge 0) {
                    Write-Evidence 'expected_snapshot_bytes' "$expectedSnapshotBytes"
                    Write-Evidence 'temp_write_incomplete' "$([bool]($tempBytesAtKill -lt $expectedSnapshotBytes))"
                }
            }
        }
        'write-done' {
            if (-not $sawWriteDone) { Add-Failure "never saw phase=write-done generation=$KillGeneration" }
            if ($sawCommitStart) { Add-Failure "phase=commit-start generation=$KillGeneration appeared before the kill: the pointer commit had begun, so this is not the orphan window" }
            if ($sawSaveDone) { Add-Failure "phase=save-done generation=$KillGeneration appeared before the kill, so the save completed" }
        }
        'save-done' {
            if (-not $sawCommitDone) { Add-Failure "never saw phase=commit-done generation=$KillGeneration" }
            if (-not $sawSaveDone) { Add-Failure "never saw phase=save-done generation=$KillGeneration" }
        }
    }

    # ---- expectations for the verification process ----
    $previousGeneration = $KillGeneration - 1
    $previousHash = $null
    if ($previousGeneration -ge 1) {
        if ($saveHashes.ContainsKey($previousGeneration)) {
            $previousHash = $saveHashes[$previousGeneration]
        } else {
            Add-Failure "no phase=save-done hash observed for generation $previousGeneration (needed to prove the previous generation stayed authoritative)"
        }
        if ($tMs.ContainsKey("write-start:${previousGeneration}") -and $tMs.ContainsKey("write-done:${previousGeneration}")) {
            $observedWriteMs = $tMs["write-done:${previousGeneration}"] - $tMs["write-start:${previousGeneration}"]
            Write-Evidence 'observed_prev_write_ms' "$observedWriteMs"
            $harnessWriteStartedAt = $observedWriteMs
        }
    }

    $verifyArgs = [System.Collections.Generic.List[string]]::new()
    $verifyArgs.Add('--verify')
    $verifyArgs.Add('--world-dir')
    $verifyArgs.Add($verifyDir)

    switch ($KillAt) {
        'write-start' {
            if ($previousHash) {
                $verifyArgs.Add('--expect-latest'); $verifyArgs.Add("$previousGeneration")
                $verifyArgs.Add('--expect-latest-hash'); $verifyArgs.Add($previousHash)
            }
            $verifyArgs.Add('--forbid-generation'); $verifyArgs.Add("$KillGeneration")
            $verifyArgs.Add('--expect-temp-file')
        }
        'write-done' {
            if ($previousHash) {
                $verifyArgs.Add('--expect-latest'); $verifyArgs.Add("$previousGeneration")
                $verifyArgs.Add('--expect-latest-hash'); $verifyArgs.Add($previousHash)
            }
            $verifyArgs.Add('--forbid-generation'); $verifyArgs.Add("$KillGeneration")
            $orphanHash = if ($writeHashes.ContainsKey($KillGeneration)) { $writeHashes[$KillGeneration] } else { $null }
            if ($orphanHash) {
                $verifyArgs.Add('--expect-orphan-hash'); $verifyArgs.Add($orphanHash)
            } else {
                Add-Failure "no phase=write-done hash observed for generation $KillGeneration, so the orphan bytes cannot be identified"
            }
        }
        'save-done' {
            $ownHash = if ($saveHashes.ContainsKey($KillGeneration)) { $saveHashes[$KillGeneration] } else { $null }
            if ($ownHash) {
                $verifyArgs.Add('--expect-latest'); $verifyArgs.Add("$KillGeneration")
                $verifyArgs.Add('--expect-latest-hash'); $verifyArgs.Add($ownHash)
            } else {
                Add-Failure "no phase=save-done hash observed for generation $KillGeneration"
            }
            if ($previousHash) {
                $verifyArgs.Add('--expect-previous'); $verifyArgs.Add("$previousGeneration")
                $verifyArgs.Add('--expect-previous-hash'); $verifyArgs.Add($previousHash)
            }
        }
    }

    # ---- separate verification process ----
    Write-Host ('verify_args ' + ($verifyArgs -join ' '))
    $verify = Invoke-HarnessVerify -Exe $exe -Arguments @($verifyArgs) -TimeoutSec 120
    # Verification lines all carry a `t_ms=N ` prefix; strip it so the evidence is
    # readable, then echo every line (the report quotes them) unless -Quiet, where
    # only summaries and failures are shown.
    foreach ($rawVerifyLine in ($verify.Stdout -split "`r?`n")) {
        if (-not $rawVerifyLine) { continue }
        $visible = $rawVerifyLine -replace '^t_ms=\d+\s+', ''
        if (-not $Quiet -or $visible -match '^(verify=|failed_check=|check=.*result=FAIL)') {
            Write-Host "  verify| $visible"
        }
    }
    if ($verify.Stderr) {
        foreach ($stderrLine in ($verify.Stderr -split "`r?`n")) {
            if ($stderrLine) { Write-Host "  verify-err| $stderrLine" }
        }
    }
    Write-Evidence 'verify_exit' "$($verify.ExitCode)"
    Write-Evidence 'verify_summary' (($verify.Stdout -split "`r?`n" | Where-Object { $_ -match '\bverify=(PASS|FAIL)' }) -join '; ')
    Write-Evidence 'verify_failed_checks' (($verify.Stdout -split "`r?`n" | Where-Object { $_ -match '\bfailed_check=' }) -join '; ')
    if ($verify.ExitCode -ne 0) {
        Add-Failure "verification process exited $($verify.ExitCode); the invariant does not hold for this crash point"
    }

    # Orphan snapshot bytes the crash left behind are evidence, not a failure.
    if ($KillAt -eq 'write-done' -and $worldIdHex -and $writeHashes.ContainsKey($KillGeneration)) {
        $orphanPath = Join-Path $worldDirFull (Join-Path "snapshots\$worldIdHex" "$($writeHashes[$KillGeneration]).wcsnap")
        if (Test-Path -LiteralPath $orphanPath -PathType Leaf) {
            Write-Evidence 'orphan_file' "$orphanPath"
            Write-Evidence 'orphan_bytes' "$((Get-Item -LiteralPath $orphanPath).Length)"
        } else {
            Add-Failure "the orphan snapshot file for generation $KillGeneration is missing: $orphanPath"
        }
    }
    if ($KillAt -eq 'write-start') {
        $leftover = @(Get-SnapshotTempFiles -SnapshotRoot (Join-Path $worldDirFull 'snapshots'))
        Write-Evidence 'leftover_temp_files' "$($leftover.Count)"
    }
}
catch {
    Add-Failure "setup: $($_.Exception.Message)"
}

if ($script:failures.Count -gt 0) {
    Write-Host "window kill_at=$KillAt generation=$KillGeneration"
    Write-Host 'window_result=FAIL'
    exit 1
}

Write-Host "window kill_at=$KillAt generation=$KillGeneration"
Write-Host 'window_result=PASS'
exit 0