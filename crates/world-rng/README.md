# world-rng

Counter-based, key-addressed randomness for the world simulation. Zero
dependencies (std only), `#![forbid(unsafe_code)]`, no global state, no
call-order dependence.

A draw is a pure function of a frozen key tuple:

```text
key = (world_seed, system_id, entity_id, tick, purpose_id, draw_index)
```

There is no seed-only constructor and no "generator object that remembers where
it is" other than the explicit `RngStream` cursor. Two callers that ask for the
same key get the same value, in any order, on any thread, in any process.

## Frozen decision (JOB-0002)

| Item | Frozen value |
| --- | --- |
| Default block function | **Philox4x32-10** (`philox::philox4x32_10`) |
| Non-default candidate | Threefry4x32-20 (`threefry::threefry4x32_20`), kept for comparison, **not** used by the draw layer |
| Rounds | 10 (Philox), 20 (Threefry) |
| Counter | 128-bit, 4 × `u32` words |
| Key into the block function | 64-bit for Philox (2 × `u32`), 128-bit for Threefry (4 × `u32`) |
| Endianness | none — the algorithm is defined on `u32` **words**; no byte order enters the arithmetic |
| `draw_index` width | `u32` (2^32 distinct positions per purpose) |
| One `draw_index` = | one 128-bit output block; all typed draws are views of that block |

Changing this table changes every stream in the project and re-baselines every
golden snapshot, so it is an irreversible boundary: it needs an ADR and a
project-wide re-baseline, not a local edit.

## Known-answer test status: published vectors, not self-generated

Both block functions are checked against the published Random123 vectors. **All
188 vectors reproduce exactly.**

| Source | URL | Vectors | Result |
| --- | --- | --- | --- |
| `tests/kat_vectors` (canonical set) | <https://raw.githubusercontent.com/DEShawResearch/random123/main/tests/kat_vectors> | 3 Philox + 3 Threefry | pass |
| `tests/old_kat_vectors` (extended set) | <https://raw.githubusercontent.com/DEShawResearch/random123/main/tests/old_kat_vectors> | 52 Philox + 130 Threefry | pass |

Notes on provenance and trust:

* The vector numbers in `tests/data/kat_vectors_data.rs` were generated
  mechanically by parsing those two upstream files (every word validated as
  exactly 8 hex digits) — none were typed by hand, and none were produced by
  this crate. There are therefore **no self-generated goldens** for the block
  functions.
* `old_kat_vectors` carries a warning in its own header: it "doesn't exercise
  the key bits very well", and upstream calls `kat_vectors` "both smaller and
  (we think) better". We use both, and the canonical six lines are additionally
  asserted as hand-written literals in `tests/kat.rs` so a bad table generator
  cannot silently weaken them.
* What this proves: the arithmetic (multipliers, key advance, rotation table,
  key-injection cadence, and the absence of a final key addition) matches the
  reference implementation. What it does **not** prove: that our key
  *derivation* (`src/key.rs`) is "correct" — it is project-specific and has no
  published golden. It is covered by property tests only (see below).

## Measured throughput: Philox wins by ~2.9×

Both functions, measured on the same machine and build:

| Item | Value |
| --- | --- |
| CPU | Intel Core i5-14600KF (14 cores, 3.5 GHz base) |
| OS | Windows 11 (x86_64-pc-windows-msvc) |
| Toolchain | rustc 1.96.0 (ac68faa20 2026-05-25), LLVM 22.1.2 |
| Profile | `--release`, `lto = "fat"`, `codegen-units = 1` |
| Method | 10,000,000 independent ops per repeat, 5 repeats, best-of; `std::hint::black_box` on inputs and outputs; median of three full runs |
| Harness | outside the workspace (`.tmp/k2-rng/bench`), because benchmark code reads a wall clock and `boundary-check` forbids that under `crates/world-*` |

