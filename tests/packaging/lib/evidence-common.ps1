# Shared helpers for the JOB-0013 slice C packaging gates:
#   * upgrade-rollback.ps1  — CAP-116: upgrade keeps user data, rollback refuses a newer save
#   * clean-machine.ps1     — CAP-116: a fresh machine installs, starts, and fails diagnosably
#
# Dot-sourced (`.\lib\evidence-common.ps1`) by those two scripts only. The pre-existing
# `verify-installer.ps1` deliberately keeps its own private helpers: it is the JOB-0001A gate and
# must keep passing byte-for-byte as it was reviewed, so nothing here is allowed to change its
# behaviour, and nothing here duplicates an assertion it already makes.
#
# Everything below drives real processes and real files: the NSIS installer, the installed
# `studio-host.exe`, `worldctl`, and `packaging-harness.exe` (a real Rust binary linked against
# `crates/app-api`, `crates/model-client` and `crates/world-store`). No mock stands in for the
# product's own code.

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# Exit codes are the contract's (JOB-0013 §7), and they are *not* interchangeable: 3 means "this
# machine cannot answer the question", so a gate that returns 3 must never be read as a pass.
$script:ExitPass        = 0
$script:ExitAssert      = 1
$script:ExitUsage       = 2
$script:ExitUnavailable = 3

$script:PackagingLogDir = $null
$script:PackagingKilledPids = [System.Collections.Generic.List[int]]::new()

function Write-PackagingSection {
    param([Parameter(Mandatory)][string]$Title)
    Write-Host ''
    Write-Host "== $Title ==" -ForegroundColor Cyan
}

function Write-PackagingNote {
    param([Parameter(Mandatory)][string]$Message)
    Write-Host "   $Message"
}

function Write-PackagingWarn {
    param([Parameter(Mandatory)][string]$Message)
    Write-Host "   ! $Message" -ForegroundColor Yellow
}

function Write-PackagingDetail {
    param([Parameter(Mandatory)][string]$Name, [Parameter(Mandatory)][string]$Detail)
    Write-Host ("   {0,-26} {1}" -f "${Name}:", $Detail)
}

# The single line every gate must end on. `exit` here exits the *caller's* script, which is the
# point: no gate may fall off the end of a script without stating a verdict.
function Complete-Packaging {
    param(
        [Parameter(Mandatory)][ValidateSet('PASS', 'FAIL', 'SKIPPED')][string]$Verdict,
        [Parameter(Mandatory)][int]$Code,
        [Parameter(Mandatory)][string]$Reason
    )
    Write-Host ''
    switch ($Verdict) {
        'PASS'    { Write-Host "PACKAGING: PASS $Reason" -ForegroundColor Green }
        # The code is printed for SKIPPED too: exit 3 means "this machine cannot answer the
        # question", and a reader must never mistake it for a pass.
        'SKIPPED' { Write-Host "PACKAGING: SKIPPED exit=$Code $Reason" -ForegroundColor Yellow }
        default   { Write-Host "PACKAGING: FAIL exit=$Code $Reason" -ForegroundColor Red }
    }
    exit $Code
}

# "SKIPPED: <reason>" is the contract's wording for an environment that cannot run the gate, and it
# always exits 3. Never 0 — a skipped gate is not evidence.
function Complete-PackagingSkipped {
    param([Parameter(Mandatory)][string]$Reason)
    Write-Host ''
    Write-Host "SKIPPED: $Reason" -ForegroundColor Yellow
    Complete-Packaging -Verdict 'SKIPPED' -Code $script:ExitUnavailable -Reason $Reason
}

function Initialize-PackagingContext {
    param([Parameter(Mandatory)][string]$LogDir)
    $script:PackagingLogDir = $LogDir
    New-Item -ItemType Directory -Force -Path $LogDir | Out-Null
    return $LogDir
}

function New-PackagingLogPath {
    param([Parameter(Mandatory)][string]$Stem)
    if (-not $script:PackagingLogDir) { throw 'Initialize-PackagingContext must run first' }
    $stamp = Get-Date -Format 'yyyyMMdd-HHmmss-fff'
    return (Join-Path $script:PackagingLogDir "$Stem-$stamp.log")
}

function Get-PackagingTail {
    param([string]$Path, [int]$Lines = 25)
    if (-not $Path -or -not (Test-Path -LiteralPath $Path)) { return '<no output>' }
    $text = Get-Content -LiteralPath $Path -Raw -ErrorAction SilentlyContinue
    if (-not $text) { return '<no output>' }
    $all = $text -split "`r?`n"
    $start = [Math]::Max(0, $all.Count - $Lines)
    return (($all[$start..($all.Count - 1)]) -join "`n").Trim()
}

# ---------------------------------------------------------------------------------------------
# Product facts — read from the shipped configuration, never hard-coded here.
# ---------------------------------------------------------------------------------------------

function Get-PackagingProductInfo {
    param([Parameter(Mandatory)][string]$TauriConf)
    if (-not (Test-Path -LiteralPath $TauriConf)) { throw "tauri.conf.json not found: $TauriConf" }
    $conf = Get-Content -LiteralPath $TauriConf -Raw | ConvertFrom-Json
    $mainBinary = 'studio-host'
    if ($conf.PSObject.Properties['mainBinaryName'] -and $conf.mainBinaryName) {
        $mainBinary = [string]$conf.mainBinaryName
        if ($mainBinary -match '\.exe$') { $mainBinary = $mainBinary.Substring(0, $mainBinary.Length - 4) }
    }
    return [pscustomobject]@{
        ProductName = [string]$conf.productName
        Version     = [string]$conf.version
        Identifier  = [string]$conf.identifier
        MainBinary  = $mainBinary
        HostExeName = "$mainBinary.exe"
        ConfPath    = $TauriConf
    }
}

