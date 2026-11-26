# JOB-0058 — verification

| Field | Value |
| --- | --- |
| Verdict | **completed** (technical debt, no CAP) |
| Started from | `818737f` |
| Landed in | `a39563c` |
| Scale | 15 files, +657/−8 |

## 1. What changed

| File | Before | After | Notes |
| --- | --- | --- | --- |
| `tools/dev/worldctl/src/census.rs` | 28,594 B / 734 lines | 30,663 B / 774 lines | daily prune in the run loop, `events_kept` / `events_peak` on `Report`, both in `to_json_string`, both pinned in the JSON contract test, the `sample_report` literal completed |
| `tests/population/tests/budget.rs` | — | 4,515 B / 3 tests | the three budget invariants |
| `tests/population/baseline.json` | 23,494 B | 23,827 B | five `state_hash` values re-pinned, `measured_from` records why; **no band touched** |

Documentation: `docs/03-implementation-plan.md` 96,488 → 98,095 B (two rows),
`docs/06-feature-matrix.md` 106,658 → 106,665 B (section 1.1 heading), `README.md`
33,128 → 33,589 B (the budget sentence).

## 2. The defect

`crates/world-sim/src/session.rs:916` and `:933` both call
`crate::retention::prune(&mut working, crate::retention::DERIVED_KEEP)` — once per `advance()`, so a
session's log is bounded by construction. The census harness does not go through the session: its
loop called `advance_once(&mut state, &registry)` directly and never pruned. Every population
number in this repository is produced by that loop.

The cost was already written down by JOB-0048 in `crates/world-sim/src/retention.rs`: at tick
10,000 with 200 beings the log reached **58,900 events** and the state grew from 702 KB to 6.5 MB,
linearly in ticks. The policy existed; the long-run path did not use it; and the report said
nothing about it, so the growth was invisible to anyone reading a census result.

## 3. The fix

The loop prunes once per **game day**:

```rust
let prune_every = u64::from(
    state.meta.clock.day_length_ticks.max(world_sim::DEFAULT_DAY_LENGTH_TICKS),
);
// … per tick …
if state.meta.tick.get().is_multiple_of(prune_every) {
    world_sim::retention::prune(&mut state, world_sim::retention::DERIVED_KEEP);
}
```

The interval comes from the world being advanced, not from a constant, so a world with a different
day length gets a budget of the same shape. `DEFAULT_DAY_LENGTH_TICKS` is the floor because a world
may legitimately carry a smaller `day_length_ticks` (the JOB-0045 tests use 1 for speed) and a
one-tick interval would degenerate into the per-tick prune this design rejects.

**Why not per tick.** `retention::plan` walks the whole log to decide what to keep, so pruning every
tick makes the census quadratic in ticks — the same reason `WorldSession` prunes once per advance
rather than inside the tick loop. A day is the coarsest interval that still bounds a long run, and
`session.rs`'s own choice of granularity is the precedent.

`Report` gained two fields so the bound is visible instead of assumed:

- `events_kept` — the log length when the run stopped;
- `events_peak` — the largest length reached during the run, before a prune brought it back down.

Both are in `Report::to_json_string`, both are asserted in
`the_json_line_carries_every_field_the_baseline_pins`.

## 4. Evidence: the budget does not change what the world does

The prune removes derived events only, and no system reads a derived event from a previous tick —
but "should not" is not evidence. So the change was measured as a controlled pair: the same five
baseline arms, once with the prune and once with it commented out, same build settings, same
machine.

| Arm | alive / births / deaths | counters | `state_hash` | log, unpruned | log, pruned |
| --- | --- | --- | --- | ---: | ---: |
| `trade_off` | 706 / 18 / 312 | identical | differs | 5,372 | 2,436 |
| `trade_on` | 874 / 65 / 191 | identical | differs | 5,377 | 2,441 |
| `movement_on` | 865 / 46 / 181 | identical | differs | 5,350 | 2,414 |
| `world_live` | 962 / 9 / 47 | identical | differs | 5,179 | 2,243 |
| `forage_only` | 907 / 36 / 129 | identical | differs | 5,286 | 2,350 |

"counters" covers `alive`, `births`, `deaths`, `tick` **and the whole `transport` object**
(`shipped`, `delivered`, `burned`, `levy`).

Two things follow, and both were needed before the hashes could be re-pinned:

1. **The unpruned run reproduced the committed hashes bit for bit** — `adbbce2f1bc7…`,
   `609b04c361fc…`, `7038fb91b575…`, `eb099949f326…`, `614112c2a369…`. The control is faithful, so
   the only difference between the two columns is the prune.
2. **No counter moved**, so no band could legitimately need widening. Only `state_hash` changed,
   because it covers the log.

Long-run measurement with the budget in place (seed 1, 200 beings, `realistic_earth`, trade +
movement + forage on): at **10,000 ticks**, `alive 582`, `births 382`, `deaths 0`,
`events_kept 4464`, `events_peak 4499` — against the 58,900 events JOB-0048 recorded for the same
shape.

Growth against tick count (same world, 200 beings):

| ticks | events_kept | events_peak | gap |
| ---: | ---: | ---: | ---: |
| 500 | 1,937 | 1,937 | 0 |
| 4,000 | 3,214 | 3,249 | 35 |
| 8,000 | 4,007 | 4,084 | 77 |

