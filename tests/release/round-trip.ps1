<#
.SYNOPSIS
    Round-trip proof for the JOB-0013 §4.1 world export artifact.

.DESCRIPTION
    Creates a small world, exports it to `<name>.wcexport/`, deletes the original
    world, imports the artifact back, and asserts that the restored world has the
    same `state_hash` as the world that was exported.

    The Rust side does the round trip in *two separate processes*
    (`crates/app-api/tests/export_round_trip.rs`, tests `staged_proof_export_phase`
    and `staged_proof_import_phase`): the first process builds the world and exports
    it, this script then deletes the original world directory itself, and a second
    process imports the artifact into the emptied data directory. The restored world
    is therefore rebuilt from the artifact bytes alone, by a process that never held
    the exported world in memory. Between the two phases this script re-verifies the
    artifact *from its bytes*, without trusting either report:

      * manifest.json, world.json and world.wcsnap exist;
      * files[] covers every file except manifest.json, and no other file;
      * every declared sha256 and byte count matches the file on disk;
      * world.wcsnap's 55-byte header payload_hash/payload_len agree with the
        manifest's snapshot block, and the file length is header + payload_len;
      * exported_at_tick is a decimal world tick, never a wall clock;
      * content_hash recomputes from files[] under the documented rule;
      * the export and import reports name the same state_hash, the same world id,
        and json_mismatch = false.

.PARAMETER Keep
    Keep the scratch directory (artifact and reports) and print its path.

.PARAMETER WorkDir
    Use this directory instead of a fresh temporary one.

.EXIT CODES
    0  the round trip and every independent check passed
    1  an assertion failed (the printed FAIL: line names it)
    2  usage error (a bad parameter)
    3  environment unavailable (no cargo, or the test binary cannot be built)
#>
param(
    [switch]$Keep,
    [string]$WorkDir
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Fail([string]$Message) {
    Write-Host "FAIL: $Message"
    exit 1
}

function Usage([string]$Message) {
    Write-Host "USAGE: $Message"
    exit 2
}

function Unavailable([string]$Message) {
    Write-Host "UNAVAILABLE: $Message"
    exit 3
}

function Assert-True([bool]$Condition, [string]$Message) {
    if (-not $Condition) { Fail $Message }
}

# Exit 2 is reserved for a bad invocation, so a caller that mis-wires the gate cannot
# mistake it for a passing run or for a missing toolchain.
if (@($args).Count -ne 0) {
    Usage "unexpected argument(s): $(@($args) -join ' ')"
}
if ($PSBoundParameters.ContainsKey('WorkDir') -and
    -not (Test-Path -LiteralPath $WorkDir -PathType Container)) {
    Usage "-WorkDir '$WorkDir' is not an existing directory"
}

function Read-UInt16LE([byte[]]$Bytes, [int]$Offset) {
    return [uint16]([int]$Bytes[$Offset] -bor ([int]$Bytes[$Offset + 1] -shl 8))
}

function Read-UInt32LE([byte[]]$Bytes, [int]$Offset) {
    return [uint32]([int64]$Bytes[$Offset] -bor ([int64]$Bytes[$Offset + 1] -shl 8) -bor
        ([int64]$Bytes[$Offset + 2] -shl 16) -bor ([int64]$Bytes[$Offset + 3] -shl 24))
}

function Read-UInt64LE([byte[]]$Bytes, [int]$Offset) {
    [uint64]$value = 0
    for ($index = 7; $index -ge 0; $index--) {
        $value = ($value -shl 8) -bor [uint64]$Bytes[$Offset + $index]
    }
    return $value
}

function Get-Sha256Hex([byte[]]$Bytes) {
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        return (($sha.ComputeHash($Bytes) | ForEach-Object { $_.ToString('x2') }) -join '')
    }
    finally {
        $sha.Dispose()
    }
}