| Operation | ns/op | Mops/s |
| --- | --- | --- |
| Philox4x32-10 block, independent | 7.5 | 133 |
| Threefry4x32-20 block, independent | 20.7 | 48 |
| Philox4x32-10 block, dependent chain (latency) | 14.4 | 70 |
| Threefry4x32-20 block, dependent chain (latency) | 30.8 | 33 |
| `RngKey::u64()` (one Philox block) | 6.8 | 148 |
| `RngKey::f32_unit()` (one Philox block) | 10.6 | 94 |
| `RngKey::u32_below(1000)` (one block, rejection loop) | 12.1 | 83 |
| `RngKey::from_parts` (two Philox blocks of derivation) | 22.8 | 44 |

Ratios across the three runs: **2.75×–2.95×** Philox over Threefry per block
(throughput), 1.75×–2.29× in a dependent chain. Run-to-run spread on a shared
desktop was ±20%, which does not threaten the ordering: Philox is never slower.
The typed-draw rows are all one block plus a few arithmetic ops, so the draw
layer adds no meaningful cost to the block function.

### State size

| | Per call | Retained state |
| --- | --- | --- |
| Philox4x32-10 | 128-bit counter + 64-bit key = 192 bit (24 B in+out) | none |
| Threefry4x32-20 | 128-bit counter + 128-bit key = 256 bit (32 B in+out) | none |
| `RngKey` | — | 64 bytes (`size_of::<RngKey>()`, incl. the cached 128-bit base block) |

Neither implementation has statics, atomics, thread-locals or interior
mutability: the "state" is entirely in the key the caller passes.

### Why Philox4x32-10

1. **Measured, not assumed:** ~2.9× the throughput and ~2× the latency figure of
   Threefry4x32-20 on this machine, with identical correctness evidence (all
   published vectors pass for both).
2. **Smaller key:** 64 bits in the block function, which keeps the derivation
   layer simple and the key tuple cheap to serialize.
3. **Fewest rounds that pass the reference vectors** in the 4×32 family: 10
   rounds, 4 multiplies per round — a good fit for a simulation that draws
   millions of values per tick budget.

Threefry4x32-20 remains in the crate as a non-default candidate: it is the
natural fallback if Philox's 32×32→64 multiply ever shows up badly on a target
without a fast 64-bit multiply, and it is the second opinion that caught
transcription mistakes while both were being verified. **The draw layer only
calls Philox.** Swapping it is a frozen-boundary change (ADR + re-baseline).

Neither function is a cryptographic RNG and no security property is claimed;
the requirement here is reproducibility, not unpredictability.

## Public API