function Find-PackagingInstaller {
    param(
        [Parameter(Mandatory)][string]$BundleDir,
        [Parameter(Mandatory)][string]$ProductName,
        [Parameter(Mandatory)][string]$Version
    )
    if (-not (Test-Path -LiteralPath $BundleDir)) { return $null }
    # The version can carry build metadata (`0.1.1+x3c`); NSIS filenames only keep the release part.
    $release = ($Version -split '\+')[0]
    $pattern = '{0}_{1}_*-setup.exe' -f $ProductName, $release
    $found = @(Get-ChildItem -LiteralPath $BundleDir -Filter $pattern -File -ErrorAction SilentlyContinue)
    if ($found.Count -eq 0) { return $null }
    if ($found.Count -gt 1) {
        throw "ambiguous artifact: $($found.Count) installers match '$pattern' in $BundleDir"
    }
    return $found[0].FullName
}

function Get-PackagingTargetDir {
    param([string]$Override, [Parameter(Mandatory)][string]$RepoRoot)
    if ($Override) { return $Override }
    if ($env:CARGO_TARGET_DIR) { return $env:CARGO_TARGET_DIR }
    return (Join-Path $RepoRoot '.tmp\target-k7')
}

# ---------------------------------------------------------------------------------------------
# Step runner — the same shape verify-installer.ps1 uses, so a build step that hangs is killed
# with its whole tree and reported as a timeout instead of wedging the gate.
# ---------------------------------------------------------------------------------------------

function Invoke-PackagingStep {
    param(
        [Parameter(Mandatory)][string]$Name,
        [Parameter(Mandatory)][string]$Body,
        [int]$TimeoutSeconds = 1800,
        [string]$LogDir,
        [string]$WorkingDirectory
    )
    if (-not $LogDir) { $LogDir = $script:PackagingLogDir }
    if (-not $WorkingDirectory) { $WorkingDirectory = (Get-Location).Path }
    New-Item -ItemType Directory -Force -Path $LogDir | Out-Null
    $stepFile = Join-Path $LogDir "step-$Name.ps1"
    Set-Content -LiteralPath $stepFile -Value $Body -Encoding utf8
    $stdout = Join-Path $LogDir "step-$Name.stdout.log"
    $stderr = Join-Path $LogDir "step-$Name.stderr.log"
    $shell = (Get-Process -Id $PID).Path
    $started = Get-Date
    $proc = Start-Process -FilePath $shell -ArgumentList @('-NoProfile', '-File', $stepFile) `
        -PassThru -RedirectStandardOutput $stdout -RedirectStandardError $stderr `
        -WorkingDirectory $WorkingDirectory
    $timedOut = -not $proc.WaitForExit($TimeoutSeconds * 1000)
    if ($timedOut) { $proc.Kill($true); $null = $proc.WaitForExit(15000) }
    $exitCode = $null
    for ($i = 0; $i -lt 10; $i++) {
        try { $exitCode = [int]$proc.ExitCode; break } catch { Start-Sleep -Milliseconds 200 }
    }
    $seconds = [Math]::Round(((Get-Date) - $started).TotalSeconds, 1)
    $reason = if ($timedOut) { 'timeout' } elseif ($null -eq $exitCode) { 'exit-code-unavailable' } else { 'ok' }
    return [pscustomobject]@{
        Name     = $Name
        ExitCode = $exitCode
        TimedOut = $timedOut
        Reason   = $reason
        Seconds  = $seconds
        StdOut   = $stdout
        StdErr   = $stderr
        StepFile = $stepFile
    }
}

# Builds the NSIS bundle. `-Version` produces the v+1 artifact the upgrade leg needs: it is the
# same code with a different declared version, which is exactly the "simulated version delta" the
# contract allows (see README: no real v2 source tree exists in this repository).
function Invoke-PackagingBundleBuild {
    param(
        [Parameter(Mandatory)][string]$RepoRoot,
        [Parameter(Mandatory)][string]$TargetDir,
        [string]$Version,
        [int]$TimeoutSeconds = 1800,
        [string]$LogDir
    )
    $studio = Join-Path $RepoRoot 'apps\studio'
    $lines = @(
        "`$env:CARGO_TARGET_DIR = '$TargetDir'"
        "`$env:CARGO_TERM_COLOR = 'never'"
    )
    $configArg = ''
    if ($Version) {
        if (-not $LogDir) { $LogDir = $script:PackagingLogDir }
        $confFile = Join-Path $LogDir ("tauri-config-{0}.json" -f ($Version -replace '[^0-9A-Za-z.-]', '-'))
        $override = [ordered]@{ version = $Version } | ConvertTo-Json -Compress
        Set-Content -LiteralPath $confFile -Value $override -Encoding utf8
        $configArg = " --config '$confFile'"
    }
    $lines += "pnpm --dir '$studio' exec tauri build --bundles nsis$configArg"
    $lines += 'exit $LASTEXITCODE'
    $name = if ($Version) { "build-$($Version -replace '[^0-9A-Za-z.-]', '-')" } else { 'build' }
    return Invoke-PackagingStep -Name $name -Body ($lines -join "`r`n") `
        -TimeoutSeconds $TimeoutSeconds -LogDir $LogDir -WorkingDirectory $RepoRoot
}

# ---------------------------------------------------------------------------------------------
# NSIS install / uninstall. Only the HKCU uninstall key and a caller-supplied directory are
# touched; nothing else on the machine is written by the gate itself.
# ---------------------------------------------------------------------------------------------

function Install-PackagingBundle {
    param(
        [Parameter(Mandatory)][string]$Installer,
        [Parameter(Mandatory)][string]$InstallDir,
        [int]$TimeoutSeconds = 600
    )
    if ($InstallDir -match '\s') {
        throw "the install directory must not contain spaces: '$InstallDir' (NSIS requires an unquoted /D=)"
    }
    if (Test-Path -LiteralPath $InstallDir) { Remove-Item -LiteralPath $InstallDir -Recurse -Force }
    $stdout = New-PackagingLogPath -Stem 'install'
    $stderr = New-PackagingLogPath -Stem 'install-err'
    $proc = Start-Process -FilePath $Installer -ArgumentList ('/S /D=' + $InstallDir) -PassThru `
        -RedirectStandardOutput $stdout -RedirectStandardError $stderr
    $timedOut = -not $proc.WaitForExit($TimeoutSeconds * 1000)
    if ($timedOut) { $proc.Kill($true); $null = $proc.WaitForExit(15000) }
    $exitCode = $null
    if (-not $timedOut) {
        for ($i = 0; $i -lt 10; $i++) {
            try { $exitCode = [int]$proc.ExitCode; break } catch { Start-Sleep -Milliseconds 200 }
        }
    }
    return [pscustomobject]@{
        TimedOut = $timedOut
        ExitCode = $exitCode
        StdOut   = $stdout
        StdErr   = $stderr
    }
}

