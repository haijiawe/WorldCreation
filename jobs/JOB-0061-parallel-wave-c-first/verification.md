# JOB-0061 — Verification

| 判定 | completed（能力仍 partial：面板有了，审批还没有 UI） |
| --- | --- |

- Base commit: `b4df54a`
- Landed: ``0c030b2``
- Scale: `37 files, +4,935/−60`

## 1. What was built

### 1.1 C1 — the five layers get a window

`apps/studio/src/views/`, 13 new files, 89,213 bytes total:

| File | Bytes |
| --- | ---: |
| `client.ts` | 9,645 |
| `coverage.tsx` | 7,267 |
| `rows.tsx` | 7,047 |
| `PoliticsLayer.tsx` | 11,629 |
| `MilitaryLayer.tsx` | 6,180 |
| `ExplorationLayer.tsx` | 6,846 |
| `StageLayer.tsx` | 3,647 |
| `IndustryLayer.tsx` | 4,284 |
| `LayerViewPanel.tsx` | 8,225 |
| `errors.ts` | 1,831 |
| `fixtures.ts` | 10,992 |
| `layers.test.tsx` | 6,205 |
| `LayerViewPanel.test.tsx` | 5,415 |

Modified: `apps/studio/src/pages/WorldPage.tsx` (+27 lines, 21,987 B),
`apps/studio/src/App.tsx` (14,414 B), `apps/studio/src/App.test.tsx` (14,597 B),
`apps/studio/src/styles.css` (14,617 B).

The client calls `invoke('world_layer_view', { world_id, layer })`. The host command
takes `rename_all = "snake_case"` arguments (`apps/studio/src-tauri/src/lib.rs:811`),
so the wire key is `world_id`, not `worldId`. Contract types are **imported from
`packages/contracts`**, never re-declared: that file is generated from the Rust wire
DTOs and its type count is frozen in two places at once.

### 1.2 C3 — the approval queue gets a file

| File | Bytes | Note |
| --- | ---: | --- |
| `crates/world-store/src/agent.rs` | 28,078 | new; `agent.sqlite` store, 9 unit tests |
| `crates/world-store/src/layout.rs` | 12,598 | `AGENT_DIR`, `AGENT_DB_FILE`, `AgentPaths` — the only place in the repo that joins `agent.sqlite` |
| `crates/world-store/src/lib.rs` | 3,803 | |
| `crates/app-api/src/approval_host.rs` | 14,569 | new; `ApprovalHost`, `ApprovalAttach` |
| `crates/app-api/tests/approval_host.rs` | 16,572 | new; 8 integration tests |
| `crates/app-api/src/lib.rs` | 3,260 | |
| `crates/app-api/src/workspace.rs` | 59,605 | |
| `apps/studio/src-tauri/src/lib.rs` | 134,513 | 19 → 25 registered commands |

Three commands: `approval_submit`, `approval_list(limit)`, `approval_decide`.
`ErrorCode` stays the frozen ten-value set; the new meanings ride in
`details.reason`:

| Condition | Code | `details.reason` |
| --- | --- | --- |
| store cannot be opened | `INTERNAL` | `AGENT_STORE_UNAVAILABLE` |
| reopened store disagrees with the queue | `INTERNAL` | `AGENT_STORE_INCONSISTENT` |
| unknown approval id | `INVALID_ARGUMENT` | `approval_queue_not_found` |

Schema: `schema_migrations` (`AGENT_SCHEMA_VERSION = 1` + a blake3 checksum, refusing
a newer version, a wrong checksum, or user tables without a migration row) and
`agent_approvals` with three `CHECK` constraints — the state set, the
"pending ⇔ no decision time" pairing, and "a denial only exists on a denial".

`total`, `pending` and `audit_total` are not stored. They are recomputed from rows on
every read, so a counter cannot drift from the rows it counts.

### 1.3 The ownership migration (mine, forced by C3's report)

C3 handed in a **red** `just check-boundaries`: `violations=12, exit 1` against a
baseline of 0, all of them `database-ownership` inside `world-store` — five touching
`agent_approvals` (`crates/world-store/src/agent.rs:58,256,292,312,329`) and seven
joining `agent.sqlite` (`agent.rs:618,643,674,689`, `layout.rs:71,319,323`). The
rules file had registered the file and tables under `agent-runtime`, which owns no
SQLite handle and cannot: both `app-api` and `agent-runtime` forbid `rusqlite`.

The fix is a migration, not a string trick:

- `docs/dependency-rules.json` 17,034 → 16,775 B: the `agent.sqlite` path and the
  five table prefixes (`agent_runs`, `agent_sessions`, `agent_traces`,
  `agent_approvals`, `agent_memory_*`) move to `world-store`; the `agent-runtime`
  ownership entry and its `database_scope: agent_only` are deleted outright rather
  than left dangling.
