# Save-path fault injection (`tests/fault-injection`)

This suite proves one concrete property of the WorldCreation save path:

> **Killing the writer process at any of the three save windows leaves the save index
> readable, and every generation the index still points at reads back with a snapshot
> whose bytes hash to the `payload_hash` the index recorded.**

It is not a mock and it is not `Result` injection. A real `fault-harness` process is
started, it writes real snapshots through the real `world_store::SqliteSaveSink`, the
test script watches the harness' stdout and kills the process with
`Stop-Process -Id <pid> -Force`, and then a **second, separate process** opens the same
directory and asserts the invariant. If the first process had corrupted the index, the
second process is the thing that would notice.

Acceptance it backs: `jobs/JOB-0004-simulation-slice/contract.md` §S1 (crash recovery)
and the fault-injection matrix in `docs/04-contracts-and-verification.md` §8.

---

## 1. The three windows

The save path is deliberately two-step (`crates/world-store/src/snapshot.rs`):

1. `write_snapshot` — encode `WCSNAP` header + payload, write it to a **temp file in the
   same directory** (`.<name>.wcsnap.tmp-<pid>-<counter>`), `sync_all`, re-read and
   verify the temp file, then `rename` it onto the content-addressed final path
   (`<world_id>/<blake3(payload)>.wcsnap`). The index is not touched.
2. `commit_pointer` — one SQLite transaction that assigns `generation = max+1` and
   inserts the row pointing at that snapshot. Retention keeps the newest three rows.

So there are exactly three interesting death points:

| Window | `-KillAt` marker | Where the kill lands | State on disk at death |
| --- | --- | --- | --- |
| 1 | `phase=write-start` (killed once the snapshot temp file appears) | inside `write_snapshot`, after the temp file exists and before the rename | temp file `.<hash>.wcsnap.tmp-<pid>-<n>`; final snapshot path for generation *G* may be absent; index still at *G-1* |
| 2 | `phase=write-done` | after `write_snapshot` returned (bytes durable at the content-addressed path) and before `commit_pointer` | final snapshot for *G* on disk but **unindexed**; index still at *G-1* |
| 3 | `phase=save-done` | after `commit_pointer` returned | index row for *G* committed; snapshots for *G* and *G-1* both on disk |

### Invariant asserted in every window

`fault-harness --verify` (a fresh process) opens `world.db` + `snapshots/` and checks:

* `index-open`, `index-readable`, `index-nonempty` — the SQLite index still opens and
  returns rows (no torn transaction, no lock wedged, no schema damage);
* `latest-present`, `latest-generation` — `latest_save()` returns the expected generation;
* `latest-payload-hash`, `latest-payload-length`, `latest-expected-hash`,
  `latest-index-hash` — `read_snapshot()` returns bytes whose **independent blake3
  re-computation** equals the `payload_hash` recorded in the index (the verifier
  re-hashes with `blake3` itself, it does not trust the store);
* `latest-decodes`, `latest-state-hash`, `latest-decoded-hash` — a brand-new
  `WorldSession::open()` decodes that payload back into a `WorldState` whose
  `world_sim::projection::state_hash` equals the payload hash, i.e. the bytes in the
  snapshot are the world the writer saved;
* `previous-present`, `previous-generation`, `previous-payload-hash`,
  `previous-expected-hash`, `previous-loadable`, `previous-load-matches` —
  `previous_save()` still resolves and `session.load_previous()` adopts a generation
  that matches the expected hash;
* window 1 additionally: `forbidden-generation-absent` and `temp-file-leftover`
  (the orphaned temp file is still there, and generation *G* never reached the index);
* window 2 additionally: `forbidden-generation-absent`, `orphan-bytes-on-disk`,
  `orphan-not-indexed` (the *G* snapshot exists on disk, is not referenced by any row).

Windows 1 and 2 therefore show the old generation is still **authoritative**: the index
still says *G-1*, and *G-1*'s payload hash matches. Window 3 shows the new generation is
authoritative **and** the previous one is still readable.

### Why each window is real, not simulated

* The kill is `Stop-Process -Force` (TerminateProcess) on a live PID — no unwinding, no
  destructors, no `Drop`, no flush-on-exit.
* The windows are not "sleep until a flag is set": the harness emits one
  flush-and-newline-terminated line per phase, and the script kills on the *observed
  marker* (window 1: on the observed temp file). Nothing in the harness is
  `#[cfg(test)]`-switched; the binary always goes through the real sink.
* The verifier runs in a different process, after the writer is dead, with no shared
  memory and no inherited state: it re-reads the SQLite file and the snapshot files from
  disk.

---

## 2. Files

