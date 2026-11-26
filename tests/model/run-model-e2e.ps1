#requires -Version 7.0
<#
.SYNOPSIS
    Drives a real llama-server sidecar and asserts one schema-constrained intent reply.

.DESCRIPTION
    This is the JOB-0005 acceptance script named by
    `jobs/JOB-0005-model-sidecar/contract.md` §6. It is a real end-to-end test of the
    model sidecar, not a component test: it starts the actual `llama-server` executable
    from the paths the environment names, waits for its real HTTP `/health`, and then
    sends one real `POST /v1/chat/completions` carrying a `response_format.json_schema`,
    exactly as `crates/model-client`'s `LlamaServerPort` does. Nothing here stubs the
    transport, except the empty-completion negative control below, which is labelled as
    such in its own output.

    The script exercises the same discovery tier and the same argument vector as the
    crate it is validating:

      * discovery tier 2 of `SidecarConfig::discover`
        (`crates/model-client/src/sidecar.rs`): `WORLDCREATION_LLAMA_SERVER` plus
        `WORLDCREATION_MODEL_GGUF`, both present on disk. The opt-in
        `WORLDCREATION_LLAMA_BASE_URL` switches to *attach mode*, below.
      * `SidecarConfig::to_args` (`crates/model-client/src/sidecar.rs`):
        `--model <gguf> --host 127.0.0.1 --port <free port> -c <n> --no-webui -ngl 0`.
        `-ngl 0` keeps the run on CPU so the test also works on a machine with no usable
        GPU; the child's working directory is the directory holding the executable,
        because `llama-server` loads its `ggml-*.dll` neighbours from there.
      * `-p`/`-t`/other knobs are deliberately not passed: the point is the minimum the
        product sends, so a PASS describes the product's own launch shape.

    A PASS means every one of these happened in this run:

      1. The executable and the `.gguf` existed on disk, and the port chosen was free
         before anything was launched (so a stray service cannot answer for us - this is
         the failure mode that made a fixed port 18080 report a false pass before).
      2. The sidecar answered `GET /health` with `200` and `{"status":"ok"}` inside
         `-StartupTimeoutSeconds` (default 60).
      3. One `POST /v1/chat/completions` with `response_format.json_schema` (strict) came
         back `200`; its `message.content` parsed as JSON; `being_id` was a non-empty
         string; and `intent` was one of `Idle|Forage|Rest|Move|Socialize`.
      4. The judgement that turns `HTTP 200 + empty content + completion_tokens == 0` into
         a failure (`ModelError::EmptyCompletion`) was applied, and it rejected that exact
         shape - probed over real HTTP against a labelled loopback control - while
         accepting the real reply. A truncated reply is also rejected, by the schema and
         parse rules rather than by the empty rule.
      5. The server this script started was killed by PID, and the port it held was free
         again afterwards. This runs from `finally`, so it happens on failing runs too.

    # Environment gate

    `WORLDCREATION_LLAMA_SERVER` and `WORLDCREATION_MODEL_GGUF` must *both* be set, or the
    run prints exactly

        SKIPPED: WORLDCREATION_LLAMA_SERVER and WORLDCREATION_MODEL_GGUF must both be set

    and exits 3. A missing model is an unavailable environment, not a pass: this script
    never reports PASS for a machine it could not exercise.

    # Attach mode (opt-in)

    Setting `WORLDCREATION_LLAMA_BASE_URL` (or `-BaseUrl`) means "a llama-server is
    already running here, use it and do not start one". Attach mode still runs assertions
    (2)-(4), reports `mode=attach` in its summary, and asserts nothing about process
    cleanup because it did not start the process. It is never the default: a `mode=attach`
    PASS does not prove that this repository can spawn the sidecar.

.PARAMETER ServerPath
    Path to `llama-server.exe`. Defaults to `$env:WORLDCREATION_LLAMA_SERVER`.

.PARAMETER ModelPath
    Path to the `.gguf` weights. Defaults to `$env:WORLDCREATION_MODEL_GGUF`.

.PARAMETER BaseUrl
    An already-running server base URL, e.g. `http://127.0.0.1:18080`. Enables attach
    mode. Defaults to `$env:WORLDCREATION_LLAMA_BASE_URL`.

.PARAMETER StartupTimeoutSeconds
    Budget for `/health` to answer `200 {"status":"ok"}` after the spawn. Default 60.
    Measured on this repository's CPU path: a cold 1B Q8_0 model answered in 1.9-5.7 s
    across runs (the earlier probes answer `503 Loading model` until then), so 60 s is
    roughly ten times the observed cost. A run that exceeds the budget exits 3 (the server
    never became ready).

.PARAMETER CompletionTimeoutSeconds
    Budget for the single completion. Default 180. A CPU (`-ngl 0`) proposal was measured
    at 1.8-15.2 s on this repository (the 15 s runs happened while the machine was busy;
    the same request took 2.9 s and 1.9 s on quiet runs), so 180 s only trips on a
    genuinely wedged server. Raising this budget never relaxes an assertion.

.PARAMETER ContextTokens
    Context window passed as `-c`. Default 4096, the crate's default.

.PARAMETER LogDir
    Where the server's stdout/stderr and the request bodies are captured.
    Default `<repo>/.tmp/r7/model-e2e`; pass another directory when integrating.

.OUTPUTS
    Exit codes: 0 = PASS, 1 = an assertion failed, 2 = a required artifact (the executable
    or the `.gguf`) is missing, 3 = the environment is unavailable (the gate above), the
    server never became ready, or a call timed out.

    The script always prints exactly one summary line, and it is the last line:
      `MODEL E2E: PASS exe=<name> health_ms=<n> completion_ms=<n> tokens=<n> ... exit=0`
      `MODEL E2E: FAIL exe=<name> health_ms=<n|-> completion_ms=<n|-> tokens=<n|-> exit=<1|2|3> reason=...`
      `MODEL E2E: SKIPPED exe=- health_ms=- completion_ms=- tokens=- exit=3`

.EXAMPLE
    $env:WORLDCREATION_LLAMA_SERVER = 'C:\models\llama-server\llama-server.exe'
    $env:WORLDCREATION_MODEL_GGUF   = 'C:\models\llama-3.2-1b-instruct-q8_0.gguf'
    pwsh -NoProfile -File tests/model/run-model-e2e.ps1

.EXAMPLE
    pwsh -NoProfile -File tests/model/run-model-e2e.ps1 -CompletionTimeoutSeconds 300

.EXAMPLE
    # attach to a server started elsewhere; nothing is spawned and nothing is killed
    pwsh -NoProfile -File tests/model/run-model-e2e.ps1 -BaseUrl http://127.0.0.1:18080
