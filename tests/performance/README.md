# perf-baseline — C1 baseline recorder

Records the C1 performance baseline required by
`jobs/JOB-0004-simulation-slice/contract.md` §6 ("性能（只记录）：1,000 being × 1,000 tick 的
每 stage 耗时、事件数、快照字节、RSS") and compared against the frozen budget table in
`docs/10-performance-budgets-and-transport.md` §4 (D-BUDGET-1).

This crate **records, it does not enforce**. A run over budget prints
`within_budget: false` and still exits 0. Exit 1 is reserved for measurement errors,
exit 2 for bad CLI input.

Everything is driven through the shipping code path: a `SystemRegistry` built from
`crates/world-sim/src/systems/` and `world_sim::advance_once` in a loop, with snapshots
written by `world_store::write_snapshot`. No simulation logic is reimplemented or
short-circuited here.

**Coverage caveat.** The combined run uses `default_registry()` and therefore exercises all
**47** shipped systems. The per-system and per-stage rows used to be hand-written lists that
covered only six of them; since perf-baseline 批次 they are derived from `ALL_META`, so the runs are
still one-registry-per-row but the list can no longer silently disagree with the shipped set.

## Usage

```
perf-baseline [--beings N] [--ticks N] [--coverage-ticks N] [--seed N] [--archetype NAME]
              [--runs N] [--rss-peak-mib F] [--json|--human]
```

| flag | default | meaning |
| --- | --- | --- |
| `--beings N` | `1000` | beings in the world at tick 0 (1..=1_000_000) |
| `--ticks N` | `1000` | ticks to advance in the **combined** run (1..=1_000_000) |
| `--coverage-ticks N` | `200` | ticks in each per-system and per-stage run; `0` means "same as `--ticks`" |
| `--seed N` | `1` | `WorldSeed` (1..=u64::MAX; 0 is rejected — `WorldSeed::new` forbids it) |
| `--archetype NAME` | `realistic_earth` | any `world_gen::Archetype::as_str()` value |
| `--runs N` | `1` | in-process repetitions used for the reproducibility assertion (1..=100) |
| `--rss-peak-mib F` | unset | peak RSS supplied by `run-baseline.ps1`; echoed back verbatim |
| `--json` / `--human` | `--json` | JSONL on stdout, or a human table |

Flags accept both `--flag value` and `--flag=value`. Duplicates are last-wins. `-h`/`--help`
prints the usage block and exits 0. Unknown flags, positional arguments, non-numeric values,
`--beings 0` and `--ticks 0` exit 2 with a message on stderr and nothing on stdout.

### Release builds only

Under `cfg!(debug_assertions)` the harness prints a warning on stderr and **omits the
`budget` line entirely**, because debug timings are meaningless (the `build` line reports
`"real_numbers": false`). In `--human` mode the table then prints
`budget: omitted — this is a debug build, so the timings are meaningless` instead of the
budget rows, and the header reads `debug build: timings are not real numbers`. Numbers
quoted as a baseline must come from `--release`. The integration tests assert both profiles
strictly, so neither the refusal nor the release table can regress silently — but that only
holds if **both** are actually run: `cargo test -p perf-baseline` is the debug half and
`cargo test --release -p perf-baseline` is the other one, and the release branch is skipped
entirely under `cargo test --all-targets` in a debug profile. perf-baseline 批次 shipped a stale
assertion in exactly that skipped branch; it was caught by an independent audit, not by the
gate.

### Wrapper (peak RSS)

```
pwsh -NoProfile -File tests/performance/run-baseline.ps1 [extra harness flags...]
```

The wrapper runs the harness twice: phase 1 samples `Get-Process -Id <pid>` `.WorkingSet64`
every 200 ms and keeps the maximum, phase 2 is the reporting run fed with
`--rss-peak-mib <peak>` so its JSONL is self-contained. Sampled stdout/stderr go to
`$CARGO_TARGET_DIR/../perf/wrapper-sampling-<pid>.{out,err}` and are removed afterwards. If
no sample could be taken it prints `rss_peak_mib=null` and passes nothing — it never
fabricates a number (a failed sample is `null`, never `0`). It defaults
`CARGO_TARGET_DIR` to `<repo>/.tmp/target-main` and exits with the harness's exit code.

## Output contract

JSONL on stdout, one single-key object per line, in this documented order
(`report::JSON_LINE_ORDER`):

| # | key | contents |
| --- | --- | --- |
| 1 | `world` | archetype, seed, beings, locations, regions, species, `dataset_version`, `generator_version`, `content_hash`, `world_id`, and how many beings were generated vs minted |
| 2 | `state_hash` | `blake3(postcard(WorldState))` at tick 0 and at the final tick, lower-case hex |
| 3 | `tick` | combined-run total/mean/p50/p99/max ms, throughput, `first_100_mean_ms`, `last_100_mean_ms`, plus the empty-registry kernel baseline |
| 4 | `coverage` | `systems_total`, `systems_measured`, `stages_total`, `stages_measured`, `stages_without_systems`, both tick counts, and the C1/C2/C3/1 GB status |
| 5 | `systems` | one row per shipped system (47 of them, derived from `ALL_META`): name, id, stage, cadence, mean/p99/max µs, events, mutations |
| 6 | `events` | total appended events, per-tick mean/p99/max, `mutations_total`, per-stage operation counts |
| 7 | `snapshot` | postcard `payload_bytes`, on-disk `container_bytes`, `payload_hash`, format/schema version, codec, scratch path, `retained_on_disk` |
| 8 | `memory` | `rss_peak_mib` (echoed from `--rss-peak-mib`) and its source, or `null` |
| 9 | `budget` | per-stage budget ms vs measured p99 ms and `within_budget`; **absent in debug builds** |
| 10 | `population` | beings at tick 0, alive at the final tick, deaths, first death tick, inflation note |
| 11 | `reproducibility` | `runs`, `reproducible`, and the compared fields / mismatches |
| 12 | `build` | `profile`, `debug_assertions`, `real_numbers` |

Percentiles use the **nearest-rank** method: `rank = ceil(p/100 * n)`, value =
`sorted[rank - 1]`. Warmup rounds: `0` — the first tick is included in every sample set and
is reported in `first_100_mean_ms`. Sample size is always reported (`samples`), as
`docs/10` §5 requires.

## Measurement method (and what is *not* decomposed)

`TickOutcome.stage_timings` carries **operation counts, not durations** (`docs/10` §4
forbids on-path timing), so all durations here are measured from outside:

1. **Combined run** — one `default_registry()` (all 47 systems), `--ticks` calls to
   `advance_once`, each whole call timed with `Instant`. This is the headline tick series.
2. **Per-system rows** — one *separate* run per shipped system (47 rows, derived from
   `ALL_META`), each with a registry containing exactly that one system.
3. **Per-stage rows** — one *separate* run per stage that actually has systems, with that
   stage's systems together.
4. **Kernel baseline** — a registry with zero systems, i.e. the cost of `advance_once`
   itself (which clones the whole `WorldState` each tick).

Rows 2–4 are **independent measurements, not a decomposition of row 1**. Each one re-runs
the kernel and therefore re-pays the whole-state clone; they cannot be summed to the
combined tick, and this harness never claims a per-stage breakdown of the combined run. The
`systems.note` field says so in the output itself.

Snapshot: the final `WorldState` is serialised with `Codec::Postcard`, the payload bytes and
hash are recorded, then `world_store::write_snapshot` writes it under
`<repo>/.tmp/perf/perf-baseline-b<beings>t<ticks>-run<idx>-<pid>.wcsnap`; the file is read
back through `read_snapshot` to verify the container, and then **deleted**
(`retained_on_disk: false`). `container_bytes == payload_bytes + 55` (the fixed snapshot
header, `world_store::HEADER_LEN`).

## World construction and the inflation validity argument

`world_gen::pipeline::generate` produces a real world; `WorldOutput` → `WorldState` follows
the same policy as the only existing bridge, `tools/dev/worldctl/src/world.rs`
(`materialise`, line 140). That approach is copied, not imported: `worldctl` is not an
allowed dependency of this module.

The generated `realistic_earth` world at seed 1 materialises 7 regions → 14 locations → 28
beings, so 972 beings must be **minted** to reach 1,000. `world::inflate`:

- takes `EntityId`s only from `world_domain::EntityIdAllocator::allocate(EntityKind::Being)`,
  initialised from the bespoke counters of the materialised state, so minted ids are unique
  across the whole state and are never reused or hand-rolled;
- places minted beings round-robin over the 14 generated locations in ascending id order,
  so `being.location` always names an existing `Location` (at the default 1,000 beings that
  is 71–72 beings per location: 2 generated + 69 or 70 minted on each of the 14 locations);
- sets `hunger = BasisPoints::new(400 + (i % 4) * 300)` and
  `energy = BasisPoints::new(6_000 + (i % 4) * 500)` — both inside `0..=10_000`
  basis points, i.e. `0..=100%`;
- sets `alive: true`, `name: "<species> <counter>"`, and `id` equal to the map key;
- trims with `BTreeMap::pop_last` if the generated population already exceeds `--beings`.

`world::verify` then re-checks the whole state before any tick runs: primary planet present,
every region/location/being `id` equals its map key, every location's region exists, every
being is `EntityKind::Being` with an existing location, hunger and energy within
`0..=10_000`, and exactly `--beings` beings. Any violation is `HarnessError::InvalidWorld`
(exit 1), so an invalid world can never produce numbers.

Generated beings keep worldctl's seeding (`hunger = 400 + slot*1900`,
`energy = 6_000 + (counter % 4) * 500`); only minted beings use the scheme above. Both are
reported in `world.generated_beings` / `world.minted_beings` / `world.trimmed_beings`.

