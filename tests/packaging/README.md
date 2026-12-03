# Packaging checks

Four scripts. They answer different questions, and none of them answers "is CI green".

| script | question it answers |
|---|---|
| `verify-installer.ps1` | Does the Tauri CLI still produce a real NSIS installer for this commit, and does that installer actually install, launch and uninstall? |
| `upgrade-rollback.ps1` | Does installing a newer build over an existing one keep the user's worlds readable, and does a build that cannot read a snapshot say so instead of deleting it? |
| `clean-machine.ps1` | Can the installed app start on a machine with no profile, no `WORLDCREATION_*` variables and no model, and does a bad sidecar/model path produce a diagnosable error instead of a crash? |
| `local-ci-equivalence.ps1` | What do the commands in `.github/workflows/ci.yml` do when run on this Windows machine, step by step, with real exit codes? |

`verify-installer.ps1`, `upgrade-rollback.ps1` and `clean-machine.ps1` are gates. `local-ci-equivalence.ps1` is evidence gathering: this
repository has no git remote, so GitHub Actions has never executed the workflow, and a
local run cannot stand in for it (`Local CI equivalence` below says what is missing).

## Re-running the packaging gate

```pwsh
# full: build the release binary, bundle the NSIS installer, assert it is real
pwsh -NoProfile -File tests/packaging/verify-installer.ps1

# also install it per-user, smoke-test the installed exe, then uninstall
pwsh -NoProfile -File tests/packaging/verify-installer.ps1 -InstallCheck -SmokeInstalled

# verify an installer that is already on disk, without rebuilding
pwsh -NoProfile -File tests/packaging/verify-installer.ps1 -SkipBuild `
  -InstallerPath '.tmp/target-k7/release/bundle/nsis/WorldCreation Studio_0.1.0_x64-setup.exe'
```

Set `$env:CARGO_TARGET_DIR` (or pass `-TargetDir`) to keep this build out of the default
`apps/studio/src-tauri/target` and out of another agent's build directory. The script
defaults to `$env:CARGO_TARGET_DIR` when it is set, otherwise `<repo>\.tmp\target-k7`.

The build goes through `pnpm --dir apps/studio exec tauri build --bundles nsis`, never
`cargo build`. A plain `cargo build` produces a dev binary that loads `devUrl` and shows
`ERR_CONNECTION_REFUSED`; only the Tauri CLI path embeds `frontendDist`.

First run on a machine needs network access to GitHub releases: the Tauri bundler
downloads NSIS 3.13 and `nsis_tauri_utils.dll` and caches them under
`%LOCALAPPDATA%\tauri`. Later runs reuse the cache. `bundle.windows.webviewInstallMode`
is `downloadBootstrapper`, so the WebView2 bootstrapper is fetched at install time, not at
build time.

### Exit codes

Same convention as `tests/smoke/e2e-smoke.ps1`:

| code | meaning |
|---|---|
| 0 | pass |
| 1 | assertion failed (artifact exists but is not what it claims, install/uninstall mismatch, exit code unreadable) |
| 2 | missing artifact or precondition (no `node_modules`, no bundle directory, no `*-setup.exe`, icon listed in config but absent) |
| 3 | timeout (build exceeded `-TimeoutSeconds`) |
| 4 | build failed (the Tauri CLI exited non-zero) |

The script prints exactly one final line, `PACKAGING: PASS ...` or
`PACKAGING: FAIL exit=<code> reason=<...> ...`, so a caller can gate on the exit code and
a human can read the reason without opening a log.

### What it asserts

Static (always): the artifact exists, is at least 1 MiB, is a PE image (`MZ`, and `PE\0\0`
at `e_lfanew`), contains the NSIS stub marker `NullsoftInst`, and carries a version
resource whose `ProductName` and `FileVersion` match `productName` and `version` in
`apps/studio/src-tauri/tauri.conf.json`.

Install check (`-InstallCheck`): silent per-user install with `/S` into `.tmp`, then the
expected host executable and `uninstall.exe` exist, the `HKCU` uninstall key reports the
configured `DisplayVersion`, the installed executable passes `tests/smoke/e2e-smoke.ps1`,
and a silent uninstall removes the install directory and the uninstall key. The install is
per-user and confined to `.tmp`; it does not touch a system-wide location.

### What it does not prove

- Pixels, layout, or user interaction — see `tests/smoke/README.md`.
- That the installer works on a machine without the WebView2 runtime. The configured
  `downloadBootstrapper` mode resolves that at install time and was not exercised here.
- Code signing. The installer is unsigned; there is no certificate in this repository.
- That the GitHub Actions workflow passes. See below.

Logs land in `<repo>\.tmp\packaging\logs\`; the child build's stdout/stderr are kept as
`tauri-build-nsis.log` and `tauri-build-nsis.err.log`.

## Upgrade and rollback

```pwsh
pwsh -NoProfile -File tests/packaging/upgrade-rollback.ps1