#>
[CmdletBinding()]
param(
    [string] $ServerPath = $env:WORLDCREATION_LLAMA_SERVER,
    [string] $ModelPath  = $env:WORLDCREATION_MODEL_GGUF,
    [string] $BaseUrl    = $env:WORLDCREATION_LLAMA_BASE_URL,
    [int]    $StartupTimeoutSeconds    = 60,
    [int]    $CompletionTimeoutSeconds = 180,
    [int]    $ContextTokens            = 4096,
    [string] $LogDir
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# ---------------------------------------------------------------------------
# exit codes (see .OUTPUTS; mirrors tests/smoke/e2e-smoke.ps1)
# ---------------------------------------------------------------------------

$ExitPass        = 0
$ExitAssert      = 1
$ExitNoArtifact  = 2
$ExitEnvironment = 3

# The intents the world simulation can justify; the schema below enumerates them, so a
# reply outside the set is a schema violation rather than a preference.
$IntentSet = @('Idle', 'Forage', 'Rest', 'Move', 'Socialize')

# The port the crate defaults to, excluded on purpose: a service left behind on 18080 by
# some other tool once answered `/health` and made this kind of test report a false pass.
$ForbiddenPort = 18080

$RepoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path

# State the summary needs. Declared up front because Set-StrictMode -Version Latest makes
# an unassigned variable an error, and a failing run must still be able to summarise.
$script:SpawnedProcess  = $null
$script:ResolvedExeName = ''
$script:HealthMs        = $null
$script:CompletionMs    = $null
$script:Tokens          = $null
$script:Port            = 0
$script:AttachedPort    = 0
$script:Cleanup         = $null

# A failure that already knows which exit code it deserves. Thrown from inside the try so
# the finally block always runs the cleanup before anything is reported.
class ModelE2EFailure : System.Exception {
    [int]    $ExitCode
    [string] $Reason
    [string] $Detail

    ModelE2EFailure([int] $code, [string] $reason, [string] $detail) : base($detail) {
        $this.ExitCode = $code
        $this.Reason   = $reason
        $this.Detail   = $detail
    }
}

# ---------------------------------------------------------------------------
# helpers: output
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
    Collapses a multi-line diagnostic into one line for the summary.
.DESCRIPTION
    The summary is parsed by humans and by `just` recipes, so it must stay one line even
    when the detail it quotes is a stderr tail. Long details are truncated rather than
    dropped: the first 217 characters name the failure, and the full text is already on
    screen above and in the captured log.
#>
function Format-OneLine {
    param([string] $Text)

    $one = ($Text -replace '\s+', ' ').Trim()
    if ($one.Length -gt 220) { $one = $one.Substring(0, 217) + '...' }
    return $one
}

<#
.SYNOPSIS
    Builds the single summary line; the last thing the script prints on every path.
#>
function Format-SummaryLine {
    param(
        [string]   $Verdict,
        [int]      $Code,
        [string]   $Exe,
        [string]   $HealthMs,
        [string]   $CompletionMs,
        [string]   $Tokens,
        [string[]] $Extra
    )

    $parts = @(
        "MODEL E2E: $Verdict"
        "exe=$Exe"
        "health_ms=$HealthMs"
        "completion_ms=$CompletionMs"
        "tokens=$Tokens"
    )
    if ($null -ne $Extra) { $parts += $Extra }
    $parts += "exit=$Code"
    return ($parts -join ' ')
}

<#
.SYNOPSIS
    Prints the FAIL summary line and exits. For failures that happen before anything is
    spawned, where there is no process to clean up.
#>
function Write-FailSummary {
    param([int] $Code, [string] $Reason, [string] $Detail)

    Write-Host ''
    Write-Host (Format-SummaryLine -Verdict 'FAIL' -Code $Code -Exe '-' -HealthMs '-' `
            -CompletionMs '-' -Tokens '-' -Extra @("reason=$Reason", "detail='$(Format-OneLine $Detail)'")) `
        -ForegroundColor Red
    exit $Code
}

<#
.SYNOPSIS
    Asserts that a required file exists, naming the variable that pointed at it.
.DESCRIPTION
    A missing executable or `.gguf` is exit 2, not a failed assertion: the environment
    cannot support the test at all, and the message says which variable to fix. There is
    nothing to clean up at this point, so this exits directly rather than throwing.
#>
function Assert-File {
    param([string] $Path, [string] $Variable)

    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        Write-FailSummary -Code $ExitNoArtifact -Reason 'missing-artifact' `
            -Detail "$Variable does not name an existing file: $Path"
    }
}

function Write-Skip {
    param([string[]] $Missing)

    Write-Host ''
    Write-Host 'SKIPPED: WORLDCREATION_LLAMA_SERVER and WORLDCREATION_MODEL_GGUF must both be set' -ForegroundColor Yellow
    Write-Note "missing: $($Missing -join ', ') - the sidecar cannot be launched, so there is no real"
    Write-Note 'model to exercise. This is an unavailable environment, not a pass: nothing about the'
    Write-Note 'sidecar was exercised. Exit 3 is the contract code for that (§6 of the JOB-0005'
    Write-Note 'contract).'
    Write-Host ''
    Write-Host (Format-SummaryLine -Verdict 'SKIPPED' -Code $ExitEnvironment -Exe '-' -HealthMs '-' `
            -CompletionMs '-' -Tokens '-') -ForegroundColor Yellow
    exit $ExitEnvironment
}

# ---------------------------------------------------------------------------
# helpers: logs
# ---------------------------------------------------------------------------

<#
.SYNOPSIS
    Reads a log file that another process is still writing.
.DESCRIPTION
    Get-Content can fail with a sharing violation while the child holds the file open, so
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
    param([string] $Text, [int] $Lines = 20)

    if ([string]::IsNullOrWhiteSpace($Text)) { return '<log is empty>' }
    $all = @($Text -split "\r?\n" | Where-Object { $_ -ne '' })
    if ($all.Count -le $Lines) { return ($all -join [Environment]::NewLine) }
    return ((@($all | Select-Object -Last $Lines)) -join [Environment]::NewLine)
}

# ---------------------------------------------------------------------------
# helpers: ports
# ---------------------------------------------------------------------------

<#
.SYNOPSIS
    Reserves and immediately releases an ephemeral loopback port, returning its number.
.DESCRIPTION
    Binding port 0 and reading back the assigned port is the only portable way to ask the
    OS for a free port. The reservation is then released so `llama-server` can bind it; a
    competing process could steal it in between, which is why the health wait treats a
    silent or wrong server as a failure instead of trusting the port number.
#>
function New-FreePort {
    for ($attempt = 1; $attempt -le 8; $attempt++) {
        $listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
        $listener.Start()
        try { $port = ([System.Net.IPEndPoint]$listener.LocalEndpoint).Port }
        finally { $listener.Stop() }

        if ($port -ne $ForbiddenPort) { return $port }
    }
    throw [ModelE2EFailure]::new($ExitEnvironment, 'no-free-port',
        "eight ephemeral ports were refused because they all resolved to $ForbiddenPort")
}

<#
.SYNOPSIS
    True when nothing is bound to the loopback port right now.
#>
function Test-PortFree {
    param([int] $Port)

    $listener = $null
    try {
        $listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, $Port)
        $listener.Start()
        return $true
    }
    catch {
        return $false
    }
    finally {
        if ($null -ne $listener) { try { $listener.Stop() } catch { } }
    }
}

<#
.SYNOPSIS
    True when something accepts a TCP connection on the loopback port.
