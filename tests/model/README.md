# Model E2E test (real llama-server sidecar)

`run-model-e2e.ps1` drives the **real** `llama-server` sidecar and asserts that one
schema-constrained intent proposal comes back usable. This is the acceptance command named
by `jobs/JOB-0005-model-sidecar/contract.md` §6 (`pwsh -File tests/model/run-model-e2e.ps1`).

It is deliberately not a component test. Nothing here parses a mock response, stubs the
transport, or asserts on a recorded fixture; the only stub in the file is the *negative
control* for the empty-completion rule (below), and its output says so.

Run it with:

```powershell
# the two environment variables are the crate's own discovery tier 2
$env:WORLDCREATION_LLAMA_SERVER = 'C:\models\llama-server\llama-server.exe'
$env:WORLDCREATION_MODEL_GGUF   = 'C:\models\llama-3.2-1b-instruct-q8_0.gguf'
pwsh -NoProfile -File tests/model/run-model-e2e.ps1

# a slower machine / a bigger model: enlarge the budgets, never the assertions
pwsh -NoProfile -File tests/model/run-model-e2e.ps1 -CompletionTimeoutSeconds 300

# attach to a server somebody else already started (spawns nothing, kills nothing)
pwsh -NoProfile -File tests/model/run-model-e2e.ps1 -BaseUrl http://127.0.0.1:18080
```

## Environment gate: a missing model is exit 3, never a PASS

If `WORLDCREATION_LLAMA_SERVER` and `WORLDCREATION_MODEL_GGUF` are not **both** set, the
script prints exactly

```
SKIPPED: WORLDCREATION_LLAMA_SERVER and WORLDCREATION_MODEL_GGUF must both be set
```

and exits **3**. That is the contract's code for "this environment cannot support the
test": CI without weights, or a laptop without a `.gguf`, must not look like a green model
pipeline. The same code is used when the spawned server never becomes ready inside
`-StartupTimeoutSeconds`, or when a request times out, because both mean the environment
did not answer — not that the product is wrong.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | PASS — every assertion below held in this run |
| 1 | an assertion failed (bad reply, rejected reply, empty completion accepted, server not killed, port still bound, leftover process) |
| 2 | a required artifact is missing — the executable or the `.gguf` named by the environment is not a file |
| 3 | the environment is unavailable — the gate above, the server never became ready, or a call timed out |

There is no exit 4 here: this script has no build step to go stale (`tests/smoke` uses 4
for exactly that reason). Exit 3 is never a pass, and no failure branch falls back to 0.

## What it proves (measured, per run)

A PASS means every one of these happened in that run:

1. **The artifact pair existed** — the executable and the `.gguf` from the environment were
   files on disk (exit 2 otherwise), and the port chosen was **free before anything was
   launched**. The port comes from binding `127.0.0.1:0` and reading the assigned port
   back, never from the crate's default `18080`: a foreign service once answered `18080`
   `/health` and produced a false pass, which is why `18080` is explicitly excluded too.
2. **The sidecar answered its real health probe** — `GET /health` returned `200` **and** a
   body whose `status` is `ok`, polled until it does (a llama-server answers `503
   {"error":{"message":"Loading model"...}}` while it loads, so a 200 alone is not enough).
   The launch vector is the crate's own (`crates/model-client/src/sidecar.rs`,
   `SidecarConfig::to_args`): `--model <gguf> --host 127.0.0.1 --port <free port> -c 4096
   --no-webui -ngl 0`, with the child's working directory set to the directory holding the
   executable, because `llama-server` loads its ~90 `ggml-*.dll` neighbours from there.
   `-ngl 0` keeps the run on CPU, so a machine without a usable GPU can still run it.
3. **One constrained completion was usable** — `POST /v1/chat/completions` with
   `response_format: {type: json_schema, json_schema: {name, strict: true, schema}}`
   requiring `{being_id: string(minLength 1), intent: enum(Idle|Forage|Rest|Move|Socialize)}`
   returned `200`; `message.content` parsed as JSON; `being_id` was non-empty; `intent` was
   inside the enum. The measured latency and `usage.completion_tokens` are printed and
   carried in the summary line.
4. **The empty-completion judgement rejected the exact shape it exists for** — see below.
5. **The server it started is gone** — `Stop-Process -Force` by the pid it spawned, then
   the port is asserted free and no unexpected `llama-server` process is left behind. This
   runs from `finally`, so it also happens on a failing run: a failed assertion must not
   leak a 1.3 GB model into the next test run. In attach mode nothing is started, so
   nothing is stopped and no cleanup claim is made.

