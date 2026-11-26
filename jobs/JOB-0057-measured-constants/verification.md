# JOB-0057 — verification

| 项 | 值 |
| --- | --- |
| 判定 | **completed** (this slice)；CAP-115 与 CAP-044 仍 **partial** |

Verdict: **completed (this slice)**. CAP-115 and CAP-044 remain **partial**; what closed here is two
statements those capabilities were making that the code did not support.

Starting commit `c775c3d`; landed as **`f5349f2`** (12 files, +838 -35). All runs in `D:\WorldCreation` with
`CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-main`.

## 1. Files

| file | before | after | change |
|---|---:|---:|---|
| `crates/app-api/src/diagnostics/sampling.rs` | 20,590 B | 23,147 B | +83 −26 |
| `crates/world-sim/src/systems/trade_system.rs` | 36,213 B | 41,916 B | +99 −1 (the −1 is a reflowed `//!` line) |

Both LF, zero CR bytes, trailing newline present.

## 2. CAP-115 — the rename, and the evidence that forced it

`crates/app-api/src/diagnostics/sample.rs:275-292` declares and calls `GetProcessTimes`, and the
creation `FILETIME` is genuinely read:

```rust
pub(super) fn cpu_time_100ns() -> Option<u64> {
    let mut creation = FileTime::default();
    ...
    let ok = unsafe { GetProcessTimes(GetCurrentProcess(), &mut creation, &mut exit, &mut kernel, &mut user) };
    (ok != 0).then(|| kernel.ticks().saturating_add(user.ticks()))
}
```

Three facts, each independently decisive:

1. **`creation` is discarded.** The return value is `kernel + user`; there is no
   `process_creation`-shaped field on `ProcessSample` (`sample.rs:43-59`) and no `GetTickCount64`
   or `GetSystemTimeAsFileTime` anywhere in the file. The value exists and is thrown away.
2. **It is unreachable.** The bindings sit in `#[cfg(windows)] mod windows`, a private module of
   `sample.rs`; `cpu_time_100ns` is `pub(super)`. The only safe surface is `sample_process()` /
   `ProcessSample`, and neither yields a start time.
3. **A creation FILETIME alone is not an age.** Age needs "now" in the same 100 ns-since-1601
   units, and nothing in that file reads the current time.

`unsafe` is barred outside `process-guard`, so there is no safe source. Hence the rename.

Scope check: `uptime` appeared in **`sampling.rs` only** — 15 sites, confirmed by a repo-wide grep
including `.json`, `.ts`, `.md`, `.toml` and `.snap`. `package.rs` holds
`Vec<super::sampling::Sample>` with derived serde, so it needed no edit; the JSON key changes by
itself. `git grep` for `uptime_seconds|window_seconds` across `packages/` and `apps/studio/src`
returns nothing, so `check-generated` is unaffected — and `just verify` confirms it.

The new field:

```rust
pub window_seconds: Option<u64>
```

> Whole seconds since this sampler's origin — the first sample it took — so the first reading is
> always `0` and every later one is at least as large; `None` only if the window overflowed `u64`
> seconds.

And the module's "Honest limits" section now names the real blocker — that `super::sample` reads the
creation FILETIME but keeps it private and returns only the tick counts — instead of the vaguer
earlier claim that an FFI declaration would be needed.

### The pinning test

`the_sampling_window_starts_at_zero_and_only_grows`:

- first sample's `window_seconds` is **exactly `Some(0)`**;
- after `sleep(1100 ms)`, a later sample is `>= 1` and `>=` the previous one;
- `sequence` still advances independently.

The `first == 0` half is the part that would break if someone later swapped in real process age —
i.e. it fails in the direction of the defect this job removed.

## 3. CAP-044 — the calibration

### What the earlier probe had already shown, and why it was not enough

`jobs/JOB-0047-trade-demand-sites/_mutations/capacity-probe.{py,json}`: cap 120 g → 874 alive /
191 deaths; 240 g → 873 / 201; 480 g → 873 / 201. Raising the cap hurts on seed 1. But that probe
ran `--movement off --forage off`, a regime that yields 874 alive — the shipping entry point with
everything on yields 962. Its conclusion could not be carried over without checking.

### What was measured on the real entry point

Instrumenting `allocate()` / `run()` temporarily (file restored byte-for-byte in a `finally`), one
census at cap 120 g with `--seed 1 --beings 1000 --ticks 1000 --archetype realistic_earth --spawn
even --trade on --movement on --forage on`:

| fact | value |
|---|---|
| ticks with any shipment | **81 of 1000** |
| shipments | **1,042** |
| shipments leaving at exactly 120 g | **197 (18.9 %)** |
| shipping ticks that truncated at least one route | **80 of 81** |
| shipment size | max 120 g, median 20 g, min 5 g |
| total shipped (instrumented) | **52,036 g** |
| `transport.shipped` from the census | 52,036 g — **exact match** |
| ticks where `shipped == total surplus` | **81 of 81** (0 g left behind) |
| supply side | 1–4 surplus markets holding 107–660 g total (median 660; no single market above 260 g) |
| demand side | 10–13 sites wanting 1,719–6,896 g (median 1,734) — **2.6× demand over supply** |
| idle ticks | **919**, all `no_surplus` |

So: the cap is **real** (it truncates roughly one shipment in five, on 80 of the 81 shipping ticks)
and simultaneously **not the constraint** — on every shipping tick the entire surplus left, and 92 %
of ticks had no surplus to move at all. A surplus of 260 g leaves as `120 + 120 + 20` across three
routes; the cap decides the split, never the amount.

