# JOB-0071 — Pricing the two free lunches (G5 prerequisite)

| Field | Value |
| --- | --- |
| Status | completed (measurement), partial (capability) |
| Capability | CAP-044 (food as a real constraint) |
| Started from | `3f9400b` |
| Rollback point | `3f9400b` |

## Why this job exists

JOB-0069 registered the natural layer, and the population arms immediately showed why that had been
impossible before: with the natural layer on, **no arm recorded more than 7 deaths in 1,000 ticks**,
and `nature_live` recorded **zero**. A world where nobody can starve cannot measure anything about
food — not the stage thresholds (G5), not the trade slice, not the spawn policy.

Two free lunches were behind it, at different layers:

1. **`NatureWorldSystem` stocked the wilderness every tick.** `resource_sync::target_stock` computes
   what a location's biome can carry (25–80 % of its capacity); the system applied it as a *floor* —
   `if target > stock { stock = target }` — so any location with living producers was refilled to that
   level every single tick. `Location::regen_per_tick`, the grower that `resource_system` reads, was
   therefore irrelevant: the larder was topped up before it could ever be drawn down.
2. **Resting relieved hunger by exactly the starvation rate.** `REST_HUNGER_RELIEF` was 50 bp and
   `HUNGER_PER_TICK` is 50 bp, so a resting being's hunger was flat while its energy refilled by
   100 bp a tick. Since `decide_intent` rests at 2,000 bp of energy and forages below 8,000 bp of
   hunger, a being could oscillate Forage/Rest forever with hunger parked under the search threshold:
   energy and hunger both bounded, no meal ever needed, nothing ever eaten.

Both were checked against the world, not assumed: the `resource_system` really does debit one gram
per hungry being per six ticks and credit 400 bp of relief (`FEED_RELIEF`), so eating itself was never
free — what was free was never needing to eat.

## What changed

| File | Before | After |
| --- | ---: | ---: |
| `crates/world-sim/src/systems/nature_world_system.rs` | 17,753 B | 18,318 B |
| `crates/world-sim/src/systems/needs_system.rs` | 19,631 B | 20,954 B |
| `crates/world-sim/tests/nature.rs` | 24,893 B | 25,122 B |
| `tests/population/baseline.json` | 28,305 B | 28,753 B |

`nature_world_system.rs` now treats the target as a **ceiling**: it clamps the standing crop *down*
to what the land carries and never raises it. Growth has exactly one owner — `resource_system` and
`Location::regen_per_tick` — which is what `target_stock`'s own doc comment claimed all along ("the
land stops feeding anyone once it is exhausted") and what the floor implementation made false.

`needs_system.rs` sets `REST_HUNGER_RELIEF` to 0. Rest recovers energy; it does not fill a stomach.
Hunger now falls only by eating (`FEED_RELIEF`, 400 bp per meal for one gram) or by finding food
(`forage_deltas(true)`, 20 bp — JOB-0068's rule that an unsuccessful search does not feed anyone).

## Invariants this job establishes

1. **The natural layer is a ceiling, never a source.** It may lower `Location::food_stock` and may
   never raise it. Growth belongs to `resource_system` and `regen_per_tick`.
2. **An empty larder stays empty.** With producers alive and the stock at zero, the natural layer
   leaves it at zero, tick after tick — pinned by
   `the_natural_layer_caps_the_standing_crop_and_never_stocks_it`.
3. **Resting does not reduce hunger.** Not "reduces it less" — it does not move it at all, which is
   pinned by `a_resting_being_recovers_energy_and_not_hunger` asserting that no `hunger=` mutation is
   emitted at all.
4. **Starvation must be reachable in the shipped registry.** Any arm that records zero deaths over
   1,000 ticks is a bug in the model, not a good outcome; `nature_live`'s recorded death band is
   `deaths_percent: 0.0`, so a single death turns it red.
5. **The trade ablation must survive the repricing.** `trade_off` versus `trade_on` must still show
   the frontier effect JOB-0014 established; the population gate asserts it.
6. **Re-pinning is only legal with measurements on both sides.** Every one of the six arms was
   measured before and after, and the bands keep the widths and the reasons they were argued with.
7. **No test may be deleted or widened to get green.** Two tests were *rewritten* because the
   behaviour they described was the defect; both replacements fail on the old behaviour (see the
   mutation table).

## What this job does not do

- It does not calibrate the stage thresholds (G5 proper: 50 / 500 / 5,000 / 50,000). That needs a
  world where food binds, which is what this job produced — the calibration itself is the next job.
- It does not touch the durable-event policy (G2, `docs/09` OPEN-25).
- It does not re-derive `DERIVED_KEEP`, the physical constants, or the species catalogue
  (`docs/11` §3.6).
- It does not change `SchemaVersion` (still 6): both changes are behaviour, not wire shape.

## Acceptance commands

```
cargo test -p world-sim --all-targets --no-fail-fast
cargo test --manifest-path tests/population/Cargo.toml
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo fmt --all -- --check
just verify && just test-replay && just test-fault-injection && just test-population
just test-e2e-rebuild && just test-e2e
```