- `tools/dev/boundary-check/src/rules.rs` 44,236 B: `KNOWN_DATABASE_SCOPES` drops the
  now-ownerless `("agent_only", "agent-runtime")` pair, leaving
  `&[("world_only", "world-store")]`.
- After the migration: `boundary-check --rules docs/dependency-rules.json` →
  `OK modules=26 packages=23 dependency_edges=50 files_scanned=607 violations=0`, with
  `database_ownership scan: 12 database-file reference(s), 20 owned-table reference(s),
  0 forbidden_tables hit(s) across 2 owner(s) [training, world-store]`.

Documentation follows the code: `docs/01-architecture.md` (module row + the
"only one SQLite holder" paragraph), `docs/02-directory-rules.md` (directory comment
and rule 6), `docs/05-domain-runtime-contracts.md` (the two loose lines become one
"decided 2026-11-20 by JOB-0061" paragraph), `docs/09-open-decisions.md` (OPEN-22's
undecided clause), `docs/11-open-work.md` (§3.2's agent-runtime row).

## 2. Behaviour evidence

### 2.1 A queued approval is not a grant

`a_queued_approval_is_not_a_grant` submits and lists without deciding: the row is
`pending`, `decided_at` is null, and nothing has been approved. This is the
structural version of the same claim JOB-0039 froze — the type that lists an
approval has no runtime handle to act on it.

### 2.2 A decision survives a restart

`a_pending_approval_survives_reopening` and `a_decision_survives_reopening` close the
store, open it again, and compare. Reopening replays the rows through
`ApprovalQueue` (whose fields are private and which has no injecting constructor) and
compares the resulting state; a mismatch is `AGENT_STORE_INCONSISTENT`, not a silent
divergence.

### 2.3 A foreign database is refused and left alone

`a_foreign_database_is_refused_rather_than_replaced` points the store at a database
with a mismatched schema version; `a_file_that_is_not_a_database_is_refused_and_left_alone`
uses a file of plain bytes. In both cases the file is untouched afterwards — the check
reads the bytes back — so a bad file cannot be silently recreated over user data.

### 2.4 Error surface stays frozen

`an_unknown_id_stays_inside_the_frozen_error_surface` asserts the code is
`INVALID_ARGUMENT` with a `details.reason`, which is the only way this crate is
allowed to express "not found": there is no `NOT_FOUND` and no `CONFLICT` variant to
invent.

### 2.5 Where the queue lives

`the_queue_lives_beside_the_worlds_and_never_inside_one` asserts the database path
sits under the agent directory, not inside any `worlds/<world_id>/` tree. A world
archive therefore cannot carry someone's approval history with it.

### 2.6 A panel renders only its own layer

C1's `fixtures.ts` and `LayerViewPanel.test.tsx` cover the switch: after selecting
military, a still-in-flight politics answer must not be rendered under the military
headers. This was a real crash, not a hypothetical — before the fix
`rows.tsx:166` read `view.wars` off the politics body and threw.

### 2.7 Coverage precedence is reproduced exactly

The wire has no `verdict` field, so `coverage.tsx` repeats
`crates/app-api/src/views/coverage.rs:136-148`'s order: `undecodable_facts > 0` →
`payloads_unreadable`; `pruned_events > 0` → `log_pruned`; `interior_gaps > 0` →
`log_gapped`; `facts_matched == 0` → `no_facts_written`; otherwise `complete`. The
"the log was pruned away" case is drawn as its own warning, because an empty table
must never read as "nothing happened".

## 3. Test counts

| Suite | Baseline | Now |
| --- | ---: | ---: |
| `cargo test --workspace --all-targets` | 179 binaries / 3,214 passed | **183 binaries / 3,275 passed** |
| `cargo test --manifest-path apps/studio/src-tauri/Cargo.toml` | 41 | 41 |
| `cargo test -p app-api --all-targets` | 382 passed / 1 ignored | **392 passed / 1 ignored** |
| `cargo test -p world-store --all-targets` | — | **110 passed** (80 lib + 13 `saves_sqlite` + 17 `snapshot_container`) |
| `cargo test -p boundary-check` | 125 | 87 + 38 |
| `pnpm -C apps/studio exec vitest run` | 403 / 29 files | **422 / 31 files** |
| `pnpm -C apps/studio exec tsc --noEmit` | 0 | 0 |

C3 reported `world-store` as 112; my own measurement is 110 passed across three
targets with a fourth (a bench) producing no test results. I report what I measured.

## 4. Gates

Run on a quiet tree — no subagent running, no background job writing.

| Gate | Exit | Note |
| --- | ---: | --- |
| `cargo fmt --all -- --check` | 0 | |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | 0 | |
| `cargo clippy --manifest-path apps/studio/src-tauri/Cargo.toml --all-targets -- -D warnings` | 0 | host is not a workspace member |
| `cargo test --workspace --all-targets --no-fail-fast` | 0 | 183 / 3,275 |
| `cargo test --manifest-path apps/studio/src-tauri/Cargo.toml` | 0 | 41 |
| `cargo test -p boundary-check` | 0 | 87 + 38 |
| `just verify` | 0 | python 3.14.5, ruff 0.16.3, boundary 607 files / 0 violations, kernel-vectors 3418 B / 44, world-golden 234 / 33, contracts 27, studio 422, python 688 |
| `just test-replay` | 0 | 16 + 4 |
| `just test-fault-injection` | 0 | `result=PASS windows=3/3 repeats=1` |
| `just test-population` | 0 | 8 + 3 + 3 |
| `just test-e2e-rebuild && just test-e2e` | 0 | `E2E SMOKE: PASS ready_in=0.68s freshness=ok` |

Both golden files were checked, not regenerated: `3418 bytes, 44 vectors` and
`234 vectors, 33 archetype/seed worlds`.

## 5. Deviations

1. **`agent.sqlite` changed owner.** `docs/dependency-rules.json` used to list it
   under `agent-runtime`. That was not a wiring detail but a factual error: the
   runtime is `io_free` and its rules forbid `rusqlite`. Rather than weaken the
   boundary check, I moved the ownership and documented it in five files.
2. **Host command count in a doc comment was already wrong.** It said "Eighteen"
   when 22 were registered. C3 found it while adding the three new commands and
   corrected the comment to "Twenty-five"; the test that pins the handler list moved
   with the code, which is what that test is for.
3. **C3 delivered the panel-less half on purpose.** The approval queue has commands
   and storage but no UI. That is why the capability stays `partial`: a user cannot
   approve anything from the app yet.
4. **C1 guessed at three field meanings and corrected two.** `*_full` first read as
   "truncated by the read model"; `is_full()` in
   `crates/world-sim/src/exploration/dungeon.rs:359` is `len >= MAX_DUNGEONS`, i.e.
   the world has used up its allowance. `ambiance_active` looked like a boolean but is
   a count (`crates/app-api/src/views/stage.rs:154`), which `tsc` caught.
5. **`id >= 0`, not `id > 0`.** `ApprovalQueue::new()` starts `next_id` at 0, so the
   first `CHECK` written as `> 0` would have rejected the first real approval. A test
   caught it before commit.
6. **No new `ErrorCode`.** The three failure modes above all travel inside
   `INVALID_ARGUMENT` or `INTERNAL` plus `details.reason`.

## 6. Not verified

1. **No approval UI.** Nothing in `apps/studio/src` calls `approval_submit`,
   `approval_list` or `approval_decide`. The Rust half is proven; the user path is
   not.
2. **`expired` is modelled but unreachable.** No command drives `expire_due`, so in a
   running app a pending approval never ages out.
3. **No real model turn behind the queue.** The queue is exercised by hand-built
   requests, not by an agent that asks for something.
4. **Concurrent access is untested.** Two processes opening `agent.sqlite` at once
   are not covered; the store's assumptions about exclusive ownership are my reading
   of the code, not a measurement.
5. **No migration path from v2.** The store refuses a newer schema version instead of
   upgrading it, which is safe but means a future schema change needs its own job.
6. **Layer panels run against fixtures in tests, not a live host.** The `invoke` call
   is the only untested seam; the end-to-end smoke test proves the host starts and
   answers `list_worlds`, not that `world_layer_view` returns rows for a real world.
7. **A host-test flake remains unexplained.** C3 saw two `40 passed; 1 failed` runs
   early in its session (roughly once in eight consecutive runs) and could not name
   the failing test; 187 consecutive runs afterwards were green, and my own runs were
   green. Unresolved.

## 7. Capabilities

Eight capability rows gained a `**0061**` job column and a corrected gap sentence:
`CAP-024`, `CAP-046`, `CAP-065`, `CAP-066`, `CAP-067`, `CAP-068`, `CAP-069` (the five
layers) and `CAP-107` (approval). **No status was raised.**

The reason is uniform: these five layers now have a path to the screen, but the
panels have never rendered a real world's facts — only fixtures. Moving `部分` to
`已交付` on the strength of a panel that has not been seen against live data would be
a claim about reachability, and reachability is exactly what remains unproven.

`CAP-107` (approval) keeps its `部分` for a sharper reason: it is one half done. The
queue is durable and the commands are registered; the human has no button.

## 8. Conclusion

Two units landed, one ownership error in the rules file was found by a boundary check
doing its job and fixed by migrating the ownership rather than by weakening the check,
and the whole tree is green on all eleven gates with both golden files untouched.
The five layers now have a consumer and the approval queue now has a file. Neither has
a real user yet, and the honest status of every touched capability is still `partial`.