function Get-FileSha256Hex([string]$Path) {
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

# --- environment -----------------------------------------------------------

$repositoryRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
Assert-True ((Test-Path -LiteralPath (Join-Path $repositoryRoot 'Cargo.toml'))) `
    "cannot find Cargo.toml above $PSScriptRoot; run this script from the repository"

$cargo = Get-Command cargo -ErrorAction SilentlyContinue
if (-not $cargo) {
    Unavailable 'cargo is not on PATH; install the Rust toolchain to run the round trip'
}

if (-not $WorkDir) {
    $WorkDir = Join-Path ([System.IO.Path]::GetTempPath()) ("wc-roundtrip-" + [guid]::NewGuid().ToString('N'))
}
if (Test-Path -LiteralPath $WorkDir) {
    Fail "the work directory already exists: $WorkDir"
}
New-Item -ItemType Directory -Path $WorkDir -Force | Out-Null

Write-Host "round-trip: work dir $WorkDir"
Write-Host "round-trip: repository $repositoryRoot"

# --- phase 1: build and export (one process) -------------------------------

$dataDir = Join-Path $WorkDir 'data'
$env:WCEXPORT_ROUNDTRIP_DIR = $WorkDir
$env:WCEXPORT_ROUNDTRIP_DATA = $dataDir
$env:WCEXPORT_ROUNDTRIP_PHASE = 'export'
$previousLocation = Get-Location
try {
    Set-Location -LiteralPath $repositoryRoot
    Write-Host 'round-trip: cargo test -p app-api --test export_round_trip (export phase)'
    & cargo test --quiet -p app-api --test export_round_trip -- --exact --nocapture `
        staged_proof_export_phase
    $testExit = $LASTEXITCODE
}
finally {
    Set-Location -LiteralPath $previousLocation
}

if ($testExit -ne 0) {
    Fail "the export phase exited $testExit; rerun it without --quiet to see why"
}

if (-not (Test-Path -LiteralPath (Join-Path $WorkDir 'export-report.json'))) {
    Unavailable "the export phase left no export-report.json in $WorkDir"
}

$artifacts = @(Get-ChildItem -LiteralPath $WorkDir -Directory -Filter '*.wcexport')
Assert-True ($artifacts.Count -eq 1) "expected exactly one *.wcexport directory, found $($artifacts.Count)"
$artifact = $artifacts[0].FullName
Write-Host "round-trip: artifact $artifact"

# --- manifest --------------------------------------------------------------

$manifestPath = Join-Path $artifact 'manifest.json'
$manifestBytes = [System.IO.File]::ReadAllBytes($manifestPath)
$manifestText = [System.Text.Encoding]::UTF8.GetString($manifestBytes)
Assert-True ($manifestText.Contains("`n")) 'manifest.json must be newline-terminated LF JSON'
Assert-True (-not $manifestText.Contains("`r")) 'manifest.json must not contain CR bytes'
$manifest = $manifestText | ConvertFrom-Json

Assert-True ($manifest.schema_version -eq 1) "manifest schema_version is $($manifest.schema_version), expected 1"
Assert-True ($manifest.export_kind -eq 'world') "export_kind is '$($manifest.export_kind)', expected 'world'"
Assert-True ($manifest.content_dataset_version -eq 1) 'content_dataset_version must be 1'
Assert-True ($null -ne $manifest.exported_by -and $manifest.exported_by.Length -gt 0) 'exported_by must not be empty'
Assert-True ($manifest.world_id -match '^[0-9a-f]{32}$') "world_id is not 32 lowercase hex digits: '$($manifest.world_id)'"
Assert-True ($manifest.content_hash -match '^[0-9a-f]{64}$') 'content_hash is not 64 lowercase hex digits'

$tick = [string]$manifest.exported_at_tick
Assert-True ($tick -match '^[0-9]+$') "exported_at_tick must be a decimal world tick, got '$tick'"

Assert-True ($manifest.snapshot.path -eq 'world.wcsnap') "snapshot.path is '$($manifest.snapshot.path)'"
Assert-True ($manifest.snapshot.payload_hash -match '^[0-9a-f]{64}$') 'snapshot.payload_hash is not 64 lowercase hex digits'
Assert-True ([uint64]$manifest.snapshot.payload_len -ge 0) 'snapshot.payload_len must be a number'

# --- files[] covers the artifact ------------------------------------------

Assert-True (@($manifest.files).Count -gt 0) 'files[] must not be empty'
$listed = @{}
foreach ($entry in $manifest.files) {
    $key = ([string]$entry.path).ToLowerInvariant()
    Assert-True (-not $listed.ContainsKey($key)) "files[] lists '$($entry.path)' twice (case-insensitively)"
    $listed[$key] = $entry
}
Assert-True ($listed.ContainsKey('world.wcsnap')) 'files[] must list world.wcsnap'
Assert-True ($listed.ContainsKey('world.json')) 'files[] must list world.json'
Assert-True (-not $listed.ContainsKey('manifest.json')) 'files[] must not list manifest.json'