# prove the gate is not a rubber stamp: delete the world after the upgrade step and
# watch the same run go red (JOB-0013 §8 mutation 4)
pwsh -NoProfile -File tests/packaging/upgrade-rollback.ps1 -Mutation upgrade-deletes-world
```

It builds two installers of the same sources, `0.1.0` and `0.1.1`, and drives the real
installer, the real installed executable and a real world:

1. install `0.1.0` per-user into `.tmp`, launch the installed host, wait for
   `studio: ready`;
2. create a world with `worldctl new` (`--archetype realistic_earth`) directly inside the
   app's own data directory, `<data_dir>\worlds\<32-hex id>`, which is where the app's
   catalog looks;
3. install `0.1.1` **over** the existing installation, then assert the world directory,
   `world.sqlite` and every snapshot still exist and are byte-identical (file inventory and
   sha256 before/after), and that the catalog still lists the world (`list-worlds`) and can
   decode its latest snapshot (`export-world`);
4. rewrite each snapshot header's `schema_version` to `999` and assert a build whose
   `SUPPORTED_SCHEMA_VERSIONS` is `[4]` refuses that save with the frozen wire code
   `SNAPSHOT_VERSION_UNSUPPORTED`
   (`snapshot schema version 999 is not supported by this build (supported: [4])`),
   refuses it through a second, independent code path (`worldctl info` exits `1` with
   `snapshot schema 999 is not supported (supported: up to 4)` — `world-store`'s own
   wording; the gate asserts the exit code, the version number and a refusal, not the
   prose), keeps starting the GUI without a fatal diagnostic, and leaves every user byte
   on disk untouched; then restore the header and assert export works again.

The `0.1.1` build is a **declared** version change: `tauri build --config '{"version":"0.1.1"}'`
changes the version resource and the install path/registry name only. The binaries are
compiled from the same sources, so this proves the installer/upgrade path and the
data-directory handling, not a real source-level migration.

The rollback leg is an explicit **simulation**: this repository has no older binary whose
`SUPPORTED_SCHEMA_VERSIONS` is narrower than the current one, so "an older program meets a
newer save" is recreated by making the save newer than the program
(`schema_version = 999`, a little-endian `u32` at byte offset 11 of the 55-byte `WCSNAP`
header). The gate prints `SIMULATED:` above that step and the final summary line carries
`rollback_simulated=yes`. What it does *not* prove: that a genuinely older binary exists,
builds, and behaves this way — only that the current binary rejects an unsupported version
with the frozen code and deletes nothing.

## Clean machine

```pwsh
pwsh -NoProfile -File tests/packaging/clean-machine.ps1

