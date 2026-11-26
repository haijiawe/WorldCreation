/**
 * The five card-draft limits, and the one validator that enforces them.
 *
 * Why this file exists at all: before the forge form there were two homes for one rule — the
 * constants in `client.ts` and a hard-coded `maxLength={128}` in the create form — and nothing
 * caught it when they disagreed, because the create form's tests only ever asserted that *some*
 * refusal reached the page. These tests pin the numbers against the host's own source
 * (`crates/app-api/src/export/cards/mod.rs:103-118`), pin the boundary at exactly the limit, and
 * pin the UTF-8 byte count that a character count gets wrong for Chinese names.
 *
 * No client, no DOM: this module is pure, which is why the rule could be moved here.
 */
import { describe, expect, it } from 'vitest';

import type { CharacterCardDraft } from './client';
import type { DraftCandidate } from './cardLimits';
import {
  CARD_FIELD_LIMITS,
  MAX_DESCRIPTION_BYTES,
  MAX_EPITHET_BYTES,
  MAX_NAME_BYTES,
  MAX_TAGS,
  MAX_TAG_BYTES,
  TAG_LIMIT_HINT,
  cardFieldLimit,
  draftProblems,
  sameDraftContent,
  utf8Length,
} from './cardLimits';

/** Repeat a character `count` times without `String.repeat`'s surrogate surprises. */
function say(character: string, count: number): string {
  return Array.from({ length: count }, () => character).join('');
}

/**
 * "The host would accept this" as a boolean.
 *
 * The module deliberately exposes the problems rather than a boolean, because the client needs the
 * first message and the forms want all of them; a boolean wrapper here keeps the assertions reading
 * as the question they ask.
 */
function accepted(candidate: DraftCandidate): boolean {
  return draftProblems(candidate).length === 0;
}

function draft(overrides: Partial<CharacterCardDraft> = {}): CharacterCardDraft {
  return {
    name: 'Ilya',
    description: 'A cartographer.',
    created_by: 'manual',
    ...overrides,
  };
}

describe('cardLimits / the numbers mirror the host', () => {
  it('pins the five limits to the values in crates/app-api/src/export/cards/mod.rs:103-118', () => {
    // If the host changes a limit, this test should fail rather than let the two sides drift: the
    // panel would otherwise accept a draft the host refuses, or refuse one it accepts.
    expect(MAX_NAME_BYTES).toBe(128); // mod.rs:103
    expect(MAX_EPITHET_BYTES).toBe(128); // mod.rs:106
    expect(MAX_DESCRIPTION_BYTES).toBe(4096); // mod.rs:109
    expect(MAX_TAGS).toBe(16); // mod.rs:115
    expect(MAX_TAG_BYTES).toBe(32); // mod.rs:118
  });

  it('builds the field table from those constants and names the host reason each one produces', () => {
    expect(cardFieldLimit('name').maxBytes).toBe(MAX_NAME_BYTES);
    expect(cardFieldLimit('epithet').maxBytes).toBe(MAX_EPITHET_BYTES);
    expect(cardFieldLimit('description').maxBytes).toBe(MAX_DESCRIPTION_BYTES);
    expect(cardFieldLimit('tags').maxBytes).toBe(MAX_TAG_BYTES);
    expect(cardFieldLimit('tags').maxEntries).toBe(MAX_TAGS);

    for (const limit of Object.values(CARD_FIELD_LIMITS)) {
      expect(limit.reasonTooLong.startsWith('REASON_CARD_')).toBe(true);
    }
  });

  it('gives the two text fields a maxLength and leaves the two list-sized fields without one', () => {
    // The character cap is a *loose* bound (characters ≤ bytes in UTF-8), so it must equal the byte
    // limit and never be delivered as a second, tighter rule.
    expect(cardFieldLimit('name').maxChars).toBe(MAX_NAME_BYTES);
    expect(cardFieldLimit('epithet').maxChars).toBe(MAX_EPITHET_BYTES);
    // Deliberately absent: the description had no character cap before this batch, and adding one
    // would refuse text the old form accepted. The tags field has no single-value cap either.
    expect(cardFieldLimit('description').maxChars).toBeNull();
    expect(cardFieldLimit('tags').maxChars).toBeNull();
  });

  it('derives the tag hint from the constants, so the hint cannot disagree with the rule', () => {
    expect(TAG_LIMIT_HINT).toContain(String(MAX_TAGS));
    expect(TAG_LIMIT_HINT).toContain(String(MAX_TAG_BYTES));
  });
});

describe('cardLimits / utf8Length counts bytes, not characters', () => {
  it('counts a CJK character as three bytes and an accented Latin one as two', () => {
    expect(utf8Length('')).toBe(0);
    expect(utf8Length('abc')).toBe(3);
    expect(utf8Length('守')).toBe(3);
    expect(utf8Length('é')).toBe(2);
    // The exact case the panel got wrong before: 43 characters, 129 bytes.
    expect(utf8Length(say('守', 43))).toBe(129);
  });
});

