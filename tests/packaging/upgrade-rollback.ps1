#requires -Version 7.0
<#
.SYNOPSIS
    JOB-0013 slice C, CAP-116: an upgrade keeps a user's worlds; a save from a newer build is
    refused with a diagnosable code instead of being silently eaten.

.DESCRIPTION
    Leg 1 (upgrade).  Install vN silently, launch the installed app so it resolves its real data
    directory, create a world in that directory with `worldctl`, then install vN+1 *over* vN and
    launch the new build. The gate asserts the world is still listed (save index readable), still
    exports (committed snapshot readable), and that every byte the installer and the new build
    could have touched is either untouched or provably still present.

    Leg 2 (rollback).  A save written by a *future* schema version must be rejected with
    `SNAPSHOT_VERSION_UNSUPPORTED` and left on disk. The repository contains no older build, so
    this leg is SIMULATED exactly as the contract allows: the committed `.wcsnap` header's
    little-endian `schema_version` field is rewritten to 999, which is byte-for-byte what a newer
    build's save would present to this one. The gate says so in its output.

    Both legs drive real processes: the NSIS installer, the installed `studio-host.exe`, the
    repository's `worldctl`, and `packaging-harness.exe` (linked against `crates/app-api`,
    `crates/model-client`, `crates/world-store`). Nothing is mocked.

    Exit codes (JOB-0013 §7): 0 = every assertion held, 1 = an assertion failed, 2 = unusable
    arguments, 3 = this machine cannot answer the question (prints `SKIPPED: <reason>`).
    Every run ends with a single `PACKAGING: PASS|FAIL|SKIPPED ...` line.

.PARAMETER Mutation
    `upgrade-deletes-world` deliberately deletes the world directory after the upgrade install.
    A correct gate must then go red (exit 1) — that is JOB-0013 §8 mutation #4.

.EXAMPLE
    pwsh -NoProfile -File tests/packaging/upgrade-rollback.ps1

.EXAMPLE
    pwsh -NoProfile -File tests/packaging/upgrade-rollback.ps1 -SkipBuild -InstallerV1 .tmp\a.exe -InstallerV2 .tmp\b.exe
