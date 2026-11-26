#requires -Version 7.0
<#
.SYNOPSIS
    Runs the population ablation across several seeds and reports whether its claims hold.

.DESCRIPTION
    `just test-population` measures five arms at **one** seed (1) and judges them against the bands
    in `baseline.json`. That is the right thing for a regression gate and the wrong thing for a
    claim: JOB-0047's cold-frontier improvement was measured at seed 1, and seed 1 turns out to be
    the seed where trade helps most. Adding seeds is how a single-seed result becomes a statement
    about the model rather than about one world.

    This script does not judge anything. It prints a table and a verdict per seed, so a reader can
    see where a claim holds and where it does not, and it deliberately exits 0 either way: "the
    claim is seed-dependent" is a finding to read, not a build to break. The gate that fails on
    drift is `just test-population`, which stays at seed 1 and keeps its existing bands.

.PARAMETER Seeds
    Seeds to measure. Default 1..5.

.PARAMETER OutDir
    Where the per-run JSON lands. Default `<repo>\.tmp\seed-scan`. Existing files are reused, so a
    second run only pays for the seeds that are missing.

.PARAMETER SkipExisting
    Reuse every recorded run and measure nothing. Useful for re-reading an earlier scan.

.EXAMPLE
    pwsh -NoProfile -File tests/population/seed-scan.ps1

.EXAMPLE
    pwsh -NoProfile -File tests/population/seed-scan.ps1 -Seeds 1,2,3
