# world-math

The single sanctioned home for **cross-platform bit-identical math**.

Any arithmetic whose result can reach authoritative world state or a snapshot hash
must be reproducible bit for bit on Windows and Linux. This crate is the only
place in the workspace that is allowed to answer the question "what does
`sin(x)` equal?", and the only place that turns an `f64` into the integers that
get stored.

Contract references: `docs/05-domain-runtime-contracts.md` §2.3 and §5.2,
`docs/10-performance-budgets-and-transport.md` §6 (D-MATH-1).

```rust
use world_math::{quantise, sin};

let angle = sin(0.5);          // libm, not std::f64::sin
let units = quantise(angle)?;  // i64 at Q20, once, at the boundary
# Ok::<(), world_math::QuantiseError>(())
```

## Sanctioned functions

Exactly these twelve wrappers, each delegating to the `libm` crate:

| Function | Signature | Notes |
|---|---|---|
| `sin` | `fn(f64) -> f64` | argument reduction in `libm` |
| `cos` | `fn(f64) -> f64` | |
| `tan` | `fn(f64) -> f64` | |
| `asin` | `fn(f64) -> f64` | domain `[-1, 1]`, `NaN` outside |
| `acos` | `fn(f64) -> f64` | domain `[-1, 1]`, `NaN` outside |
| `atan` | `fn(f64) -> f64` | |
| `atan2` | `fn(y: f64, x: f64) -> f64` | note the `y, x` order, as in `std` |
| `exp` | `fn(f64) -> f64` | overflows to `±∞` / underflows to `0` |
| `ln` | `fn(f64) -> f64` | natural log; domain `x > 0`, `NaN`/`-∞` outside |
| `log10` | `fn(f64) -> f64` | |
| `powf` | `fn(base: f64, exponent: f64) -> f64` | |
| `sqrt` | `fn(f64) -> f64` | |

Plus the quantisation surface (`quantise`, `quantise_saturating`, `dequantise`,
`QuantiseError`, `QUANTUM`, `SCALE_BITS`, `UNITS_PER_UNIT`,
`MAX_INPUT_EXCLUSIVE`, `MIN_INPUT_INCLUSIVE`) and four integer ratio helpers
(`mul_div_floor`, `mul_div_round_half_even`, `saturating_mul_div_floor`,
`saturating_mul_div_round_half_even`).

Nothing else is exported. There are no entity, unit or state types here — those
belong to `world-domain`.

## Banned `std` calls, and why

`std`'s float methods (`f64::sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`,
`exp`, `ln`, `log10`, `powf`, …) do not compute anything themselves. They call
the **platform libm**: the MSVC UCRT on Windows, glibc on Linux. Those two
implementations are free to differ in the last bit, and they do:

* they are separate codebases, updated on their own schedules;
* they use different argument reduction, different polynomial degrees, and
  different fused-multiply-add assumptions;
* the SSE vs x87 split, and glibc's per-CPU dispatch (AVX2/FMA variants), means
  even one platform can answer differently on different machines.

A one-bit difference is enough to change a comparison, a path choice, a
proposal, and finally a snapshot hash. Replay would then diverge between two
builds of the same commit — the exact failure `docs/05` §2.3 forbids. So the
domain layer must never call `std`'s transcendentals; it calls this crate, which
calls `libm`, a pure-Rust, platform-independent implementation of the same
functions.

The library is `#![no_std]` in every non-test build, so this is not just a
convention: inside this crate there is no `std` to reach for.

The same reasoning bans the less obvious members: `powi`, `exp2`, `log2`,
`ln_1p`, `exp_m1`, `hypot`, `sin_cos`, `to_degrees`, `to_radians`,
`mul_add` (FMA may or may not be emitted), and any other method that hides a
platform math call. If the domain needs one, add a wrapper here first — with a
wrapper test and a frozen vector — rather than calling it at the call site.

`sqrt` is the one function where hardware and `libm` currently agree on every
tested input (IEEE 754 requires correctly rounded square root); it is wrapped
anyway so the sanctioned surface is complete and a future caller cannot
accidentally pick up a platform variant.

## Quantisation: Q20, nearest, ties to even

```
quantise(x) = roundToIntegralTiesToEven(x * 2^20)   -> Result<i64, QuantiseError>
dequantise(u) = u as f64 * 2^-20
```

* **Scale**: `SCALE_BITS = 20`, one unit is `2^-20 ≈ 9.5367e-7`. A power-of-two
  scale is used instead of the decimal `1e-6` because scaling by a power of two
  is exact: the tie-to-even step is then the *only* rounding, whereas `x * 1e6`
  rounds first and can push a value across a `.5` boundary (double rounding).
  It also makes exact ties and exact denormal scaling testable.
