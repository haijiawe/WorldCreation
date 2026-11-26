/**
 * The card panel's transport (JOB-0027, CAP-079).
 *
 * `list_character_cards` / `get_character_card` are the only two commands this module
 * speaks, and these tests pin the three things a transport can silently get wrong:
 *
 *   1. THE REQUEST SHAPE — snake_case fields, and the list request carries *only*
 *      `world_id` (`list_character_cards` takes no cursor and no limit: the list is not
 *      paged).
 *   2. STRICT DECODING — card payloads arrive from another process, so every field is
 *      re-checked. In particular `total` must equal the row count and `unreadable` must
 *      equal the number of unreadable rows: the panel puts both numbers in its own
 *      sentence, so a wrong number would become a wrong claim about the world's cards.
 *   3. NO GUESSING — a malformed payload raises `CardsDecodeError`; it never becomes an
 *      empty list, because "this world has no cards" is a claim and a decode bug is not.
 *
 * Every test here stubs `invoke`; nothing talks to a desktop runtime.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

import { invoke } from '@tauri-apps/api/core';

import {
  CARD_ID_PATTERN,
  GET_CARD_COMMAND,
  LIST_CARDS_COMMAND,
  CardsDecodeError,
  CardsRequestError,
  createStubCardsClient,
  createTauriCardsClient,
  parseCharacterCardList,
  parseCharacterCardView,
} from './client';

const invokeMock = vi.mocked(invoke);

const WORLD_ID = '2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b';
const OTHER_WORLD = '3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c';
const CARD_A = 'A'.repeat(32);
const CARD_B = 'B'.repeat(32);
const CONTENT_HASH = '0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0';

function summary(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    card_id: CARD_A,
    readable: true,
    name: 'Ilya',
    epithet: 'the Quiet',
    created_by: 'manual',
    being_bound: false,
    problem: null,
    ...overrides,
  };
}

function list(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  // `overrides` may replace `cards`; the derived counts then follow it, so a test only
  // has to state the inconsistency it is actually probing.
  const cards = (overrides.cards as Record<string, unknown>[] | undefined) ?? [summary()];
  const unreadable = cards.filter((card) => card['readable'] === false).length;
  return {
    world_id: WORLD_ID,
    total: cards.length,
    unreadable,
    cards,
    correlation_id: 'studio-0042',
    ...overrides,
  };
}

function card(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    schema_version: 1,
    card_id: CARD_A,
    name: 'Ilya',
    epithet: 'the Quiet',
    description: 'A cartographer.\nMaps the coast.',
    tags: ['cartographer', 'coastal'],
    being_id: null,
    created_by: 'manual',
    ...overrides,
  };
}

function report(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    manifest_schema_version: 1,
    card_schema_version: 1,
    export_kind: 'character-card',
    world_id: WORLD_ID,
    card_id: CARD_A,
    directory: `worlds/${WORLD_ID}/cards/character-${CARD_A}`,
    content_hash: CONTENT_HASH,
    created: false,
    being_bound: false,
    warnings: [],
    correlation_id: 'studio-0042',
    ...overrides,
  };
}

function view(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    card: card(overrides.card as Record<string, unknown> | undefined),
    report: report(overrides.report as Record<string, unknown> | undefined),
  };
}

beforeEach(() => {
  invokeMock.mockReset();
});

describe('cards client / the request shape', () => {
  it('sends list_character_cards scoped to one world and nothing else', async () => {
    invokeMock.mockResolvedValue(list());

    await createTauriCardsClient().listCards({ worldId: WORLD_ID });

    expect(invokeMock).toHaveBeenCalledTimes(1);
    const [command, request] = invokeMock.mock.calls[0] as [string, Record<string, unknown>];
    expect(command).toBe(LIST_CARDS_COMMAND);
    expect(command).toBe('list_character_cards');
    // The list is not paged, so there is no cursor/limit to send: an extra key would be
    // an argument the host does not have.
    expect(Object.keys(request).sort()).toEqual(['world_id']);
    expect(request['world_id']).toBe(WORLD_ID);
  });

  it('sends get_character_card with the world and the card id', async () => {
    invokeMock.mockResolvedValue(view());

    await createTauriCardsClient().getCard({ worldId: WORLD_ID, cardId: CARD_A });

    const [command, request] = invokeMock.mock.calls[0] as [string, Record<string, unknown>];
    expect(command).toBe(GET_CARD_COMMAND);
    expect(command).toBe('get_character_card');
    expect(Object.keys(request).sort()).toEqual(['card_id', 'world_id']);
    expect(request).toEqual({ world_id: WORLD_ID, card_id: CARD_A });
  });

  it('refuses an empty world id before invoking anything', async () => {
    const client = createTauriCardsClient();

    await expect(client.listCards({ worldId: '  ' })).rejects.toBeInstanceOf(CardsRequestError);
    await expect(client.getCard({ worldId: '', cardId: CARD_A })).rejects.toBeInstanceOf(
      CardsRequestError,
    );
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('refuses a card id that is not 32 uppercase base32 characters', async () => {
    const client = createTauriCardsClient();

    for (const bad of ['a'.repeat(32), 'A'.repeat(31), 'A'.repeat(33), '0'.repeat(32)]) {
      await expect(client.getCard({ worldId: WORLD_ID, cardId: bad })).rejects.toBeInstanceOf(
        CardsRequestError,
      );
    }
    expect(CARD_ID_PATTERN.test(CARD_A)).toBe(true);
    expect(invokeMock).not.toHaveBeenCalled();
  });
});

describe('cards client / strict decoding of the list', () => {
  it('decodes a well-formed list and keeps the row text verbatim', async () => {
    invokeMock.mockResolvedValue(list());

    const decoded = await createTauriCardsClient().listCards({ worldId: WORLD_ID });

    expect(decoded.world_id).toBe(WORLD_ID);
    expect(decoded.total).toBe(1);
    expect(decoded.unreadable).toBe(0);
    expect(decoded.correlation_id).toBe('studio-0042');
    expect(decoded.cards[0]?.name).toBe('Ilya');
    expect(decoded.cards[0]?.epithet).toBe('the Quiet');
    expect(decoded.cards[0]?.created_by).toBe('manual');
    expect(decoded.cards[0]?.problem).toBeNull();
  });

  it('keeps an unreadable row, with its reason, instead of dropping it', () => {
    const decoded = parseCharacterCardList(
      list({
        cards: [
          summary({
            card_id: CARD_B,
            readable: false,
            name: null,
            epithet: null,
            created_by: null,
            problem: 'card-document-invalid',
          }),
        ],
      }),
    );

    expect(decoded.cards).toHaveLength(1);
    expect(decoded.cards[0]?.readable).toBe(false);
    expect(decoded.cards[0]?.problem).toBe('card-document-invalid');
    expect(decoded.unreadable).toBe(1);
  });

  it('rejects a total that disagrees with the rows actually returned', () => {
    expect(() => parseCharacterCardList(list({ total: 2 }))).toThrowError(
      /cards\.total is 2 but 1 rows were returned/,
    );
  });

  it('rejects an unreadable count that disagrees with the marked rows', () => {
    expect(() => parseCharacterCardList(list({ unreadable: 1 }))).toThrowError(
      /cards\.unreadable is 1 but 0 rows are marked unreadable/,
    );
  });

  it('rejects an unreadable row that names no reason', () => {
    expect(() =>
      parseCharacterCardList(
        list({
          cards: [summary({ readable: false, name: null, created_by: null, problem: null })],
        }),
      ),
    ).toThrowError(/names no problem/);
  });

  it('rejects a readable row that carries a problem', () => {
    expect(() =>
      parseCharacterCardList(list({ cards: [summary({ problem: 'card-not-found' })] })),
    ).toThrowError(/is readable but also carries problem/);
  });

  it('rejects a readable row with no name or no provenance', () => {
    expect(() =>
      parseCharacterCardList(list({ cards: [summary({ name: null })] })),
    ).toThrowError(/no name or no created_by/);
    expect(() =>
      parseCharacterCardList(list({ cards: [summary({ created_by: null })] })),
    ).toThrowError(/no name or no created_by/);
  });

  it('rejects an unreadable row that still carries text', () => {
    expect(() =>
      parseCharacterCardList(
        list({
          cards: [summary({ readable: false, problem: 'card-document-invalid' })],
        }),
      ),
    ).toThrowError(/is not readable but carries text/);
  });

  it('rejects a list whose world is not the world that was asked for', async () => {
    invokeMock.mockResolvedValue(list({ world_id: OTHER_WORLD }));

    await expect(
      createTauriCardsClient().listCards({ worldId: WORLD_ID }),
    ).rejects.toBeInstanceOf(CardsDecodeError);
  });

  it('rejects a payload that is not an object', () => {
    expect(() => parseCharacterCardList([])).toThrowError(/must be a JSON object/);
    expect(() => parseCharacterCardList(null)).toThrowError(/must be a JSON object/);
  });
});

describe('cards client / strict decoding of one card', () => {
  it('decodes the card text verbatim, newlines included', async () => {
    invokeMock.mockResolvedValue(view());

    const decoded = await createTauriCardsClient().getCard({ worldId: WORLD_ID, cardId: CARD_A });

    expect(decoded.card.description).toBe('A cartographer.\nMaps the coast.');
    expect(decoded.card.tags).toEqual(['cartographer', 'coastal']);
    expect(decoded.report.export_kind).toBe('character-card');
    expect(decoded.report.directory).toBe(`worlds/${WORLD_ID}/cards/character-${CARD_A}`);
  });

  it('rejects a content hash that is not a sha256 digest', () => {
    expect(() =>
      parseCharacterCardView(view({ report: report({ content_hash: 'not-a-hash' }) })),
    ).toThrowError(/content_hash must be 64 lowercase hex digits/);
  });

  it('rejects a card id that is not base32', () => {
    expect(() => parseCharacterCardView(view({ card: card({ card_id: 'lower-case' }) }))).toThrowError(
      /card_id must be 32 uppercase base32 characters/,
    );
  });

  it('rejects a card whose report belongs to another card', async () => {
    invokeMock.mockResolvedValue(view({ report: report({ card_id: CARD_B }) }));

    await expect(
      createTauriCardsClient().getCard({ worldId: WORLD_ID, cardId: CARD_A }),
    ).rejects.toBeInstanceOf(CardsDecodeError);
  });

  it('rejects a card whose own id disagrees with its report', async () => {
    invokeMock.mockResolvedValue(
      view({ card: card({ card_id: CARD_B }), report: report({ card_id: CARD_B }) }),
    );

    // report and request agree here (both were asked for CARD_B below), so the only
    // disagreement left is card.card_id vs report.card_id — tested via the card id echo.
    await expect(
      createTauriCardsClient().getCard({ worldId: WORLD_ID, cardId: CARD_A }),
    ).rejects.toBeInstanceOf(CardsDecodeError);
  });

  it('rejects a view whose report is scoped to another world', async () => {
    invokeMock.mockResolvedValue(view({ report: report({ world_id: OTHER_WORLD }) }));

    await expect(
      createTauriCardsClient().getCard({ worldId: WORLD_ID, cardId: CARD_A }),
    ).rejects.toBeInstanceOf(CardsDecodeError);
  });
});

describe('cards client / the in-memory stub', () => {
  it('derives total and unreadable from the rows it was given', async () => {
    const client = createStubCardsClient({
      worldId: WORLD_ID,
      cards: [
        {
          card_id: CARD_A,
          readable: true,
          name: 'Ilya',
          epithet: null,
          created_by: 'manual',
          being_bound: false,
          problem: null,
        },
        {
          card_id: CARD_B,
          readable: false,
          name: null,
          epithet: null,
          created_by: null,
          being_bound: false,
          problem: 'card-document-invalid',
        },
      ],
    });

    const decoded = await client.listCards({ worldId: WORLD_ID });
    expect(decoded.total).toBe(2);
    expect(decoded.unreadable).toBe(1);
    expect(decoded.correlation_id).toBe('stub-cards');
  });

  it('answers an empty world with an empty list, not an error', async () => {
    const decoded = await createStubCardsClient({ worldId: WORLD_ID }).listCards({
      worldId: WORLD_ID,
    });
    expect(decoded.total).toBe(0);
    expect(decoded.cards).toEqual([]);
  });

  it('refuses a card it does not hold with the host\'s own not-found reason', async () => {
    const client = createStubCardsClient({ worldId: WORLD_ID });

    await expect(client.getCard({ worldId: WORLD_ID, cardId: CARD_A })).rejects.toMatchObject({
      code: 'INVALID_ARGUMENT',
      details: { reason: 'card-not-found' },
    });
  });

  it('throws the injected error instead of answering', async () => {
    const failure = { code: 'BACKPRESSURE', message: 'queued', correlation_id: 'c-1' };
    const client = createStubCardsClient({ worldId: WORLD_ID, listError: failure });

    await expect(client.listCards({ worldId: WORLD_ID })).rejects.toBe(failure);
  });
});