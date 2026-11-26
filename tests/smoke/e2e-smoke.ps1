#requires -Version 7.0
<#
.SYNOPSIS
    Launches the built WorldCreation Studio desktop host and asserts it becomes ready.

.DESCRIPTION
    This is a real desktop end-to-end smoke test, not a component test: it starts the
    actual Tauri host executable as a process, captures its stdout/stderr, and requires
    all of the following before it reports PASS:

      0. The executable is not stale (freshness gate). Every later assertion is about the
         binary that was launched, so a binary older than the sources it is supposed to
         validate would make a PASS meaningless. Before launching anything the script
         compares the executable's mtime against the newest mtime among the files that are
         actually compiled or embedded into it (crates/**, the host crate, and the front
         end under apps/studio, see Get-FreshnessInputs). If the binary is older, the run
         fails with exit 4 and names the file it is behind; rebuild (or pass -Rebuild).
         An explicit -ExePath outside the build tree (an installed/copied binary, which is
         legitimately older than the tree) waives the gate, loudly and never silently.

      1. The host prints the literal readiness line `studio: ready ...`, which the host
         emits only after Tauri created and showed the main window, and that line carries
         a correlation id.
      2. The front end then completes one real command round-trip through WebView2 and the
         Tauri IPC bridge, which the host logs as `<command> ok correlation_id=...`.
          The command is whichever one the landing page issues: `list_worlds` then
          `projection_query` for the world page, `get_app_info` for the app-info page. The
          gate accepts an explicit list instead of pinning one name, because pinning one
          name made it report a false regression when JOB-0004 moved the default page, and
          it reports which command proved the round-trip.
         This is the part that proves the command path actually ran, rather than only
         proving that some process started.
      3. The process was still alive at that moment, closes cleanly when asked with
         WM_CLOSE, and exits with the expected exit code (0). A non-zero exit, a forced
         kill or a hung window is a FAIL, because "it printed ready and then crashed" is
         not a passing desktop app.

    See tests/smoke/README.md for the exact boundary of what this does and does not prove.

.PARAMETER ExePath
    Path to the built host executable. Defaults to $env:STUDIO_EXE; when both are absent
    the conventional cargo target directories are searched (the studio workspace first).

.PARAMETER Build
    Build the host before testing:
      pnpm -C apps/studio exec tauri build --debug --no-bundle
    Debug by default; a release build is never implied (release builds are windowed on
    Windows, so pass a release -ExePath yourself if you deliberately want to smoke one).
    Kept because CI's desktop job calls `-Build`; it is now an alias for -Rebuild.

.PARAMETER Rebuild
    Rebuild the host with the proven-good Tauri command above, then smoke the result. This
    is the opt-in fix for the freshness gate: without it a stale binary fails the run with
    exit 4 instead of producing a false PASS. The build duration is printed.

.PARAMETER TimeoutSeconds
    Budget for the readiness line. Default 120.

.PARAMETER CommandTimeoutSeconds
    Budget for the first `<command> ok correlation_id=` line after readiness. Default 30.

.PARAMETER GracefulExitSeconds
    Budget for the process to exit after WM_CLOSE. Default 20.

.PARAMETER ExpectedExitCode
    Exit code required after a clean window close. Default 0.

.PARAMETER ReadyText
    Literal readiness marker the host must print. Default 'studio: ready'.

.PARAMETER CorrelationPattern
    Regex that must match the captured output, proving the startup/command path really
    ran. Default 'correlation_id=\S+'.

.PARAMETER LogDir
    Directory for the captured logs. Default <repo>/.tmp/smoke.

.OUTPUTS
    Exit codes: 0 = PASS, 1 = assertion failed, 2 = artifact missing/unusable,
    3 = readiness timeout, 4 = build failed or the host executable is stale (the freshness
    gate refused to launch it, so nothing was proved about this tree). Always prints exactly
    one summary line starting with `E2E SMOKE: PASS` or `E2E SMOKE: FAIL`.

.EXAMPLE
    pwsh -NoProfile -File tests/smoke/e2e-smoke.ps1

.EXAMPLE
    pwsh -NoProfile -File tests/smoke/e2e-smoke.ps1 -Rebuild -TimeoutSeconds 240

.EXAMPLE
    pwsh -NoProfile -File tests/smoke/e2e-smoke.ps1 -Build -TimeoutSeconds 240

.EXAMPLE
    $env:STUDIO_EXE = 'apps/studio/src-tauri/target/release/studio-host.exe'
    pwsh -NoProfile -File tests/smoke/e2e-smoke.ps1
#>
[CmdletBinding()]
param(
    [string] $ExePath = $env:STUDIO_EXE,
    [switch] $Build,
    [switch] $Rebuild,
    [int]    $TimeoutSeconds        = 120,
    [int]    $CommandTimeoutSeconds = 30,
    [int]    $GracefulExitSeconds   = 20,
    [int]    $ExpectedExitCode      = 0,
    [string] $ReadyText             = 'studio: ready',
    [string] $CorrelationPattern    = 'correlation_id=\S+',
    [string] $LogDir
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$ExitPass        = 0
$ExitAssert      = 1
$ExitNoArtifact  = 2
$ExitTimeout     = 3
$ExitBuildFailed = 4

$RepoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path

$script:HostProcess = $null
$script:CombinedLog = $null

# ---------------------------------------------------------------------------
# helpers
# ---------------------------------------------------------------------------

function Write-Section {
    param([string] $Text)
    Write-Host ''
    Write-Host "== $Text" -ForegroundColor Cyan
}

function Write-Note {
    param([string] $Text)
    Write-Host "   $Text"
}

<#
.SYNOPSIS
    Reads a log file that another process is still writing.
.DESCRIPTION
    Get-Content can fail with a sharing violation while the host holds the file open, so
    the raw file is opened with FileShare.ReadWrite|Delete. Returns '' for a missing file
    (the capture file may not exist yet in the first polling iteration).
#>
function Get-LogText {
    param([Parameter(Mandatory)] [string] $Path)

    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) { return '' }
    try {
        $share  = [System.IO.FileShare]::ReadWrite -bor [System.IO.FileShare]::Delete
        $stream = [System.IO.File]::Open($Path, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, $share)
        try {
            $reader = [System.IO.StreamReader]::new($stream, [System.Text.Encoding]::UTF8, $true)
            try { return $reader.ReadToEnd() } finally { $reader.Dispose() }
        }
        finally { $stream.Dispose() }
    }
    catch {
        # Transient lock/IO failure: the caller polls, so returning what we have is safe.
        return ''
    }
}

function Get-LogTail {
    param([string] $Text, [int] $Lines = 40)

    if ([string]::IsNullOrWhiteSpace($Text)) { return '<log is empty>' }
    $all = @($Text -split "\r?\n" | Where-Object { $_ -ne '' })
    if ($all.Count -le $Lines) { return ($all -join [Environment]::NewLine) }
    return ((@($all | Select-Object -Last $Lines)) -join [Environment]::NewLine)
}

function Stop-HostProcess {
    param([System.Diagnostics.Process] $Process)

    if ($null -eq $Process) { return }
    try {
        if (-not $Process.HasExited) {
            $Process.Kill()
            [void] $Process.WaitForExit(10000)
        }
    }
    catch {
        # Best effort: the process may have exited between the check and the kill.
    }
}

function Save-CombinedLog {
    param([string] $StdOutPath, [string] $StdErrPath, [string] $CombinedPath)

    $stdout = Get-LogText -Path $StdOutPath
    $stderr = Get-LogText -Path $StdErrPath
    $merged = @(
        '--- stdout ---'
        $stdout.TrimEnd()
        ''
        '--- stderr ---'
        $stderr.TrimEnd()
    ) -join [Environment]::NewLine
    try { Set-Content -LiteralPath $CombinedPath -Value $merged -Encoding utf8NoBOM } catch { }
    return $merged
}

function Finish-Smoke {
    param(
        [int]    $Code,
        [string] $Verdict,
        [string] $Reason,
        [string] $LogPath
    )

    Stop-HostProcess -Process $script:HostProcess

    Write-Host ''
    if ($Verdict -eq 'PASS') {
        Write-Host "E2E SMOKE: PASS $Reason" -ForegroundColor Green
    }
    else {
        Write-Host "E2E SMOKE: FAIL exit=$Code $Reason" -ForegroundColor Red
        if ($LogPath) { Write-Host "E2E SMOKE: captured log: $LogPath" }
    }
    exit $Code
}

<#
.SYNOPSIS
    Polls the captured output until the pattern appears, the process exits, or time runs out.
#>
function Wait-ForOutput {
    param(
        [Parameter(Mandatory)] [string[]]                   $Path,
        [Parameter(Mandatory)] [string]                     $Pattern,
        [Parameter(Mandatory)] [int]                        $TimeoutSeconds,
        [Parameter(Mandatory)] [System.Diagnostics.Process] $Process,
        [switch]                                            $Literal
    )

    $stopwatch = [System.Diagnostics.Stopwatch]::StartNew()
    while ($true) {
        $buffer = ''
        foreach ($one in $Path) { $buffer += (Get-LogText -Path $one) }

        $hit = if ($Literal) { $buffer.Contains($Pattern) } else { [regex]::IsMatch($buffer, $Pattern) }
        if ($hit) {
            return [pscustomobject]@{ Found = $true; Exited = $false; Seconds = [math]::Round($stopwatch.Elapsed.TotalSeconds, 2); Text = $buffer }
        }
        if ($Process.HasExited) {
            return [pscustomobject]@{ Found = $false; Exited = $true; Seconds = [math]::Round($stopwatch.Elapsed.TotalSeconds, 2); Text = $buffer }
        }
        if ($stopwatch.Elapsed.TotalSeconds -ge $TimeoutSeconds) {
            return [pscustomobject]@{ Found = $false; Exited = $false; Seconds = [math]::Round($stopwatch.Elapsed.TotalSeconds, 2); Text = $buffer }
        }
        Start-Sleep -Milliseconds 200
    }
}

<#
.SYNOPSIS
    Finds candidate host executables in the conventional cargo target directories.
.DESCRIPTION
    Returns both the directories it looked at (so a failure can list them honestly) and
    the executables it considers plausible hosts.
#>
function Get-HostCandidates {
    param([Parameter(Mandatory)] [string] $RepoRootPath)

    $searched = [System.Collections.Generic.List[string]]::new()
    $found    = [System.Collections.Generic.List[string]]::new()

    $roots = @(
        [pscustomobject]@{ Path = (Join-Path $RepoRootPath 'apps\studio\src-tauri\target\debug');   HostWorkspace = $true  }
        [pscustomobject]@{ Path = (Join-Path $RepoRootPath 'apps\studio\src-tauri\target\release'); HostWorkspace = $true  }
        [pscustomobject]@{ Path = (Join-Path $RepoRootPath 'target\debug');                          HostWorkspace = $false }
        [pscustomobject]@{ Path = (Join-Path $RepoRootPath 'target\release');                        HostWorkspace = $false }
    )

    if (-not [string]::IsNullOrWhiteSpace($env:CARGO_TARGET_DIR)) {
        $customTargetDir = $env:CARGO_TARGET_DIR
        if (-not [System.IO.Path]::IsPathRooted($customTargetDir)) { $customTargetDir = Join-Path $RepoRootPath $customTargetDir }
        $roots += [pscustomobject]@{ Path = (Join-Path $customTargetDir 'debug');   HostWorkspace = $false }
        $roots += [pscustomobject]@{ Path = (Join-Path $customTargetDir 'release'); HostWorkspace = $false }
    }

    # Build helpers and other workspace dev binaries are never the desktop host.
    $neverHost = @('build-script-build', 'boundary-check', 'contracts-gen')

    foreach ($root in $roots) {
        if (-not (Test-Path -LiteralPath $root.Path -PathType Container)) { continue }
        if (-not $searched.Contains($root.Path)) { $searched.Add($root.Path) }

        $exes = @(Get-ChildItem -LiteralPath $root.Path -Filter '*.exe' -File -ErrorAction SilentlyContinue)
        foreach ($exe in $exes) {
            $name = [System.IO.Path]::GetFileNameWithoutExtension($exe.Name)
            if ($neverHost -contains $name) { continue }
            if ($name -like 'build-script-*') { continue }
            # The repo-root target directory also holds the workspace's own dev tools, so
            # there only a studio-named binary is credible. Picking a dev tool here would
            # make this test assert against the wrong process.
            if (-not $root.HostWorkspace -and $name -notlike '*studio*') { continue }
            if (-not $found.Contains($exe.FullName)) { $found.Add($exe.FullName) }
        }
    }

    return [pscustomobject]@{ Searched = $searched; Found = $found }
}

# ---------------------------------------------------------------------------
# helpers: freshness gate
# ---------------------------------------------------------------------------

function Format-UtcMtime {
    param([Parameter(Mandatory)] [datetime] $Value)

    return $Value.ToUniversalTime().ToString('yyyy-MM-dd HH:mm:ss') + 'Z'
}

function Format-Age {
    param([Parameter(Mandatory)] [timespan] $Span)

    if ($Span.TotalDays -ge 1) { return ('{0:N1}d' -f $Span.TotalDays) }
    if ($Span.TotalHours -ge 1) { return ('{0:N1}h' -f $Span.TotalHours) }
    if ($Span.TotalMinutes -ge 1) { return ('{0:N1}m' -f $Span.TotalMinutes) }
    return ('{0:N1}s' -f $Span.TotalSeconds)
}

<#
.SYNOPSIS
    Enumerates the files whose content is actually compiled into or embedded into the host.
.DESCRIPTION
    These are the inputs the executable is supposed to be built from:

      crates/**/*.rs, crates/**/Cargo.toml                     root workspace crates
      Cargo.toml, Cargo.lock                                    what the workspace resolves to
      apps/studio/src-tauri/**/*.rs                             the host crate itself
      apps/studio/src-tauri/Cargo.toml
      apps/studio/src-tauri/tauri.conf.json                     frontendDist / window config
      apps/studio/src/**                                        the React/TS front end
      apps/studio/index.html
      apps/studio/vite.config.ts
      apps/studio/package.json
      apps/studio/dist/**                                       what `tauri build` embeds

    Build outputs are excluded deliberately. Everything under a `target` directory (and
    `node_modules`) is produced BY the build: cargo writes generated .rs files under
    target/debug/build/*/out while it compiles, so counting them as inputs would make a
    freshly built binary look stale for no reason. The exclusion is on path segments, so
    apps/studio/src-tauri/target/** never counts.

    Returns the number of files scanned, the newest mtime of those files, and its path
    relative to the repo root.
#>
function Get-FreshnessInputs {
    param([Parameter(Mandatory)] [string] $RepoRootPath)

    $specs = @(
        [pscustomobject]@{ Root = 'crates';                Recurse = $true;  Names = @('*.rs', 'Cargo.toml') }
        [pscustomobject]@{ Root = '.';                     Recurse = $false; Names = @('Cargo.toml', 'Cargo.lock') }
        [pscustomobject]@{ Root = 'apps\studio\src-tauri'; Recurse = $true;  Names = @('*.rs', 'Cargo.toml', 'tauri.conf.json') }
        [pscustomobject]@{ Root = 'apps\studio\src';       Recurse = $true;  Names = @('*') }
        [pscustomobject]@{ Root = 'apps\studio';           Recurse = $false; Names = @('index.html', 'vite.config.ts', 'package.json') }
        [pscustomobject]@{ Root = 'apps\studio\dist';      Recurse = $true;  Names = @('*') }
    )

    $count     = 0
    $newest    = $null
    $newestRel = ''

    foreach ($spec in $specs) {
        $rootPath = if ($spec.Root -eq '.') { $RepoRootPath } else { Join-Path $RepoRootPath $spec.Root }
        if (-not (Test-Path -LiteralPath $rootPath -PathType Container)) { continue }

        $files = if ($spec.Recurse) {
            @(Get-ChildItem -LiteralPath $rootPath -Recurse -File -Force -ErrorAction SilentlyContinue)
        }
        else {
            @(Get-ChildItem -LiteralPath $rootPath -File -Force -ErrorAction SilentlyContinue)
        }

        foreach ($file in $files) {
            $rel      = [System.IO.Path]::GetRelativePath($RepoRootPath, $file.FullName)
            $segments = @($rel -split '[\\/]')
            if ($segments -contains 'target' -or $segments -contains 'node_modules' -or $segments -contains '.git') { continue }

            $nameMatches = $false
            foreach ($pattern in $spec.Names) {
                if ($file.Name -like $pattern) { $nameMatches = $true; break }
            }
            if (-not $nameMatches) { continue }

            $count++
            if ($null -eq $newest -or $file.LastWriteTimeUtc -gt $newest) {
                $newest    = $file.LastWriteTimeUtc
                $newestRel = $rel
            }
        }
    }

    return [pscustomobject]@{ Count = $count; NewestUtc = $newest; NewestRelativePath = $newestRel }
}

<#
.SYNOPSIS
    True when a path is inside a directory that cargo/tauri writes build artifacts to.
.DESCRIPTION
    Used only to decide whether an explicit -ExePath may be treated as an installed/copied
    binary (freshness unverifiable, waiver printed) or as a build output that must be fresh.
    A binary under a target directory is a build product of this tree, so "it is old" means
    "it was not rebuilt", which is exactly what the gate must refuse.
#>
function Test-IsBuildOutputPath {
    param(
        [Parameter(Mandatory)] [string] $Path,
        [Parameter(Mandatory)] [string] $RepoRootPath
    )

    $roots = [System.Collections.Generic.List[string]]::new()
    $roots.Add((Join-Path $RepoRootPath 'target'))
    $roots.Add((Join-Path $RepoRootPath 'apps\studio\src-tauri\target'))

    if (-not [string]::IsNullOrWhiteSpace($env:CARGO_TARGET_DIR)) {
        $customTargetDir = $env:CARGO_TARGET_DIR
        if (-not [System.IO.Path]::IsPathRooted($customTargetDir)) { $customTargetDir = Join-Path $RepoRootPath $customTargetDir }
        $roots.Add($customTargetDir)
    }

    foreach ($root in $roots) {
        $normalized = $root.TrimEnd('\', '/')
        if ($Path.StartsWith($normalized + '\', [System.StringComparison]::OrdinalIgnoreCase)) { return $true }
    }
    return $false
}

# ---------------------------------------------------------------------------
# 0. context
# ---------------------------------------------------------------------------

Write-Section 'context'
Write-Note "repo:    $RepoRoot"
Write-Note "pwsh:    $($PSVersionTable.PSVersion)"
Write-Note "os:      $([System.Environment]::OSVersion.VersionString)"
Write-Note "budget:  ready=${TimeoutSeconds}s command=${CommandTimeoutSeconds}s close=${GracefulExitSeconds}s"
if ($env:WORLDCREATION_STARTUP_TIMEOUT_MS) {
    Write-Note "host watchdog: WORLDCREATION_STARTUP_TIMEOUT_MS=$($env:WORLDCREATION_STARTUP_TIMEOUT_MS) (host self-exits with code 11 if the window never shows)"
}

# ---------------------------------------------------------------------------
# 1. optional build (-Rebuild, or -Build which CI calls and which now aliases it)
# ---------------------------------------------------------------------------

if ($Build -or $Rebuild) {
    Write-Section 'build'
    $studioDir = Join-Path $RepoRoot 'apps\studio'
    $conf      = Join-Path $studioDir 'src-tauri\tauri.conf.json'
    $requestedBy = if ($Rebuild) { '-Rebuild' } else { '-Build' }
    Write-Note "requested by: $requestedBy"

    if (-not (Test-Path -LiteralPath (Join-Path $studioDir 'package.json') -PathType Leaf)) {
        Finish-Smoke -Code $ExitNoArtifact -Verdict 'FAIL' -Reason "reason=missing-artifact detail='apps/studio/package.json does not exist; the desktop front end has not landed yet'"
    }
    if (-not (Test-Path -LiteralPath $conf -PathType Leaf)) {
        Finish-Smoke -Code $ExitNoArtifact -Verdict 'FAIL' -Reason "reason=missing-artifact detail='$conf does not exist; the Tauri host has not landed yet'"
    }

    # This exact command is the measured-good one for this host: it runs beforeBuildCommand
    # (vite build -> apps/studio/dist), embeds frontendDist, and produces a binary that uses
    # the custom protocol. A plain `cargo build` produces a devUrl binary that renders
    # ERR_CONNECTION_REFUSED, so it is never used here.
    Write-Note 'pnpm -C apps/studio exec tauri build --debug --no-bundle'
    Write-Note '(--no-bundle: the smoke test needs the executable, not an NSIS installer)'

    $buildStopwatch = [System.Diagnostics.Stopwatch]::StartNew()
    Push-Location -LiteralPath $studioDir
    try {
        & pnpm exec tauri build --debug --no-bundle
        $buildCode = $LASTEXITCODE
    }
    finally {
        Pop-Location
    }
    $buildStopwatch.Stop()
    $buildSeconds = [math]::Round($buildStopwatch.Elapsed.TotalSeconds, 1)

    if ($buildCode -ne 0) {
        Finish-Smoke -Code $ExitBuildFailed -Verdict 'FAIL' -Reason "reason=build-failed detail='tauri build exited with code $buildCode after ${buildSeconds}s'"
    }
    Write-Note "build finished in ${buildSeconds}s (exit 0)"
}

# ---------------------------------------------------------------------------
# 2. locate the executable
# ---------------------------------------------------------------------------

Write-Section 'locate host executable'

$exe = $null
if (-not [string]::IsNullOrWhiteSpace($ExePath)) {
    $candidate = $ExePath
    if (-not [System.IO.Path]::IsPathRooted($candidate)) { $candidate = Join-Path $RepoRoot $candidate }
    if (-not (Test-Path -LiteralPath $candidate -PathType Leaf)) {
        $source = if ($PSBoundParameters.ContainsKey('ExePath')) { '-ExePath' } else { '$env:STUDIO_EXE' }
        Write-Host "FAIL: $source points at a file that does not exist: $candidate" -ForegroundColor Red
        Finish-Smoke -Code $ExitNoArtifact -Verdict 'FAIL' -Reason "reason=missing-artifact detail='requested host executable not found: $candidate'"
    }
    $exe = (Resolve-Path -LiteralPath $candidate).Path
    Write-Note "explicit: $exe"
}
else {
    $search = Get-HostCandidates -RepoRootPath $RepoRoot
    foreach ($dir in $search.Searched) { Write-Note "searched: $dir" }

    $found = @($search.Found)
    if ($found.Count -eq 0) {
        Write-Host ''
        Write-Host 'FAIL: the built desktop host executable was not found.' -ForegroundColor Red
        Write-Host '      This smoke test launches the REAL Tauri app; it does not build one implicitly'
        Write-Host '      (a release build would also be the wrong default).'
        Write-Host '      Expected something like:'
        Write-Host '        apps\studio\src-tauri\target\debug\studio-host.exe'
        Write-Host '      Build it first:'
        Write-Host '        pnpm -C apps/studio exec tauri build --debug --no-bundle'
        Write-Host '      or re-run with -Rebuild (builds, then smokes), or set -ExePath / $env:STUDIO_EXE.'
        Write-Host '      A desktop session with the WebView2 runtime is required to run it.'
        Finish-Smoke -Code $ExitNoArtifact -Verdict 'FAIL' -Reason "reason=missing-artifact detail='no host executable under apps/studio/src-tauri/target/{debug,release} or target/{debug,release}'"
    }

    $preferred = @($found | Where-Object { (Split-Path -Path $_ -Leaf) -like '*studio*' })
    if ($preferred.Count -eq 1) {
        $exe = $preferred[0]
    }
    elseif ($found.Count -eq 1) {
        $exe = $found[0]
    }
    else {
        Write-Host ''
        Write-Host 'FAIL: several candidate host executables were found and none is unambiguous:' -ForegroundColor Red
        foreach ($one in $found) { Write-Host "        $one" }
        Write-Host '      Pick one explicitly with -ExePath or $env:STUDIO_EXE.'
        Finish-Smoke -Code $ExitNoArtifact -Verdict 'FAIL' -Reason "reason=ambiguous-artifact detail='$(@($found | ForEach-Object { Split-Path -Path $_ -Leaf }) -join ', ')'"
    }
    foreach ($one in $found) { Write-Note "found:    $one" }
    Write-Note "selected: $exe"
}

$exeItem = Get-Item -LiteralPath $exe
Write-Note ("built:    {0} ({1:N0} bytes, {2:u} UTC)" -f $exeItem.Name, $exeItem.Length, $exeItem.LastWriteTimeUtc)

$workDir = Split-Path -Path $exe -Parent

# ---------------------------------------------------------------------------
# 3. freshness gate - the binary must not predate the sources it validates
# ---------------------------------------------------------------------------

Write-Section 'freshness gate'

$explicitExe    = -not [string]::IsNullOrWhiteSpace($ExePath)
$explicitSource = if ($PSBoundParameters.ContainsKey('ExePath')) { '-ExePath' } elseif ($explicitExe) { '$env:STUDIO_EXE' } else { '' }

$inputs    = Get-FreshnessInputs -RepoRootPath $RepoRoot
$binaryUtc = $exeItem.LastWriteTimeUtc

Write-Note ("binary mtime:   {0}  {1}" -f (Format-UtcMtime $binaryUtc), (Split-Path -Path $exe -Leaf))
if ($inputs.Count -eq 0 -or $null -eq $inputs.NewestUtc) {
    Write-Host 'FAIL: the freshness gate found no source input to compare the binary against.' -ForegroundColor Red
    Write-Host "      Looked for crates/**, the host crate and the front end under $RepoRoot."
    Write-Host '      Without them a stale binary would go unnoticed, so this fails instead of running.'
    Finish-Smoke -Code $ExitNoArtifact -Verdict 'FAIL' -Reason "reason=missing-artifact detail='no watched source inputs found under $RepoRoot'"
}
Write-Note ("newest input:   {0}  {1}" -f (Format-UtcMtime $inputs.NewestUtc), $inputs.NewestRelativePath)
Write-Note ("inputs scanned: {0} files" -f $inputs.Count)
Write-Note 'watched:  crates/**/*.rs, crates/**/Cargo.toml, Cargo.toml, Cargo.lock,'
Write-Note '          apps/studio/src-tauri/**/*.rs, apps/studio/src-tauri/{Cargo.toml,tauri.conf.json},'
Write-Note '          apps/studio/src/**, apps/studio/index.html, apps/studio/vite.config.ts,'
Write-Note '          apps/studio/package.json, apps/studio/dist/**'
Write-Note 'excluded: **/target/**, **/node_modules/** (written by the build itself)'

$freshness = 'ok'
if ($binaryUtc -lt $inputs.NewestUtc) {
    $staleBy = $inputs.NewestUtc - $binaryUtc

    # An installed binary is legitimately older than the checkout: it was built from some
    # earlier tree. That cannot be verified here, so the waiver is explicit and loud, and
    # only applies to an explicitly named binary that is not a build product of this repo.
    if ($explicitExe -and -not (Test-IsBuildOutputPath -Path $exe -RepoRootPath $RepoRoot)) {
        $freshness = 'waived-exepath'
        Write-Host ''
        Write-Host '   FRESHNESS GATE: WAIVED - explicitly, and only for this explicit binary' -ForegroundColor Yellow
        Write-Host ("      {0} names a path outside this repo's build output tree:" -f $explicitSource)
        Write-Host ("        {0}" -f $exe)
        Write-Host ("      It is {0} older than the newest source input ({1})." -f (Format-Age $staleBy), $inputs.NewestRelativePath)
        Write-Host '      That is legitimate for an installed/copied binary, which is not rebuilt from'
        Write-Host '      this checkout, but it means freshness versus the sources is UNVERIFIABLE here.'
        Write-Host '      CONSEQUENCE: a PASS proves that installed binary works; it does NOT prove the'
        Write-Host '      binary was built from the current tree. Omit -ExePath (or pass -Rebuild) to'
        Write-Host '      prove the tree.'
        Write-Host ''
    }
    else {
        Write-Host ''
        Write-Host 'FAIL: the host executable is older than the sources it is supposed to validate.' -ForegroundColor Red
        Write-Host ("      binary:       {0}  {1}" -f (Format-UtcMtime $binaryUtc), $exe)
        Write-Host ("      newest input: {0}  {1}" -f (Format-UtcMtime $inputs.NewestUtc), $inputs.NewestRelativePath)
        Write-Host ("      stale by:     {0}, behind {1}" -f (Format-Age $staleBy), $inputs.NewestRelativePath)
        Write-Host '      Launching it could only prove something about an older build, so a PASS'
        Write-Host '      here would be a false green. Refusing to run.'
        Write-Host '      Rebuild and re-run:'
        Write-Host '        pwsh -NoProfile -File tests/smoke/e2e-smoke.ps1 -Rebuild'
        Write-Host '      or build it yourself (a plain `cargo build` is NOT enough: it produces a'
        Write-Host '      devUrl binary that renders ERR_CONNECTION_REFUSED - see README):'
        Write-Host '        pnpm -C apps/studio exec tauri build --debug --no-bundle'
        if ($Build -or $Rebuild) {
            # This run did rebuild, so the only way to still be stale is a write that landed
            # while the build was running. Say that plainly: the fix is a quiet tree, not a
            # weaker check.
            Write-Host ("      NOTE: this run rebuilt the host (linked at {0}) - a watched input was" -f (Format-UtcMtime $binaryUtc))
            Write-Host '      written after that, i.e. the tree changed while the build ran. Rebuild'
            Write-Host '      again once the tree is quiet; that is not a false negative, the binary'
            Write-Host '      really is missing the newer content.'
        }
        Finish-Smoke -Code $ExitBuildFailed -Verdict 'FAIL' `
            -Reason ("reason=stale-artifact stale_by={0} binary_mtime={1} newest_input={2} newest_input_mtime={3} fix='pass -Rebuild or rebuild the host'" -f `
                (Format-Age $staleBy), (Format-UtcMtime $binaryUtc), $inputs.NewestRelativePath.Replace('\', '/'), (Format-UtcMtime $inputs.NewestUtc))
    }
}
else {
    Write-Note ("freshness: OK - the binary is {0} newer than the newest input" -f (Format-Age ($binaryUtc - $inputs.NewestUtc)))
}

# ---------------------------------------------------------------------------
# 4. capture paths
# ---------------------------------------------------------------------------

if ([string]::IsNullOrWhiteSpace($LogDir)) { $LogDir = Join-Path $RepoRoot '.tmp\smoke' }
if (-not [System.IO.Path]::IsPathRooted($LogDir)) { $LogDir = Join-Path $RepoRoot $LogDir }
New-Item -ItemType Directory -Force -Path $LogDir | Out-Null

$stamp     = (Get-Date).ToUniversalTime().ToString('yyyyMMddTHHmmssZ')
$stdoutLog = Join-Path $LogDir "e2e-$stamp.stdout.log"
$stderrLog = Join-Path $LogDir "e2e-$stamp.stderr.log"
$combined  = Join-Path $LogDir "e2e-$stamp.log"

# ---------------------------------------------------------------------------
# 5. launch
# ---------------------------------------------------------------------------

Write-Section 'launch'
Write-Note "exe:      $exe"
Write-Note "cwd:      $workDir"
Write-Note "stdout:   $stdoutLog"
Write-Note "stderr:   $stderrLog"

try {
    $script:HostProcess = Start-Process -FilePath $exe -WorkingDirectory $workDir -PassThru `
        -RedirectStandardOutput $stdoutLog -RedirectStandardError $stderrLog
}
catch {
    Write-Host "FAIL: could not start the host: $($_.Exception.Message)" -ForegroundColor Red
    Finish-Smoke -Code $ExitAssert -Verdict 'FAIL' -Reason "reason=launch-failed detail='$($_.Exception.Message)'"
}

Write-Note "pid:      $($script:HostProcess.Id)"

# ---------------------------------------------------------------------------
# 6. wait for the readiness line
# ---------------------------------------------------------------------------

Write-Section "wait for readiness ('$ReadyText')"

$ready = Wait-ForOutput -Path @($stdoutLog, $stderrLog) -Pattern $ReadyText -Literal `
    -TimeoutSeconds $TimeoutSeconds -Process $script:HostProcess

$combinedText = Save-CombinedLog -StdOutPath $stdoutLog -StdErrPath $stderrLog -CombinedPath $combined

if (-not $ready.Found) {
    Save-CombinedLog -StdOutPath $stdoutLog -StdErrPath $stderrLog -CombinedPath $combined | Out-Null
    Write-Host ''
    if ($ready.Exited) {
        $exitCode = try { $script:HostProcess.ExitCode } catch { '<unknown>' }
        Write-Host "FAIL: the host exited (code $exitCode) after $($ready.Seconds)s without printing '$ReadyText'." -ForegroundColor Red
        Write-Host '      It never reached a shown window. Common causes: no interactive desktop session,'
        Write-Host '      a missing/unusable WebView2 runtime, or the host watchdog firing (exit 11).'
        Write-Host '      --- captured log tail ---'
        Write-Host (Get-LogTail -Text $ready.Text -Lines 60)
        Finish-Smoke -Code $ExitAssert -Verdict 'FAIL' -LogPath $combined `
            -Reason "reason=exited-before-ready exit=$exitCode after=$($ready.Seconds)s detail='no readiness line; see log tail'"
    }

    $state = 'unknown'
    try { $state = "exited=$($script:HostProcess.HasExited) responding=$($script:HostProcess.Responding) mainWindowHandle=$($script:HostProcess.MainWindowHandle)" } catch { }
    Write-Host "FAIL: the host did not print '$ReadyText' within ${TimeoutSeconds}s." -ForegroundColor Red
    Write-Host "      process state: pid=$($script:HostProcess.Id) $state"
    Write-Host '      --- captured log tail ---'
    Write-Host (Get-LogTail -Text $ready.Text -Lines 60)
    Finish-Smoke -Code $ExitTimeout -Verdict 'FAIL' -LogPath $combined `
        -Reason "reason=ready-timeout after=$($ready.Seconds)s timeout=${TimeoutSeconds}s detail='no readiness line'"
}

Write-Note "ready after $($ready.Seconds)s"

# The window was shown, so the process must still be alive. A process that reports ready
# and immediately exits is a crash, not a pass.
if ($script:HostProcess.HasExited) {
    $exitCode = try { $script:HostProcess.ExitCode } catch { '<unknown>' }
    Write-Host "FAIL: the host printed the readiness line and then exited immediately (code $exitCode)." -ForegroundColor Red
    Write-Host '      --- captured log tail ---'
    Write-Host (Get-LogTail -Text $ready.Text -Lines 40)
    Finish-Smoke -Code $ExitAssert -Verdict 'FAIL' -LogPath $combined `
        -Reason "reason=exit-after-ready exit=$exitCode detail='process died right after announcing readiness'"
}

# A correlation id must be present: it is what ties a user-visible failure to this run.
$correlation = [regex]::Match($ready.Text, $CorrelationPattern)
if (-not $correlation.Success) {
    Write-Host "FAIL: the output contains no correlation id (pattern: $CorrelationPattern)." -ForegroundColor Red
    Write-Host '      Without it a failure in this run cannot be correlated with host logs.'
    Write-Host '      --- captured log tail ---'
    Write-Host (Get-LogTail -Text $ready.Text -Lines 40)
    Finish-Smoke -Code $ExitAssert -Verdict 'FAIL' -LogPath $combined `
        -Reason "reason=no-correlation-id pattern='$CorrelationPattern'"
}

# ---------------------------------------------------------------------------
# 7. command path: the front end must complete a real IPC round-trip
# ---------------------------------------------------------------------------
# The landing page is allowed to change, and it did: JOB-0004 made the world page
# the default, so the first commands the UI issues are `list_worlds` (and then
# `projection_query`), while `get_app_info` now belongs to the app-info tab and is
# not called until the user opens it. Pinning one command name made this gate
# report a false regression the moment the default page moved.
#
# So the gate accepts any command the front end plausibly issues at startup and
# says which one proved the round-trip. The assertions it still makes are the ones
# that matter: the WebView2 -> IPC -> Rust path completed, the command came back
# `ok` rather than `failed`, and it carried a correlation id. A wildcard is
# deliberately NOT used — the list is explicit, so a typo in a command name cannot
# silently satisfy the gate.
$StartupCommands = 'get_app_info|list_worlds|projection_query'

Write-Section 'wait for the first IPC command round-trip'

$command = Wait-ForOutput -Path @($stdoutLog, $stderrLog) -Pattern "($StartupCommands) (ok|failed)" `
    -TimeoutSeconds $CommandTimeoutSeconds -Process $script:HostProcess

$commandText = $command.Text

if (-not $command.Found) {
    Save-CombinedLog -StdOutPath $stdoutLog -StdErrPath $stderrLog -CombinedPath $combined | Out-Null
    Write-Host ''
    if ($command.Exited) {
        $exitCode = try { $script:HostProcess.ExitCode } catch { '<unknown>' }
        Write-Host "FAIL: the host exited (code $exitCode) while the UI was expected to call a command." -ForegroundColor Red
    }
    else {
        Write-Host "FAIL: no IPC command round-trip within ${CommandTimeoutSeconds}s of readiness." -ForegroundColor Red
        Write-Host '      The window opened, but the WebView2 -> IPC -> Rust command path did not complete.'
        Write-Host "      Waiting for one of: $($StartupCommands -replace '\|', ', ')"
        Write-Host ''
        Write-Host '      Most common cause, measured on this repository: the executable came from a'
        Write-Host '      plain `cargo build` / `cargo test` in apps/studio/src-tauri, not from'
        Write-Host '      `tauri build`. A plain cargo build is a DEV binary, so Tauri loads'
        Write-Host '      build.devUrl (http://localhost:5173) instead of the embedded frontendDist:'
        Write-Host '      the webview renders ERR_CONNECTION_REFUSED, the front end never runs, and'
        Write-Host '      no command ever reaches Rust. Re-run with -Build, which drives'
        Write-Host '      `tauri build --debug --no-bundle`, or point -ExePath at such a build.'
    }
    Write-Host '      --- captured log tail ---'
    Write-Host (Get-LogTail -Text $commandText -Lines 60)
    Finish-Smoke -Code $(if ($command.Exited) { $ExitAssert } else { $ExitTimeout }) -Verdict 'FAIL' -LogPath $combined `
        -Reason "reason=no-command-round-trip after=$($command.Seconds)s detail='no startup command logged'"
}

Write-Note "command round-trip after $($command.Seconds)s"

# Any startup command that came back `failed` is a real failure: the IPC path ran
# and the host rejected the call. Report which command and why.
$failedLine = [regex]::Match($commandText, "(?:$StartupCommands) failed[^\r\n]*")
if ($failedLine.Success) {
    Write-Host ''
    Write-Host 'FAIL: the host rejected a startup command; the IPC path ran but the command failed:' -ForegroundColor Red
    Write-Host "      $($failedLine.Value)"
    Write-Host '      --- captured log tail ---'
    Write-Host (Get-LogTail -Text $commandText -Lines 40)
    Finish-Smoke -Code $ExitAssert -Verdict 'FAIL' -LogPath $combined `
        -Reason "reason=command-failed detail='$($failedLine.Value)'"
}

# At least one command must have succeeded, and it must carry a correlation id:
# that id is what ties the UI's call to the host's log line.
$okMatches = [regex]::Matches($commandText, "(get_app_info|list_worlds|projection_query) ok correlation_id=(\S+)")
if ($okMatches.Count -eq 0) {
    Save-CombinedLog -StdOutPath $stdoutLog -StdErrPath $stderrLog -CombinedPath $combined | Out-Null
    Write-Host ''
    Write-Host 'FAIL: a startup command line was seen but none completed ok with a correlation id.' -ForegroundColor Red
    Write-Host '      --- captured log tail ---'
    Write-Host (Get-LogTail -Text $commandText -Lines 40)
    Finish-Smoke -Code $ExitAssert -Verdict 'FAIL' -LogPath $combined `
        -Reason "reason=no-successful-command detail='no <command> ok correlation_id= line'"
}

$provenCommand = $okMatches[0].Groups[1].Value
$commandCorr   = $okMatches[0].Groups[2].Value
Write-Note "proved by: $provenCommand ok (correlation id $commandCorr)"

# ---------------------------------------------------------------------------
# 8. clean shutdown
# ---------------------------------------------------------------------------

Write-Section 'close the window (clean shutdown)'

$askedForClose = $false
for ($attempt = 1; $attempt -le 2 -and -not $askedForClose; $attempt++) {
    try { $askedForClose = $script:HostProcess.CloseMainWindow() } catch { $askedForClose = $false }
    if (-not $askedForClose -and $attempt -lt 2) { Start-Sleep -Milliseconds 500 }
}

if (-not $askedForClose) {
    Write-Host 'FAIL: the process has no main window handle, so it cannot be closed cleanly.' -ForegroundColor Red
    Write-Host '      A desktop app that reached readiness should own a window; treating this as a failure'
    Write-Host '      rather than force-killing it and calling that a clean exit.'
    Save-CombinedLog -StdOutPath $stdoutLog -StdErrPath $stderrLog -CombinedPath $combined | Out-Null
    Finish-Smoke -Code $ExitAssert -Verdict 'FAIL' -LogPath $combined `
        -Reason "reason=no-window-handle detail='CloseMainWindow failed; cannot prove clean shutdown'"
}

[void] $script:HostProcess.WaitForExit($GracefulExitSeconds * 1000)

if (-not $script:HostProcess.HasExited) {
    Write-Host "FAIL: the host did not exit within ${GracefulExitSeconds}s of WM_CLOSE; it was force-killed." -ForegroundColor Red
    Write-Host '      A hung event loop is a real defect, so this is not treated as a pass.'
    Save-CombinedLog -StdOutPath $stdoutLog -StdErrPath $stderrLog -CombinedPath $combined | Out-Null
    Finish-Smoke -Code $ExitAssert -Verdict 'FAIL' -LogPath $combined `
        -Reason "reason=hang-on-close detail='no exit within ${GracefulExitSeconds}s of WM_CLOSE'"
}

$finalExit = $script:HostProcess.ExitCode
$finalLog  = Save-CombinedLog -StdOutPath $stdoutLog -StdErrPath $stderrLog -CombinedPath $combined

if ($finalExit -ne $ExpectedExitCode) {
    Write-Host "FAIL: the host exited with code $finalExit after readiness; expected $ExpectedExitCode." -ForegroundColor Red
    Write-Host '      A non-zero exit on a normal window close is a crash path, not a clean shutdown.'
    Write-Host '      --- captured log tail ---'
    Write-Host (Get-LogTail -Text $finalLog -Lines 60)
    Finish-Smoke -Code $ExitAssert -Verdict 'FAIL' -LogPath $combined `
        -Reason "reason=bad-exit-code exit=$finalExit expected=$ExpectedExitCode"
}

# ---------------------------------------------------------------------------
# 9. summary
# ---------------------------------------------------------------------------

Write-Section 'summary'
$provedFreshness = $freshness -ne 'waived-exepath'
if ($provedFreshness) {
    Write-Note 'proved: the executable was newer than every source/embedded input (freshness'
    Write-Note '        gate), the desktop host started, created and showed its window, announced'
}
else {
    # Do not claim freshness here: saying "proved ... newer than every input" while also
    # saying "waived" would be the same kind of false green this gate exists to prevent.
    Write-Note 'proved: the explicitly named executable started, created and showed its window,'
    Write-Note '        announced'
}
Write-Note "        readiness with a correlation id, completed one real $provenCommand"
Write-Note '        round-trip, and shut down cleanly with exit 0.'
Write-Note "freshness: $freshness"
Write-Note 'not proved: pixels, layout, user interaction (see tests/smoke/README.md).'
if ($freshness -eq 'waived-exepath') {
    Write-Note 'not proved: that the explicitly named binary was built from the current tree'
    Write-Note '            (the freshness gate was waived for an installed/copied binary).'
}

$readyCorrelation = [regex]::Match($ready.Text, 'studio: ready correlation_id=(\S+)')
$readyCorrValue   = if ($readyCorrelation.Success) { $readyCorrelation.Groups[1].Value } else { $correlation.Value }

Finish-Smoke -Code $ExitPass -Verdict 'PASS' -LogPath $combined `
    -Reason "exe=$(Split-Path -Path $exe -Leaf) ready_in=$($ready.Seconds)s startup_correlation=$readyCorrValue command=$provenCommand command_correlation=$commandCorr freshness=$freshness exit=$finalExit log=$combined"