.DESCRIPTION
    Used for the pre-spawn assertion: a port that already answers would let a foreign
    service satisfy the /health wait, which is exactly the false pass this script must not
    produce. A `TcpListener` bind is not enough to detect that (a listener can be bound
    without a connect succeeding), so the check actually connects.
#>
function Test-PortAnswers {
    param([int] $Port)

    $client = $null
    try {
        $client = [System.Net.Sockets.TcpClient]::new()
        $connect = $client.ConnectAsync('127.0.0.1', $Port)
        return ($connect.Wait(1000) -and $client.Connected)
    }
    catch {
        return $false
    }
    finally {
        if ($null -ne $client) { try { $client.Dispose() } catch { } }
    }
}

# ---------------------------------------------------------------------------
# helpers: process arguments
# ---------------------------------------------------------------------------

<#
.SYNOPSIS
    Quotes one argument for the single command line `Start-Process -ArgumentList` builds.
.DESCRIPTION
    `SidecarConfig::to_args` returns unquoted elements because it hands them to
    `std::process::Command::args`, which quotes exactly once for the child. PowerShell's
    `Start-Process -ArgumentList` is different: it joins the elements with spaces into one
    command line, so an element that is a path containing a space (`D:\LM Moxing\...`)
    must carry its own double quotes or the child receives it split in two.
#>
function Quote-Argument {
    param([string] $Value)

    if ($Value -match '[\s"]') { return '"' + ($Value -replace '"', '\"') + '"' }
    return $Value
}

# ---------------------------------------------------------------------------
# helpers: HTTP
# ---------------------------------------------------------------------------

<#
.SYNOPSIS
    One `GET /health` probe.
.DESCRIPTION
    Ready means `200` *and* a parsed body whose `status` is `ok`, because a 200 alone is
    not the contract: other services answer 200 on any path they own, and `llama-server`
    itself answers `503 {"error":{"message":"Loading model"}}` while the weights load.
    Every other outcome is a not-ready probe carrying a human-readable reason.
#>
function Get-HealthProbe {
    param([string] $Base)

    try {
        $response = Invoke-WebRequest -Uri "$Base/health" -TimeoutSec 2 -SkipHttpErrorCheck
        $status   = [int] $response.StatusCode
        $body     = [string] $response.Content

        $ready  = $false
        $parsed = $null
        try { $parsed = $body | ConvertFrom-Json } catch { $parsed = $null }
        if ($status -eq 200 -and $null -ne $parsed) {
            $state = Get-JsonField -Object $parsed -Name 'status'
            $ready = ($state -eq 'ok')
        }

        $detail = "http=$status $(Format-OneLine $body)"
        return [pscustomobject]@{ Ready = $ready; Status = $status; Body = $body; Detail = $detail }
    }
    catch {
        return [pscustomobject]@{
            Ready  = $false
            Status = 0
            Body   = ''
            Detail = "no answer yet: $(Format-OneLine $_.Exception.Message)"
        }
    }
}

<#
.SYNOPSIS
    Sends one non-streaming chat completion and returns the HTTP result with its latency.
.DESCRIPTION
    `-SkipHttpErrorCheck` keeps a 4xx/5xx body readable instead of turning it into a
    terminating error: the judge needs to see the status *and* the body to name the failure.
    A transport failure (timeout, reset) is reported as status 0 with `Error` set.
#>
function Invoke-ChatCompletion {
    param(
        [Parameter(Mandatory)] [string] $Base,
        [Parameter(Mandatory)] [string] $BodyJson,
        [Parameter(Mandatory)] [int]    $TimeoutSeconds
    )

    $stopwatch = [System.Diagnostics.Stopwatch]::StartNew()
    try {
        $response = Invoke-WebRequest -Uri "$Base/v1/chat/completions" -Method Post `
            -Body $BodyJson -ContentType 'application/json' `
            -TimeoutSec $TimeoutSeconds -SkipHttpErrorCheck
        $stopwatch.Stop()
        # Invoke-WebRequest yields a byte[] when the response is not text, so decode it
        # rather than letting "[string]" turn the body into the literal 'System.Byte[]'.
        $body = $response.Content
        if ($body -is [byte[]]) { $body = [System.Text.Encoding]::UTF8.GetString($body) }
        else { $body = [string] $body }
        return [pscustomobject]@{
            Status = [int] $response.StatusCode
            Body   = $body
            Ms     = [int] $stopwatch.Elapsed.TotalMilliseconds
            Error  = ''
        }
    }
    catch {
        $stopwatch.Stop()
        return [pscustomobject]@{
            Status = 0
            Body   = ''
            Ms     = [int] $stopwatch.Elapsed.TotalMilliseconds
            Error  = Format-OneLine $_.Exception.Message
        }
    }
}

<#
.SYNOPSIS
    Persists one request/reply pair next to the sidecar logs, for post-mortems.
.DESCRIPTION
    Best effort: a logging failure must never change the verdict, so every error here is
    swallowed. The reply body is what makes a failure diagnosable after the fact (an
    unexpected shape is otherwise lost when the process is killed).
