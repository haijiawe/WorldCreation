# JOB-0056 — verification

| 项 | 值 |
| --- | --- |
| 判定 | **completed** (this slice)；无能力移动 |

Verdict: **completed (this slice)**. No capability moves; `docs/06` accounting is unchanged by this
job. What changed is the cost of a build and the set of things a gate notices.

Starting commit `c775c3d`; landed as **`f5349f2`** (12 files, +838 -35). Every number below was produced on that tree plus this job's diff, in
`D:\WorldCreation`, with `CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-main`.

## 1. Files

| file | before | after | change |
|---|---:|---:|---|
| `Cargo.toml` | 1,032 B | 2,372 B | +33 −1, new `[profile.dev]` / `[profile.test]` |
| `justfile` | 13,231 B | 14,305 B | +14, `test-python` recipe, `test` calls it, two `setup-check` guards |
| `services/training/pyproject.toml` | 559 B | 1,182 B | +8, `dev` extra |
| `jobs/JOB-0056-build-defaults/**` | — | new | this record |

All three edited files are LF, no CR bytes, and end with a newline (checked byte-wise: `cr=0`,
last byte `0x0A`).

## 2. The profile change, measured

The numbers in §2 of the contract came from two measurements of the same command
(`cargo test --workspace --all-targets`, then `--no-run` for the second), differing only by the
profile settings.

Before (61.95 GB in `target-main`, `debug/` = 60.26 GB):

```
deps/*.pdb     668 files   22.5 GB
incremental/               25.0 GB
deps/*.rlib    819 files    6.9 GB
deps/*.rmeta  2223 files    1.3 GB
deps/*.exe     615 files    1.9 GB
```

After (2.9 GB in `target-main`):

```
pdb         191 files  1.7 GB
rlib        146 files  0.3 GB
rmeta       146 files  0.1 GB
exe         182 files  0.5 GB
incremental          absent
```

`cargo test --workspace --all-targets --no-run` exit code **0** with the new profiles, and the full
`just verify` exit code **0** afterwards — so the reduction is not purchased by breaking the build.

The 8 stale `libstudio_host_lib-*.rlib` copies (2.1 GB, newest 2026-11-20 05:06, oldest
2026-11-16 06:36) disappeared as a side effect: without an incremental cache cargo stops
accumulating superseded artifacts for the same crate.

Disk state on the development machine, same session:

| | before | after |
|---|---:|---:|
| `D:` free | 10.5 GB | 81.7 GB |
| `.tmp` total | 87.5 GB | 9.0 GB |

## 3. The gate that was not running

`just test` before: `cargo test --all-targets` + `pnpm -r test`. It never invoked Python.

After: it also runs `just test-python`, whose body is

```
cd services/training; python -m pytest tests -q; exit $LASTEXITCODE
```

Evidence that this is now inside the gate — the line appears in the `just verify` log:

```
$ just verify
...
615 passed in 13.10s
```

Three independent facts behind the recipe:

- **615 tests, 13 files** (`Get-ChildItem services/training/tests -Filter "test_*.py"` → 13).
- **They must run from `services/training`.** From the repo root the same command reports
  `Interrupted: 13 errors during collection` and `13 errors in 0.35s`, exit 2 — every file fails to
  import because `worldcreation_training` is only importable from that directory.
