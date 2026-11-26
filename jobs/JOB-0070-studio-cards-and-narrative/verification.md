# JOB-0070 verification — two studio gaps closed

| field | value |
| --- | --- |
| 判定 | **completed** |
| job | JOB-0070 |
| base commit | `6516614` |
| landing commit | `82552bd` |
| scale | `28 files changed, 2542 insertions(+), 158 deletions(-)` |
| capabilities | CAP-079（仍 partial）、CAP-080（仍 partial） |

## 1. What changed

| file | bytes | lines | holds |
| --- | ---: | ---: | --- |
| `apps/studio/src/cards/cardBatchRunner.ts` | new → **7,254** | 176 | pure sequential runner, `exportDirectoryFor`, summary text, failed labels |
| `apps/studio/src/cards/cardBatchRunner.test.ts` | new → **9,232** | 273 | 9 tests |
| `apps/studio/src/cards/useCardBatchExport.ts` | new → **4,424** | 116 | selection, destination, refusals, outcomes |
| `apps/studio/src/cards/CardBatchExport.tsx` | new → **5,767** | 141 | panel UI |
| `apps/studio/src/cards/CardBatchExport.test.tsx` | new → **9,275** | 250 | 6 tests through the real `CardsPanel` |
| `apps/studio/src/cards/CardList.tsx` | 3,828 → **5,316** | 148 | per-row checkbox, disabled when unreadable |
| `apps/studio/src/cards/CardsPanel.tsx` | 6,461 → **7,221** | 167 | wires the hook and the panel |
| `apps/studio/src/transfer/WorldTransferPanel.tsx` | 23,678 → **27,339** | 672 | `FateChartImportControl` (disabled with reasons) |
| `apps/studio/src/transfer/WorldTransferPanel.test.tsx` | 14,621 → **16,637** | 392 | +2 tests |
| `apps/studio/src/narrative/NarrativePanel.tsx` | 7,242 → **14,826** | 355 | filter form, truncation and tamper banners |
| `apps/studio/src/narrative/NarrativePanel.test.tsx` | 9,271 → **16,337** | 378 | 10 → 18 tests |
| `apps/studio/src/pages/WorldPage.test.tsx` | 39,355 → **40,461** | 1,041 | 34 → 35 tests |
| `apps/studio/src/styles.css` | 17,712 → **21,451** | 1,096 | `.rows__check`, `.card-batch*`, `.narrative__*` |

## 2. Behaviour evidence

### 2.1 A batch that partly fails cannot look like success

`CardBatchExport.test.tsx` drives the real `CardsPanel` with a client whose second card throws. The
assertions that matter: `card-batch-summary` carries `data-partial="true"` with
`data-total="2" data-exported="1" data-failed="1"`; `card-batch-success` is **null**; a
`role="alert"` paragraph names only the failed card ("这一批没有全部完成，不能当作成功"); the failed
card's own row is danger-barred with the reason.

### 2.2 Each card gets its own directory

`cardBatchRunner.test.ts` asserts `exportDirectoryFor("D:/out", "abc")` ends in
`character-abc`, and that a three-card run calls the client three times with three distinct
destinations. That is forced by the host: `export_character_card` refuses to overwrite a different
existing directory, so one shared destination fails on the second card.

### 2.3 The runner is sequential and does not abort

Nine tests cover: order preserved, one failure does not stop the rest, per-card directories,
summary text for whole/partial success, failed labels, separator edge cases.

### 2.4 A fate chart cannot be imported, and the panel says so

`git grep -n "fn import_" -- apps/studio/src-tauri/src/lib.rs` finds `import_world`,
`import_character_card`, `import_world_card` — no fate chart. `WorldTransferPanel.test.tsx` asserts
the control is `disabled`, that its reason names `import_fate_chart`, and that a click leaves
`calls.chart === undefined`. The workaround paragraph gives the real artifact path
(`worlds/<world>/exports/fate-<being_id>/`) and the reason none is needed.

### 2.5 Truncation and tamper are stated with numbers

