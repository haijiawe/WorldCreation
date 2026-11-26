# JOB-0068 — a search that finds nothing feeds nobody

| field | value |
| --- | --- |
| Status | completed |
| Capability | CAP-030 (needs: hunger and energy) — stays `partial`; this closes one gap |
| Started from | `fe76dd5` |
| Rollback point | `fe76dd5` |
| Owned paths | `crates/world-sim/src/systems/needs_system.rs` |
| Job docs | `jobs/JOB-0068-forage-needs-food/` |

## Why

`BeingIntent::Forage` relieved hunger by `FORAGE_HUNGER_RELIEF` (20 bp) per tick and
never touched a food stock. The stock side lives in `crates/world-sim/src/systems/resource_system.rs`
(id 4, every sixth tick: one gram per standing being), so nothing was *missing* from the
accounting — but the intent itself was a floor under hunger that no granary could fail to
meet. JOB-0066 found the consequence while fixing crowding: a crowd that could not get a seat
on the granary survived in barren country by foraging empty ground.

## What this job does

`Forage` now depends on the land where the being stands:

| situation | hunger | energy |
| --- | --- | --- |
| food in reach (`crate::cognition::has_food`) | `-` `FORAGE_HUNGER_RELIEF` | `-` `FORAGE_ENERGY_COST` |
| nothing to find | `+` `HUNGER_PER_TICK` | `-` `FORAGE_ENERGY_COST` |

`has_food` accepts either the location's own `food_stock` or grain held at its market, which is
the same predicate `decide_intent_with` already used to *choose* the intent — so the search that
was chosen because food was believed to be there is now the search that is paid for.

## Invariants (must not be violated)

1. **A failed search never lowers hunger.** Empty ground is not a larder.
2. **A failed search still costs the energy of a real one.** Foraging is effort, not a rest.
3. **`intent_deltas` keeps meaning "the search succeeded".** It is the table in the module docs;
   the run path goes through `forage_deltas(has_food)`.
4. **The needs system writes no new lens.** Which being takes the gram out of the stock stays
   `resource_system`'s account; this job must not make `needs_system` a `Physical` writer, because
   that would restate the whole conflict set for a decision that is already made elsewhere.
5. **No test may be deleted to go green.** The existing foraging test is rewritten to state its
   precondition (food present) and a new test states the empty case.

## Not in this job

- No new `Mutation` variant, no `SchemaVersion` change, no change to the registry's `ALL_META`.
- Does not register the natural layer (G4) and does not touch `tests/population/baseline.json`.
- Does not model *which* gram is taken: `resource_system` already debits one gram per being per
  six ticks regardless of intent, so this job decides availability, not consumption.

## Acceptance

```
cargo test -p world-sim --lib needs_system
cargo test -p world-sim --all-targets
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets --no-fail-fast
just verify ; just test-replay ; just test-fault-injection ; just test-population ; just test-e2e
```