#>
# No positional binding: `-Seeds 1 4` used to bind `4` to $OutDir, so five census reports were
# written into a directory called `4/` at the repository root while the command line looked
# correct. A stray token must be an error, not a directory name.
[CmdletBinding(PositionalBinding = $false)]
param(
    # Declared as strings on purpose: `pwsh -File ... -Seeds 1,4` hands the whole token "1,4" over
    # as one string, and PowerShell's [int[]] conversion turns that into the single seed 14. Parsing
    # it here makes `-Seeds 1,4`, `-Seeds 1 -Seeds 4` and `-Seeds "1,4"` all mean the same thing.
    [string[]] $Seeds = @('1', '2', '3', '4', '5'),
    [string] $OutDir,
    [switch] $SkipExisting
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$ParsedSeeds = @()
foreach ($raw in $Seeds) {
    foreach ($piece in ($raw -split '[,;\s]+')) {
        if ([string]::IsNullOrWhiteSpace($piece)) { continue }
        $value = 0
        if (-not [int]::TryParse($piece, [ref]$value)) {
            Write-Host "SEED SCAN: not a seed: '$piece'" -ForegroundColor Red
            exit 2
        }
        if ($value -lt 0) {
            Write-Host "SEED SCAN: seeds are unsigned; got $value" -ForegroundColor Red
            exit 2
        }
        $ParsedSeeds += $value
    }
}
if ($ParsedSeeds.Count -eq 0) {
    Write-Host 'SEED SCAN: no seeds given' -ForegroundColor Red
    exit 2
}
$Seeds = $ParsedSeeds

$RepoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
if ([string]::IsNullOrWhiteSpace($OutDir)) { $OutDir = Join-Path $RepoRoot '.tmp\seed-scan' }
if (-not [System.IO.Path]::IsPathRooted($OutDir)) { $OutDir = Join-Path $RepoRoot $OutDir }
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

# The five arms, with the switches that define them. Keep in step with
# `population_baseline::ARMS` and `baseline.json`.
$Arms = @(
    @{ Name = 'trade_off';   Trade = 'off'; Movement = 'off'; Forage = 'off' },
    @{ Name = 'trade_on';    Trade = 'on';  Movement = 'off'; Forage = 'off' },
    @{ Name = 'movement_on'; Trade = 'on';  Movement = 'on';  Forage = 'off' },
    @{ Name = 'world_live';  Trade = 'on';  Movement = 'on';  Forage = 'on'  },
    @{ Name = 'forage_only'; Trade = 'on';  Movement = 'off'; Forage = 'on'  }
)

$Cold = @('ice_cap', 'tundra', 'continental_dry')

function Measure-Arm {
    param([string]$Arm, [string]$Trade, [string]$Movement, [string]$Forage, [int]$Seed)
    $file = Join-Path $OutDir ("{0}-seed{1}.json" -f $Arm, $Seed)
    if (Test-Path -LiteralPath $file) {
        return (Get-Content -LiteralPath $file -Raw | ConvertFrom-Json)
    }
    if ($SkipExisting) {
        throw "missing $file and -SkipExisting was given"
    }
    $json = cargo run --quiet -p worldctl --bin census -- `
        --seed $Seed --beings 1000 --ticks 1000 --archetype realistic_earth --spawn even `
        --trade $Trade --movement $Movement --forage $Forage 2>$null
    if ($LASTEXITCODE -ne 0) { throw "census failed for $Arm seed $Seed (exit $LASTEXITCODE)" }
    Set-Content -LiteralPath $file -Value $json -Encoding utf8
    return ($json | ConvertFrom-Json)
}

function Get-ColdDeaths {
    param($Report)
    $sum = 0
    foreach ($name in $Report.deaths_by_location.PSObject.Properties.Name) {
        foreach ($prefix in $Cold) {
            if ($name.StartsWith($prefix)) { $sum += [int]$Report.deaths_by_location.$name; break }
        }
    }
    return $sum
}

function Get-IceDeaths {
    param($Report)
    $sum = 0
    foreach ($name in $Report.deaths_by_location.PSObject.Properties.Name) {
        if ($name.StartsWith('ice_cap')) { $sum += [int]$Report.deaths_by_location.$name }
    }
    return $sum
}

Write-Host ''
Write-Host '== cross-seed population scan ==' -ForegroundColor Cyan
Write-Host ("   seeds:   {0}" -f ($Seeds -join ', '))
Write-Host ("   arms:    {0}" -f (($Arms | ForEach-Object { $_.Name }) -join ', '))
Write-Host ("   out dir: {0}" -f $OutDir)

$measured = @{}
foreach ($arm in $Arms) {
    foreach ($seed in $Seeds) {
        $measured["$($arm.Name)|$seed"] = Measure-Arm -Arm $arm.Name -Trade $arm.Trade `
            -Movement $arm.Movement -Forage $arm.Forage -Seed $seed
    }
    Write-Host ("   measured {0}" -f $arm.Name)
}

Write-Host ''
Write-Host '== alive / births / deaths per arm ==' -ForegroundColor Cyan
$header = '{0,-13}' -f 'arm'
foreach ($seed in $Seeds) { $header += ('{0,16}' -f "seed $seed") }
Write-Host $header
foreach ($arm in $Arms) {
    $line = '{0,-13}' -f $arm.Name
    foreach ($seed in $Seeds) {
        $r = $measured["$($arm.Name)|$seed"]
        $line += ('{0,16}' -f ("{0}/{1}/{2}" -f $r.alive, $r.births, $r.deaths))
    }
    Write-Host $line
}

Write-Host ''
Write-Host '== the claim in baseline.json, checked per seed ==' -ForegroundColor Cyan
Write-Host '   frontier_deaths_reduction_percent >= 10  and  trade_alive_delta_min >= 30'
Write-Host ('{0,6}{1,18}{2,10}{3,14}{4,10}' -f 'seed', 'frontier red.', 'pass?', 'alive delta', 'pass?')
$failing = @()
foreach ($seed in $Seeds) {
    $off = $measured["trade_off|$seed"]
    $on = $measured["trade_on|$seed"]
    $coldOff = Get-ColdDeaths -Report $off
    $coldOn = Get-ColdDeaths -Report $on
    $reduction = if ($coldOff -gt 0) { ($coldOff - $coldOn) / $coldOff * 100.0 } else { 0.0 }
    $delta = [int]$on.alive - [int]$off.alive
    $okReduction = $reduction -ge 10.0
    $okDelta = $delta -ge 30
    if (-not ($okReduction -and $okDelta)) { $failing += $seed }
    Write-Host ('{0,6}{1,17:N1}%{2,10}{3,14}{4,10}' -f $seed, $reduction,
        $(if ($okReduction) { 'yes' } else { 'NO' }), $delta, $(if ($okDelta) { 'yes' } else { 'NO' }))
}

Write-Host ''
if ($failing.Count -eq 0) {
    Write-Host ("   the claim holds on every measured seed ({0})" -f ($Seeds -join ', ')) -ForegroundColor Green
} else {
    Write-Host ("   the claim FAILS on seed(s): {0}" -f ($failing -join ', ')) -ForegroundColor Yellow
    Write-Host '   This is a finding, not a build failure: the gate stays at seed 1 with its own bands.'
    Write-Host '   Read jobs/JOB-0054-cross-seed-scan/verification.md before quoting any single-seed number.'
}

Write-Host ''
Write-Host '== ice_cap deaths per arm ==' -ForegroundColor Cyan
$header = '{0,-13}' -f 'arm'
foreach ($seed in $Seeds) { $header += ('{0,10}' -f "seed $seed") }
Write-Host $header
foreach ($arm in $Arms) {
    $line = '{0,-13}' -f $arm.Name
    foreach ($seed in $Seeds) {
        $line += ('{0,10}' -f (Get-IceDeaths -Report $measured["$($arm.Name)|$seed"]))
    }
    Write-Host $line
}

Write-Host ''
Write-Host 'SEED SCAN: done (this script never fails a build; `just test-population` is the gate)'
exit 0