```rust
// Block functions — pure, no state, no derivation.
pub fn philox::philox4x32_10(counter: [u32; 4], key: [u32; 2]) -> [u32; 4]
pub fn philox::philox4x32_with_rounds(counter: [u32; 4], key: [u32; 2], rounds: u32) -> [u32; 4]
pub fn threefry::threefry4x32_20(counter: [u32; 4], key: [u32; 4]) -> [u32; 4]

// The frozen key. Every component is required; there is no seed-only ctor.
pub fn RngKey::builder() -> RngKeyBuilder<Unset, Unset, Unset, Unset, Unset, Unset>
pub fn RngKeyBuilder::<..>::world_seed(u64) -> RngKeyBuilder<Set<u64>, ..>
pub fn RngKeyBuilder::<..>::system_id(u16) -> RngKeyBuilder<.., Set<u16>, ..>
pub fn RngKeyBuilder::<..>::entity_id(u128) -> RngKeyBuilder<.., Set<u128>, ..>
pub fn RngKeyBuilder::<..>::tick(u64) -> RngKeyBuilder<.., Set<u64>, ..>
pub fn RngKeyBuilder::<..>::purpose(Purpose) -> RngKeyBuilder<.., Set<Purpose>, ..>
pub fn RngKeyBuilder::<..>::draw_index(u32) -> RngKeyBuilder<.., Set<u32>>
// `build` exists only on the fully-saturated builder:
pub fn RngKeyBuilder<Set<u64>, Set<u16>, Set<u128>, Set<u64>, Set<Purpose>, Set<u32>>::build(self) -> RngKey

pub fn RngKey::from_parts(world_seed: u64, system_id: u16, entity_id: u128,
                          tick: u64, purpose: Purpose, draw_index: u32) -> RngKey
pub const fn RngKey::with_draw_index(self, draw_index: u32) -> RngKey
pub const fn RngKey::next_draw_index(self) -> Result<RngKey, RngError>
pub fn RngKey::base_block(self) -> [u32; 4]          // cached derivation result
// accessors: world_seed, system_id, entity_id, tick, purpose, purpose_id, draw_index

// Typed draws over one 128-bit block.
pub fn RngKey::u32(self) -> u32
pub fn RngKey::u64(self) -> u64
pub fn RngKey::f32_unit(self) -> f32                 // [0, 1), exact
pub fn RngKey::u32_below(self, bound: u32) -> Result<u32, RngError>
pub fn RngKey::i64_in(self, low: i64, high: i64) -> Result<i64, RngError>

// Explicit cursor: the only stateful object, and it advances visibly.
pub fn RngStream::new(key: RngKey) -> RngStream
pub fn RngStream::next_u32 / next_u64 / next_f32_unit / next_u32_below / next_i64_in -> Result<_, RngError>
pub fn RngStream::skip(draws: u32) -> Result<(), RngError>
pub fn RngStream::draw_index(self) -> u32
pub fn RngStream::is_exhausted(self) -> bool

// Deterministic sampling over sorted input.
pub fn SortedInput::<T>::new(Vec<T>) -> Result<SortedInput<T>, RngError>   // rejects unsorted
pub fn SortedInput::<T>::from_sorted_iter<I: IntoIterator<Item = T>>(I) -> SortedInput<T>  // sorts + dedups
pub fn SortedInput::<(K, V)>::from_hash_map(&HashMap<K, V>) -> Result<_, RngError>  // always Err
pub fn SortedInput::<(K, V)>::sorted_from_hash_map(&HashMap<K, V>) -> SortedInput<(K, V)>
pub fn SortedInput::<(K, V)>::from_btree_map(&BTreeMap<K, V>) -> SortedInput<(K, V)>
pub fn SortedInput::<T>::shuffled(&self, key: &RngKey) -> Result<Vec<T>, RngError>
pub fn SortedInput::<T>::choose(&self, key: &RngKey) -> Result<&T, RngError>

// Registered purposes: 20 ids, dense from 1, gated at compile time.
pub enum Purpose { Terrain = 1, Climate, Hydrology, Biome, Species, Population,
                   BeingTraits, BeingCognition, Settlement, Economy, Market,
                   Faction, Conflict, Culture, Religion, Technology, Event,
                   Name, Narrative, Fate }
pub const fn Purpose::id(self) -> u16
pub const fn Purpose::from_id(id: u16) -> Option<Purpose>
pub const Purpose::ALL: [Purpose; 20]
```

`Purpose` ids live in exactly one place: `src/purpose.rs`. A `const` assertion
there fails the build if two variants share an id or the range stops being dense
from 1, and `from_id` is an exhaustive `match`, so adding a variant without
registering it does not compile.

## The `draw_index` contract

1. One `draw_index` is **one 128-bit block**. All typed views of the same key
   (`u32`, `u64`, `f32_unit`, `u32_below`, `i64_in`) read that same block, so
   they are *not* independent of each other. Pick one view per position.
2. Within a fixed `(world_seed, system_id, entity_id, tick, purpose)`,
   `draw_index` values must be **distinct per logical variable**. Drawing `n`
   values means `draw_index = 0..n-1`; reusing one for a different variable
   silently reuses the value. The API cannot detect that for you — it can only
   make it explicit and impossible to do by accident.
3. `RngKey::next_draw_index()` and `RngStream` advance the index explicitly and
   never wrap: after 2^32 positions they return `RngError::StreamExhausted`
   instead of repeating a stream.
4. A failed bound check (`bound == 0`, empty `i64` range) returns an error and
   does **not** consume a position, so error handling cannot desynchronise a
   caller that retries.
5. Changing any component — purpose, tick, entity, system, world seed — yields an
   unrelated stream; the tests assert each of those separately.

Forbidden shapes, enforced by the type system (and by `compile_fail` doctests in
`src/lib.rs`):

