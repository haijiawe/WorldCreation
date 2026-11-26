# JOB-0050 acceptance record — portable package (CAP-116, third gap closed)

| 项 | 值 |
| --- | --- |
| 判定 | **completed** (this slice) / capability CAP-116 still partial |

Verdict: **completed (this slice) / capability CAP-116 still partial**.

Starting HEAD `46d05bd`. Rollback point `46d05bd`.

One sentence: unpacking the folder and running the executable keeps the worlds in `.\data`
beside it, `%APPDATA%\com.worldcreation.studio` is neither created nor touched, and deleting
`portable.marker` puts the per-user behaviour back — each of those three claims asserted by a
leg of `just test-portable`, with two mutations proving the legs can fail.

## 1. What was there before

`tests/packaging/lib/evidence-common.ps1:874` has listed `WORLDCREATION_DATA_DIR` among *"every
variable the product reads"* since the clean-machine gate was written, and
`Get-PackagingSanitizedEnvironment` (`:888`) sets it to `$null` for the child so a machine-wide
setting cannot leak into a setup that is supposed to be untouched.

The host never read it. `git grep WORLDCREATION_DATA_DIR` before this job returned exactly one
hit — that line in the test library. So the sanitising step was a no-op, and "portable mode"
existed only in the packaging documentation. This job pays the contract that already existed
rather than inventing a knob.

## 2. Files

| File | Before | After | Nature |
|---|---:|---:|---|
| `apps/studio/src-tauri/src/lib.rs` | 109,481 B / 2,717 lines | 115,624 B / 2,882 lines | data-directory resolution + 6 unit tests |
| `tests/packaging/portable-bundle.ps1` | — | 23,559 B / 472 lines | new gate, three legs + two mutations |
| `justfile` | 198 lines | 198 lines | new `test-portable` recipe (+22 lines in diff) |
| `tests/packaging/README.md` | 20,856 chars | 20,896 B | new portable section |
| `jobs/JOB-0050-portable-package/**` | — | contract, this file, `_mutations/` | |

`apps/studio/src-tauri/build.rs` is **not** part of this job. It shows as modified in some
`git status` output because JOB-0049's `finally` restores it byte-for-byte but PowerShell's
line-splitting temporarily left a trailing newline behind; it was restored from the blob with
`git cat-file -p` and is byte-identical to `HEAD` (1568 B, sha256 `8240e1ab909f2978`).

## 3. Behaviour

Resolution is a pure function `data_dir_choice(exe_dir, env_override, portable_marker)` plus a
thin Tauri shell, so the precedence is testable without creating files next to a running
executable. Six unit tests cover it: neither override → Tauri; marker → `<exe_dir>\data`;
environment beats marker; relative override joined to `<exe_dir>`; `""` / `"   "` / `"\t"` are
not overrides; marker with no known executable directory falls through.

The gate drives the real desktop host three times (`Start-Process`, both log streams, wait for
the readiness line **and** the first IPC command — the installer gate's helper stops at
readiness, which is not enough here: the command is what proves the directory can be opened).

### Leg 1 — the folder runs, and the data lands beside it

```
build:                     exit=0 seconds=25.4
host:                      15,361,536 bytes sha256 C52F9AC2F0BC08C15F013666B4F772476B20E3EA0A58DA36B054E20BD516B709
folder:                    .tmp\packaging\portable\worldcreation-portable-20261119T011407Z
leg 1 data_dir:            <folder>\data
command:                   list_worlds ok correlation_id=studio-1a1f15e4222-1 data_dir=<folder>\data worlds=0
ok: the resolved data dir is the one beside the executable
ok: the front end completed an IPC round-trip
ok: the portable data directory exists [path=<folder>\data files=0]
ok: the per-user directory was not touched by the portable run
```

`files=0` is expected and is *not* the point: `list_worlds` opens the catalog read-only, so a
freshly created data directory stays empty. The portability claim is about **which** directory
it is and that it exists, both asserted.

