#!/usr/bin/env pwsh
<#
.SYNOPSIS
    Proves that building the same sources twice produces byte-identical release
    artifacts, and names the one thing that had to be normalised to get there.

.DESCRIPTION
    Two artifacts are checked, in order, because they fail for different reasons.

    Leg 1 — the host executable. link.exe stamps the current clock into the COFF
    `TimeDateStamp`; that stamp is copied into all three `IMAGE_DEBUG_DIRECTORY`
    entries, and the CodeView `RSDS` GUID is a hash of content that includes it.
    Measured before the fix: two builds of identical sources differed in exactly
    20 bytes (4 single-byte copies of one timestamp + one 16-byte PDB GUID).
    `apps/studio/src-tauri/build.rs` now passes `/Brepro` for the MSVC target,
    which replaces the clock with a hash of the linker's own inputs. This leg
    requires the two executables to be byte-identical, and it requires the build
    log of each iteration to say `Compiling studio-host` — otherwise the check
    would pass on a cached artifact without ever relinking, which proves nothing.

    Leg 2 — the NSIS installer. makensis stores each bundled file's last-write
    time, and the installer is compressed as one solid LZMA stream, so a
    timestamp that lives near the front of that stream re-compresses everything
    after it: a 20-byte input difference became 1,151 bytes of installer
    difference before leg 1 was fixed. `SOURCE_DATE_EPOCH` is NOT honoured by the
    bundled NSIS 3.13 (measured: two runs with the same epoch still differ), so
    the gate normalises the input's mtime itself and re-runs makensis on the
    `.nsi` the Tauri bundler generated. This leg requires two such runs to be
    byte-identical.

    Leg 3 — the mechanism control. Leg 2 would also pass if makensis simply
    ignored timestamps, and then it would be asserting nothing. So the gate takes
    the *same bytes* with a *different* mtime and requires the installer to come
    out different. If that ever stops being true, the README's explanation of the
    residual gap is wrong and this gate says so.

    Known, deliberate limitation: the installer that `tauri build` writes by
    itself is still not reproducible, because the bundler hands makensis a
    freshly-linked executable whose mtime is "now" and there is no Tauri hook
    between linking and bundling. The release artifact is therefore the one this
    script emits with `-Emit`, not the bundler's own copy. That difference is
    printed, measured, and never silently ignored.

    Every run ends with a single `PACKAGING: PASS|FAIL|SKIPPED ...` line.

.PARAMETER Emit
    Write the normalised (reproducible) installer to this path. This is the
    release artifact; the copy under the bundle directory is not.

.PARAMETER Mutation
    `no-brepro` removes the `cargo:rustc-link-arg=/Brepro` line from build.rs for
    the duration of the run — the file is restored in a `finally` block even when
    the run fails. A correct gate must then go red (exit 1), which is what proves
    leg 1 can fail at all.

.PARAMETER SkipMechanism
    Skip leg 3. Only for a machine that cannot afford the extra makensis run;
    a run that skips it reports `mechanism=skipped` and does not claim it.

.EXAMPLE
    pwsh -NoProfile -File tests/packaging/reproducible-build.ps1

.EXAMPLE
    pwsh -NoProfile -File tests/packaging/reproducible-build.ps1 -Emit .tmp/release/setup.exe

.EXAMPLE
    pwsh -NoProfile -File tests/packaging/reproducible-build.ps1 -Mutation no-brepro
