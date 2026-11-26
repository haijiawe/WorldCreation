# JOB-0066 — Verification

| Field | Value |
| --- | --- |
| Verdict | completed |
| Commit | `d455dbc` (`18 个文件，+539 / −108`) |
| Started from | `bdfb585` |
| Gate | `cargo test --workspace --all-targets` 183 suites / `just test-population` 8+3+3 / `just verify` / `just test-replay` / `just test-fault-injection` / `just test-e2e` |

## 1. Files

| File | Before | After | What changed |
| --- | ---: | ---: | --- |
| `crates/world-sim/src/systems/movement_system.rs` | 28,627 | 31,127 | `Forage`/`Move` rank locations with room; `Socialize` unchanged |
| `crates/world-sim/src/systems/nature_life_system.rs` | 22,308 | 24,063 | Migration picks the roomiest neighbour, capped by seats |
| `crates/world-sim/tests/cognition.rs` | 33,505 | 36,154 | Migration test asserts room; new ceiling test |
| `tests/population/baseline.json` | 24,833 | 24,910 | `world_live` re-pinned only |
| `tests/population/tests/baseline.rs` | 18,893 | 19,783 | Pile-up test derives the site instead of naming one |

No new modules, no schema change, no generator-version change, no event kind.

## 2. How the root cause was found

The abnormal number was **88.9% of survivors in one location**, found while measuring what registering
the natural layer in the census would do. A 2×2 ablation isolated the layer from the movement code:

| Combination | alive | share in the fullest site |
| --- | ---: | ---: |
| nature on / movement on / trade on (the G4 default) | 1,929 | `ice_cap site 1` 88.9% |
| nature on / **movement off** / trade on | 1,768 | `ice_cap site 1` 82.0% |
| nature on / movement on / **trade off** | 1,855 | `ice_cap site 1` 54.2% |
| nature on / movement off / trade off | 1,486 | `ice_cap site 1` 82.4% |
| **nature off** / movement off / trade on (the committed default) | 906 | `ice_cap site 1` 8.9% |

Turning the movement system off left 82% in one site, so the player-facing movement code was not the
main cause. A throw-away probe (deleted, `crates/app-api/tests/zzz_caps_tmp.rs`) then ran the real
world for 1,000 ticks and printed each location's `food_capacity` and resident count:

- `ice_cap site 1`: `food_capacity` **never changed** (1,300 g, a ceiling of 81), yet 755 beings lived
  there and `stock` was 0.
- `tropical_rainforest site 1`: 81 seats, 971 residents.

So seats were not being enforced, and the two places seats were skipped were movement and migration.

## 3. Behaviour before and after

Same world, same seed, same 1,000 ticks:

| Measurement | Before | After |
| --- | ---: | ---: |
| `world_live` alive | 1,929 | **1,004** |
| `world_live` births | 929 | 323 |
| `world_live` deaths | 0 | **106** |
| fullest site, `world_live` | 88.9% | **8.99%** |
| fullest site, `trade_off` | — | 11.47% |
| fullest site, `trade_on` | — | 9.28% |
| fullest site, `movement_on` | — | 9.46% |
| fullest site, `forage_only` | — | 8.94% |

Deaths returning is the point: the natural layer had been keeping the door of hunger permanently open,
and the pile-up was the shape of a world where everyone could reach the one place with food.

## 4. Binding tests

| Test | File | What it refuses |
| --- | --- | --- |
| `a_hungry_crowd_migrates_into_the_room_the_granary_has` | `crates/world-sim/tests/cognition.rs` | A migration that sends more beings than the destination has seats (150 beings, a 2,600 g farm: 162 seats) |
| `a_crowd_never_stands_above_the_ceiling_of_its_land` | `crates/world-sim/tests/cognition.rs` | Any location ever holding more beings than its food capacity implies, checked every tick |
| `a_pile_up_is_reported_by_the_gate_and_not_only_by_this_file` | `tests/population/tests/baseline.rs` | A settlement line that does not name a site actually holding the fullest count |
| `the_world_does_not_pack_itself_into_one_settlement` | `tests/population/tests/baseline.rs` | Any arm above the committed 20% ceiling |

The old migration test had to change, and the reason is worth recording: it fed 400 beings into a farm
holding 2,600 g and asserted they all arrived. That is a 162-seat place receiving 404 people — the test
was asserting the defect. It now uses 150 beings and asserts `population_at(farm) <= capacity_for(2_600)`.

## 5. Mutation

Driver: `.tmp/mutation-0066.py` (copy in `_mutations/driver.py`). Pristine
`crates/world-sim/src/systems/nature_life_system.rs` sha256[:16] `40d2844ae31be61b`, restored
byte-for-byte after each round.