describe('cardLimits / draftProblems', () => {
  it('accepts a draft that breaks no limit', () => {
    expect(draftProblems(draft())).toEqual([]);
    expect(accepted(draft())).toBe(true);
  });

  it('accepts a name of exactly the byte limit and refuses one byte more', () => {
    expect(accepted(draft({ name: say('a', MAX_NAME_BYTES) }))).toBe(true);
    expect(accepted(draft({ name: say('a', MAX_NAME_BYTES + 1) }))).toBe(false);
  });

  it('reports an empty name before a long one, like the host does', () => {
    const problems = draftProblems(draft({ name: '   ' }));
    expect(problems).toHaveLength(1);
    expect(problems[0].field).toBe('name');
    expect(problems[0].reason).toBe('card-name-empty');
    expect(problems[0].message).toContain('REASON_CARD_NAME_EMPTY');
  });

  it('reports the byte count in the message, which is what the create form test asserts on', () => {
    const problems = draftProblems(draft({ name: say('守', 43) }));
    expect(problems).toHaveLength(1);
    expect(problems[0].reason).toBe('card-name-too-long');
    expect(problems[0].message).toContain('129');
    expect(problems[0].message).toContain(`the limit is ${MAX_NAME_BYTES}`);
  });

  it('bounds the description at 4096 bytes', () => {
    expect(accepted(draft({ description: say('a', MAX_DESCRIPTION_BYTES) }))).toBe(true);
    const problems = draftProblems(draft({ description: say('a', MAX_DESCRIPTION_BYTES + 1) }));
    expect(problems[0].reason).toBe('card-description-too-long');
  });

  it('bounds the epithet only when it is present', () => {
    expect(draftProblems(draft({ epithet: undefined }))).toEqual([]);
    expect(accepted(draft({ epithet: say('a', MAX_EPITHET_BYTES) }))).toBe(true);
    expect(draftProblems(draft({ epithet: say('a', MAX_EPITHET_BYTES + 1) }))[0].reason).toBe(
      'card-epithet-too-long',
    );
  });

  it('bounds the tag list at 16 entries', () => {
    const sixteen = Array.from({ length: MAX_TAGS }, (_, index) => `t${index}`);
    expect(accepted(draft({ tags: sixteen }))).toBe(true);

    const seventeen = Array.from({ length: MAX_TAGS + 1 }, (_, index) => `t${index}`);
    const problems = draftProblems(draft({ tags: seventeen }));
    expect(problems).toHaveLength(1);
    expect(problems[0].reason).toBe('card-too-many-tags');
  });

  it('bounds one tag at 32 bytes, and refuses an empty one', () => {
    expect(accepted(draft({ tags: [say('a', MAX_TAG_BYTES)] }))).toBe(true);
    expect(draftProblems(draft({ tags: [say('a', MAX_TAG_BYTES + 1)] }))[0].reason).toBe(
      'card-tag-too-long',
    );
    expect(draftProblems(draft({ tags: ['ok', ''] }))[0].reason).toBe('card-tag-empty');
  });

  it('refuses a duplicate tag, naming it', () => {
    const problems = draftProblems(draft({ tags: ['old-god', 'old-god'] }));
    expect(problems).toHaveLength(1);
    expect(problems[0].reason).toBe('card-duplicate-tag');
    expect(problems[0].message).toContain('"old-god"');
  });

  it('reports every broken field at once rather than stopping at the first', () => {
    // The client still throws the first one (that is its old behaviour, kept exactly), but the
    // validator is able to tell a caller about all of them.
    const problems = draftProblems({
      name: say('守', 43),
      description: say('a', MAX_DESCRIPTION_BYTES + 1),
      tags: ['old-god', 'old-god'],
    });
    expect(problems.map((problem) => problem.field)).toEqual(['name', 'description', 'tags']);
  });
});

describe('cardLimits / sameDraftContent', () => {
  const card = {
    name: 'Ilya',
    epithet: 'the Quiet',
    description: 'A cartographer.',
    tags: ['cartographer', 'coast'],
    being_id: null,
    created_by: 'manual',
  };

  it('is true when the draft reproduces the card', () => {
    expect(
      sameDraftContent(card, {
        name: 'Ilya',
        epithet: 'the Quiet',
        description: 'A cartographer.',
        tags: ['cartographer', 'coast'],
        created_by: 'manual',
      }),
    ).toBe(true);
  });

  it('treats an absent epithet and an empty one as the same absence', () => {
    expect(
      sameDraftContent({ ...card, epithet: null }, { ...draft(), epithet: undefined, tags: ['cartographer', 'coast'] }),
    ).toBe(true);
  });

  it('is false when any field differs, including tag order', () => {
    const base = {
      name: 'Ilya',
      epithet: 'the Quiet',
      description: 'A cartographer.',
      created_by: 'manual' as const,
    };
    expect(sameDraftContent(card, { ...base, tags: ['cartographer', 'coast'] })).toBe(true);
    expect(sameDraftContent(card, { ...base, tags: ['coast', 'cartographer'] })).toBe(false);
    expect(sameDraftContent(card, { ...base, name: 'Ilva', tags: ['cartographer', 'coast'] })).toBe(
      false,
    );
    expect(
      sameDraftContent(card, { ...base, description: 'A cartographer', tags: ['cartographer', 'coast'] }),
    ).toBe(false);
  });

  it('counts a provenance or binding change as a different card, because the id hashes them', () => {
    // `character_card_id` frames created_by and a being_id presence flag
    // (crates/app-api/src/export/cards/schema.rs:516-536). Same sentences, new id, real second card —
    // so "unchanged" must be false or the pre-submit hint would be a lie.
    const same = { name: 'Ilya', epithet: 'the Quiet', description: 'A cartographer.', tags: ['cartographer', 'coast'] };
    expect(sameDraftContent(card, { ...same, created_by: 'manual' })).toBe(true);
    expect(sameDraftContent(card, { ...same, created_by: 'ai' })).toBe(false);
    expect(sameDraftContent({ ...card, being_id: 'being-7' }, { ...same, created_by: 'manual' })).toBe(
      false,
    );
    expect(
      sameDraftContent({ ...card, being_id: 'being-7' }, { ...same, created_by: 'manual', being_id: 'being-7' }),
    ).toBe(true);
  });
});
