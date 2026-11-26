# Desktop E2E smoke test

`e2e-smoke.ps1` launches the **real** WorldCreation Studio desktop application and asserts
that it becomes usable. It is deliberately not a component test: nothing here mounts React,
stubs the IPC bridge, or drives a browser. If the built host executable is missing, the
script fails; it does not skip and it does not pass. If the executable is **older than the
sources it is supposed to validate**, the script refuses to launch it and fails with exit 4
(the freshness gate, below) instead of reporting a green result for a build that no longer
matches the tree.

Run it with:

```powershell
just test-e2e
# or, directly:
pwsh -NoProfile -File tests/smoke/e2e-smoke.ps1

# rebuild the debug host first, then smoke it (the fix for "stale-artifact", exit 4):
pwsh -NoProfile -File tests/smoke/e2e-smoke.ps1 -Rebuild
# or:
just test-e2e-rebuild
```

Both `just test-e2e` and `just test-e2e-rebuild` forward the script's exit code unchanged
(the recipes end with `; exit $LASTEXITCODE`, which is needed because the justfile's
`pwsh -Command` shell otherwise collapses a failing native command to `1`), so a stale
artifact is exit 4 through `just` too.

## What it proves (measured, per run)

A PASS means every one of these actually happened in that run:

0. **The binary is not stale** — its mtime is at least as new as the newest file that gets
   compiled or embedded into it (the freshness gate, below). Without this, every other
   assertion would be about some older build and a PASS would mean nothing for this tree.
   The one exception is an explicit `-ExePath` pointing outside the build tree, where the
   gate is waived loudly and the PASS explicitly does not claim freshness.
1. **The desktop process started** — the built `studio-host` executable was launched as a
   real OS process, stdout/stderr redirected to a capture file.
2. **A window was created and shown** — the host prints
   `studio: ready correlation_id=… app_version=… data_dir=… log_file=…` only after Tauri
   created the main window and that window is visible
   (`apps/studio/src-tauri/src/lib.rs`, `announce_ready`). A headless process that never got
   a window exits with code 10 instead of printing that line.
3. **The readiness line carries a correlation id** — so a failure in a run can be tied to the
   host's own logs. No correlation id is a failure, not a warning.
4. **The command path really ran** — the front end must complete one real
   WebView2 → Tauri IPC → Rust round-trip, which the host logs as
   `<command> ok correlation_id=…`. The command is whichever one the landing page
   issues (`list_worlds` then `projection_query` for the world page, `get_app_info`
   for the app-info page); the script accepts an explicit list and reports which one
   proved the round-trip. The window opening alone is not
   enough: this is what separates "the app came up" from "the app can talk to its Rust core".
5. **It stayed alive and shut down cleanly** — the process must still be running after
   readiness, must exit within `-GracefulExitSeconds` of a `WM_CLOSE`, and must exit `0`.
   A hang, a forced kill, or a non-zero exit is a FAIL: "printed ready, then crashed" is not
   a passing desktop app.

## The freshness gate (a stale binary is exit 4, never a PASS)

Assertions about a window, an IPC round-trip and a clean exit are assertions about the
**binary that was launched**. If that binary predates the sources, all of them can be true
and still tell you nothing about the current tree — the classic false green. This was
measured on this machine, not hypothesised: the host at
`apps/studio/src-tauri/target/debug/studio-host.exe` (mtime `2026-11-15 18:06:17Z`) was
older than `crates/world-gen/src/content.rs` (`2026-11-15 19:46:12Z`) and older than
`apps/studio/dist/index.html` (`18:46:21Z`, i.e. the front end had been rebuilt after the
binary was linked), and the old script still printed `E2E SMOKE: PASS`.

The rule is simple and mechanical:

> The executable's mtime must be **>=** the newest mtime among the files that are compiled
> or embedded into it. If it is older, the script fails with **exit 4**, prints both
> timestamps and the name of the newest input, and does not launch anything.

Inputs watched (build outputs excluded, see below):

