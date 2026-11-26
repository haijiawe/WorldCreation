# JOB-0063 — the growth journal: a real producer for the training side

| Field | Value |
| --- | --- |
| Status | completed |
| Verdict | completed (the seam is proven in both directions; see the verification record) |
| Started from | `bca7560` |
| Rollback point | `bca7560` |
| Units | C5 `growth-writer` (sub-agent, delivered `growth.rs` then died), `growth-consumer-proof` (sub-agent), plus the wiring, tests and one test defect I fixed myself |

## Why this job exists

`docs/11-open-work.md` listed C5 as "the training side has a reader and no writer". The evidence was
concrete: `services/training` could export and verify a growth dataset from a journal archive, and
**every archive it had ever consumed was a pytest fixture**. Nothing in `*.rs` wrote a journal, so
the whole growth path was a contract between a reader and a fixture.

A reader with no writer is not a feature; it is a guess about what the writer would say.

## What this job does

- `crates/world-store/src/layout.rs` gains `GROWTH_DIR`, `GROWTH_JOURNAL_FILE`,
  `GROWTH_NAMES_FILE` and `WorldPaths::growth_dir()`, so the path is spelled in exactly one place.
- `crates/app-api/src/growth.rs` (new) turns **already-stored prose** into a growth journal:
  `growth_export(data_dir, state, world_id)` reads `NarrativeRow`s from the world's
  `narrative.sqlite`, keeps the rows whose subject is a **living being**, and writes
  `<world dir>/growth/journal.jsonl` plus `growth/names.json`.
- `crates/app-api/src/workspace.rs` gains `Workspace::growth_export`, shaped exactly like
  `layer_view`: a `Command` variant, a `sync_channel(1)` reply, `recv_timeout(REPLY_TIMEOUT)`, and
  the same single-session rule via `open_world`.
- `apps/studio/src-tauri/src/lib.rs` registers `growth_export` as the **27th** host command.
- `services/training/tests/test_growth_archive_from_api.py` proves the consumer accepts an archive
  in the shape this producer writes.

The export is a **projection**: it never edits the world, never ticks it, and never invents prose.
The assistant turn is `NarrativeRow::text` byte for byte, because a corpus that paraphrases is a
corpus of things the world never said.

## Invariants (must not be violated)

1. **The prose is verbatim.** `payload.assistant` is `NarrativeRow::text`, unmodified.
2. **Only living beings are records.** A row whose subject is not an existing, alive being is
   counted in `skipped.subject_is_not_a_being`, never written. `being_id` therefore always carries
   the being kind code (`4`) in its top eight bits, which is what `growth.py::_being_id` re-derives.
3. **`quality` is present and honest.** The producer has no quality signal, so it writes
   `QUALITY_UNASSESSED = 0.5` and says so in a doc comment. It does not write `1.0` (which would
   claim a measurement) and does not write `0.0` (which the consumer's `0.3` floor would silently
   drop).
4. **The journal is ordered by `(tick, sequence)`.** The store's row order is not a contract; two
   exports of one world must diff line by line.
5. **A missing side channel is reported, not created.** `NarrativeStore::open` creates a database
   when the file is absent, so the file is stat-ed first: a first export of a world that never
   narrated reports `narrative-store-missing` and leaves no empty `narrative.sqlite` behind.
6. **The export writes only under its own directory.** The save index, the snapshots and the
   narrative side channel are byte-identical before and after, and writing is atomic
   (`<file>.tmp` then rename, temp file removed on failure).
7. **`ErrorCode` stays a closed set of ten.** Refusals carry `details.reason`
   (`narrative-store-missing`, `subject-is-not-a-being`, `growth-dir-unwritable`).
8. **No test is deleted or weakened to get green.**

## What this job does not do

- No model call: the journal is a projection of stored prose, not a generation step. A world that
  never narrated exports an empty journal.
- No `reflection` records. The consumer accepts `event: "reflection"`; nothing in the kernel
  produces one yet, so this job does not fabricate the kind.
- No UI surface: the command exists and is tested, but no studio panel calls it yet.
- No deletion or rotation of the journal: it is rewritten wholesale, and its size follows the
  narrative store's growth.

## Acceptance

```
cargo fmt --all -- --check
cargo fmt --manifest-path apps/studio/src-tauri/Cargo.toml -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo clippy --manifest-path apps/studio/src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --workspace --all-targets --no-fail-fast
cargo test --manifest-path apps/studio/src-tauri/Cargo.toml
cargo test -p app-api --test growth
pnpm -C apps/studio exec tsc --noEmit
pnpm -C apps/studio exec vitest run
just verify
just test-replay
just test-fault-injection
just test-population
just test-e2e-rebuild && just test-e2e
```

The cross-language proof in the verification record is the acceptance evidence for the whole job:
a journal written by Rust, consumed and verified by Python, with the same `dataset_hash` on both
sides.