**Measured consequence, reported not massaged:** with the shipping `needs` (+50 bp/tick) and
`resource` (every 6 ticks, 400 bp relief) systems, 1,000 beings outrun the food the 14
locations regenerate, so the population collapses — alive 1000 → 88 over 1000 ticks, first
death at tick 234. The `population` line and `tick.first_100_mean_ms` /
`tick.last_100_mean_ms` exist so this is visible: later ticks are cheap because most beings
are dead, not because the kernel got faster.

## Reproducibility

`--runs N` repeats the whole measurement N times **in one process** and compares the fields
listed in `reproducibility.compared`: tick-0 state hash, final state hash, event total,
mutation total, per-system event and mutation counts, snapshot payload bytes and hash,
content hash, world id, and death count. Any mismatch is `HarnessError::NotReproducible`
(exit 1) with the mismatching fields listed in `reproducibility.mismatches`. Wall-clock
timings are deliberately **not** compared — they are not reproducible by nature; hashes and
counts are.

## Provenance of the identifiers

- No dependency was added to this package: `Cargo.toml` keeps exactly the four allowed
  `world-*` path dependencies plus the workspace's `serde_json`. This is why `state_hash`
  comes from `world_sim::try_state_hash` (`blake3(postcard)` over the same `world_store`
  codec the snapshot uses) rather than a local hasher.
