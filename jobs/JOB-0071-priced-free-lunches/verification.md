# JOB-0071 — Verification

| Field | Value |
| --- | --- |
| Verdict | **completed** (the two lunches are priced and pinned) / **partial** (CAP-044 still has the market gap, the money gap and the 120 g capacity) |
| Started from | `3f9400b` |
| Landed as | `225a963` (`15 个文件，+742 / −136`) |
| Rollback point | `3f9400b` |

## 1. Files

| File | Before | After | What changed |
| --- | ---: | ---: | --- |
| `crates/world-sim/src/systems/nature_world_system.rs` | 17,753 B | 18,318 B | the resource sync is a ceiling, not a floor |
| `crates/world-sim/src/systems/needs_system.rs` | 19,631 B | 20,954 B | `REST_HUNGER_RELIEF` 50 → 0, with the reasoning in the doc |
| `crates/world-sim/tests/nature.rs` | 24,893 B | 25,122 B | `a_second_resource_sync_...` replaced by the ceiling test |
| `tests/population/baseline.json` | 28,305 B | 28,753 B | six arms re-pinned, bands and reasons untouched |

Sizes are `git cat-file -p HEAD:<path>` on one side and the working-tree file on the other
(`.tmp/sizes-0071.py`).

## 2. The mechanism, as measured rather than assumed

| System | Cadence | What it does to `Location::food_stock` |
| --- | --- | --- |
| `resource_system` (id 4) | every 6 ticks | `min(stock + regen_per_tick, capacity)`, then feeds each hungry being 1 g for 400 bp of relief |
| `nature_world_system` (id 18) | **every tick** | before: `if target > stock { stock = target }`; after: `if target < stock { stock = target }` |

`regen_per_tick` has exactly one reader (`crates/world-sim/src/systems/resource_system.rs:85`; the
whole-tree scan in `.tmp/probe-regen.py` found no other non-declaration reference), and the
generator sets it to `(per_location / 100).max(1)`
(`crates/app-api/src/materialise.rs:259`). So growth had one owner and the natural layer overrode it
every tick — the larder was refilled to 25–80 % of capacity before it could be drawn down, and
starvation was unreachable in any arm with the natural layer on.

## 3. Behaviour evidence

### 3.1 The natural layer no longer stocks an empty larder

`the_natural_layer_caps_the_standing_crop_and_never_stocks_it` (`crates/world-sim/tests/nature.rs`)
builds a region with `food_capacity` 1,000 g, a site with `food_stock` 0, and a producer species with
3,000 g of biomass, then runs `NatureWorldSystem` alone on four consecutive days:

- after day 1 the stock is **exactly `Grams::ZERO`** — under the old floor it was restocked;
- after day 2 it is still zero (an accumulator would have stacked);
- starting above the ceiling (`overfull > ceiling`), one sync brings it **exactly to the ceiling**;
- a second sync at the ceiling changes nothing;
- starting *below* the ceiling (one third of it), one sync leaves the value untouched — the layer is
  not an accumulator in either direction.

The fixture asserts its own premises (`ceiling > 0 && ceiling < capacity`, `overfull > ceiling`) so a
degenerate target cannot make the test vacuous.

### 3.2 Resting recovers energy and does not touch hunger

`a_resting_being_recovers_energy_and_not_hunger` (`crates/world-sim/src/systems/needs_system.rs`)
asserts that the run emits **no `hunger=` mutation at all** and does emit `energy=1100`. The
assertion is about the absence of a mutation rather than about a smaller number, because the defect
was exactly "hunger neither rises nor falls": any test phrased as "less hungry than an idle being"
passes on the old behaviour as long as the two constants differ, and cannot notice them becoming
equal again. (The first version of my replacement asserted `changes[0] == "hunger=1000"` and failed:
the system only emits a mutation when the value actually moves, so there is no hunger mutation to
find. That failure is what made the assertion stronger.)

### 3.3 Every arm moves, and the trade ablation survives

`seed 1 / 1000 beings / 1000 ticks / realistic_earth / spawn even` (`.tmp/arms-0071.py`, raw JSON in
`.tmp/arms-0071/`):

