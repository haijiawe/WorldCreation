# WorldCreation workspace commands.
# Windows-first. Every recipe must be runnable from a clean clone without global state.
set shell := ["pwsh", "-NoProfile", "-Command"]
set windows-shell := ["pwsh", "-NoProfile", "-Command"]
set dotenv-load := false

default:
    @just --list

# Toolchain and prerequisite sanity. Must pass before anything else.
setup-check:
    @Write-Host "== versions =="
    cargo --version
    rustc --version
    node --version
    pnpm --version
    @Write-Host "== rust toolchain pin =="
    @if (-not (Select-String -Path rust-toolchain.toml -Pattern '1\.100\.1' -Quiet)) { Write-Error "rust-toolchain.toml is not pinned to 1.100.1"; exit 1 }
    @Write-Host "== workspace resolves =="
    cargo metadata --no-deps --format-version 1 | Out-Null
    @Write-Host "== node workspace installed =="
    @if (-not (Test-Path node_modules)) { Write-Error "node_modules missing: run 'pnpm install'"; exit 1 }
    @Write-Host "== python tooling (the lint gate needs ruff) =="
    @python -c "import sys; print('python', sys.version.split()[0])"; if ($LASTEXITCODE -ne 0) { Write-Error "python is missing: 'just lint' runs 'python -m ruff check services/training'"; exit 1 }
    @python -m ruff --version; if ($LASTEXITCODE -ne 0) { Write-Error "ruff is missing: 'just lint' runs 'python -m ruff check services/training --select E4,E7,E9,F'. Install it with 'pip install -e services/training[dev]'"; exit 1 }
    @Write-Host "setup-check: OK"

# Regenerate TypeScript contracts from Rust DTOs into the committed location.
generate:
    cargo run --quiet -p contracts-gen -- --out packages/contracts/src/generated

# Fail if the committed contracts differ from a fresh generation.
check-generated:
    @if (Test-Path .tmp/generated) { Remove-Item -Recurse -Force .tmp/generated }
    cargo run --quiet -p contracts-gen -- --out .tmp/generated
    @git diff --no-index --stat --exit-code .tmp/generated packages/contracts/src/generated; if ($LASTEXITCODE -ne 0) { Write-Error "check-generated: generated contracts are stale or hand-edited"; exit 1 }
    @Write-Host "check-generated: OK"

# Generate the agent map (docs/agent-map.md): the task -> file -> gate index an
# AI agent reads before it opens anything else. Every table but §1 is derived from
# a single source of truth (ALL_META, Stage, the workspace, the justfile), so a
# stale map cannot survive this command: it is rewritten, not edited.
repo-map:
    cargo run --quiet -p repo-map -- --out docs/agent-map.md

# Fail if the committed agent map differs from a fresh generation.
#
# Same shape as check-generated, for the same reason: a map nobody regenerates
# starts lying about where things are, and a liar is worse than no map.
check-repo-map:
    cargo run --quiet -p repo-map -- --check docs/agent-map.md

# Fail if active docs disagree with docs/status.json (single source of truth).
check-doc-status:
    node tools/dev/doc-status-check/main.mjs

# Machine-check docs/dependency-rules.json against the real workspace.
check-boundaries:
    cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json

# Machine-check the content data pack: manifest shape, per-file sha256/bytes,
# files[] completeness and the templates/ + rules/ no-float rule.
# Never rewrites assets: a mismatch is a failure to fix by hand.
check-assets:
    cargo run --quiet -p boundary-check -- --check-assets

# Fail if the deterministic kernel no longer produces the committed golden vectors.
kernel-vectors:
    cargo run --quiet -p kernel-vectors -- --check

# Intentionally rewrite the kernel vector golden. Review the diff before committing.
kernel-vectors-update:
    cargo run --quiet -p kernel-vectors -- --write

# Fail if the committed world-output golden no longer matches world-gen.
world-golden:
    cargo run --quiet -p world-golden -- --check

# Intentionally rewrite the world-output golden. Review the diff before committing.
world-golden-update:
    cargo run --quiet -p world-golden -- --write

# Scaffold a system module in a domain crate: just new-system <crate-dir> <snake_name> [stage]
[no-exit-message]
new-system CRATE NAME STAGE="":
    cargo run --quiet -p new-system -- --crate '{{CRATE}}' --name '{{NAME}}' {{ if STAGE != "" { "--stage '" + STAGE + "'" } else { "" } }}; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

