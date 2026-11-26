/**
 * The forge form: "edit" a content-addressed card, which means writing a second one.
 *
 * These tests are about the two sentences that make this honest rather than about the write path:
 *
 *   * before the submit, the form says the result is a **new** card and that the old one stays;
 *   * after the submit, it shows the old id next to the new id, so "why are there two cards now?"
 *     is answered on the page. And when the content did not change, the ids are equal and the form
 *     says no card was added — the one case where "success" would be a lie.
 *
 * The client is injected and nothing touches a Tauri bridge. The fake host records every draft
 * *before* it answers and never spreads over a real client, which is the safe side of the trap
 * recorded in this repo (a double that spreads after installing its override stops recording).
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import type {
  CardsClient,
  CharacterCard,
  CharacterCardDraft,
  CharacterCardReport,
  CreateCardOptions,
} from './client';
import { MAX_EPITHET_BYTES, MAX_NAME_BYTES } from './cardLimits';
import { CardEditForm } from './CardEditForm';

const WORLD_ID = '2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b';
const CARD_OLD = 'A'.repeat(32);
const CARD_NEW = 'B'.repeat(32);
const CONTENT_HASH = '0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0';

function card(overrides: Partial<CharacterCard> = {}): CharacterCard {
  return {
    schema_version: 1,
    card_id: CARD_OLD,
    name: 'Ilya',
    epithet: 'the Quiet',
    description: 'One who maps the coast.',
    tags: ['cartographer', 'coast'],
    being_id: null,
    created_by: 'manual',
    ...overrides,
  };
}

function report(cardId: string, overrides: Partial<CharacterCardReport> = {}): CharacterCardReport {
  return {
    manifest_schema_version: 1,
    card_schema_version: 1,
    export_kind: 'character-card',
    world_id: WORLD_ID,
    card_id: cardId,
    directory: `worlds/${WORLD_ID}/cards/character-${cardId}`,
    content_hash: CONTENT_HASH,
    created: true,
    being_bound: false,
    warnings: [],
    correlation_id: 'studio-0042',
    ...overrides,
  };
}

interface Host {
  readonly client: CardsClient;
  /** Every draft handed to `createCard`, in call order. */
  readonly drafts: CharacterCardDraft[];
}

/** A CardsClient whose four other commands refuse loudly and whose create is scripted. */
function host(create: (options: CreateCardOptions) => Promise<CharacterCardReport>): Host {
  const drafts: CharacterCardDraft[] = [];
  const refuse = (name: string) => async () => {
    throw new Error(`CardEditForm must not call ${name}: it only writes a new card`);
  };
  const client: CardsClient = {
    listCards: refuse('listCards'),
    getCard: refuse('getCard'),
    async createCard(options) {
      // Record before delegating: this is the fake host, so "the host saw this draft" is the fact
      // under test even when the host then refuses it.
      drafts.push(options.draft);
      return await create(options);
    },
    exportCard: refuse('exportCard'),
    importCard: refuse('importCard'),
  };
  return { client, drafts };
}

function value(testId: string): string {
  return (screen.getByTestId(testId) as HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement)
    .value;
}

function type(testId: string, text: string): void {
  fireEvent.change(screen.getByTestId(testId), { target: { value: text } });
}

function submit(): void {
  fireEvent.submit(screen.getByTestId('card-edit-form'));
}

function renderForm(overrides: {
  readonly client: CardsClient;
  readonly card?: CharacterCard;
  readonly onForged?: (answered: CharacterCardReport) => void;
  readonly onCancel?: () => void;
}) {
  const onForged = overrides.onForged ?? (() => {});
  const onCancel = overrides.onCancel ?? (() => {});
  render(
    <CardEditForm
      client={overrides.client}
      worldId={WORLD_ID}
      card={overrides.card ?? card()}
      onForged={onForged}
      onCancel={onCancel}
    />,
  );
}

