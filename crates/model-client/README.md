# model-client

The single door to a language model. Everything in the world that wants an LLM
goes through [`ModelPort`], never through HTTP directly, so the whole simulation
can be run with a scripted model and no network.

Frozen by `jobs/JOB-0005-model-sidecar/contract.md` §4.3/§5. This crate owns the
wire format, the deadline/cancel semantics, and the error taxonomy.

## Layout

| File | What lives there |
| --- | --- |
| `src/types.rs` | The DTOs: `ModelRequest`, `ModelResponse`, `ModelError`, `ModelHealth`, … (frozen by contract) |
| `src/port.rs` | `ModelPort` trait and `CancelToken` |
| `src/llama.rs` | `LlamaServerPort` — the real `llama-server` adapter, plus the three pure wire functions |
| `src/mock.rs` | `MockModelPort` — scripted, deterministic, no network |
| `src/sidecar.rs` | Supervision of the `llama-server` child process (separate unit) |

`src/lib.rs` re-exports the DTOs, `ModelPort` and `CancelToken`, but not
`LlamaServerPort` or `MockModelPort`: construct those from their modules,
`model_client::llama::LlamaServerPort` and `model_client::mock::MockModelPort`.

## The two endpoints

The adapter talks to exactly two URLs and nothing else:

* `POST {base}/v1/chat/completions` — one non-streaming completion.
* `GET {base}/health` — the liveness probe behind `health()`.

`{base}` is normalised (trailing slashes trimmed), so
`LlamaServerPort::new("http://127.0.0.1:18080/", model)` is fine.

### Request mapping

| `ModelRequest` | On the wire |
| --- | --- |
| `model` (empty) | replaced by the port's `default_model` |
| `messages` | `[{"role","content"}]`, role as `system`/`user`/`assistant` |
| `sampling.temperature_milli` | `temperature`: fixed point → float (`0` → `0.0`) |
| `sampling.top_p_milli` | `top_p`: fixed point → float (`1000` → `1.0`) |
| `sampling.max_tokens` | `max_tokens` |
| `sampling.seed` | `seed`, omitted when `None` |
| `json_schema` | `response_format: {"type":"json_schema","json_schema":{"name","schema","strict"}}`, omitted when `None` |
| — | `"stream": false` always (v1 never streams) |
| `request_id`, `timeout_ms`, `priority`, `metadata` | **never sent**: our bookkeeping, not the model's business |

The `response_format` nesting is load-bearing and was verified against a real
`llama-server` (0.4.1-dev, b49650a): `strict` sits *inside* `json_schema`, beside
`name` and `schema`. Flattening it silently loses the grammar constraint.

### Reply mapping

* `choices[0].message.content` → `text`; a missing or `null` content is `""`
  (a constrained decoder may legitimately produce an empty string).
* `finish_reason`: `"stop"` or absent → `Stop`, `"length"` → `Length`, anything
  else (e.g. `"content_filter"`) → `Error`, so a truncated reply is never
  mistaken for a clean stop.
* `usage` → `usage`; if the backend omits it, both counts are `0` rather than
  failing a perfectly good reply.
* `model` → `model_id`; if the backend does not say, the requested model is used.
* `request_id` ← the request's id, `config_id` = `"{requested model}@{base}"`,
  `latency` = wall time of the whole exchange. Non-streaming has no separate
  first-token moment, so **`ttft_ms` equals `total_ms`**; `enqueue_ms` is `0`
  (queueing happens above this crate and would be a lie measured here).
* A 200 whose body carries `{"error": {…}}` is `BadResponse`, quoting the
  server's own `message`.

The three mapping functions are pure and public — `build_body`,
`parse_chat_response`, `parse_health` — so the format is pinned by unit tests and
the socket tests only have to prove plumbing.

## Deadlines, cancellation, errors

`complete` never retries. `ModelError::is_retryable()` is the *caller's*
criterion; only the caller knows the tick budget. The port just says what
happened.

| Situation | `ModelError` |
| --- | --- |
| Request deadline expired | `Timeout { limit_ms }` (the limit actually applied) |
| Cancel token fired | `Cancelled` |
| Connection refused / DNS / TLS | `Unavailable { detail }` |
| Non-2xx reply | `Http { status, detail }` (body quoted, truncated) |
| 2xx but unparseable / not a completion | `BadResponse { detail }` |

* The effective deadline is `min(request.timeout_ms, cap)` where the cap comes
  from `with_timeout(ms)`. `timeout_ms == 0` means "use the default" (20 s), not
  "give up at once".
* Cancellation is checked with a `biased` `tokio::select!` *before* the deadline,
  so a call that is both cancelled and late reports `Cancelled`. `CancelToken` is
  a bare atomic with no waker (frozen in `port.rs`), so it is polled with a
  1 → 8 ms backoff: prompt, but not a spinning core.
