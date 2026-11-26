# JOB-0054 — cross-seed scan and the fifth switch combination

| 项 | 值 |
| --- | --- |
| 判定 | **completed** (this slice)；CAP-044 仍 **partial** |

Status: completed (this slice). Capability CAP-044 stays **partial**.

Starting commit `a83b399`. Rollback point `a83b399`.

**Verdict, one line:** the ablation gained the one switch combination it was missing, and the
cross-seed sweep it never had — and that sweep found that the trade claim in `baseline.json` holds
on four seeds out of five and is **zero** on the fifth.

## 1. What was missing, in the gate's own terms

`tests/population/baseline.json` carried four arms: `trade_off`, `trade_on`, `movement_on`,
`world_live`. They cross trade × movement × everything-on, which leaves one combination unmeasured:
**forage on, movement off** — eat what grows here without walking to it. JOB-0017 §4 called this out
as the remaining switch setting; nothing measured it until now.

Every population number in the repository is from **seed 1**. `docs/06`'s CAP-044 row lists "census
is a single point rather than a parameter sweep, no cross-seed scan" as one of the four reasons the
capability is partial.

## 2. The fifth arm

`forage_only`: trade on, movement off, forage on. Seed 1 measures **907 alive / 36 births / 129
deaths**, state hash `614112c2a3696c3f…fd6af231`.

Its bands are its own, each with a stated width:

| band | value | why |
|---|---|---|
| `alive_percent` | 2.0 | ±18 of 907; the cohort perturbation moves the market-only arms by ≤1.2%, and closing the forage channel puts this arm back at 874 — 3.6% below, outside the band |
| `births_absolute` | 4 | this is the most fertile of the five arms, so a ±1% cohort moves births by ±2 here |
| `deaths_percent` | 3.0 | complement of `alive`; reopening movement drops deaths to 107, 17% below |
| `location_deaths_absolute` | 20 | largest single site is 56; a cohort change moved one site by ≤9 |
| `transport_percent` | 10.0 | slightly more trade than `trade_on` (51,418 vs 51,181 g) because fewer people die before eating |
| `grain_percent` / `grain_absolute` | 5.0 / 40 g | same two-regime argument as the other arms |

`just test-population` now runs **11 tests, all green**, and the settlement ceiling still holds on
the new arm (8.93% in one site against an 11.53% ceiling).

**An incidental finding**: `forage_only` is the arm that saves the ice caps outright — ice-cap deaths
are **0** at seeds 1 and 2, against 144/29 (trade off/on) — but it moves the deaths to the tundra and
the dry continental sites instead of removing them. Survival is a reallocation as much as a gain.

## 3. The cross-seed scan

`tests/population/seed-scan.ps1` (run as `just test-seed-scan`) measures all five arms over seeds
1–5 and asks the committed claim a direct question. 25 census runs, each recorded as JSON under
`.tmp/seed-scan/` and copied into `_mutations/runs/` (30 files: 25 runs plus re-runs).

| seed | cold-frontier reduction | alive delta | `>= 10%`? | `>= 30`? |
|---|---:|---:|---|---|
| 1 | 39.2% | +168 | yes | yes |
| 2 | 42.3% | +162 | yes | yes |
| 3 | 34.2% | +75 | yes | yes |
| **4** | **0.0%** | **0** | **NO** | **NO** |
| 5 | 30.3% | +61 | yes | yes |

### 3.1 Seed 4 is not a broken arm — it is a world where trade saves nobody

The obvious explanations were checked and each is excluded by the recorded numbers:

| hypothesis | measurement | verdict |
|---|---|---|
| trade did not run | `trade_on` shipped **27,665 g** at seed 4 | excluded |
| cargo did not reach the cold sites | `continental_dry` went **0 → 583 g**, `ice_cap` stocked | excluded |
| the arm measured something else | `trade_on` seed 4 = 731 alive, the same as `trade_off` | it is the same world |
| the run was not deterministic | two runs of each arm agree bit for bit (`two_runs_of_the_same_seed_are_bit_identical`) | excluded |

What the numbers do show is that on seed 4 the people who die are not dying **of hunger that could be
carried to them**:

```
ice_cap deaths, seed 4:   trade_off 142   trade_on 142   movement_on 144
                          forage_only 140   world_live 112
alive, seed 4:            trade_off 731   trade_on 731   movement_on 729
                          forage_only 781   world_live 845
```

Feeding them where they stand (`forage_only`) or letting them walk away (`world_live`) does help;
stocking a market beside them does not. That is a real property of that world's geography and
starting population, and it is the kind of thing a single-seed baseline silently assumes away.

### 3.2 What changed in the repository, and what deliberately did not

Changed: the arm, its bands, the seed dependence recorded in `baseline.json`'s `extended_by`, and a
script that reproduces the sweep.

**Not changed:** the two claims and their thresholds. The gate still runs seed 1 and still fails if
the reduction drops below 10% or the delta below 30. Widening the bands to accommodate seed 4 would
have destroyed the only thing they are for.

## 4. Three defects this job made in its own tooling, and how each showed up

1. **`[int[]] $Seeds` parsed `-Seeds 1,4` as seed 14.** The scan then measured a seed nobody asked
   for and reported on it. Fixed by taking strings and splitting on `[,;\s]+`, so `1,4`, `1 -Seeds 4`
   and `"1,4"` all mean the same thing.
2. **`{{ SEEDS }}` in the recipe expanded to `1 4`**, so PowerShell bound `1` to `-Seeds` and
   treated `4` as a stray positional argument — silently scanning one seed while the command line
   said two. Fixed by quoting the expansion.
3. **With no arguments, `{{ SEEDS }}` expanded to the empty string**, overriding the script's default
   and failing with "no seeds given". Fixed with just's conditional: pass `-Seeds` only when there is
   something to pass.

All three were silent-wrong-answer bugs rather than crashes, which is why each is now pinned by the
way the recipe is written.

## 5. Gates

| Gate | Result |
|---|---|
| `just test-population` | **exit 0**, 11 tests (was 11 with four arms; the new arm added assertions, not tests) |
| `just test-seed-scan` | exit 0, five arms × five seeds, `the claim FAILS on seed(s): 4` |
| `just verify` | **exit 0** (studio 354 + contracts 27 + boundary check + every Rust target) |
| `just test-replay` | exit 0, 4 passed |
| `just test-fault-injection` | exit 0, `result=PASS windows=3/3 repeats=1` |
| `just test-e2e` | **exit 4 first** (stale), then `test-e2e-rebuild` and re-run **exit 0**, `freshness=ok` |

## 6. Deviations

1. **`forage_only` is last in `ARMS`, not in switch order.** The order is the report order and the
   four existing arms are quoted by position in older verification files.
2. **The scan runs one archetype, one population, one horizon.** `realistic_earth`, 1,000 beings,
   1,000 ticks — the same world the baseline uses, so the numbers are comparable; a different world
   shape is a different sweep.
3. **The scan is not a gate.** It exits 0 on a failing seed by design. The prose next to it says so.
4. **Seed 4's mechanism is inferred, not measured.** "These people are not dying of carried hunger"
   follows from the numbers; *what* they are dying of has not been instrumented.

## 7. Not verified

1. **Why seed 4 differs.** The cause is not instrumented: the scan shows the effect (cargo arrives,
   deaths unchanged) and excludes the obvious explanations, but the actual death mechanism on that
   seed is an inference.
2. **Seeds beyond 5.** Five seeds show a claim that fails once; how often it fails in general is
   unknown.
3. **Other archetypes.** All five arms and all five seeds use `realistic_earth`.
4. **Whether the fifth arm generalises.** `forage_only` is now measured at five seeds, but its bands
   are argued from seed 1 only, like the other four.

## 8. Conclusion

The ablation has the combination it was missing and the sweep it never had. The sweep's result is
more useful than a confirmation would have been: **the trade claim is a property of four seeds out of
five**, and on the fifth the people who die are not saved by food arriving — which is precisely the
assumption a single-seed baseline had been carrying.

The capability stays partial: this documents a seed dependence rather than removing it, and CAP-044's
other three gaps (pseudo-metric hops, unmodelled inflation, uncalibrated throughput) are untouched.

## 9. Commit

- Commit: e4ab6b4
- Scale: **35 files changed, 588 insertions(+), 5 deletions(-)**