# Formatting and lints, Rust and TypeScript.
lint:
    cargo fmt --all --check
    cargo clippy --all-targets --all-features -- -D warnings
    pnpm -r lint
    python -m ruff check services/training --select E4,E7,E9,F
    python tools/dev/ui-class-check.py

# Static checks for the Python training service. Deliberately narrow: E4/E7/E9/F
# are correctness rules (unused imports, undefined names, real syntax errors). The
# formatter and the opinionated rule families are NOT enforced here -- 63 findings
# across 28 files of pre-existing code would have to be churned first, and a gate
# that lands already-red teaches people to ignore it. Widen the selection only in
# the same change that fixes the whole tree.
lint-python:
    python -m ruff check services/training --select E4,E7,E9,F

# Fail when a class name in JSX has no CSS rule, or a CSS block that no JSX mentions
# survives. Both directions matter: the first is a page that renders unstyled (the
# `transfer-item*` / `transfer-attempts*` drift was found by eye and only by eye), the
# second is dead weight nobody dares delete. BEM-aware, because `.foo__bar` styles the
# block `foo` -- a plain set comparison reported 23 false orphans before that rule.
#
# Static text comparison, read-only, no build: it cannot see classes assembled at run
# time from variables, so tokens that come out of a template literal are skipped rather
# than guessed at. A green run is a necessary condition, not a proof of styling.
check-ui-classes:
    python tools/dev/ui-class-check.py

# Unit and integration tests that do not require a desktop session.
test:
    cargo test --all-targets
    pnpm -r test
    just test-python

# The training service's own suite (689 tests). It runs from its own directory
# because `worldcreation_training` is importable there without an install step;
# from the repo root pytest collects the files but every import fails.
#
# `--basetemp` keeps the run's temporary directories inside the repo instead of
# under `%TEMP%\pytest-of-<user>`. That path is not merely tidier: pytest rotates
# a `pytest-current` junction there at session teardown, and on a machine where
# that junction has become unreadable the whole suite exits 1 *after every test
# has passed* with `PermissionError: [WinError 5]`. A gate that fails for reasons
# outside the tree teaches people to ignore it, so the suite carries its own base.
#
# Why this recipe exists: before it, `just test` ran only cargo and pnpm, so the
# Python tests were not gated by anything. They passed whenever someone
# remembered to run them by hand and nothing noticed when they stopped passing.
test-python:
    cd services/training; python -m pytest tests -q --basetemp=../../.tmp/pytest-base; exit $LASTEXITCODE

# Determinism replay gate: save, reload, and replay must reproduce the same
# `state_hash` step by step. Two independent entry points so a bug has to survive
# both the library session path and the headless CLI path.
test-replay:
    cargo test -p world-sim --test session_persistence
    cargo test -p worldctl --test golden; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

# JOB-0017 population gate: re-derive the population numbers JOB-0008 and JOB-0014 argued
# from, and fail when they drift outside the committed tolerance bands
# (tests/population/baseline.json carries the numbers, the bands and the reason for each band).
#
# It measures two arms, twice each: the JOB-0014 §3.2 market-only ablation with trade off
# (706 alive) and trade on (759 alive), at realistic_earth / seed 1 / 1,000 beings / 1,000
# ticks. Two runs of the same arm must be bit-identical (strict `state_hash` equality —
# determinism, not tolerance); the counts are then compared against the committed bands
# (±2% alive, ±3 births, ±2.5% deaths, ±4 per location, ±5% transport) so a legitimately
# re-tuned constant does not fail while "trade stopped saving lives" does.
#
# SLOW, and deliberately outside `verify` and outside `cargo test --workspace`:
#   * measured 2026-11-17 on this machine: ~50 s warm (49.9 s wall, `cargo test` 49.44 s),
#     93.8 s warm while other builds shared the machine (test body 71.48 s), and 151.7 s
#     from a cold `tests/population` target (75.68 s of that is the test body, so ~76 s is
#     the one-off build). The four census runs are 4 x ~10.5 s of it: the isolated workspace
#     sets `opt-level = 2`, because a debug build measures 119 s per arm.
#   * `tests/population` is its own workspace (empty `[workspace]` table), so it is invisible
#     to `cargo test --workspace` and to `check-boundaries`; the runner script builds it
#     explicitly with its own CARGO_TARGET_DIR under .tmp/.
# Run it when you touch world-sim's population/needs/consumption/trade systems, or when a job
# cites a population number: slow (~50 s warm), so it is deliberately outside `verify`.
test-population:
    pwsh -NoProfile -File tests/population/run.ps1; exit $LASTEXITCODE

