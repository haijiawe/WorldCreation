/**
 * The create form — CAP-079's missing entry point (JOB-0052).
 *
 * Until that batch the host registered `create_character_card` and no page could reach it: a card
 * could only appear if some other tool wrote `cards/` by hand. Seven of the eighteen IPC commands
 * had no call site; this is the one that made the other six pointless, because you cannot read,
 * export or import a card you cannot create.
 *
 * Why the form validates before it sends: the host re-validates everything, so this is not a
 * security boundary. It is a latency and clarity boundary — `REASON_CARD_NAME_TOO_LONG` is the
 * host's answer, but a user who typed 200 bytes deserves to see that in the field they typed it in,
 * and the byte limits are UTF-8 (`String::len()`), which is exactly the case a character count gets
 * wrong for Chinese names. The limits themselves are not written here: they come from
 * `cardLimits.ts`, which the forge form (`CardEditForm.tsx`) reads too, so the two forms and the
 * transport cannot disagree about "too long".
 *
 * Why it reports rather than closes on success: the card id is content-derived, so the report's
 * `card_id` is the first time anyone can name the card they just made. The parent reloads the list
 * from that report; this component does not pretend to know what the list now contains.
 */
import { useState } from 'react';

import type { CharacterCardReport, CardsClient } from './client';
import type { CardCreateValues } from './cardDraft';
import { EMPTY_VALUES, draftFrom } from './cardDraft';
import type { DraftFieldChange } from './CardDraftFields';
import { CardDraftFields } from './CardDraftFields';
import { explainCardCreateError } from './errors';

/**
 * The draft vocabulary, re-exported from `cardDraft.ts` so that this file keeps the surface it had
 * before the forge form existed: existing call sites and tests import `splitTags`, `draftFrom` and
 * `CardCreateValues` from here, and moving them without a re-export would break those imports for
 * no gain. `cardDraft.ts` is the one definition.
 */
export { draftFrom, splitTags } from './cardDraft';
export type { CardCreateValues, CreatedBy } from './cardDraft';

export interface CardCreateFormProps {
  readonly client: CardsClient;
  readonly worldId: string;
  /** Called with the host's report after a successful create, so the list can be re-read. */
  readonly onCreated: (report: CharacterCardReport) => void;
  /** Optional initial `being_id`, so the form can be opened from a being's row later. */
  readonly beingId?: string;
}

export function CardCreateForm({ client, worldId, onCreated, beingId }: CardCreateFormProps) {
  const [values, setValues] = useState<CardCreateValues>(EMPTY_VALUES);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [created, setCreated] = useState<CharacterCardReport | null>(null);

  const update: DraftFieldChange = (field) => (event) => {
    setValues((previous) => ({ ...previous, [field]: event.target.value }));
  };

  const submit = async (event: { preventDefault: () => void }) => {
    event.preventDefault();
    if (busy) {
      return;
    }
    setBusy(true);
    setFailure(null);
    setCreated(null);
    try {
      const report = await client.createCard({ worldId, draft: draftFrom(values, beingId) });
      setCreated(report);
      // Clearing the form on success is deliberate: leaving the text invites a second identical
      // submit, and the card id is content-derived, so the second one would be the same card.
      setValues(EMPTY_VALUES);
      onCreated(report);
    } catch (error) {
      const explained = explainCardCreateError(error);
      setFailure(`${explained.title}：${explained.explanation}`);
    } finally {
      setBusy(false);
    }
  };

  return (
    <form className="card-create" data-testid="card-create-form" onSubmit={submit}>
      <h3>写一张角色卡</h3>
      <p className="panel__note">
        角色卡是<strong>导出物</strong>：写进 <code>worlds/&lt;world_id&gt;/cards/</code>
        ，不参与模拟、不进存档。卡号由内容派生，所以同样的正文只会得到同一张卡。
      </p>

      <CardDraftFields idPrefix="card-create" values={values} onChange={update} />

      <button type="submit" data-testid="card-create-submit" disabled={busy}>
        {busy ? '正在写入…' : '写入角色卡'}
      </button>

      {failure === null ? null : (
        <p className="panel__error" data-testid="card-create-error" role="alert">
          {failure}
        </p>
      )}

      {created === null ? null : (
        <p className="panel__note" data-testid="card-create-done">
          {/* The card id is content-derived, so a second identical draft finds the same artifact
              and the host reports `created: false`. Saying "已写入" then would claim a write that
              did not happen. */}
          {created.created ? '已写入' : '这张卡已经存在'}{' '}
          <code data-testid="card-create-done-id">{created.card_id}</code>
          {created.being_bound ? '，并已绑定到角色' : ''}
          {created.warnings.length === 0 ? '' : `（${created.warnings.length} 条提示）`}
        </p>
      )}
    </form>
  );
}
