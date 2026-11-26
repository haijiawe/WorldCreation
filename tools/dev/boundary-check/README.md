# boundary-check

Machine-enforces `docs/dependency-rules.json` against the **live** cargo
workspace, plus the deterministic-code red lines whose needle table the JSON
schema cannot express (their scan scope and reviewed wall-clock exceptions are
declared in the same rules file — see `deterministic_scan` below). It is what
`just check-boundaries` runs.

With `--check-assets` it additionally verifies the content data package under
`assets/content/`, which `docs/02-directory-rules.md` §8.1 gates
(`dataset_version` + manifest hashes; line 205 makes that verification an
extension of `just check-boundaries`).

```pwsh
cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json
```

Exit codes are the product:

| exit | meaning |
|---|---|
| `0` | every check ran and found nothing |
| `1` | checks ran and found violations (one line each) |
| `2` | tool error — the checker could not decide |

`2` is deliberately not `0`: a malformed rules file, an unreadable source file,
a missing workspace root or a failed `cargo metadata` must never look like a
clean tree. That failure mode ("the gate was green because it did not run") is
the reason this tool exists.

## Output contract

```
VIOLATION <path-or-crate>:<line>: <rule-id>: <message>
boundary-check: OK|FAILED modules=… modules_present=… packages=… dependency_edges=… npm_edges=… files_scanned=… violations=…
note: …
```

`line: 0` means the finding is manifest- or package-level (there is no single
line to point at); every source-level finding carries a real 1-based line.

## How the graph is read

`cargo metadata --no-deps --format-version 1` is the single source of truth. The
checker never hardcodes today's crate list, so crates added by later jobs are
covered the moment they become workspace members. Consequences worth knowing:

* a workspace member that no module entry covers is a `module-ownership`
  violation (silent coverage gaps are how boundary maps rot);
* a directory with its own `[workspace]` and a `Cargo.toml` under a module path
  (today: `apps/studio/src-tauri`) is reported as *outside the checked graph*
  instead of crashing or being silently ignored;
* a module declared in the rules whose paths do not exist on disk is listed in
  the `note:` lines — "nothing to check" is reported, not hidden.

## What is enforced, exactly

| JSON rule | level | how |
|---|---|---|
| `cycles` | enforced | DFS over normal + build dependency edges between workspace members |
| `cross_crate_relative_imports` | partial | `#[path = "…"]` targets that escape the crate directory (`include!`/`include_str!`/`include_bytes!` are compile-time inlines of data, not module imports, so they are not reported) |
| `generated_contracts_manual_edit` | delegated | needs git history; `just check-generated` owns it. Here: a module marked `generated` may not depend on any runtime module (`generated-module-dependency`) |
| `ui_world_state_writes` | partial | TS/JS under UI module paths importing `@tauri-apps/plugin-sql`, `better-sqlite3`, `node:sqlite` or naming `world.sqlite` |
| `sync_llm_in_tick` | partial | covered by the deterministic red lines (`deterministic-async`) — we cannot see a call graph from a text scan |
| `wall_clock_in_domain_or_sim` | enforced | `Instant::now()` / `SystemTime::now()` / `std::time::{Instant,SystemTime}::now` / `chrono::Utc::now` / `Utc::now` / `Local::now` / `quanta` / `coarsetime` in `crates/world-*/{src,tests,benches,examples}` and the crate root's own files, `build.rs` included (`nondeterministic-clock`) |
| `global_ordered_rng` | enforced | `rand::thread_rng`, `thread_rng()`, `Uuid::new_v4` in the same scope |
| `training_writes_live_world_db` | partial | `database_ownership` token scan over `databases`, file names and SQL table references |
| `agent_runtime_writes_world_tables` | enforced | `database_scope` + `forbidden_tables` from the rules file |
| `business_modules_create_model_http_clients` | enforced | `forbidden_technologies` matched against dependency names, `<tech>-` prefixed crates and `tech::` source usage |

`boundary-check --explain` prints this table from the single place it is
defined (`checks::COVERAGE`), so documentation cannot drift from behaviour.

### Extra rules the JSON cannot express

These are printed as an explicit banner in every run, so nobody mistakes them
for an undocumented heuristic:

| rule id | pattern | why |
|---|---|---|
| `deterministic-async` | `tokio::spawn`, `Runtime::new`, `block_on` | a tick must never await a runtime |
| `nondeterministic-clock` | `Instant::now()`, `SystemTime::now()`, `std::time::Instant::now`, `std::time::SystemTime::now`, `chrono::Utc::now`, `Utc::now`, `Local::now`, `quanta::Instant`, `quanta::Clock`, `quanta::now`, `coarsetime` | wall clock may drive *how many* ticks, never world time |
| `deterministic-sleep` | `tokio::time::sleep`, `std::thread::sleep`, `thread::sleep` | sleeping waits on the host clock and blocks the tick |
| `deterministic-rng` | `rand::thread_rng`, `thread_rng()`, `Uuid::new_v4` | global RNG order breaks replay |
| `deterministic-allowlist` | a declared allowance with no reason, that matches no scanned file, that excuses no site, or that exceeds `max_sites` | an exception nobody reviews is a rule that silently stopped being enforced |
| `module-ownership` | every workspace member must belong to a module | keeps the rules file total over the live graph |

The scan walks `crates/world-*/{src,tests,benches,examples}/**` plus each
crate's own root-level code files (`build.rs` and friends, non-recursive) — for
every `crates/world-*` directory, whether or not it is a workspace member yet.
That scope is the rules file's (`deterministic_scan.paths`), so narrowing it is
a reviewable change rather than a code change; every path printed in the run
note and in a stale-allowance message is rendered from that same list.
Comment-only lines are skipped; a file that cannot be read, or a code file over
8 MiB, is a tool error (`2`) rather than a silent pass.

### `deterministic_scan` — scope and declared exceptions

`docs/dependency-rules.json` carries one key for this scan:

```json
"deterministic_scan": {
  "paths": ["src", "tests", "benches", "examples", "."],
  "wall_clock_allow": [
    {
      "path": "crates/world-store/benches/snapshot_bench.rs",
      "reason": "a benchmark measures wall clock by definition; …",
      "max_sites": 2
    }
  ],
  "wall_clock_allow_rationale": "an allowance is a reviewed exception, never a silent switch: …"
}
```

* `paths` — entries naming a directory scanned inside every `crates/world-*`
  crate, walked recursively. The single special value `"."` names the crate
  root's **own** code files (`build.rs`, or any other top-level `.rs`),
  non-recursive: `build.rs` and `examples/` are compiled against the crate, so
  they are world code too. Defaults to
  `["src","tests","benches","examples","."]` when the block is absent, so a
  rules file that predates the block cannot silently lose coverage. `"."` is
  legal here and nowhere else — see the allowance entry below.
* `wall_clock_allow[]` — a reviewed exception: `path` (repo-relative, forward
  slashes — a file, or a directory prefix; `"."` is refused, because a `"."`
  allowance would excuse the whole crate), a mandatory non-empty `reason`, and
  a **mandatory `max_sites`** bound. The bound is not optional: an unbounded
  exception silently adopts the next clock that appears in that file, which is
  exactly the failure this scan exists to catch. An allowance excuses the
  host-time rules (`nondeterministic-clock`, `deterministic-sleep`) only; RNG
  and async red lines fire even inside an excused file.
* `wall_clock_allow_rationale` — why the list exists at all; print-only. A
  rationale with an empty or absent `wall_clock_allow` list is refused, because
  that shape is how a renamed list key hides.

Every run prints one `note:` per declared allowance with its path, its reason,
the exact `file:line` sites it excuses and its bound — an exception is never
silent:

```
note: deterministic-scan allowance crates/world-store/benches/snapshot_bench.rs: 2 time site(s) in 1 file(s) at [crates/world-store/benches/snapshot_bench.rs:168 [nondeterministic-clock], crates/world-store/benches/snapshot_bench.rs:177 [nondeterministic-clock]] (max_sites 2); reason: a benchmark measures wall clock by definition; …
```

An allowance that has rotted is a `deterministic-allowlist` **violation**
(`1`), never a warning: a path that matches no scanned file (typo, deleted
file), a path that covers files but excuses no time site (the clock was
removed, so the exception now hides the next one), a missing `reason`, or more
time sites than `max_sites`. Malformed *text* — an unknown key, a backslash
path, a duplicate entry, `max_sites: 0`, a **missing `max_sites`**, a rationale
with no list — is a tool error (`2`), like every other schema problem. The
split is deliberate: a *justification* problem is a finding a reviewer can
argue with (violation, `1`), while a *shape* problem means the file no longer
says what it means (tool error, `2`).

### The `deterministic-io` red line — no host IO in a claimed IO-free crate

A module can claim, in the same rules file, that it does no IO:

```json
{
  "id": "world-ai",
  "io_free": true,
  "paths": ["crates/world-ai/**"]
}
```

`io_free` is **opt-in and per module**: a module entry that omits the key (or
sets `false`) makes *no claim* and is **not scanned** — the checker stays silent
about it rather than guessing. A module that sets `true` promises that its
declared `paths` contain no host IO, and that promise is then checked as source.