# also block the default data directory and check the diagnostic
pwsh -NoProfile -File tests/packaging/clean-machine.ps1 -ProbeUnresolvedDataDir
```

A second computer is not available (`§ 10`), so the *state* of a clean machine is
recreated instead of the machine:

- the profile directory (`%APPDATA%\com.worldcreation.studio`) is moved aside, so the app
  has to create it;
- all six `WORLDCREATION_*` variables are stripped from the child's environment
  (`LLAMA_SERVER`, `MODEL_GGUF`, `LOG_LEVEL`, `STARTUP_TIMEOUT_MS`, `DATA_DIR`,
  `AI_ENABLED`); whatever the machine had set is printed and counted, because a gate that
  only runs with a clean environment proves nothing;
- the installer runs silently into an empty directory.

Then the installed executable is started twice:

1. **empty environment, no data directory** — it must print `studio: ready` with
   `data_dir=` equal to the documented default, create that directory, and print no
   `studio: fatal`. `data_dir=<unresolved>` or an empty value fails the gate: silently
   continuing with a broken path is exactly what this leg exists to catch.
2. **poisoned sidecar/model path** — `WORLDCREATION_LLAMA_SERVER` and
   `WORLDCREATION_MODEL_GGUF` point at files that do not exist. The app must still start
   (no crash). Two independent readings are then asserted against the real crates:
   - the repository's own `model-client` code reports the typed `SidecarError::NotFound`,
     and the message names both missing paths
     (`no llama-server could be found; looked at ["…\\llama-server.exe", "…\\model-that-does-not-exist.gguf"]`);
   - `app-api` AI status is `disabled` on a fresh workspace (the runtime ships switched off)
     and becomes `no_model` once switched on — never `ready`.

   Honest limitation: the host does not spawn the sidecar itself yet. Nothing outside
   `crates/model-client` calls `SidecarConfig::discover` / `SidecarHandle::spawn`, so on
   this build a poisoned path cannot surface as a GUI error dialog; it surfaces as
   "AI runtime off / no model" plus the typed error above, produced by the same production
   code a future wiring would call. The gate asserts what the code actually guarantees —
   a diagnosable refusal, not a crash and not a silent "ready".

The second leg is asserted against the real crates through
`tests/packaging/harness`, a small release-built binary that links `crates/app-api`,
`crates/model-client` and `crates/world-store` and prints one JSON line per question
(`list-worlds`, `export-world`, `snapshot-info`, `ai-probe`, `sidecar-probe`). It is not a
workspace member: it carries its own `[workspace]` table, because the root `Cargo.toml` and
`docs/dependency-rules.json` are frozen and `tools/dev/boundary-check` rejects members that
the rules file does not describe.

## The `mainBinaryName` decision

`tauri.conf.json` has no `mainBinaryName` key, so the bundled executable keeps the Cargo
binary name, `studio-host.exe`, while every user-visible name is `WorldCreation Studio`
(`productName`, the installer file name, the shortcut, the HKCU uninstall key, the window
title).

**Decision: keep `studio-host.exe`; do not rename.** Reasons:

- No contract, job or doc names the installed executable. The name is an implementation
  detail; the user-visible identity is already carried by every surface a user sees.
- Renaming is not a config-only change: `tests/smoke/e2e-smoke.ps1` asserts the executable
  name, and the JOB-0001A packaging notes describe it. Those files are outside this
  slice's writable scope, so a rename here would leave the repository's own gates
  inconsistent — a real regression for zero CAP-116 benefit.
- The upgrade/rollback path proves the installer replaces the previous executable in
  place, so the name has no effect on upgrade behaviour.

If the product later wants the executable to be named after the product, the change is
`mainBinaryName` in `apps/studio/src-tauri/tauri.conf.json` **plus** the executable-name
assertions in `tests/smoke/e2e-smoke.ps1` in the same change; it must not be done in one
place only.

## Version skew

`version-skew.ps1` (run as `just test-version-skew`) replaces the **simulated** rollback leg with a
real one. `upgrade-rollback.ps1` still proves the install/upgrade/uninstall mechanics; what it could
never prove is the sentence at its centre:

```
SIMULATED: no older binary exists in this repository, so "an older program meets a newer save"
is recreated by making the save newer than the program (schema_version = 999 ...).
```

Rewriting a header byte shows that today's build rejects an unknown version. It says nothing about
an older build. But the pre-rewrite object database contains one: `9db8060` shipped
`SUPPORTED_SCHEMA_VERSIONS = &[1]`, and everything from `e78b3e4` onward supports `&[5]`.

So the gate builds that commit's own `world-store` in a disposable `git worktree` and asks it two
questions:

| leg | question | expected |
|---|---|---|
| 1 | what does the old build do with a schema-5 snapshot the current build wrote? | refused, naming both versions |
| 2 | can the *same* old build write and read back its own snapshot? | accepted |
| 3 | did it write the schema version it claims? | yes |

Leg 2 is the control and it is not decoration: without it, "refused" is equally consistent with a
build that cannot read anything at all.

Measured:

```
probe_supported_schema_versions=[1]        header_schema_version=5
read=refused
error=snapshot version unsupported: field schema_version = 5, supported [1]

