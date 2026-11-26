# JOB-0068 — verification

| field | value |
| --- | --- |
| Verdict | completed |
| Commit | `fdf1a76` (`7 个文件，+300 / −16`) |
| Started from | `fe76dd5` |
| Mutation evidence | `_mutations/` |

## 1. What changed

| file | before | after | what |
| --- | ---: | ---: | --- |
| `crates/world-sim/src/systems/needs_system.rs` | 15,641 B | 19,631 B | `forage_deltas(has_food)`, the run path routed through it, three tests (two new, one rewritten) |

No other file changed. `META` is untouched: the needs system still reads `[Society]` and writes
`[Society, Narrative]`, so the conflict set is still 523 and `registry_validation` was not touched.

## 2. The decision that shaped the patch

The tempting implementation was to debit the location's `food_stock` from the needs system. That
would have made `needs_system` a `Physical` writer, which restates the parallel-conflict set, gets
this system into a write-write pair with `resource_system`, and duplicates a debit that already
exists — `resource_system` takes one gram per standing being every sixth tick and pays
`FEED_RELIEF` for it.

So this job fixes the half that was actually wrong: **whether the search could have found
anything**. Which being takes the gram stays one system's job. The consequence is stated plainly
in the contract: this is availability, not consumption.

## 3. Behaviour evidence

### 3.1 Empty ground does not feed

`foraging_on_empty_ground_makes_a_being_hungrier_not_fed` starts from hunger 1,000 bp on a
location holding `0 g` and no market, sets `Forage`, and asserts the change set says
`hunger=1050` (the plain decay) and `energy=970` (the foraging effort). Before the patch the same
fixture produced `hunger=980`.

### 3.2 Food in reach feeds, and it is faster than idling

`a_foraging_being_where_food_grows_loses_hunger_faster_than_an_idle_one` gives the same fixture
`50 g`, then runs `Idle` and `Forage` side by side: `hunger=1050` against `hunger=980`. The
precondition is now part of the test's name, because without it the old assertion was measuring a
search that had nothing to find.

### 3.3 The market granary counts

`foraging_from_the_market_granary_counts_as_food_in_reach` puts 10 g of `GoodId::GRAIN` in the
location's market and leaves `food_stock` at zero: hunger still falls to 980. `has_food` is an
"either" predicate and both halves are now pinned, so changing one cannot silently change the
other.

## 4. Mutation

| id | mutation | result | killer |
| --- | --- | --- | --- |
| M1 | `forage_deltas(has_food(...))` → `forage_deltas(true)` (the search always finds something) | **KILLED** | `foraging_on_empty_ground_makes_a_being_hungrier_not_fed` — `11 passed; 1 failed` |

pristine `needs_system.rs` sha256[:16] = `3ae9ae12ca7cb0b4`; restored byte-identical
(`restored identical: True`) and the post-restore run is `12 passed`.

## 5. What the measured worlds say — nothing moved

The honest headline is that **this changed no measured population number**, and it is worth
recording why rather than claiming a win.

Five census arms (seed 1 / 1,000 beings / 1,000 ticks / `realistic_earth` / spawn even), before
and after the patch — identical in every field, including `state_hash`:

| arm | alive | births | deaths | top site share | hash |
| --- | ---: | ---: | ---: | ---: | --- |
| `trade_off` | 706 | 18 | 312 | 11.5% | `8d1476794673` |
| `trade_on` | 873 | 65 | 192 | 9.3% | `8bd0c44dbb19` |
| `movement_on` | 856 | 43 | 187 | 9.5% | `000e17f6271e` |
| `world_live` | 901 | 7 | 106 | 9.0% | `7c0b32a8865c` |
| `forage_only` | 906 | 36 | 130 | 8.9% | `4af33918d6dd` |

The natural-layer arm is the same story: `--nature on` gives `alive 1004 / births 4 / deaths 0`,
top site 8.17%, hash `577b06f5347f` — the same counts JOB-0066 recorded.

The reason is that JOB-0066 makes `Forage` and `Move` prefer locations that *have* food, and the
natural layer keeps `food_stock` positive nearly everywhere, so every being that forages is
already standing where a search can succeed. The free lunch was real in the model and inert in
these configurations — which is exactly the kind of defect that survives every measurement until
it does not. `tests/population/baseline.json` is therefore **untouched**.

## 6. Gates

```
cargo test -p world-sim --lib needs_system                      12 passed
cargo test -p world-sim --all-targets                           651 lib + 30 suites, 0 failed
cargo fmt --all -- --check                                      0
cargo clippy --workspace --all-targets --all-features -D warnings   0
cargo test --workspace --all-targets --no-fail-fast             183 个 test result 行 / 0 失败
just verify / test-replay / test-fault-injection / test-population / test-e2e    全部 exit 0（verify、replay、faults 3/3、population 60.3 s、e2e 在 `test-e2e-rebuild` 之后 freshness ok）
```

## 7. Deviations

1. The old test `a_foraging_being_loses_hunger_faster_than_an_idle_one` encoded the defect it was
   supposed to catch: its fixture had no food and it asserted the relief anyway. It was rewritten
   to name its precondition rather than deleted.
2. `has_food` lives in `cognition` and is reused rather than re-derived. Two predicates for "is
   there food here" would drift exactly like `TechNode` and `TechId` did (JOB-0065).
3. `intent_deltas` keeps returning the successful-search numbers, because callers and the module
   table read it as "what the intent does"; the failure case is a separate function so it cannot
   be reached by accident.

## 8. Not verified

1. Nothing measures how much of the food a forager actually takes, because the needs system does
   not take any: `resource_system`'s one-gram-per-being-per-six-ticks is independent of intent.
   A world where foraging should out-eat idling is not modelled and is not claimed.
2. The five arms are seed 1 only; the JOB-0054 seed scan was not repeated, since nothing moved.
3. `--nature on` is measured but still not the census default, so this is not evidence about a
   registry that ships the natural layer.

## 9. Conclusion

The intent that could not fail now can. That is a smaller change than JOB-0066 — and the measured
worlds say so — but it is the precondition for registering the natural layer: with the free lunch
in place, a nature-on default would have been a world where hunger was decorative.