* `RngKey::from_seed(u64)` — does not exist;
* a builder missing any of the six components — `build()` does not resolve;
* any API that takes a seed and derives values from call order — `RngStream` is
  the only cursor and it must be handed a full key, so its position is visible
  at the call site and never implied by how many times something was called.

## Sampling determinism

`SortedInput` makes the "sorted input" precondition a type invariant, not a
comment:

* `new` rejects input that is not strictly ascending (duplicates included) with
  the offending index;
* `from_hash_map` **always** returns `HashOrderNotDeterministic`, because
  `HashMap` iteration order is not part of the language contract and must never
  influence a world fact;
* `sorted_from_hash_map` sorts by key before sampling, so the result depends on
  the *set*, not on insertion order;
* `shuffled` is Fisher–Yates driven by `u32_below(i + 1)`, so a given sorted
  input and key always produce the same permutation.

## Tests

`cargo test -p world-rng` (45 checks):

| File | Covers |
| --- | --- |
| `tests/kat.rs` (10) | all 188 published vectors; the six canonical vectors also asserted as hand-transcribed literals, with a separate test proving the generated tables agree with those literals; `R=10` equals the frozen default; a different round count differs; block functions are pure across call order |
| `tests/determinism.rs` (19) | same key → same value regardless of call order; different purpose/tick/entity/system/world-seed → different stream; 200,000 distinct `draw_index` positions with no duplicates; stream ≡ pure draws; `skip` ≡ pure draws; exhaustion instead of wrap; failed bound checks do not consume; range and uniformity checks; purpose id registration |
| `tests/sampling.rs` (12) | shuffle determinism, key dependence, permutation property, order-of-construction independence, unsorted rejection, `HashMap` rejection, `BTreeMap` acceptance, `choose` coverage, agreement with the explicit stream |
| doctests (2 + 2) | builder and stream examples run; two `compile_fail` doctests prove the seed-only constructor and the incomplete builder do not compile |

## Mutation evidence

The assertions were checked for teeth by deliberately breaking the frozen
algorithm and restoring it afterwards (`src/philox.rs`).

Mutation A — round count 10 → 9:

```text
test result: FAILED. 5 passed; 3 failed; 0 ignored; 0 measured; 0 filtered out
assertion `left == right` failed: philox4x32-10 canonical kat_vectors entry 0:
  counter=[00000000, 00000000, 00000000, 00000000] key=[00000000, 00000000]
  left: [1881715144, 3596176448, 1327518139, 1993761422]
 right: [1713891541, 3781805453, 3159862348, 2600524760]
```

Mutation B — per-round key advance dropped (key mixing removed):

```text
test result: FAILED. 6 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out
assertion `left == right` failed: philox4x32-10 canonical kat_vectors entry 0:
  counter=[00000000, 00000000, 00000000, 00000000] key=[00000000, 00000000]
  left: [0, 0, 0, 0]
 right: [1713891541, 3781805453, 3159862348, 2600524760]
assertion `left == right` failed: philox4x32-10 old_kat_vectors entry 0:
  counter=[00000001, 00000000, 00000000, 00000000] key=[00000001, 00000000]
  left: [2324872732, 2687517746, 284802732, 3013060990]
 right: [2886210587, 3754282174, 2042657351, 2817941651]
```

Both mutations exited 101; after restoring, `cargo test -p world-rng` is green
again (exit 0). Note that Threefry's tests kept passing under both mutations —
as they must, since the mutation was confined to the Philox module, which is
also evidence that the two implementations are independent.

## What is *not* covered

* Cross-platform reproducibility: only x86_64 Windows (MSVC) was executed. The
  arithmetic is integer-only and endian-free, so it should be identical
  elsewhere, but that is reasoning, not measurement.
* No statistical test battery (TestU01 / PractRand) and no fuzzing. Uniformity
  is only spot-checked (`u32_below`, `f32_unit` ranges and coarse coverage).
* The key-derivation composition has no published golden — the KATs validate
  the block functions, not our derivation.
* Byte encoding of a key (if a key ever has to cross a snapshot or IPC
  boundary) is not decided here; `docs/10` owns serialization formats.