```
tests/fault-injection/
  harness/Cargo.toml        # fault-harness bin; deps: world-sim, world-store, world-domain, blake3
  harness/src/main.rs       # writer mode + --verify mode + unit tests
  kill-at-window.ps1        # start the writer, kill it at one chosen window, verify
  run-all.ps1               # all three windows, fresh dirs, per-window PASS/FAIL summary
  README.md                 # this file
```

The crate is a workspace member and `docs/dependency-rules.json` (`fault-harness` module)
allows exactly `world-sim`, `world-store`, `world-domain` and forbids `tauri`, `tokio`,
`reqwest`, `react`. The harness never imports `world-gen`; it builds its starting
`WorldState` directly (`WorldState::default()` with a fixed `world_seed` and a
deterministic `W`-filler `name`) and uses `world_sim::default_registry()` for the six
systems.

All test data lives under `.tmp/fault-injection/` (git-ignored). Nothing is written into
the repository source tree.

---

## 3. Running it

```powershell
# from D:\WorldCreation
$env:CARGO_TARGET_DIR = 'D:\WorldCreation\.tmp\target-main'

# all three windows
pwsh -NoProfile -File tests\fault-injection\run-all.ps1

# flakiness check: three full repetitions (nine window runs)
pwsh -NoProfile -File tests\fault-injection\run-all.ps1 -Repeat 3

# one window, by hand
pwsh -NoProfile -File tests\fault-injection\kill-at-window.ps1 `
    -KillAt write-start -KillGeneration 3 -PayloadKib 16384 `
    -WorldDir .tmp\fault-injection\w1
```

`run-all.ps1` exit codes: `0` every window passed, `1` at least one window failed,
`2` build/setup failure. Each window's full log is kept at
`.tmp/fault-injection/logs/<window>.log`.

`kill-at-window.ps1` exit codes: `0` the invariant held for that window, `1` it did not
(or the window was not actually hit), `2` harness binary / setup problem.

### Parameters of `kill-at-window.ps1`

| Parameter | Meaning |
| --- | --- |
| `-KillAt write-start\|write-done\|save-done` | which window to hit (mandatory) |
| `-KillGeneration N` | the save whose death is produced; `N-1` must already be committed (default 3) |
| `-WorldDir DIR` | world directory; cleaned first unless `-NoClean` (relative paths resolve against the repo root) |
| `-HarnessExe PATH` | defaults to `$env:CARGO_TARGET_DIR\debug\fault-harness.exe`, then `.tmp\target-main`, then `target` |
| `-Iterations N` | saves the writer attempts (default 6) |
| `-PayloadKib K` | deterministic filler size; this is what makes the write window wide enough to hit |
| `-OrphanWindowMs MS` | required for `write-done`: the harness pauses *after* the bytes are durable and *before* `commit_pointer` |
| `-AfterCommitMs MS` | required for `save-done`: the harness pauses after emitting `phase=save-done` |
| `-MarkerTimeoutSec S` | how long to wait for the target marker before giving up |
| `-VerifyWorldDirOverride DIR` | verify a *different* directory (negative control) |
| `-Quiet` / `-NoClean` | reduce child output / keep the world directory |

### Harness command line

```text
fault-harness --world-dir <DIR> [--iterations N] [--payload-kib K]
              [--orphan-window-ms MS] [--after-commit-ms MS] [--world-id HEX]
fault-harness --verify --world-dir <DIR> [--world-id HEX]
              [--expect-latest GEN] [--expect-latest-hash HEX]
              [--expect-previous GEN] [--expect-previous-hash HEX]
              [--forbid-generation GEN] [--expect-orphan-hash HEX] [--expect-temp-file]
```

Write mode prints one line per phase, each line `flush`ed immediately:

```text
t_ms=0    harness=mode=write world_id=fafafa... pid=1234 world_dir=D:\...\manual
t_ms=8    harness=index db=D:\...\manual\world.db snapshot_root=D:\...\manual\snapshots
t_ms=9    phase=advance iteration=1 tick=1 revision=1
t_ms=9    phase=write-start generation=1 tick=1 revision=1 payload_len=1105
t_ms=11   phase=write-done generation=1 payload_len=1105 hash=b067... payload_hash_is_blake3=true
t_ms=12   phase=commit-start generation=1
t_ms=23   phase=commit-done generation=1 hash=b067...
t_ms=24   phase=save-done generation=1 tick=1 revision=1 hash=b067... state_hash=b067... payload_len=1105
```

(`hash` on `save-done` is the `payload_hash` the index recorded; `state_hash` is
`state_hash(session.world())`. They are equal because the store's payload *is*
`postcard(WorldState)`.)

Verify mode prints `t_ms=... check=<name> result=PASS|FAIL <detail>` per check and ends
with `verify=PASS checks=N` (exit 0) or `failed_check=...` + `verify=FAIL failures=N
checks=M` (exit 1).

---

## 4. Reproducing a window by hand

Window 2 (the easiest to watch) — three consoles/terminals from `D:\WorldCreation`:

```powershell
# 1) start the writer; it prints markers and then pauses 5s between bytes and commit
& .tmp\target-main\debug\fault-harness.exe --world-dir .tmp\fault-injection\manual `
    --iterations 20 --payload-kib 64 --orphan-window-ms 5000

# 2) when you see `phase=write-done generation=3`, kill it
Stop-Process -Id <pid> -Force      # pid is printed on the first line as pid=...

# 3) verify from a fresh process
& .tmp\target-main\debug\fault-harness.exe --verify --world-dir .tmp\fault-injection\manual `
    --expect-latest 2 --forbid-generation 3 --expect-orphan-hash <hash from write-done gen 3>
```

You should see `index saves=2 generations=[2,1]`, `check=forbidden-generation-absent
result=PASS`, `check=orphan-not-indexed result=PASS`, `verify=PASS`. The orphan file is
still at `snapshots/<world hex>/<hash>.wcsnap` and can be deleted or ignored; it is dead
weight, not corruption.

Window 1 by hand is the same with no `--orphan-window-ms`, but the temp file only exists
for the duration of `write_snapshot` (~90 ms at 16 MiB — too fast for a human), so use a
much larger filler to widen it for your own reaction time: `--payload-kib 131072` keeps
the `.<hash>.wcsnap.tmp-<pid>-<n>` file around for ~1.2 s. Wait for `phase=write-start
generation=3`, confirm a `*.tmp-*` file appeared under `snapshots/<world hex>/`, then
kill. Verify with `--expect-latest 2 --forbid-generation 3 --expect-temp-file`.
(The script does not need this crutch: it polls in a spin loop with sub-millisecond
latency, so `run-all.ps1` uses 16 MiB and still lands with ≥80 ms to spare.)

Window 3 by hand: `--after-commit-ms 5000`, kill after `phase=save-done generation=3`,
verify with `--expect-latest 3 --expect-latest-hash <hash> --expect-previous 2
--expect-previous-hash <hash>`.

---

## 5. Timing margins observed

All numbers below are printed by the scripts as `evidence=` lines, so they can be
re-checked on any machine. Measured on this workstation (Windows, dev profile, warm file
cache), `run-all.ps1` defaults (`-Iterations 6 -KillGeneration 3 -PayloadKib 16384`):

| Window | Time from marker to `Stop-Process` | How much later the *rename/commit* would have happened | Margin |
| --- | --- | --- | --- |
| 1 `write-start` | `temp_file_poll_ms` 18–46 ms to see the temp file appear, `marker_read_to_kill_ms` 21–56 ms | the previous generation's `write-start`→`write-done` took `observed_prev_write_ms` 92–230 ms, so the rename was still ≥80 ms away | ≥80 ms at 16 MiB (the whole `write_snapshot` is 92–230 ms) |
| 2 `write-done` | `marker_read_to_kill_ms` 0.9–2.0 ms | the deliberate `--orphan-window-ms 800` pause | ~800 ms |
| 3 `save-done` | `marker_read_to_kill_ms` 1.1–1.8 ms | the deliberate `--after-commit-ms 800` pause (nothing left to do anyway) | ~800 ms |

`kill_to_exit_ms` is 10–120 ms (process teardown). The harness prints
`harness_exit_code=-1`
for a forced kill, which is how the script proves it did not exit on its own; it also
fails the window if `harness=finished` ever appeared.

Window 1 needs a large payload (`-PayloadKib` ≥ ~8192) because the observable part of
`write_snapshot` is proportional to the payload: blake3 + write + `sync_all` + re-read and
verify. At 1 KiB the temp file exists for well under a millisecond and the poll loop
cannot be trusted to catch it. `run-all.ps1` uses 16 MiB, which gives 92–230 ms.

---

## 6. Negative controls (proof the suite is not vacuously green)

```powershell
# The verifier is pointed at a directory the writer never touched: the window MUST fail.
pwsh -NoProfile -File tests\fault-injection\run-all.ps1 -NegativeControl
# -> failed_check=... index-nonempty ... check=latest-present result=FAIL
# -> window_result=FAIL
# -> result=PASS negative_control=rejected_bad_verification_target   (exit 0)
```

`run-all.ps1 -NegativeControl` reports PASS only because the underlying kill script
returned 1, as it must; if a bad verification target were ever accepted, the control would
report FAIL and the script would exit 1.

Two more controls worth running by hand:

```powershell
# (a) never-written directory: verify must fail
& .tmp\target-main\debug\fault-harness.exe --verify --world-dir .tmp\fault-injection\empty
# -> check=index-nonempty result=FAIL, verify=FAIL, exit 1

# (b) corrupt one byte of a committed snapshot: verify must fail on the hash, not on framing
#     (flip a byte in snapshots/<world>/<hash>.wcsnap with a hex editor / Set-Content -AsByteStream)
& .tmp\target-main\debug\fault-harness.exe --verify --world-dir .tmp\fault-injection\window-3-post-commit `
    --expect-latest 3