| Arm | Before (JOB-0069/0070) | After | Δ deaths |
| --- | --- | --- | ---: |
| `trade_off` | 706 / 18 / 312 `8d1476794673d8c8` | 695 / 18 / **323** `5795e5903008fe59` | +11 |
| `trade_on` | 873 / 65 / 192 `8bd0c44dbb19877d` | 863 / 71 / **208** `d5920c373242fe67` | +16 |
| `movement_on` | 856 / 43 / 187 `000e17f6271ec5ed` | 846 / 51 / **205** `e3a8371b309cc8e0` | +18 |
| `world_live` | 901 / 7 / 106 `7c0b32a8865c08b9` | 888 / 9 / **121** `965f7449b579cd81` | +15 |
| `forage_only` | 906 / 36 / 130 `4af33918d6dddeda` | 885 / 37 / **152** `7663b73cc1085cbe` | +22 |
| `nature_live` | 1004 / 4 / **0** `577b06f5347f4819` | 982 / 3 / **21** `3c5de999c251c880` | **+21** |

The direct reading of the natural-layer change is the last row: `nature_live` went from **zero
deaths to 21**, i.e. the shipped-world arm can now starve. The five ablations move by +11 to +22
deaths because both edits reach them (`needs_system` and `resource_system` are in both registries);
`trade_off` moves least, which is what a world with the trade slice shut should do when food stops
being free.

The trade ablation itself is intact and is asserted by
`the_trade_slice_still_saves_lives_on_the_cold_frontier`: 695 alive / 323 dead with the trade slice
shut versus 863 / 208 with it open.

### 3.4 The population gate is green on the re-pinned baseline

`cargo test --manifest-path tests/population/Cargo.toml`:

| Suite | Result |
| --- | --- |
| `tests/baseline.rs` | **8 passed** — including `the_market_only_arms_still_produce_their_recorded_hashes`, `every_arm_stays_inside_the_committed_baseline_bands`, `the_trade_slice_still_saves_lives_on_the_cold_frontier`, `the_world_does_not_pack_itself_into_one_settlement`, `a_pile_up_is_reported_by_the_gate_and_not_only_by_this_file`, `no_band_is_wider_than_the_claim_it_guards` |
| `tests/budget.rs` | 3 passed |
| `tests/coverage.rs` | 4 passed |

No band width changed. That is deliberate: widening a band is how a gate stops being a gate, and the
alive counts moved by 1.6–2.5 %, well inside the 2.0 % / 3.0 % widths that were argued for in
JOB-0014 / JOB-0023.

## 4. Mutations

`.tmp/mutation-0071.py` (copy in `_mutations/driver.py`). Pristine
`nature_world_system.rs` = `bdc6f9cfea240291`, `needs_system.rs` = `9ae7e0d50c07455e`. Each round
restores pristine bytes, applies one mutant, runs `cargo test -p world-sim --test nature` **and**
`cargo test -p world-sim --lib needs_system` (two invocations joined in one round, because a single
`cargo test` with both a `--test` and a `--lib` filter only runs one of the targets), then restores
and re-checks the bytes.

| Mutant | Change | Verdict | Catcher |
| --- | --- | --- | --- |
| M1 | ceiling clamp reverted to `>` (floor again) | **KILLED** | `the_natural_layer_caps_the_standing_crop_and_never_stocks_it` |
| M2 | `REST_HUNGER_RELIEF` 0 → 50 | **KILLED** | `a_resting_being_recovers_energy_and_not_hunger` |

`KILLED 2/2`, `restore identical: True` after every round.

### 4.1 Why only two mutants

The two edits are two lines of policy, and each has a test whose whole purpose is to fail on the
other policy. Mutating anything else in these files (a cadence, a clamp bound, a doc comment) would be
mutating arithmetic that other suites already own — `values_clamp_instead_of_wrapping` covers the
clamps, `a_short_run_is_bounded_in_absolute_terms` covers the log budget, `every_arm_stays_inside_...`
covers the arms. Adding mutants with no distinct claim would inflate the table without adding
evidence.

## 5. Gates

