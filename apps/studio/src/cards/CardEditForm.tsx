/**
 * The forge form — "edit" a card that cannot be edited.
 *
 * A card id is content-addressed: it is derived from the card's own bytes, so there is no in-place
 * edit to offer and no place to write a change. That is not a limitation of this page, it is what
 * makes `character-<card_id>/` verifiable after the fact, and the honest UI answer is to say so
 * rather than to dress up a create as an edit:
 *
 *   * the form is seeded from the *loaded* card (the only way to have a `CharacterCard` in hand is
 *     the panel's existing detail read);
 *   * it submits through the same `client.createCard` path the create form uses — there is no second
 *     write path, and adding one would be inventing an IPC command that does not exist;
 *   * after the write it shows the old id **next to** the new id, so "why are there two cards now?"
 *     is answered by the page instead of by a bug report.
 *
 * Two outcomes deserve their own words, because both look like success and neither is:
 *
 *   * the draft is byte-identical to the old card ⇒ the id is unchanged and the host reports
 *     `created: false`. Nothing was written and nothing was edited. The form says that instead of
 *     "已写入", which would claim a write that did not happen.
 *   * the old card's `created_by` is `values` ⇒ that word is derived by the world and is not part of
 *     the draft vocabulary, so the provenance chooser here decides the *new* card's provenance. The
 *     form says that too, rather than silently relabelling the card.
 */
import { useState } from 'react';

import type { CharacterCard, CharacterCardReport, CardsClient } from './client';
import type { CardCreateValues } from './cardDraft';
import { draftFrom, provenanceIsCarryable, valuesFromCard } from './cardDraft';
import type { DraftFieldChange } from './CardDraftFields';
import { CardDraftFields } from './CardDraftFields';
import { sameDraftContent } from './cardLimits';
import { createdByLabel, explainCardCreateError } from './errors';

export interface CardEditFormProps {
  readonly client: CardsClient;
  readonly worldId: string;
  /** The card being forged from. Read-only: this component never writes to the old artifact. */
  readonly card: CharacterCard;
  /** Called with the host's report, so the panel can re-read the list and show the new row. */
  readonly onForged: (report: CharacterCardReport) => void;
  /** Closes the form without writing anything. */
  readonly onCancel: () => void;
}

export function CardEditForm({ client, worldId, card, onForged, onCancel }: CardEditFormProps) {
  // Seeded once. The parent keys this component by `card.card_id`, so switching cards remounts it
  // with fresh values rather than leaving one card's text in another card's form.
  const [values, setValues] = useState<CardCreateValues>(() => valuesFromCard(card));
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [forged, setForged] = useState<CharacterCardReport | null>(null);

  const update: DraftFieldChange = (field) => (event) => {
    setValues((previous) => ({ ...previous, [field]: event.target.value }));
  };

  // The binding is not one of the editable fields on this form, so it is carried through verbatim
  // and said out loud: silently dropping it would unbind the person the old card was attached to,
  // and silently keeping it without a word would look like the form changed nothing at all.
  const carriedBeingId = card.being_id ?? undefined;

  // The draft this render would send, and whether it still says what the old card says. Checking it
  // before the submit is not an optimisation: a content-addressed id means an unchanged draft cannot
  // produce a second card, so the honest thing is to say so now rather than let the host answer
  // `created: false` and explain it afterwards.
  const draft = draftFrom(values, carriedBeingId);
  const unchanged = sameDraftContent(card, draft);

  const submit = async (event: { preventDefault: () => void }) => {
    event.preventDefault();
    if (busy) {
      return;
    }
    setBusy(true);
    setFailure(null);
    setForged(null);
    try {
      const report = await client.createCard({ worldId, draft });
      setForged(report);
      // Values are kept on purpose: the point of this form is iteration, and clearing the text would
      // throw away the edit the user just made. A second submit with the same text is harmless —
      // the content-derived id makes it the same artifact, and the host says `created: false`.
      onForged(report);
    } catch (error) {
      const explained = explainCardCreateError(error);
      setFailure(`${explained.title}：${explained.explanation}`);
    } finally {
      setBusy(false);
    }
  };

  const sameId = forged !== null && forged.card_id === card.card_id;
  const provenanceNote = provenanceIsCarryable(card.created_by)
    ? null
    : `旧卡的来源是「${createdByLabel(card.created_by)}」，这个值由世界派生，不能写进草稿。上面选的来源是新卡的来源，不是旧卡的。`;

  return (
    <form className="card-edit" data-testid="card-edit-form" onSubmit={submit}>
      <h3>用这张卡的内容写一张新卡</h3>
      <p className="panel__note" data-testid="card-edit-note">
        这不是就地编辑：卡号由内容派生，改完写下去的<strong>是另一张卡</strong>
        ，旧卡原样留在原处。所以改完之后世界里会同时有旧卡和新卡两张。
      </p>
      <p className="card-edit__source">
        旧卡号 <code data-testid="card-edit-source-id">{card.card_id}</code>（
        {createdByLabel(card.created_by)}
        {card.being_id === null ? '，未绑定' : '，已绑定人物'}）
      </p>

      <CardDraftFields
        idPrefix="card-edit"
        values={values}
        onChange={update}
        provenanceNote={provenanceNote}
      />

      {carriedBeingId === undefined ? null : (
        <p className="panel__note" data-testid="card-edit-being-note">
          绑定沿用旧卡（<code>{carriedBeingId}</code>
          ）：这个表单不改绑定，新卡仍然绑在同一个人物上。
        </p>
      )}

      <button type="submit" data-testid="card-edit-submit" disabled={busy}>
        {busy ? '正在写入…' : '写入新卡'}
      </button>
      <button type="button" data-testid="card-edit-cancel" onClick={onCancel} disabled={busy}>
        取消
      </button>

      {unchanged ? (
        <p className="panel__note" data-testid="card-edit-unchanged">
          内容和旧卡一样：写下去还是同一张卡（同一个卡号），不会多出一条，旧卡也不会被改写。改一个字段才会出现第二张卡。
        </p>
      ) : null}

      {failure === null ? null : (
        <p className="panel__error" data-testid="card-edit-error" role="alert">
          {failure}
        </p>
      )}

      {forged === null ? null : (
        <div className="card-edit__result" data-testid="card-edit-done">
          <p
            className="panel__note"
            data-testid="card-edit-verdict"
            data-created={forged.created ? 'true' : 'false'}
          >
            {sameId
              ? `内容和旧卡一样，卡号也就一样：这次没有新增卡片（宿主回执 created=${String(forged.created)}），旧卡也没有被改写。改一个字段再写，才会出现第二张卡。`
              : `新卡已写入，卡号与旧卡不同（宿主回执 created=${String(forged.created)}）。世界里现在有两条，旧的一条没有被改动，也没有被替换。`}
          </p>
          <dl className="card-edit__ids">
            <div>
              <dt>旧卡号</dt>
              <dd>
                <code data-testid="card-edit-old-id">{card.card_id}</code>
              </dd>
            </div>
            <div>
              <dt>新卡号</dt>
              <dd>
                <code data-testid="card-edit-new-id">{forged.card_id}</code>
              </dd>
            </div>
          </dl>
          <p className="panel__note" data-testid="card-edit-done-directory">
            新卡目录 <code>{forged.directory}</code>
            {forged.warnings.length === 0 ? '' : `（${forged.warnings.length} 条提示）`}
          </p>
        </div>
      )}
    </form>
  );
}