Sixteen times the ticks, twice the log — and the remainder is durable events, which are kept on
purpose.

## 5. The tests

`tests/population/tests/budget.rs`, three tests:

| Test | Claim | Measured |
| --- | --- | --- |
| `the_log_stops_growing_with_the_tick_count` | 8× the ticks must not mean 8× the events | 1,937 → 3,214 (ratio 1.66), boundary `< 2×`; also asserts the log *did* grow and the tick counts differ, so a frozen log cannot pass |
| `a_short_run_is_bounded_in_absolute_terms` | 1,000 ticks stays in the low thousands | ~2,100 kept, boundary `< 3,000` |
| `the_peak_is_one_day_above_the_kept_count` | the gap is one prune interval, not one tick and not thousands | 35 at 4,000 ticks, boundary `10..=500` |

The third one is the reason the interval is testable at all: with a per-tick prune the gap collapses
to a handful of events, and with no prune at all the log is unbounded — both are rejected.

## 6. Mutation evidence — 2/2 KILLED

Driver: `.tmp/budget-mutations.py`, copied to `_mutations/driver.py`. Each round restores the
pristine file, applies one edit, runs `cargo test --manifest-path tests/population/Cargo.toml
--test budget`, and restores in a `finally`; the pristine and restored SHA-256 are compared.

| # | Mutation | Verdict | Killed by | Message |
| --- | --- | --- | --- | --- |
| M1 | the prune call is commented out | **KILLED** | all three, first `a_short_run_is_bounded_in_absolute_terms` | `1,000 ticks kept 5509 events`; `eight times the ticks kept 21134 events against 2857`; `the peak sat 0 events above the kept count` |
| M2 | the daily gate becomes `if true` (prune every tick) | **KILLED** | `the_peak_is_one_day_above_the_kept_count` | `the peak sat 5 events above the kept count` |

pristine `census.rs` SHA-256[:16] `e5959e87307afe83`, restored identical, post-restore suite green.

M2 is the mutation worth having: it is the "improvement" someone would make after reading the loop,
it compiles, it makes the numbers smaller — and it turns the census quadratic in ticks.

Evidence in `_mutations/`: `baseline.txt`, `M1.txt`, `M2.txt`, `post-restore.txt`, `summary.txt`,
`driver.py`. The five-arm control output is in `_mutations/five-arm-control.txt`.

## 7. Gates

| Command | Result |
| --- | --- |
| `cargo test --manifest-path tests/population/Cargo.toml` | 14 passed (8 baseline + 3 coverage + 3 budget) |
| `just test-population` | exit 0, 14 passed, **28.1 s** wall |
| `cargo test -p worldctl --lib` | 29 passed |
| `cargo fmt --all -- --check` | 0 |
| `just verify` | exit 0 |
| `just test-replay` | exit 0 |
| `just test-fault-injection` | exit 0 |
| `just test-e2e` | first run **exit 2**, `missing-artifact`: the desktop host executable was not on disk after the JOB-0056 target cleanup; `just test-e2e-rebuild` built it in 85.7 s and then `test-e2e` **exit 0** (`freshness=ok`, `ready_in=0.65s`) |
| `just test-seed-scan` | not run — it measures cross-seed behaviour, and no behaviour changed |

`state_hash` re-pinning is what made `just test-population` green again; it was red with the old
hashes, which is the expected shape of this change and was checked before re-pinning.

## 8. Deviations

1. **The prune lives in the harness, not in `world-sim`.** Putting it in `advance_once` would have
   made it invisible to the session (which prunes once per `advance`) and would have changed tick
   semantics for every caller. The harness is the one that was missing the budget.
2. **The interval is the world's day, not a flag.** No CLI knob: a flag would let a caller measure
   numbers nobody can compare.
3. **`baseline.json`'s `measured_from` grew a paragraph.** Re-pinning five hashes without recording
   why would have left the next reader to guess.
4. **`sample_report()` in `census.rs` had to be completed** with the two new fields; the compile
   error came from the JSON contract test, not from the production path.
5. **The mutation driver labels the baseline run "SURVIVED"** because it reuses the same classifier;
   that line means "the pristine tree is green", not "a mutation survived". The `summary.txt` next
   to it carries only the two real verdicts.

## 9. Not verified

1. **Durable events are still unbounded.** `prune` only drops `Derived`-lens events (`being.contact`,
   `narrative.tick_digest`), so a long enough run still grows — the 8,000-tick row above shows it
   (4,007 kept, up from 3,214 at 4,000). Bounding durable events changes what replay and the audit
   trail mean, and it is not this job.
2. **Only seed 1 and only `realistic_earth` were measured.** The five-arm control is the committed
   baseline's configuration; other seeds were not re-measured with and without the prune.
3. **No memory measurement.** The 6.5 MB state figure is JOB-0048's; this job measured event counts,
   not resident memory after the change.
4. **The census is still not the session.** A session's log and a census log now obey the same
   policy but not the same call site, so a future change to one will not automatically reach the
   other. Nothing in this job pins them together.

## 10. Conclusion

The long-run harness now holds the budget the session always had, the budget is visible in the
report, three tests hold its shape, and two mutations prove the tests bite. The five baseline arms
were re-measured as a controlled pair before their hashes were re-pinned: identical counters,
different log contents. No capability claim changed, because none was made here — this is the
technical debt JOB-0048 left behind, paid on the path that produces every population number in the
repository.