$onDisk = @{}
Get-ChildItem -LiteralPath $artifact -Recurse -File | ForEach-Object {
    $relative = $_.FullName.Substring($artifact.Length + 1).Replace('\', '/')
    if ($relative -ne 'manifest.json') {
        $onDisk[$relative.ToLowerInvariant()] = $relative
    }
}
Assert-True ($onDisk.Count -eq $listed.Count) `
    "files[] declares $($listed.Count) entries but the artifact holds $($onDisk.Count) files"
foreach ($key in $listed.Keys) {
    Assert-True ($onDisk.ContainsKey($key)) "files[] lists '$key' but the artifact does not contain it"
}

# --- every declared digest and length ------------------------------------

$totalBytes = [uint64]0
foreach ($entry in $manifest.files) {
    $path = [string]$entry.path
    $full = Join-Path $artifact ($path.Replace('/', '\'))
    Assert-True (Test-Path -LiteralPath $full -PathType Leaf) "listed file is missing: $path"

    $length = (Get-Item -LiteralPath $full).Length
    Assert-True ([uint64]$length -eq [uint64]$entry.bytes) `
        "$path is $length bytes, manifest.json declares $($entry.bytes)"

    $digest = Get-FileSha256Hex $full
    Assert-True ($digest -eq [string]$entry.sha256) `
        "$path hashes to $digest, manifest.json declares $($entry.sha256)"
    $totalBytes += [uint64]$length
}

# --- the snapshot header agrees with the manifest ------------------------

$snapshotPath = Join-Path $artifact 'world.wcsnap'
$snapshot = [System.IO.File]::ReadAllBytes($snapshotPath)
Assert-True ($snapshot.Length -ge 55) "world.wcsnap is $($snapshot.Length) bytes, shorter than its 55-byte header"

$magic = -join ($snapshot[0..7] | ForEach-Object { [char]$_ })
Assert-True ($magic -eq "WCSNAP`0`0") 'world.wcsnap does not start with the WCSNAP magic'

$formatVersion = Read-UInt16LE $snapshot 8
$codec = [int]$snapshot[10]
$schemaVersion = Read-UInt32LE $snapshot 11
$payloadHash = -join ($snapshot[15..46] | ForEach-Object { $_.ToString('x2') })
$payloadLength = Read-UInt64LE $snapshot 47

Assert-True ($formatVersion -eq 1) "snapshot format_version is $formatVersion, expected 1"
# Codec tag 1 is postcard, the only codec the current container writes (2 is bincode).
Assert-True ($codec -eq 1) "snapshot codec is $codec, expected 1 (postcard)"
Assert-True ($schemaVersion -eq [uint32]$manifest.snapshot.schema_version) `
    "snapshot header schema_version is $schemaVersion, manifest.json declares $($manifest.snapshot.schema_version)"
Assert-True ($payloadHash -eq [string]$manifest.snapshot.payload_hash) `
    "snapshot header payload_hash is $payloadHash, manifest.json declares $($manifest.snapshot.payload_hash)"
Assert-True ($payloadLength -eq [uint64]$manifest.snapshot.payload_len) `
    "snapshot header payload_len is $payloadLength, manifest.json declares $($manifest.snapshot.payload_len)"
Assert-True ([uint64]$snapshot.Length -eq (55 + $payloadLength)) `
    "world.wcsnap is $($snapshot.Length) bytes, header plus payload_len is $(55 + $payloadLength)"

# --- content_hash under the documented rule ------------------------------

$builder = [System.Text.StringBuilder]::new()
[void]$builder.Append("wcexport/1`n$($manifest.export_kind)`n$($manifest.world_id)`n")
$index = $manifest.files | ForEach-Object { $_ }
$paths = [string[]]@($index | ForEach-Object { [string]$_.path })
[Array]::Sort($paths, [System.StringComparer]::Ordinal)
foreach ($path in $paths) {
    $entry = $index | Where-Object { [string]$_.path -eq $path } | Select-Object -First 1
    [void]$builder.Append("$path`t$([string]$entry.sha256)`t$([uint64]$entry.bytes)`n")
}
$expectedContentHash = Get-Sha256Hex ([System.Text.Encoding]::UTF8.GetBytes($builder.ToString()))
Assert-True ($expectedContentHash -eq [string]$manifest.content_hash) `
    "content_hash does not recompute: expected $expectedContentHash, manifest.json declares $($manifest.content_hash)"

# --- delete the world, then import it back in a second process ------------

$worldRoot = Join-Path $dataDir (Join-Path 'worlds' $manifest.world_id)
Assert-True (Test-Path -LiteralPath $worldRoot -PathType Container) `
    "the export phase should have left the world at $worldRoot"
Remove-Item -LiteralPath $worldRoot -Recurse -Force
Assert-True (-not (Test-Path -LiteralPath $worldRoot)) `
    "the original world is still at $worldRoot after deleting it"
Write-Host "round-trip: deleted the original world at $worldRoot"

$env:WCEXPORT_ROUNDTRIP_PHASE = 'import'
$previousLocation = Get-Location
try {
    Set-Location -LiteralPath $repositoryRoot
    Write-Host 'round-trip: cargo test -p app-api --test export_round_trip (import phase, second process)'
    & cargo test --quiet -p app-api --test export_round_trip -- --exact --nocapture `
        staged_proof_import_phase
    $testExit = $LASTEXITCODE
}
finally {
    Set-Location -LiteralPath $previousLocation
}

