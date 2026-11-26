# JOB-0061 — Wave C, first batch: the five layers get a window, the approval queue gets a file

| | |
| --- | --- |
| Status | completed |
| Capability | partial |
| Started from | `b4df54a` |
| Rollback point | `b4df54a` |

This job lands two units from `docs/11-open-work.md` §4, wave C. They were built by
two subagents that never shared a build tree and never touched the same file, and
then integrated and gated by the maintainer.

- **C1 `studio-view-panels`** — the five layer read models that JOB-0060 exposed over
  IPC (`world_layer_view`) had no consumer at all. This unit builds the panels that
  call it.
- **C3 `agent-host`** — the approval queue that JOB-0039 froze as an interface had no
  host commands and no storage. This unit gives it three commands and an
  `agent.sqlite` that survives a restart.

C2 (`import_world_card` registered + card UI) was deliberately **not** in this batch:
it edits the same host handler file as C3, so it has to run in its own round.

## Owned paths

C1 (TypeScript only):

- `apps/studio/src/views/**` (new)
- `apps/studio/src/pages/WorldPage.tsx`
- `apps/studio/src/App.tsx`
- `apps/studio/src/App.test.tsx`
- `apps/studio/src/styles.css`

C3 (Rust):

- `crates/world-store/src/agent.rs` (new)
- `crates/world-store/src/layout.rs`
- `crates/world-store/src/lib.rs`
- `crates/app-api/src/approval_host.rs` (new)
- `crates/app-api/src/lib.rs`
- `crates/app-api/src/workspace.rs`
- `crates/app-api/tests/approval_host.rs` (new)
- `apps/studio/src-tauri/src/lib.rs`

Maintainer (ownership migration forced by C3's boundary report):

- `docs/dependency-rules.json`
- `tools/dev/boundary-check/src/rules.rs`
- `docs/01-architecture.md`, `docs/02-directory-rules.md`, `docs/05-domain-runtime-contracts.md`,
  `docs/09-open-decisions.md`, `docs/11-open-work.md`

## Forbidden

- C1 must not hand-write a contract type: `packages/contracts/src/generated/bindings.ts`
  is generated from the Rust wire DTOs and its type count is frozen in two places.
  Import the generated types.
- Neither unit may add a variant to `ErrorCode`. The ten-value set is frozen; new
  meaning travels in `details.reason`.
- C3 must not put the agent database inside a world directory, and must not open a
  SQLite handle from `agent-runtime` (that module is `io_free`).
- Neither unit may delete or weaken a test to get green.

## Invariants (each is checked)

1. **The queue is not the grant.** Submitting an approval produces a `pending` row;
   only `approval_decide` changes state, and a reopened store reports the decision,
   not the submission.
2. **`agent.sqlite` has exactly one owner: `world-store`.** The rules file names the
   file and its five table prefixes under `world-store`; `agent-runtime` owns no
   database at all. This is machine-checked by `boundary-check` (0 violations over
   607 scanned files).
3. **A foreign or corrupt database is refused, not replaced.** A database with a
   different schema version, a wrong migration checksum, or a file that is not a
   database at all is left on disk untouched and reported as an error.
4. **Restart consistency is checked against the queue, not assumed.** Reopening
   replays the rows through the in-memory queue and compares state; disagreement is
   `AGENT_STORE_INCONSISTENT` rather than a silent divergence.
5. **A layer panel only renders the answer for its own layer.** A response for
   another layer is ignored, so switching tabs cannot render one layer's rows under
   another layer's headers.
6. **Coverage is shown, and computed by the same priority as the backend.** The wire
   has no `verdict` field, so the UI repeats `coverage.rs`'s precedence exactly;
   "the log was pruned away" is rendered differently from "nothing happened".
7. **Counters are recomputed from rows, never stored.** `total`, `pending` and
   `audit_total` are derived on read so they cannot drift from the rows.

## Frozen by this job

- `AGENT_SCHEMA_VERSION = 1`, table `agent_approvals`, states
  `pending|approved|denied|expired`.
- Host command count: 19 → **25** (`approval_submit`, `approval_list`,
  `approval_decide` plus the twenty-two that already existed).
- `SchemaVersion` stays **5**; `ALL_META` stays **37**; conflicts stay **523**.
- Neither golden file is regenerated.

## Acceptance

```
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo clippy --manifest-path apps/studio/src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --workspace --all-targets --no-fail-fast
cargo test --manifest-path apps/studio/src-tauri/Cargo.toml
cargo test -p boundary-check
pnpm -C apps/studio exec tsc --noEmit
pnpm -C apps/studio exec vitest run
just verify
just test-replay
just test-fault-injection
just test-population
just test-e2e-rebuild && just test-e2e
```

## Not in this job

- Approval UI. C3 is the Rust half only; there is no panel that calls the three
  commands, so a user still cannot approve anything from the app.
- `expire_due`. The store models `expired` but no command drives it, so a pending
  approval never ages out in a running app.
- A real model turn behind the approval queue.
- Concurrent access to `agent.sqlite` from two processes.
- A v2 migration path: the store refuses a newer version rather than upgrading it.