# Cross-seed population scan (JOB-0054). `just test-population` measures five arms at seed 1 and
# judges them; this measures the same five arms at several seeds and reports where the committed
# trade claim actually holds. It found that the claim fails at seed 4 — trade_on and trade_off both
# leave 731 alive with the same 142 ice-cap deaths, while forage_only (781) and world_live (845)
# keep those people alive. That is a property of that world, not a defect, and it is why any
# single-seed number has to be quoted with its seed.
#
# Deliberately NOT a gate: it exits 0 whatever it finds, because "the claim is seed-dependent" is a
# finding to read, not a build to break. `just test-population` keeps the failing-when-drifted job.
# SLOW: five arms x five seeds is 25 census runs (~10 s each warm).
#   just test-seed-scan                       # seeds 1..5
#   just test-seed-scan 1 2                   # a subset (repeat the token, not a comma list)
test-seed-scan *SEEDS:
    @if (Test-Path .tmp) { } # keep the recipe body a single line for just
    pwsh -NoProfile -File tests/population/seed-scan.ps1 {{ if SEEDS =~ '\S' { '-Seeds "' + SEEDS + '"' } else { '' } }}; exit $LASTEXITCODE

# S1 crash-window gate: three real `Stop-Process -Force` kills around snapshot
# write and pointer commit. Windows only, and it needs to build the harness, so it
# is deliberately NOT part of `verify` (which must stay hermetic and side-effect free).
# `-Repeat 3` is the flakiness check; a single run is enough for the per-job gate.
test-fault-injection:
    pwsh -NoProfile -File tests/fault-injection/run-all.ps1; exit $LASTEXITCODE

# Real desktop smoke: launches the built Studio and asserts it reaches ready.
# Fails (exit 4) if the built host is older than the sources: rebuild first when it does.
# `exit $LASTEXITCODE` is load-bearing: the pwsh -Command shell above collapses a failing
# native command to exit 1, which would hide the script's 2/3/4 distinction from just.
test-e2e:
    pwsh -NoProfile -File tests/smoke/e2e-smoke.ps1; exit $LASTEXITCODE

# Real-model end-to-end gate: spawns the real llama-server sidecar (or attaches to
# one you started), asserts a schema-constrained completion, and proves the
# empty-completion rule rejects `200 + empty + 0 tokens`. Needs a real binary and
# GGUF, so it exits 3 (unavailable environment) instead of passing when they are
# missing -- an unrun check is not a pass. Deliberately outside `verify`.
test-model-e2e:
    pwsh -NoProfile -File tests/model/run-model-e2e.ps1; exit $LASTEXITCODE

# Rebuild the debug host with the Tauri CLI, then run the real desktop smoke.
# This is the opt-in fix when `just test-e2e` refuses with "stale-artifact" (exit 4).
test-e2e-rebuild:
    pwsh -NoProfile -File tests/smoke/e2e-smoke.ps1 -Rebuild; exit $LASTEXITCODE

# Proves the release artifacts are byte-reproducible. Two relinks of the same sources must
# produce a byte-identical host executable, and two makensis runs over the normalised input
# must produce a byte-identical installer. Leg 3 re-bundles the same bytes with a different
# mtime and requires a DIFFERENT installer, so leg 2 cannot pass vacuously.
#
# Measured before the fix: two builds of identical sources differed in 20 bytes of the host
# executable (one COFF timestamp copied four times, plus the PDB GUID derived from it), and
# the solid-LZMA installer turned that into ~1.2 kB of difference. `apps/studio/src-tauri/
# build.rs` now passes /Brepro; makensis is normalised here because NSIS 3.13 ignores
# SOURCE_DATE_EPOCH (measured: two runs with the same epoch still differ).
#
# SLOW (~2.5 min: two full tauri builds plus three makensis runs) and it needs the NSIS the
# Tauri bundler downloads on first use, so it is deliberately outside `verify`. `-SkipMechanism`
# skips leg 3 for a machine that cannot afford it; a run that skips it does not claim it.
# `-Emit <path>` writes the reproducible installer, which is the release artifact: the copy
# `tauri build` leaves in the bundle directory is NOT reproducible, because the bundler hands
# makensis a freshly-linked executable whose mtime is "now" and there is no hook in between.
# `-Mutation no-brepro` strips the flag and must exit 1.
# Runs the three legs with no mutation and no emitted artifact.
test-reproducible:
    pwsh -NoProfile -File tests/packaging/reproducible-build.ps1; exit $LASTEXITCODE

