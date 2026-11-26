# JOB-0057 — two constants whose record was wrong, not their value

Status: completed (this slice). CAP-115 and CAP-044 both stay **partial**; neither capability got a
new behaviour, one got an honest name and the other an honest measurement.

Starting commit `c775c3d` (after JOB-0056's tree was staged, this job's diff is the two source
files). Rollback point for these two files: `c775c3d`.

## The two findings

**1. CAP-115 reported a field called `uptime_seconds` that was not uptime.** It was "seconds since
this sampler took its first sample". A support paste would read it as process age and be wrong by
however long the process had been up before the sampler started.

The honest fix was available and the dishonest one was tempting. `crates/app-api/src/diagnostics/sample.rs`
*does* call `GetProcessTimes`, so a process-creation `FILETIME` is physically read — but the
function returns only `kernel + user` ticks and drops `creation` on the floor, the binding lives in
a private `#[cfg(windows)] mod windows`, and getting an age from a creation time needs "now" in the
same 100 ns-since-1601 units, which nothing in that file provides. This crate may not use `unsafe`;
only `process-guard` may. So there is **no safe source of real process age**, and inventing one was
off the table.

Decision: rename `uptime_seconds` → `window_seconds`, and say in the doc comment exactly what it
is and what it is not.

**2. CAP-044 moved grain between regions at a hard-coded 120 g per route** with nothing behind the
number. The previous probe had already suggested throughput was not the bottleneck (raising the cap
to 240 or 480 *lowered* survival on seed 1). That probe ran with movement and foraging off, though,
so it did not speak for the regime the game actually runs.

This time it was measured on the real entry point, and the answer is more interesting than "the
number is wrong": **the cap binds mechanically but is not the constraint.**

## What changed

| file | change |
|---|---|
| `crates/app-api/src/diagnostics/sampling.rs` | `uptime_seconds` → `window_seconds` (15 sites), module docs, one new pinning test |
| `crates/world-sim/src/systems/trade_system.rs` | a calibration section on `MAX_SHIPMENT_PER_ROUTE`, one new pinning test. **The constant stays 120 g.** |

Neither file gained a dependency, an `unsafe` block, a new system, a new `Mutation` or a schema
change. `SchemaVersion` stays 5.

## Why the constant did not change

The criterion was stated before the sweep: a different cap is better only if it feeds one more
being, delivers more grams, or burns fewer. Over `{120, 240, 480, 100000}` on the real entry point,
population is **identical** (962 alive / 9 births / 47 deaths), shipped grams *fall* as the cap
rises (52,036 → 51,925 → 51,878), and 480 g already reproduces the uncapped run's `state_hash`
exactly. No cap satisfies the criterion, so the smallest is kept.

## Invariants this job establishes

1. **No field may be named after a quantity it does not measure.** `window_seconds` is the sampling
   window; it resets when a fresh sampler starts and says nothing about the OS's view of the
   process.
2. **A constant that shapes behaviour carries its calibration or it is a guess.** The note next to
   `MAX_SHIPMENT_PER_ROUTE` records how often it truncates, what the supply and demand sides look
   like, and what was tried and rejected.
3. **A calibration that concludes "leave it alone" is a result, and it gets a test.** Both new tests
   pin a claim that would otherwise be re-litigated: the window starts at zero, and the cap both
   truncates above itself and lets a thin origin ship whole.
4. **The population baseline is not an input to this kind of work.** If a calibration moves a
   population number, that is a finding to report, not a number to rebase.

## Acceptance

```powershell
$env:CARGO_TARGET_DIR="D:\WorldCreation\.tmp\target-main"
cargo test -p app-api --lib diagnostics      # 48 passed, 5 in sampling::tests
cargo test -p world-sim --lib trade_system   # 15 passed
cargo test -p world-sim --all-targets        # the whole crate, no failures
just verify
```

## What this job does not do

- It does not give the diagnostics report real process age. That needs an FFI declaration in
  `process-guard` or a new safe wrapper, which is a different job in a different crate.
- It does not fix what actually limits trade. The measurement says 92% of ticks are idle for want of
  surplus — the ceiling is agriculture, not transport. That is CAP-044's next real question, not a
  constant to tune.
- It does not touch the pseudo road network. Routes are still a region-index difference rather than
  a graph, which is CAP-044's remaining structural gap and is untouched here.