if ($testExit -ne 0) {
    Fail "the import phase exited $testExit; rerun it without --quiet to see why"
}

if (-not (Test-Path -LiteralPath (Join-Path $WorkDir 'import-report.json'))) {
    Unavailable "the import phase left no import-report.json in $WorkDir"
}

# The world the export phase created is gone; the import phase must have rebuilt it.
Assert-True (Test-Path -LiteralPath $worldRoot -PathType Container) `
    "the import phase left no world at $worldRoot"

# --- the two reports ------------------------------------------------------

$exportReport = Get-Content -LiteralPath (Join-Path $WorkDir 'export-report.json') -Raw | ConvertFrom-Json
$importReport = Get-Content -LiteralPath (Join-Path $WorkDir 'import-report.json') -Raw | ConvertFrom-Json

Assert-True ($exportReport.world_id -eq $manifest.world_id) 'export-report world_id disagrees with the manifest'
Assert-True ($importReport.world_id -eq $manifest.world_id) 'import-report world_id disagrees with the manifest'
Assert-True ($exportReport.content_hash -eq $manifest.content_hash) 'export-report content_hash disagrees with the manifest'
Assert-True ($exportReport.exported_at_tick -eq $tick) "export-report exported_at_tick is '$($exportReport.exported_at_tick)', manifest.json says '$tick'"
Assert-True ($importReport.tick -eq $tick) "import-report tick is '$($importReport.tick)', the export was at '$tick'"
Assert-True ($exportReport.state_hash -match '^[0-9a-f]{64}$') 'export-report state_hash is not 64 lowercase hex digits'
Assert-True ($importReport.state_hash -eq $exportReport.state_hash) `
    "the imported world has state_hash $($importReport.state_hash), the exported world had $($exportReport.state_hash)"
Assert-True ($importReport.json_mismatch -eq $false) 'import-report json_mismatch must be false for an untouched artifact'
Assert-True ($exportReport.file_count -eq @($manifest.files).Count) 'export-report file_count disagrees with files[]'
Assert-True ($importReport.file_count -eq @($manifest.files).Count) 'import-report file_count disagrees with files[]'
Assert-True ([uint64]$exportReport.bytes_written -eq $totalBytes) 'export-report bytes_written disagrees with the artifact'
Assert-True ([uint64]$importReport.bytes_imported -eq $totalBytes) 'import-report bytes_imported disagrees with the artifact'

Write-Host "round-trip: world $($manifest.world_id) tick $tick files $(@($manifest.files).Count) bytes $totalBytes"
Write-Host "round-trip: state_hash $($exportReport.state_hash)"
Write-Host 'round-trip: OK (export -> delete -> import preserved state_hash)'

if ($Keep) {
    Write-Host "round-trip: artifacts kept in $WorkDir"
}
else {
    Remove-Item -LiteralPath $WorkDir -Recurse -Force
}

exit 0