| Gate | Result |
| --- | --- |
| `cargo fmt --all -- --check` | **0** |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | **0** |
| `cargo test -p world-sim --all-targets --no-fail-fast` | 651 lib + all suites, **0 failed** |
| `cargo test --workspace --all-targets --no-fail-fast` | **0** |
| `just verify` | **0** (`python 689 passed`, boundary 0 violations, kernel-vectors 3,418 B / 44, world-golden 234 / 33 — no golden regeneration) |
| `just test-replay` | **0** |
| `just test-fault-injection` | **0** (`result=PASS windows=3/3`) |
| `just test-population` | **0** |
| `just test-e2e` | **0** (after `test-e2e-rebuild`) |

`kernel-vectors` and `world-golden` did **not** need regenerating: both changes are behaviour inside
the tick, not wire shape, and `SchemaVersion` stays 6.

## 6. Deviations

1. **Two tests were rewritten, not added.** `a_second_resource_sync_does_not_add_the_same_food_twice`
   described the floor as the correct semantics — it asserted `third == second.max(target)`, i.e. that
   a sync raises the stock. The test name ("does not add the same food twice") is about the
   accumulator risk, and the new test keeps that concern while asserting the ceiling. Similarly
   `a_resting_being_gets_less_hungry_and_more_energetic` asserted `hunger=950`, which is the defect.
   Both replacements fail on the old behaviour (see §4).
2. **The `Rest` fix is in `needs_system`, not in `decide_intent`.** Pulling the 50 bp down to 0 removes
   the free loop without changing which intent a being picks, so the decision table stays untouched
   and no exit from the oscillation had to be invented.
3. **The natural layer now writes only downward**, so `SetFoodStock` from that system can only lower a
   value. The mutation type is unchanged (no new `Mutation` variant), so the conflict set stays at
   **523** and `SchemaVersion` stays 6.
4. **All six arms were re-pinned rather than only `nature_live`.** Unlike JOB-0069 (where the five
   ablations were provably unaffected), both edits here sit in systems that the ablations register, so
   holding the old numbers would have meant shipping a stale baseline that fails on the next run.
   Every arm has before/after numbers in §3.3.
5. **The mutation driver's first run aborted on a false red.** It passed a narrow `env` (only `PATH`
   and `CARGO_TARGET_DIR`) to the child, which made the rustup shim try to re-sync the toolchain over
   the network and fail with `dns error (os error 11003)`. The driver refuses to attribute anything
   when the pristine tree is red, which is why it printed "the pristine tree is not green" instead of
   reporting two KILLEDs it had not proved. Fixed by inheriting `os.environ`.

## 7. Not verified

1. **No arm where food is *tight* for a long run.** 1,000 ticks on seed 1 is the harness's shape; a
   100,000-tick run would tell whether these constants settle into an equilibrium or into a famine
   spiral.
2. **Only seed 1.** The cross-seed scan (JOB-0054) is a separate harness and was not re-run; seeds 2–6
   may behave differently now that deaths are reachable.
3. **`realistic_earth` only.** No other archetype has been measured under the priced model.
4. **No sweep of `FEED_RELIEF` or `HARVEST_PER_BEING`.** Both are inherited constants; this job did not
   calibrate them, it only removed the two things that made them unreachable.
5. **The stage thresholds were not touched** — that is G5, and it must be calibrated now that food
   binds, not before.
6. **No measurement of the `--nature all` registry** (JOB-0070's `WithNatureAndLaw`); the 21-death
   figure is `Layers::WithNature`.

## 8. Capability

CAP-044 stays **partial**. What this job closes is the claim that food is a constraint at all: before
it, the shipped registry could not starve anyone. What remains is what CAP-044's row already lists —
locations without a market are still unreachable, there is still no wallet so "money" has no holder,
and the 120 g per-route cap has not been re-measured under the priced model.

## 9. Conclusion

The two things that made starvation unreachable were both real and both measurable: a resource sync
applied as a floor, and a rest that relieved exactly the starvation rate. Pricing them moved
`nature_live` from **0 deaths to 21**, kept the trade ablation intact (695 / 323 vs 863 / 208), and
left every population band at the width it was argued with. The baseline is re-pinned with before and
after measurements for all six arms, two mutants are killed by tests written to fail on the old
behaviour, and the gates are green.

G5 can now be calibrated against a world where food binds — which is the only kind of world in which
a population threshold means anything.
