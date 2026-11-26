/**
 * The five card-draft limits, and the one validator that enforces them.
 *
 * Why this module exists: before the edit form, the five numbers lived in `client.ts` and were
 * re-typed in `CardCreateForm.tsx` as `maxLength={128}` — two homes for one number, and only one
 * of them mirrored the Rust constant. A second *form* (the edit form, which forges a new card from
 * an old one) would have made that a third home, and the two forms could then disagree about what
 * "too long" means. Everything that needs a limit now reads it from here:
 *
 *   * `client.ts` refuses an over-limit draft before the wire, with the same messages it always
 *     emitted (`REASON_CARD_*` names included, so an existing log line still matches);
 *   * both forms derive their `maxLength`, their byte counter and their tag hint from the table.
 *
 * The numbers mirror `crates/app-api/src/export/cards/mod.rs:103-118`. They are **byte** limits
 * because the host counts `String::len()`, and this project is Chinese-first: a character count
 * would accept a name the host refuses (43 CJK characters is 129 bytes — see
 * `CardCreateForm.test.tsx`'s "counts name length in UTF-8 bytes" arm).
 *
 * What is deliberately *not* here: the `created_by` vocabulary and the `being_id` format. Those are
 * enumerated by `errors.ts` and the decoder respectively, and the draft only ever carries two of
 * the three provenance words (`manual` / `ai`; `values` is derived by the world, never submitted).
 */
import type { CharacterCardDraft } from './client';

/** `app_api::export::cards::MAX_NAME_BYTES`. */
export const MAX_NAME_BYTES = 128;
/** `app_api::export::cards::MAX_EPITHET_BYTES`. */
export const MAX_EPITHET_BYTES = 128;
/** `app_api::export::cards::MAX_DESCRIPTION_BYTES`. */
export const MAX_DESCRIPTION_BYTES = 4096;
/** `app_api::export::cards::MAX_TAGS`. */
export const MAX_TAGS = 16;
/** `app_api::export::cards::MAX_TAG_BYTES`. */
export const MAX_TAG_BYTES = 32;

/** The four draft fields that carry a limit. `being_id` and `created_by` are enumerations. */
export type CardDraftField = 'name' | 'epithet' | 'description' | 'tags';

/**
 * One field's limit, in the three units a form needs.
 *
 * `maxBytes` is the host's rule. `maxChars` is the `maxLength` attribute, which counts UTF-16 code
 * units: for UTF-8 text a string's character count is never larger than its byte count, so a
 * character cap equal to the byte limit is a *safe* loose bound that still stops absurd input —
 * the byte check remains the gate. `maxEntries` exists only for the tag list.
 */
export interface CardFieldLimit {
  readonly field: CardDraftField;
  /** The Chinese field name, used in the form labels. */
  readonly label: string;
  /** UTF-8 byte ceiling for one value of this field, or `null` for the tag list. */
  readonly maxBytes: number | null;
  /** `maxLength` for the input, or `null` when the field has no single-value cap. */
  readonly maxChars: number | null;
  /** Entry ceiling for a list field, or `null` for a text field. */
  readonly maxEntries: number | null;
  /** The Rust constant the host refuses with, so a message can be matched to `mod.rs`. */
  readonly reasonTooLong: string;
}

/** The table. Both forms read limits from here; nothing else may spell them. */
export const CARD_FIELD_LIMITS: Readonly<Record<CardDraftField, CardFieldLimit>> = {
  name: {
    field: 'name',
    label: '名字',
    maxBytes: MAX_NAME_BYTES,
    maxChars: MAX_NAME_BYTES,
    maxEntries: null,
    reasonTooLong: 'REASON_CARD_NAME_TOO_LONG',
  },
  epithet: {
    field: 'epithet',
    label: '别称',
    maxBytes: MAX_EPITHET_BYTES,
    maxChars: MAX_EPITHET_BYTES,
    maxEntries: null,
    reasonTooLong: 'REASON_CARD_EPITHET_TOO_LONG',
  },
  // No `maxChars` on the description on purpose: the field was uncapped before this batch, and
  // adding a character cap here would silently refuse text the current form accepts. The byte
  // check is the rule; the counter below shows it.
  description: {
    field: 'description',
    label: '正文',
    maxBytes: MAX_DESCRIPTION_BYTES,
    maxChars: null,
    maxEntries: null,
    reasonTooLong: 'REASON_CARD_DESCRIPTION_TOO_LONG',
  },
  tags: {
    field: 'tags',
    label: '标签',
    maxBytes: MAX_TAG_BYTES,
    maxChars: null,
    maxEntries: MAX_TAGS,
    reasonTooLong: 'REASON_CARD_TAG_TOO_LONG',
  },
};

/** One limit by field. Exists so a component reads a field's rule without importing the table. */
export function cardFieldLimit(field: CardDraftField): CardFieldLimit {
  return CARD_FIELD_LIMITS[field];
}

/** The tag field's human hint, built from the constants so it cannot drift from them. */
export const TAG_LIMIT_HINT = `逗号分隔，最多 ${MAX_TAGS} 个，每个不超过 ${MAX_TAG_BYTES} 字节`;

/**
 * Byte length in UTF-8, which is what the Rust side counts.
 *
 * `String::len()` is bytes, so a page that counted characters would accept a name the host
 * refuses the moment it contains CJK — and this project is Chinese-first, so that is the common
 * case rather than the edge case.
 */
export function utf8Length(text: string): number {
  return new TextEncoder().encode(text).length;
}