describe('CardEditForm / it is a forge, and it says so', () => {
  it('loads the existing card into the fields', () => {
    renderForm({ client: host(async () => report(CARD_NEW)).client });

    expect(value('card-edit-name')).toBe('Ilya');
    expect(value('card-edit-epithet')).toBe('the Quiet');
    expect(value('card-edit-description')).toBe('One who maps the coast.');
    expect(value('card-edit-tags')).toBe('cartographer, coast');
    expect(value('card-edit-created-by')).toBe('manual');
  });

  it('states that submitting produces a new card and leaves the old one in place', () => {
    renderForm({ client: host(async () => report(CARD_NEW)).client });

    const note = screen.getByTestId('card-edit-note').textContent ?? '';
    expect(note).toContain('不是就地编辑');
    expect(note).toContain('是另一张卡');
    expect(note).toContain('旧卡原样留在原处');
    // The card being forged from is named up front, not only after the write.
    expect(screen.getByTestId('card-edit-source-id').textContent).toBe(CARD_OLD);
  });

  it('labels the submit button as writing a new card', () => {
    renderForm({ client: host(async () => report(CARD_NEW)).client });

    expect(screen.getByTestId('card-edit-submit').textContent).toBe('写入新卡');
  });

  it('warns before the submit that an untouched form would write the same card again', () => {
    renderForm({ client: host(async () => report(CARD_OLD, { created: false })).client });

    const hint = screen.getByTestId('card-edit-unchanged');
    // The point of the sentence: a content-addressed id means "save" on an untouched card cannot
    // produce a second one, so the user is told before the round trip rather than after it.
    expect(hint.textContent).toContain('同一张卡');
    expect(hint.textContent).toContain('不会多出一条');
    expect(hint.textContent).toContain('改一个字段才会出现第二张卡');
  });

  it('drops that warning once a field really changes, but not for respaced tags', () => {
    renderForm({ client: host(async () => report(CARD_NEW)).client });

    // Tag punctuation and spacing are normalised into the same list, so the draft is still the
    // old card and the warning still applies.
    type('card-edit-tags', 'cartographer,coast');
    expect(screen.queryByTestId('card-edit-unchanged')).toBeTruthy();

    type('card-edit-name', 'Ilva');
    expect(screen.queryByTestId('card-edit-unchanged')).toBeNull();
  });
});

describe('CardEditForm / the write', () => {
  it('submits the edited fields as a new draft and shows the old id next to the new one', async () => {
    const onForged = vi.fn();
    const scripted = host(async () => report(CARD_NEW));
    renderForm({ client: scripted.client, card: card({ being_id: null }), onForged });

    type('card-edit-name', 'Ilva');
    type('card-edit-tags', 'cartographer, coast');
    submit();

    await waitFor(() => expect(screen.getByTestId('card-edit-done')).toBeTruthy());

    expect(scripted.drafts).toHaveLength(1);
    expect(scripted.drafts[0].name).toBe('Ilva');
    expect(scripted.drafts[0].epithet).toBe('the Quiet');
    expect(scripted.drafts[0].description).toBe('One who maps the coast.');
    expect(scripted.drafts[0].tags).toEqual(['cartographer', 'coast']);
    expect(scripted.drafts[0].created_by).toBe('manual');

    // The requirement: the two ids are side by side, so the reader can see why two cards exist.
    expect(screen.getByTestId('card-edit-old-id').textContent).toBe(CARD_OLD);
    expect(screen.getByTestId('card-edit-new-id').textContent).toBe(CARD_NEW);
    expect(screen.getByTestId('card-edit-verdict').textContent).toContain('两条');
    expect(screen.getByTestId('card-edit-done-directory').textContent).toContain(
      `character-${CARD_NEW}`,
    );

    expect(onForged).toHaveBeenCalledTimes(1);
    expect(onForged.mock.calls[0][0].card_id).toBe(CARD_NEW);
  });

  it('says no card was added when the content did not change', async () => {
    // A content-addressed id means an unchanged draft finds the same artifact: the host reports
    // `created: false` and the same id. Claiming a write there would be a lie.
    const onForged = vi.fn();
    const scripted = host(async () => report(CARD_OLD, { created: false }));
    renderForm({ client: scripted.client, onForged });

    submit();

    await waitFor(() => expect(screen.getByTestId('card-edit-done')).toBeTruthy());

    expect(screen.getByTestId('card-edit-old-id').textContent).toBe(CARD_OLD);
    expect(screen.getByTestId('card-edit-new-id').textContent).toBe(CARD_OLD);

    const verdict = screen.getByTestId('card-edit-verdict');
    expect(verdict.textContent).toContain('没有新增');
    expect(verdict.textContent).not.toContain('已写入');
    expect(verdict.getAttribute('data-created')).toBe('false');
    expect(onForged).toHaveBeenCalledTimes(1);
  });

  it('drops a duplicate tag the field produced, rather than earning a host refusal', async () => {
    const scripted = host(async () => report(CARD_NEW));
    renderForm({ client: scripted.client });

    type('card-edit-tags', 'coast, river, coast');
    submit();

    await waitFor(() => expect(screen.getByTestId('card-edit-done')).toBeTruthy());
    expect(scripted.drafts[0].tags).toEqual(['coast', 'river']);
  });

  it('shows the host refusal and shows no result block', async () => {
    const onForged = vi.fn();
    const scripted = host(async () => {
      throw {
        code: 'INVALID_ARGUMENT',
        message: 'the card text carries a control character',
        details: { reason: 'card-control-character' },
        correlation_id: 'studio-0042',
      };
    });
    renderForm({ client: scripted.client, onForged });

    type('card-edit-name', 'Ilya\u0007');
    submit();

    await waitFor(() => expect(screen.getByTestId('card-edit-error')).toBeTruthy());
    expect(screen.getByTestId('card-edit-error').textContent).toContain('card-control-character');
    expect(screen.queryByTestId('card-edit-done')).toBeNull();
    expect(onForged).not.toHaveBeenCalled();
  });
});

