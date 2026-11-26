# JOB-0053 — the other six uncovered IPC commands

| 项 | 值 |
| --- | --- |
| 判定 | **completed** (this slice)；CAP-005 / CAP-079 / CAP-097 仍 **partial** |

Status: completed (this slice). Capabilities CAP-005 / CAP-079 / CAP-097 stay **partial**.

Starting commit `a829ef6`. Rollback point `a829ef6`.

**Verdict, one line:** every registered IPC command now has a caller in the studio, verified by
counting each command literal in `apps/studio/src/**`; the UI is still not tested through the real
IPC, so this is wiring evidence, not end-to-end evidence.

## 1. The count, before and after

JOB-0052's audit found seven commands with zero call sites. After this job:

| command | before | after |
|---|---:|---:|
| `export_world` | 0 | **1** |
| `import_world` | 0 | **1** |
| `export_fate_chart` | 0 | **1** |
| `create_character_card` | 0 | **1** (JOB-0052) |
| `export_character_card` | 0 | **2** (client + panel) |
| `import_character_card` | 0 | **2** |
| `export_world_card` | 0 | **1** |

The audit is a literal count over `apps/studio/src/**/*.ts(x)`, so it can be re-run rather than
remembered.

## 2. Files

| file | nature |
|---|---|
| `apps/studio/src/transfer/WorldTransferPanel.tsx` | new: world export/import, fate-chart export, world-card export (one panel, four blocks) |
| `apps/studio/src/transfer/WorldTransferPanel.test.tsx` | new: nine tests |
| `apps/studio/src/cards/CardTransferForm.tsx` | new: card export/import beside the selected card |
| `apps/studio/src/cards/CardTransferForm.test.tsx` | new: four tests |
| `apps/studio/src/cards/client.ts` | `exportCard`/`importCard`, two command constants, two request builders, two stub methods |
| `apps/studio/src/cards/CardsPanel.tsx` | renders the transfer form with `selectedCardId` |
| `apps/studio/src/pages/WorldPage.tsx` | renders the transfer panel; passes the page's `reload` as `onWorldImported` |
| `CardsPanel.test.tsx`, `WorldPage.test.tsx` | the hand-written mocks had to answer the widened interface |

## 3. Decisions, in the order they mattered

**A path field, not a file dialog.** `tauri.conf.json` declares no `dialog` plugin and
`Cargo.toml` lists none. A button that opens nothing is worse than an honest text field, and the
field names what it wants (`D:/backups/my-world`).

**Card transfer lives in the card panel, not the world panel.** The card panel already tracks
`selectedCardId`; putting export in the world panel would need a second card-id field beside a list
that already knows the answer. Two sources for one fact drift.

**The fate chart shows two digests.** `content_hash` binds the file set, `chart_hash` binds
`chart.json`. A support paste with one of them cannot distinguish "the chart changed" from "a file
beside it changed", so both are rendered and both are asserted.

**A blank world-card summary is omitted, not sent.** The host's `summary` is `Option<String>` on a
`deny_unknown_fields` struct: a present key is read as a real value, so an empty string is a
different request from an absent key.

**`created: false` never says "wrote it".** Both the world card and the character card have
content-derived ids, so the second export of identical content is an idempotent no-op. The panel
says 「同样的世界卡已经存在」.

**The page owns the reload.** `WorldPanels` is a presentation component; it receives
`onWorldImported` instead of reaching into `useWorldList`, which keeps the page's state machine in
one place.

## 4. Two mistakes this job made and fixed

1. **`worldListReload()` did not exist** in `WorldPanels` — I wrote the call before checking the
   scope. The fix was to pass a callback from the page rather than to reach upward, which is also
   the better design.
2. **The test double recorded before validating *again*.** In this job's first red run, a
   recording wrapper placed *before* `...overrides` was replaced by the override, so the recorded
   call was `undefined` while the behaviour was right. The wrappers now record first and delegate
   second. This is the third appearance of the same pattern (JOB-0052 had it in the card-create
   arms); it is now stated in two doc comments.

## 5. Tests

`apps/studio`: **25 files / 354 tests** (was 341 after JOB-0052, 332 before it). New arms:

| arm | what it pins |
|---|---|
| export world | frozen argument names; directory/files/hash/tick rendered verbatim |
| empty export path | refused locally, no request |
| import world | path trimmed; `world_id`/tick/revision shown; `json_mismatch` surfaced as 「以快照为准」 |
| import refusal | error shown, **no report rendered** |
| empty being id | refused locally |
| fate chart | being id trimmed; **both** digests asserted |
| world card | blank summary omitted (`summary: '   '` reaches the client, the client drops it) |
| world card existing | `created: false` says 「已经存在」, not 「已写出」 |
| card export | uses the selected `cardId`, destination trimmed |
| card import | re-reads the list through `onImported` |

## 6. Gates

| Gate | Result |
|---|---|
| `pnpm exec tsc --noEmit` | 0 |
| `pnpm exec vitest run` | **25 files / 354 passed** |
| `just verify` | **exit 0** (studio 354 + contracts 27 + boundary check) |
| `just test-replay` | exit 0, 4 passed |
| `just test-fault-injection` | exit 0, `result=PASS windows=3/3 repeats=1` |
| `just test-e2e` | **exit 4 first** (stale, the new UI files), then `test-e2e-rebuild` and re-run **exit 0**, `freshness=ok` |

## 7. Deviations

1. **No native picker** (see §3). Paths are typed.
2. **`export_world_card` has no destination argument** — the host writes it into the world's own
   `cards/world-card/`, so the panel only offers a summary.
3. **Card export/import are not in the world panel** by design (§3).
4. **Nothing deletes an artifact.** An export written to the wrong place is removed by hand.

## 8. Not verified

1. **No end-to-end test through the real IPC.** Every panel is tested against a stub client;
   `tests/smoke` exercises `list_worlds` only. The wiring is verified by argument shapes and by the
   literal count, not by a real export landing on disk from the UI.
2. **The report field lists are transcribed, not generated.** They are not in
   `packages/contracts` (JOB-0027's decision), so a host-side field addition would leave the
   TypeScript shape stale and only the decode path would notice.
3. **No path validation beyond "not empty".** A relative path, a path on a disconnected drive, or a
   path inside the world directory all reach the host, which is where the refusal will come from.
4. **Single-user, Windows-only**, like the rest of the packaging surface.

## 9. Conclusion

The studio can now move a world to another machine, export a being's fate chart, and export or
import a character card or the world's own card — all of which existed on the host and none of which
a user could reach. Three of the four panels report the artifact's digests verbatim, because those
digests are the only evidence that what was written is what was meant.

Capabilities stay partial: there is no picker, no end-to-end IPC test, no delete, and CAP-079 still
lacks editing and card resources.

## 10. Commit

- Commit: 8710011
- Scale: **14 files changed, 1,467 insertions(+), 11 deletions(-)**