# -> check=latest-payload-hash result=FAIL recorded=... recomputed=..., verify=FAIL, exit 1
```

The window scripts additionally fail a run when the *window itself* was not hit:
`markers_seen=write_start=True write_done=False commit_start=False ...` is required for
window 1, `commit_start=False` for window 2, and `commit_done=True save_done=True` for
window 3. A kill that lands in the wrong place is a FAIL, never a silent pass.

---

## 7. What this does **not** prove

* **Not power-loss durability.** A killed process is not a torn disk write. The OS page
  cache still holds the snapshot bytes and the SQLite WAL; nothing here simulates a
  crash of the machine, an abrupt power loss, or a controller that reorders writes. Real
  power-loss safety additionally needs `fsync` of the directory entry after `rename` and
  `synchronous=FULL`/`EXTRA` for every commit (`journal_mode=WAL` +
  `synchronous=NORMAL` is used for normal saves here, deliberately).
* **Not torn/partial snapshot content.** The store writes the whole encoded file with a
  single buffered `WriteFile` and then `sync_all`s it, so in practice the temp file is
  already full-size when the process dies (window 1 reports
  `temp_write_incomplete=False`, i.e. `temp_bytes_left_on_disk ==
  expected_snapshot_bytes`). What window 1 proves is the *ordering* property — a crash
  between temp-file creation and the index commit leaves the index untouched and the
  old generation authoritative — and that a half-finished temp file is never referenced
  by the index (the index only stores the final content-addressed path). A genuinely
  truncated payload file at the *final* path is unreachable through this path without
  disk corruption, and is not demonstrated here.
* **Not SQLite-level crash recovery.** The window-1/2 kills happen between statements, not
  mid-transaction; the suite does not corrupt the WAL or the database file itself. That
  the commit is a single transaction is a property of the store, exercised but not
  adversarially broken here.
* **Not disk-full, permissions, antivirus locks, `SHARING_VIOLATION` retry, removable
  media, OneDrive placeholders, or long paths** (`docs/04` §8 lists those rows; they are
  separate suites).
* **Not multi-writer / concurrent reader safety.** Exactly one writer process and one
  later reader process.
* **Not a retention/GC proof.** Commits prune rows older than three generations but leave
  their snapshot files on disk; the suite observes that (unindexed `.wcsnap` files are
  normal after ≥4 saves) and makes no claim about reclaiming them.
* **Not verified on Linux/macOS.** The kill mechanism (`Stop-Process -Force`), the temp
  file naming and the polling logic are Windows-specific.

---

## 8. Deliberate test-only widening (please read before "optimising" it)

`tests/**` is outside the determinism scan (`tools/dev/boundary-check` only walks
`crates/world-*/…`), so wall-clock reads and sleeps are legal here. Three deliberate
mechanisms widen the windows so the kills are reliable instead of lucky:

1. `--payload-kib K` — a deterministic `W`-filler in `WorldMeta::name` makes the encoded
   world K KiB larger. This is what makes `write_snapshot` take ~90 ms at 16 MiB, i.e.
   what makes window 1 hittable. The filler is content, not a stub: the payload still
   travels through the real store.
2. `--orphan-window-ms MS` — the harness sleeps between `write_snapshot` returning and
   the session calling `commit_pointer`, i.e. it *holds* the orphan window open (window 2).
   Without it that gap is microseconds wide.
3. `--after-commit-ms MS` — the harness sleeps after `phase=save-done`, holding window 3
   open so the kill can land after a confirmed commit rather than racing the next save.

These are implemented in the harness' `MarkerSink` wrapper and the write loop, only in
`tests/fault-injection/harness/`, and are never compiled into `world-sim`, `world-store`,
or any shipped binary. The `t_ms=` timestamps come from a `OnceLock<Instant>` baseline in
the harness only. Removing them would not make the suite "cleaner" — it would make it
flaky, which is worse.

The 55-byte header length used when computing the expected temp-file size is
`world_store`'s on-disk `WCSNAP` header; the script keeps it as
`$SnapshotHeaderLen = 55` and cross-checks the observed size against
`payload_len + 55` reported by the harness, so a future header change shows up as a FAIL
rather than as silent skew.

---

## 9. Unit tests

`cargo test -p fault-harness` covers the harness' own logic that does not need a kill:
argument parsing (defaults, verify expectations, unknown flags, missing `--world-dir`,
zero iterations) and world determinism (`payload_kib` changes the encoded payload, equal
inputs give equal hashes). The three windows themselves are the PowerShell suite; they are
not unit tests because a unit test cannot kill its own process and stay honest.