- **A failure propagates.** `pwsh -NoProfile -Command 'cd ...; python -m pytest tests -q -k
  zzz_no_such_test; exit $LASTEXITCODE'` → `615 deselected` and **exit 5**, so the recipe cannot
  swallow a red suite. (The `; exit $LASTEXITCODE` is there because `pwsh -Command` otherwise
  discards a native command's exit code — a lesson this repository has already paid for once.)

## 4. The undeclared dependency

`just lint` and `just lint-python` both run `python -m ruff check services/training --select
E4,E7,E9,F`. Before this job, `ruff` appeared in **no** dependency declaration: `git grep -n ruff`
found only the two justfile lines, two doc paragraphs, and `README.md`.

Now `services/training/pyproject.toml` declares it:

```toml
[project.optional-dependencies]
test = ["pytest>=8"]
dev = ["pytest>=8", "ruff>=0.16,<0.17"]
```

The upper bound is deliberate and the reasoning is in the file: ruff ships new rules in minor
releases, and a gate that flips red on a routine `pip install -U` is one people learn to ignore —
the same argument that narrowed the rule set in `docs/04` §9.1.

## 5. The guard, and its negative control

`setup-check` gained two lines:

```
== python tooling (the lint gate needs ruff) ==
python 3.14.5
ruff 0.16.3
setup-check: OK
```

Exit code **0**.

A guard that never fires is not a guard, so it was fired on purpose. The same line shape with a
module that does not exist:

```
$ pwsh -NoProfile -Command 'python -m ruff_not_installed --version; if ($LASTEXITCODE -ne 0) { Write-Error "ruff is missing: install with pip install -e services/training[dev]"; exit 1 }'
C:\...\python.exe: No module named ruff_not_installed
Write-Error: ruff is missing: install with pip install -e services/training[dev]
guard exit=1 (expect 1)
```

So the message a person actually sees names the command that fixes it, instead of
`ModuleNotFoundError` several steps into a lint run.

## 6. Gates

| gate | exit | evidence |
|---|---:|---|
| `cargo test --workspace --all-targets --no-run` | 0 | build succeeds under the new profiles |
| `cargo test -p world-sim --lib` | 0 | `648 passed; 0 failed` |
| `just setup-check` | 0 | `python 3.14.5`, `ruff 0.16.3` |
| `just test-python` | 0 | `615 passed in 9.36s` |
| `just verify` | **0** | full log `.tmp/verify-0056c.log` |
| ↳ `setup-check` | 0 | `setup-check: OK` |
| ↳ `check-generated` | 0 | `check-generated: OK` (the renamed diagnostics field does not reach generated contracts) |
| ↳ `check-boundaries` | 0 | unchanged 26 modules / 23 packages / 50 edges |
| ↳ `kernel-vectors` | 0 | `3418 bytes, 44 vectors` — not regenerated |
| ↳ `world-golden` | 0 | not regenerated |
| ↳ `cargo test` | 0 | `648 passed` (world-sim lib) among the workspace suites |
| ↳ `pnpm -r test` | 0 | `packages/contracts` 27 passed, `apps/studio` 360 passed (26 files) |
| ↳ `test-python` | 0 | **`615 passed in 13.10s`** — first time inside `verify` |

`SchemaVersion` stays 5, 37 systems, 523 conflicts, both golden files unchanged, `release` profile
untouched so the JOB-0049 reproducible hashes stand.

## 7. One process failure worth recording

An earlier `just verify` in this same session failed with four `trade_system` red tests
(`461` vs `116`, `Money(192)` vs `Money(48)`, `480` vs `120`). The cause was not the code: that gate
ran **while a subagent was midway through editing
`crates/world-sim/src/systems/trade_system.rs`**, so the compiler saw a half-applied tree.

The same four tests pass in isolation (`15 passed`) and the full lib suite passes
(`648 passed`) on the quiet tree. Recorded here because the failure mode — *a gate that runs while
a file is being rewritten reports a defect that does not exist* — will recur every time a gate and
an editing agent overlap. The rule this implies: **a whole-repo gate runs on a quiet tree, or its
result is not evidence.**

## 8. Deviations

1. **`debug = 1`, not `debug = 0`.** `debug = 0` would remove nearly all of the `.pdb` mass, but a
   backtrace would then print addresses instead of `file:line`. Line tables are the part that makes
   a panic report useful, so they stay.
2. **`incremental = false` costs edit-rebuild time.** It is a real trade: small edits now recompile
   the crate instead of patching an incremental cache. Full gates recompile anyway, and the cache
   was the second-largest directory in the tree.
3. **The Python interpreter is not pinned.** `requires-python = ">=3.11"` stays open-ended; this
   machine runs 3.14.5. Pinning an interpreter for a service whose runtime dependency list is empty
   buys less than it costs.
4. **A trailing newline was added to `services/training/pyproject.toml`**, which previously ended
   without one. One byte, recorded because it is the kind of change that looks like noise in a diff.

## 9. Not verified

- **That 5 GB holds for a different target triple or a dependency bump.** The number is measured on
  this machine, this toolchain (1.96.0), `x86_64-pc-windows-msvc`.
- **That no other machine has a different Python and a different ruff.** `setup-check` asserts
  presence, not version equality with 3.14.5 / 0.16.3.
- **That the Python suite passes on Windows without a GBK-safe console.** The suite prints ASCII
  only by design (`cli.py` documents this), but only this machine ran it.

## 10. Conclusion

Three defaults were wrong in ways no test could show: a build that cost 62 GB, a 615-test suite in
no gate, and a lint dependency that was never declared. All three are fixed, and each fix comes with
a number or a negative control rather than an assertion that it works.

The most reusable part is the third: a test suite that no gate runs is indistinguishable from a test
suite that passes. The count is now inside `verify`, so the next time it goes red, `verify` is what
says so.