#>
function Save-Exchange {
    param(
        [Parameter(Mandatory)] [string] $Dir,
        [Parameter(Mandatory)] [string] $Name,
        [Parameter(Mandatory)] [string] $RequestJson,
        [Parameter(Mandatory)] $Reply
    )

    if (-not (Test-Path -LiteralPath $Dir -PathType Container)) { return }
    try {
        Set-Content -LiteralPath (Join-Path $Dir "$Name.request.json") -Value $RequestJson -Encoding utf8NoBOM
        Set-Content -LiteralPath (Join-Path $Dir "$Name.reply.json") -Value ([string] $Reply.Body) -Encoding utf8NoBOM
        Set-Content -LiteralPath (Join-Path $Dir "$Name.meta.txt") -Encoding utf8NoBOM `
            -Value "http=$($Reply.Status) ms=$($Reply.Ms) error=$($Reply.Error)"
    }
    catch {
        # Logging is a convenience; the verdict must not depend on the disk.
    }
}

<#
.SYNOPSIS
    Reads a property without tripping Set-StrictMode's missing-property error.
.DESCRIPTION
    ConvertFrom-Json returns PSCustomObject, and under `Set-StrictMode -Version Latest`
    `$object.missing` is an error rather than $null. Going through the property
    collection returns $null for an absent field, which is what every wire parser here
    needs: a missing field is a schema violation to report, not a crash.
#>
function Get-JsonField {
    param($Object, [string] $Name)

    if ($null -eq $Object) { return $null }
    $property = $Object.PSObject.Properties[$Name]
    if ($null -eq $property) { return $null }
    return $property.Value
}

<#
.SYNOPSIS
    Converts whatever the wire said into a non-negative token count, defaulting to 0.
#>
function ConvertTo-Count {
    param($Value)

    if ($null -eq $Value) { return 0 }
    $parsed = 0
    if ([int]::TryParse([string] $Value, [ref] $parsed) -and $parsed -ge 0) { return $parsed }
    return 0
}

<#
.SYNOPSIS
    Pulls the fields the judge needs out of one chat-completion reply body.
.DESCRIPTION
    A body that is not JSON, or that lacks `choices[0].message`, yields
    `Parsed = $false` with every other field at its default, so the judge reports
    `MODEL_BAD_RESPONSE` instead of the script dying on a property access. `content` is
    normalised exactly as `crates/model-client/src/llama.rs` normalises it: absent and
    `null` both mean the empty string, which is what makes the empty-completion rule
    reachable at all.
#>
function Get-CompletionFields {
    param([string] $Body)

    $fields = [pscustomobject]@{
        Parsed           = $false
        Content          = ''
        CompletionTokens = 0
        PromptTokens     = 0
        FinishReason     = ''
        Model            = ''
        Error            = ''
    }

    if ([string]::IsNullOrWhiteSpace($Body)) {
        $fields.Error = 'the reply body is empty'
        return $fields
    }

    try { $value = $Body | ConvertFrom-Json }
    catch {
        $fields.Error = "the reply body is not JSON: $(Format-OneLine $_.Exception.Message)"
        return $fields
    }

    $choices = Get-JsonField -Object $value -Name 'choices'

    # A one-element JSON array is unrolled to a bare object on the way out of a PowerShell
    # function, so `-is [array]` is the wrong test here: wrap whatever came back instead.
    $choiceList = if ($null -eq $choices) { @() }
                  elseif ($choices -is [array]) { $choices }
                  else { @($choices) }
    if ($choiceList.Count -eq 0) {
        $fields.Error = 'the reply has no choices[0]'
        return $fields
    }

    $message = Get-JsonField -Object $choiceList[0] -Name 'message'
    if ($null -eq $message) {
        $fields.Error = 'choices[0] has no message object'
        return $fields
    }

    $content = Get-JsonField -Object $message -Name 'content'
    if ($null -ne $content -and $content -isnot [string]) {
        $fields.Error = 'message.content is not a string'
        return $fields
    }

    $usage    = Get-JsonField -Object $value -Name 'usage'
    $finish   = Get-JsonField -Object $choiceList[0] -Name 'finish_reason'

    $fields.Parsed           = $true
    $fields.Content          = if ($null -eq $content) { '' } else { [string] $content }
    $fields.CompletionTokens = ConvertTo-Count (Get-JsonField -Object $usage -Name 'completion_tokens')
    $fields.PromptTokens     = ConvertTo-Count (Get-JsonField -Object $usage -Name 'prompt_tokens')
    $fields.FinishReason     = if ($null -eq $finish) { '<none>' } else { [string] $finish }
    $fields.Model            = [string] (Get-JsonField -Object $value -Name 'model')
    return $fields
}

# ---------------------------------------------------------------------------
# the empty-completion judgement (ModelError::EmptyCompletion)
# ---------------------------------------------------------------------------

<#
.SYNOPSIS
    Judges one reply as an accepted intent proposal or as a named failure.
.DESCRIPTION
    This is the script's own implementation of the two rules the product applies to a
    reply, in this order:

      1. `crates/model-client/src/types.rs` (`ModelError::EmptyCompletion`): a `200` whose
         visible text is empty **or** whose `completion_tokens` is 0 is an empty
         completion. It is a failure, not a success: treating it as success is how the
         world kept ticking on empty proposals while every gate stayed green. The Anthropic
         channel produces this shape when a hidden chain of thought eats the token budget
         (`anthropic.rs`), and `world-ai/src/proposal.rs` applies the same check before
         building a proposal (`resp.text.trim().is_empty() || resp.usage.completion_tokens == 0`).
      2. Schema: `content` must parse as JSON, carry a non-empty string `being_id`, and an
         `intent` inside the enum. This is the `response_format.json_schema` contract, and
         it is what catches a *truncated* reply (`finish_reason=length`): truncated JSON is
         not empty, so only this rule can reject it.

    Returns an object with `Accepted`, the stable `Code` the product would report
    (`MODEL_HTTP`, `MODEL_EMPTY_COMPLETION`, `MODEL_BAD_RESPONSE`,
    `MODEL_SCHEMA_VIOLATION`), a `Detail`, and the decoded `Intent`/`BeingId` on success.
#>
function Test-IntentReply {
    param(
        [int]      $Status,
        [string]   $Content,
        [int]      $CompletionTokens,
        [string[]] $AllowedIntents
    )

    $verdict = [pscustomobject]@{
        Accepted = $false
        Code     = ''
        Detail   = ''
        Intent   = ''
        BeingId  = ''
    }

    if ($Status -ne 200) {
        $verdict.Code   = 'MODEL_HTTP'
        $verdict.Detail = "http=$Status"
        return $verdict
    }

    if ($CompletionTokens -eq 0 -or [string]::IsNullOrWhiteSpace($Content)) {
        $verdict.Code   = 'MODEL_EMPTY_COMPLETION'
        $verdict.Detail = "http=200 content_length=$($Content.Length) completion_tokens=$CompletionTokens"
        return $verdict
    }

    try { $value = $Content | ConvertFrom-Json }
    catch {
        $verdict.Code   = 'MODEL_BAD_RESPONSE'
        $verdict.Detail = "content is not JSON: $(Format-OneLine $_.Exception.Message)"
        return $verdict
    }

    $beingId = Get-JsonField -Object $value -Name 'being_id'
    $intent  = Get-JsonField -Object $value -Name 'intent'

    if ($beingId -isnot [string] -or [string]::IsNullOrWhiteSpace($beingId)) {
        $verdict.Code   = 'MODEL_SCHEMA_VIOLATION'
        $verdict.Detail = 'being_id is missing, not a string, or empty'
        return $verdict
    }
    if ($intent -isnot [string] -or -not ($AllowedIntents -contains $intent)) {
        $verdict.Code   = 'MODEL_SCHEMA_VIOLATION'
        $verdict.Detail = "intent '$intent' is not one of $($AllowedIntents -join '|')"
        return $verdict
    }

    $verdict.Accepted = $true
    $verdict.Intent   = [string] $intent
    $verdict.BeingId  = [string] $beingId
    return $verdict
}

<#
.SYNOPSIS
    Serves one `200 + empty content + 0 completion_tokens` reply over real loopback HTTP.
.DESCRIPTION
    The empty-completion rule must be proven against a genuine `200`, not only against a
    normalised object, otherwise the assertion would not cover the status handling it
    claims to. A real `llama-server` cannot be asked to produce this shape on demand (a
    grammar-constrained decoder always emits at least one token, and `max_tokens: 0`
    still returns one), so this script runs its own single-shot HTTP peer instead.

    It is a control, and the caller labels it as one: the peer is a `TcpListener` on
    loopback answering exactly one POST. The response body is a well-formed OpenAI-shaped
    chat completion with `content: ""` and `completion_tokens: 0`, which is the shape
    `ModelError::EmptyCompletion` exists for. The request is issued with `HttpClient`
    asynchronously so the same thread can answer it.
#>
function Invoke-EmptyCompletionControl {
    param([int] $TimeoutSeconds = 15)

    $result = [pscustomobject]@{ Status = 0; Body = ''; Ms = 0; Error = '' }
    $stopwatch = [System.Diagnostics.Stopwatch]::StartNew()

    $bodyText = '{"choices":[{"finish_reason":"stop","index":0,"message":{"role":"assistant","content":""}}],' +
                '"model":"empty-completion-control","usage":{"completion_tokens":0,"prompt_tokens":11,"total_tokens":11}}'
    $bodyBytes = [System.Text.Encoding]::UTF8.GetBytes($bodyText)
    $headText  = "HTTP/1.1 200 OK`r`nContent-Type: application/json`r`nContent-Length: $($bodyBytes.Length)`r`nConnection: close`r`n`r`n"
    $headBytes = [System.Text.Encoding]::ASCII.GetBytes($headText)

    $listener = $null
    $http     = $null
    $client   = $null
    $stream   = $null

    try {
        $listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
        $listener.Start()
        $port = ([System.Net.IPEndPoint]$listener.LocalEndpoint).Port

        $http = [System.Net.Http.HttpClient]::new()
        $http.Timeout = [TimeSpan]::FromSeconds($TimeoutSeconds)
        $payload = [System.Net.Http.StringContent]::new('{"control":"empty-completion"}',
            [System.Text.Encoding]::UTF8, 'application/json')
        $task = $http.PostAsync("http://127.0.0.1:$port/v1/chat/completions", $payload)

        $client = $listener.AcceptTcpClient()
        $client.ReceiveTimeout = $TimeoutSeconds * 1000
        $stream = $client.GetStream()

        # Drain the request (head plus Content-Length body) before answering: closing the
        # socket while the client is still writing can reset the connection and turn the
        # control into a transport failure instead of the 200 it must be.
        $buffer    = New-Object byte[] 8192
        $collected = [System.Collections.Generic.List[byte]]::new()
        $headEnd   = -1
        while ($true) {
            $read = $stream.Read($buffer, 0, $buffer.Length)
            if ($read -le 0) { break }
            for ($i = 0; $i -lt $read; $i++) { $collected.Add($buffer[$i]) }
            $text    = [System.Text.Encoding]::ASCII.GetString($collected.ToArray())
            $headEnd = $text.IndexOf("`r`n`r`n")
            if ($headEnd -ge 0) {
                $contentLength = 0
                $lengthMatch   = [regex]::Match($text, '(?im)^Content-Length:\s*(\d+)')
                if ($lengthMatch.Success) { $contentLength = [int] $lengthMatch.Groups[1].Value }
                if ($collected.Count -ge ($headEnd + 4 + $contentLength)) { break }
            }
        }

        $stream.Write($headBytes, 0, $headBytes.Length)
        $stream.Write($bodyBytes, 0, $bodyBytes.Length)
        $stream.Flush()

        if (-not $task.Wait([TimeSpan]::FromSeconds($TimeoutSeconds))) {
            $result.Error = 'the control request never completed'
            return $result
        }
        $response    = $task.Result
        $result.Status = [int] $response.StatusCode
        $result.Body   = $response.Content.ReadAsStringAsync().GetAwaiter().GetResult()
        return $result
    }
    catch {
        $result.Error = Format-OneLine $_.Exception.Message
        return $result
    }
    finally {
        foreach ($disposable in @($stream, $client, $http, $listener)) {
            if ($null -ne $disposable) { try { $disposable.Dispose() } catch { } }
        }
        $stopwatch.Stop()
        $result.Ms = [int] $stopwatch.Elapsed.TotalMilliseconds
    }
}

# ---------------------------------------------------------------------------
# cleanup
# ---------------------------------------------------------------------------

<#
.SYNOPSIS
    Stops the server this script started and proves the OS released it.
.DESCRIPTION
    Killing by PID (never by image name) is deliberate: the machine may be running
    somebody else's `llama-server` - LM Studio is a common one - and a name-based
    `Stop-Process llama-server` would terminate an unrelated user's model server.

    `PortFree` is asserted rather than assumed because a kill that leaves the socket in a
    lingering state would make the *next* run pick a different port while a stale process
    still holds the model in memory. Attach mode skips all of this: nothing here was
    started, so nothing here may be stopped.
#>
function Invoke-Cleanup {
    param(
        [System.Diagnostics.Process] $Process,
        [int]    $Port,
        [bool]   $AttachMode,
        [int[]]  $PreExistingPids
    )

    $outcome = [pscustomobject]@{
        Mode          = if ($AttachMode) { 'attach' } else { 'spawn' }
        Killed        = $false
        OurPid        = 0
        OurPidGone    = $true
        PortReleased  = $true
        LeftoverPids  = @()
    }

    if ($AttachMode) {
        Write-Note 'mode=attach: nothing was started by this script, so nothing is stopped'
        Write-Note '             (the attached server is left running for its owner)'
        return $outcome
    }

    if ($null -ne $Process) {
        $outcome.OurPid = $Process.Id
        try {
            if (-not $Process.HasExited) {
                Stop-Process -Id $Process.Id -Force
                [void] $Process.WaitForExit(15000)
                $outcome.Killed = $true
            }
        }
        catch {
            # A kill that races a natural exit is not a failure; the evidence below
            # (process gone, port free) is what decides.
        }

        $outcome.OurPidGone = $null -eq (Get-Process -Id $outcome.OurPid -ErrorAction SilentlyContinue)

        $deadline = [DateTime]::UtcNow.AddSeconds(10)
        do {
            $outcome.PortReleased = Test-PortFree -Port $Port
            if ($outcome.PortReleased) { break }
            Start-Sleep -Milliseconds 200
        } while ([DateTime]::UtcNow -lt $deadline)
    }

    $current = @(Get-Process -Name 'llama-server' -ErrorAction SilentlyContinue)
    $outcome.LeftoverPids = @($current | Where-Object { $PreExistingPids -notcontains $_.Id } |
        ForEach-Object { $_.Id })

    Write-Note ("cleanup: killed_pid={0} killed={1} our_pid_gone={2} port={3} port_free={4}" -f `
            $outcome.OurPid, $outcome.Killed, $outcome.OurPidGone, $Port, $outcome.PortReleased)
    Write-Note ("cleanup: llama-server processes before={0} after={1} left_behind={2}" -f `
            @($PreExistingPids).Count, @($current).Count, @($outcome.LeftoverPids).Count)
    if (@($outcome.LeftoverPids).Count -gt 0) {
        Write-Note ("cleanup: unexpected surviving pid(s): {0}" -f (@($outcome.LeftoverPids) -join ', '))
    }

    return $outcome
}

# ---------------------------------------------------------------------------
# 1. context
# ---------------------------------------------------------------------------

Write-Section 'context'
Write-Note "repo:  $RepoRoot"
Write-Note "pwsh:  $($PSVersionTable.PSVersion)"
Write-Note "os:    $([System.Environment]::OSVersion.VersionString)"
Write-Note "budget: startup=${StartupTimeoutSeconds}s completion=${CompletionTimeoutSeconds}s context=$ContextTokens"

# ---------------------------------------------------------------------------
# 2. environment gate - an unavailable environment is exit 3, never a pass
# ---------------------------------------------------------------------------

$attachMode = -not [string]::IsNullOrWhiteSpace($BaseUrl)

Write-Section 'environment gate'
$serverText = if ([string]::IsNullOrWhiteSpace($ServerPath)) { '<unset>' } else { $ServerPath }
$modelText  = if ([string]::IsNullOrWhiteSpace($ModelPath)) { '<unset>' } else { $ModelPath }
$baseText   = if ($attachMode) { $BaseUrl } else { '<unset>' }
Write-Note "WORLDCREATION_LLAMA_SERVER   = $serverText"
Write-Note "WORLDCREATION_MODEL_GGUF     = $modelText"
Write-Note "WORLDCREATION_LLAMA_BASE_URL = $baseText"

if ($attachMode) {
    $BaseUrl = $BaseUrl.TrimEnd('/')
    Write-Note 'attach mode: an already-running server is used; no sidecar is spawned or killed'
    if (-not $BaseUrl.StartsWith('http://', [System.StringComparison]::OrdinalIgnoreCase)) {
        Write-FailSummary -Code $ExitEnvironment -Reason 'bad-base-url' `
            -Detail "the base URL must start with http:// (loopback only): $BaseUrl"
    }
}
elseif ([string]::IsNullOrWhiteSpace($ServerPath) -or [string]::IsNullOrWhiteSpace($ModelPath)) {
    $missing = @()
    if ([string]::IsNullOrWhiteSpace($ServerPath)) { $missing += 'WORLDCREATION_LLAMA_SERVER' }
    if ([string]::IsNullOrWhiteSpace($ModelPath)) { $missing += 'WORLDCREATION_MODEL_GGUF' }
    Write-Skip -Missing $missing
}

