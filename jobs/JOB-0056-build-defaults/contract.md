# JOB-0056 — the build defaults and the gates that were not running

Status: completed (this slice). No capability moves; this job is about the defaults that every
later job inherits.

Starting commit `c775c3d`. Rollback point `c775c3d`.

## Why this is a job and not housekeeping

Two of the three findings here are the kind that never announce themselves:

1. A full build of this workspace cost **62 GB** on disk, and the largest single category was not
   source or dependencies — it was **debug information for 668 test binaries** (22.5 GB of `.pdb`)
   plus a **25 GB incremental cache**. On the machine this was developed on, that is what turned a
   `ENOSPC` into a recurring interruption. Two profile settings remove 95% of it.
2. **615 Python tests existed and no gate ran them.** `just test` was `cargo test` plus
   `pnpm -r test`. The Python suite passed whenever a human remembered `Set-Location
   services/training; python -m pytest`, and nothing anywhere would have noticed if it stopped
   passing. A test suite outside every gate is a comment, not a test.
3. `just lint` runs `python -m ruff ...`, but **ruff was declared nowhere** — not in
   `pyproject.toml`, not checked by `setup-check`. On a clean clone the lint gate dies with
   `No module named ruff` and the message never says what to install.

None of these show up as a failing test. All three are the difference between a workspace that
works on this machine and one that works on the next one.

## What changed

| file | change | why |
|---|---|---|
| `Cargo.toml` | `[profile.dev]` and `[profile.test]`: `debug = 1`, `incremental = false` | 62 GB → 2.9 GB per full build, measured below |
| `justfile` | new `test-python` recipe; `test` now calls it | 615 tests were outside every gate |
| `justfile` | `setup-check` asserts `python` and `ruff` exist, with the install command in the message | the lint gate had an undeclared dependency |
| `services/training/pyproject.toml` | new `dev` extra: `pytest>=8`, `ruff>=0.16,<0.17` | makes `pip install -e .[dev]` produce a machine where the gate can run |

## The measurement behind the profile change

Before, after `cargo test --workspace --all-targets`:

| directory | size | what it is |
|---|---:|---|
| `debug/deps/*.pdb` | 22.5 GB | 668 symbol files, one per test binary |
| `debug/incremental/` | 25.0 GB | incremental-compilation cache |
| `debug/deps/*.rlib` | 6.9 GB | 819 files, including **8 stale copies** of the same 260 MB `studio-host` rlib (2.1 GB) |
| `debug/deps/*.exe` | 1.9 GB | 615 test binaries |
| `debug/deps/*.rmeta` | 1.3 GB | 2223 files |
| **`debug/` total** | **60.3 GB** | |

After the profile change, same command:

| | before | after |
|---|---:|---:|
| `target-main` | 61.95 GB | **2.9 GB** |
| `.tmp` total | 87.5 GB | **9.0 GB** |
| `deps/*.pdb` | 668 files / 22.5 GB | 191 files / 1.7 GB |
| `deps/*.rlib` | 819 files / 6.9 GB | 146 files / 0.3 GB |
| `deps/*.exe` | 615 files / 1.9 GB | 182 files / 0.5 GB |
| `incremental/` | 25.0 GB | **absent** |

`debug = 1` is the deliberate half: it keeps line tables, so a panic still prints `file:line`
(that is what makes a Rust backtrace useful), and drops the type and variable information that was
the bulk of each `.pdb`. `release` is untouched, so the reproducible-build gate from JOB-0049 —
`/Brepro`, normalised mtime, pinned `sha256` — still produces the same bytes.

## Invariants this job establishes

1. **A full clean build of this workspace stays under 5 GB.** The profile settings are the
   mechanism; the number is the promise. If a dependency makes it jump, that is worth noticing.
2. **`just test` runs every test suite in the repository.** Today that is Rust, TypeScript and
   Python. A fourth language would have to be added here or it is ungated by default.
3. **Every command in `just lint` has a declared dependency.** `setup-check` fails with the install
   command when one is missing, rather than letting the lint step die with an import error.
4. **`release` artifacts are not touched by any of this.** The reproducible-build hashes are
   unchanged.
5. **The Python gate keeps running from `services/training`, not the repo root.** From the root
   pytest collects the files and every import fails with 13 collection errors; the recipe encodes
   the working directory that works.

## Acceptance

```powershell
$env:CARGO_TARGET_DIR="D:\WorldCreation\.tmp\target-main"
cargo test --workspace --all-targets --no-run     # then measure target-main
just setup-check
just test-python
just verify
```

Expected: build succeeds; `target-main` under 5 GB; `setup-check` prints `python 3.x` and
`ruff 0.16.x`; `test-python` reports `615 passed`; `verify` exits 0.

The negative control for the new guard: run `setup-check`'s ruff line with a module that does not
exist and confirm it exits 1 with the install hint (recorded in verification §5).

## What this job does not do

- It does not add ESLint or Prettier to the Studio app. `lint` there is `tsc --noEmit`, which is a
  type checker, not a linter. Adding either would reformat or flag existing code wholesale, and the
  repository already has a written position on gates that are born red (`docs/04` §9.1). Recorded
  as a known gap rather than silently accepted.
- It does not pin the Python interpreter. `requires-python = ">=3.11"` has no upper bound; the
  machine here runs 3.14.5. Python is used only by the training service, whose runtime dependency
  list is empty.
- It does not touch `%LOCALAPPDATA%` caches, cargo's registry cache, or `node_modules`.