`NarrativePanel.test.tsx`: a truncated batch renders `前 2 条（共 9 条）` and says the cap is this
read's, not the store's; a `total` is always shown; rows whose `intact` is false get a badge and a
banner that counts them and says the world itself is unaffected. A broken store arrives as an error
(`NARRATIVE_STORE_UNAVAILABLE`), never as an empty list — so "no rows" and "cannot read" are
different screens.

### 2.6 Prose is never sliced

`NarrativePanel.test.tsx` asserts the rendered row text is byte-equal to a multi-sentence input, and
the wrapping is CSS (`white-space: pre-wrap`, `overflow-wrap: anywhere`, `min-width: 0`).

### 2.7 A bad filter never reaches the host

`parseScopeField` requires `/^\d+$/` before `Number()`: `''` → no filter, `0` → a real tick,
`-5`/`1.5`/`1e3`/`abc` refused with the message "这个请求没有发出去". The test asserts on the
client's **call count**, not the message — a panel that printed "invalid" and called anyway would
pass a text-only assertion.

## 3. Gates (quiet tree, all exit 0)

```
pnpm -C apps/studio exec tsc --noEmit                              0
pnpm -C apps/studio exec vitest run                                38 files / 511 passed
cargo test --manifest-path apps/studio/src-tauri/Cargo.toml        41 passed
just verify                                                        0 (python 689 passed)
```

Baseline 36 files / 485 tests → **38 files / 511 tests** (+2 files, +26 tests): 9 + 6 + 2 from the
cards unit, 8 + 1 from the narrative unit.

No existing test disappeared, reconciled per file against `HEAD`:
`NarrativePanel.test.tsx` 10 → 18, `WorldPage.test.tsx` 34 → 35, `CardsPanel.test.tsx` 13 → 13,
`WorldTransferPanel.test.tsx` 12 → 14.

## 4. Deviations

1. **My brief to the narrative unit was wrong on two counts, and the unit said so.** I asked it to
   wire `narrative_query` and to show the event kind. The panel and its client had been wired since
   `0ee27ae` — `apps/studio/src/pages/WorldPage.tsx:282` renders `<NarrativePanel …>` — so the work
   that remained was the honesty layer, not the wiring. And the kind cannot be shown: §3.2's DTO
   drops `kind` and `subject` deliberately. Both corrections are in the unit's report; I kept them
   rather than reshaping the story to match what I asked for.
2. **`cardBatchExport.ts` → `cardBatchRunner.ts`.** Two files differing only in case is `TS1261` on
   Windows; the pure module was renamed. The narrative unit watched this unit's broken file break
   `tsc` for a few minutes and correctly did not touch it.
3. **`CardBatchExport.tsx` was renamed from `cardBatchExport.tsx`** for the same reason.
4. **The narrative `intact` flag is per row, not per batch.** `NarrativeBatch` has no batch-level
   flag, so there is nothing to warn on at batch level; the honest rendering is per-row badges plus
   a counting banner.
5. **`styles.css` was edited by both units.** Different regions, different rules, no conflict; the
   file grew 17,712 → 21,451 B and both test sets pass on the merged result.

## 5. Not verified

* **No Tauri app was run for these panels.** Every UI test injects a client; the host's argument
  clamping (narrative `None → 200`, `0 → 1000`, else `min(limit, 1000)`) is taken from
  `crates/app-api/src/narrative.rs`, not measured end-to-end.
* **jsdom cannot measure layout**, so the prose *wrap* is asserted by class name and CSS rule, while
  the *content* assertion proves nothing is sliced.
* **The "root must already exist" rule** for card batches was derived by reading
  `crates/app-api/src/export.rs:424` (`write_artifact` renames a staged directory into place and
  never creates parents), not by exercising a live export against a missing directory.
* **No batch-level progress reporting.** A batch of thirty cards shows a busy state and then a
  summary; it does not stream per-card progress.
* **Fate-chart import remains unimplemented.** The disabled control is honest, not a feature.

## 6. Conclusion

Cards can be exported in one sequential action, each to its own directory, and a partial failure
cannot render as success. The narrative panel now distinguishes truncated from complete, tampered
from trustworthy, and unreadable from empty — with the numbers on screen. Two of my own premises were
wrong and the units corrected them; both corrections are recorded above rather than quietly
dropped.