#>
param(
    [int]$TimeoutSeconds = 1800,
    [string]$TargetDir,
    [string]$Emit,
    [switch]$SkipMechanism,
    [ValidateSet('none', 'no-brepro')][string]$Mutation = 'none'
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
. (Join-Path $PSScriptRoot 'lib\evidence-common.ps1')

# The fixed instant every bundled file is stamped with. Chosen because it is a
# well-known reproducible-build epoch (2023-11-14T22:13:20Z), not because the
# value matters: any constant works as long as it never changes. It is UTC by
# construction so the result cannot drift with a daylight-saving switch.
$SourceEpochSeconds = 1700000000
$SourceEpoch = [datetime]::new(1970, 1, 1, 0, 0, 0, [DateTimeKind]::Utc).AddSeconds($SourceEpochSeconds)

$workDir = Join-Path $RepoRoot '.tmp\packaging'
$logDir = Initialize-PackagingContext -LogDir (Join-Path $workDir 'logs')
$tauriConf = Join-Path $RepoRoot 'apps\studio\src-tauri\tauri.conf.json'
$product = Get-PackagingProductInfo -TauriConf $tauriConf
$targetDir = Get-PackagingTargetDir -Override $TargetDir -RepoRoot $RepoRoot
$bundleDir = Join-Path $targetDir 'release\bundle\nsis'
$hostExe = Join-Path $targetDir ('release\' + $product.HostExeName)
$buildRs = Join-Path $RepoRoot 'apps\studio\src-tauri\build.rs'
$reproDir = Join-Path $workDir 'reproducible'
New-Item -ItemType Directory -Force -Path $reproDir | Out-Null

Write-PackagingSection 'context'
Write-PackagingDetail -Name 'repo' -Detail $RepoRoot
Write-PackagingDetail -Name 'product' -Detail "$($product.ProductName) $($product.Version)"
Write-PackagingDetail -Name 'host binary' -Detail $product.HostExeName
Write-PackagingDetail -Name 'cargo target dir' -Detail $targetDir
Write-PackagingDetail -Name 'normalised mtime' -Detail ("{0} (epoch {1})" -f $SourceEpoch.ToString('yyyy-MM-ddTHH:mm:ssZ'), $SourceEpochSeconds)
Write-PackagingDetail -Name 'mutation' -Detail $Mutation

# ---------------------------------------------------------------------------------------------
# makensis, resolved from the Tauri cache. Its absence is an environment answer (exit 3), not a
# failure: the Tauri bundler downloads NSIS on first use, which needs network access.
# ---------------------------------------------------------------------------------------------
Write-PackagingSection 'preconditions'

$nsisRoot = Join-Path $env:LOCALAPPDATA 'tauri\NSIS'
$makensis = $null
if (Test-Path -LiteralPath $nsisRoot -PathType Container) {
    $found = @(Get-ChildItem -LiteralPath $nsisRoot -Filter 'makensis.exe' -Recurse -File -ErrorAction SilentlyContinue)
    if ($found.Count -ge 1) { $makensis = $found[0].FullName }
}
if (-not $makensis) {
    Complete-PackagingSkipped -Reason "makensis was not found under $nsisRoot (the Tauri bundler downloads NSIS on first use, which needs network access)"
}
Write-PackagingDetail -Name 'makensis' -Detail $makensis

$studioDir = Join-Path $RepoRoot 'apps\studio'
$srcTauriDir = Join-Path $studioDir 'src-tauri'
if (-not (Test-Path -LiteralPath $hostExe -PathType Leaf) -and -not (Test-Path -LiteralPath (Join-Path $targetDir 'release'))) {
    Write-PackagingNote 'no release directory yet; the first build below is a cold one'
}

# ---------------------------------------------------------------------------------------------
# Mutation: strip /Brepro from build.rs. Restored in a finally block so a failed run never
# leaves the tree mutated.
# ---------------------------------------------------------------------------------------------
$breproLine = 'println!("cargo:rustc-link-arg=/Brepro");'
$buildRsOriginal = $null
$mutationApplied = $false

function Invoke-ReproducibleBuild {
    param([Parameter(Mandatory)][string]$Tag)
    # `cargo clean -p studio-host` is not sufficient on its own: it reports "Removed 0 files"
    # and leaves the artifact in place. The authoritative check is the build log, and the caller
    # asserts on it. Deleting the executable first makes a cached "success" impossible.
    if (Test-Path -LiteralPath $hostExe -PathType Leaf) {
        Remove-Item -LiteralPath $hostExe -Force
    }
    $result = Invoke-PackagingStep -Name $Tag -TimeoutSeconds $TimeoutSeconds -LogDir $logDir -Body @"
`$env:CARGO_TARGET_DIR = '$targetDir'
`$env:CARGO_TERM_COLOR = 'never'
pnpm --dir '$studioDir' exec tauri build --bundles nsis
exit `$LASTEXITCODE
"@
    return $result
}

function Get-InstallerFromBundle {
    return (Find-PackagingInstaller -BundleDir $bundleDir -ProductName $product.ProductName -Version $product.Version)
}

# Runs makensis on the bundler's own .nsi with the bundled file stamped at $StampUtc, and returns
# the produced installer's path inside the scratch directory.
function Invoke-NormalisedBundle {
    param(
        [Parameter(Mandatory)][string]$Tag,
        [Parameter(Mandatory)][datetime]$StampUtc
    )
    $nsi = $null
    if (Test-Path -LiteralPath (Join-Path $targetDir 'release\nsis') -PathType Container) {
        $candidates = @(Get-ChildItem -LiteralPath (Join-Path $targetDir 'release\nsis') -Filter 'installer.nsi' -Recurse -File -ErrorAction SilentlyContinue)
        if ($candidates.Count -ge 1) { $nsi = $candidates[0].FullName }
    }
    if (-not $nsi) { return $null }
    $nsiDir = Split-Path -Parent $nsi

    # The timestamp is the whole point: set it, keep the bytes, and let makensis read it.
    (Get-Item -LiteralPath $hostExe).LastWriteTimeUtc = $StampUtc

    $out = Join-Path $reproDir "$Tag-setup.exe"
    if (Test-Path -LiteralPath $out) { Remove-Item -LiteralPath $out -Force }
    Push-Location $nsiDir
    try {
        & $makensis /V1 'installer.nsi' | Out-Null
        $code = $LASTEXITCODE
        $produced = Join-Path $nsiDir 'nsis-output.exe'
        if ($code -ne 0 -or -not (Test-Path -LiteralPath $produced -PathType Leaf)) { return $null }
        Move-Item -LiteralPath $produced -Destination $out -Force
    }
    finally {
        Pop-Location
    }
    return $out
}

try {
    if ($Mutation -eq 'no-brepro') {
        Write-PackagingSection 'mutation (no-brepro)'
        if (-not (Test-Path -LiteralPath $buildRs -PathType Leaf)) {
            Complete-Packaging -Verdict 'FAIL' -Code $script:ExitUsage -Reason "build.rs not found: $buildRs"
        }
        $buildRsOriginal = Get-Content -LiteralPath $buildRs -Raw
        if ($buildRsOriginal -notlike "*$breproLine*") {
            Complete-Packaging -Verdict 'FAIL' -Code $script:ExitUsage -Reason 'build.rs does not contain the /Brepro line, so this mutation has nothing to remove'
        }
        $mutated = ($buildRsOriginal -split "`r?`n" | Where-Object { $_.Trim() -ne $breproLine }) -join "`n"
        Set-Content -LiteralPath $buildRs -Value $mutated -Encoding utf8 -NoNewline
        $mutationApplied = $true
        Write-PackagingNote 'removed cargo:rustc-link-arg=/Brepro — leg 1 must now go red'
    }

    # -----------------------------------------------------------------------------------------
    # Leg 1: the host executable must be byte-identical across two independent relinks.
    # -----------------------------------------------------------------------------------------
    Write-PackagingSection 'leg 1 — host executable'

    $binaryHashes = @()
    for ($i = 1; $i -le 2; $i++) {
        $build = Invoke-ReproducibleBuild -Tag "repro-build-$i"
        Write-PackagingNote "build $i elapsed: $($build.Seconds)s"
        if ($build.TimedOut) {
            Complete-Packaging -Verdict 'FAIL' -Code $script:ExitUnavailable -Reason "build $i timed out after budget ${TimeoutSeconds}s (see $($build.StdErr))"
        }
        if ($build.ExitCode -ne 0) {
            $tail = Get-PackagingTail -Path $build.StdErr -Lines 15
            if ($tail -ne '<no output>') { Write-Host $tail }
            Complete-Packaging -Verdict 'FAIL' -Code 4 -Reason "build $i failed with exit $($build.ExitCode) (log $($build.StdOut))"
        }
        if (-not (Test-Path -LiteralPath $hostExe -PathType Leaf)) {
            Complete-Packaging -Verdict 'FAIL' -Code 4 -Reason "build $i reported success but produced no $($product.HostExeName) at $hostExe"
        }

        # A cached build must never be able to satisfy this gate: require the log to show the
        # crate was actually recompiled. Cargo writes its progress to stderr and vite writes the
        # frontend build to stdout, so both streams are searched — reading only stdout finds
        # `dist/assets/index-*.js` and none of the Rust evidence.
        $logText = @(
            (Get-Content -LiteralPath $build.StdOut -Raw -ErrorAction SilentlyContinue)
            (Get-Content -LiteralPath $build.StdErr -Raw -ErrorAction SilentlyContinue)
        ) -join "`n"
        $recompiled = ($logText -match 'Compiling studio-host') -and ($logText -match 'Finished `release` profile')
        if (-not $recompiled) {
            Complete-Packaging -Verdict 'FAIL' -Code $script:ExitUsage `
                -Reason "build $i did not recompile studio-host, so comparing artifacts would prove nothing (log $($build.StdOut))"
        }
        $hash = Get-PackagingFileSha256 -Path $hostExe
        $size = (Get-Item -LiteralPath $hostExe).Length
        $binaryHashes += $hash
        Write-PackagingDetail -Name "build $i host" -Detail ("{0:N0} bytes, sha256 $hash" -f $size)
        Write-PackagingDetail -Name "build $i recompiled" -Detail 'yes (log line "Compiling studio-host")'
    }

    Assert-Packaging -Condition ($binaryHashes[0] -eq $binaryHashes[1]) `
        -Message 'two relinks of identical sources produced byte-identical host executables' `
        -Detail "first $($binaryHashes[0]), second $($binaryHashes[1])"

    # Record what the bundler itself wrote, without asserting on it. This is the measured size of
    # the gap the README describes, refreshed on every run instead of quoted from an old run.
    $bundlerInstaller = Get-InstallerFromBundle
    if ($bundlerInstaller) {
        Write-PackagingNote ("bundler's own installer (NOT reproducible by design, see README): {0:N0} bytes, sha256 {1}" -f `
            (Get-Item -LiteralPath $bundlerInstaller).Length, (Get-PackagingFileSha256 -Path $bundlerInstaller))
    }

    # -----------------------------------------------------------------------------------------
    # Leg 2: the normalised installer must be byte-identical across two runs.
    # -----------------------------------------------------------------------------------------
    Write-PackagingSection 'leg 2 — installer (normalised mtime)'

    $installerA = Invoke-NormalisedBundle -Tag 'repro-a' -StampUtc $SourceEpoch
    if (-not $installerA) {
        Complete-Packaging -Verdict 'FAIL' -Code $script:ExitUsage -Reason "makensis did not produce an installer from the bundle's own .nsi (looked under $targetDir\release\nsis)"
    }
    # Second run must be genuinely independent: move the first artifact out of reach first.
    $installerB = Invoke-NormalisedBundle -Tag 'repro-b' -StampUtc $SourceEpoch
    if (-not $installerB) {
        Complete-Packaging -Verdict 'FAIL' -Code $script:ExitUsage -Reason 'the second normalised makensis run did not produce an installer'
    }

    $installerHashA = Get-PackagingFileSha256 -Path $installerA
    $installerHashB = Get-PackagingFileSha256 -Path $installerB
    $installerSize = (Get-Item -LiteralPath $installerA).Length
    Write-PackagingDetail -Name 'run a installer' -Detail ("{0:N0} bytes, sha256 $installerHashA" -f $installerSize)
    Write-PackagingDetail -Name 'run b installer' -Detail ("{0:N0} bytes, sha256 $installerHashB" -f (Get-Item -LiteralPath $installerB).Length)

    Assert-Packaging -Condition ($installerHashA -eq $installerHashB) `
        -Message 'two normalised makensis runs produced byte-identical installers' `
        -Detail "first $installerHashA, second $installerHashB"

    # An installer that installed nothing would compare equal to another installer that installed
    # nothing. Require the artifact to be a real NSIS installer.
    $installerBytes = [System.IO.File]::ReadAllBytes($installerA)
    $isLarge = $installerSize -ge 1MB
    $hasStub = $false
    if ($installerBytes.Length -ge 2 -and $installerBytes[0] -eq 0x4D -and $installerBytes[1] -eq 0x5A) {
        $needle = [System.Text.Encoding]::ASCII.GetBytes('NullsoftInst')
        for ($i = 0; $i -le ($installerBytes.Length - $needle.Length); $i++) {
            if ($installerBytes[$i] -eq $needle[0]) {
                $hit = $true
                for ($j = 1; $j -lt $needle.Length; $j++) {
                    if ($installerBytes[$i + $j] -ne $needle[$j]) { $hit = $false; break }
                }
                if ($hit) { $hasStub = $true; break }
            }
        }
    }
    Assert-Packaging -Condition ($isLarge -and $hasStub) `
        -Message 'the reproducible artifact is a real NSIS installer (PE image, at least 1 MiB, NullsoftInst marker)' `
        -Detail ("{0:N0} bytes, MZ={1}, NullsoftInst={2}" -f $installerSize, ($installerBytes.Length -ge 2 -and $installerBytes[0] -eq 0x4D), $hasStub)

    # -----------------------------------------------------------------------------------------
    # Leg 3: the mechanism control. Same bytes, different mtime, required to differ.
    # -----------------------------------------------------------------------------------------
    $mechanismVerdict = 'skipped'
    if (-not $SkipMechanism) {
        Write-PackagingSection 'leg 3 — mechanism control (same bytes, different mtime)'
        $otherStamp = $SourceEpoch.AddHours(1)
        $installerC = Invoke-NormalisedBundle -Tag 'repro-c' -StampUtc $otherStamp
        if (-not $installerC) {
            Complete-Packaging -Verdict 'FAIL' -Code $script:ExitUsage -Reason 'the mechanism-control makensis run did not produce an installer'
        }
        $installerHashC = Get-PackagingFileSha256 -Path $installerC
        Write-PackagingDetail -Name 'other-stamp installer' -Detail ("{0:N0} bytes, sha256 $installerHashC" -f (Get-Item -LiteralPath $installerC).Length)
        $differs = Assert-Packaging -Condition ($installerHashC -ne $installerHashA) `
            -Message 'a different bundled-file mtime produces a different installer, so leg 2 is not vacuous' `
            -Detail "same-bytes copy hashes $installerHashA, one-hour-later copy hashes $installerHashC"
        if ($differs) { $mechanismVerdict = 'confirmed' }
    }
    else {
        Write-PackagingWarn 'leg 3 skipped (-SkipMechanism): this run does not claim the mtime mechanism was exercised'
    }
}
finally {
    if ($mutationApplied -and $null -ne $buildRsOriginal) {
        Set-Content -LiteralPath $buildRs -Value $buildRsOriginal -Encoding utf8 -NoNewline
        $restored = (Get-Content -LiteralPath $buildRs -Raw) -eq $buildRsOriginal
        Write-PackagingDetail -Name 'mutation restored' -Detail ("build.rs byte-identical: $restored")
        if (-not $restored) {
            Write-PackagingWarn "build.rs was NOT restored cleanly; inspect $buildRs before committing"
        }
    }
    # Leave the executable with a normal timestamp so a later `tauri build` does not silently
    # inherit the normalised one and look reproducible for the wrong reason.
    if (Test-Path -LiteralPath $hostExe -PathType Leaf) {
        (Get-Item -LiteralPath $hostExe).LastWriteTime = Get-Date
    }
}

Write-PackagingSection 'emit'
if ($Emit) {
    $emitPath = $Emit
    if (-not [System.IO.Path]::IsPathRooted($emitPath)) { $emitPath = Join-Path $RepoRoot $emitPath }
    $emitDir = Split-Path -Parent $emitPath
    if ($emitDir) { New-Item -ItemType Directory -Force -Path $emitDir | Out-Null }
    Copy-Item -LiteralPath $installerA -Destination $emitPath -Force
    Write-PackagingDetail -Name 'release artifact' -Detail ("{0} ({1:N0} bytes, sha256 {2})" -f $emitPath, (Get-Item -LiteralPath $emitPath).Length, (Get-PackagingFileSha256 -Path $emitPath))
}
else {
    Write-PackagingNote "no -Emit given; the reproducible installer remains at $installerA"
}

$reason = "host_sha256=$($binaryHashes[0]) installer_sha256=$installerHashA size=$installerSize mechanism=$mechanismVerdict mutation=$Mutation"
Complete-PackagingWithFailures -PassReason $reason