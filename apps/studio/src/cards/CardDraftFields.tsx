/**
 * The card-draft fields, rendered once for both forms.
 *
 * Why this is a component rather than two copies of the same JSX: the create form and the forge
 * form edit *the same five fields under the same five limits*, and the whole point of this batch is
 * that "too long" means one thing. Two hand-written field lists drifted apart in exactly one place
 * already (`maxLength={128}` hard-coded twice in `CardCreateForm.tsx` while the transport counted
 * UTF-8 bytes from `client.ts`), which made the form and the wire disagree about a Chinese name of
 * 43 characters. Every limit below is read from `cardLimits.CARD_FIELD_LIMITS`; no number is spelled
 * out in this file.
 *
 * The byte counter is not decoration. A character count would say a 43-character name is fine while
 * the host refuses it as 129 bytes, so the counter shows the unit the host actually measures. That
 * turns the one surprising refusal in this panel into something visible before the submit.
 */
import type { CardCreateValues } from './cardDraft';
import {
  MAX_DESCRIPTION_BYTES,
  MAX_NAME_BYTES,
  TAG_LIMIT_HINT,
  cardFieldLimit,
  utf8Length,
} from './cardLimits';

/** The shape of a React change event as this component needs it (no DOM-specific fields). */
export interface DraftFieldEvent {
  readonly target: { readonly value: string };
}

/** A change handler factory, so the caller owns the state and this owns the markup. */
export type DraftFieldChange = (
  field: keyof CardCreateValues,
) => (event: DraftFieldEvent) => void;

export interface CardDraftFieldsProps {
  /**
   * Test-id prefix, and the only thing that differs between the two forms: `card-create` keeps the
   * ids the create form's tests already use, `card-edit` is the forge form.
   */
  readonly idPrefix: string;
  readonly values: CardCreateValues;
  readonly onChange: DraftFieldChange;
  /**
   * A sentence shown under the provenance chooser when the old card's `created_by` cannot be
   * carried into a draft (`values` is derived by the world, not submitted). `null` on create.
   */
  readonly provenanceNote?: string | null;
}

/** The counter under a text field, in the unit the host measures. */
function ByteCounter({ idPrefix, field, text, maxBytes }: {
  readonly idPrefix: string;
  readonly field: string;
  readonly text: string;
  readonly maxBytes: number;
}) {
  const used = utf8Length(text);
  const over = used > maxBytes;
  return (
    <small
      className={over ? 'field-counter field-counter--over' : 'field-counter'}
      data-testid={`${idPrefix}-${field}-bytes`}
      data-over={over ? 'true' : 'false'}
    >
      {used}/{maxBytes} 字节
    </small>
  );
}

export function CardDraftFields({ idPrefix, values, onChange, provenanceNote }: CardDraftFieldsProps) {
  const nameLimit = cardFieldLimit('name');
  const epithetLimit = cardFieldLimit('epithet');

  return (
    <>
      <label>
        {nameLimit.label}
        <input
          data-testid={`${idPrefix}-name`}
          value={values.name}
          onChange={onChange('name')}
          maxLength={nameLimit.maxChars ?? undefined}
          required
        />
        <ByteCounter
          idPrefix={idPrefix}
          field="name"
          text={values.name}
          maxBytes={MAX_NAME_BYTES}
        />
      </label>
      <label>
        {epithetLimit.label}（可空）
        <input
          data-testid={`${idPrefix}-epithet`}
          value={values.epithet}
          onChange={onChange('epithet')}
          maxLength={epithetLimit.maxChars ?? undefined}
        />
      </label>
      <label>
        正文
        <textarea
          data-testid={`${idPrefix}-description`}
          value={values.description}
          onChange={onChange('description')}
          rows={4}
        />
        <ByteCounter
          idPrefix={idPrefix}
          field="description"
          text={values.description}
          maxBytes={MAX_DESCRIPTION_BYTES}
        />
      </label>
      <label>
        标签（{TAG_LIMIT_HINT}，可空）
        <input
          data-testid={`${idPrefix}-tags`}
          value={values.tags}
          onChange={onChange('tags')}
          placeholder="旧神, 边镇"
        />
      </label>
      <label>
        来源
        <select
          data-testid={`${idPrefix}-created-by`}
          value={values.createdBy}
          onChange={onChange('createdBy')}
        >
          <option value="manual">手写</option>
          <option value="ai">模型草拟</option>
        </select>
      </label>
      {provenanceNote === null || provenanceNote === undefined ? null : (
        <p className="panel__note" data-testid={`${idPrefix}-provenance-note`}>
          {provenanceNote}
        </p>
      )}
    </>
  );
}
