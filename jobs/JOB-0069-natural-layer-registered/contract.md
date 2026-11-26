# JOB-0069 — the natural layer reaches the registry (G4)

| field | value |
| --- | --- |
| job | JOB-0069 |
| started | 2026-11-20 |
| base commit | `6516614` |
| rollback point | `6516614` |
| capabilities | CAP-044 (partial), CAP-051 (partial) |
| owned paths | `crates/world-sim/src/systems/mod.rs`, `tools/dev/worldctl/src/census.rs`, `tools/dev/worldctl/src/bin/census.rs`, `tests/population/src/lib.rs`, `tests/population/tests/coverage.rs`, `tests/population/tests/budget.rs`, `tests/population/baseline.json` |

## Why this job exists

`docs/05-domain-runtime-contracts.md` names two doors a world has to pass before a number about it
means anything: the state door (the world has a planet and regions) and the registry door (the
systems that write those facts are actually registered). JOB-0017 opened the first door. The
second one had been open the whole time and nobody noticed:

`crates/app-api` opens every session with `world_sim::default_registry()`
(`crates/app-api/src/catalog.rs:219`, `crates/app-api/src/export/import.rs:288`,
`crates/app-api/src/test_support.rs:93`), and that registry has always contained
`NatureWorldSystem` (18) and `NatureLifeSystem` (19). The population harness did not: it built its
own 17-system registry by hand, so **every population number this repository has quoted since
JOB-0008 was measured on a world nobody plays.** The natural layer — weather, disasters, biomass,
migration — was registered where it mattered and absent where it was measured.

## What was built

1. **One constructor, two predicates.** `crates/world-sim/src/systems/mod.rs` gains
   `pub fn default_registry_where(keep: impl Fn(&SystemMetaDescriptor) -> bool) -> Result<SystemRegistry, RegistryError>`;
   `default_registry()` becomes `default_registry_where(|_| true)`. Production and measurement are
   now the same list filtered differently, so a new system cannot exist for one and not the other.
2. **The census derives its registry by subtraction.** `tools/dev/worldctl/src/census.rs` replaces
   its hand-built registry with
   `ABSENT_SYSTEM_IDS: [u16; 16] = [22,23,24,25,26,27,28,29,30,31,32,33,34,35,36,37]` applied to
   the shipped list, plus a gate test (`the_census_registry_is_the_shipped_batch_minus_this_list`)
   that fails if a 38th system ever appears without a decision being made about it.
3. **`census --nature on` is the default, and `all` works.** `tools/dev/worldctl/src/bin/census.rs`
   used to accept `--nature on|off|all` and silently ignore `all`; `Layers::WithNatureAndLaw` was
   dead code reachable from no argument.
4. **A sixth population arm measures the shipped registry.** See the invariants below.

## Invariants this job must not break

1. **The five historical arms keep the registry their bands were argued at.** JOB-0014 measured
   that opening the trade slice saves 53 lives; under the natural layer the same switch saves 3.
   Re-pinning all five arms would have made a gate that can no longer see a design change, so the
   ablations stay in `Layers::CensusOnly` and their hashes stay bit-identical to what is committed.
2. **The shipped registry gets its own arm, not a widened band.** `nature_live` (all four switches
   on, `Layers::WithNature`) records alive 1004 / births 4 / deaths 0. Its `deaths_percent` is 0.0
   — an exact comparison — because a percentage of zero is not a band; the first death fails it.
3. **A zero-death run is broken for an ablation and is the measurement for the natural layer.**
   `frontier_violations` takes the arm and only treats "no deaths at all" as a violation when the
   arm is not measured in the natural layer. The claim it makes elsewhere (deaths concentrate on
   the cold frontier) is unmeasurable at zero deaths, so it is not made.
4. **A log budget must discriminate.** `a_short_run_is_bounded_in_absolute_terms` moved 3,000 →
   5,000, and 5,000 sits between the measurement (3,126) and the same shape with no prune at all
   (6,062 `events_total`). The ratio bound moved 2× → 3× against a measured 2.00 and a linear 8×.
5. **No band may be widened without both numbers on the table.** Every changed bound carries the
   before and after measurement in its comment.
6. **The natural layer's free-food floor is recorded as debt, not smoothed over.** See below.
7. **Do not delete a test to make a gate green.**

## The debt this job exposes (not fixed here)

`crates/world-sim/src/systems/nature_world_system.rs:251-265` raises every location's stock to
`resource_sync::target_stock(capacity, producers, output_bp)` whenever the target exceeds current
stock — the comment calls it "a floor, not an assignment", and it is exactly that: a floor that
never falls. Combined with `resource_system` (id 4, every 6 ticks, `HARVEST_PER_BEING = 1 g`,
`FEED_RELIEF = 400 bp`), no location is ever empty, so hunger never reaches the death threshold and
the natural layer records 0–7 deaths where the ablations record 46–312.

That is a model question, not a registration question. Fixing it changes what a meal costs and
therefore every population number again, so it is deliberately **not** in this job: it is filed as
the first item of G5's prerequisites in `docs/11-open-work.md` §3.6. What this job guarantees is
that the number is now measured, named, and pinned — a zero in the baseline instead of a zero in
nobody's report.

## What this job does not do

- It does not price the natural layer's food floor (that is G5's prerequisite, above).
- It does not calibrate the civilization stage thresholds (G5).
- It does not archive durable events (G2, `docs/09` OPEN-25).
- It does not touch `Forage` economics again (JOB-0068 closed the empty-ground case).

## Acceptance

```
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets --no-fail-fast
cargo test --manifest-path apps/studio/src-tauri/Cargo.toml
cargo test --manifest-path tests/population/Cargo.toml
just verify
just test-replay
just test-fault-injection
just test-population
just test-e2e            # after just test-e2e-rebuild
```
