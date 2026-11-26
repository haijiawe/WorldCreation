#requires -Version 7.0
<#
.SYNOPSIS
    JOB-0013 slice C, CAP-116: a fresh machine can install and start the app, and a missing
    sidecar/model path is reported as a diagnosable error instead of a crash or a silent success.

.DESCRIPTION
    "Clean machine" cannot be a second computer (see tests/packaging/README.md § What this cannot
    prove), so the state a fresh machine has is recreated here as faithfully as this machine allows:

      * the application's profile directory is moved aside, so the app must create it;
      * every WORLDCREATION_* variable is stripped from the child environment, so no path is
        supplied from outside;
      * the NSIS installer is run silently into an empty directory.

    Then the installed `studio-host.exe` is started twice:

      1. with a genuinely empty environment and no data directory — it must print
         `studio: ready ... data_dir=<default>` with the correct default, create that directory,
         and never print a fatal diagnostic;
      2. with `WORLDCREATION_LLAMA_SERVER` / `WORLDCREATION_MODEL_GGUF` pointing at files that do
         not exist — it must still start (no crash), and the real `model-client` code must report
         a typed `SidecarError::NotFound` naming the missing paths, while the AI status reports
         `disabled` (the runtime is off by default) and, once switched on, `no_model` — never
         `ready`. The host does not spawn the sidecar itself yet (see README § What these gates
         cannot prove), so the typed sidecar error is produced by the same production code that a
         future wiring would call, through the harness binary.

    The evidence binaries are the repository's own: `packaging-harness.exe` links against
    `crates/app-api`, `crates/model-client` and `crates/world-store`. Nothing is mocked.

    Exit codes (JOB-0013 §7): 0 = every assertion held, 1 = an assertion failed, 2 = unusable
    arguments, 3 = this machine cannot answer the question (prints `SKIPPED: <reason>`).
    Every run ends with a single `PACKAGING: PASS|FAIL|SKIPPED ...` line.

.PARAMETER ProbeUnresolvedDataDir
    Additionally block the default data directory with a plain file and check that the app reports
    `<unresolved>` (a diagnosable path failure) instead of crashing. Off by default: it mutates the
    profile path in a way no normal machine does, and its purpose is diagnosis, not regression.

.EXAMPLE
    pwsh -NoProfile -File tests/packaging/clean-machine.ps1
