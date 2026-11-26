# JOB-0069 verification — the natural layer reaches the registry

| field | value |
| --- | --- |
| 判定 | **completed**（注册已闭合；自然层食物下限作为债转 G5，见 §7） |
| job | JOB-0069（G4） |
| base commit | `6516614` |
| landing commit | `82552bd` |
| scale | `28 files changed, 2542 insertions(+), 158 deletions(-)` |
| capabilities | CAP-044（仍 partial）、CAP-051（仍 partial） |

## 1. What changed

| file | bytes | lines | what it now holds |
| --- | ---: | ---: | --- |
| `crates/world-sim/src/systems/mod.rs` | 21,490 → **22,524** | 428 | `default_registry_where(keep)`; `default_registry()` = `default_registry_where(\|_\| true)` |
| `tools/dev/worldctl/src/census.rs` | 46,057 → **49,120** | 1,181 | `ABSENT_SYSTEM_IDS` (16 ids) + subtraction-derived registry + `the_census_registry_is_the_shipped_batch_minus_this_list` |
| `tools/dev/worldctl/src/bin/census.rs` | 8,219 → **9,093** | 204 | `--nature on\|off\|all`, default `on`; `all` is reachable for the first time |
| `tests/population/src/lib.rs` | 23,435 → **24,759** | 631 | `Arm.nature`, `ARMS` 5 → 6, `Baseline::measure` picks `Layers` per arm, `frontier_violations(…, arm)` |
| `tests/population/tests/coverage.rs` | 6,181 → **8,060** | 185 | `the_default_run_registers_the_natural_layer` |
| `tests/population/tests/budget.rs` | 4,516 → **5,104** | 111 | two bounds re-calibrated against the shipped registry, both sides measured |
| `tests/population/baseline.json` | 24,910 → **28,305** | 348 | five ablations restored bit-identical; `nature_live` added |

## 2. The door that was missing

`crates/app-api` opens every world with `world_sim::default_registry()`, which has always held
`NatureWorldSystem` (18) and `NatureLifeSystem` (19) —
`crates/app-api/src/catalog.rs:219`, `crates/app-api/src/export/import.rs:288`,
`crates/app-api/src/test_support.rs:93/105`. The population harness built its own 17-system
registry by hand instead, so the natural layer ran in the product and not in the measurement.
That is why `docs/05` had to name two doors: the state door (JOB-0017) and this one.

The fix is that measurement and production are now one list with two predicates, and the harness's
difference from it is a **subtraction with a gate** — a 38th system cannot be added without the
census saying what it does with it.

## 3. Behaviour evidence

### 3.1 Before and after, five arms, seed 1 / 1,000 beings / 1,000 ticks / `realistic_earth` / spawn even

| arm | 17 systems (old numbers) alive/births/deaths | 19 systems (shipped) alive/births/deaths | top site share |
| --- | --- | --- | ---: |
| trade_off | 706 / 18 / 312 | 1009 / 16 / 7 | 8.52% |
| trade_on | 873 / 65 / 192 | 1012 / 16 / 4 | 8.50% |
| movement_on | 856 / 43 / 187 | 1002 / 4 / 2 | 8.08% |
| world_live | 901 / 7 / 106 | 1004 / 4 / **0** | 8.17% |
| forage_only | 906 / 36 / 130 | 1010 / 10 / **0** | 8.51% |

`state_hash` per arm (shipped registry): `03c529c926d1a944`, `5eaaf4cc60b28d91`,
`add720b3ae41c360`, `577b06f5347f4819`, `3e4865e766328d66`.

### 3.2 The switches stop mattering under the natural layer

The point of JOB-0014 was that opening the trade slice saves lives: it measured +53 on the cold
frontier with 17 systems. Under the shipped 19 the same switch moves the population from 1009 to
1012 — **+3**, and the frontier deaths it was supposed to reduce are zero everywhere. Movement is
−7, forage +1. The four switches together are worth about 0.3% of the population.

This is not a measurement error. It is the natural layer's food floor (§7) making hunger
non-binding, and it is the reason §4 exists.

## 4. The design decision, including the one I threw away

The obvious move — re-pin all five arms to the shipped registry — was implemented first and then
**rejected on evidence**. It produced five bit-identical hashes and two red tests
(`the_trade_slice_still_saves_lives_on_the_cold_frontier`: `trade effect: alive 1009 → 1012 (+3)`,
baseline demands ≥ +30; `every_arm_stays_inside_the_committed_baseline_bands`:
`world_live: frontier: the run recorded no deaths at all`, same for `forage_only`).

Widening the bands to fit would have turned JOB-0014's and JOB-0023's design decisions into
decorations and produced a population gate that can never fail. So instead:

* the five ablations stay measured in `Layers::CensusOnly` — the registry their bands were argued
  in — and their hashes are **bit-identical to the committed values** (`8d1476794673d8c8`,
  `8bd0c44dbb19877d`, `000e17f6271ec5ed`, `7c0b32a8865c08b9`, `4af33918d6dddeda`);
* one new arm, `nature_live` (all switches, `Layers::WithNature`), records the registry the game
  actually runs: **alive 1004 / births 4 / deaths 0**, hash `577b06f5347f4819`;