# ---------------------------------------------------------------------------
# 3. artifacts - the two files must exist before anything is launched
# ---------------------------------------------------------------------------

Write-Section 'artifacts'

if (-not $attachMode) {
    Assert-File -Path $ServerPath -Variable 'WORLDCREATION_LLAMA_SERVER'
    Assert-File -Path $ModelPath -Variable 'WORLDCREATION_MODEL_GGUF'
    $ServerPath    = (Resolve-Path -LiteralPath $ServerPath).Path
    $ModelPath     = (Resolve-Path -LiteralPath $ModelPath).Path
    $serverItem    = Get-Item -LiteralPath $ServerPath
    $modelItem     = Get-Item -LiteralPath $ModelPath

    Write-Note "server: $ServerPath ($('{0:N0}' -f $serverItem.Length) bytes)"
    Write-Note "model:  $ModelPath ($('{0:N0}' -f $modelItem.Length) bytes)"
    Write-Note "cwd:    $(Split-Path -Path $ServerPath -Parent) (the executable's own directory: it"
    Write-Note '        loads its ggml-*.dll neighbours from there)'
}
else {
    Write-Note "attached base URL: $BaseUrl (no local executable or model required)"
}

# ---------------------------------------------------------------------------
# capture paths
# ---------------------------------------------------------------------------