#>
param(
    [string]$InstallerV1,
    [string]$InstallerV2,
    [string]$VersionV1,
    [string]$VersionV2,
    [switch]$SkipBuild,
    [int]$TimeoutSeconds = 1800,
    [string]$TargetDir,
    [string]$HarnessPath,
    [string]$WorldctlPath,
    [ValidateSet('none', 'upgrade-deletes-world')][string]$Mutation = 'none'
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
$installDir = Join-Path $RepoRoot '.tmp\packaging-install-upgrade'
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$backupDir = Join-Path $workDir "appdata-backup-$stamp"

function Get-NextVersion {
    param([Parameter(Mandatory)][string]$Version)
    $match = [regex]::Match($Version, '^(?<major>\d+)\.(?<minor>\d+)\.(?<patch>\d+)')
    if (-not $match.Success) { throw "cannot derive an upgrade version from '$Version'" }
    return ('{0}.{1}.{2}' -f $match.Groups['major'].Value, $match.Groups['minor'].Value, ([int]$match.Groups['patch'].Value + 1))
}

function ConvertTo-ComparablePath {
    param([AllowNull()][string]$Path)
    if (-not $Path) { return '' }
    return $Path.TrimEnd('\', '/').ToLowerInvariant()
}

if (-not $VersionV1) { $VersionV1 = $product.Version }
if (-not $VersionV2) { $VersionV2 = Get-NextVersion -Version $VersionV1 }

Write-PackagingSection 'context'
Write-PackagingDetail -Name 'repo' -Detail $RepoRoot
Write-PackagingDetail -Name 'product' -Detail "$($product.ProductName) (identifier $($product.Identifier))"
Write-PackagingDetail -Name 'host binary' -Detail $product.HostExeName
Write-PackagingDetail -Name 'cargo target dir' -Detail $targetDir
Write-PackagingDetail -Name 'upgrade leg' -Detail "$VersionV1 -> $VersionV2 (the version delta is declared, not a different source tree; see README)"
Write-PackagingDetail -Name 'mutation' -Detail $Mutation
$environmentSnapshot = Get-PackagingEnvironmentSnapshot
$setOnMachine = @()
foreach ($name in (Get-PackagingWorldCreationEnvironment)) {
    $value = $environmentSnapshot.$name
    if ($null -ne $value) { $setOnMachine += "$name=$value" }
}
if ($setOnMachine.Count -gt 0) {
    Write-PackagingWarn ("WORLDCREATION_* variables present on this machine (stripped for the children): " + ($setOnMachine -join '; '))
} else {
    Write-PackagingNote 'no WORLDCREATION_* variables are set (children would inherit none anyway)'
}

# ---------------------------------------------------------------------------------------------
# Preconditions: an installer for each version, plus the two evidence binaries.
# ---------------------------------------------------------------------------------------------
Write-PackagingSection 'preconditions'

$webview = Test-PackagingWebView2
if (-not $webview.Present) {
    Complete-PackagingSkipped -Reason 'the WebView2 runtime is not installed, so the installed GUI cannot start on this machine'
}
Write-PackagingDetail -Name 'WebView2' -Detail $webview.Version

$resolvedInstallers = @{}
foreach ($leg in @(
    @{ Key = 'v1'; Version = $VersionV1; Given = $InstallerV1; Label = $VersionV1 },
    @{ Key = 'v2'; Version = $VersionV2; Given = $InstallerV2; Label = $VersionV2 }
)) {
    $installer = $leg.Given
    if (-not $installer) { $installer = Find-PackagingInstaller -BundleDir $bundleDir -ProductName $product.ProductName -Version $leg.Version }
    if (-not $installer -and -not $SkipBuild) {
        Write-PackagingNote "building the $($leg.Version) NSIS bundle (this is the only way to get a second version on this machine)"
        $build = Invoke-PackagingBundleBuild -RepoRoot $RepoRoot -TargetDir $targetDir -Version $leg.Version `
            -TimeoutSeconds $TimeoutSeconds -LogDir $logDir
        if ($build.TimedOut) {
            Complete-PackagingSkipped -Reason "the $($leg.Version) NSIS build timed out after $($build.Seconds) s (see $($build.StdErr))"
        }
        if ($build.ExitCode -ne 0) {
            Complete-PackagingSkipped -Reason "cannot build the $($leg.Version) NSIS bundle (exit $($build.ExitCode); tail: $(Get-PackagingTail -Path $build.StdErr -Lines 12))"
        }
        $installer = Find-PackagingInstaller -BundleDir $bundleDir -ProductName $product.ProductName -Version $leg.Version
    }
    if (-not $installer) {
        Complete-Packaging -Verdict 'FAIL' -Code $script:ExitUsage `
            -Reason "no $($leg.Version) installer under $bundleDir (and -SkipBuild was given, so it will not be built)"
    }
    $installerItem = Get-Item -LiteralPath $installer
    $resolvedInstallers[$leg.Key] = $installerItem.FullName
    Write-PackagingDetail -Name "installer $($leg.Version)" -Detail ("{0} ({1:N1} MiB, sha256 {2})" -f $installerItem.FullName, ($installerItem.Length / 1MB), (Get-PackagingFileSha256 -Path $installerItem.FullName))
}

$harness = Resolve-PackagingHarness -Override $HarnessPath -RepoRoot $RepoRoot -SkipBuild:$SkipBuild -TimeoutSeconds $TimeoutSeconds
if (-not $harness.Path) {
    Complete-PackagingSkipped -Reason "the evidence harness is unavailable: $($harness.Reason)"
}
Write-PackagingDetail -Name 'harness' -Detail $harness.Path

$worldctl = Resolve-PackagingWorldctl -Override $WorldctlPath -RepoRoot $RepoRoot -SkipBuild:$SkipBuild -TimeoutSeconds $TimeoutSeconds
if (-not $worldctl.Path) {
    Complete-PackagingSkipped -Reason "worldctl is unavailable: $($worldctl.Reason)"
}
Write-PackagingDetail -Name 'worldctl' -Detail $worldctl.Path

# ---------------------------------------------------------------------------------------------
# The data directory the *installed application* resolves by default. The gate uses the real one
# (backed up and restored) because "the user's data" is only meaningful where the app looks.
# ---------------------------------------------------------------------------------------------
$appDataRoot = [Environment]::GetFolderPath('ApplicationData')
if (-not $appDataRoot) { $appDataRoot = $env:APPDATA }
$profileDir = Join-Path $appDataRoot $product.Identifier
$expectedDataDir = $profileDir
Write-PackagingDetail -Name 'data dir' -Detail $profileDir
if ($env:APPDATA -and (ConvertTo-ComparablePath $env:APPDATA) -ne (ConvertTo-ComparablePath $appDataRoot)) {
    Write-PackagingWarn "`$env:APPDATA ($env:APPDATA) differs from the known folder ($appDataRoot); the app follows the known folder"
}

$hostExe = Join-Path $installDir $product.HostExeName
$sanitizedEnv = Get-PackagingSanitizedEnvironment

$installed = $false
$profileState = $null
$world = $null
$mutationApplied = $false
$registryKeyRemoved = $false
$installDirFreedBytes = 0
$backupFreedBytes = 0
$originalSnapshotBytes = @{}
$patchedSnapshotPaths = @()
$snapshotSchemaVersion = $null

try {
    Write-PackagingSection 'suspend the existing profile'
    $profileState = Suspend-PackagingProfile -ProfileDir $profileDir -BackupDir $backupDir
    Write-PackagingDetail -Name 'profile moved aside' -Detail "$($profileState.Existed) -> $backupDir"
    if (Test-Path -LiteralPath $profileDir) { throw "the profile directory still exists after being moved aside: $profileDir" }

    # -----------------------------------------------------------------------------------------
    # Install vN
    # -----------------------------------------------------------------------------------------
    Write-PackagingSection "install $VersionV1"
    $install = Install-PackagingBundle -Installer $resolvedInstallers['v1'] -InstallDir $installDir -TimeoutSeconds 600
    $installed = $true
    Assert-Packaging -Condition (-not $install.TimedOut) -Message "the $VersionV1 installer finished" -Detail "stdout $(Get-PackagingTail -Path $install.StdOut -Lines 5)"
    Assert-PackagingText -Message "the $VersionV1 installer exit code" -Actual ([string]$install.ExitCode) -Expected '0'
    Assert-Packaging -Condition (Test-Path -LiteralPath $hostExe) -Message "$($product.HostExeName) is installed" -Detail $hostExe
    Assert-Packaging -Condition (Test-Path -LiteralPath (Join-Path $installDir 'uninstall.exe')) -Message 'uninstall.exe is installed'
    $displayVersionV1 = Get-PackagingDisplayVersion -ProductName $product.ProductName
    Assert-PackagingText -Message 'the registered display version (v1)' -Actual $displayVersionV1 -Expected $VersionV1

    # -----------------------------------------------------------------------------------------
    # Launch vN: it must resolve the default data directory by itself.
    # -----------------------------------------------------------------------------------------
    Write-PackagingSection "launch the installed $VersionV1 build"
    $launchV1 = Start-PackagingApp -ExePath $hostExe -Name "launch-$VersionV1" -Environment $sanitizedEnv -TimeoutSeconds 120
    Assert-Packaging -Condition $launchV1.Ready -Message 'the v1 build reports studio: ready' `
        -Detail ("exit=$($launchV1.ExitCode) stderr=$(($launchV1.StdErrTail -split "`n" | Select-Object -First 3) -join ' | ')")
    Assert-PackagingText -Message 'the v1 build resolves the default data directory' `
        -Actual (ConvertTo-ComparablePath $launchV1.DataDir) -Expected (ConvertTo-ComparablePath $expectedDataDir)
    Assert-Packaging -Condition (-not ($launchV1.StdErr -and (Get-PackagingTail -Path $launchV1.StdErr -Lines 200) -like '*studio: fatal*')) -Message 'the v1 build did not print a fatal diagnostic'

    # -----------------------------------------------------------------------------------------
    # A world the user "already had" before the upgrade.
    # -----------------------------------------------------------------------------------------
    Write-PackagingSection 'create a world in the real data directory'
    $world = New-PackagingWorld -WorldctlPath $worldctl.Path -DataDir $expectedDataDir -Seed 424242 -Archetype 'realistic_earth' -WorldName 'X3C Upgrade World'
    Write-PackagingDetail -Name 'world id' -Detail $world.WorldId
    Write-PackagingDetail -Name 'world dir' -Detail $world.WorldDir
    $indexPath = Join-Path $world.WorldDir 'world.sqlite'
    Assert-Packaging -Condition (Test-Path -LiteralPath $indexPath) -Message 'the world has a save index' -Detail $indexPath
    $snapshotFiles = Get-PackagingSnapshotFiles -WorldDir $world.WorldDir
    Assert-Packaging -Condition ($snapshotFiles.Count -ge 1) -Message 'the world has at least one committed snapshot' -Detail "$($snapshotFiles.Count) file(s)"
    $worldInfo = Invoke-Worldctl -WorldctlPath $worldctl.Path -Arguments @('info', '--world-dir', $world.WorldDir)
    Assert-PackagingText -Message 'worldctl reads the world before the upgrade' -Actual ([string]$worldInfo.ExitCode) -Expected '0'

    $worldsRoot = Join-Path $expectedDataDir 'worlds'
    $fingerprintBefore = Get-PackagingTreeFingerprint -Path $worldsRoot
    $listedBefore = Invoke-PackagingHarness -HarnessPath $harness.Path -Command 'list-worlds' `
        -ExtraArguments @('--data-dir', $expectedDataDir, '--correlation-id', 'x3c-upgrade-before')
    Assert-PackagingText -Message 'the pre-upgrade catalog lists the world' -Actual ([string]$listedBefore.ExitCode) -Expected '0'
    Assert-PackagingText -Message 'the pre-upgrade catalog reports ok' -Actual ([string](Get-JsonField -Object $listedBefore.Json -Path 'ok')) -Expected 'True'
    Assert-Packaging -Condition ([int](Get-JsonField -Object $listedBefore.Json -Path 'count') -ge 1) -Message 'the pre-upgrade catalog count' -Detail "count=$(Get-JsonField -Object $listedBefore.Json -Path 'count')"

    # -----------------------------------------------------------------------------------------
    # Upgrade in place. An installer must not touch the user's data directory at all.
    # -----------------------------------------------------------------------------------------
    Write-PackagingSection "install $VersionV2 over $VersionV1"
    $leftoverHosts = @(Get-PackagingRunningHosts -ExeName $product.HostExeName)
    Assert-Packaging -Condition ($leftoverHosts.Count -eq 0) -Message 'no instance of the app is running while the upgrade installs' `
        -Detail (($leftoverHosts | ForEach-Object { "pid=$($_.Id)" }) -join ',')
    $upgrade = Install-PackagingBundle -Installer $resolvedInstallers['v2'] -InstallDir $installDir -TimeoutSeconds 600
    Assert-Packaging -Condition (-not $upgrade.TimedOut) -Message "the $VersionV2 installer finished"
    Assert-PackagingText -Message "the $VersionV2 installer exit code" -Actual ([string]$upgrade.ExitCode) -Expected '0'
    $displayVersionV2 = Get-PackagingDisplayVersion -ProductName $product.ProductName
    Assert-PackagingText -Message 'the registered display version after the upgrade' -Actual $displayVersionV2 -Expected $VersionV2
    Assert-Packaging -Condition (Test-Path -LiteralPath $hostExe) -Message "$($product.HostExeName) is present after the upgrade" -Detail $hostExe
    $fingerprintAfterInstall = Get-PackagingTreeFingerprint -Path $worldsRoot
    $installFindings = @(Compare-PackagingFingerprint -Before $fingerprintBefore -After $fingerprintAfterInstall)
    Assert-Packaging -Condition ($installFindings.Count -eq 0) -Message 'the installer left the user data directory untouched' -Detail ($installFindings -join '; ')

    if ($Mutation -eq 'upgrade-deletes-world') {
        Write-PackagingWarn "mutation '$Mutation': deleting the world directory to prove the gate detects it"
        Remove-Item -LiteralPath $world.WorldDir -Recurse -Force
        $mutationApplied = $true
    }

    # -----------------------------------------------------------------------------------------
    # The upgraded build must still see the world.
    # -----------------------------------------------------------------------------------------
    Write-PackagingSection "launch the upgraded $VersionV2 build"
    $launchV2 = Start-PackagingApp -ExePath $hostExe -Name "launch-$VersionV2" -Environment $sanitizedEnv -TimeoutSeconds 120
    Assert-Packaging -Condition $launchV2.Ready -Message 'the upgraded build reports studio: ready' `
        -Detail ("exit=$($launchV2.ExitCode) stderr=$(($launchV2.StdErrTail -split "`n" | Select-Object -First 3) -join ' | ')")
    Assert-PackagingText -Message 'the upgraded build resolves the same data directory' `
        -Actual (ConvertTo-ComparablePath $launchV2.DataDir) -Expected (ConvertTo-ComparablePath $expectedDataDir)
    Write-PackagingDetail -Name 'ready line' -Detail $launchV2.ReadyLine

    $fingerprintAfterLaunch = Get-PackagingTreeFingerprint -Path $worldsRoot
    # Opening the catalog may legitimately touch a SQLite index, so only content drift of the
    # snapshots and the world manifest is treated as corruption here; a *deletion* is never ignored.
    $launchFindings = @(Compare-PackagingFingerprint -Before $fingerprintBefore -After $fingerprintAfterLaunch `
        -IgnorePattern '(?i)(-(wal|shm)$|world\.sqlite$)')
    Assert-Packaging -Condition ($launchFindings.Count -eq 0) -Message 'the upgraded build did not delete or rewrite the world bytes' -Detail ($launchFindings -join '; ')

    $listedAfter = Invoke-PackagingHarness -HarnessPath $harness.Path -Command 'list-worlds' `
        -ExtraArguments @('--data-dir', $expectedDataDir, '--correlation-id', 'x3c-upgrade-after')
    Assert-PackagingText -Message 'the save index is readable after the upgrade' -Actual ([string]$listedAfter.ExitCode) -Expected '0'
    Assert-PackagingText -Message 'the post-upgrade catalog reports ok' -Actual ([string](Get-JsonField -Object $listedAfter.Json -Path 'ok')) -Expected 'True'
    $listedIds = @()
    foreach ($entry in @(Get-JsonField -Object $listedAfter.Json -Path 'worlds')) {
        $id = Get-JsonField -Object $entry -Path 'world_id'
        if ($id) { $listedIds += ([string]$id).ToLowerInvariant() }
    }
    Assert-Packaging -Condition ($listedIds -contains $world.WorldId) -Message 'the upgraded catalog still lists the world' -Detail "ids=$($listedIds -join ',')"

    $exportDest = Join-Path $workDir ("export-after-upgrade-$stamp")
    if (Test-Path -LiteralPath $exportDest) { Remove-Item -LiteralPath $exportDest -Recurse -Force }
    $exportAfter = Invoke-PackagingHarness -HarnessPath $harness.Path -Command 'export-world' `
        -ExtraArguments @('--data-dir', $expectedDataDir, '--world-id', $world.WorldId, '--dest', $exportDest, '--app-version', $VersionV2)
    Assert-PackagingText -Message 'the committed snapshot still decodes after the upgrade' -Actual ([string]$exportAfter.ExitCode) -Expected '0'
    Assert-Packaging -Condition (Test-Path -LiteralPath $exportDest) -Message 'the export produced a file' -Detail $exportDest

    $snapshotInfo = Invoke-PackagingHarness -HarnessPath $harness.Path -Command 'snapshot-info' `
        -ExtraArguments @('--path', $snapshotFiles[0].FullName)
    Assert-PackagingText -Message 'the snapshot header is readable' -Actual ([string]$snapshotInfo.ExitCode) -Expected '0'
    $snapshotSchemaVersion = [int](Get-JsonField -Object $snapshotInfo.Json -Path 'schema_version')
    $supportedSchemas = @(Get-JsonField -Object $snapshotInfo.Json -Path 'supported_schema_versions')
    Assert-Packaging -Condition ($supportedSchemas -contains $snapshotSchemaVersion) `
        -Message 'the committed save uses a schema version this build supports' -Detail "schema_version=$snapshotSchemaVersion supported=$($supportedSchemas -join ',')"

    # -----------------------------------------------------------------------------------------
    # Rollback leg (SIMULATED — there is no older build in this repository).
    # -----------------------------------------------------------------------------------------
    Write-PackagingSection 'rollback: a save from a newer schema version'
    Write-PackagingWarn 'SIMULATED: the "newer" save is this build''s own snapshot with schema_version rewritten to 999 (no older binary exists to produce one)'
    # Re-read the snapshots from disk instead of reusing the pre-upgrade list: under
    # `-Mutation upgrade-deletes-world` the world is deliberately gone by now, and a missing file
    # must be one more reported assertion, not an unhandled exception that hides the rest.
    $patchedSnapshotPaths = @()
    # No @(...) here: Get-PackagingSnapshotFiles returns its array with a leading comma (so an
    # empty result stays an empty array), and wrapping it again would nest it.
    $snapshotFilesNow = Get-PackagingSnapshotFiles -WorldDir $world.WorldDir
    foreach ($file in $snapshotFilesNow) { $patchedSnapshotPaths += $file.FullName }
    Assert-Packaging -Condition ($patchedSnapshotPaths.Count -ge 1) `
        -Message 'the snapshots to patch are still on disk' -Detail "$($patchedSnapshotPaths.Count) file(s) under $($world.WorldDir)"
    foreach ($path in $patchedSnapshotPaths) {
        $originalSnapshotBytes[$path] = [System.IO.File]::ReadAllBytes($path)
        Set-PackagingSnapshotSchemaVersion -Path $path -SchemaVersion 999
        Assert-PackagingText -Message ("the patched header of {0}" -f (Split-Path -Leaf $path)) `
            -Actual ([string](Get-PackagingSnapshotSchemaVersion -Path $path)) -Expected '999'
    }

    # Payload bytes must be untouched: only the 4 schema bytes may differ.
    $payloadIntact = ($patchedSnapshotPaths.Count -ge 1)
    foreach ($path in $patchedSnapshotPaths) {
        $original = $originalSnapshotBytes[$path]
        $current = [System.IO.File]::ReadAllBytes($path)
        if ($original.Length -ne $current.Length) { $payloadIntact = $false; continue }
        for ($i = 0; $i -lt $original.Length; $i++) {
            if ($i -ge 11 -and $i -le 14) { continue }
            if ($original[$i] -ne $current[$i]) { $payloadIntact = $false; break }
        }
    }
    Assert-Packaging -Condition $payloadIntact -Message 'the simulation changed nothing but the 4 schema_version bytes'

    $rejectedExport = Invoke-PackagingHarness -HarnessPath $harness.Path -Command 'export-world' `
        -ExtraArguments @('--data-dir', $expectedDataDir, '--world-id', $world.WorldId, '--dest', (Join-Path $workDir "export-rollback-$stamp"), '--app-version', $VersionV2)
    Assert-PackagingText -Message 'reading a newer save fails instead of succeeding' -Actual ([string]$rejectedExport.ExitCode) -Expected '1'
    Assert-PackagingText -Message 'the failure carries SNAPSHOT_VERSION_UNSUPPORTED' `
        -Actual ([string](Get-JsonField -Object $rejectedExport.Json -Path 'code')) -Expected 'SNAPSHOT_VERSION_UNSUPPORTED'
    Assert-PackagingContains -Message 'the failure names the unsupported version' -Text ([string](Get-JsonField -Object $rejectedExport.Json -Path 'message')) -Needle '999'
    Write-PackagingDetail -Name 'reported error' -Detail ("{0}: {1}" -f (Get-JsonField -Object $rejectedExport.Json -Path 'code'), (Get-JsonField -Object $rejectedExport.Json -Path 'message'))

    # A second, independent reader: worldctl goes through world-store's own schema check, so the
    # refusal is not an artefact of one code path. world-store words it as
    # "snapshot schema 999 is not supported"; app-api words the same condition with the frozen
    # wire code above. The gate asserts the version number and the refusal, not the prose.
    $worldctlRollback = Invoke-Worldctl -WorldctlPath $worldctl.Path -Arguments @('info', '--world-dir', $world.WorldDir)
    Assert-PackagingText -Message 'worldctl refuses the newer save' -Actual ([string]$worldctlRollback.ExitCode) -Expected '1'
    Assert-PackagingContains -Message 'worldctl names the offending version' -Text $worldctlRollback.StdErrText -Needle '999'
    Assert-Packaging -Condition ($worldctlRollback.StdErrText -match '(?i)(unsupported|not supported)') `
        -Message 'worldctl says the save is unsupported' -Detail (($worldctlRollback.StdErrText -split "`n" | Select-Object -First 2) -join ' | ')
    Write-PackagingDetail -Name 'worldctl stderr' -Detail (($worldctlRollback.StdErrText -split "`n" | Select-Object -First 3) -join ' | ')

    # The refusal must not be a crash, and must not delete the data it refused to read.
    $launchRollback = Start-PackagingApp -ExePath $hostExe -Name 'launch-rollback' -Environment $sanitizedEnv -TimeoutSeconds 120
    Assert-Packaging -Condition $launchRollback.Ready -Message 'the app still starts with an unsupported save present (no crash)'
    Assert-Packaging -Condition (-not ((Get-PackagingTail -Path $launchRollback.StdErr -Lines 200) -like '*studio: fatal*')) -Message 'no fatal diagnostic while an unsupported save is present'

    $fingerprintAfterRefusal = Get-PackagingTreeFingerprint -Path $worldsRoot
    $refusalFindings = @(Compare-PackagingFingerprint -Before $fingerprintBefore -After $fingerprintAfterRefusal `
        -IgnorePattern '(?i)(-(wal|shm)$|world\.sqlite$)')
    $unexpectedFindings = @()
    foreach ($finding in $refusalFindings) {
        $mentionsSnapshot = $false
        foreach ($path in $patchedSnapshotPaths) {
            if ($finding -like "*$(Split-Path -Leaf $path)*") { $mentionsSnapshot = $true }
        }
        if (-not $mentionsSnapshot) { $unexpectedFindings += $finding }
    }
    Assert-Packaging -Condition ($unexpectedFindings.Count -eq 0) -Message 'refusing the newer save deleted nothing else' -Detail ($unexpectedFindings -join '; ')
    foreach ($path in $patchedSnapshotPaths) {
        Assert-Packaging -Condition (Test-Path -LiteralPath $path) -Message ("the refused snapshot is still on disk: {0}" -f (Split-Path -Leaf $path))
    }

    # -----------------------------------------------------------------------------------------
    # Restoring the header proves the refusal was caused by the version field and nothing else.
    # -----------------------------------------------------------------------------------------
    Write-PackagingSection 'restore the snapshot header'
    foreach ($path in $patchedSnapshotPaths) {
        [System.IO.File]::WriteAllBytes($path, $originalSnapshotBytes[$path])
        Assert-PackagingText -Message ("the restored header of {0}" -f (Split-Path -Leaf $path)) `
            -Actual ([string](Get-PackagingSnapshotSchemaVersion -Path $path)) -Expected ([string]$snapshotSchemaVersion)
    }
    $exportRestored = Invoke-PackagingHarness -HarnessPath $harness.Path -Command 'export-world' `
        -ExtraArguments @('--data-dir', $expectedDataDir, '--world-id', $world.WorldId, '--dest', (Join-Path $workDir "export-restored-$stamp"), '--app-version', $VersionV2)
    Assert-PackagingText -Message 'the same save decodes again once the header is restored' -Actual ([string]$exportRestored.ExitCode) -Expected '0'
    $fingerprintRestored = Get-PackagingTreeFingerprint -Path $worldsRoot
    # Same rule as the launch comparison: opening the index may touch the SQLite file, but a
    # deletion is checked before the pattern and can never be ignored.
    $restoredFindings = @(Compare-PackagingFingerprint -Before $fingerprintBefore -After $fingerprintRestored `
        -IgnorePattern '(?i)(-(wal|shm)$|world\.sqlite$)')
    Assert-Packaging -Condition ($restoredFindings.Count -eq 0) -Message 'the world is byte-identical to how the user left it' -Detail ($restoredFindings -join '; ')
} catch {
    Assert-Packaging -Condition $false -Message 'the gate itself failed unexpectedly' -Detail $_.Exception.Message
    Write-PackagingWarn $_.ScriptStackTrace
} finally {
    # -----------------------------------------------------------------------------------------
    # Cleanup: uninstall, restore the user's profile, remove every tree this gate created.
    # -----------------------------------------------------------------------------------------
    Write-PackagingSection 'cleanup'
    $killedPids = @($script:PackagingKilledPids)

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

    # The exported copies are evidence while the gate runs; they are not deliverables.
    $exportFreedBytes = 0
    foreach ($exported in @(Get-ChildItem -LiteralPath $workDir -Directory -Filter "export-*-$stamp" -ErrorAction SilentlyContinue)) {
        $exportFreedBytes += Remove-PackagingTree -Path $exported.FullName
    }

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

    $leftBehind = @(Get-PackagingLeftovers -Paths @($installDir, $backupDir))
    foreach ($probe in @(Get-PackagingRunningHosts -ExeName $product.HostExeName)) {
        $leftBehind += "running process: $($product.HostExeName) pid=$($probe.Id)"
    }
    $freedBytes = $installDirFreedBytes + $backupFreedBytes + $exportFreedBytes
    $killedText = if ($killedPids.Count -gt 0) { $killedPids -join ',' } else { 'none' }
    Write-PackagingDetail -Name 'registry key removed' -Detail ([string]$registryKeyRemoved)
    Write-PackagingDetail -Name 'killed pid(s)' -Detail $killedText
    Write-PackagingDetail -Name 'left behind' -Detail ($(if ($leftBehind.Count -eq 0) { '0' } else { ($leftBehind -join '; ') }))
    Write-PackagingDetail -Name 'freed' -Detail (Format-PackagingBytes -Bytes $freedBytes)

    if ($leftBehind.Count -gt 0) {
        Assert-Packaging -Condition $false -Message 'the gate cleaned up after itself' -Detail ($leftBehind -join '; ')
    }

    $verdictNote = "upgrade=$VersionV1->$VersionV2 world=$(if ($world) { $world.WorldId } else { 'none' }) " +
        "schema_version=$(if ($null -ne $snapshotSchemaVersion) { $snapshotSchemaVersion } else { 'unknown' }) " +
        "rollback=SNAPSHOT_VERSION_UNSUPPORTED rollback_simulated=yes mutation=$Mutation " +
        "killed_pid=$killedText registry_key_removed=$registryKeyRemoved " +
        "left_behind=$($leftBehind.Count) freed=$(Format-PackagingBytes -Bytes $freedBytes)"
    if ($mutationApplied) { $verdictNote += ' mutation_applied=yes' }
    Complete-PackagingWithFailures -PassReason $verdictNote
}