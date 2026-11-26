# JOB-0055 — three parallel units, one integration

Status: completed (this slice). Capabilities CAP-111, CAP-115 and CAP-044 all stay **partial**.

Starting commit `5bf3e11`. Rollback point `5bf3e11`.

## Why one job for three units

These three were developed at the same time because their write scopes do not overlap — one is a
Studio panel, one is a diagnostics module, one is a kernel fold. The shared files (`lib.rs`,
`systems/mod.rs`, the registry, `baseline.json`) were integrated by the lead, not by the units.

Two of them were delegated to subagents with disjoint scopes and the integration was done here. That
is recorded because it is part of how the result was produced, not because the delegation is the
deliverable.

## The three units

| unit | capability | what was missing | what was added |
|---|---|---|---|
| A | CAP-111 | `model-client::fetch` complete since JOB-0024, **zero callers** | `apps/studio/src/models/ModelDownloadPanel.tsx`, `crates/app-api/src/model/{mod,download}.rs`, three host commands |
| B | CAP-115 | eight counters, **no production `record()` for most** | `crates/app-api/src/diagnostics/sampling.rs` + `resource_samples` on the report |
| C | CAP-044 | "货币通胀完全未建模" | `crates/world-sim/src/inflation.rs` + `crates/world-sim/tests/inflation.rs` |

## Owned paths

- `apps/studio/src/models/ModelDownloadPanel{.tsx,.test.tsx}`
- `crates/app-api/src/model/{mod.rs,download.rs}`
- `crates/app-api/src/diagnostics/sampling.rs`
- `crates/app-api/src/diagnostics/{mod.rs,package.rs}` (declaration and the report field)
- `crates/app-api/src/lib.rs` (module declaration)
- `crates/world-sim/src/inflation.rs`, `crates/world-sim/src/lib.rs`
- `crates/world-sim/tests/inflation.rs`
- `apps/studio/src-tauri/src/lib.rs` (three commands, the managed slot, the handler pin)
- `apps/studio/src/pages/WorldPage.tsx` (renders the model panel)
- `jobs/JOB-0055-parallel-units/**`, `docs/**`, `README.md`

## Forbidden — and one place this was violated and fixed

- **`studio-host` may not depend on `model-client`.** `docs/dependency-rules.json` says
  `studio-host -> ["app-api"]`. The first draft put the download adapter in the host and failed to
  compile; it was moved to `crates/app-api/src/model/`. This is the boundary, not a preference.
- Do not add a dependency for one test file (`@testing-library/user-event` is still not used).
- Do not fabricate a resource reading. A value that cannot be read is `None`, never `0`.
- Do not make the model download block the webview: the transfer runs on its own thread.
- Do not let the diagnostics report carry a wall-clock timestamp into the snapshot: diagnostics may
  read a clock, a snapshot may not.

## Invariants

1. **One transfer per process.** A second `model_download` is refused, not queued, and the refusal
   reuses the backend's own vocabulary rather than inventing a second one.
2. **Byte counts travel as decimal strings** and `fraction_milli` is thousandths (0–1000), not
   percent: the panel and the host must not disagree about what 50 means.
3. **Progress arriving after a cancel cannot resurrect `Running`.**
4. **A resource reading that cannot be taken is `None`.** The report says "no readings" rather than
   "0 bytes resident".
5. **The inflation index is a ratio in basis points of a named reference**, and a ratio with no
   denominator is `None`, not zero.
6. **The levy is read at the offset `trade_system` writes it**, and that is pinned by an integration
   test that parses the running system's own bytes.
7. **The treasury read is the kernel's**, not a copy.

## Frozen

`SchemaVersion` 5; 37 systems; 523 conflicts; `baseline.json`'s five arms and their bands; the
eight `Metric` and six `DiagnosticsOp` closed sets (a new counter is a contract change); the ten
`ErrorCode` variants; `packages/contracts` generated output.

## Acceptance

```
cargo fmt --all --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets
cd apps/studio && pnpm exec tsc --noEmit && pnpm exec vitest run
just verify
just test-replay
just test-fault-injection
just test-population
just test-e2e
```

## What this does not close

- CAP-111 still has no update manifest, no auto-update, and the sidecar does not discover a
  downloaded model (`SidecarConfig::discover` still only honours `WORLDCREATION_MODEL_GGUF`).
- CAP-115's resource window is "since this process started sampling", **not** the process's true age:
  the platform call that would give the latter needs `unsafe`, which only `process-guard` may use.
- CAP-044 still has a pseudo-metric hop count, an untuned throughput constant, and — as JOB-0054
  found — a seed-dependent trade effect.
