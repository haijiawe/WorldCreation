# JOB-0062 — wave C, second slice: the world card gets an importer, the materialisation bridge comes home

| Field | Value |
| --- | --- |
| Status | completed |
| Verdict | partial (see §"Capabilities" in the verification record) |
| Started from | `3158f17` |
| Rollback point | `3158f17` |
| Units | C2 `c2-cards-import-ui`, C4 `c4-materialize-bridge`, plus a host-test defect I fixed myself |

## Why this job exists

Two things in `docs/11-open-work.md` were backend work with no way in from the outside:

1. `import_world_card` existed in `crates/app-api/src/export/cards/ops.rs:317` and had a passing test, but it was **not registered** in the host command list. A user could export a world card and never read it back.
2. Every consumer of world generation went through `tools/dev/worldctl`, whose `world.rs` carried the whole materialisation implementation. `worldctl` is a developer tool; `app-api` is the product surface. The bridge belonged in the product.

A third item was not planned at all: while running the gate on the integrated tree I hit a host test that failed once in eight runs, and traced it to a process-global switch the tests were not serialising. That is a defect in the tree I am about to commit, so it is fixed here rather than filed.

## What this job does

### C2 — the world card importer

- Registers `import_world_card` as the **26th** host command: `apps/studio/src-tauri/src/lib.rs`.
- Adds the import form to `apps/studio/src/transfer/WorldTransferPanel.tsx` (the panel that already owns export), with `importWorldCard` on the client and `explainWorldCardImportError` plus `REASON_CARD_WORLD_MISMATCH` in `apps/studio/src/cards/errors.ts`.
- `source` is a **directory**, not a file: `export_world_card` writes `…/cards/world-card/` and the importer consumes the same directory. The UI says "directory" and the test feeds the exported directory straight back.

### C4 — the materialisation bridge

- `crates/app-api/src/materialise.rs` (new) owns `legal_archetypes`, `parse_archetype`, `GeneratedWorld`, `output_digest`, `generate`, `materialise`, `digest_hex` and the two shape constants.
- `tools/dev/worldctl/src/world.rs` becomes a forwarder: the CLI keeps only its exit-code mapping and its error-text stripping (both are `§5.4` CLI semantics, not world logic).
- `commands.rs` and `census.rs` are untouched and resolve through the forwarder.

### The host test defect

`app_api::diagnostics::set_enabled` writes a process-wide `AtomicBool`. One host test turns it off and another asserts it is on, so under the default parallel test runner they interleave. The two tests now share a lock and restore the previous value in `Drop`, so a failed assertion cannot leave diagnostics disabled for the rest of the run.

## Invariants (must not be violated)

1. **A card import writes nothing when it is refused.** A card from another world is rejected with `card-world-mismatch` before any file is created.
2. **The command list stays in one place.** `apps/studio/src-tauri/src/lib.rs` is the single registration site; the module doc's command count and the test that pins the handler list move together with it.
3. **`ErrorCode` stays a closed set of ten.** New refusals use `INVALID_ARGUMENT` with a `details.reason` string. `crates/app-api/src/error.rs` is not edited by this job.
4. **The bridge moves; it does not change.** Every world digest produced by `worldctl new` and every census `state_hash` must be byte-identical before and after the move.
5. **`worldctl` keeps its own exit codes.** `InvalidArgument` → exit 2, everything else → exit 1, and the `ApiError` display prefix is still stripped, or stderr text changes for callers.
6. **No test is deleted or weakened to get green.**

## What this job does not do

- No native directory picker: `tauri.conf.json` still declares no dialog plugin, so the panel takes a path string. Same decision as JOB-0053.
- No rust-side `delete_character_card`: it does not exist, so the delete control stays disabled (C2 does not add it).
- No approval panel UI (C3's gap, still open).
- No `narrative.sqlite` or agent runtime work.

## Acceptance

```
cargo fmt --all -- --check
cargo fmt --manifest-path apps/studio/src-tauri/Cargo.toml -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo clippy --manifest-path apps/studio/src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --workspace --all-targets --no-fail-fast
cargo test --manifest-path apps/studio/src-tauri/Cargo.toml
pnpm -C apps/studio exec tsc --noEmit
pnpm -C apps/studio exec vitest run
pnpm -C packages/contracts test
just verify
just test-replay
just test-fault-injection
just test-population
just test-e2e-rebuild && just test-e2e
```

The three world digests in the verification record are the proof that invariant 4 holds.