* `health()` never panics and never hangs: 2 s connect timeout, 2 s overall. Any
  failure is `ModelHealth::down(reason)`. Only `200 {"status":"ok"}` is
  `ready: true`.
* `LlamaServerPort::new` is infallible by contract: a bad base URL or an
  unbuildable HTTP client is remembered and reported as `Unavailable` /
  `ModelHealth::down` on every call. `try_new` returns `ConfigError::BadUrl`
  instead, for hosts that want to log it once at startup.

## The mock

`MockModelPort` is a queue of scripted outcomes consumed in call order, with
every request it saw kept in `calls()`. An exhausted script is
`Unavailable` with a reason, never a panic.

`MockModelPort::with_pending()` (or a single `MockStep::Pending` in a script) is
a model that never answers: the call parks on the cancel token and returns
`Cancelled` when it fires, ignoring `timeout_ms` on purpose — a stuck model is
stuck, not slow. That is the fixture for "a stuck model does not stall the tick".

## Testing

```text
cargo test -p model-client --all-targets
```

| Test file | Proves |
| --- | --- |
| `tests/wire_functions.rs` | The pure mapping: exact body, `response_format` shape, length/unknown finish reason, empty text, null content, missing usage, missing/empty `choices`, non-JSON and error-shaped bodies, health bodies |
| `tests/http_transport.rs` | Real HTTP/1.1 over loopback against a `std::net::TcpListener`: round trip, 500 → `Http`, health, dead port is fast and `ready:false`, cancel beats the deadline, timeout, `with_timeout` cap, bad URLs |
| `tests/mock_port.rs` | Scripting, exhaustion, verbatim scripted failures, `with_pending` → `Cancelled`, health |
| `tests/real_model.rs` | Optional end-to-end run against a real server (env-gated, see below) |

### The env-gated real-model test

It never spawns a process — supervision belongs to the sidecar crate. Set:

| Variable | Meaning |
| --- | --- |
| `WORLDCREATION_LLAMA_SERVER` | Path to `llama-server.exe` (marks "a real server exists") |
| `WORLDCREATION_MODEL_GGUF` | Path to the `.gguf` weights |
| `WORLDCREATION_LLAMA_BASE_URL` | URL of a server **you** started, e.g. `http://127.0.0.1:18099` |

Both marker variables must be set or the test skips with an explicit
`SKIPPED: …` line. If they are set but `WORLDCREATION_LLAMA_BASE_URL` is not, it
also skips with a message saying so — it never passes silently.

Measured on 2026-11-16 (CPU only, `-ngl 0`, Llama-3.2-1B-Instruct-Q8_0):

```text
health attempt 3 -> 200 {"status":"ok"} at 5470 ms   (model load)
real reply after 1343 ms: {"action": "rest"} (prompt 48 + completion 9 tokens, finish Stop)
```

## Deliberate limitations

* No streaming, no retries, no batch endpoints (contract §4.3).
* `config_id` uses the *requested* model, not the reply's `model` field; the
  contract writes `"{model}@{base_url}"` without saying which, and the requested
  one is what identifies the configuration we asked for.
* Cancellation needs a Tokio time driver (any `#[tokio::test]` has one) because
  the token has no waker.

## The Anthropic Messages adapter (contract §4.8)

`src/anthropic.rs` adds `AnthropicMessagesPort`, the second `ModelPort`. Everything
above describes the `llama-server` adapter; unless stated otherwise it does not
apply here. This channel is a hosted endpoint, differs from the OpenAI shape in the
body, and has one failure mode that must be judged rather than parsed.

### The endpoint and the private switch

* Exactly one URL: `POST {base}/v1/messages`, with `x-api-key` and
  `anthropic-version: 2023-06-01`. No health probe (see limitations).
* The key comes from `WORLDCREATION_MODEL_API_KEY` and from nowhere else — there is
  no constructor argument, builder or config field for it. It never appears in a
  log line, an error message, a fixture or `Debug` (the impl is hand-written and
  prints `<redacted>`), and configured URLs are stripped of userinfo and query
  before they are remembered, so no error this adapter produces can echo a
  credential.
* The body always carries `thinking: {"type":"disabled"}`. That switch is private to
  this provider: with thinking on, the upstream spends the whole `max_tokens`
  budget on a hidden chain of thought and returns **HTTP 200 with an empty text
  block and `usage.output_tokens == 0`** (measured 20/20; 12/12 valid after the
  switch). The field lives only in `anthropic.rs` — never in `ModelRequest`, never in
  the `llama-server` body, where an unknown field is rejected or silently ignored.

### Request and reply mapping