| Watched input | Why |
|---|---|
| `crates/**/*.rs` | root workspace crates (conservative: only `crates/app-api` is a direct host dependency, but a smoke PASS should not outlive a tree-wide source change) |
| `crates/**/Cargo.toml` | workspace membership/dependency edits |
| `Cargo.toml`, `Cargo.lock` | what the workspace resolves to |
| `apps/studio/src-tauri/**/*.rs` | the host crate itself |
| `apps/studio/src-tauri/Cargo.toml` | host dependencies/features |
| `apps/studio/src-tauri/tauri.conf.json` | `frontendDist`, dev URL, window config, CSP |
| `apps/studio/src/**` | the React/TS front end |
| `apps/studio/index.html`, `apps/studio/vite.config.ts`, `apps/studio/package.json` | the front-end build |
| `apps/studio/dist/**` | exactly what `tauri build` embeds as `frontendDist` |

Everything under a `target/` directory (and `node_modules/`) is **excluded**: cargo writes
generated `.rs` files under `target/debug/build/*/out` while it compiles, so counting them
as inputs would make every freshly built binary look stale.

The gate can only make a run stricter: it turns a green result red, never the other way.

### Explicit waiver for an installed/copied binary (`-ExePath`)

An installed binary is *legitimately* older than the checkout — it was built from some
earlier tree, and nothing in this repository can prove which one. So when `-ExePath` (or
`$env:STUDIO_EXE`) names a file **outside** this repo's build output (`target/`,
`apps/studio/src-tauri/target/`, `$env:CARGO_TARGET_DIR`), the gate is waived. The waiver is
printed in full every time, never silent:

```
   FRESHNESS GATE: WAIVED - explicitly, and only for this explicit binary
      -ExePath names a path outside this repo's build output tree:
        D:\WorldCreation\.tmp\packaging-install-test\studio-host.exe
      It is 2.0d older than the newest source input (crates\world-gen\src\naming.rs).
      That is legitimate for an installed/copied binary, which is not rebuilt from
      this checkout, but it means freshness versus the sources is UNVERIFIABLE here.
      CONSEQUENCE: a PASS proves that installed binary works; it does NOT prove the
      binary was built from the current tree. Omit -ExePath (or pass -Rebuild) to
      prove the tree.
```

Such a PASS ends with `freshness=waived-exepath` in the summary line and repeats the
limitation under `not proved:` in the summary block. A binary **inside** a build output
directory is a build product of this tree, so it is always gated strictly — being old there
means "it was not rebuilt", which is exactly what the gate must refuse.

### Fixing a stale binary

```powershell
pwsh -NoProfile -File tests/smoke/e2e-smoke.ps1 -Rebuild   # build, then smoke, prints build seconds
just test-e2e-rebuild                                       # the same thing through just
```

`-Rebuild` runs the measured-good command (`pnpm -C apps/studio exec tauri build --debug
--no-bundle`, or `-Build`, which is kept as an alias because CI calls it), reports how long
the build took, and then runs the normal smoke. It is opt-in: a plain run never builds
implicitly, so a stale artifact stays a loud exit 4 rather than silently costing minutes.
A plain `cargo build` is **not** a substitute (see the dev-binary evidence below).

**Concurrent edits.** The gate compares the binary against the tree *at the moment of the
run*, so a write that lands while the build is running still makes the run exit 4 even though
it did rebuild — measured here: exe linked at `19:52:19Z`, `crates/world-gen/src/layers/climate.rs`
written at `19:52:20Z` → `stale_by=1.6s`. The script prints an explicit `NOTE:` in that case.
Rebuild again on a quiet tree; the verdict is not a false negative, the binary really is
missing that newer content. Conversely, CI's desktop job cannot be left red by a restored
cargo cache: a no-op `tauri build` still relinks (`19:49:51Z → 19:51:36Z` in 11 s), so the
`-Build` step always refreshes the executable's mtime.

**Known limit:** the gate compares modification times, not content. A file that is copied,
checked out, or touched without changing its body has a new mtime and is reported as stale —
that is the intended false-red-safe direction. A binary rebuilt from identical content is
indistinguishable from an older one by mtime alone, which is why the gate only ever refuses,
never certifies content equality.

## What it does not prove

Do not cite this test as evidence for any of the following:

- **That an installed binary was built from the current tree.** With an explicit `-ExePath`
  outside the build tree the freshness gate is waived (see above), so a PASS there proves the
  installed binary runs, not which sources produced it.