## The empty-completion judgement (the bug this file guards)

`ModelError::EmptyCompletion` (`crates/model-client/src/types.rs`) and
`world-ai/src/proposal.rs` both treat **`HTTP 200` + empty (trimmed) text, or
`completion_tokens == 0`**, as a *failure*. It is not a warning: treating an empty proposal
as a valid one is how the world kept ticking on nothing while every gate stayed green. The
shape is real — the Anthropic channel produces it when a hidden chain of thought eats the
whole token budget (`crates/model-client/src/anthropic.rs`).

A live llama-server cannot be made to emit that shape on demand (`max_tokens: 0` still
returns one token), so the script judges four cases in one run:

| Case | Source | Expected verdict |
|---|---|---|
| real reply | the spawned `llama-server` | `ACCEPTED` (intent inside the enum) |
| `200` + `content:""` + `completion_tokens:0` | a labelled loopback control peer | `MODEL_EMPTY_COMPLETION` |
| `200` + whitespace content + 5 tokens | synthetic (judged offline) | `MODEL_EMPTY_COMPLETION` |
| real reply truncated by `max_tokens: 1` | the spawned `llama-server` | `MODEL_BAD_RESPONSE` (parse/schema, not the empty rule) |

The control peer is a real socket on `127.0.0.1` that answers a genuine `200` with that
body, so the rule is exercised over the wire rather than against a hand-built object. If
the rule ever stops rejecting that shape, the run fails with `empty-control-not-detected` —
it does not quietly pass.

## What it does NOT prove

- **Proposal quality or determinism.** One reply shaped correctly says nothing about
  whether the intent is *right*, or whether the same world state replayed gives the same
  answer.
- **A latency budget.** No P5 assertion is made. On this machine's CPU path the same
  request was measured between **1.8 s and 15.2 s** (the slow runs happened under load;
  the request itself reported 140-835 ms per token). The JOB-0005 contract §8 records
  2138 ms for 45+16 tokens, so docs/10's "single proposal P95 ≤ 2 s" does **not** hold on
  CPU. The script reports the numbers instead of asserting them.
- **GPU paths.** `-ngl 0` is deliberate; CUDA offload, its DLLs and its numerics are
  untouched.
- **The crate's discovery tiers 1 and 3.** The script passes the paths explicitly (tier 2
  via the environment). Tier 3 (`<data_dir>/models/llama-server/...`) and the explicit
  constructor argument are `crates/model-client`'s own unit territory, not this file's.
- **Any `app-api` / `world-ai` wiring.** This script talks to the sidecar over HTTP with its
  own client. It does not run a real proposal through the product's port, so it cannot
  prove that the caller builds the same request or handles `EmptyCompletion` correctly.
- **Attach mode as a spawn proof.** A `mode=attach` PASS carries
  `cleanup=not-ours` and never claims that this repository can start a sidecar.

## Logs and cleanup of the log directory

Each run writes, under `-LogDir` (default `<repo>/.tmp/r7/model-e2e`):

- `llama-server-<stamp>.stdout.log` / `.stderr.log` — the child's output; on a startup
  failure its stderr tail is quoted in the FAIL line, because llama-server explains itself
  there (missing DLL, bad `--model`, port in use).
- `completion-<stamp>.request.json` / `.reply.json` / `.meta.txt` — the request as sent,
  the reply as received (`http=`, `ms=`, `error=`). This is what makes a failure
  diagnosable after the process is gone.
- `truncated-<stamp>.*` and `control-<stamp>.*` — the two judgement cases that are not the
  happy path.

The directory is inside `.tmp/`, which is already untracked; nothing here is a source
artifact.

## Notes for maintainers

- **One-element JSON arrays are not arrays in PowerShell.** `ConvertFrom-Json` hands back a
  bare object for `"choices": [ {...} ]` once it passes through a function's return
  pipeline, so `-is [array]` is the wrong test; the parser wraps whatever arrives instead.
  This bug made a perfectly good reply look like "the reply has no choices[0]".
- **`Start-Process -ArgumentList` builds one command line**, unlike
  `std::process::Command::args` which quotes once. A `.gguf` path containing a space (the
  real weights on this machine live under `D:\LM Moxing\...`) must carry its own quotes or
  the child receives it split in two.
- **`ConvertFrom-Json` under `Set-StrictMode -Version Latest`** errors on a missing
  property, so every wire field is read through a property-collection lookup that returns
  `$null` instead.