describe('CardEditForm / the binding it does not edit', () => {
  it('carries the old card’s being_id through the new draft, and says so', async () => {
    const scripted = host(async () => report(CARD_NEW, { being_bound: true }));
    renderForm({ client: scripted.client, card: card({ being_id: 'being-7' }) });

    expect(screen.getByTestId('card-edit-being-note').textContent).toContain('being-7');

    submit();

    await waitFor(() => expect(screen.getByTestId('card-edit-done')).toBeTruthy());
    expect(scripted.drafts[0].being_id).toBe('being-7');
  });

  it('sends no being_id for an unbound card, and shows no binding note', async () => {
    const scripted = host(async () => report(CARD_NEW));
    renderForm({ client: scripted.client, card: card({ being_id: null }) });

    expect(screen.queryByTestId('card-edit-being-note')).toBeNull();

    submit();

    await waitFor(() => expect(screen.getByTestId('card-edit-done')).toBeTruthy());
    expect(scripted.drafts[0].being_id).toBeUndefined();
  });
});

describe('CardEditForm / provenance and limits come from the shared sources', () => {
  it('explains that a values-derived provenance cannot be carried into the draft', () => {
    renderForm({ client: host(async () => report(CARD_NEW)).client, card: card({ created_by: 'values' }) });

    const note = screen.getByTestId('card-edit-provenance-note').textContent ?? '';
    expect(note).toContain('由世界派生');
    expect(note).toContain('新卡的来源');
    // `values` is not a draft word, so the chooser starts at a word the host accepts.
    expect(value('card-edit-created-by')).toBe('manual');
  });

  it('takes maxLength from the shared limit rather than a literal', () => {
    renderForm({ client: host(async () => report(CARD_NEW)).client });

    expect((screen.getByTestId('card-edit-name') as HTMLInputElement).maxLength).toBe(
      MAX_NAME_BYTES,
    );
    expect((screen.getByTestId('card-edit-epithet') as HTMLInputElement).maxLength).toBe(
      MAX_EPITHET_BYTES,
    );
  });

  it('counts the name in UTF-8 bytes, so a 43-character CJK name reads as 129', () => {
    renderForm({ client: host(async () => report(CARD_NEW)).client });

    type('card-edit-name', '守'.repeat(43));

    const counter = screen.getByTestId('card-edit-name-bytes');
    expect(counter.textContent).toBe(`129/${MAX_NAME_BYTES} 字节`);
    expect(counter.getAttribute('data-over')).toBe('true');
  });
});

describe('CardEditForm / cancelling', () => {
  it('cancels without writing anything', () => {
    const onCancel = vi.fn();
    const scripted = host(async () => report(CARD_NEW));
    renderForm({ client: scripted.client, onCancel });

    fireEvent.click(screen.getByTestId('card-edit-cancel'));

    expect(onCancel).toHaveBeenCalledTimes(1);
    expect(scripted.drafts).toHaveLength(0);
  });
});
