#requires -Version 7.0
<#
.SYNOPSIS
    Runs the model probe against one endpoint and prints its report.

.DESCRIPTION
    A thin wrapper around `cargo run -p model-probe -- run ...`, so the tool can be
    invoked from anywhere in the repository without first hunting for the
    workspace root. Arguments are passed through verbatim; the probe's own exit
    code is this script's exit code (0 measured and clean, 1 measured with failed
    requests, 2 nothing measured).

    The API key, when the hosted provider is used, comes from the environment:
    $env:WORLDCREATION_MODEL_API_KEY. It is never an argument of this script, so it
    cannot end up in the shell history as a flag value.

.EXAMPLE
    ./run-probe.ps1 -BaseUrl http://127.0.0.1:18080 -Model llama-3.2-1b-instruct-q8_0 -Requests 100

.EXAMPLE
    $env:WORLDCREATION_MODEL_API_KEY = '...'
    ./run-probe.ps1 -BaseUrl https://api.anthropic.com -Model claude-sonnet-4-5 -Provider anthropic -Requests 100 -Json -Out .tmp/probe/cloud
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$BaseUrl,

    [Parameter(Mandatory = $true)]
    [string]$Model,

    [ValidateSet('llama', 'anthropic')]
    [string]$Provider = 'llama',

    [ValidateRange(1, 100000)]
    [int]$Requests = 30,

    [ValidateRange(1, 100000)]
    [int]$Concurrency = 1,

    [string]$Out,

    [switch]$Json
)

$ErrorActionPreference = 'Stop'

# This script lives at tools/dev/model-probe/run-probe.ps1; the workspace root is
# three levels up. Going through --manifest-path keeps `cargo run` working no matter
# which directory the operator happens to be in.
$repoRoot = Split-Path -Parent (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
$manifest = Join-Path $repoRoot 'Cargo.toml'

if (-not (Test-Path -LiteralPath $manifest)) {
    Write-Error "cannot find the workspace manifest at $manifest"
    exit 2
}

# Never name this variable $args: that is an automatic variable in PowerShell.
$probeArgs = @(
    'run',
    '--base-url', $BaseUrl,
    '--model', $Model,
    '--provider', $Provider,
    '--requests', "$Requests",
    '--concurrency', "$Concurrency"
)

if ($PSBoundParameters.ContainsKey('Out')) {
    $probeArgs += @('--out', $Out)
}

if ($Json) {
    $probeArgs += '--json'
}

& cargo run --quiet --manifest-path $manifest -p model-probe -- @probeArgs
exit $LASTEXITCODE