function Get-PackagingUninstallKeyPath {
    param([Parameter(Mandatory)][string]$ProductName)
    return "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$ProductName"
}

function Get-PackagingDisplayVersion {
    param([Parameter(Mandatory)][string]$ProductName)
    $key = Get-PackagingUninstallKeyPath -ProductName $ProductName
    if (-not (Test-Path -LiteralPath $key)) { return $null }
    $item = Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue
    if ($null -eq $item) { return $null }
    return [string]$item.DisplayVersion
}

function Uninstall-PackagingBundle {
    param(
        [Parameter(Mandatory)][string]$InstallDir,
        [Parameter(Mandatory)][string]$ProductName,
        [int]$WaitRemovalSeconds = 90
    )
    $uninstaller = Join-Path $InstallDir 'uninstall.exe'
    $ran = $false
    if (Test-Path -LiteralPath $uninstaller) {
        $stdout = New-PackagingLogPath -Stem 'uninstall'
        $stderr = New-PackagingLogPath -Stem 'uninstall-err'
        $proc = Start-Process -FilePath $uninstaller -ArgumentList '/S' -PassThru `
            -RedirectStandardOutput $stdout -RedirectStandardError $stderr
        # The NSIS uninstaller relaunches itself from %TEMP% and exits immediately, so waiting on
        # the first process is meaningless: poll for the effect instead.
        $deadline = (Get-Date).AddSeconds($WaitRemovalSeconds)
        while ((Get-Date) -lt $deadline) {
            if (-not (Test-Path -LiteralPath $InstallDir)) { break }
            Start-Sleep -Milliseconds 300
        }
        if (-not $proc.HasExited) { $proc.Kill($true); $null = $proc.WaitForExit(15000) }
        $ran = $true
    }
    Start-Sleep -Milliseconds 400
    $key = Get-PackagingUninstallKeyPath -ProductName $ProductName
    $keyPresent = Test-Path -LiteralPath $key
    $dirPresent = Test-Path -LiteralPath $InstallDir
    return [pscustomobject]@{
        Ran             = $ran
        InstallDirGone  = (-not $dirPresent)
        RegistryKeyGone = (-not $keyPresent)
    }
}

# A leftover of any of these is a machine-level mess the gate must report, not hide.
# The result is written to the pipeline unrolled; callers wrap it as @(...), which keeps an empty
# result an empty array.
function Get-PackagingLeftovers {
    param([string[]]$Paths)
    foreach ($path in $Paths) {
        if ($path -and (Test-Path -LiteralPath $path)) { $path }
    }
}

function Stop-PackagingProcess {
    param([Parameter(Mandatory)][System.Diagnostics.Process]$Process, [int]$GraceSeconds = 10)
    # Not `$pid`: that is a read-only automatic variable in PowerShell.
    $targetPid = $Process.Id
    try {
        if (-not $Process.HasExited) {
            $Process.Kill($true)
            $null = $Process.WaitForExit($GraceSeconds * 1000)
        }
    } catch {
        Write-PackagingWarn "could not kill pid $targetPid : $($_.Exception.Message)"
    }
    if (-not $script:PackagingKilledPids.Contains($targetPid)) { $script:PackagingKilledPids.Add($targetPid) }
    return $targetPid
}

function Get-PackagingRunningHosts {
    param([Parameter(Mandatory)][string]$ExeName)
    $stem = [System.IO.Path]::GetFileNameWithoutExtension($ExeName)
    return @(Get-Process -Name $stem -ErrorAction SilentlyContinue)
}

# ---------------------------------------------------------------------------------------------
# The installed GUI. It is a Windows-subsystem binary, but the host still writes the deterministic
# startup line to stdout, which is the only machine-readable statement it makes about the data
# directory it resolved. `-Environment` is applied to this child only.
# ---------------------------------------------------------------------------------------------

function Start-PackagingApp {
    param(
        [Parameter(Mandatory)][string]$ExePath,
        [int]$TimeoutSeconds = 120,
        [string]$Name = 'app',
        [hashtable]$Environment,
        [string]$WorkingDirectory,
        [string]$LogDir
    )
    if (-not $LogDir) { $LogDir = $script:PackagingLogDir }
    if (-not $WorkingDirectory) { $WorkingDirectory = $env:TEMP }
    $stdout = New-PackagingLogPath -Stem "$Name-stdout"
    $stderr = New-PackagingLogPath -Stem "$Name-stderr"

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

    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    $readyLine = $null
    $exited = $false
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 250
        $text = ''
        if (Test-Path -LiteralPath $stdout) {
            try { $text = Get-Content -LiteralPath $stdout -Raw -ErrorAction Stop } catch { $text = '' }
        }
        if ($text) {
            foreach ($line in ($text -split "`r?`n")) {
                if ($line -match 'studio: ready') { $readyLine = $line.Trim(); break }
            }
        }
        if ($readyLine) { break }
        if ($proc.HasExited) { $exited = $true; break }
    }

    $parsed = [ordered]@{
        CorrelationId = $null
        AppVersion    = $null
        DataDir       = $null
        LogFile       = $null
    }
    if ($readyLine) {
        $m = [regex]::Match($readyLine, 'correlation_id=(?<v>\S+)')
        if ($m.Success) { $parsed.CorrelationId = $m.Groups['v'].Value }
        $m = [regex]::Match($readyLine, 'app_version=(?<v>\S+)')
        if ($m.Success) { $parsed.AppVersion = $m.Groups['v'].Value }
        $m = [regex]::Match($readyLine, 'data_dir=(?<v>.+?)(?:\s+log_file=(?<log>.*))?$')
        if ($m.Success) { $parsed.DataDir = $m.Groups['v'].Value.Trim() }
        if ($m.Success -and $m.Groups['log'].Success) { $parsed.LogFile = $m.Groups['log'].Value.Trim() }
    }

    $killedPid = $null
    $exitCode = $null
    $timedOut = $false
    if ($proc.HasExited) {
        try { $exitCode = [int]$proc.ExitCode } catch { $exitCode = $null }
    } elseif ($readyLine) {
        $killedPid = Stop-PackagingProcess -Process $proc
    } else {
        $timedOut = $true
        $killedPid = Stop-PackagingProcess -Process $proc
    }

    return [pscustomobject]@{
        Name          = $Name
        Ready         = [bool]$readyLine
        ReadyLine     = $readyLine
        CorrelationId = $parsed.CorrelationId
        AppVersion    = $parsed.AppVersion
        DataDir       = $parsed.DataDir
        LogFile       = $parsed.LogFile
        Exited        = $exited
        ExitCode      = $exitCode
        TimedOut      = $timedOut
        KilledPid     = $killedPid
        StdOut        = $stdout
        StdErr        = $stderr
        StdErrTail    = (Get-PackagingTail -Path $stderr -Lines 15)
    }
}

# ---------------------------------------------------------------------------------------------
# External evidence binaries: the harness (real app-api/model-client/world-store code) and
# worldctl (the repository's own headless world driver).
# ---------------------------------------------------------------------------------------------

function Join-PackagingArgumentLine {
    param([string[]]$Arguments)
    $parts = foreach ($arg in $Arguments) {
        if ($null -eq $arg) { continue }
        if ($arg -match '[\s"]') { '"' + ($arg -replace '"', '\"') + '"' } else { $arg }
    }
    return ($parts -join ' ')
}

function Invoke-PackagingExe {
    param(
        [Parameter(Mandatory)][string]$ExePath,
        [string[]]$Arguments = @(),
        [int]$TimeoutSeconds = 300,
        [string]$Name = 'exe',
        [hashtable]$Environment,
        [string]$WorkingDirectory
    )
    if (-not $WorkingDirectory) { $WorkingDirectory = (Get-Location).Path }
    $stdout = New-PackagingLogPath -Stem "$Name-stdout"
    $stderr = New-PackagingLogPath -Stem "$Name-stderr"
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
        $line = Join-PackagingArgumentLine -Arguments $Arguments
        $proc = Start-Process -FilePath $ExePath -ArgumentList $line -PassThru `
            -RedirectStandardOutput $stdout -RedirectStandardError $stderr `
            -WorkingDirectory $WorkingDirectory
        $timedOut = -not $proc.WaitForExit($TimeoutSeconds * 1000)
        if ($timedOut) { $proc.Kill($true); $null = $proc.WaitForExit(15000) }
    } finally {
        foreach ($key in @($saved.Keys)) {
            $value = $saved[$key]
            if ($null -eq $value) { Remove-Item -LiteralPath "Env:$key" -ErrorAction SilentlyContinue }
            else { Set-Item -LiteralPath "Env:$key" -Value ([string]$value) }
        }
    }
    $exitCode = $null
    if (-not $timedOut) {
        for ($i = 0; $i -lt 10; $i++) {
            try { $exitCode = [int]$proc.ExitCode; break } catch { Start-Sleep -Milliseconds 200 }
        }
    }
    $stdoutText = if (Test-Path -LiteralPath $stdout) { Get-Content -LiteralPath $stdout -Raw -ErrorAction SilentlyContinue } else { '' }
    # Assigned outside the literal: a bare `if` expression is not a valid value inside a hashtable.
    $stderrText = if (Test-Path -LiteralPath $stderr) { Get-Content -LiteralPath $stderr -Raw -ErrorAction SilentlyContinue } else { '' }
    $json = $null
    if ($stdoutText) {
        foreach ($line in ($stdoutText -split "`r?`n")) {
            if ($line.TrimStart().StartsWith('{')) {
                try { $json = $line | ConvertFrom-Json } catch { }
            }
        }
    }
    return [pscustomobject]@{
        Name     = $Name
        ExitCode = $exitCode
        TimedOut = $timedOut
        Json     = $json
        StdOut   = $stdout
        StdErr   = $stderr
        StdOutText = $stdoutText
        StdErrText = $stderrText
    }
}

function Invoke-PackagingHarness {
    param(
        [Parameter(Mandatory)][string]$HarnessPath,
        [Parameter(Mandatory)][string]$Command,
        [string[]]$ExtraArguments = @(),
        [int]$TimeoutSeconds = 180,
        [hashtable]$Environment
    )
    $arguments = @($Command) + $ExtraArguments
    return Invoke-PackagingExe -ExePath $HarnessPath -Arguments $arguments -TimeoutSeconds $TimeoutSeconds `
        -Name "harness-$Command" -Environment $Environment
}

function Invoke-Worldctl {
    param(
        [Parameter(Mandatory)][string]$WorldctlPath,
        [Parameter(Mandatory)][string[]]$Arguments,
        [int]$TimeoutSeconds = 600
    )
    return Invoke-PackagingExe -ExePath $WorldctlPath -Arguments $Arguments -TimeoutSeconds $TimeoutSeconds -Name 'worldctl'
}

# Reads a nested field out of a probe's JSON without tripping over StrictMode: a probe that fails
# hard prints no JSON at all, and `$probe.Json.status_before.mode` would then throw
# "property cannot be found" *before* the assertion that was meant to report the failure can run.
# Returns $null for a missing container or a missing field; callers assert on the value.
function Get-JsonField {
    param([AllowNull()]$Object, [Parameter(Mandatory)][string]$Path)
    $current = $Object
    foreach ($segment in $Path.Split('.')) {
        if ($null -eq $current) { return $null }
        $property = $current.PSObject.Properties[$segment]
        if (-not $property) { return $null }
        $current = $property.Value
    }
    return $current
}

# The evidence binaries are built from this repository's own sources. They are *not* workspace
# members (the harness carries its own `[workspace]` table; see its Cargo.toml), so building them
# cannot perturb `cargo test --workspace` or the dependency boundary check.
function Resolve-PackagingHarness {
    param([string]$Override, [Parameter(Mandatory)][string]$RepoRoot, [switch]$SkipBuild, [int]$TimeoutSeconds = 1800)
    if ($Override) {
        if (-not (Test-Path -LiteralPath $Override)) { return [pscustomobject]@{ Path = $null; Reason = "the given harness does not exist: $Override" } }
        return [pscustomobject]@{ Path = (Resolve-Path -LiteralPath $Override).Path; Reason = '' }
    }
    $targetRoot = Join-Path $RepoRoot '.tmp\target-x3c-harness'
    $candidates = @(
        (Join-Path $targetRoot 'release\packaging-harness.exe')
        (Join-Path $RepoRoot 'tests\packaging\harness\target\release\packaging-harness.exe')
    )
    foreach ($candidate in $candidates) {
        if (Test-Path -LiteralPath $candidate) { return [pscustomobject]@{ Path = $candidate; Reason = '' } }
    }
    if ($SkipBuild) { return [pscustomobject]@{ Path = $null; Reason = 'the packaging harness has not been built and -SkipBuild was given' } }
    $manifest = Join-Path $RepoRoot 'tests\packaging\harness\Cargo.toml'
    $body = @(
        "`$env:CARGO_TERM_COLOR = 'never'"
        "cargo build --release --manifest-path '$manifest' --target-dir '$targetRoot'"
        'exit $LASTEXITCODE'
    ) -join "`r`n"
    $step = Invoke-PackagingStep -Name 'build-harness' -Body $body -TimeoutSeconds $TimeoutSeconds -WorkingDirectory $RepoRoot
    if ($step.ExitCode -ne 0) {
        return [pscustomobject]@{
            Path   = $null
            Reason = "the packaging harness does not build (exit $($step.ExitCode)): $(Get-PackagingTail -Path $step.StdErr -Lines 12)"
        }
    }
    $exe = Join-Path $targetRoot 'release\packaging-harness.exe'
    if (-not (Test-Path -LiteralPath $exe)) { return [pscustomobject]@{ Path = $null; Reason = "cargo reported success but $exe is missing" } }
    return [pscustomobject]@{ Path = $exe; Reason = '' }
}

function Resolve-PackagingWorldctl {
    param([string]$Override, [Parameter(Mandatory)][string]$RepoRoot, [switch]$SkipBuild, [int]$TimeoutSeconds = 1800)
    if ($Override) {
        if (-not (Test-Path -LiteralPath $Override)) { return [pscustomobject]@{ Path = $null; Reason = "the given worldctl does not exist: $Override" } }
        return [pscustomobject]@{ Path = (Resolve-Path -LiteralPath $Override).Path; Reason = '' }
    }
    $targetRoot = Join-Path $RepoRoot '.tmp\target-x3c-harness'
    $candidates = @(
        (Join-Path $targetRoot 'release\worldctl.exe')
        (Join-Path $RepoRoot 'target\release\worldctl.exe')
        (Join-Path $RepoRoot '.tmp\target-k7\release\worldctl.exe')
        (Join-Path $RepoRoot '.tmp\target-main\release\worldctl.exe')
    )
    foreach ($candidate in $candidates) {
        if (Test-Path -LiteralPath $candidate) { return [pscustomobject]@{ Path = $candidate; Reason = '' } }
    }
    if ($SkipBuild) { return [pscustomobject]@{ Path = $null; Reason = 'worldctl has not been built and -SkipBuild was given' } }
    $body = @(
        "`$env:CARGO_TERM_COLOR = 'never'"
        "cargo build --release -p worldctl --target-dir '$targetRoot'"
        'exit $LASTEXITCODE'
    ) -join "`r`n"
    $step = Invoke-PackagingStep -Name 'build-worldctl' -Body $body -TimeoutSeconds $TimeoutSeconds -WorkingDirectory $RepoRoot
    if ($step.ExitCode -ne 0) {
        return [pscustomobject]@{
            Path   = $null
            Reason = "worldctl does not build (exit $($step.ExitCode)): $(Get-PackagingTail -Path $step.StdErr -Lines 12)"
        }
    }
    $exe = Join-Path $targetRoot 'release\worldctl.exe'
    if (-not (Test-Path -LiteralPath $exe)) { return [pscustomobject]@{ Path = $null; Reason = "cargo reported success but $exe is missing" } }
    return [pscustomobject]@{ Path = $exe; Reason = '' }
}

# WebView2 is what an installed Tauri GUI needs to show a window. Without it the clean-machine leg
# cannot distinguish "our packaging is broken" from "this machine has no runtime", so it is a
# declared environment precondition rather than a failure.
function Test-PackagingWebView2 {
    $keys = @(
        'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
        'HKLM:\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
        'HKCU:\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
    )
    foreach ($key in $keys) {
        if (Test-Path -LiteralPath $key) {
            $item = Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue
            if ($item -and $item.PSObject.Properties['pv'] -and $item.pv) {
                return [pscustomobject]@{ Present = $true; Version = [string]$item.pv; Key = $key }
            }
        }
    }
    return [pscustomobject]@{ Present = $false; Version = $null; Key = $null }
}

# ---------------------------------------------------------------------------------------------
# World creation inside a data directory. The application's catalog identifies a world by its
# directory name (the 32-hex world id), while `worldctl new` creates the directory it is given and
# records the id in its `worldctl.json` sidecar — so the world is generated beside its final home
# and then renamed, which is the only ordering that cannot leave an unreadable directory behind.
# ---------------------------------------------------------------------------------------------

function New-PackagingWorld {
    param(
        [Parameter(Mandatory)][string]$WorldctlPath,
        [Parameter(Mandatory)][string]$DataDir,
        [int64]$Seed = 424242,
        [string]$Archetype = 'realistic_earth',
        [string]$WorldName = 'X3C Gate World'
    )
    $worldsRoot = Join-Path $DataDir 'worlds'
    New-Item -ItemType Directory -Force -Path $worldsRoot | Out-Null
    $staging = Join-Path $worldsRoot ('.staging-' + [guid]::NewGuid().ToString('N').Substring(0, 10))
    try {
        $run = Invoke-Worldctl -WorldctlPath $WorldctlPath -Arguments @(
            'new', '--world-dir', $staging, '--seed', ([string]$Seed), '--archetype', $Archetype, '--name', $WorldName
        )
        if ($run.ExitCode -ne 0) {
            throw "worldctl new failed (exit $($run.ExitCode)): $($run.StdErrText)"
        }
        $manifestPath = Join-Path $staging 'worldctl.json'
        if (-not (Test-Path -LiteralPath $manifestPath)) { throw "worldctl new wrote no manifest at $manifestPath" }
        $manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
        $worldId = [string]$manifest.world_id
        if ($worldId -notmatch '^[0-9a-fA-F]{32}$') { throw "worldctl recorded an unusable world id: '$worldId'" }
        $worldDir = Join-Path $worldsRoot $worldId.ToLowerInvariant()
        if (Test-Path -LiteralPath $worldDir) { Remove-Item -LiteralPath $worldDir -Recurse -Force }
        Move-Item -LiteralPath $staging -Destination $worldDir
        return [pscustomobject]@{
            WorldId    = $worldId.ToLowerInvariant()
            WorldDir   = $worldDir
            Manifest   = $manifest
            CreateJson = $run.Json
            CreateStdOut = $run.StdOutText
        }
    } finally {
        if (Test-Path -LiteralPath $staging) { Remove-Item -LiteralPath $staging -Recurse -Force -ErrorAction SilentlyContinue }
    }
}

# ---------------------------------------------------------------------------------------------
# Snapshot bytes. `schema_version` is a little-endian u32 at offset 11 of the 55-byte `WCSNAP`
# header; rewriting it is how the rollback leg fabricates a save from a *future* build without
# touching any Rust source (see README: this leg is simulated and says so).
# ---------------------------------------------------------------------------------------------

$script:SnapshotSchemaVersionOffset = 11
$script:SnapshotMinimumHeaderBytes = 55

function Get-PackagingSnapshotFiles {
    param([Parameter(Mandatory)][string]$WorldDir)
    $snapshots = Join-Path $WorldDir 'snapshots'
    if (-not (Test-Path -LiteralPath $snapshots)) { return , @() }
    return , @(Get-ChildItem -LiteralPath $snapshots -Recurse -File -Filter '*.wcsnap' | Sort-Object FullName)
}

function Get-PackagingSnapshotSchemaVersion {
    param([Parameter(Mandatory)][string]$Path)
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    if ($bytes.Length -lt $script:SnapshotMinimumHeaderBytes) { throw "not a snapshot (too short): $Path" }
    $magic = [System.Text.Encoding]::ASCII.GetString($bytes, 0, 6)
    if ($magic -ne 'WCSNAP') { throw "not a snapshot (magic '$magic'): $Path" }
    return [int]([uint32]$bytes[11] -bor ([uint32]$bytes[12] -shl 8) -bor ([uint32]$bytes[13] -shl 16) -bor ([uint32]$bytes[14] -shl 24))
}

function Set-PackagingSnapshotSchemaVersion {
    param([Parameter(Mandatory)][string]$Path, [Parameter(Mandatory)][uint32]$SchemaVersion)
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    if ($bytes.Length -lt $script:SnapshotMinimumHeaderBytes) { throw "not a snapshot (too short): $Path" }
    $magic = [System.Text.Encoding]::ASCII.GetString($bytes, 0, 6)
    if ($magic -ne 'WCSNAP') { throw "not a snapshot (magic '$magic'): $Path" }
    if ($null -eq $script:SnapshotSchemaVersionOffset) { $script:SnapshotSchemaVersionOffset = 11 }
    $offset = $script:SnapshotSchemaVersionOffset
    $bytes[$offset]     = [byte]($SchemaVersion -band 0xFF)
    $bytes[$offset + 1] = [byte](($SchemaVersion -shr 8) -band 0xFF)
    $bytes[$offset + 2] = [byte](($SchemaVersion -shr 16) -band 0xFF)
    $bytes[$offset + 3] = [byte](($SchemaVersion -shr 24) -band 0xFF)
    [System.IO.File]::WriteAllBytes($Path, $bytes)
}

# ---------------------------------------------------------------------------------------------
# Byte-level evidence that nothing was deleted or rewritten.
# ---------------------------------------------------------------------------------------------

function Get-PackagingFileSha256 {
    param([Parameter(Mandatory)][string]$Path)
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash
}

# Returns a JSON string, never an array of objects: PowerShell unrolls a one-element array into a
# bare object on return, which would silently turn "one snapshot" into "a snapshot" downstream.
function Get-PackagingTreeFingerprint {
    param([Parameter(Mandatory)][string]$Path)
    if (-not (Test-Path -LiteralPath $Path)) { return '{"exists":false,"files":[]}' }
    $root = (Resolve-Path -LiteralPath $Path).Path
    $files = @()
    foreach ($file in @(Get-ChildItem -LiteralPath $root -Recurse -File -Force | Sort-Object FullName)) {
        $relative = $file.FullName.Substring($root.Length).TrimStart('\')
        $entry = [ordered]@{ path = $relative; length = $file.Length }
        if ($file.Extension -in @('.wcsnap', '.json', '.sqlite', '.sqlite3')) {
            $entry['sha256'] = Get-PackagingFileSha256 -Path $file.FullName
        }
        $files += [pscustomobject]$entry
    }
    return (ConvertTo-Json -InputObject ([pscustomobject]@{ exists = $true; files = $files }) -Compress -Depth 6)
}

function Compare-PackagingFingerprint {
    param(
        [Parameter(Mandatory)][string]$Before,
        [Parameter(Mandatory)][string]$After,
        [string]$IgnorePattern = '(?i)-(wal|shm)$'
    )
    $b = $Before | ConvertFrom-Json
    $a = $After | ConvertFrom-Json
    # Findings are emitted through the pipeline, one string each, and every caller wraps the call
    # in @(...). Do NOT `return ,$findings` here: wrapping that in @() again yields a one-element
    # array whose only element is the array, so `Count -eq 0` could never hold and the detail
    # printed as "System.Object[]".
    if (-not $b.exists) { return }
    if (-not $a.exists) { "the tree disappeared: $($b.files.Count) file(s) were present before"; return }
    $beforeMap = @{}
    foreach ($f in @($b.files)) { $beforeMap[[string]$f.path] = $f }
    $afterMap = @{}
    foreach ($f in @($a.files)) { $afterMap[[string]$f.path] = $f }
    foreach ($path in @($beforeMap.Keys)) {
        # Deletion is never ignorable: that is the promise this gate exists to check.
        if (-not $afterMap.ContainsKey($path)) { "missing: $path"; continue }
        if ($IgnorePattern -and $path -match $IgnorePattern) { continue }
        $old = $beforeMap[$path]
        $new = $afterMap[$path]
        if ([int64]$old.length -ne [int64]$new.length) {
            "size changed: $path ($($old.length) -> $($new.length) bytes)"
            continue
        }
        $oldHash = $old.PSObject.Properties['sha256']
        $newHash = $new.PSObject.Properties['sha256']
        if ($oldHash -and $newHash -and $oldHash.Value -ne $newHash.Value) {
            "content changed: $path"
        }
    }
}

function Get-PackagingMissingPaths {
    param([Parameter(Mandatory)][string]$Fingerprint)
    $data = $Fingerprint | ConvertFrom-Json
    # Emitted unrolled for the same reason as Compare-PackagingFingerprint; callers use @(...).
    if (-not $data.exists) { 'the tree did not exist' }
}

# ---------------------------------------------------------------------------------------------
# Disk accounting. Every temporary tree this gate creates is measured before it is removed, so the
# report states what was actually reclaimed instead of guessing.
# ---------------------------------------------------------------------------------------------

function Get-PackagingDirectoryBytes {
    param([Parameter(Mandatory)][string]$Path)
    if (-not (Test-Path -LiteralPath $Path)) { return 0 }
    $total = 0
    foreach ($file in @(Get-ChildItem -LiteralPath $Path -Recurse -File -Force -ErrorAction SilentlyContinue)) {
        $total += $file.Length
    }
    return $total
}

function Remove-PackagingTree {
    param([Parameter(Mandatory)][string]$Path)
    if (-not (Test-Path -LiteralPath $Path)) { return 0 }
    $bytes = Get-PackagingDirectoryBytes -Path $Path
    Remove-Item -LiteralPath $Path -Recurse -Force -ErrorAction SilentlyContinue
    if (Test-Path -LiteralPath $Path) {
        Start-Sleep -Milliseconds 400
        Remove-Item -LiteralPath $Path -Recurse -Force -ErrorAction SilentlyContinue
    }
    return $bytes
}

function Format-PackagingBytes {
    param([int64]$Bytes)
    if ($Bytes -ge 1GB) { return ('{0:N2} GiB' -f ($Bytes / 1GB)) }
    if ($Bytes -ge 1MB) { return ('{0:N1} MiB' -f ($Bytes / 1MB)) }
    if ($Bytes -ge 1KB) { return ('{0:N1} KiB' -f ($Bytes / 1KB)) }
    return "$Bytes B"
}

# ---------------------------------------------------------------------------------------------
# Machine state that the gate must leave exactly as it found it: the profile directory the app
# resolves by default, and the WORLDCREATION_* environment variables.
# ---------------------------------------------------------------------------------------------

function Suspend-PackagingProfile {
    param([Parameter(Mandatory)][string]$ProfileDir, [Parameter(Mandatory)][string]$BackupDir)
    if (Test-Path -LiteralPath $BackupDir) { Remove-Item -LiteralPath $BackupDir -Recurse -Force }
    $existed = Test-Path -LiteralPath $ProfileDir
    if ($existed) {
        if (-not (Test-Path -LiteralPath $ProfileDir)) { throw "profile vanished: $ProfileDir" }
        Move-Item -LiteralPath $ProfileDir -Destination $BackupDir
    }
    return [pscustomobject]@{ Existed = $existed; BackupDir = $BackupDir; ProfileDir = $ProfileDir }
}

function Restore-PackagingProfile {
    param([Parameter(Mandatory)][pscustomobject]$State)
    if (Test-Path -LiteralPath $State.ProfileDir) { Remove-Item -LiteralPath $State.ProfileDir -Recurse -Force -ErrorAction SilentlyContinue }
    if ($State.Existed -and (Test-Path -LiteralPath $State.BackupDir)) {
        Move-Item -LiteralPath $State.BackupDir -Destination $State.ProfileDir
    }
    return (-not (Test-Path -LiteralPath $State.BackupDir))
}

function Get-PackagingWorldCreationEnvironment {
    # Every variable the product reads, so the gate can both report what was set on the machine and
    # strip it for the "clean machine" leg. `return ,@(...)` keeps it an array: an unrolled
    # one-element array would make `foreach` silently do nothing.
    return , @(
        'WORLDCREATION_LLAMA_SERVER'
        'WORLDCREATION_MODEL_GGUF'
        'WORLDCREATION_LOG_LEVEL'
        'WORLDCREATION_STARTUP_TIMEOUT_MS'
        'WORLDCREATION_DATA_DIR'
        'WORLDCREATION_AI_ENABLED'
    )
}

function Get-PackagingEnvironmentSnapshot {
    $snapshot = [ordered]@{}
    foreach ($name in (Get-PackagingWorldCreationEnvironment)) {
        $value = [Environment]::GetEnvironmentVariable($name, 'Process')
        $snapshot[$name] = $value
    }
    return [pscustomobject]$snapshot
}

function Get-PackagingSanitizedEnvironment {
    # $null means "remove this variable for the child": a clean machine has none of them.
    $environment = @{}
    foreach ($name in (Get-PackagingWorldCreationEnvironment)) { $environment[$name] = $null }
    return $environment
}

# ---------------------------------------------------------------------------------------------
# Assertions. Deliberately soft: one failure must not hide the rest of the evidence, so a gate
# keeps going and the verdict is computed at the end from the collected list. Every failure line
# names what was promised, the expectation, and what was observed instead.
# ---------------------------------------------------------------------------------------------

$script:PackagingFailures = [System.Collections.Generic.List[string]]::new()

function Reset-PackagingFailures { $script:PackagingFailures.Clear() }

function Assert-Packaging {
    param(
        [Parameter(Mandatory)][bool]$Condition,
        [Parameter(Mandatory)][string]$Message,
        [string]$Detail = ''
    )
    if ($Condition) {
        $suffix = if ($Detail) { " [$Detail]" } else { '' }
        Write-PackagingDetail -Name 'ok' -Detail ($Message + $suffix)
        return $true
    }
    $line = if ($Detail) { "$Message — $Detail" } else { $Message }
    $script:PackagingFailures.Add($line)
    Write-Host "   FAILED: $line" -ForegroundColor Red
    return $false
}

function Assert-PackagingText {
    param(
        [Parameter(Mandatory)][string]$Message,
        [AllowNull()]$Actual,
        [Parameter(Mandatory)][string]$Expected
    )
    return Assert-Packaging -Condition ("$Actual" -eq $Expected) -Message $Message -Detail "expected '$Expected', got '$Actual'"
}

function Assert-PackagingContains {
    param(
        [Parameter(Mandatory)][string]$Message,
        [AllowNull()][string]$Text,
        [Parameter(Mandatory)][string]$Needle
    )
    $condition = ($null -ne $Text) -and ($Text -like "*$Needle*")
    return Assert-Packaging -Condition $condition -Message $Message -Detail "expected to contain '$Needle', got '$(if ($Text) { $Text } else { '<null>' })'"
}

function Get-PackagingFailures { return , @($script:PackagingFailures) }

function Complete-PackagingWithFailures {
    param(
        [Parameter(Mandatory)][string]$PassReason,
        [int]$FailCode = 1
    )
    $failures = Get-PackagingFailures
    if ($failures.Count -gt 0) {
        Write-Host ''
        Write-Host "   $($failures.Count) assertion(s) failed:" -ForegroundColor Red
        foreach ($line in $failures) { Write-Host "     - $line" -ForegroundColor Red }
        Complete-Packaging -Verdict 'FAIL' -Code $FailCode -Reason ($failures[0])
    }
    Complete-Packaging -Verdict 'PASS' -Code $script:ExitPass -Reason $PassReason
}