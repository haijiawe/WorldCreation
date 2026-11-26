# JOB-0070 — two studio gaps: card batches and narrative honesty

| field | value |
| --- | --- |
| job | JOB-0070 |
| started | 2026-11-20 |
| base commit | `6516614` |
| rollback point | `6516614` |
| capabilities | CAP-079 (partial), CAP-080 (partial) |
| owned paths | `apps/studio/src/cards/**`, `apps/studio/src/narrative/**`, `apps/studio/src/transfer/**`, `apps/studio/src/pages/WorldPage.tsx`, `apps/studio/src/styles.css` |

## Why this job exists

Two gaps that were visible only from the UI side:

1. **Cards could be exported one at a time.** `export_character_card` publishes a *directory*
   (`card.json` + `manifest.json`) and refuses to overwrite a different directory that already
   exists, so exporting ten cards meant ten round trips through the panel, each with its own
   destination.
2. **The narrative panel could not tell "nothing was written" from "this read was cut short", and
   could not say whether a stored line still matches its hash.** `narrative_query` has existed since
   `0ee27ae` and the panel has rendered it since then, so this was not a missing wire — it was a
   missing honesty layer.

## What was built

### Cards

* `cardBatchRunner.ts` — a pure, sequential runner. `exportDirectoryFor(root, cardId)` gives each
  card `root/character-<card_id>/`, mirroring `CHARACTER_CARD_DIR_PREFIX`, because one shared
  destination cannot work: the second card collides and
  `crates/app-api/src/export/cards/artifact.rs:505` refuses it by design.
* `useCardBatchExport.ts` — insertion-ordered selection, destination, two local refusals, busy and
  partial/whole outcomes, stale-report clearing.
* `CardBatchExport.tsx` — destination input, submit, summary lines
  (`card-batch-summary` / `-partial` / `-success`), per-card `<li>` results.
* `CardList.tsx` — a checkbox per row, disabled on unreadable cards.
* `WorldTransferPanel.tsx` — a **disabled** fate-chart import control with a reason and a workaround.
  There is no `import_fate_chart` command (`git grep -n "fn import_"` finds only world, character
  card and world card), and a fate chart is derived from world state
  (`crates/app-api/src/export/fate.rs:513` `derive_birth_input`), so re-exporting reproduces it.
  A button that cannot work is worse than a button that says why.

### Narrative

* `NarrativePanel.tsx` — tick/limit filter with a refusal that fires **before** the call, truncation
  banner carrying the real numbers (`前 N 条（共 T 条）`, max 1,000, default 200), per-row tamper
  badge plus a counting banner, prose rendered byte-equal to the source (`white-space: pre-wrap`,
  no slicing).
* `WorldPage.test.tsx` +1 test: the side panel re-reads for the newly selected world.

## Invariants

1. **Contract types are imported from `packages/contracts`, never hand-written against the wire.**
   `NarrativeBatch` is not in the generated bindings, so the local mirror in
   `apps/studio/src/narrative/client.ts` (already in `HEAD`) is used and the generated file was not
   touched.
2. **A partially failed batch never renders as success.** In that state `card-batch-success` is
   absent, and a `role="alert"` paragraph names only the failed cards.
3. **A panel refuses locally only what it can decide locally.** The card batch refuses a blank
   destination; existence and writability stay host-owned and surface as the host's own
   `card-destination-not-writable`. Duplicating a check you cannot see is guessing.
4. **No unregistered command is ever invoked.** The fate-chart import path is disabled and its test
   asserts the client was not called.
5. **Prose is never clipped.** Long text wraps in CSS; a test asserts the rendered text equals a
   multi-sentence input.
6. **Test doubles record before they answer.** (The trap documented in `CardEditForm.test.tsx:80`.)
7. **Do not delete a test to make a gate green.**

## What this job does not do

- It does not add `delete_character_card` or `import_fate_chart` (neither exists in Rust).
- It does not add a native file/directory picker (`tauri.conf.json` declares no `dialog` plugin).
- It does not show the narrative event `kind` or `subject`: §3.2's DTO drops both on purpose, and
  inventing a kind from a proposal id would be a fabrication.
- It does not paginate the narrative read; the cap is the host's.

## Acceptance

```
pnpm -C apps/studio exec tsc --noEmit
pnpm -C apps/studio exec vitest run
cargo test --manifest-path apps/studio/src-tauri/Cargo.toml
just verify
```
