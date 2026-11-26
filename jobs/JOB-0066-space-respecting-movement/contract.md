# JOB-0066 — Movement and migration respect the room a place has

| Field | Value |
| --- | --- |
| Job | JOB-0066 |
| Status | completed |
| Capability | CAP-044 (partial — the transport and settlement half) |
| Started | 2026-11-20 |
| Rollback point | `bdfb585` |
| Landed | `d455dbc` |

## Why this job exists

JOB-0064 gave every region a grid point, and G4 (registering the natural layer in the census harness)
was ready to merge. Measuring G4's effect first turned up a world where **88.9% of all survivors stood
in one location** (`ice_cap site 1`: 755 people in 81 seats), while the neighbouring tropical
rainforest held 971 people in 81 seats. Deaths had gone to exactly zero in four of five arms.

That is not a tuning problem. It was three defects stacked on top of each other, and the natural layer
merely made the world lush enough for them to show:

1. `movement_system`'s `Forage` and `Move` arms walked a being to a location **without consulting its
   seat count**, while `Socialize` already did (`taken < cap`). Worse, the forage target was the
   *first* location with any grain, not the richest — so a crowded, empty granary kept attracting.
2. `nature_life_system`'s migration picked `neighbours(...).find(region.food_capacity > 0)` and then
   `first_location_in` — the first neighbour, its first location, no comparison, no seats — and poured
   `migration_size` beings into it **every tick**. That is the mechanism that stacked 1,450 people
   into one valley.
3. `BeingIntent::Forage` relieves hunger whether or not there is any stock to eat
   (`intent_deltas`: `(-20, -30)` unconditionally). **Not fixed here** — it is a policy question about
   what foraging means when the land is empty, tracked separately.

## What this job changes

- `crates/world-sim/src/systems/movement_system.rs`: `Forage` and `Move` now choose among locations
  **with room**, ranked by grain-per-resident, and record each admitted being so two beings do not
  claim the same seat in one tick.
- `crates/world-sim/src/systems/nature_life_system.rs`: migration chooses the neighbour that leaves
  its arrivals the best grain-per-resident *after* they land, and never sends more beings than there
  are seats (`migration_size(...).min(seats)`).
- `crates/world-sim/tests/cognition.rs`: the migration test now asserts the room, and a new test
  asserts no location ever stands above the ceiling of its land, tick by tick.
- `tests/population/baseline.json`: `world_live` re-pinned (only that arm moved).

## Invariants this job must not break

1. **Seats are a hard ceiling.** No movement path — forage, move, socialize, migration — may put a
   being into a location that has no room. A test must fail if any path forgets.
2. **The natural layer's effect must be attributable.** Before merging G4, every unexplained change in
   the population numbers must be traced to a named mechanism. "The numbers moved" is not an
   explanation.
3. **A re-pin needs a before-and-after.** Re-pinning a `state_hash` records both the old and the new
   measurements, and says which mechanism moved them. No band may be widened to make a re-pin pass.
4. **The ranking must be grain per resident, not grain.** A big empty granary and a small full one are
   not equally attractive, and cross-multiplying (`stock_a * (res_b + 1)`) keeps the comparison exact
   in integers without a division.
5. **Ties break deterministically.** Two locations with equal grain-per-resident must resolve by id, so
   two runs of the same seed stay bit-identical.
6. **Tests are not deleted to get green.** The pile-up test's hardcoded site name was a measurement
   written down as a fact; it is now derived from the report. That is a correction, not a removal.
7. **The natural layer stays out of the committed baseline until G4 merges.** The census default is
   still `--nature off`, so this job's baseline re-pin measures the fixed movement code, not the
   natural layer.

## What this job does not do

- It does not make foraging consume stock. That needs a decision about empty land (defect 3 above).
- It does not merge G4. The patch is staged (`.tmp/g4.patch`) and goes in next, with its own re-pin.
- It does not calibrate the civilisation stage thresholds (G5). Those must wait until the reachable
  population stops moving, and this job moves it.
- It does not touch the durable-event cap (G2, `docs/09` OPEN-25).

## Acceptance commands

```
cargo test -p world-sim --all-targets
just test-population
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets --no-fail-fast
just verify
just test-replay
just test-fault-injection
just test-e2e
```