* **Range**: `[-2^43, 2^43)` → `i64` units; that is roughly `±8.8e12` world
  units, with about six decimal digits of fraction.
* **Rounding mode**: nearest, **ties to even** (`libm::roundeven`). Ties to even
  is the IEEE 754 default, is unbiased over many samples, and does not depend on
  the process rounding mode. `0.5` quantum → `0`, `1.5` → `2`, `2.5` → `2`,
  `-1.5` → `-2`.
* **NaN / ±∞ / overflow**: rejected, never coerced —
  `QuantiseError::{Nan, Infinite, Overflow}`. `quantise_saturating` clamps
  finite out-of-range input to `i64::MIN`/`i64::MAX` but still rejects `NaN`/`∞`.
* **Denormals**: ordinary finite values; they scale exactly and round to `0` once
  `|x| < 0.5` quantum. No flush-to-zero.
* **Inverse**: exact for `|units| <= 2^53`; above that the `i64 as f64` cast
  rounds, which is documented and tested.

### The boundary rule

**Quantise once, at the boundary, never per call site.**

1. A value is quantised exactly when it enters authoritative state, a snapshot
   payload, or a persisted projection — once per value.
2. Never inside a loop, inside intermediate arithmetic, or "for safety" before a
   comparison: that re-rounds already-integral values and makes the result depend
   on how often a code path ran.
3. Never re-quantise a dequantised value as a normalisation trick (only identity
   up to `2^53` units).
4. Once quantised, values are integers and are compared exactly — no epsilon
   comparisons.

## Integer helpers

Unit scaling needs `value * numerator / denominator`. Doing it as
`value * numerator` overflows `i64`; doing it as two divisions changes the
rounding. The helpers form the product in `i128` (exact by construction) and
name the rounding per function: `mul_div_floor` (toward `-∞`) or
`mul_div_round_half_even` (the same mode as `quantise`). The `saturating_*`
variants clamp instead of returning `None`. The divisor is a
`core::num::NonZeroI64`, so a division-by-zero path cannot be expressed.

Plain integer `checked_*`/`saturating_*` are *not* duplicated — `std` already
defines them unambiguously.

## Dependencies

Only `libm`. `rand`, `uuid`, `tokio`, `reqwest`, `rusqlite`, `tauri`, `rayon`
are forbidden here by `docs/dependency-rules.json`; this crate performs no IO,
holds no state, and has no allocation in its library code.

`#![forbid(unsafe_code)]` and `#![deny(missing_docs)]` are crate-level attributes.

## The one remaining risk

**The `libm` crate version is part of the determinism contract.** Using `libm`
makes this machine's Rust code independent of the platform libm, but it does not
make it independent of *`libm`'s own version*: a new release may correct a
result, change a polynomial, or tighten argument reduction. Such a release
changes world state silently.

Therefore:

* the dependency must be **pinned exactly** (`libm = "=0.2.16"`) in the workspace,
  not requested as a caret range. At the time of writing the workspace asks for
  `libm = "0.2"` and `Cargo.lock` pins `0.2.16`, which is reproducible until
  someone runs `cargo update`; the range itself is the open hazard and is owned by
  the workspace manifest, not by this crate;
* `tests/frozen_vectors.rs` freezes the exact output bits for a fixed input set;
  it fails when `libm` answers differently;
* **regenerating those vectors is not a fix** — it is a determinism-relevant
  decision that must be made deliberately, recorded, and accompanied by
  invalidation of any persisted state derived from the old values.

Not frozen: NaN *payload* bits. Any NaN is accepted where a NaN is expected,
because hardware NaN propagation can differ per CPU and no NaN may reach
persisted state anyway.

## What was verified, and what was not

Verified on this machine (Windows x86-64, rustc 1.96.0):

* every wrapper equals `libm 0.2.16` bit for bit over a fixed sample grid and the
  boundary set (`0`, `±0`, denormals, `±f64::MIN_POSITIVE`, `±1e300`, `±f64::MAX`,
  `±∞`, `NaN`), with explicit NaN handling;
* frozen vectors match;
* quantisation round-trips, tie handling, last representable step, saturation and
  monotonicity;
* the library is `no_std` in non-test builds: `cargo build -p world-math`
  compiles the crate without `std`, so no `std` float method can be reachable
  from library code.

**Not verified**: that `libm` produces these same bits on Linux or on another CPU.
That cannot be established from one machine — it is a property of reading the
`libm` source and of running the same frozen vectors in CI on the other
platforms. Until CI runs them on Linux, cross-platform bit-equality is an
inference, not a measurement.

## Checks

```text
cargo fmt -p world-math -- --check
cargo clippy -p world-math --all-targets -- -D warnings
cargo test -p world-math
cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json
```