The claim is only worth anything if it is machine-checked, which is why the line
is phrased as "the crate is IO-free" and not as "the crate looks pure". Measured
on the current tree: eight crates claim `io_free: true` (world-domain, world-rng,
world-math, world-gen, world-sim, world-ai, fate-engine, agent-runtime), and the
four that do real IO (`world-content`, `world-store`, `model-client`, `app-api`)
claim nothing.

For every `io_free: true` module the scan reads each `.rs` file under its
`paths` — `src`, `tests`, `benches`, `examples` and crate-root files alike,
because a test that reads a file is still a crate that reads files — and a line
containing any of these needles is a `deterministic-io` **violation** (`1`):

| needle | why |
| --- | --- |
| `std::fs::` | filesystem access ties a pure crate to the host's disk |
| `std::net::`, `TcpStream`, `TcpListener`, `UdpSocket` | sockets make the result depend on a network peer |
| `std::process::` | spawning or probing processes is host IO |
| `std::env::var` | reading the environment makes the result depend on who launched it |
| `reqwest::` | an HTTP client inside a pure crate |
| `tokio::net`, `tokio::fs`, `tokio::process` | the async equivalents of the same three holes |
| `rusqlite::` | a database handle inside a pure crate |

`std::io::` is deliberately **not** a needle: writing a `Vec<u8>` is how
serialization works, and treating it as host access would fire on every
`impl Serialize`. `include!`, `include_str!` and `include_bytes!` lines are
skipped — they inline data at compile time and produce no runtime IO. Comments,
string literals and character literals are excluded too, so a denylist of IO
names kept in a string (as `agent-runtime` keeps one) is data, not a call.

Every scanned module prints one line whether it is clean or not — a module whose
declared paths hold no Rust source says so instead of passing silently:

```
note: io-free scan world-ai: 13 .rs file(s) under [crates/world-ai/**], 0 io hit(s)
note: io-free red line: 8 module(s) declare io_free: true, 140 .rs file(s) scanned, 0 io site(s) found, 0 excused by deterministic_scan.io_allow; text approximation: …
```

Exceptions live in `deterministic_scan.io_allow`, with the same contract as
`wall_clock_allow` — repo-relative `path`, mandatory non-empty `reason`, and a
**mandatory `max_sites`** bound. The list is validated only when at least one
module claims `io_free: true`: an `io_allow` list that excuses nothing is a rule
that stopped being enforced, so it is a tool error (`2`). An unused entry is a
`deterministic-allowlist` violation (`1`), because an exception nobody needs
silently widens the next time IO appears. The bound is not optional either: an
exception without `max_sites` adopts the next IO call someone adds to the file.

Because this is a text scan, its blind spots are part of the contract and are
printed by `--explain`:

```
boundary-check: deterministic-io known blind spots — an aliased path (`use std::fs as f; f::read(..)`),
a needle re-exported under another name, a macro that expands to an IO call, or a path built at
runtime is not detected; comments, string/character literals and include!/include_str!/include_bytes!
lines are excluded, so a denylist of IO names held in a string does not fire
```

`use std::fs::{self, …}` is caught (the `use` line itself carries the needle);
`use std::fs as f;` followed by `f::read(..)` is not. The line catches the
careless case, not a determined concealment — a reviewer still reads an
`io_free` claim as a claim, not as a proof.

### Content package checks (`--check-assets`)

`docs/02-directory-rules.md` §8.1 requires every content asset to carry
`dataset_version` (an integer ≥ 1 — the field is never `schema_version`) and
requires `manifest.json` to be the only load entry point, with per-file `sha256`
hashes. Line 205 states the acceptance criterion this implements: *the asset
verification script is an extension of `just check-boundaries`; a missing
`dataset_version` or a manifest hash that disagrees with the file must fail*.

```pwsh
cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json --check-assets
cargo run --quiet -p boundary-check -- --check-assets                     # asset checks only
cargo run --quiet -p boundary-check -- --check-assets --assets-root path\to\content
```

The package root defaults to `<workspace-root>/assets/content`; `--assets-root`
overrides it (relative paths resolve against `--workspace-root`, like `--rules`)
and is rejected unless `--check-assets` is present. Without `--check-assets`
nothing changes; `--rules` alone never inspects assets, and `--check-assets`
alone prints a `note:` saying `docs/dependency-rules.json` was not enforced.