- `content_hash` is the `content_hash` field of `assets/content/manifest.json`, read via
  `include_str!` + `serde_json`: it is literal data (not a locally computed digest) and
  `world-content` is not an allowed dependency of this module. The bytes are the same ones
  `world_content::ContentPack::embedded()` embeds.
- `world.meta.world_id` is the first 16 bytes of `world_sim::try_state_hash` of the assembled
  tick-0 state taken **before** the `world_id` field is stamped into `meta` (so it is a pure
  function of archetype, seed and population, and deliberately *not* equal to the reported
  tick-0 state hash, which is taken after the stamp). Deriving it this way avoids adding a
  hashing crate to a module whose allowed dependency list is frozen; `world_store` exposes
  blake3 only through a snapshot file.
- Wall-clock use here is legal: `docs/dependency-rules.json` restricts
  `deterministic_scan` to `crates/world-*` only, and `boundary-check` reports scanning
  `crates/world-*/{src,tests,benches,examples,<crate root>}`. `tests/performance/**` is
  outside that glob, which was verified with gate 4 (`boundary-check` OK, 0 violations).

## Observed baseline (1000 beings × 1000 ticks, seed 1, realistic_earth, release, Windows)

Command:

```
pwsh -NoProfile -File tests/performance/run-baseline.ps1
```

| metric | value |
| --- | --- |
| tick total / mean / p50 / p99 / max | 1810.5 / 1.810 / 0.747 / 9.024 / 19.404 ms |
| throughput | 552.3 tick/s |
| kernel baseline (empty registry) mean / p99 | 0.068 / 0.161 ms |
| events total / per-tick p99 | 5042 / 6 |
| mutations total | 709,231 |
| snapshot payload / container | 571,083 B / 571,138 B |
| peak RSS | 10.19 MiB |
| tick-0 state hash | `6039c8120944e6b10f15faf91e26a28b516bce8b3368fd991f754468f44350d4` |
| final state hash | `66552b399b005637489a572e1b170ad474361c1dcbadffae2a4406faf82a37a3` |

Tick timings vary run to run on this machine (mean 1.52–1.81 ms and p99 6.0–9.0 ms across
repeat runs, with one 3.90 ms / 15.88 ms outlier); the hashes, event counts and snapshot
bytes were identical in every run. Stages with no shipped system in this slice
(`ValidateInputs`, `DerivePhysical`, `ApplyAcceptedProposals`, `BuildProjections`) are
reported as `measured: false` with a null p99 — they are not silently reported as 0 ms.

## Known limits

- Per-stage and per-system durations each include the kernel's full-state clone, so they
  overstate a system's intrinsic cost and are **not** additive to the combined tick.
- No hard-detail population exists in this slice, so the `docs/10` §4 per-being target for
  high-detail beings, and the full C1 shape (10,000 light + 100 high-detail) cannot be
  measured yet; only the 1,000-being slice is recorded here.
- `ApplyAcceptedProposals` work happens inside `applier::apply` and is not separable from
  `advance_once` without on-path instrumentation, which `docs/10` §4 forbids.
- Peak RSS is a 200 ms-sampled working set, not a high-water mark from the kernel; short
  allocation spikes between samples can be missed. Values are reported with `samples=N`.
- Timings are single-machine, single-process and not pinning a core; treat differences below
  ~2× as noise rather than regression signal.