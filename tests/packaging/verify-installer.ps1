#requires -Version 7.0
<#
.SYNOPSIS
    Builds the Windows NSIS installer with the Tauri CLI and proves the produced
    artifact is a real installer, not a stub.

.DESCRIPTION
    This is the packaging gate. JOB-0001 shipped a working Tauri app and a passing
    desktop smoke test but never proved that `tauri build` can produce an installable
    artifact, so "it runs on the dev machine" was the strongest claim the repository
    could make. This script closes that gap with observable evidence.

    What it does, in order:

      1. Preconditions: the front-end package, the Tauri config and installed JS
         dependencies must exist (exit 2 otherwise — a missing artifact, not a failure
         of the code under test).
      2. Build: runs the same command a release engineer runs,
             pnpm --dir apps/studio exec tauri build --bundles nsis
         through the Tauri CLI, so `frontendDist` is embedded and the binary is a
         production build. It does NOT use `cargo build`, which would produce a dev
         binary that loads `build.devUrl` and fails with ERR_CONNECTION_REFUSED.
         A non-zero build/bundle exit is exit 4; an exceeded budget is exit 3.
      3. Artifact: exactly one
             <targetDir>\release\bundle\nsis\<productName>_<version>_<arch>-setup.exe
         must exist and be non-empty (exit 2 otherwise).
      4. Static assertions (exit 1 on any failure):
           a. file size >= 1 MiB (a stub or a partially written file is far smaller);
           b. valid PE image: `MZ` at offset 0 and the `PE\0\0` signature at e_lfanew;
           c. the NSIS stub marker `NullsoftInst` is present in the file. That string is
              emitted by makensis into every NSIS installer; its absence means the file
              is not an NSIS installer at all;
           d. the embedded version resource reports the product name and version from
              `tauri.conf.json` (an installer built from a different config is a real
              defect, not a formatting detail);
           e. the SHA256 and exact size are printed so a human can compare artifacts.
      5. Optional -InstallCheck: silent install of that artifact for the CURRENT USER
         only into `<repo>\.tmp\packaging-install` (`/S /D=`), then asserts that the
         host executable and `uninstall.exe` were really written and that the HKCU
         uninstall key reports the configured version. With -SmokeInstalled it then
         runs the existing desktop smoke test (tests/smoke/e2e-smoke.ps1) against the
         INSTALLED executable, which is the only check that proves the installed
         artifact launches. Finally it runs the uninstaller and asserts the install
         directory and the uninstall registry key are gone. It never elevates and never
         installs for all users (bundle.windows.nsis.installMode defaults to
         currentUser); the install directory is always inside the repository's .tmp.

    Build isolation: CARGO_TARGET_DIR defaults to `<repo>\.tmp\target-k7` so this gate
    does not contend with another agent's or a developer's default `target/` directory
    and does not resolve the repository-root cargo workspace.

.PARAMETER SkipBuild
    Verify the installer that is already in the target directory instead of building
    one. Useful for re-checking a artifact someone else produced.

.PARAMETER InstallCheck
    Perform the silent per-user install/uninstall assertions described above.

.PARAMETER SmokeInstalled
    Implies -InstallCheck and additionally runs the desktop smoke test against the
    installed executable. Requires an interactive desktop session and WebView2.

.PARAMETER TimeoutSeconds
    Budget for the whole Tauri build+bundle step. Default 1800 (a cold Rust release
    build of the Tauri dependency tree is minutes, not seconds).

.PARAMETER TargetDir
    Cargo target directory. Defaults to CARGO_TARGET_DIR when set, else
    `<repo>\.tmp\target-k7`.

.PARAMETER InstallerPath
    Verify this exact installer file instead of searching the bundle directory. Use
    together with -SkipBuild when the artifact lives outside the bundle directory.

.OUTPUTS
    Exit codes: 0 = PASS, 1 = assertion failed, 2 = missing artifact/precondition,
    3 = timeout, 4 = build failure. Always prints exactly one summary line starting
    with `PACKAGING: PASS` or `PACKAGING: FAIL`.

.EXAMPLE
    pwsh -NoProfile -File tests/packaging/verify-installer.ps1

.EXAMPLE
    pwsh -NoProfile -File tests/packaging/verify-installer.ps1 -InstallCheck -SmokeInstalled