- **Pixels, layout, styling or visual correctness.** Nothing inspects the rendered frame.
- **User interaction.** No clicks, keyboard input, focus, menus or drag/drop are exercised.
  (Richer interaction E2E — Playwright driving the real build — is the `apps/studio/e2e`
  layer described in `docs/02-directory-rules.md` and `docs/07-studio-ui-and-projection.md`;
  it does not exist yet and this script is not a substitute.)
- **The command's payload or business correctness.** It proves a startup command
  (`get_app_info`, `list_worlds` or `projection_query`) was invoked and returned ok,
  not that every field is right. Field-level contracts belong to the Rust
  and TS contract tests.
- **Installer/packaging behaviour** (NSIS, `downloadBootstrapper`, first-run WebView2
  acquisition, upgrade/uninstall paths). It runs the loose executable, not an installer.
- **Persistence, recovery, multi-monitor/DPI, accessibility, performance, long-run stability.**
- **Any non-Windows platform.** The host is a Windows desktop target today.

## Requirements

- Windows with an **interactive desktop session** (a window must be creatable — a service
  account without a desktop is the classic false-negative here) and the **WebView2 runtime**.
- The desktop artifact **already built and not stale**. The script never builds implicitly;
  pass `-Rebuild` (or `-Build`) if you want it to build the debug host first. A stale
  artifact is an exit-4 failure, not a PASS.
- pwsh 7+ (`pwsh.exe`), and `pnpm` + the Rust toolchain only when `-Rebuild`/`-Build` is used.

## Usage

```powershell
# Use the conventional artifact; fail if it is missing or stale
pwsh -NoProfile -File tests/smoke/e2e-smoke.ps1

# Rebuild the debug host (debug only; --no-bundle) first, then smoke it.
# This is what fixes exit 4 "stale-artifact". -Build is the older name, kept for CI.
pwsh -NoProfile -File tests/smoke/e2e-smoke.ps1 -Rebuild

# Point at a specific build (an env var avoids quoting issues in CI).
# A path outside the build tree is an installed binary: the gate is waived loudly.
$env:STUDIO_EXE = 'apps/studio/src-tauri/target/release/studio-host.exe'
pwsh -NoProfile -File tests/smoke/e2e-smoke.ps1

# Longer budget on a cold, slow machine
pwsh -NoProfile -File tests/smoke/e2e-smoke.ps1 -Rebuild -TimeoutSeconds 240 -CommandTimeoutSeconds 60
```

| Parameter | Default | Meaning |
|---|---|---|
| `-ExePath` | `$env:STUDIO_EXE`, else search | Host executable to launch. Outside the build tree it also waives the freshness gate (printed, never silent) |
| `-Rebuild` | off | Rebuild the debug host with the Tauri CLI, report the build seconds, then smoke it |
| `-Build` | off | Alias of `-Rebuild`, kept because CI's desktop job calls it |
| `-TimeoutSeconds` | 120 | Budget for the readiness line |
| `-CommandTimeoutSeconds` | 30 | Budget for the first `<command> ok correlation_id=` line after readiness |
| `-GracefulExitSeconds` | 20 | Budget for exiting after `WM_CLOSE` |
| `-ExpectedExitCode` | 0 | Required exit code after a clean close |
| `-ReadyText` | `studio: ready` | Literal readiness marker |
| `-CorrelationPattern` | `correlation_id=\S+` | Must match the captured output |
| `-LogDir` | `<repo>/.tmp/smoke` | Where captures are written |

Artifact search order (when `-ExePath`/`STUDIO_EXE` is unset):
`apps/studio/src-tauri/target/{debug,release}`, then `target/{debug,release}`, then
`$env:CARGO_TARGET_DIR/{debug,release}`. Build helpers (`build-script-*`) and the root
workspace's own dev tools (`boundary-check`, `contracts-gen`) are never selected, and in the
root `target/` directory only a `*studio*` binary is credible. If several candidates match
ambiguously, the script fails and asks for an explicit `-ExePath` rather than guessing.

## Exit codes and logs