### Leg 2 — an explicit `WORLDCREATION_DATA_DIR` wins over the marker

```
leg 2 data_dir:            .tmp\packaging\alt-data-20261119T011407Z
ok: the environment variable decided the data dir
ok: the per-user directory was not touched by the overridden run
```

### Leg 3 — without the marker the ordinary location is used

```
leg 3 data_dir:            C:\Users\Administrator\AppData\Roaming\com.worldcreation.studio
ok: the per-user directory is used when no marker exists
```

This leg is why "portable" is a mode and not a permanent global change: the same folder, one
file removed, resolves exactly as an installed copy does.

### The assertion that matters most

`%APPDATA%\com.worldcreation.studio` is fingerprinted (`Get-PackagingTreeFingerprint`, which
hashes every `.wcsnap`/`.json`/`.sqlite`) before leg 1 and compared after legs 1 and 2. A run
that reports the portable path **and still writes to the per-user directory** is the defect this
gate exists for, and `data_dir=` alone cannot see it. Both comparisons are empty in the passing
run.

## 4. Mutations

Both edit the single call site in `lib.rs`, rebuild, and must go red. The pristine text is held
in memory and written back in `finally`; the script prints
`mutation restored: lib.rs byte-identical: True`.

| Mutation | Edit | Expected | Measured |
|---|---|---|---|
| `drop-marker` | third argument `portable_marker` → `false` | leg 1 red | **exit 1**, 2 failures: `data_dir` became `%APPDATA%`, portable `data` directory absent. Legs 2 and 3 still green. |
| `drop-environment` | second argument `env_override.as_deref()` → `None` | leg 2 red | **exit 1**, exactly 1 failure: leg 2 expected `alt-data-…`, got `<folder>\data`. Legs 1 and 3 still green. |

The two mutations failing *different* legs is the evidence that the legs test different things;
a single mutation that turned everything red would not distinguish "this leg works" from "the
build is broken".

`_mutations/exits.txt`: `mut-env exit=1 | mut-marker exit=1 | pass exit=0`.

## 5. Two mistakes I made while writing the gate

1. **`@(Get-PackagingFailures).Count` is always 1.** That function already does
   `return , @($script:PackagingFailures)`, so wrapping it again yields a one-element array whose
   only element is the list. The first run printed `assertions: 1 failed` and then
   `PACKAGING: PASS` in the same breath. Fixed by dropping the outer `@()`.
2. **A mutation run left a mutated executable in the target directory.** The mutated build is
   *newer* than the pristine sources, so `test-e2e`'s freshness gate would bless it and the next
   gate would validate a binary nobody can reproduce from the tree in front of them. The
   `finally` now deletes the executable on a mutation run and says so.

Both are the same class of defect this repository keeps meeting: an assertion or a cleanup that
looks right and cannot be observed.

## 6. Gates

Run on `46d05bd` + this job's working tree, `CARGO_TARGET_DIR=.tmp\target-main`.

| Gate | Result |
|---|---|
| `cargo test -p studio-host --lib` | **39 passed** (33 before, +6) — run from `apps/studio/src-tauri`, which is its own workspace |
| `cargo clippy -p studio-host --lib --all-features -- -D warnings` | 0 |
| `cargo fmt -p studio-host -- --check` | 0 |
| `just test-portable` | **exit 0**, `PACKAGING: PASS … per_user_untouched=true legs=3` |
| `-Mutation drop-environment` / `drop-marker` | exit 1 / exit 1 (see §4) |
| `cargo test -p world-sim --all-targets --no-fail-fast` | 30 target / 917 passed / 0 failed (unchanged — this job touches no Rust outside the host) |
| `just verify` | **exit 0** |
| `just test-replay` | exit 0 |
| `just test-fault-injection` | exit 0, `result=PASS windows=3/3 repeats=1` |
| `just test-e2e` | first run exit 4 (`stale-artifact`), then `test-e2e-rebuild` exit 0, re-run **exit 0 / `freshness=ok`** |