.EXAMPLE
    pwsh -NoProfile -File tests/packaging/verify-installer.ps1 -SkipBuild -InstallerPath '.tmp/target-k7/release/bundle/nsis/WorldCreation Studio_0.1.0_x64-setup.exe'
#>
[CmdletBinding()]
param(
    [switch] $SkipBuild,
    [switch] $InstallCheck,
    [switch] $SmokeInstalled,
    [int]    $TimeoutSeconds = 1800,
    [string] $TargetDir,
    [string] $InstallerPath
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$ExitPass        = 0
$ExitAssert      = 1
$ExitNoArtifact  = 2
$ExitTimeout     = 3
$ExitBuildFailed = 4

$RepoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
$StudioDir = Join-Path $RepoRoot 'apps\studio'
$TauriConf = Join-Path $StudioDir 'src-tauri\tauri.conf.json'
$WorkDir   = Join-Path $RepoRoot '.tmp\packaging'
$LogDir    = Join-Path $WorkDir 'logs'

if ($SmokeInstalled) { $InstallCheck = $true }
if ([string]::IsNullOrWhiteSpace($TargetDir)) {
    if (-not [string]::IsNullOrWhiteSpace($env:CARGO_TARGET_DIR)) { $TargetDir = $env:CARGO_TARGET_DIR }
    else { $TargetDir = Join-Path $RepoRoot '.tmp\target-k7' }
}
if (-not [System.IO.Path]::IsPathRooted($TargetDir)) { $TargetDir = Join-Path $RepoRoot $TargetDir }

# ---------------------------------------------------------------------------
# helpers
# ---------------------------------------------------------------------------

function Write-Section { param([string] $Text) Write-Host ''; Write-Host "== $Text" -ForegroundColor Cyan }
function Write-Note    { param([string] $Text) Write-Host "   $Text" }

<#
.SYNOPSIS
    Runs a PowerShell script body in a child pwsh process with a hard timeout.
.DESCRIPTION
    A child process is used so the timeout can kill the whole tree: a build stuck in
    cargo or makensis must fail the gate rather than hang a CI job, and the exit code
    and captured output are read from the child rather than guessed.
#>
function Invoke-PwshStep {
    param(
        [Parameter(Mandatory)] [string] $Name,
        [Parameter(Mandatory)] [string] $Body,
        [Parameter(Mandatory)] [int]    $TimeoutS,
        [string]                        $StdOutPath,
        [string]                        $StdErrPath
    )

    $stepFile = Join-Path $WorkDir "step-$Name.ps1"
    Set-Content -LiteralPath $stepFile -Value (@('Set-StrictMode -Version Latest', $Body) -join [Environment]::NewLine) -Encoding utf8NoBOM

    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $proc = Start-Process -FilePath (Get-Process -Id $PID).Path -ArgumentList @('-NoProfile', '-File', $stepFile) -PassThru `
        -RedirectStandardOutput $StdOutPath -RedirectStandardError $StdErrPath -WorkingDirectory $RepoRoot
    $timedOut = $false
    if (-not $proc.WaitForExit($TimeoutS * 1000)) {
        $timedOut = $true
        try { $proc.Kill($true) } catch { }
        [void] $proc.WaitForExit(15000)
    }
    $sw.Stop()

    # Reading ExitCode can transiently fail right after the process object is torn
    # down under heavy load; retry before concluding anything, and never report an
    # unavailable exit code as "the step failed" without saying so.
    $code = $null
    if (-not $timedOut) {
        for ($attempt = 0; $attempt -lt 10 -and $null -eq $code; $attempt++) {
            try { $code = $proc.ExitCode } catch { Start-Sleep -Milliseconds 200 }
        }
    }
    $reason = if ($timedOut) { 'timeout' } elseif ($null -eq $code) { 'exit-code-unavailable' } else { 'ok' }
    return [pscustomobject]@{
        Name     = $Name
        ExitCode = $code
        TimedOut = $timedOut
        Reason   = $reason
        Seconds  = [math]::Round($sw.Elapsed.TotalSeconds, 1)
        StdOut   = $StdOutPath
        StdErr   = $StdErrPath
    }
}

function Get-Tail {
    param([string] $Path, [int] $Lines = 25)
    if (-not (Test-Path -LiteralPath $Path)) { return '<no output>' }
    $all = @(Get-Content -LiteralPath $Path -ErrorAction SilentlyContinue)
    if ($all.Count -eq 0) { return '<no output>' }
    return ((@($all | Select-Object -Last $Lines)) -join [Environment]::NewLine)
}

<#
.SYNOPSIS
    Installs the artifact for the current user, runs optional checks, then uninstalls.
.DESCRIPTION
    Returns a list of assertion objects (Name/Ok/Detail). Cleanup (silent uninstall)
    always runs, even when an assertion failed, so the machine is not left with an
    installed copy of the app.
#>
function Invoke-InstallCheck {
    param(
        [Parameter(Mandatory)] [string] $Installer,
        [Parameter(Mandatory)] [string] $Version,
        [Parameter(Mandatory)] [string] $ProductName,
        [bool]                  $RunSmoke
    )

    $results = [System.Collections.Generic.List[object]]::new()
    $installDir = Join-Path $RepoRoot '.tmp\packaging-install'
    $uninstallKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$ProductName"

    if (Test-Path -LiteralPath $installDir) { Remove-Item -LiteralPath $installDir -Recurse -Force }

    # /S silent, /D=<dir> last and unquoted (NSIS requires that exact form). The
    # installer's installMode is currentUser, so this is a per-user install with no UAC.
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $install = Start-Process -FilePath $Installer -ArgumentList '/S', "/D=$installDir" -PassThru -Wait
    $sw.Stop()
    $results.Add([pscustomobject]@{ Name = 'silent install exit'; Ok = ($install.ExitCode -eq 0); Detail = "exit=$($install.ExitCode) elapsed=$([math]::Round($sw.Elapsed.TotalSeconds,1))s dir=$installDir" })

    $hostExe = Join-Path $installDir 'studio-host.exe'
    $uninstExe = Join-Path $installDir 'uninstall.exe'
    $results.Add([pscustomobject]@{ Name = 'installed host exe present'; Ok = (Test-Path -LiteralPath $hostExe); Detail = $(if (Test-Path -LiteralPath $hostExe) { "$([math]::Round((Get-Item -LiteralPath $hostExe).Length / 1MB, 2)) MiB" } else { 'missing' }) })
    $results.Add([pscustomobject]@{ Name = 'installed uninstaller present'; Ok = (Test-Path -LiteralPath $uninstExe); Detail = $(if (Test-Path -LiteralPath $uninstExe) { "$((Get-Item -LiteralPath $uninstExe).Length) bytes" } else { 'missing' }) })

    $key = Get-ItemProperty -LiteralPath $uninstallKey -ErrorAction SilentlyContinue
    $results.Add([pscustomobject]@{ Name = 'HKCU uninstall key version'; Ok = ($null -ne $key -and "$($key.DisplayVersion)" -eq $Version); Detail = $(if ($null -ne $key) { "DisplayVersion='$($key.DisplayVersion)' expected='$Version'" } else { "missing $uninstallKey" }) })

    if ($RunSmoke -and (Test-Path -LiteralPath $hostExe)) {
        $smokeLog = Join-Path $LogDir 'installed-smoke.log'
        $smoke = Invoke-PwshStep -Name 'installed-smoke' -TimeoutS 180 -StdOutPath $smokeLog -StdErrPath (Join-Path $LogDir 'installed-smoke.err.log') -Body @"
`$env:STUDIO_EXE = '$hostExe'
& '$RepoRoot\tests\smoke\e2e-smoke.ps1' -ExePath '$hostExe' -TimeoutSeconds 90 -LogDir '$LogDir\smoke'
exit `$LASTEXITCODE
"@
        $tail = Get-Tail -Path $smokeLog -Lines 12
        $results.Add([pscustomobject]@{ Name = 'installed exe desktop smoke'; Ok = ($smoke.ExitCode -eq 0); Detail = "exit=$($smoke.ExitCode) log=$smokeLog" })
        Write-Host $tail
    }

    # Cleanup: silent uninstall, then assert the machine is clean again.
    if (Test-Path -LiteralPath $uninstExe) {
        $un = Start-Process -FilePath $uninstExe -ArgumentList '/S' -PassThru -Wait
        $deadline = (Get-Date).AddSeconds(30)
        while ((Get-Date) -lt $deadline -and (Test-Path -LiteralPath $installDir)) { Start-Sleep -Milliseconds 500 }
        $results.Add([pscustomobject]@{ Name = 'silent uninstall exit'; Ok = ($un.ExitCode -eq 0); Detail = "exit=$($un.ExitCode)" })
        $results.Add([pscustomobject]@{ Name = 'install dir removed'; Ok = (-not (Test-Path -LiteralPath $installDir)); Detail = $installDir })
        $results.Add([pscustomobject]@{ Name = 'uninstall key removed'; Ok = (-not (Test-Path -LiteralPath $uninstallKey)); Detail = $uninstallKey })
    }
    else {
        $results.Add([pscustomobject]@{ Name = 'cleanup possible'; Ok = $false; Detail = 'uninstall.exe missing; cannot undo the install' })
    }

    return $results
}

function Finish-Packaging {
    param([int] $Code, [string] $Verdict, [string] $Reason)
    Write-Host ''
    if ($Verdict -eq 'PASS') { Write-Host "PACKAGING: PASS $Reason" -ForegroundColor Green }
    else { Write-Host "PACKAGING: FAIL exit=$Code $Reason" -ForegroundColor Red }
    exit $Code
}

# ---------------------------------------------------------------------------
# 0. context and preconditions
# ---------------------------------------------------------------------------

New-Item -ItemType Directory -Force -Path $WorkDir, $LogDir | Out-Null

Write-Section 'context'
Write-Note "repo:       $RepoRoot"
Write-Note "target dir: $TargetDir"
Write-Note "pwsh:       $($PSVersionTable.PSVersion)"
Write-Note "os:         $([System.Environment]::OSVersion.VersionString)"

Write-Section 'preconditions'
foreach ($required in @(
        (Join-Path $StudioDir 'package.json'),
        $TauriConf,
        (Join-Path $RepoRoot 'pnpm-workspace.yaml'))) {
    if (-not (Test-Path -LiteralPath $required -PathType Leaf)) {
        Finish-Packaging -Code $ExitNoArtifact -Verdict 'FAIL' -Reason "reason=missing-artifact detail='$required does not exist'"
    }
}
if (-not (Test-Path -LiteralPath (Join-Path $RepoRoot 'node_modules'))) {
    Finish-Packaging -Code $ExitNoArtifact -Verdict 'FAIL' -Reason "reason=missing-artifact detail='node_modules missing; run pnpm install --frozen-lockfile'"
}
Write-Note 'config, package and node_modules present'

$config = Get-Content -LiteralPath $TauriConf -Raw | ConvertFrom-Json
$productName = $config.productName
$version = $config.version
$iconRel = @($config.bundle.icon)
Write-Note "productName: $productName"
Write-Note "version:     $version"
Write-Note "bundle.icon: $($iconRel -join ', ')"
foreach ($icon in $iconRel) {
    $iconPath = Join-Path (Split-Path -Parent $TauriConf) $icon
    if (-not (Test-Path -LiteralPath $iconPath -PathType Leaf)) {
        Finish-Packaging -Code $ExitNoArtifact -Verdict 'FAIL' -Reason "reason=missing-artifact detail='bundle.icon entry not found: $iconPath'"
    }
}

# ---------------------------------------------------------------------------
# 1. build the installer (Tauri CLI, production build, NSIS only)
# ---------------------------------------------------------------------------

if (-not $SkipBuild) {
    Write-Section 'build (tauri build --bundles nsis)'
    Write-Note 'production path: beforeBuildCommand embeds frontendDist; NOT cargo build'
    $build = Invoke-PwshStep -Name 'tauri-build-nsis' -TimeoutS $TimeoutSeconds `
        -StdOutPath (Join-Path $LogDir 'tauri-build-nsis.log') `
        -StdErrPath (Join-Path $LogDir 'tauri-build-nsis.err.log') `
        -Body @"
`$env:CARGO_TARGET_DIR = '$TargetDir'
`$env:CARGO_TERM_COLOR = 'never'
pnpm --dir '$StudioDir' exec tauri build --bundles nsis
exit `$LASTEXITCODE
"@
    Write-Note "elapsed: $($build.Seconds)s"
    Write-Host (Get-Tail -Path $build.StdOut -Lines 20)
    if ($build.TimedOut) {
        Finish-Packaging -Code $ExitTimeout -Verdict 'FAIL' -Reason "reason=build-timeout budget=${TimeoutSeconds}s log=$($build.StdOut)"
    }
    if ($build.ExitCode -ne 0) {
        $errTail = Get-Tail -Path $build.StdErr -Lines 15
        if ($errTail -ne '<no output>') { Write-Host $errTail }
        if ($build.Reason -eq 'exit-code-unavailable') {
            Finish-Packaging -Code $ExitAssert -Verdict 'FAIL' -Reason "reason=exit-code-unavailable detail='the build process finished but its exit code could not be read; inspect the logs before trusting any verdict' log=$($build.StdOut) errlog=$($build.StdErr)"
        }
        Finish-Packaging -Code $ExitBuildFailed -Verdict 'FAIL' -Reason "reason=build-failed exit=$($build.ExitCode) log=$($build.StdOut)"
    }
}
else {
    Write-Section 'build'
    Write-Note 'skipped (-SkipBuild): verifying the artifact already on disk'
}

# ---------------------------------------------------------------------------
# 2. locate exactly one installer
# ---------------------------------------------------------------------------

Write-Section 'locate installer'

if (-not [string]::IsNullOrWhiteSpace($InstallerPath)) {
    $candidate = $InstallerPath
    if (-not [System.IO.Path]::IsPathRooted($candidate)) { $candidate = Join-Path $RepoRoot $candidate }
    if (-not (Test-Path -LiteralPath $candidate -PathType Leaf)) {
        Finish-Packaging -Code $ExitNoArtifact -Verdict 'FAIL' -Reason "reason=missing-artifact detail='installer not found: $candidate'"
    }
    $installer = (Resolve-Path -LiteralPath $candidate).Path
    Write-Note "explicit: $installer"
}
else {
    $bundleDir = Join-Path $TargetDir 'release\bundle\nsis'
    $pattern = "${productName}_${version}_*-setup.exe"
    Write-Note "searching: $bundleDir (pattern $pattern)"
    if (-not (Test-Path -LiteralPath $bundleDir -PathType Container)) {
        Finish-Packaging -Code $ExitNoArtifact -Verdict 'FAIL' -Reason "reason=missing-artifact detail='bundle directory not found: $bundleDir'"
    }
    $found = @(Get-ChildItem -LiteralPath $bundleDir -Filter $pattern -File -ErrorAction SilentlyContinue)
    if ($found.Count -eq 0) {
        Finish-Packaging -Code $ExitNoArtifact -Verdict 'FAIL' -Reason "reason=missing-artifact detail='no $pattern under $bundleDir'"
    }
    if ($found.Count -gt 1) {
        Finish-Packaging -Code $ExitNoArtifact -Verdict 'FAIL' -Reason "reason=ambiguous-artifact detail='$(@($found.Name) -join ', '); pass -InstallerPath'"
    }
    $installer = $found[0].FullName
    Write-Note "found: $installer"
}

# ---------------------------------------------------------------------------
# 3. static proof that this is a real NSIS installer
# ---------------------------------------------------------------------------

Write-Section 'static assertions'

$item = Get-Item -LiteralPath $installer
$sha256 = (Get-FileHash -LiteralPath $installer -Algorithm SHA256).Hash
Write-Note ("artifact: {0}" -f $item.Name)
Write-Note ("size:     {0:N0} bytes ({1:N2} MiB)" -f $item.Length, ($item.Length / 1MB))
Write-Note ("sha256:   {0}" -f $sha256)
Write-Note ("mtime:    {0:u}" -f $item.LastWriteTimeUtc)

$failures = [System.Collections.Generic.List[string]]::new()

# (a) size: a stub/truncated download is orders of magnitude smaller than a real bundle.
if ($item.Length -ge 1MB) { Write-Note 'size >= 1 MiB: ok' }
else { $failures.Add("size $($item.Length) bytes is below the 1 MiB floor; this is a stub or a truncated artifact") }

# (b) PE image: `MZ` at 0, e_lfanew at 0x3C, `PE\0\0` at that offset.
$bytes = [System.IO.File]::ReadAllBytes($installer)
$mzOk = ($bytes.Length -gt 0x40 -and $bytes[0] -eq 0x4D -and $bytes[1] -eq 0x5A)
if ($mzOk) { Write-Note 'PE header: MZ ok' } else { $failures.Add('missing MZ header; not a Windows PE executable') }
$peOk = $false
if ($mzOk) {
    $peOffset = [BitConverter]::ToInt32($bytes, 0x3C)
    if ($peOffset -gt 0 -and $peOffset + 4 -le $bytes.Length -and
        $bytes[$peOffset] -eq 0x50 -and $bytes[$peOffset + 1] -eq 0x45 -and
        $bytes[$peOffset + 2] -eq 0 -and $bytes[$peOffset + 3] -eq 0) {
        $peOk = $true
        Write-Note ("PE header: PE\0\0 at e_lfanew=0x{0:X} ok" -f $peOffset)
    }
    else { $failures.Add('missing PE\0\0 signature at e_lfanew; not a valid PE image') }
}

# (c) NSIS stub marker. makensis embeds this literal in every installer it produces;
#     if it is absent the file is not an NSIS installer, whatever its extension says.
$ascii = [System.Text.Encoding]::ASCII.GetString($bytes)
if ($ascii.Contains('NullsoftInst')) { Write-Note 'NSIS stub marker NullsoftInst: present' }
else { $failures.Add('NSIS stub marker NullsoftInst not found; the file is not an NSIS installer') }

# (d) the artifact must carry the product identity from tauri.conf.json.
$versionInfo = $item.VersionInfo
if ("$($versionInfo.ProductName)" -eq "$productName") { Write-Note "version resource productName: '$productName' ok" }
else { $failures.Add("version resource ProductName='$($versionInfo.ProductName)' does not match tauri.conf.json '$productName'") }
if ("$($versionInfo.FileVersion)" -eq "$version") { Write-Note "version resource fileVersion: '$version' ok" }
else { $failures.Add("version resource FileVersion='$($versionInfo.FileVersion)' does not match tauri.conf.json '$version'") }

if ($failures.Count -gt 0) {
    Write-Host ''
    foreach ($one in $failures) { Write-Host "   ASSERTION FAILED: $one" -ForegroundColor Red }
    Finish-Packaging -Code $ExitAssert -Verdict 'FAIL' -Reason "reason=installer-assertions detail='$(@($failures) -join ' | ')'"
}

# ---------------------------------------------------------------------------
# 4. optional dynamic proof: install per-user, check, uninstall
# ---------------------------------------------------------------------------

if ($InstallCheck) {
    Write-Section 'install check (per-user, silent, into .tmp)'
    Write-Note "installer: $installer"
    Write-Note 'installMode is currentUser (bundle.windows.nsis default): no elevation, no all-users install'

    $installResults = Invoke-InstallCheck -Installer $installer -Version $version -ProductName $productName -RunSmoke ([bool]$SmokeInstalled)
    $installFailures = @($installResults | Where-Object { -not $_.Ok })

    foreach ($r in $installResults) {
        $mark = if ($r.Ok) { 'ok  ' } else { 'FAIL' }
        Write-Host ("   [{0}] {1}: {2}" -f $mark, $r.Name, $r.Detail)
    }
    if ($installFailures.Count -gt 0) {
        Finish-Packaging -Code $ExitAssert -Verdict 'FAIL' -Reason "reason=install-check detail='$((@($installFailures | ForEach-Object { $_.Name })) -join ', ')'"
    }
}

# ---------------------------------------------------------------------------
# 5. summary
# ---------------------------------------------------------------------------

Write-Section 'summary'
Write-Note 'proved: the Tauri CLI produced an NSIS installer; it is a valid PE image'
Write-Note '        carrying the NSIS stub marker and the product identity/version from'
Write-Note '        tauri.conf.json.'
if ($InstallCheck) { Write-Note 'proved: it installs per-user, writes the expected files and uninstall key, and uninstalls cleanly.' }
Write-Note 'not proved: the installer on a machine without the WebView2 runtime (the'
Write-Note '        configured webviewInstallMode is downloadBootstrapper, which resolves'
Write-Note '        the bootstrapper at install time), code signing, or a real GitHub CI run.'

$installNote = if ($InstallCheck) { 'install_check=pass' } else { 'install_check=skipped' }
Finish-Packaging -Code $ExitPass -Verdict 'PASS' -Reason "installer=$installer size=$($item.Length) sha256=$sha256 $installNote"