* its `deaths_percent` band is **0.0** — an exact comparison, because a percentage of zero is not a
  band. The first death in the shipped registry fails the arm, which is the wanted behaviour while
  the food floor is unpriced.

`frontier_violations` learned the difference between the two: "a run with no deaths is a broken
measurement" stays true for ablations and is false for an arm measured in the natural layer, where
zero deaths **is** the measurement and the share-based claim has nothing to be a share of.

## 5. The log budget, re-calibrated with both numbers

Measured with the census bin on the shipped registry, seed 1 / 200 beings / `realistic_earth` /
spawn even:

| ticks | events_kept | events_peak | events_total (unpruned) |
| ---: | ---: | ---: | ---: |
| 500 | 2,379 | 2,379 | 3,299 |
| 1,000 | **3,126** | 3,129 | **6,062** |
| 4,000 | 4,752 | 4,779 | 22,672 |

* `a_short_run_is_bounded_in_absolute_terms`: 3,000 → **5,000**. Not "3,126 rounded up": 5,000 sits
  between the measurement and what the same shape produces with no prune at all (6,062), so the
  bound still fails a harness that stopped pruning.
* `the_log_stops_growing_with_the_tick_count`: 2× → **3×**. Measured 2,379 → 4,752 (ratio 2.00) for
  8× the ticks; a linear log is 8×. 3× keeps 4× of separation from linear while allowing for the
  longer retained tail the natural layer produces (it was 1.66 before).

## 6. Gates (quiet tree, all exit 0)

```
cargo fmt --all -- --check                                              0
cargo clippy --workspace --all-targets --all-features -- -D warnings     0
cargo test --workspace --all-targets --no-fail-fast                      0 (all `test result: ok`)
cargo test --manifest-path apps/studio/src-tauri/Cargo.toml              41 passed
pnpm -C apps/studio exec tsc --noEmit                                    0
pnpm -C apps/studio exec vitest run                                      38 files / 511 passed
just verify                                                              0 (python 689 passed)
just test-replay                                                         0 (4 passed)
just test-fault-injection                                                0 (result=PASS windows=3/3)
just test-population                                                     0 (77.0 s)
just test-e2e                                                            0 after rebuild (ready_in=0.44s)
```

`just test-e2e` first run was **exit 4 `stale-by 16.6m`** (`apps/studio/src/cards/cardBatchRunner.ts`
newer than the host exe). `just test-e2e-rebuild` → PASS, freshness ok. That is the gate doing its
job, not a defect.

Population suite by file: `baseline.rs` 8 passed, `budget.rs` 3 passed, `coverage.rs` 4 passed.

## 7. Deviations and the debt this hands forward

1. **The five ablations were not re-pinned.** See §4. Recorded because the alternative (widening the
   bands) would have been the silent version of the same action.
2. **`--nature all` was dead code.** The argument was accepted and ignored since it was written;
   `Layers::WithNatureAndLaw` could not be reached from any command line. Now reachable.
3. **Three documents repeated a false count.** `tools/dev/worldctl/src/census.rs:840-842` and
   `tests/population/tests/coverage.rs:101-105` claimed the production registry is 4 systems larger
   than the census's. It was 20. Both corrected.
4. **`nature_live` records `deaths_percent = 0.0`.** Deliberate: see §4. It will have to be revisited
   the moment the food floor is priced (G5).
5. **`baseline.json` had a stray `world.nature` key** from a first draft. Removed — `World` has no
   such field, and a key serde ignores is a comment that lies.
6. **The debt, named rather than fixed.**
   `crates/world-sim/src/systems/nature_world_system.rs:251-265` raises every location's stock up to
   `resource_sync::target_stock(capacity, producers, output_bp)` whenever the target is above the
   current stock. The comment calls it "a floor, not an assignment" and that is exactly what it is:
   a floor that never falls. With `resource_system` (id 4, every 6 ticks, 1 g per being,
   `FEED_RELIEF = 400 bp`) nothing is ever empty, hunger never reaches the death threshold, and the
   natural layer records 0 deaths where the ablations record 46–312. Pricing it changes every
   population number again, so it is G5's first prerequisite, not this job's work. What this job
   guarantees is that the number is now measured and pinned — a zero in the baseline rather than a
   zero in nobody's report.

## 8. Not verified

* The natural layer's **performance** in the shipped registry is measured (`tick/s`, `mean` and
  `p99` are in the report) but those numbers are not pinned by any gate; a regression would be
  visible only by re-running the census by hand.
* `--nature all` (21 systems, including the law layer) was exercised for 100 beings / 10 ticks only.
  No arm pins it.
* Only `realistic_earth` and only seed 1 are pinned in `baseline.json`; the cross-seed behaviour is
  in JOB-0054's scan and was not re-run against the shipped registry.
* The zero-death observation is a fact about this model, not a claim that the model is right.
  Nothing here asserts the world *should* have deaths under the natural layer.

## 9. Conclusion

The natural layer is in the registry the game opens and in the registry the harness measures. The
five historical ablations are untouched, so every number they encode still means what it meant; one
new arm records the shipped registry, including the uncomfortable part — 0 deaths and switches worth
0.3%. The uncomfortable part is written down as debt with a location and a mechanism, not absorbed
into a wider band.