| rule id | fails when |
|---|---|
| `assets-manifest` | `manifest.json` is missing, unparseable or not an object; `dataset_version` is absent or not an integer ≥ 1; `files` is absent, not an array, or empty; a `files[]` record lacks a valid `path`/`sha256` (64 hex)/`bytes`, repeats a path, or names a directory; a listed file does not exist; a `.json` data file on disk is not listed |
| `assets-hash` | a file's size or `sha256` differs from the manifest; `content_hash` does not match the digest of `files[]`; `total_bytes` does not equal the sum of `files[].bytes` |
| `assets-json` | a listed `.json` data file does not parse |
| `assets-dataset-version` | a data file's top-level `dataset_version` (or its `x-dataset-version` alias, which the JSON Schema document itself uses) is absent, not an integer ≥ 1, or ≠ the manifest's |
| `assets-float` | a JSON float appears anywhere under `templates/` or `rules/` (recursive scan; the message carries the JSON path, e.g. `$.archetypes[0].weight`) |

Contract details:

* hashing is **sha256**, the manifest's algorithm — not the `blake3` the runtime
  uses; `content_hash` is the digest over `<path>\t<sha256>\t<bytes>\n` lines
  sorted by path, so a manifest edited without re-recording its digest fails;
* `manifest.json` itself and `*.md` files are exempt from the "must be listed"
  rule — every other `.json` file under the package root must appear in
  `files[]`;
* the float ban is the asset-side counterpart of the `docs/05` rule that floats
  must be quantized before they reach authoritative state (§2.3; §11 lists it
  among the invariants), and `assets/content/README.md` §6 requires it here;
* a missing package root, or a file that cannot be read, is a tool error (`2`),
  never a pass; a missing `manifest.json` inside an existing root is a violation
  (`1`), because §8.1 forbids directory-scan loading. A package that is absent
  entirely therefore cannot be silently "fine".

### `database_ownership`

* owners are read from `database_ownership`; each owner's `owns` entries give
  database file tokens (last path segment, wildcards ignored) and `tables` give
  owned table names (a trailing `*` is a prefix glob, e.g. `projection_*`);
* a reference from another module to an owner's file token or table is a
  `database-ownership` violation; a module's own `forbidden_tables` are checked
  the same way;
* table names only count in SQL context (`select/insert/update/delete/create/
  drop/alter/with/replace`), so a model type named `Save` is not mistaken for
  the `saves` table;
* the run always prints the number of file/table references it actually saw.
  Today that count is `0` because no database code exists yet — the note says so
  instead of letting zero-by-omission look like a pass.

## Rules-file strictness

Every object is parsed with `deny_unknown_fields`. An unknown key is a **tool
error that names the key**, not something ignored:

```
boundary-check: error: rules file is not valid JSON/schema: unknown field `forbidden_dependencie`, expected one of …
```

Three documentation-only companions are accepted **explicitly** and never change
what is enforced: `allowed_dependencies_rationale`,
`forbidden_dependencies_rationale`, `forbidden_technologies_rationale`. A
rationale key without its list is rejected (it is almost always a renamed list
key, i.e. a rule that silently stopped being enforced).

## Self-test

`--self-test` builds small real cargo workspaces in `%TEMP%` and asserts both
directions, in-process **and** by re-spawning this binary so the real exit codes
are observed:

```
self-test: PASS clean-workspace: in-process exit 0, binary exit 0
self-test: PASS undeclared-dependency: … exit 1 […]
self-test: PASS forbidden-technology: … exit 1 […]
self-test: PASS nondeterministic-clock: … exit 1 […]
self-test: PASS database-ownership: … exit 1 […]
self-test: PASS malformed-rules: in-process exit 2, binary exit 2
self-test: PASS unknown-rule-id: in-process exit 2, binary exit 2
self-test: PASS unowned-member: … exit 1 […]
self-test: PASS outside-graph: in-process exit 0, binary exit 0
self-test: PASS chrono-utc-now: … exit 1 […]
self-test: PASS sleep-in-src: … exit 1 […]
self-test: PASS bench-leak-unallowed: … exit 1 […]
self-test: PASS bench-leak-allowed: in-process exit 0, binary exit 0
self-test: PASS stale-allowlist: … exit 1 […]
self-test: PASS allowlist-without-reason: … exit 1 […]
self-test: PASS allowance-over-budget: … exit 1 […]
self-test: PASS sleep-allowed-in-src: in-process exit 0, binary exit 0
self-test: PASS include-str-is-not-an-import: in-process exit 0, binary exit 0
self-test: PASS path-attribute-escape: … exit 1 […]
self-test: PASS unknown-key-in-scan: in-process exit 2, binary exit 2
self-test: PASS build-script-clock: … exit 1 […]
self-test: PASS example-clock: … exit 1 […]
self-test: PASS build-script-clock-allowed: in-process exit 0, binary exit 0
self-test: PASS allowance-without-bound: in-process exit 2, binary exit 2
self-test: PASS crate-root-not-declared: in-process exit 0, binary exit 0
self-test: all 25 cases passed
```

