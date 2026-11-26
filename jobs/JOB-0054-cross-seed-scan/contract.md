# JOB-0054 — the fifth switch combination, and whether the trade claim survives other seeds

Status: completed (this slice). Capability CAP-044 stays **partial**, but one of its four recorded
gaps ("census is a single point rather than a parameter sweep; no cross-seed scan") is now closed
with a finding rather than a reassurance.

Starting commit `a83b399`. Rollback point `a83b399`.

## The two halves

**1. The fourth switch combination.** JOB-0017's ablation crossed `trade` × `movement` and then
added `world_live` (everything on). It never isolated *forage* on its own: "eat what grows here,
without walking to it". That is now `forage_only` (trade on, movement off, forage on), the fifth arm
in `baseline.json`, with its own bands and its own reason per band.

**2. Cross-seed.** Every population number in this repository comes from **seed 1**. JOB-0047's
cold-frontier improvement (−39.2%) was measured there and quoted as a property of the model. The new
`tests/population/seed-scan.ps1` measures all five arms at seeds 1–5 and asks the committed claim a
direct question: does it hold on each seed?

## What the scan found

| seed | cold-frontier reduction | alive delta | satisfies `baseline.json`? |
|---|---:|---:|---|
| 1 | 39.2% | +168 | yes |
| 2 | 42.3% | +162 | yes |
| 3 | 34.2% | +75 | yes |
| **4** | **0.0%** | **0** | **no** |
| 5 | 30.3% | +61 | yes |

On seed 4 `trade_on` and `trade_off` are **the same world**: 731 alive, 269 deaths, and the same
**142** ice-cap deaths. Trade still ran (27,665 g shipped) and the cold markets were stocked
(`continental_dry` 0 → 583 g), and the same people died anyway. On that seed the channels that save
them are the ones that do not go through a market: `forage_only` 781 alive, `world_live` 845.

The two claims in `baseline.json` (`frontier_deaths_reduction_percent >= 10`,
`trade_alive_delta_min >= 30`) are therefore **seed-dependent**, and the gate only ever checked seed
1. That is a true statement about the model, not a defect in the code — and it is exactly the kind
of thing that a single-seed baseline turns into an unnoticed assumption.

## Owned paths

- `tests/population/baseline.json` — the `forage_only` arm with its bands and reasons; `extended_by`
  records the seed dependence
- `tests/population/src/lib.rs` — `ARMS` 4 → 5, with the doc comment saying why the fifth is last
- `tests/population/seed-scan.ps1` — new: the sweep, deliberately not a gate
- `justfile` — `test-seed-scan`
- `jobs/JOB-0054-cross-seed-scan/**`, `docs/**`, `README.md`

## Forbidden

- **Do not widen a band to make seed 4 pass.** The gate stays at seed 1 with the bands it was argued
  at; the seed dependence belongs in prose, not in a looser ceiling.
- Do not move `just test-population` off seed 1. It is a regression gate; changing its seed changes
  what every existing number means.
- Do not make `seed-scan.ps1` exit non-zero on a failing seed. "The claim is seed-dependent" is a
  finding to read; the gate that fails on drift is `just test-population`.
- Do not add the new arm to the middle of `ARMS`: the order is the report order and the existing
  four are quoted by position in verification files.

## Invariants

1. **Every arm's switches come from `baseline.json`**, never from the script: `parameters()` reads
   the recorded arm, so a script that invented its own switches could measure a different ablation
   than the one it names.
2. **The fifth arm has a reason per band**, like the others. A band without a stated width is a
   number nobody can re-argue.
3. **The scan reuses recorded runs.** A second invocation only pays for missing seeds, so re-reading
   an earlier scan costs nothing.
4. **`-Seeds` accepts `1,4`, `1 -Seeds 4` and `"1,4"`.** PowerShell's `[int[]]` turns the single
   token `1,4` into seed **14**, which is how the first version of this script managed to scan a
   seed nobody asked for.
5. **The scan prints the claim per seed and names the failures**, so a reader does not have to
   compute the deltas by hand.

## Frozen

`SchemaVersion` 5; the four pre-existing arms and their recorded numbers; the file-level bands; the
`world` block (`realistic_earth`, seed 1, 1,000 beings, 1,000 ticks, `even` spawn); 37 systems; 523
conflicts.

## Acceptance

```
just test-population               # five arms, seed 1, judged against their bands
just test-seed-scan                # five arms x five seeds, reported not judged
just verify
just test-replay
just test-fault-injection
just test-e2e
```

## What this does not close

The seed dependence is now documented, not removed: the model still has worlds where trade saves
nobody, and no code change here addresses that. The scan is 25 census runs at one archetype and one
population; a different archetype, a different `beings` count or a longer horizon is unexplored. And
CAP-044's other three gaps (pseudo-metric hops, unmodelled inflation, uncalibrated throughput) are
untouched.
