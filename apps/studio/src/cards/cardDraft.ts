/**
 * The draft a card form edits, and the two directions between it and a card.
 *
 * Why this is its own module: there are two forms now — create (`CardCreateForm`) and forge
 * (`CardEditForm`) — and they are the same form with a different starting point and a different
 * sentence above the button. The values shape, the tag splitting and the draft projection must
 * therefore exist once, or the two forms will drift in exactly the way that makes a forged card
 * differ from a created one for no reason the user can see.
 *
 * Why "forge" rather than "edit": a card id is derived from the card's content
 * (`CharacterCard` is content-addressed), so there is no in-place edit to offer. Changing one
 * character produces a different id, which means a *second* directory next to the first. The UI
 * says that out loud instead of pretending the old card changed.
 */
import type { CharacterCard, CharacterCardDraft } from './client';

/** The two `created_by` words a draft may carry; `values` is derived by the world, never sent. */
export type CreatedBy = 'manual' | 'ai';

/** The form's state: every field as text, including the comma-separated tag line. */
export interface CardCreateValues {
  readonly name: string;
  readonly epithet: string;
  readonly description: string;
  /** Comma-separated in the field; split, trimmed and de-duplicated before sending. */
  readonly tags: string;
  readonly createdBy: CreatedBy;
}

/** A blank form, and the state the create form returns to after a successful write. */
export const EMPTY_VALUES: CardCreateValues = {
  name: '',
  epithet: '',
  description: '',
  tags: '',
  createdBy: 'manual',
};

/**
 * Splits the tag field the way the host will see it.
 *
 * Empty pieces are dropped rather than sent: the host refuses an empty tag
 * (`REASON_CARD_TAG_EMPTY`), and a trailing comma is a typo, not a request. Duplicates are removed
 * because `REASON_CARD_DUPLICATE_TAG` is a refusal the user cannot act on — the field made them.
 */
export function splitTags(text: string): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of text.split(',')) {
    const tag = raw.trim();
    if (tag.length === 0 || seen.has(tag)) {
      continue;
    }
    seen.add(tag);
    out.push(tag);
  }
  return out;
}

/**
 * Builds the draft, omitting empty optionals rather than sending empty strings.
 *
 * The host's `CharacterCardDraft` uses `#[serde(default)]` on the optionals and `deny_unknown_fields`
 * on the struct, so a `null` where an `Option` belongs is a decode error rather than "no value".
 */
export function draftFrom(values: CardCreateValues, beingId?: string): CharacterCardDraft {
  const tags = splitTags(values.tags);
  return {
    name: values.name,
    ...(values.epithet.trim().length > 0 ? { epithet: values.epithet } : {}),
    description: values.description,
    ...(tags.length > 0 ? { tags } : {}),
    ...(beingId !== undefined && beingId.length > 0 ? { being_id: beingId } : {}),
    created_by: values.createdBy,
  };
}

/**
 * The inverse: an existing card's text, loaded into the form.
 *
 * `created_by` is narrowed to the two words a draft may carry. A `values` card (provenance derived
 * from the world's numbers) has no draft equivalent, so it starts as `manual` and the form says
 * so — silently writing `values` would send a word the host refuses, and silently writing `manual`
 * without a word would misattribute the new card's provenance.
 *
 * Tags are joined with `', '` because that is what `splitTags` trims back off, so loading and
 * saving without changes reproduces the same tag list.
 */
export function valuesFromCard(card: CharacterCard): CardCreateValues {
  return {
    name: card.name,
    epithet: card.epithet ?? '',
    description: card.description,
    tags: card.tags.join(', '),
    createdBy: card.created_by === 'ai' ? 'ai' : 'manual',
  };
}

/**
 * Is this card's provenance one the draft vocabulary can carry?
 *
 * When it is not (`values`), the edit form must say that the choice it shows is a new decision
 * about the *new* card rather than a copy of the old one's provenance.
 */
export function provenanceIsCarryable(createdBy: string): boolean {
  return createdBy === 'manual' || createdBy === 'ai';
}
