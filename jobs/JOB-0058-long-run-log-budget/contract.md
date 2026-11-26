# JOB-0058 — the long-run harness gets the log budget it never had

| Field | Value |
| --- | --- |
| Status | completed |
| Capability | CAP-036 (partial — the budget now exists on the long-run path too) |
| Started from | `818737f` |
| Rollback point | `818737f` |

## Why this job exists

`WorldSession::advance` calls `crate::retention::prune(&mut working, DERIVED_KEEP)` once per
`advance` (`crates/world-sim/src/session.rs:916` and `:933`). Every population number this
repository quotes comes from somewhere else: `worldctl::census::run`
(`tools/dev/worldctl/src/census.rs`) drives `advance_once` directly and, before this job, never
pruned at all. The retention module's own documentation records what that cost — 58,900 events
and a 6.5 MB state at tick 10,000 with 200 beings, growing linearly — and the harness paid it
itself.

That is the gap the user named when they asked about "`Narrative::events` 容量上限：已有裁剪，
但长跑臂没有独立运行时预算". The policy existed; the long-run path did not use it; and nothing in
the report said so.

## Owned paths

- `tools/dev/worldctl/src/census.rs`
- `tests/population/tests/budget.rs`
- `tests/population/baseline.json`

## Forbidden

- `crates/world-sim/src/retention.rs` — the policy (`DERIVED_KEEP`, which kinds are prunable) is
  not this job's to change.
- `crates/world-sim/src/session.rs` — the session's own budget already exists and already works.
- `crates/world-sim/src/state.rs`, `.../change.rs`, `.../applier.rs` — no new field, no new
  mutation, no schema movement.
- `tests/world-golden/**`, `tests/kernel-vectors/**` — nothing in this job touches the layout.

## Invariants (each one is a test or a measurement below)

1. **The census log is bounded.** The harness prunes once per **game day**, with the interval
   taken from the world it is advancing (`meta.clock.day_length_ticks`, floored at
   `DEFAULT_DAY_LENGTH_TICKS`, widened to `u64`).
2. **Never per tick.** `retention::plan` walks the whole log; pruning every tick would make the
   census quadratic in ticks while buying at most a day of bound. The daily gate is the
   invariant, not an optimisation detail.
3. **The budget must not change what the world does.** Two runs of the same parameters, one with
   the prune and one without, must produce identical counters — `alive`, `births`, `deaths`,
   `shipped`, `delivered`, `burned`, `levy`, `tick`. Only the log's contents, and therefore
   `state_hash`, may differ.
4. **The bound is visible.** `Report::events_kept` and `Report::events_peak` exist, are in
   `Report::json()`, and mean what their documentation says: kept is the length at the end, peak
   is the largest length reached before a prune brought it back down.
5. **A hash may be re-pinned only with the counter-control in hand.** `baseline.json`'s five
   `state_hash` values moved in this job *because* invariant 3 was measured, not because the
   numbers were inconvenient. No band moved.

## Frozen facts this job does not disturb

- `STATE_SCHEMA_VERSION = 5`; 37 shipped systems; 523 parallel-safe conflict pairs.
- `retention::DERIVED_KEEP` and the prunable-kind list.
- `tests/world-golden` (234 vectors, 33 worlds) and `tests/kernel-vectors` (44 vectors, 3,418 B):
  regeneration was not needed and not performed.
- The five population arms, their bands and their widths.

## What this job does not do

- **Durable events stay unbounded.** `prune` only drops `Derived`-lens events; births, deaths,
  discoveries and the like are kept forever by design, so a long enough run still grows — just
  not linearly in ticks. Making durable events prunable is a different decision (it changes what
  replay and the audit trail mean) and it is not in this job.
- **No per-arm budget knob.** The interval is the world's day, not a CLI flag.
- **No change to what the population gate tolerates.** This job re-pins hashes; it does not
  re-derive a single band.

## Acceptance

```text
cargo test --manifest-path tests/population/Cargo.toml
just test-population
just verify
just test-replay
just test-fault-injection
just test-e2e            (rebuild first if it reports exit 4)
```

Every one of them must exit 0, and `just test-population` must be green **with the re-pinned
hashes in place** — that is the whole point of the control measurement.