# Portable package: the folder runs where it was unpacked, the front end completes a real IPC
# round-trip against the data directory inside that folder, and the per-user directory is
# fingerprinted around the run and must not change. The last part is the assertion that
# matters: a portable run that writes to %APPDATA% anyway is the exact defect this gate is
# for, and "it printed the portable path" cannot see it.
#
# Slow (~2 min: one tauri build, the desktop host launches three times, and a window appears
# each time), so it is outside `verify`. Needs an interactive desktop session and WebView2;
# without them the host never prints its readiness line and the run fails on that, which is
# the honest verdict rather than a skip.
#
# `-SkipBuild` reuses the executable already in the target directory and says in its output
# that it did not build it. The mutations edit apps/studio/src-tauri/src/lib.rs, rebuild, and
# must exit 1; a mutation run deletes the executable afterwards so a mutated build cannot be
# mistaken for a fresh one by the e2e freshness check:
#   pwsh -NoProfile -File tests/packaging/portable-bundle.ps1 -Mutation drop-environment
#   pwsh -NoProfile -File tests/packaging/portable-bundle.ps1 -Mutation drop-marker
# Runs the three legs against a freshly built host, with no mutation.
test-portable:
    pwsh -NoProfile -File tests/packaging/portable-bundle.ps1; exit $LASTEXITCODE

# Replaces CAP-116's simulated rollback leg with a real one. The old gate faked "an older program
# meets a newer save" by rewriting the schema u32 at byte offset 11 of the 55-byte WCSNAP header to
# 999; that proves the current build rejects an unknown version and nothing about an older build.
#
# The pre-rewrite object database contains a commit whose SUPPORTED_SCHEMA_VERSIONS is `&[1]` (9db8060),
# so this gate builds that commit's own world-store in a throwaway worktree and asks it two questions: does
# it refuse a schema-5 snapshot the current build wrote, and can it still read back its own file?
# The second is the control — without it, "refused" is also what a broken build does.
#
# SLOW (~2-4 min: a cold build of an unrelated tree) and it needs git, so it stays outside `verify`.
# The worktree is removed in `finally`. `-Mutation same-commit` builds HEAD as the "old" side and
# must exit 1; a gate that cannot fail is a gate nobody should trust.
# Runs the historical build against a snapshot the current build writes.
test-version-skew:
    pwsh -NoProfile -File tests/packaging/version-skew.ps1; exit $LASTEXITCODE

# Measurement-only gate for perf-baseline 批次: the coverage matrix and a same-machine release A/B.
#
# Deliberately NOT part of `verify`. `verify` must stay finishable in a coffee break and
# side-effect free; this one builds two optimised profiles, runs the harness twice per side
# over a full 1,000-tick combined run plus 47 per-system and 5 per-stage runs, and takes
# several minutes. It records rather than judges: being over a budget still exits 0, exactly
# like the harness itself (docs/10 §4 -- reported, never enforced).
#
# What it answers that `verify` cannot:
#   * the real coverage matrix -- 47/47 systems measured, 5/9 stages measured, the four stages
#     that have no systems named rather than silently missing (report line `coverage`);
#   * whether fat LTO actually helps this tree, measured on one machine, same inputs, same
#     seed. `release-perf` is a measurement profile only: `[profile.release]` is untouched so
#     JOB-0049's byte-reproducible gate keeps its default.
#
# Raw JSONL goes to .tmp/perf-gate/ and is not committed; jobs/perf-baseline 批次/evidence/ holds the
# summary. `--coverage-ticks 200` is what keeps 52 runs affordable; combined still runs the
# full `--ticks`.
test-performance:
    pwsh -NoProfile -File tests/performance/run-ab.ps1; exit $LASTEXITCODE

# 快速迭代门禁：配置/文档/静态检查 + workspace 编译。
# 不跑全量测试、clippy、前端/Python 套件。用于编辑循环；
# 合并/发布前仍跑 `just verify`，因为它不是完成门禁。
verify-fast:
    just setup-check
    just check-generated
    just check-repo-map
    just check-doc-status
    just check-boundaries
    just check-assets
    cargo fmt --all --check
    cargo check --workspace --all-targets

# Full gate used before a job is reported done.
verify:
    just setup-check
    just check-generated
    just check-repo-map
    just check-doc-status
    just check-boundaries
    just check-assets
    just kernel-vectors
    just world-golden
    just lint
    just test