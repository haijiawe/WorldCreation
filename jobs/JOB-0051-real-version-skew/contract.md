# JOB-0051 — real version-skew gate (CAP-116 rollback leg)

Status: completed (this slice). Capability: CAP-116 stays **partial**.

Starting commit: `887db02`. Rollback point: `887db02`.

## Why this exists

CAP-116's rollback leg was the longest-standing simulation in the packaging suite:

```
SIMULATED: no older binary exists in this repository, so "an older program meets a newer save"
is recreated by making the save newer than the program (schema_version = 999, ... byte offset 11
of the 55-byte WCSNAP header).
```

Editing a header byte proves that today's build rejects an unknown version. It does not prove that
an older build exists, builds, or behaves as the contract says. Three verification files carried
that gap as a known limitation.

`git log -S SUPPORTED_SCHEMA_VERSIONS` answers the missing half: this repository **does** contain a
commit whose released code supports only schema 1 —

| commit | supported |
|---|---|
| `9db8060` (JOB-0002) | `&[1]` |
| `e78b3e4` onward | `&[5]` |

— so "an older program meets a newer world" can be measured instead of imitated.

## Owned paths

- `tests/packaging/version-skew.ps1` (the gate)
- `tests/packaging/old-probe/{Cargo.toml,src/main.rs}` (the probe copied into the old worktree)
- `justfile` (`test-version-skew`)
- `tests/packaging/README.md`, `docs/06`, `docs/03`, `README.md`
- `jobs/JOB-0051-real-version-skew/**`

## Forbidden

- **Do not add a migrator to make the gate pass.** `SUPPORTED_SCHEMA_VERSIONS` stays `&[5]`; the
  expected behaviour is refusal, and a migration would be a different job with its own evidence.
- Do not relax the current build's version check.
- Do not add the probe as a workspace member of either tree. It carries its own `[workspace]`
  table for the same reason `apps/studio/src-tauri` does: adding a member to a historical commit's
  workspace would change the tree the gate is trying not to disturb.
- Do not commit anything under `.tmp`; the worktree is disposable and removed in `finally`.

## Invariants

1. **Both sides are compiled from their own sources.** The current side is this tree; the old side
   is a detached worktree of `OldCommit`. No build artifacts are copied between them.
2. **Separate `CARGO_TARGET_DIR` per tree.** Sharing one produces digests nobody can explain, and
   the old tree is a different workspace with a different lockfile.
3. **The control leg must pass whenever leg 1 passes.** "Refused" without "and it can still read
   its own file" is not evidence that a version check did anything.
4. **The probe derives the schema version from the build under test**, never from a literal.
5. **The mutation must be able to fail.** `-Mutation same-commit` builds `HEAD` as the old side and
   must exit 1.
6. **Every run removes its worktree.** A leftover worktree makes the next `git worktree add` fail
   with an error that looks like a repository problem.
7. **An unavailable environment exits 3, never 0.** No git, no writable `.tmp`, a failed worktree
   add, or a failed old build is `SKIPPED`, which is not a pass.

## Frozen

`SchemaVersion` 5; `SUPPORTED_SCHEMA_VERSIONS = &[5]`; the ten `ErrorCode` variants; the 55-byte
snapshot header; 37 systems; 523 conflicts; both golden files.

## Acceptance

```
just test-version-skew
pwsh -NoProfile -File tests/packaging/version-skew.ps1 -Mutation same-commit   # must exit 1
just verify
just test-replay
just test-fault-injection
just test-e2e
```

## What this does not close

Code signing, an update server, and a real previous *release* remain open on CAP-116. This closes
the schema-skew half of the rollback claim: the gap that said "no older binary exists" is now
answered by one that does.