Cases 10–20 are the `deterministic_scan` contract: the wider needle table
(`chrono::Utc::now`), a bench clock with and without a declared allowance, a
stale/unjustified/over-budget allowance, a justified `src` allowance, the
`include_str!` non-finding, a real `#[path]` escape, and an unknown key inside
the block. Cases 21–25 are the scope contract: a clock in `build.rs` and in
`examples/` is a violation, the same `build.rs` clock is excused by a justified
bounded allowance and printed with its exact site, an allowance with no
`max_sites` is a tool error, and a rules file that omits `"."` from `paths`
leaves the crate root unscanned — the scope follows the declaration.

Unit tests live next to the code (`src/*.rs`); `tests/cli.rs` drives the real
binary for the exit-code contract. For the content package, `src/assets.rs` unit
tests build minimal packages in `%TEMP%`, and `tests/cli.rs` additionally checks
the real `assets/content` package (clean, tampered-by-one-byte, missing root).

## Limitations (read before trusting a green run)

* **Manifest-level, direct edges.** `cargo metadata --no-deps` reports what each
  `Cargo.toml` declares. A dependency pulled in transitively by a third-party
  crate is invisible, and `allowed_dependencies` is checked against *declared*
  member-to-member edges only (no closure). Every declared kind counts —
  normal, dev and build — because a test-only layering leak is still a leak;
  the cycle check alone ignores dev-dependencies.
* **Text, not a call graph.** The deterministic red lines are literal patterns.
  `std::time::Instant::now()` is caught; `use std::time::Instant as I; I::now()`
  is not, and neither is a clock reached through a helper: a world function that
  calls `some_crate::now_millis()`, where `some_crate` is not a `world-*` crate
  or is a wrapper over `chrono`, is invisible. The scan also does not evaluate
  `#[cfg(...)]`, so a clock in `#[cfg(test)]` code inside `src/` is reported
  exactly like a production one (deliberate: `cfg(test)` code is not compiled
  into a release build, so a false positive here is cheap and a false negative
  is not), and a clock hidden behind a macro or a proc-macro expansion is
  invisible because only source text is read. Build scripts and examples are
  now inside the scope (`build.rs` via `paths: ["."]`, `examples/` via its own
  entry), but a `build.rs` that generates code containing a clock call at build
  time still passes — the scan reads what is committed, not what is emitted.
* **Declared exceptions are data, not code.** Anyone who can edit the rules file
  can widen the allowlist; the bound on that is review of
  `docs/dependency-rules.json` (every entry needs a reason, is printed on every
  run, and cannot excuse RNG or async work), not the checker.
* **`generated_contracts_manual_edit` needs version control.** The checker can
  prove "a generated module has no runtime dependency"; proving a generated file
  was not hand-edited belongs to `just check-generated`.
* **npm edges are advisory.** `package.json` dependencies map to module ids only
  for `@worldcreation/*` packages; anything else is treated as external.
* **The checker's own package is excluded from content scans** (its rule tables
  and test fixtures contain the very literals it searches for). Dependency-edge
  checks still apply to it, and the exclusion is printed as a `note:` on every
  run.
* **No JSON Schema validation.** `--check-assets` asserts the manifest shape,
  hashes, `dataset_version` equality and the `templates/`+`rules/` float ban, but
  it does not validate `schema/dataset.schema.json` against the data files. A
  `templates/world.json` that parses and declares the right version while
  violating the schema still passes; wiring in a real validator is a separate
  job.
* **Floats are only banned under `templates/` and `rules/`.** `names/`,
  `iconography/` and the schema itself may hold floats (e.g. a default value);
  that mirrors `assets/content/README.md` §6 rather than a global rule.
* **Hashes prove the files match the manifest, not that the data is good.** A
  manifest regenerated from already-tampered files (every `sha256`,
  `content_hash` and `total_bytes` recomputed) is internally consistent and
  passes; version control is the guard for that direction.

## Deliberate non-goals

* It does not fix violations, reformat manifests or rewrite the rules file.
* It does not decide architecture. `docs/dependency-rules.json` is the single
  source of truth; when a rule is wrong, the fix belongs in that file and in a
  job, not in a special case here.
* It does not replace `cargo clippy` / `cargo test`: `just lint` and `just test`
  cover code quality and behaviour.