| `ModelRequest` | On the wire |
| --- | --- |
| `model` (empty) | replaced by the port's `default_model` |
| `messages`, `ChatRole::System` | lifted into the top-level `system` string, joined by blank lines |
| `messages`, user/assistant | `[{"role","content":[{"type":"text","text"}]}]` |
| `sampling.temperature_milli` / `top_p_milli` | `temperature` / `top_p`, fixed point → float, **clamped to `0..=1`** (Anthropic's range; the DTO allows up to 2.0 for llama.cpp) |
| `sampling.max_tokens` | `max_tokens` |
| `sampling.seed` | ignored: the Messages protocol has no seed field |
| `json_schema` | ignored *without failing*; no `tools`, no `tool_choice`, no `response_format` — structured output is not dependable on this channel |
| `request_id`, `timeout_ms`, `priority`, `metadata` | never sent |
| — | `thinking: {"type":"disabled"}` always |

On the way back, only `content[].text` is the answer: a `thinking` block is
skipped, never pasted into a proposal. `usage` is read from `input_tokens` /
`output_tokens` only; the extra `billing_usage` object and any other unknown field
are ignored. `stop_reason` maps `end_turn`/`stop_sequence` → `Stop`,
`max_tokens` → `Length`, anything else → `Error`. `model` → `model_id` (the
requested model when the reply names none), `config_id` =
`"anthropic-messages@{base}"`.

### The empty completion

A `200` whose text is empty after trimming **or** whose `output_tokens` is `0` is
`ModelError::EmptyCompletion { model_id, finish_reason }`, and
`is_retryable()` is `false`: retrying the same call would burn the budget the same
way. This is the whole point of the adapter. Without it the hidden-thought failure
looks like a model that answered with an empty proposal, and every gate stays
green while the world stops thinking.

| Situation | `ModelError` |
| --- | --- |
| Deadline expired | `Timeout { limit_ms }` |
| Cancel token fired | `Cancelled` |
| Connection refused / DNS / TLS | `Unavailable { detail }` |
| Non-2xx, **including 403 for an unknown model** | `Http { status, detail }`, `detail` = `error.message` (else the first 240 chars of the body) |
| `200` + empty text or `output_tokens == 0` | `EmptyCompletion` (not retryable) |
| `200` but not a completion (bad JSON, no `content`, an `error` object) | `BadResponse { detail }` |

`health()` is configuration-only: usable base URL, buildable client, a key is
present. It never calls the endpoint — that would spend tokens and can legitimately
answer with an empty completion. The detail string says so, so nobody reads
`ready: true` as "the provider is up".

### Testing this adapter

| Test file | Proves |
| --- | --- |
| `tests/anthropic_wire.rs` | The pure functions: `thinking` present, system lifting, no tool plumbing, sampling clamp, seed dropped, text/usage/stop-reason decoding, `billing_usage` ignored, thinking blocks skipped, empty text and `output_tokens == 0` → `EmptyCompletion`, missing `stop_reason` without panicking, 403 → `Http`, 240-char truncation, key absent from `Debug`, no-key → `Unavailable` |
| `tests/anthropic_transport.rs` | Real HTTP/1.1 over loopback: `POST /v1/messages`, `x-api-key` + `anthropic-version` headers, `thinking` on the wire, `config_id` shape, 403 over the socket, empty completion over the socket, malformed body, `Debug` redaction, URL sanitisation, cancel |
| `tests/anthropic_real.rs` | One live call, `#[ignore]`d and env-gated on `WORLDCREATION_MODEL_API_KEY` **and** `WORLDCREATION_ANTHROPIC_BASE_URL` (optional `WORLDCREATION_ANTHROPIC_MODEL`) |

The real test exits **3** when the gate is closed, after printing `SKIPPED: …`. It
is `#[ignore]`d so that `cargo test --all-targets` stays green without credentials:
run it deliberately with

```text
cargo test -p model-client --test anthropic_real -- --ignored --nocapture
```

### Deliberate limitations and contract ambiguities

* **`FinishReason::Unknown` does not exist.** §4.8 says a missing `stop_reason` maps
  to `FinishReason::Unknown`; the frozen enum in `types.rs` has no such variant, so
  the adapter maps it to `Error` (never panics). This also means every reply from
  the measured endpoint reports `Error`, because it omits `stop_reason` entirely.
* `is_availability()` stays `false` for `EmptyCompletion`: the provider is
  reachable, this is a content defect, not an outage — so a host that flips to
  "degraded" on availability errors will not do so here.
* No liveness probe exists in the contract, so `health()` is configuration-only.
* `temperature`/`top_p` above 1.0 are clamped instead of rejected, and `seed` is
  dropped; a caller that needs a seed cannot have one on this channel.
* No tools, no structured output, no streaming, no retries.
* The workspace builds `reqwest` with `rustls-tls` (webpki roots), so an `https`
  endpoint needs no system certificate store. That backend was **not** exercised
  against the hosted endpoint in this change: no credentials were available, so the
  live path is unverified (see the JOB-0005 report).