### The sweep, and the criterion that kept the number

Criterion, stated before the sweep: a different cap is better only if it feeds one more being,
delivers more grams, or burns fewer.

| cap | alive | births | deaths | shipped | delivered |
|---:|---:|---:|---:|---:|---:|
| 120 | 962 | 9 | 47 | 52,036 | 46,079 |
| 240 | 962 | 9 | 47 | 51,925 | 45,958 |
| 480 | 962 | 9 | 47 | 51,878 | 45,919 |
| 100,000 | 962 | 9 | 47 | — | — |

Population identical everywhere; shipped and delivered *fall* as the cap rises; 480 g already
reproduces the uncapped run's `state_hash` (`fcf05239…`). The constant stays **120 g**.

Final artefact re-runs to `alive=962 births=9 deaths=47 shipped=52036 delivered=46079 burned=5957
levy=55737`, `state_hash eb099949f326b9a1e9372a6075084416d1400f33eb7e7c7d8d942dd477614f05` —
byte-identical to the pre-change baseline.

### The pinning test

`the_cap_truncates_a_shipment_and_supply_binds_below_it` pins both halves of the claim:

- an origin holding 1,400 g against a 600 g deficit ships **exactly `MAX_SHIPMENT_PER_ROUTE`**;
- an origin holding 100 g ships **100 g whole**;
- a 260 g surplus across three routes leaves as `120 + 120 + 20` — total 260, first route at the
  cap — which is the mechanism that splits a surplus rather than limiting it.

## 4. Gates

| gate | exit | evidence |
|---|---:|---|
| `cargo fmt -p app-api -- --check` | 0 | clean |
| `cargo clippy -p app-api --all-targets --all-features -- -D warnings` | 0 | finished clean |
| `cargo test -p app-api --lib diagnostics` | 0 | **48 passed**, 0 failed (5 are `sampling::tests`) |
| `cargo fmt -p world-sim -- --check` | 0 | clean |
| `cargo clippy -p world-sim --all-targets --all-features -- -D warnings` | 0 | finished clean |
| `cargo test -p world-sim --lib trade_system` | 0 | **15 passed**, 0 failed |
| `cargo test -p world-sim --lib` | 0 | **648 passed**, 0 failed |
| `just verify` | **0** | full log `.tmp/verify-0056c.log` (shared with JOB-0056, same tree) |

`SchemaVersion` 5, 37 systems, 523 conflicts, `kernel-vectors` `3418 bytes, 44 vectors` and
`world-golden` `234 vectors, 33 worlds` both unregenerated, `tests/population/baseline.json`
untouched (`git status --porcelain tests/` empty).

## 5. The mutation question

Neither change is a behaviour change, so there is no mutant to kill in the usual sense — and saying
"no mutations survived" here would be vacuous. What stands in for it:

- **The sampling rename** is pinned by `first == Some(0)`. Restoring the old semantics (reporting
  process age) makes that assertion fail, which is exactly the direction of the defect.
- **The trade calibration** is pinned by a test that fails if the cap stops truncating
  (`1,400 → 120`) *and* if it starts truncating a thin origin (`100 → 100`). A wrong constant fails
  the first arm; a missing `.min()` fails the same arm from the other side.

## 6. Deviations

1. **The trade cap did not change.** This is recorded as a deviation from the *task as posed*
   ("calibrate it"), because the measurement's conclusion was that the value is right and the
   *record* was missing. Changing it to a measured-looking number would have been worse.
2. **`window_seconds`, not a real uptime.** The alternative — adding FFI to `app-api` — is barred by
   the crate's no-`unsafe` rule and would have duplicated a binding that already exists in another
   crate.
3. **Instrumentation was temporary.** The per-shipment numbers came from an edit that was reverted
   byte-for-byte; the repository contains the doc note and the test, not the instrumentation.
4. **One instrumentation cross-check was needed.** The instrumented total (52,036 g) had to match
   `transport.shipped` exactly, otherwise the numbers would have been measuring the instrument.

## 7. Not verified

- **That the diagnostics report is consumed anywhere that expected `uptime_seconds`.** Nothing in
  `packages/` or `apps/studio/src` references it, and the host's diagnostics panel does not surface
  per-sample fields — but this repository's frontend is tested against stubs, so a consumer could
  exist that no test would catch.
- **That 81/1000 shipping ticks generalises.** One seed, one archetype, 1,000 ticks. JOB-0054
  already showed seed 4 behaves very differently at the population level, and this was not run
  there.
- **That the process has no other uptime-like reading available on non-Windows.** The rename makes
  the field honest everywhere; it does not establish that Linux could not fill a real uptime.
- **That the levy (`55737`) and burned (`5957`) figures are internally consistent** with a money
  conservation proof — there is still no wallet (see JOB-0055), so those are flows, not balances.

## 8. Conclusion

Two places where the record disagreed with the code, and in neither case was the fix a new number.
One field was renamed because there is no safe way to make it true; one constant was left alone with
a measurement explaining why it is not the lever. Both now carry a test that fails in the direction
of the old mistake.

The larger finding is the trade one: **92 % of ticks move nothing because there is no surplus
anywhere, while demand runs 2.6× supply.** The bottleneck is agriculture, not transport — which is
why tuning that constant was never going to help.