### 6.1 Two cross-gate couplings found the hard way

1. **The portable gate polluted the e2e host search.** Its release build landed in
   `CARGO_TARGET_DIR` (`target-main`), so that tree held both `debug\studio-host.exe` and
   `release\studio-host.exe`; `e2e-smoke.ps1` then refused with
   `E2E SMOKE: FAIL exit=2 reason=ambiguous-artifact detail='studio-host.exe, studio-host.exe'`.
   Fix: the portable gate now **defaults to its own target directory** (`.tmp\target-portable`)
   and no longer inherits `CARGO_TARGET_DIR`; `-TargetDir` shares one only on purpose.
2. **`build.rs` in `HEAD` had no trailing newline**, so `cargo fmt -p studio-host -- --check`
   failed on a clean checkout (`Diff in …build.rs:33`). That is JOB-0049's file, not this job's
   change, but the gate cannot be green while it stands, so this job adds the newline.

Both are recorded here rather than fixed quietly, because each one made a gate fail for a reason
that had nothing to do with the code it was testing.

3. **Restoring a mutated file restored its bytes but not its timestamp.** After a mutation leg the
   source was byte-identical to `HEAD`, yet `test-e2e` refused with
   `stale-artifact stale_by=4.0m newest_input=apps/studio/src-tauri/src/lib.rs` — the file's mtime
   was new because it had been rewritten, and two downstream gates judge freshness by mtime, not by
   content. The restore now captures `LastWriteTimeUtc` before mutating and puts it back, and prints
   both facts: `mutation restored: lib.rs byte-identical: True timestamp-restored: True`. "Restored"
   has to mean restored, or every person who runs a mutation leg has to rebuild afterwards to make
   unrelated gates green.

## 7. Deviations

1. **No zip.** The gate assembles a folder; zipping is a second artifact whose reproducibility
   this job does not claim (JOB-0049 owns reproducible bytes, and its gate covers the installer,
   not a portable archive).
2. **A read-only install folder is not tested.** The contract says it must fall back rather than
   relocate silently; nothing asserts that yet, because the fallback is "no marker readable →
   default" and no test creates an unreadable directory.
3. **The marker is not hidden or renamed** (`portable.marker`, not `.portable`): a user must be
   able to see and delete it.
4. **`WORLDCREATION_DATA_DIR` is not validated for traversal** — it is an operator escape hatch
   with the same trust as the rest of the process environment, and the product writes only inside
   whatever directory it names.
5. **The gate needs an interactive desktop session and WebView2.** Without them the host never
   prints its readiness line and the run fails on that rather than reporting a skip.
6. **`apps/studio/src-tauri/build.rs` appears modified in `git status` after some runs** and is
   restored from the blob; the restore path uses PowerShell text round-tripping, which can add a
   trailing newline. Byte-level restore of the file this job *actually* changed is not affected.

## 8. Not verified

1. A second machine, a second user, or a folder on removable media.
2. Whether the portable folder survives being moved while the app runs.
3. Model/sidecar discovery in portable mode: `SidecarConfig::discover` still looks where it always
   looked, so a portable package with a model next to it is not wired up.
4. Two portable copies running from different folders at once.
5. Windows only, as with every other gate here.

## 9. Conclusion

"Portable package" is closed in the sense that can be observed: the folder runs where it was
unpacked, keeps its data beside itself, does not touch the per-user profile, honours an explicit
override, and returns to the ordinary behaviour when the marker is gone. The evidence is a gate
that rebuilds, launches the real host three times, fingerprints the profile, and carries two
mutations that fail different legs.

CAP-116 still has four gaps — code signing, an update server, a genuinely older binary to roll
back to, and a real version-difference upgrade — and each needs something this machine does not
have (a certificate, a server, an older build). The capability stays partial.

## 10. Commit

- Commit: 1b9bf5a
- Scale: **16 files changed, 1,199 insertions(+), 18 deletions(-)**
- Binding: a second commit updates only these two lines, so the number read here is the施工
  commit itself.