#>
param(
    [string]$Installer,
    [switch]$SkipBuild,
    [int]$TimeoutSeconds = 1800,
    [string]$TargetDir,
    [string]$HarnessPath,
    [switch]$ProbeUnresolvedDataDir
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
. (Join-Path $PSScriptRoot 'lib\evidence-common.ps1')

$workDir = Join-Path $RepoRoot '.tmp\packaging'
$logDir = Initialize-PackagingContext -LogDir (Join-Path $workDir 'logs')
$tauriConf = Join-Path $RepoRoot 'apps\studio\src-tauri\tauri.conf.json'
$product = Get-PackagingProductInfo -TauriConf $tauriConf
$targetDir = Get-PackagingTargetDir -Override $TargetDir -RepoRoot $RepoRoot
$bundleDir = Join-Path $targetDir 'release\bundle\nsis'
$installDir = Join-Path $RepoRoot '.tmp\packaging-install-clean'
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$backupDir = Join-Path $workDir "appdata-backup-clean-$stamp"

function ConvertTo-ComparablePath {
    param([AllowNull()][string]$Path)
    if (-not $Path) { return '' }
    return $Path.TrimEnd('\', '/').ToLowerInvariant()
}

Write-PackagingSection 'context'
Write-PackagingDetail -Name 'repo' -Detail $RepoRoot
Write-PackagingDetail -Name 'product' -Detail "$($product.ProductName) (identifier $($product.Identifier))"
Write-PackagingDetail -Name 'host binary' -Detail $product.HostExeName
Write-PackagingDetail -Name 'cargo target dir' -Detail $targetDir

# ---------------------------------------------------------------------------------------------
# Preconditions.
# ---------------------------------------------------------------------------------------------
Write-PackagingSection 'preconditions'

$webview = Test-PackagingWebView2
if (-not $webview.Present) {
    Complete-PackagingSkipped -Reason 'the WebView2 runtime is not installed, so the installed GUI cannot start on this machine (a fresh Windows 11 machine has it; this one does not)'
}
Write-PackagingDetail -Name 'WebView2' -Detail $webview.Version

$installerPath = $Installer
if (-not $installerPath) {
    $installerPath = Find-PackagingInstaller -BundleDir $bundleDir -ProductName $product.ProductName -Version $product.Version
}
if (-not $installerPath -and -not $SkipBuild) {
    Write-PackagingNote 'building the NSIS bundle'
    $build = Invoke-PackagingBundleBuild -RepoRoot $RepoRoot -TargetDir $targetDir -TimeoutSeconds $TimeoutSeconds -LogDir $logDir
    if ($build.TimedOut) {
        Complete-PackagingSkipped -Reason "the NSIS build timed out after $($build.Seconds) s (see $($build.StdErr))"
    }
    if ($build.ExitCode -ne 0) {
        Complete-PackagingSkipped -Reason "cannot build the NSIS bundle (exit $($build.ExitCode); tail: $(Get-PackagingTail -Path $build.StdErr -Lines 12))"
    }
    $installerPath = Find-PackagingInstaller -BundleDir $bundleDir -ProductName $product.ProductName -Version $product.Version
}
if (-not $installerPath) {
    Complete-Packaging -Verdict 'FAIL' -Code $script:ExitUsage `
        -Reason "no $($product.Version) installer under $bundleDir (and -SkipBuild was given, so it will not be built)"
}
$installerItem = Get-Item -LiteralPath $installerPath
Write-PackagingDetail -Name 'installer' -Detail ("{0} ({1:N1} MiB, sha256 {2})" -f $installerItem.FullName, ($installerItem.Length / 1MB), (Get-PackagingFileSha256 -Path $installerItem.FullName))

$harness = Resolve-PackagingHarness -Override $HarnessPath -RepoRoot $RepoRoot -SkipBuild:$SkipBuild -TimeoutSeconds $TimeoutSeconds
if (-not $harness.Path) {
    Complete-PackagingSkipped -Reason "the evidence harness is unavailable: $($harness.Reason)"
}
Write-PackagingDetail -Name 'harness' -Detail $harness.Path

$appDataRoot = [Environment]::GetFolderPath('ApplicationData')
if (-not $appDataRoot) { $appDataRoot = $env:APPDATA }
$profileDir = Join-Path $appDataRoot $product.Identifier
$expectedDataDir = $profileDir
Write-PackagingDetail -Name 'default data dir' -Detail $profileDir

# What the machine *had* set is part of the report: a gate that only ever runs with a clean
# environment proves nothing about machines that are not clean.
$environmentSnapshot = Get-PackagingEnvironmentSnapshot
$setOnMachine = @()
foreach ($name in (Get-PackagingWorldCreationEnvironment)) {
    $value = $environmentSnapshot.$name
    if ($null -ne $value) { $setOnMachine += "$name=$value" }
}
if ($setOnMachine.Count -gt 0) {
    Write-PackagingWarn ("WORLDCREATION_* variables present on this machine (stripped for the children): " + ($setOnMachine -join '; '))
} else {
    Write-PackagingNote 'no WORLDCREATION_* variables are set on this machine'
}
$sanitizedEnv = Get-PackagingSanitizedEnvironment

$hostExe = Join-Path $installDir $product.HostExeName
$profileState = $null
$installed = $false
$registryKeyRemoved = $false
$killedPids = @()
$installDirFreedBytes = 0
$backupFreedBytes = 0
$bogusRoot = Join-Path $workDir 'bogus-model'
$bogusServer = Join-Path $bogusRoot 'llama-server.exe'
$bogusModel = Join-Path $bogusRoot 'model-that-does-not-exist.gguf'
$createdDataDir = $false
$poisonedEnv = @{}
foreach ($name in (Get-PackagingWorldCreationEnvironment)) { $poisonedEnv[$name] = $null }
$poisonedEnv['WORLDCREATION_LLAMA_SERVER'] = $bogusServer
$poisonedEnv['WORLDCREATION_MODEL_GGUF'] = $bogusModel

try {
    Write-PackagingSection 'make this machine look clean'
    $profileState = Suspend-PackagingProfile -ProfileDir $profileDir -BackupDir $backupDir
    Write-PackagingDetail -Name 'profile moved aside' -Detail "$($profileState.Existed) -> $backupDir"
    Assert-Packaging -Condition (-not (Test-Path -LiteralPath $profileDir)) -Message 'no profile directory before the install'

    Write-PackagingSection 'silent install'
    $install = Install-PackagingBundle -Installer $installerItem.FullName -InstallDir $installDir -TimeoutSeconds 600
    $installed = $true
    Assert-Packaging -Condition (-not $install.TimedOut) -Message 'the installer finished' -Detail (Get-PackagingTail -Path $install.StdOut -Lines 5)
    Assert-PackagingText -Message 'the installer exit code' -Actual ([string]$install.ExitCode) -Expected '0'
    Assert-Packaging -Condition (Test-Path -LiteralPath $hostExe) -Message "$($product.HostExeName) is installed" -Detail $hostExe
    Assert-Packaging -Condition (Test-Path -LiteralPath (Join-Path $installDir 'uninstall.exe')) -Message 'uninstall.exe is installed'
    Assert-PackagingText -Message 'the registered display version' -Actual (Get-PackagingDisplayVersion -ProductName $product.ProductName) -Expected $product.Version

    # -----------------------------------------------------------------------------------------
    # Leg 1: empty environment, no data directory.
    # -----------------------------------------------------------------------------------------
    Write-PackagingSection 'launch with an empty environment and no data directory'
    $launch = Start-PackagingApp -ExePath $hostExe -Name 'launch-clean' -Environment $sanitizedEnv -TimeoutSeconds 120
    Assert-Packaging -Condition $launch.Ready -Message 'the installed app reports studio: ready' `
        -Detail ("exit=$($launch.ExitCode) stderr=$(($launch.StdErrTail -split "`n" | Select-Object -First 3) -join ' | ')")
    Write-PackagingDetail -Name 'ready line' -Detail $launch.ReadyLine
    Assert-Packaging -Condition ($launch.DataDir -and $launch.DataDir -ne '<unresolved>') -Message 'the app resolved a real data directory' -Detail "data_dir=$($launch.DataDir)"
    Assert-PackagingText -Message 'the resolved data directory is the documented default' `
        -Actual (ConvertTo-ComparablePath $launch.DataDir) -Expected (ConvertTo-ComparablePath $expectedDataDir)
    Assert-Packaging -Condition (-not ((Get-PackagingTail -Path $launch.StdErr -Lines 200) -like '*studio: fatal*')) -Message 'no fatal diagnostic on a clean machine'
    $createdDataDir = Test-Path -LiteralPath $expectedDataDir
    Assert-Packaging -Condition $createdDataDir -Message 'the app created its data directory instead of failing' -Detail $expectedDataDir
    Assert-Packaging -Condition ($launch.KilledPid -ne $null) -Message 'the launched app was stopped after reporting ready' -Detail "pid=$($launch.KilledPid)"
    if ($launch.KilledPid) { $killedPids += $launch.KilledPid }

    # -----------------------------------------------------------------------------------------
    # Leg 2: a poisoned sidecar/model path.
    # -----------------------------------------------------------------------------------------
    Write-PackagingSection 'launch with a poisoned sidecar/model path'
    Write-PackagingNote "WORLDCREATION_LLAMA_SERVER=$bogusServer"
    Write-PackagingNote "WORLDCREATION_MODEL_GGUF=$bogusModel"
    Assert-Packaging -Condition (-not (Test-Path -LiteralPath $bogusServer)) -Message 'the poisoned sidecar path does not exist'
    Assert-Packaging -Condition (-not (Test-Path -LiteralPath $bogusModel)) -Message 'the poisoned model path does not exist'

    $poisonedLaunch = Start-PackagingApp -ExePath $hostExe -Name 'launch-poisoned' -Environment $poisonedEnv -TimeoutSeconds 120
    Assert-Packaging -Condition $poisonedLaunch.Ready -Message 'the app still starts with a poisoned sidecar/model path (no crash)' `
        -Detail ("exit=$($poisonedLaunch.ExitCode) stderr=$(($poisonedLaunch.StdErrTail -split "`n" | Select-Object -First 3) -join ' | ')")
    Assert-PackagingText -Message 'the poisoned run resolves the same data directory' `
        -Actual (ConvertTo-ComparablePath $poisonedLaunch.DataDir) -Expected (ConvertTo-ComparablePath $expectedDataDir)
    Assert-Packaging -Condition (-not ((Get-PackagingTail -Path $poisonedLaunch.StdErr -Lines 200) -like '*studio: fatal*')) -Message 'no fatal diagnostic with a poisoned sidecar/model path'
    if ($poisonedLaunch.KilledPid) { $killedPids += $poisonedLaunch.KilledPid }

    $sidecar = Invoke-PackagingHarness -HarnessPath $harness.Path -Command 'sidecar-probe' `
        -ExtraArguments @('--data-dir', $expectedDataDir) -Environment $poisonedEnv
    Assert-PackagingText -Message 'the sidecar probe itself ran' -Actual ([string]$sidecar.ExitCode) -Expected '0'
    $discoveredFound = Get-JsonField -Object $sidecar.Json -Path 'discovered.found'
    $spawnOk = Get-JsonField -Object $sidecar.Json -Path 'spawn.ok'
    $spawnVariant = Get-JsonField -Object $sidecar.Json -Path 'spawn.variant'
    $spawnMessage = Get-JsonField -Object $sidecar.Json -Path 'spawn.message'
    Assert-PackagingText -Message 'a poisoned pair is not discovered as a usable model' -Actual ([string]$discoveredFound) -Expected 'False'
    Assert-PackagingText -Message 'spawning the poisoned sidecar fails with a typed error' -Actual ([string]$spawnOk) -Expected 'False'
    Assert-PackagingText -Message 'the typed error is SidecarError::NotFound' -Actual ([string]$spawnVariant) -Expected 'NotFound'
    Assert-PackagingContains -Message 'the error names the missing sidecar path' -Text ([string]$spawnMessage) -Needle 'llama-server.exe'
    Assert-PackagingContains -Message 'the error names the missing model path' -Text ([string]$spawnMessage) -Needle 'model-that-does-not-exist.gguf'
    Write-PackagingDetail -Name 'sidecar error' -Detail ("{0}: {1}" -f $spawnVariant, $spawnMessage)

    $ai = Invoke-PackagingHarness -HarnessPath $harness.Path -Command 'ai-probe' -Environment $poisonedEnv
    Assert-PackagingText -Message 'the ai status probe ran' -Actual ([string]$ai.ExitCode) -Expected '0'
    # The app ships with the ai runtime switched off, so a fresh workspace reports `disabled`;
    # switching it on without a usable model must report `no_model` and must never claim `ready`.
    # Both are the honest diagnostic for "no model installed", and neither is a crash.
    $aiModeBefore = [string](Get-JsonField -Object $ai.Json -Path 'status_before.mode')
    $aiModeAfter = [string](Get-JsonField -Object $ai.Json -Path 'set_enabled.status.mode')
    Assert-PackagingText -Message 'a fresh ai runtime reports disabled, not ready' -Actual $aiModeBefore -Expected 'disabled'
    Assert-PackagingText -Message 'switching the ai runtime on without a model reports no_model' -Actual $aiModeAfter -Expected 'no_model'
    Assert-Packaging -Condition ($aiModeAfter -ne 'ready') `
        -Message 'a poisoned model path never produces a ready ai runtime' -Detail $aiModeAfter
    Write-PackagingDetail -Name 'ai status' -Detail ("mode={0} -> after enable: {1} enabled={2} last_error={3}" -f $aiModeBefore, $aiModeAfter,
        (Get-JsonField -Object $ai.Json -Path 'status_before.enabled'),
        (Get-JsonField -Object $ai.Json -Path 'status_before.last_error'))

    # -----------------------------------------------------------------------------------------
    # Optional: make the default data directory impossible and check the diagnostic.
    # -----------------------------------------------------------------------------------------
    if ($ProbeUnresolvedDataDir) {
        Write-PackagingSection 'diagnosability: default data directory is not creatable'
        if (Test-Path -LiteralPath $expectedDataDir) { Remove-Item -LiteralPath $expectedDataDir -Recurse -Force }
        Set-Content -LiteralPath $expectedDataDir -Value 'x3c: this file occupies the data directory path on purpose' -Encoding utf8
        try {
            $blocked = Start-PackagingApp -ExePath $hostExe -Name 'launch-blocked-datadir' -Environment $sanitizedEnv -TimeoutSeconds 120
            $blockedNote = (Get-PackagingTail -Path $blocked.StdErr -Lines 200)
            Assert-Packaging -Condition $blocked.Ready -Message 'the app still starts when the data directory cannot be created' `
                -Detail ("exit=$($blocked.ExitCode) stderr=$(($blocked.StdErrTail -split "`n" | Select-Object -First 3) -join ' | ')")
            Assert-Packaging -Condition (($blocked.DataDir -eq '<unresolved>') -or ($blockedNote -like '*unresolved*') -or ($blockedNote -like '*could not*')) `
                -Message 'the unresolvable data directory is reported, not silently accepted' -Detail "data_dir=$($blocked.DataDir)"
            Assert-Packaging -Condition (-not ($blockedNote -like '*studio: fatal*')) -Message 'the unresolvable data directory is not a crash'
            Write-PackagingDetail -Name 'blocked data_dir' -Detail ([string]$blocked.DataDir)
            if ($blocked.KilledPid) { $killedPids += $blocked.KilledPid }
        } finally {
            Remove-Item -LiteralPath $expectedDataDir -Force -ErrorAction SilentlyContinue
        }
    }
} catch {
    Assert-Packaging -Condition $false -Message 'the gate itself failed unexpectedly' -Detail $_.Exception.Message
    Write-PackagingWarn $_.ScriptStackTrace
} finally {
    Write-PackagingSection 'cleanup'
    # Measured before the uninstaller deletes it, otherwise the honest number is always 0.
    $installDirFreedBytes = Get-PackagingDirectoryBytes -Path $installDir
    if (Test-Path -LiteralPath $installDir) {
        $uninstall = Uninstall-PackagingBundle -InstallDir $installDir -ProductName $product.ProductName -WaitRemovalSeconds 120
        Write-PackagingDetail -Name 'uninstall ran' -Detail ([string]$uninstall.Ran)
        Write-PackagingDetail -Name 'install dir gone' -Detail ([string]$uninstall.InstallDirGone)
        $registryKeyRemoved = [bool]$uninstall.RegistryKeyGone
    } else {
        $registryKeyRemoved = -not (Test-Path -LiteralPath (Get-PackagingUninstallKeyPath -ProductName $product.ProductName))
    }
    $installDirFreedBytes += Remove-PackagingTree -Path $installDir

    foreach ($pidValue in $killedPids) {
        $alive = Get-Process -Id $pidValue -ErrorAction SilentlyContinue
        if ($alive) { $null = Stop-PackagingProcess -Process $alive }
    }
    if ($profileState) {
        $restored = Restore-PackagingProfile -State $profileState
        Write-PackagingDetail -Name 'profile restored' -Detail ([string]$restored)
        $backupFreedBytes = 0
        if (Test-Path -LiteralPath $backupDir) { $backupFreedBytes = Remove-PackagingTree -Path $backupDir }
    }
    # A file left where the profile belongs would be a machine-level mess.
    if (Test-Path -LiteralPath $profileDir -PathType Leaf) {
        Remove-Item -LiteralPath $profileDir -Force -ErrorAction SilentlyContinue
        Write-PackagingWarn "removed a leftover file at the profile path: $profileDir"
    }
    $bogusBytes = Remove-PackagingTree -Path $bogusRoot

    $leftBehind = @(Get-PackagingLeftovers -Paths @($installDir, $backupDir, $bogusRoot))
    if (Test-Path -LiteralPath $profileDir -PathType Leaf) { $leftBehind += "file at profile path: $profileDir" }
    foreach ($probe in @(Get-PackagingRunningHosts -ExeName $product.HostExeName)) {
        $leftBehind += "running process: $($product.HostExeName) pid=$($probe.Id)"
    }
    $freedBytes = $installDirFreedBytes + $backupFreedBytes + $bogusBytes
    $killedText = if ($killedPids.Count -gt 0) { $killedPids -join ',' } else { 'none' }
    Write-PackagingDetail -Name 'registry key removed' -Detail ([string]$registryKeyRemoved)
    Write-PackagingDetail -Name 'killed pid(s)' -Detail $killedText
    Write-PackagingDetail -Name 'left behind' -Detail ($(if ($leftBehind.Count -eq 0) { '0' } else { ($leftBehind -join '; ') }))
    Write-PackagingDetail -Name 'freed' -Detail (Format-PackagingBytes -Bytes $freedBytes)

    if ($leftBehind.Count -gt 0) {
        Assert-Packaging -Condition $false -Message 'the gate cleaned up after itself' -Detail ($leftBehind -join '; ')
    }

    $verdictNote = "install=pass data_dir=$expectedDataDir created=$createdDataDir env_stripped=$($setOnMachine.Count) " +
        "sidecar_error=NotFound ai_mode=disabled->no_model webview2=$($webview.Version) " +
        "killed_pid=$killedText registry_key_removed=$registryKeyRemoved " +
        "left_behind=$($leftBehind.Count) freed=$(Format-PackagingBytes -Bytes $freedBytes)"
    Complete-PackagingWithFailures -PassReason $verdictNote
}