write=ok schema_version=1 bytes=26         readback=ok payload_len=26
```

`tests/packaging/old-probe/` is the probe source. It is copied into the worktree and built there
against that commit's `world-store`; it carries its own `[workspace]` table so it never becomes a
member of a historical workspace.

`-Mutation same-commit` builds `HEAD` as the "old" side: both sides then support `[5]`, the skew
disappears, and the gate must exit 1. It does — five assertions red, all version-related, with the
control still green.

That mutation earned its keep on the first run: the control leg also failed, because the probe
hard-coded `schema_version = 1` when writing. A control that only passes on one commit is not a
control. The probe now derives the version from `SUPPORTED_SCHEMA_VERSIONS[0]` of the build under
test.

### What it still does not prove

- **A real previous release.** `9db8060` is the oldest build in the pre-rewrite history, not the build a user
  actually has installed. No releases exist here.
- **The old installer upgrading.** The old side is a plain `cargo build`; installer mechanics stay
  with `verify-installer.ps1` and `upgrade-rollback.ps1`.
- **A migration.** `SUPPORTED_SCHEMA_VERSIONS` is a closed set, so a new build refuses an old world
  too. That is the contract, and the gate asserts the direction it claims rather than pretending a
  migrator exists.

## What the packaging gates cannot prove

Beyond the limitations listed under `verify-installer.ps1` above:

- **A clean machine.** `clean-machine.ps1` recreates the *state* of a fresh profile on this
  machine. This machine has the WebView2 runtime and a warm NSIS cache; a machine without
  WebView2 would take the `downloadBootstrapper` path, which is not exercised.
- **A real version upgrade.** The `0.1.1` installer is built from the same sources with a
  different declared version; no source-level migration, and no schema migration, was
  written or run.
- **A real older binary.** The rollback leg is the simulation described above.
- **Code signing.** The installers are unsigned; no certificate exists in this repository.
- **An update server.** There is none; upgrades are user-driven installer runs.
- **Cross-machine or cross-user behaviour.** Everything runs as the current interactive
  user, per-user install, `HKCU` only.
- **GitHub Actions.** See `Local CI equivalence` below.

Both new gates end with a single line, `PACKAGING: PASS ...`, `PACKAGING: FAIL exit=<code> ...`
or `PACKAGING: SKIPPED ...`, and use one exit-code convention:

| code | meaning |
|---|---|
| 0 | pass — every assertion held |
| 1 | assertion failed |
| 2 | unusable invocation (e.g. `-SkipBuild` with no installer on disk, an install path containing a space) |
| 3 | this machine cannot answer the question; the reason is printed as `SKIPPED: <reason>` and the summary line reads `PACKAGING: SKIPPED exit=3 <reason>` |

Exit code `3` is **not** a pass. A missing NSIS download, a missing WebView2 runtime, or a
workspace that does not compile produces `SKIPPED`, never silent success.

## Reproducible release artifacts

`reproducible-build.ps1` (run as `just test-reproducible`) answers a question none of the gates
above answer: *is the release artifact a function of the sources alone?*

Before JOB-0049 the answer was no, and the size of the answer was **20 bytes**. Two builds of an
identical tree produced a `studio-host.exe` of identical size that differed in exactly five
places:

| offset | bytes | what it is |
|---|---|---|
| `0x100` | 4 | COFF `TimeDateStamp` — `link.exe` writes the current clock |
| `.rdata+0x185804/20/3c` | 4 each | three `IMAGE_DEBUG_DIRECTORY` entries (Type 2 `CODEVIEW`, 12 `MISC`, 13 `ILTCG`) copying the same stamp |
| `.rdata+0x185e50` | 16 | the CodeView `RSDS` PDB GUID, which is a content hash *of the stamp* |

So it is not "the build scatters timestamps": **one timestamp lands in one GUID**, and everything
else is derived from it. `apps/studio/src-tauri/build.rs` now emits `/Brepro` for MSVC targets,
which makes `link.exe` write a deterministic stamp; two relinks become byte-identical.

The installer needed a second fix, because `installer.nsi` uses `SetCompressor /SOLID "lzma"`:
the whole archive is one compressed stream, the file-attribute table (which carries the embedded
executable's mtime) sits near its front, and a change there recompresses everything after it. That
is how 20 bytes of executable became 1,151 bytes of installer — and why older evidence in this
repository recorded three different sizes (3,888,165 / 3,888,490 / 3,888,692 B) for three builds
of one commit. The gate therefore normalises the executable's `LastWriteTimeUtc` to epoch
`1700000000` before calling `makensis`.

`SOURCE_DATE_EPOCH` does **not** help: NSIS 3.13 ignores it (measured — two runs under the same
epoch still differ). The mtime has to be set on the file.

Three legs, each of which can fail on its own:

1. **binary** — build twice, deleting the executable first, and require the log to show
   `Compiling studio-host` *and* ``Finished `release` profile``. Comparing a cached artifact would
   prove nothing, so a build that did not relink exits `2` rather than passing.
2. **installer** — `makensis` twice over the normalised executable; the two installers must be
   byte-identical. A second assertion requires the artifact to be a real installer (`MZ`, at least
   1 MiB, the `NullsoftInst` marker), otherwise "two empty files are equal" would pass.
3. **mechanism control** — rebundle the *same bytes* with a one-hour-later mtime and require a
   **different** installer. Without this leg leg 2 could be vacuous (say, if a future NSIS release
   stopped embedding mtimes) and nobody would notice.

The mutation leg is `-Mutation no-brepro`: it deletes the `cargo:rustc-link-arg=/Brepro` line,
rebuilds twice, and must go red. It does — on leg 1 only, since legs 2 and 3 do not depend on the
flag. `build.rs` is restored in `finally` and the script prints `mutation restored: build.rs
byte-identical: True`; check that line before trusting a red run.

Measured result (2026-11-19):

```
host:      15,361,536 B  sha256 07F7816D062DB52A39F636F11F933962A9BD35837B8007432571E085A7AA122E
installer: 4,291,417 B   sha256 41667864B7DEB18BD95067E893283A2ADB9765FEC5A6B5CC9C84DC4EAD6BFAE4
```

### It dirties `test-e2e` freshness

Every leg calls `tauri build`, whose `beforeBuildCommand` is `pnpm build`, which rewrites
`apps/studio/dist/**`. Those files are inputs to `test-e2e`'s freshness gate, so **after a
reproducible run `just test-e2e` reports `stale-artifact` (exit 4)** and needs
`just test-e2e-rebuild`. Measured: `stale_by=56.5m newest_input=apps/studio/dist/index.html`.
That is two gates sharing one frontend output directory, not a defect — but it surprises people,
so it is written down here.

### `-Mutation` is not a `just` argument

`just test-reproducible -Mutation no-brepro` fails with ``error: justfile does not contain recipe
`-Mutation` ``: `just` treats a leading-dash token as a recipe name. Call the script directly:

```
pwsh -NoProfile -File tests/packaging/reproducible-build.ps1 -Mutation no-brepro
```

### What this does not make reproducible

`tauri build`'s own output in `target/release/nsis/*/` is **still not byte-reproducible**, and the
gate says so rather than hiding it. The bundler links a fresh executable, hands it to `makensis`
with an mtime of "now", and offers no hook in between. The reproducible artifact is the one the
gate produces, i.e. `-Emit <path>`; that path is the release path. A pipeline that ships whatever
the bundler happens to leave behind has not used this gate.

Also unchanged: no code signing, no update server. The portable bundle is a separate gate —
see the next section. See `docs/06` CAP-116.

## Portable package

`portable-bundle.ps1` (run as `just test-portable`) answers a question the installer gates cannot:
*does the product keep its worlds where it was unpacked?*

That question was open for a reason worth recording. `lib/evidence-common.ps1` has listed
`WORLDCREATION_DATA_DIR` among "every variable the product reads" since the clean-machine gate was
written, and that gate nulls the variable for its child so a machine-wide setting cannot leak into
a setup that is supposed to be untouched. The host never read it, so the nulling was a no-op and
portable mode did not exist. `git grep WORLDCREATION_DATA_DIR` returned one hit: the test library
itself. JOB-0050 implemented the variable the contract already described.

The precedence is three steps, in `apps/studio/src-tauri/src/lib.rs`:

| step | source | data directory |
|---|---|---|
| 1 | `WORLDCREATION_DATA_DIR` set to a non-blank value | that path; a relative value is joined to the executable's directory |
| 2 | a file named `portable.marker` beside the executable | `<exe_dir>\data` |
| 3 | neither | Tauri's per-user `app_data_dir()` |

A **marker file**, not "whichever directory is writable": when the install directory is read-only
the right behaviour is to fall back and say so, not to silently relocate a user's worlds.

Three legs, each of which can fail on its own:

1. **portable** — the folder runs, `data_dir` lands inside it, and the front end completes a real
   IPC round-trip (`list_worlds ok`). Reporting a path is not the same as being able to open it,
   so the round-trip is the assertion, not the log line.
2. **environment** — the same folder with `WORLDCREATION_DATA_DIR` set reports *that* directory,
   which proves the marker is not overriding an explicit choice.
3. **no marker** — the same folder with the marker deleted resolves to the per-user directory,
   which is what keeps portable mode a mode rather than a permanent change.

`%APPDATA%\com.worldcreation.studio` is fingerprinted (`Get-PackagingTreeFingerprint`) before leg 1
and compared after legs 1 and 2. That comparison is the point of the gate: a portable run that
reports the portable path **and writes to the profile anyway** is the defect, and the log line
alone cannot see it.

Mutating the product, not the script: `-Mutation drop-marker` rewrites the `portable_marker`
argument to `false` and must fail leg 1; `-Mutation drop-environment` rewrites the override
argument to `None` and must fail leg 2 only. A single mutation that reddened everything would not
distinguish "this leg works" from "the build is broken". The source is restored in `finally` and
the run prints `mutation restored: lib.rs byte-identical: True`. A mutation run also deletes the
executable it built, because a mutated binary is newer than the pristine sources and the e2e
freshness gate would otherwise bless it.

Measured result (2026-11-19):

```
leg 1 data_dir:  <folder>\data          list_worlds ok ... worlds=0   per-user untouched
leg 2 data_dir:  .tmp\packaging\alt-data-<stamp>
leg 3 data_dir:  C:\Users\<user>\AppData\Roaming\com.worldcreation.studio
PACKAGING: PASS ... per_user_untouched=true legs=3
```

`files=0` on the portable data directory is expected: `list_worlds` opens the catalog read-only,
so a fresh directory stays empty. The claim is about which directory it is, and that it exists.

### What it does not do

- **No zip.** The gate assembles a folder. Zipping it would be a second artifact whose
  reproducibility nobody has asserted (JOB-0049 covers the installer, not an archive).
- **No sidecar/model relocation.** `SidecarConfig::discover` still looks where it always looked, so
  a model dropped next to a portable package is not found.
- **A read-only install folder is not exercised.** The fallback is "no marker readable → default",
  and no leg creates an unreadable directory.
- **Needs an interactive desktop session and WebView2.** Without them the host never prints its
  readiness line and the run fails on that rather than reporting a skip.

## Local CI equivalence

```pwsh
pwsh -NoProfile -File tests/packaging/local-ci-equivalence.ps1
pwsh -NoProfile -File tests/packaging/local-ci-equivalence.ps1 -Jobs rust,node   # subset
pwsh -NoProfile -File tests/packaging/local-ci-equivalence.ps1 -SkipInstall      # record install as skipped
```

It runs the same commands the workflow runs, one step per job, and writes a markdown table
(`<repo>\.tmp\packaging\local-ci-equivalence.md`) with the real exit code and duration of
every step. Exit codes: `0` all executed steps passed, `1` a step failed, `2` a
precondition is missing (a repo file or a tool such as `just` that CI installs as a step),
`3` a step exceeded its budget. It prints `LOCAL CI EQUIVALENCE: PASS|FAIL`.

Cargo steps compile into `.tmp\target-k7-ci` by default (`-CargoTargetDir` to change) so
this run does not contend with the packaging build or another agent's target directory.

### This is not "CI green"

The repository has no remote, so `.github/workflows/ci.yml` has never run on GitHub. What
the local run cannot establish:

- **The ubuntu-latest jobs** (`rust`, `node`, `contracts`, `boundaries`). The commands are
  portable, but nothing here proves the Linux toolchain, filesystem case sensitivity, path
  handling, or runner behaviour. They ran here on Windows.
- **A clean-cache install.** `pnpm install --frozen-lockfile` runs against an existing
  `node_modules` and a warm pnpm store, not a fresh runner.
- **The pinned third-party actions** (`actions/checkout`, `dtolnay/rust-toolchain`,
  `Swatinem/rust-cache`, `pnpm/action-setup`, `actions/setup-node`,
  `extractions/setup-just`, `actions/upload-artifact`). None of them execute locally, so
  their versions and behaviour are unverified.
- **Runner images, job timeouts, concurrency cancellation, artifact upload.**
- **The desktop job's actual runner environment.** `tests/smoke/e2e-smoke.ps1` is the same
  script the workflow runs, but it needs an interactive Windows session; a headless
  session fails here for the same reason it would fail on a runner, and that failure is a
  real result rather than a packaging defect.
- **Exact parity for the desktop smoke step.** The workflow runs
  `e2e-smoke.ps1 -Build -TimeoutSeconds 300` and lets the script discover the executable it
  just built. Run literally here, that step exits `2` (`reason=ambiguous-artifact`): this
  script isolates its build into `-CargoTargetDir`, and a stale build in the default
  `apps/studio/src-tauri/target/debug` exists on this machine, so there are two candidates.
  A clean CI runner has exactly one. The step therefore runs the same build and the same
  assertions with the produced exe named explicitly
  (`-Build -ExePath <CargoTargetDir>\debug\studio-host.exe`); nothing is relaxed, `-Build`
  still builds and `-ExePath` still has to exist.

Record local results as local results. Only a push to a real remote with a real runner
proves the workflow.
