# JOB-0053 — the other six uncovered IPC commands (CAP-005 / CAP-079 / CAP-097)

Status: completed (this slice). Capabilities stay **partial**.

Starting commit `a829ef6`. Rollback point `a829ef6`.

## What this closes

JOB-0052 found that **seven of the host's eighteen registered IPC commands had zero call sites**
in `apps/studio/src/**` and wired the first (`create_character_card`). This job wires the other
six, so the count is now zero and each one is verified by counting its literal in the tree:

| command | call sites after |
|---|---|
| `export_world` | 1 |
| `import_world` | 1 |
| `export_fate_chart` | 1 |
| `create_character_card` | 1 (JOB-0052) |
| `export_character_card` | 2 |
| `import_character_card` | 2 |
| `export_world_card` | 1 |

## Owned paths

- `apps/studio/src/transfer/WorldTransferPanel.tsx` and its test — new: world export/import,
  fate-chart export, world-card export
- `apps/studio/src/cards/CardTransferForm.tsx` and its test — new: card export/import
- `apps/studio/src/cards/client.ts` — `exportCard`/`importCard`, command constants, request
  builders, stub methods
- `apps/studio/src/cards/CardsPanel.tsx` — renders the card transfer form
- `apps/studio/src/pages/WorldPage.tsx` — renders the world transfer panel, owns the reload callback
- the test files whose hand-written mocks had to answer the widened interface

## Forbidden

- **Do not add a native file dialog.** This app declares no `dialog` plugin and depends on none;
  a button that opens nothing would be worse than a path field.
- Do not put the card transfer block inside the world transfer panel: that would create a second
  source of truth for "which card", next to a list that already tracks the selection.
- Do not summarise the reports. The numbers are the evidence.
- Do not send `null` for an absent optional: the host's structs are `deny_unknown_fields` with
  `serde(default)`, so a present-but-null key is a decode error.

## Invariants

1. **Paths are trimmed** before they leave the page, and an empty path is refused locally with no
   request.
2. **`export_world_card` omits a blank `summary`** rather than sending an empty string: the host
   reads a present key as a real value.
3. **Both fate digests are shown.** `content_hash` binds the file set, `chart_hash` binds
   `chart.json` alone; one without the other cannot distinguish "the chart changed" from "a file
   beside it changed".
4. **`created: false` is reported as "already existed"**, never as "wrote it". Both the world card
   and the character card have content-derived ids.
5. **A successful import re-reads the list.** The world panel uses the page's `reload`; the card
   panel reuses the create callback.
6. **A host refusal is displayed, not swallowed** — the panel shows the explained failure and does
   not render a report.

## Frozen

`SchemaVersion` 5; the eighteen commands and their order; `packages/contracts` generated output;
the report shapes (`ExportReport`, `ImportReport`, `FateExportReport`, `CardReport`,
`WorldCardReport`); 37 systems; 523 conflicts.

## Acceptance

```
cd apps/studio && pnpm exec tsc --noEmit
cd apps/studio && pnpm exec vitest run
just verify
just test-replay
just test-fault-injection
just test-e2e
```

## What this does not close

No native file picker (the fields take paths). No end-to-end test through the real IPC: the panels
are tested against stubs, and `tests/smoke` never exports or imports. Nothing deletes an exported
artifact. And CAP-079 still has no editing or card resources (that needs `CARD_SCHEMA_VERSION` 2).
