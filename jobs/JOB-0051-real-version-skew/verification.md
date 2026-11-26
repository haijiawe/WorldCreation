# JOB-0051 — a real older build meets a newer world (CAP-116 rollback leg)

| 项 | 值 |
| --- | --- |
| 判定 | **completed** (this slice)；CAP-116 仍 **partial** |

Status: completed (this slice). Capability CAP-116 stays **partial** — see the end.

Starting commit `887db02`. Rollback point `887db02`.

## The gap, in the gate's own words

`upgrade-rollback.ps1` produced this line on every run:

```
SIMULATED: no older binary exists in this repository, so "an older program meets a newer save"
is recreated by making the save newer than the program (schema_version = 999, a little-endian
u32 at byte offset 11 of the 55-byte WCSNAP header).
```

That proves one thing well: the current build rejects an unknown version with the frozen wire
code. It proves nothing about an older build, because there was none. Three separate
verification files recorded the gap (JOB-0013, and the CAP-116 row in `docs/06`).

## What made a real answer possible

`git log -S SUPPORTED_SCHEMA_VERSIONS` shows the set has been narrower than today's `&[5]`:

| commit | `SUPPORTED_SCHEMA_VERSIONS` |
|---|---|
| `9db8060` (JOB-0002) | `&[1]` |
| `e78b3e4` (nine batches) onward | `&[5]` |

So the repository does contain a commit whose released code refuses schema 5. It is not a
hypothetical older build; it is the oldest build in this history.

## What the gate does

`tests/packaging/version-skew.ps1` (run as `just test-version-skew`):

1. builds a world with the **current** tree (`worldctl new` + `worldctl tick`), which writes a
   schema-5 snapshot;
2. creates a disposable `git worktree` at `9db8060`;
3. copies `tests/packaging/old-probe/` into it — a two-mode binary with its own `[workspace]`
   table, so it never becomes a member of that commit's frozen workspace;
4. builds it there, against `9db8060`'s own `world-store`;
5. asks it to `read` the current snapshot (**expected: refused, naming both versions**) and to
   `write` + read back its own (**the control**);
6. removes the worktree in `finally`.

The probe is built from the old commit, so the refusal is the old code's behaviour, not the
current tree's code pretending.

## Behaviour

```
probe_supported_schema_versions=[1]
header_schema_version=5
read=refused
error=snapshot version unsupported: field schema_version = 5, supported [1]
VERDICT=refused
```

and the control, from the same binary:

```
probe_supported_schema_versions=[1]
write=ok schema_version=1 bytes=26
readback=ok payload_len=26
VERDICT=accepted
```

**The control is not decoration.** On its own, "the old build refused the file" is equally
consistent with a build that cannot read anything — a wrong path, a truncated file, a broken
crate. The second leg uses the same executable to write and read a file it produced, so a red
leg 1 can only mean the version check.

## Mutation

`-Mutation same-commit` resolves `9db8060` to `HEAD`, so the "old" side supports `[5]` too, the
skew disappears, and the gate must fail. Measured: **exit 1**, five assertions red, all of them
version-related, with the control still passing:

```
FAILED: the old and current builds support different schema versions — old 5, current 5
FAILED: the old build refused the newer snapshot — VERDICT must be refused
FAILED: the old build did not silently accept a newer snapshot
FAILED: the refusal names the versions it supports — expected 'supported [5]' in the error
FAILED: the refusal names the version it found — expected 'schema_version = 5' in the error
```

The first run of that mutation taught me something about my own probe: the control leg also failed
(`write=refused ... VERDICT=write-failed`) because the probe hard-coded `schema_version = 1` when
writing. A control that only passes on one commit is not a control. The probe now derives the
version from `SUPPORTED_SCHEMA_VERSIONS[0]` of the build under test.

## Gates

| Gate | Result |
|---|---|
| `just test-version-skew` | **exit 0**, `PACKAGING: PASS old_commit=9db8060 old_schema=1 current_schema=5 refusal=verified control=verified` |
| `-Mutation same-commit` | **exit 1**, 5 version assertions red, control green |
| `just verify` | **exit 0** (setup-check, check-generated, check-boundaries, check-assets, plus every Rust and studio test) |
| `just test-replay` | exit 0 |
| `just test-fault-injection` | exit 0, `result=PASS windows=3/3 repeats=1` |
| `just test-e2e` | **exit 0**, `freshness=ok` after `test-e2e-rebuild` |

## Deviations

1. **The old side is the oldest build in this history, not the previous release.** A real
   user upgrades from the previous *release*; this repository has no releases, so the honest
   statement is "an older build in this history", and `9db8060` is the only one whose schema
   support differs.
2. **No installer is built for the old commit.** The gate uses a plain `cargo build` of that
   commit, so it proves the code path refuses a newer world; it does not prove the old *installer*
   upgrades. The installer path is JOB-0013's simulated leg and JOB-0049's reproducibility work.
3. **Direction is one-way by design.** `SUPPORTED_SCHEMA_VERSIONS` is a closed set containing only
   the current version, so a new programme refuses an old world as well. The gate asserts the old
   build wrote the version it claims but deliberately does not pretend a migration exists.
4. **The worktree needs git and a writable `.tmp`.** Without either it exits 3, which is not a
   pass.

## Not verified

1. A real user's world created by the *previous* schema version and opened by this one — there is
   no migration path, so the expected behaviour is refusal, and that is what the gate asserts.
2. Windows-only, like every gate here.
3. The worktree build reuses no cache (its own `CARGO_TARGET_DIR`), so it is slow on purpose:
   sharing a target directory across two trees produces digests nobody can explain.

## Conclusion

The rollback claim is no longer simulated. A build that really exists in this history, compiled
from its own sources, refuses a world the current build writes — and the same binary demonstrably
still reads its own. What remains missing on CAP-116 is code signing and an update server, plus a
real previous *release*; the schema-skew half is now evidence rather than a byte edit.

## Commit

- Commit: 0343d11
- Scale: **12 files changed, 781 insertions(+), 3 deletions(-)**
