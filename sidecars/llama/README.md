# `llama-server` sidecar

The language model runs as a **child process**, not inside the game: `llama-server`
exposes an OpenAI-compatible HTTP API, and `crates/model-client` talks to it while
`crates/app-api` owns its lifecycle. This directory records *what* that process is
expected to be. **Nothing here is committed except this README and
`manifest.json`**: the executable and the weights are large third-party binaries
and are installed per machine, not checked in.

## Where the files go

Both paths are relative to the application's data directory (`data_dir`), which is
the only place the loader looks on its own:

```text
<data_dir>/
  models/
    llama-server/
      llama-server.exe        <- the server binary
      *.dll                   <- every DLL shipped beside it (90-odd in practice)
    <exactly one>.gguf        <- the weights; two or more is ambiguous and refused
```

Put **only one `.gguf` directly inside `models/`**. The loader does not guess which
of several models is meant: with two it reports "not found" rather than silently
running the wrong one, and a hint is to move extras into a subdirectory.

The binary's **working directory must be the directory that holds it**. It loads
`ggml-cuda.dll` and the per-architecture `ggml-cpu-*.dll` from beside itself, so
copying the `.exe` away from its DLLs turns into an exit-before-ready with a
`ggml` load error in `llama-server.stderr.log`. `SidecarHandle::spawn` sets that
working directory itself; a human starting the server by hand has to `cd` there.

## Where to obtain them

* **Executable:** a Windows `llama.cpp` release for `llama-server` (for example
  the `llama-b<build>-bin-win-*-x64.zip` assets on the upstream `ggml-org/llama.cpp`
  releases page). Unpack the whole archive: the DLLs are part of it.
* **Weights:** any single-file `.gguf` chat model. The one measured here is
  `Llama-3.2-1B-Instruct-Q8_0-GGUF` / `llama-3.2-1b-instruct-q8_0.gguf`, small
  enough to answer on CPU when GPU offload is unavailable.

## Which version we test against

Measured on 2026-11-16:

| | |
|---|---|
| `llama-server --version` | `0.4.1-dev` (`b49650a`) |
| Platform | Windows x64, ~90 DLLs beside the executable |
| Model | `llama-3.2-1b-instruct-q8_0.gguf` (path contained a space) |
| CPU-only (`-ngl 0`) | `/health` answered `200` in ~1 s; a schema-constrained chat completion took 2138 ms |

That number is the honest CPU floor for a tiny model; it is why the AI panel is
asynchronous and why a missing sidecar is treated as *degraded*, never as a crash.

## Overrides

Discovery tries three tiers, first complete pair wins:

1. explicit paths supplied by the caller (the user's own settings);
2. the environment:

   | Variable | Meaning |
   |---|---|
   | `WORLDCREATION_LLAMA_SERVER` | absolute or relative path to `llama-server.exe` |
   | `WORLDCREATION_MODEL_GGUF` | absolute or relative path to the `.gguf` file |

3. `<data_dir>/models/llama-server/llama-server.exe` plus the single
   `<data_dir>/models/*.gguf`.

A tier wins only when it supplies **both** halves and both files exist, so a stale
environment variable cannot hide a perfectly good data directory. If none of the
three applies, the sidecar is simply absent: AI features are reported as
unavailable and the rest of the game runs normally.

## What the process is started with

Fixed, in this order (see `crates/model-client/src/sidecar.rs`):

```text
--model <model_path> --host <host> --port <port> -c <context_tokens> --no-webui
[-ngl <layers>] [-t <threads>] <extra arguments, verbatim>
```

* `--host` defaults to `127.0.0.1` and `--port` to `18080`; **the server must stay
  on loopback**, because it has no authentication and a world is not a service.
* `--no-webui` is always passed: the bundled browser UI is never used.
* `-ngl` is passed only when a layer count is configured; on a machine without a
  usable CUDA device `-ngl 0` is the safe choice.
* `-t` is passed only when a thread count is configured.
* Endpoints used: `GET /health` (readiness) and `POST /v1/chat/completions`
  (inference).

## Quoting

Arguments are handed to the child **without a shell**, one array element each, so a
model path containing spaces (like the one measured above) needs no escaping at
all. Quoting is only relevant when a human copies the printed command line into
PowerShell or `cmd.exe`.

## Safety checks before the child starts

`SidecarHandle::spawn` refuses two configurations instead of starting a process
that would silently misbehave:

* **A non-loopback `--host`.** Only `127.0.0.1`, `::1` and `localhost` are
  accepted. The server has no authentication, so `--host 0.0.0.0` would publish
  the model to the network; that is a `SidecarError::Spawn`, never a warning.
* **A port somebody else already serves.** The handle binds `{host}:{port}` and
  releases it again *before* spawning. If the bind fails, the port belongs to
  another process — possibly a stale `llama-server` — and the spawn fails with a
  `SidecarError::Spawn` naming the port. Adopting a stranger's server would report
  an AI that this handle does not control as ready.

After a probe answers `200`, the child is checked once more: a 200 that arrives
while the child is dying (or after it died) is not readiness, because the answer
then came from a half-open kernel buffer or from a different process.

## Running the real sidecar test

The test that starts a real server is marked `#[ignore]`, so an ordinary
`cargo test -p model-client` does not claim to have verified it. Run it
explicitly with both variables set:

```powershell
$env:WORLDCREATION_LLAMA_SERVER = '<data_dir>\models\llama-server\llama-server.exe'
$env:WORLDCREATION_MODEL_GGUF   = '<data_dir>\models\llama-3.2-1b-instruct-q8_0.gguf'
cargo test -p model-client --test sidecar_spawn real_sidecar -- --ignored --nocapture
```

With `--ignored` and the variables missing the test **fails** (`exit code 3`)
instead of passing quietly: being selected and proving nothing is worse than not
being selected.

## Known gap: no Job Object

The child is killed by `SidecarHandle::stop`/`Drop`. If the *parent* is killed
outright (Task Manager, a crash), Windows does not reap the child, so a
`llama-server` can survive as an orphan holding its port. The portable fix is a
Windows Job Object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, which needs
`CreateJobObjectW`/`AssignProcessToJobObject` — `unsafe` FFI that this crate
forbids crate-wide (`#![forbid(unsafe_code)]`). Closing the gap therefore needs a
small separate crate that permits `unsafe` and exposes a safe `attach(&Child)`
helper; until then a leftover process shows up as a `SidecarError::Spawn` ("port
not available") on the next start, which names the problem rather than hiding it.