| Mutation | Caught by | Verdict |
| --- | --- | --- |
| M1: `seats = ceiling.saturating_sub(residents)` → `seats = ceiling` (migration ignores who already lives there) | `a_crowd_never_stands_above_the_ceiling_of_its_land` | KILLED |

One mutation, not the usual five, because the surface is small: the fix is two functions, and only the
subtraction has a meaningful wrong version. A second mutation — reverting `richer_per_resident` to
first-match — was considered and dropped: it cannot be caught by the 150-being test, which has one
destination, so writing it would have produced a survivor that says nothing.

**Deviation recorded honestly:** the driver's post-restore step printed `exit: 1` because the script
built its own `PATH` for a child process and broke it. Re-running `cargo test -p world-sim --test
cognition` directly after the restore gives **28 passed**. The mutation result stands; the driver's
own health check was at fault.

## 6. Baseline re-pin

Only `world_live` moved. The other four arms are unchanged **field by field**, which is the evidence
that the fix acts only where the natural layer is on and the world is lush:

| Arm | alive | births | deaths | state_hash |
| --- | --- | --- | --- | --- |
| `trade_off` | 706 | 18 | 312 | unchanged |
| `trade_on` | 873 | 65 | 192 | unchanged |
| `movement_on` | 856 | 43 | 187 | unchanged |
| `forage_only` | 906 | 36 | 130 | unchanged |
| `world_live` | 961 → **901** | 7 | 46 → **106** | `741d51155d10…` → `7c0b32a8865c…` |

No band was changed. The re-pin added 77 bytes to `baseline.json`, all of them measured fields.

## 7. Gates

```
cargo fmt --all -- --check                                       0
cargo clippy --workspace --all-targets --all-features -D warnings 0
cargo test --workspace --all-targets --no-fail-fast             183 个 test result 行 / 0 失败
cargo test -p world-sim --test cognition                        28 passed
just test-population                                            8 + 3 + 3 passed
just verify                                                     0
just test-replay                                                0
just test-fault-injection                                       0
just test-e2e                                                   0
```

## 8. Deviations

1. The pile-up test was edited, not because it was inconvenient but because it hardcoded a
   measurement (`tropical_rainforest site 1`) as a fact. It now reads the fullest count from the
   report and requires the gate's line to name *some* site holding that count — necessary because 81
   survivors tied between `ice_cap site 1` and `tropical_rainforest site 2`, and which one the gate
   names is not this test's business.
2. The migration test's fixture changed size (400 → 150 beings) for the reason in §4.
3. The natural layer is still out of the committed baseline: `census` defaults to `--nature off`.
   G4's effect is measured but not yet committed.
4. `Forage` still relieves hunger with no stock to eat. Left as a separate decision.
5. **A JOB-0067 regression that only the whole-repo gate found.** `just verify` failed on
   `boundary-check --test cli` with four `database-ownership` violations in
   `apps/studio/src/approvals/{ApprovalsPanel.tsx,errors.ts}`: the approvals panel told the user the
   queue lives in `<data_dir>/agent/agent.sqlite`. JOB-0061 had moved that file's ownership to
   `world-store`, so a `studio-ui` file naming it is a violation by the rule as written. The copy now
   says "the approvals database under `<data_dir>/agent/`" — a reader does not need the filename, and
   the rule stays strict rather than gaining an exception for prose. Seven files under
   `apps/studio/src` were rewritten; `tsc` stayed at 0 and all 485 studio tests stayed green. This is
   the second time in three jobs that a frontend change passed its own tests while breaking a
   whole-repo rule, which is the argument for never accepting a unit's own gate as the gate.

## 9. Not verified

- Whether these three defects were the *only* reason deaths went to zero under the natural layer. The
  measurement shows the pile-up is fixed and deaths return; it does not prove the remaining balance is
  right.
- Behaviour on other seeds and other archetypes. Every number here is seed 1, `realistic_earth`.
- The interaction with cross-region trade at scale: trade volumes moved (`52,715 / 45,949 / 6,766 /
  63,696` for `world_live`) but no claim is made about whether that is the right volume.
- Long runs. 1,000 ticks only; a 10,000-tick run might reveal a slower pile-up.

## 10. Conclusion

The world no longer stacks its people into one valley, deaths are back, and every path that moves a
being now asks whether there is room. `world_live` is re-pinned with both numbers recorded; the other
four arms did not move at all, which is the control. The natural layer can now be registered (G4) on a
world whose movement code is not lying about capacity — which was the condition for merging it.

CAP-044 stays **partial**: the remaining gaps are locations without a market still being unreachable,
currency inflation, and the 120 g per-route capacity never re-measured under the grid metric.
