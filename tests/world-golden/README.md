# world-golden

The committed golden for the bytes `world-gen` puts on disk.

`docs/03-implementation-plan.md:88` requires "one golden per archetype"; `docs/06-feature-matrix.md:33`
(CAP-013) requires a species golden. `crates/world-gen` already compares two in-process runs, which
proves the generator is deterministic *today*. It does not stop a change from silently rewriting the
stored-world bytes of yesterday: `Biosphere` grew a `zones` field and nothing in the repository went
red. This crate is that missing artifact.

## What is pinned

For every one of the 11 `world_gen::Archetype` variants crossed with three fixed seeds
(`0x0000_0000_0000_0001`, `0x0000_0000_0000_00FF`, `0xDEAD_BEEF_CAFE_F00D`) the golden records:

| line | meaning |
| --- | --- |
| `world.<archetype>.<seed>.output_blake3` | `blake3(postcard(WorldOutput))` — the full encoded world, every field of every layer |
| `.generator_version` / `.dataset_version` | the two versions the world claims to have been built from |
| `.biosphere` | `species_count`, sapient species, zone rosters (L4) |
| `.civilization` | whether a society exists, its population, its technology level (L5) |
| `.narrative` | event count, fate anchor count (L6) |
| `.feedback` | how many cross-layer edges fired |

plus `world.dataset.content_hash` (the hash of the content pack the binary was built with),
`world.all.count = 33` and `world.archetypes.count = 11` as the summary.

The digest catches *that* the bytes changed; the five counters say *which* layer moved. A golden that
only says "something changed" gets regenerated without thought, so the extra lines are part of the
contract, not decoration.

`world.dataset.content_hash` is the provenance line and it sits directly under the header: every world
is generated from `assets/content`, so a content-pack edit moves all 33 digests. Putting the pack hash
first means `--check`'s "first differing line" answers "did the data move or did the code move?" before
you scroll through 231 digest lines. It is read from the pack that is *compiled into the binary*
(`ContentPack::embedded`), never from `assets/content/manifest.json` on disk, so a stale build cannot
report a hash the generator never used.

Records are ordered by archetype name and then by seed (both ascending), so a diff shows a changed
world next to its own previous value instead of reshuffled lines.

## What is NOT pinned

* **Cross-platform identity is not verified.** The generator is integer/fixed-point and `postcard` is
  endianness-agnostic, so identical bytes across platforms are expected — but this crate only proves
  identity on the machine that generated the file. Pinning a second platform needs a CI runner that
  runs `--check` there.
* **No snapshot container header.** Only the `WorldOutput` payload is encoded. A `.wcsnap` wrapper
  (magic, format version, compression, checksum) is `world-store`'s contract and is covered by its own
  tests.
* **No data-distribution correctness.** The golden says "the world did not change", never "the world is
  good". A generator bug that was present when the file was written stays green forever; whether the
  food web has an illegal predation edge is asserted by `world-gen`'s own tests, not here.
* **No name-level detail.** `WorldOutput.name` and the names inside the layers are covered only through
  the digest: a diff shows a changed digest, not which name changed.
* **The content pack's own validity.** The provenance line pins *which* pack was used, not that the pack
  is internally consistent — `just check-assets` owns that.
* **Formula coverage inside the L5/L6 branches.** Only six of the eleven archetypes can grow a society
  (`custom`, `high_fantasy`, `jungle_world`, `low_fantasy`, `realistic_earth`, `science_fiction`); the
  other five (`binary_star`, `desert_world`, `dying_earth`, `ice_world`, `ocean_world`) ship
  `civilization_expected: false` and are *pinned as* `society=none, events=0`. So both branches are
  covered — 18 worlds with a society and events, 15 worlds without — but each only through three seeds.
  That is deliberate: a golden answers "did the bytes move", not "does the population formula behave".
  Sampling the population/event-count *distributions* belongs to `crates/world-gen/tests/layers_l5_l6.rs`,
  which sweeps many seeds and asserts monotonicity and spread. Adding seeds here would inflate a
  byte-baseline file to test a formula, and every future intentional change would then move more digests
  than necessary. (Recorded after an adversarial audit read the coverage as a hole; the boundary is
  stated here rather than silently assumed.)

## Usage

```powershell
cd tests/world-golden
cargo run --quiet -- --check   # exit 0 = agree, 1 = drift, 2 = usage/IO error (also the default)
cargo run --quiet -- --write   # regenerate golden/world-golden.txt
cargo run --quiet -- --print   # print the rendered golden to stdout
cargo run --quiet -- --help
```

`--check` prints the first differing line with its line number, both sides, and the reminder that
regenerating is only correct after confirming the change was intentional.

A generation failure is *not* a panic: it renders as `ERROR:<VariantName>` on all seven fields of that
world, so the file keeps its shape and `--check` reports the world that broke. A test
(`committed_golden_contains_no_error_records`) keeps such a record out of the committed file: an
expected error is a bug, not a baseline.

## Changing `world-gen` (or the content pack)

1. Run `cargo run --quiet -- --check` and read the first differing line.
2. Decide whether the change is intentional. If not, fix the generator; do not touch the golden.
3. If it is intentional: bump `CURRENT_GENERATOR_VERSION` when stored worlds change meaning (see
   `crates/world-gen/src/version.rs`), run `--write`, and review the whole diff — a digest move without
   a version bump is the case this file exists to catch.
4. Put the regenerated diff in the commit message. A golden update without a diff in the message is
   indistinguishable from an accidental `--write`.

A change to `assets/content/**` is a golden change: `crates/world-content` embeds the pack with
`include_str!`, and that is a compile-time dependency, so after restoring or editing the pack run
`cargo clean -p world-content` before `--write`. Restoring files preserves their mtime, cargo then
skips the rebuild, and the harness happily compares a fresh render against a golden built from the old
pack — a red that is really a stale build, or worse, a green that pins bytes nobody can reproduce.

## Format

One header line `world-golden v1`, then `<key> = <value>` lines (exactly one space either side),
sorted — provenance line first, then worlds by archetype and seed, then the two totals. ASCII, LF
endings, single trailing newline, no BOM. 235 lines total: 1 header + 234 vectors (1 provenance + 33
worlds x 7 records + 2 totals).

## Determinism

Nothing here reads the clock, the network, the environment or a random source: the seeds are constants
of this crate and every random draw happens inside `world-gen` through `world-rng`'s purpose-keyed
streams. Rendering twice, in one process or in two, produces byte-identical output.

`world-rng` is declared as a dependency of the harness but is not referenced directly: the only legal
source of randomness is `world-gen`, and reaching around it from a test harness would be a bug. The
dependency stays because the crate is expected to grow seed-derivation assertions next to the worlds.