| Exit | Meaning |
|---|---|
| 0 | PASS |
| 1 | Assertion failed (exited before ready, no correlation id, command failed, hang on close, bad exit code) |
| 2 | Host artifact missing/unusable/ambiguous (nothing was launched) |
| 3 | Readiness or command-round-trip timeout |
| 4 | Build failed **or the host executable is stale** (freshness gate refused to launch it; nothing was proved) |

Every run ends with exactly one summary line, `E2E SMOKE: PASS …` or `E2E SMOKE: FAIL …`, and
writes `.tmp/smoke/e2e-<utc>.stdout.log`, `…stderr.log` and `…log` (both streams merged).
On any failure the captured log tail is printed, so the CI log is usually enough to triage
without downloading the artifact. A PASS line ends with `freshness=ok` (or
`freshness=waived-exepath` for an explicitly waived installed binary), so the run's own
summary states what was and was not proved.

## Triaging a failure

| Symptom | Likely cause |
|---|---|
| exit 2, "no host executable" | Artifact not built (expected on a fresh clone); run with `-Build` or build with `pnpm -C apps/studio exec tauri build --debug --no-bundle` |
| exit 1, "exited (code 10) without printing" | No main window was created — no interactive desktop session, WebView2 missing/broken |
| exit 1, "exited (code 11)" | Host's own startup watchdog fired (`WORLDCREATION_STARTUP_TIMEOUT_MS`, default 20000): the window never became ready |
| exit 3 | Window opened but readiness/command line never appeared; check the log tail |
| exit 1, "no command round-trip" | Window is up but the UI never invoked any startup command, or IPC failed — check `apps/studio/src-tauri/src/lib.rs` command logging and the front end. **Measured case:** a host built with plain `cargo build` / `cargo test` is a *dev* binary — Tauri loads `build.devUrl` (`http://localhost:5173`) instead of the embedded `frontendDist`, so the webview renders `ERR_CONNECTION_REFUSED`, no front-end code runs and no command is ever logged. Rebuild with `-Build` (`tauri build --debug --no-bundle`) |
| exit 1, "did not exit within Ns of WM_CLOSE" | Hung event loop on shutdown |
| exit 4, `reason=stale-artifact` | The freshness gate refused: the executable is older than a watched source/embedded input (the reason line names it, e.g. `newest_input=apps/studio/src/main.tsx`). The tree changed after the binary was linked. Rebuild with `-Rebuild` (or `just test-e2e-rebuild`) — a plain `cargo build` is not enough. Do **not** silence it by moving the binary or dropping the check: that restores the false green. |

The host has its own watchdog, so a stuck startup self-diagnoses with code 11 before this
script's own timeout fires. CI sets `WORLDCREATION_STARTUP_TIMEOUT_MS` below the script
timeout for that reason.

### Measured evidence for the dev-binary row

Both runs used the same script and the same `studio-host.exe` path, and differed only in how
the executable was produced (Windows 11, pwsh 7.6.10, WebView2 157.0.4341.46):

- plain `cargo build` artifact (13,788,672 B): readiness printed after 1.53 s, then no
  `get_app_info` line within 30 s → the script failed with `reason=no-command-round-trip`.
  Inspecting the live window through UI Automation showed the webview had loaded
  `localhost` and rendered `ERR_CONNECTION_REFUSED`, which is what pinned the cause.
- `tauri build --debug --no-bundle` artifact (14,121,472 B): readiness after 1.11 s,
  `get_app_info` round-trip immediately, clean exit 0 → PASS.

Both bullets are from JOB-0001, when the app-info page was the landing page and
`get_app_info` was therefore the first command the UI issued. Since JOB-0004 the world page
is the default, so the first commands are `list_worlds` and `projection_query`; the gate was
widened to accept any of the three (README §"What this proves" item 4) precisely because
pinning `get_app_info` turned that landing-page move into a false `reason=no-command-round-trip`
regression. The dev-binary diagnosis above is unaffected — it is about the webview never
loading at all, which fails for every command name.

That is why the script insists on a `tauri build` artifact and why `-Build` drives the Tauri
CLI rather than `cargo build`.

### Measured evidence for the freshness gate

Same machine, same checkout, same `apps/studio/src-tauri/target/debug/studio-host.exe` path:

| Situation | Old script (no gate) | New script |
|---|---|---|
| Binary `2026-11-15 18:06:17Z`, newest input `crates/world-gen/src/content.rs` `19:46:12Z` (`dist/index.html` also newer at `18:46:21Z`) | **exit 0, `E2E SMOKE: PASS`** — false green | **exit 4**: `reason=stale-artifact stale_by=1.7h newest_input=crates/world-gen/src/content.rs`, names the file, launches nothing |
| `-Rebuild` | n/a | build **50.1 s** (`pnpm -C apps/studio exec tauri build --debug --no-bundle`, `Finished dev profile in 40.61s`), new exe `19:47:46Z` vs newest input `19:47:42Z` → `freshness: OK - the binary is 4.2s newer`, **exit 0, `E2E SMOKE: PASS … ready_in=1.13s … freshness=ok`** |
| Source bumped without rebuild (`apps/studio/src/main.tsx` → `19:48:39Z`, then restored to `17:46:48Z`) | would PASS on the stale binary | **exit 4**: `stale_by=53.5s newest_input=apps/studio/src/main.tsx` |
| Concurrent edit lands mid-run (`crates/world-domain/tests/envelope_contract.rs` written 4.3 s after the link) | would PASS | **exit 4**: `stale_by=4.3s newest_input=crates/world-domain/tests/envelope_contract.rs` — the gate is only green on a quiet tree, which is the honest answer |
| `-ExePath` to a copied binary outside the build tree, mtime forced 2 days old | PASS | **exit 0** with the printed `FRESHNESS GATE: WAIVED` block and `freshness=waived-exepath` |
| `-ExePath` pointing *into* the build tree while a source is newer | PASS | **exit 4** — the waiver does not apply to build output; it is gated like the default path |
| `tests/packaging/local-ci-equivalence.ps1 -Jobs desktop -SkipInstall` (the packaged/CI path: `-Build -ExePath '.tmp\target-k7-ci\debug\studio-host.exe'`) | n/a | `build finished in 45.4s`, `freshness: OK - the binary is 36.0s newer`, **`E2E SMOKE: PASS … freshness=ok`**, job `PASS jobs=desktop steps=3`, exit 0 |
| A no-op `-Rebuild`/`tauri build` with nothing changed | n/a | the Tauri build still relinks: exe mtime advanced `19:49:51Z → 19:51:36Z` in 11 s, so a rebuild is always enough to clear a stale verdict |
| `just test-e2e-rebuild` then `just test-e2e` on a quiet tree | n/a | rebuild **36 s** → `freshness: OK - the binary is 15.3s newer`, `E2E SMOKE: PASS … ready_in=0.89s`, exit 0; the plain `just test-e2e` immediately after: `PASS … ready_in=1.14s`, exit 0 |
| `just test-e2e` on a stale artifact | n/a | exit **4** end-to-end: `E2E SMOKE: FAIL exit=4 reason=stale-artifact …` and `error: recipe 'test-e2e' failed … with exit code 4` |
| `tests/packaging/verify-installer.ps1 -SkipBuild -SmokeInstalled` — the real installed path, NSIS installer built `18:36:03Z` (~1.5 h older than the tree) | PASS | silent per-user install → installed-exe smoke **exit 0** with `FRESHNESS GATE: WAIVED`, `freshness=waived-exepath`, and a summary that no longer claims freshness; uninstall clean, `PACKAGING: PASS`, exit 0 in 11 s |

Freshness comparisons use full timestamps, not the printed seconds: one run reported
`stale_by=0.3s` where binary and input both print as `20:01:01Z`. That is the gate being
right at sub-second resolution, not noise.

## Why this is the CI job that catches a fake E2E

`.github/workflows/ci.yml` job `desktop` runs on `windows-latest` and does exactly two
things: build the Tauri app and run this script against the produced executable. It cannot
be satisfied by a component test, a mocked IPC bridge, a screenshot, or a browser download —
it requires a real process to create a real window and complete a real command round-trip
through WebView2. If someone replaced this script with `pwsh -c 'exit 0'`, the job would go
green, so the assertion lives in the script and the script is what CI calls; conversely, if
the app regressed into "starts, prints ready, dies", the job goes red. A runner without a
desktop session fails this job loudly rather than silently skipping it — that is intentional.