/** One reason a draft would be refused, in the order the host checks it. */
export interface CardDraftProblem {
  readonly field: CardDraftField;
  /** The frozen reason word the host puts in `details.reason` (`card-name-too-long`, …). */
  readonly reason: string;
  /** The message this module has always produced, kept verbatim for log-to-UI matching. */
  readonly message: string;
}

/** The part of a draft this module validates (all of it except the two enumerations). */
export interface DraftCandidate {
  readonly name: string;
  readonly epithet?: string;
  readonly description: string;
  readonly tags?: readonly string[];
}

/**
 * Every way a draft breaks a limit, in the host's check order, as data.
 *
 * Returning a list rather than throwing keeps this module free of the transport's error classes
 * (`client.ts` owns those) and lets a caller show more than the first refusal. `buildDraft` in
 * `client.ts` throws the first entry, which preserves its old one-message behaviour exactly.
 *
 * An empty `name` is checked before its length because that is the host's order: a 0-byte name is
 * `REASON_CARD_NAME_EMPTY`, not `TOO_LONG`.
 */
export function draftProblems(draft: DraftCandidate): readonly CardDraftProblem[] {
  const problems: CardDraftProblem[] = [];

  const name = typeof draft.name === 'string' ? draft.name : '';
  if (name.trim().length === 0) {
    problems.push({
      field: 'name',
      reason: 'card-name-empty',
      message: 'draft.name is empty: a card needs a name (REASON_CARD_NAME_EMPTY)',
    });
  } else if (utf8Length(name) > MAX_NAME_BYTES) {
    problems.push({
      field: 'name',
      reason: 'card-name-too-long',
      message: `draft.name is ${utf8Length(name)} bytes, the limit is ${MAX_NAME_BYTES} (REASON_CARD_NAME_TOO_LONG)`,
    });
  }

  const description = typeof draft.description === 'string' ? draft.description : '';
  if (utf8Length(description) > MAX_DESCRIPTION_BYTES) {
    problems.push({
      field: 'description',
      reason: 'card-description-too-long',
      message: `draft.description is ${utf8Length(description)} bytes, the limit is ${MAX_DESCRIPTION_BYTES} (REASON_CARD_DESCRIPTION_TOO_LONG)`,
    });
  }

  if (draft.epithet !== undefined && utf8Length(draft.epithet) > MAX_EPITHET_BYTES) {
    problems.push({
      field: 'epithet',
      reason: 'card-epithet-too-long',
      message: `draft.epithet is ${utf8Length(draft.epithet)} bytes, the limit is ${MAX_EPITHET_BYTES} (REASON_CARD_EPITHET_TOO_LONG)`,
    });
  }

  if (draft.tags !== undefined) {
    if (draft.tags.length > MAX_TAGS) {
      problems.push({
        field: 'tags',
        reason: 'card-too-many-tags',
        message: `draft.tags has ${draft.tags.length} entries, the limit is ${MAX_TAGS} (REASON_CARD_TOO_MANY_TAGS)`,
      });
    }
    const seen = new Set<string>();
    for (const tag of draft.tags) {
      if (tag.length === 0) {
        problems.push({
          field: 'tags',
          reason: 'card-tag-empty',
          message: 'draft.tags contains an empty tag (REASON_CARD_TAG_EMPTY)',
        });
        continue;
      }
      if (utf8Length(tag) > MAX_TAG_BYTES) {
        problems.push({
          field: 'tags',
          reason: 'card-tag-too-long',
          message: `draft tag is ${utf8Length(tag)} bytes, the limit is ${MAX_TAG_BYTES} (REASON_CARD_TAG_TOO_LONG)`,
        });
        continue;
      }
      if (seen.has(tag)) {
        problems.push({
          field: 'tags',
          reason: 'card-duplicate-tag',
          message: `draft tag ${JSON.stringify(tag)} appears twice (REASON_CARD_DUPLICATE_TAG)`,
        });
        continue;
      }
      seen.add(tag);
    }
  }

  return problems;
}

/**
 * True when every field of a submitted draft equals the card it was forged from.
 *
 * The edit form uses this to answer the question the user actually has after pressing "写入新卡":
 * the host reports `created: false` and the same `card_id`, which is not a failure but *is* the
 * fact that no second card exists. Saying "已写入" there would claim a write that did not happen.
 * It is also checked before the submit, so the form can warn instead of spending a round trip on a
 * draft the content-addressed id already knows. The tag list is compared as a list because the host
 * compares the document, not the field text.
 *
 * The compared set is exactly the framed field list of
 * `crates/app-api/src/export/cards/schema.rs:516-536` — name, epithet, description, the tag count
 * and each tag, a `being_id` presence flag plus its value, and `created_by`. The last two are easy
 * to miss and were nearly missed here: they are not "content" to a reader, but they *are* hashed, so
 * switching provenance or binding on an otherwise identical card yields a different id and a real
 * second card. Leaving them out would make this helper claim "unchanged" about a draft that the host
 * will store beside the original.
 */
export function sameDraftContent(
  card: {
    readonly name: string;
    readonly epithet: string | null;
    readonly description: string;
    readonly tags: readonly string[];
    /** `null` and "absent" are the same absence; the host hashes a presence flag, not a sentinel. */
    readonly being_id: string | null;
    readonly created_by: string;
  },
  draft: CharacterCardDraft,
): boolean {
  const cardBound = card.being_id === null ? undefined : card.being_id;
  return (
    card.name === draft.name &&
    (card.epithet ?? '') === (draft.epithet ?? '') &&
    card.description === draft.description &&
    card.tags.length === (draft.tags?.length ?? 0) &&
    card.tags.every((tag, index) => tag === draft.tags?.[index]) &&
    cardBound === draft.being_id &&
    card.created_by === draft.created_by
  );
}
