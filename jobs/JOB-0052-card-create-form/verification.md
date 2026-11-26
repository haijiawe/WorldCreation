# JOB-0052 — the create-card form (CAP-079's missing entry point)

| 项 | 值 |
| --- | --- |
| 判定 | **completed** (this slice)；CAP-079 仍 **partial** |

Status: completed (this slice). Capability CAP-079 stays **partial**.

Starting commit `99507f5`. Rollback point `99507f5`.

## What was actually missing

The host has registered eighteen IPC commands for a while. Counting call sites in
`apps/studio/src/**` found **seven with none at all**:

| command | call sites before |
|---|---|
| `export_world` | 0 |
| `import_world` | 0 |
| `export_fate_chart` | 0 |
| `create_character_card` | 0 |
| `export_character_card` | 0 |
| `import_character_card` | 0 |
| `export_world_card` | 0 |

So "the UI is missing" was not a vague backlog item: it was seven named transports with no
caller. This job takes the one that the other six depend on — **a card that cannot be created
cannot be read, exported or imported** — and wires it end to end.

Before this job a card could only appear if some other tool wrote
`worlds/<world_id>/cards/` by hand. The panel could then list and show it, which is why the gap
was easy to miss: every card readable in the UI had been made by something outside it.

## What was added

| file | change |
|---|---|
| `apps/studio/src/cards/client.ts` | `CREATE_CARD_COMMAND`, `CharacterCardDraft`, `CreateCardOptions`, five limit constants, `createCard` on `CardsClient`, request building with local validation, and the same method on the stub client |
| `apps/studio/src/cards/CardCreateForm.tsx` | new: the form, `splitTags`, `draftFrom` |
| `apps/studio/src/cards/errors.ts` | new: `explainCardCreateError` |
| `apps/studio/src/cards/CardsPanel.tsx` | renders the form above the list; re-reads the list from the host's report |
| `apps/studio/src/cards/CardCreateForm.test.tsx` | new: 8 tests |
| three existing test files | the five hand-written `CardsClient` mocks had to answer `createCard` |

## Why the decisions in it are the way they are

1. **The form validates before sending, and counts bytes.** The host re-validates everything, so
   this is not a security boundary — it is a latency and clarity boundary. `String::len()` is
   bytes, so a character count would accept a name the host refuses the moment it contains CJK.
   `守` is three bytes: 43 of them is 129 bytes and only 43 characters. In a Chinese-first project
   that is the common case, not the edge case.

2. **A separate `explainCardCreateError`.** `explainCardsError` opens with "卡片查询参数无效" —
   correct for a bad `worldId`, actively wrong for someone who just typed a long name. The create
   path maps frozen card reason words through `CARD_PROBLEM_LABELS` (31 entries already existed)
   and carries the measured numbers in the sentence, so the user learns *by how much*.

3. **Absent optionals are omitted, never sent as `null`.** The host's `CharacterCardDraft` is
   `#[serde(deny_unknown_fields)]` with `#[serde(default)]` on `epithet`/`tags`/`being_id`; a
   `null` where an `Option` belongs is a decode error, not an empty value.

4. **The card id comes from the report.** It is content-derived, so the report is the first moment
   the card can be named. The panel re-reads the list rather than inserting a row it has not
   verified.

5. **The form clears on success.** The card id is content-derived, so a second identical submit is
   the same card; leaving the text invites that mistake.

## Tests

Nine new tests, and the suite totals **23 files / 341 tests** (was 332).

They pin, in order: the wire shape with optionals omitted; `created_by=ai`; an empty name refused
with no round-trip; a 129-byte CJK name refused **locally**; a host refusal explained as a card
problem rather than a query problem.

### The one that a test could not have caught, only the Rust could

`app_api::export::cards::ops.rs:45` says the card id is content-derived, so **creating the same
draft twice is idempotent**: the second call finds an identical artifact and answers
`created: false`. The first version of `createCard` threw a decode error on `created: false`, which
turned the host's idempotence into "卡片数据无法解析" — and the disk was fine the whole time. A panel
test with a stub would never have shown this, because the stub is what I told it to be.

Two changes, one test: the client accepts `created: false`, the form says 「这张卡已经存在」 instead of
「已写入」 in that case, and a ninth test pins the host's behaviour rather than my assumption about it.

### Two of them caught my own mistakes

* The recorder in the test double pushed the draft **before** the stub validated it, so both
  "refused locally" arms were green against a form that sent everything. It now records only what
  got through — which is what those two arms exist to prove.
* Once the recorder was honest, the length test failed on the *message*: the request error carried
  `129 bytes, the limit is 128` but the explanation replaced it with a fixed sentence. A form that
  says "too long" without saying by how much is the reason to check locally in the first place; the
  measured numbers are now part of the sentence.

## Gates

| Gate | Result |
|---|---|
| `pnpm exec tsc --noEmit` (apps/studio) | 0 |
| `pnpm exec vitest run` (apps/studio) | **23 files / 341 passed** |
| `just verify` | **exit 0** (includes studio 340 + contracts 27 + boundary check) |
| `just test-replay` | exit 0, 4 passed |
| `just test-fault-injection` | exit 0, `result=PASS windows=3/3 repeats=1` |
| `just test-e2e` | **exit 4 first** (`stale-artifact`, newest input `apps/studio/src/cards/errors.ts`), then `test-e2e-rebuild` and re-run **exit 0**, `freshness=ok` |

## Deviations

1. **No `@testing-library/user-event`.** It is not a dependency of this project; the suite uses
   `fireEvent` in 34 places. Buying a dependency for one file would be a style split, so the new
   tests use `fireEvent` and `fireEvent.submit`.
2. **The card DTOs are still hand-written in TypeScript.** They are deliberately absent from
   `packages/contracts` (JOB-0027's decision: `just check-generated` must stay byte-identical), so
   the five limit constants are repeated with the Rust constant named in a doc comment. A comment
   is not a check — see "not verified".
3. **No being picker.** The form accepts an optional `beingId` prop but nothing passes one yet, so
   binding a card to a being still needs a caller.

## Not verified

1. **The five limits are not machine-checked against Rust.** They are copied from
   `crates/app-api/src/export/cards/mod.rs` with comments; `just check-generated` does not cover
   card DTOs. A future card-limit change would leave these numbers stale and only the host would
   notice.
2. **No end-to-end test through the real Tauri IPC.** The panel and client are tested against
   stubs; `tests/smoke` never creates a card.
3. **No undo.** A card written by mistake has to be deleted from disk.
4. **Six of the seven uncovered commands are still uncovered** — this job wired one.

## Conclusion

`create_character_card` now has a caller, and the card panel can produce what it reads. The
remaining six uncovered transports (world export/import, fate-chart export, card export/import,
world-card export) are separate wiring jobs with their own file dialogs and their own failure
modes; none of them is a one-line addition.

## Commit

- Commit: d17edb1
- Scale: **12 files changed, 930 insertions(+), 8 deletions(-)**