if ([string]::IsNullOrWhiteSpace($LogDir)) { $LogDir = Join-Path $RepoRoot '.tmp\r7\model-e2e' }
if (-not [System.IO.Path]::IsPathRooted($LogDir)) { $LogDir = Join-Path $RepoRoot $LogDir }
New-Item -ItemType Directory -Force -Path $LogDir | Out-Null

$stamp     = (Get-Date).ToUniversalTime().ToString('yyyyMMddTHHmmssZ')
$stdoutLog = Join-Path $LogDir "llama-server-$stamp.stdout.log"
$stderrLog = Join-Path $LogDir "llama-server-$stamp.stderr.log"

# Everything below runs inside try so the finally always reaches Invoke-Cleanup.
$failureCode   = 0
$failureReason = ''
$failureDetail = ''

try {
    # -------------------------------------------------------------------
    # 4. spawn the sidecar on a free port
    # -------------------------------------------------------------------

    if (-not $attachMode) {
        Write-Section 'spawn sidecar'

        $script:Port = New-FreePort
        Write-Note "port: $($script:Port) (chosen by binding port 0 and reading it back)"

        if (Test-PortAnswers -Port $script:Port) {
            throw [ModelE2EFailure]::new($ExitAssert, 'port-already-answers',
                "port $($script:Port) already accepts connections before anything was spawned; a foreign service could answer /health and make this a false pass")
        }
        Write-Note 'pre-spawn check: nothing answers on that port'

        # Unquoted argument elements, exactly as SidecarConfig::to_args returns them; the
        # quoting below is only what Start-Process -ArgumentList (a single command line)
        # needs for a path containing spaces such as `D:\LM Moxing\...`.
        $serverArgs = @(
            '--model', (Quote-Argument -Value $ModelPath),
            '--host', '127.0.0.1',
            '--port', "$($script:Port)",
            '-c', "$ContextTokens",
            '--no-webui',
            '-ngl', '0'
        )
        Write-Note ("args: {0}" -f ($serverArgs -join ' '))
        Write-Note "stdout: $stdoutLog"
        Write-Note "stderr: $stderrLog"

        try {
            $script:SpawnedProcess = Start-Process -FilePath $ServerPath `
                -WorkingDirectory (Split-Path -Path $ServerPath -Parent) `
                -ArgumentList $serverArgs -PassThru `
                -RedirectStandardOutput $stdoutLog `
                -RedirectStandardError $stderrLog
        }
        catch {
            throw [ModelE2EFailure]::new($ExitAssert, 'spawn-failed',
                "could not start the sidecar: $(Format-OneLine $_.Exception.Message)")
        }
        Write-Note "pid: $($script:SpawnedProcess.Id)"
        $baseUrl = "http://127.0.0.1:$($script:Port)"
    }
    else {
        $baseUrl = $BaseUrl
        # Reported in the summary so an attached run says which port answered. A URL with
        # no explicit port yields the scheme default (80 for http), which is not a lie.
        $script:AttachedPort = ([System.Uri] $baseUrl).Port
        Write-Note "using $baseUrl"
    }

    $script:ResolvedExeName = if ($attachMode) { 'external' } else { Split-Path -Path $ServerPath -Leaf }

    # -------------------------------------------------------------------
    # 5. wait for /health
    # -------------------------------------------------------------------

    Write-Section 'wait for /health (200 + {"status":"ok"})'
    $startupClock = [System.Diagnostics.Stopwatch]::StartNew()
    $lastDetail   = ''
    while ($true) {
        if (-not $attachMode -and $null -ne $script:SpawnedProcess) {
            if ($script:SpawnedProcess.HasExited) {
                $exitCode = try { $script:SpawnedProcess.ExitCode } catch { '<unknown>' }
                throw [ModelE2EFailure]::new($ExitAssert, 'exited-before-ready',
                    "the sidecar exited (code $exitCode) before answering /health; stderr tail: " +
                    (Format-OneLine (Get-LogTail -Text (Get-LogText -Path $stderrLog) -Lines 12)))
            }
        }

        $probe = Get-HealthProbe -Base $baseUrl
        if ($probe.Ready) {
            $script:HealthMs = [int] $startupClock.Elapsed.TotalMilliseconds
            break
        }
        if ($probe.Detail -ne $lastDetail) {
            Write-Note ("{0,6:N1}s  not ready: {1}" -f $startupClock.Elapsed.TotalSeconds, $probe.Detail)
            $lastDetail = $probe.Detail
        }
        if ($startupClock.Elapsed.TotalSeconds -ge $StartupTimeoutSeconds) {
            $tail = if ($attachMode) { '' } else { "; stderr tail: " + (Format-OneLine (Get-LogTail -Text (Get-LogText -Path $stderrLog) -Lines 12)) }
            throw [ModelE2EFailure]::new($ExitEnvironment, 'ready-timeout',
                ("no 200 {`"status`":`"ok`"} from $baseUrl/health within ${StartupTimeoutSeconds}s" + $tail))
        }
        Start-Sleep -Milliseconds 250
    }
    $startupClock.Stop()
    Write-Note "ready after $($script:HealthMs) ms"

    # -------------------------------------------------------------------
    # 6. one schema-constrained completion
    # -------------------------------------------------------------------

    Write-Section 'schema-constrained completion'

    # The shape the caller requires, as JSON Schema. `strict` is what makes the server use
    # a grammar-constrained decoder instead of hoping the model obeys the prompt.
    $schema = @{
        type                 = 'object'
        properties           = @{
            being_id = @{ type = 'string'; minLength = 1 }
            intent   = @{ type = 'string'; enum = $IntentSet }
        }
        required             = @('being_id', 'intent')
        additionalProperties = $false
    }

    $proposalBody = @{
        max_tokens      = 64
        temperature     = 0
        seed            = 7
        response_format = @{
            type        = 'json_schema'
            json_schema = @{
                name   = 'being_intent'
                strict = $true
                schema = $schema
            }
        }
        messages        = @(
            @{ role = 'system'; content = 'You decide the next intent of exactly one being. Reply with JSON only.' },
            @{ role = 'user'; content = 'Being being-001 is hungry and standing next to a berry bush. Choose one intent.' }
        )
    }
    $proposalJson = $proposalBody | ConvertTo-Json -Depth 12

    $reply  = Invoke-ChatCompletion -Base $baseUrl -BodyJson $proposalJson -TimeoutSeconds $CompletionTimeoutSeconds
    Save-Exchange -Dir $LogDir -Name "completion-$stamp" -RequestJson $proposalJson -Reply $reply
    if ($reply.Error) {
        throw [ModelE2EFailure]::new($ExitEnvironment, 'completion-timeout',
            "the completion request failed after $($reply.Ms) ms: $($reply.Error)")
    }

    $script:CompletionMs = $reply.Ms
    $fields = Get-CompletionFields -Body $reply.Body
    if (-not $fields.Parsed) {
        throw [ModelE2EFailure]::new($ExitAssert, 'bad-reply-body',
            "http=$($reply.Status) $($fields.Error); body: $(Format-OneLine $reply.Body)")
    }
    $script:Tokens = $fields.CompletionTokens
    Write-Note "http=$($reply.Status) latency_ms=$($reply.Ms) completion_tokens=$($fields.CompletionTokens) prompt_tokens=$($fields.PromptTokens) finish_reason=$($fields.FinishReason)"
    Write-Note "content: $($fields.Content)"

    $verdict = Test-IntentReply -Status $reply.Status -Content $fields.Content `
        -CompletionTokens $fields.CompletionTokens -AllowedIntents $IntentSet
    if (-not $verdict.Accepted) {
        throw [ModelE2EFailure]::new($ExitAssert, 'reply-rejected',
            "the real reply was rejected by the product's own rule: $($verdict.Code) $($verdict.Detail)")
    }
    Write-Note "accepted: being_id=$($verdict.BeingId) intent=$($verdict.Intent)"

    # -------------------------------------------------------------------
    # 7. the empty-completion judgement, including its negative control
    # -------------------------------------------------------------------

    Write-Section 'empty-completion judgement (ModelError::EmptyCompletion)'
    Write-Note 'rule: HTTP 200 + empty (whitespace-trimmed) content OR completion_tokens == 0 is a'
    Write-Note '      failure, not a success (crates/model-client/src/types.rs, world-ai/src/proposal.rs)'

    # (a) the real reply, judged again through the same function: proves the rule does not
    #     reject good traffic.
    $realVerdict = Test-IntentReply -Status $reply.Status -Content $fields.Content `
        -CompletionTokens $fields.CompletionTokens -AllowedIntents $IntentSet

    # (b) the control: a genuine 200 over loopback HTTP carrying an empty completion.
    $control = Invoke-EmptyCompletionControl -TimeoutSeconds 15
    Save-Exchange -Dir $LogDir -Name "control-$stamp" -RequestJson '(stub: request drained, not recorded)' -Reply $control
    if ($control.Error) {
        throw [ModelE2EFailure]::new($ExitAssert, 'empty-control-failed',
            "the empty-completion control peer failed: $($control.Error)")
    }
    $controlFields  = Get-CompletionFields -Body $control.Body
    $controlVerdict = Test-IntentReply -Status $control.Status -Content $controlFields.Content `
        -CompletionTokens $controlFields.CompletionTokens -AllowedIntents $IntentSet

    # (c) whitespace-only content with a non-zero token count: the other half of the same
    #     rule (text.trim().is_empty() || completion_tokens == 0). Synthetic by nature -
    #     no real decoder emits only spaces - so it is judged offline and labelled so.
    $blankVerdict = Test-IntentReply -Status 200 -Content '   ' -CompletionTokens 5 -AllowedIntents $IntentSet

    # (d) a truncated reply from the real server: `max_tokens = 1` cannot finish the JSON,
    #     and this is what proves truncation is rejected by the parse/schema rules even
    #     though it is not "empty" (it has one token).
    $truncatedBody = ($proposalBody.Clone())
    $truncatedBody['max_tokens'] = 1
    $truncatedJson = $truncatedBody | ConvertTo-Json -Depth 12
    $truncated     = Invoke-ChatCompletion -Base $baseUrl -BodyJson $truncatedJson -TimeoutSeconds $CompletionTimeoutSeconds
    Save-Exchange -Dir $LogDir -Name "truncated-$stamp" -RequestJson $truncatedJson -Reply $truncated
    $truncatedFields = Get-CompletionFields -Body $truncated.Body
    $truncatedVerdict = Test-IntentReply -Status $truncated.Status -Content $truncatedFields.Content `
        -CompletionTokens $truncatedFields.CompletionTokens -AllowedIntents $IntentSet

    Write-Note ''
    Write-Note ("{0,-44} {1,-4} {2,-5} {3,-9} {4}" -f 'case', 'http', 'tok', 'content', 'verdict')
    Write-Note ("{0,-44} {1,-4} {2,-5} {3,-9} {4}" -f 'real reply (llama-server)', $reply.Status,
        $fields.CompletionTokens, $fields.Content.Length,
        $(if ($realVerdict.Accepted) { "ACCEPTED intent=$($realVerdict.Intent)" } else { $realVerdict.Code }))
    Write-Note ("{0,-44} {1,-4} {2,-5} {3,-9} {4}" -f 'control peer: 200 + empty + 0 tokens', $control.Status,
        $controlFields.CompletionTokens, $controlFields.Content.Length, $controlVerdict.Code)
    Write-Note ("{0,-44} {1,-4} {2,-5} {3,-9} {4}" -f 'synthetic: whitespace content, 5 tokens', 200,
        5, 3, $blankVerdict.Code)
    Write-Note ("{0,-44} {1,-4} {2,-5} {3,-9} {4}" -f 'real reply with max_tokens=1 (truncated)', $truncated.Status,
        $truncatedFields.CompletionTokens, $truncatedFields.Content.Length, $truncatedVerdict.Code)
    Write-Note ''

    if (-not $realVerdict.Accepted) {
        throw [ModelE2EFailure]::new($ExitAssert, 'judgement-rejects-good-reply',
            "the judge rejected the real reply, so it is unusable: $($realVerdict.Code)")
    }
    if ($controlVerdict.Code -ne 'MODEL_EMPTY_COMPLETION') {
        throw [ModelE2EFailure]::new($ExitAssert, 'empty-control-not-detected',
            "HTTP 200 with empty content and completion_tokens=0 was judged '$($controlVerdict.Code)' instead of MODEL_EMPTY_COMPLETION; such a reply could be mistaken for success")
    }
    if ($blankVerdict.Code -ne 'MODEL_EMPTY_COMPLETION') {
        throw [ModelE2EFailure]::new($ExitAssert, 'whitespace-not-detected',
            "whitespace-only content was judged '$($blankVerdict.Code)' instead of MODEL_EMPTY_COMPLETION")
    }
    if ($truncatedVerdict.Accepted) {
        throw [ModelE2EFailure]::new($ExitAssert, 'truncated-reply-accepted',
            'a reply truncated by max_tokens=1 was accepted as a complete intent proposal')
    }

    Write-Note 'result: 200 + empty content + completion_tokens=0 => MODEL_EMPTY_COMPLETION => FAILURE'
    Write-Note ("result: truncated reply => {0} => FAILURE (caught by parse/schema, not by the empty rule)" -f $truncatedVerdict.Code)
}
catch {
    if ($_.Exception -is [ModelE2EFailure]) {
        $failureCode   = $_.Exception.ExitCode
        $failureReason = $_.Exception.Reason
        $failureDetail = Format-OneLine $_.Exception.Detail
    }
    else {
        $failureCode   = $ExitAssert
        $failureReason = 'unhandled-error'
        $failureDetail = Format-OneLine $_.Exception.Message
    }
    Write-Host ''
    Write-Host "FAIL: $failureReason - $failureDetail" -ForegroundColor Red
}
finally {
    Write-Section 'cleanup'
    $preExisting = @()
    try {
        # `llama-server` processes that predate this run (LM Studio often owns one) are not
        # ours and must survive untouched.
        $preExisting = @(Get-Process -Name 'llama-server' -ErrorAction SilentlyContinue |
            Where-Object { $null -eq $script:SpawnedProcess -or $_.Id -ne $script:SpawnedProcess.Id } |
            ForEach-Object { $_.Id })
        $script:Cleanup = Invoke-Cleanup -Process $script:SpawnedProcess -Port $script:Port `
            -AttachMode $attachMode -PreExistingPids $preExisting
    }
    catch {
        $script:Cleanup = [pscustomobject]@{
            Mode = if ($attachMode) { 'attach' } else { 'spawn' }
            Killed = $false; OurPid = 0; OurPidGone = $false
            PortReleased = $false; LeftoverPids = @()
        }
        Write-Host "FAIL: cleanup itself failed: $(Format-OneLine $_.Exception.Message)" -ForegroundColor Red
        if ($failureCode -eq 0) {
            $failureCode   = $ExitAssert
            $failureReason = 'cleanup-failed'
            $failureDetail = Format-OneLine $_.Exception.Message
        }
    }
}

# ---------------------------------------------------------------------------
# 8. cleanup is part of the verdict
# ---------------------------------------------------------------------------

if ($failureCode -eq 0 -and -not $attachMode) {
    if (-not $script:Cleanup.OurPidGone) {
        $failureCode   = $ExitAssert
        $failureReason = 'server-not-killed'
        $failureDetail = "pid $($script:Cleanup.OurPid) is still running after Stop-Process -Force"
    }
    elseif (-not $script:Cleanup.PortReleased) {
        $failureCode   = $ExitAssert
        $failureReason = 'port-not-released'
        $failureDetail = "port $($script:Port) is still bound after the server was killed"
    }
    elseif (@($script:Cleanup.LeftoverPids).Count -gt 0) {
        $failureCode   = $ExitAssert
        $failureReason = 'leftover-process'
        $failureDetail = "unexpected llama-server pid(s) survive: $((@($script:Cleanup.LeftoverPids)) -join ', ')"
    }
}

# ---------------------------------------------------------------------------
# 9. summary - exactly one line, and it is the last one
# ---------------------------------------------------------------------------

$healthText     = if ($null -eq $script:HealthMs) { '-' } else { [string] $script:HealthMs }
$completionText = if ($null -eq $script:CompletionMs) { '-' } else { [string] $script:CompletionMs }
$tokensText     = if ($null -eq $script:Tokens) { '-' } else { [string] $script:Tokens }
$exeText        = if ([string]::IsNullOrWhiteSpace($script:ResolvedExeName)) { '-' } else { $script:ResolvedExeName }
$modeText       = if ($attachMode) { 'attach' } else { 'spawn' }

Write-Section 'summary'

if ($failureCode -ne 0) {
    $extra = @(
        "mode=$modeText"
        "reason=$failureReason"
        "detail='$($failureDetail)'"
    )
    Write-Host ''
    Write-Host (Format-SummaryLine -Verdict 'FAIL' -Code $failureCode -Exe $exeText -HealthMs $healthText `
            -CompletionMs $completionText -Tokens $tokensText -Extra $extra) -ForegroundColor Red
    exit $failureCode
}

$cleanupText = if ($attachMode) { 'not-ours' } else { "port-released=$($script:Cleanup.PortReleased)" }
$portText    = if ($attachMode) { [string] $script:AttachedPort } else { [string] $script:Port }
$passExtra = @(
    "mode=$modeText"
    "port=$portText"
    'empty_completion=200+empty+0-rejected'
    "cleanup=$cleanupText"
)

Write-Note 'proved: a real llama-server answered /health 200 with {"status":"ok"}, one strict'
Write-Note '        json_schema completion returned a parseable {being_id,intent} reply inside the'
Write-Note '        enum, and the empty-completion rule rejected HTTP 200 + empty + 0 tokens.'
if ($attachMode) {
    Write-Note '        (attach mode: the executable, the .gguf and the port were not chosen by this'
    Write-Note '        script, and nothing was started or stopped.)'
}
else {
    Write-Note '        (spawn mode: the executable and the .gguf existed, the port was free before'
    Write-Note '        launch, and the spawned server was killed by PID with its port released.)'
}
Write-Note 'not proved: proposal quality, latency budget (P5), replay determinism, GPU paths, or'
Write-Note '            any behaviour of app-api/world-ai around this port (see tests/model/README.md).'

Write-Host ''
Write-Host (Format-SummaryLine -Verdict 'PASS' -Code $ExitPass -Exe $exeText -HealthMs $healthText `
        -CompletionMs $completionText -Tokens $tokensText -Extra $passExtra) -ForegroundColor Green
exit $ExitPass