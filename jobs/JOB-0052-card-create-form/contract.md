# JOB-0052 — create-card form (CAP-079 UI wiring)

Status: completed (this slice). Capability: CAP-079 stays **partial**.

Starting commit: `99507f5`. Rollback point: `99507f5`.

## Why this job, and why this command first

Seven of the host's eighteen IPC commands had **zero call sites** in `apps/studio/src/**`:
`export_world`, `import_world`, `export_fate_chart`, `create_character_card`,
`export_character_card`, `import_character_card`, `export_world_card`.

That is a different problem from "the UI is unfinished": each one is a named transport that
nothing can reach. `create_character_card` comes first because the other six are about a card,
and before this job a card could only exist if some other tool wrote
`worlds/<world_id>/cards/` by hand — so every readable card in the UI had been made outside it.

## Owned paths

- `apps/studio/src/cards/client.ts` — command constant, draft type, limits, `createCard` on both
  the production and stub clients, local validation
- `apps/studio/src/cards/CardCreateForm.tsx` — new
- `apps/studio/src/cards/CardCreateForm.test.tsx` — new
- `apps/studio/src/cards/errors.ts` — `explainCardCreateError`
- `apps/studio/src/cards/CardsPanel.tsx` — render the form, reload the list from the report
- `apps/studio/src/cards/CardsPanel.test.tsx`, `apps/studio/src/pages/WorldPage.test.tsx` — the
  hand-written mocks must answer the widened interface
- `jobs/JOB-0052-card-create-form/**`, `docs/**`, `README.md`

## Forbidden

- **Do not add the card DTOs to `packages/contracts`.** JOB-0027 chose hand-written types precisely
  so `just check-generated` stays byte-identical; adding them is a different decision with its own
  evidence.
- Do not add a dependency for one test file (`@testing-library/user-event` is not in this project;
  the suite uses `fireEvent` in 34 places).
- Do not change the host's card commands, their argument names or the frozen reason words.
- Do not let the panel fabricate a row after a create: the list is re-read, not patched.

## Invariants

1. **Absent optionals are omitted, never sent as `null`.** The host's `CharacterCardDraft` is
   `deny_unknown_fields` with `serde(default)` on `epithet`/`tags`/`being_id`.
2. **Local validation counts UTF-8 bytes**, because `String::len()` on the Rust side does. A
   character count accepts a CJK name the host refuses.
3. **The local refusal carries the measured numbers** ("129 bytes, the limit is 128"). "Too long"
   without "by how much" is the reason to bother checking locally at all.
4. **A create failure is explained as a card problem, not a query problem.** The read path's
   "卡片查询参数无效" is wrong copy for someone who just typed a long name.
5. **The card id is taken from the report**, because it is content-derived and the report is the
   first readable name for the new card.
6. **The form clears on success**, because a second identical submit is the same card.
7. **The panel re-reads the list from the report** and never invents a row.
8. **A test double records only what passed validation.** A recorder that logs before validating
   makes "refused locally" pass against a form that sends everything.

## Frozen

`SchemaVersion` 5; the eighteen registered commands and their order; the frozen card reason words
(`CARD_PROBLEM_LABELS`, 31 entries); the `cards/` directory layout; `packages/contracts` generated
output; 37 systems; 523 conflicts.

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

Six of the seven uncovered commands still have no caller. The five card limits are still copied
into TypeScript rather than generated, so a Rust-side change would leave them stale. There is no
end-to-end test through the real IPC, and a misplaced card has to be deleted from disk.
