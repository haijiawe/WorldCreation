/**
 * The card panel as a whole (JOB-0027, CAP-079).
 *
 * This is the test that answers the job's actual acceptance question: is the card text
 * **visible on the page**? Each test mounts the real panel over a stub client and asserts
 * on what a reader sees, in the five states the studio's pages share:
 *
 *   loading / empty / ready / error / backpressure
 *
 * The empty state is a claim ("this world has no cards") and the error state is a different
 * claim ("the cards could not be read"); the panel must never let one look like the other,
 * which is why both are pinned by test id and by copy.
 *
 * No Tauri bridge and no filesystem: the client is injected.
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import type {
  CardsClient,
  CharacterCardDraft,
  CharacterCardReport,
  CharacterCardSummary,
  CharacterCardView,
  CreateCardOptions,
} from './client';
import { CardsPanel, CARDS_EMPTY_TEXT } from './CardsPanel';

const WORLD_ID = '2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b';
const CARD_A = 'A'.repeat(32);
const CONTENT_HASH = '0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0';

const DESCRIPTION = 'A cartographer.\n\nMaps the coast  \nand the river.';

function summary(overrides: Partial<CharacterCardSummary> = {}): CharacterCardSummary {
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

function view(): CharacterCardView {
  return {
    card: {
      schema_version: 1,
      card_id: CARD_A,
      name: 'Ilya',
      epithet: 'the Quiet',
      description: DESCRIPTION,
      tags: ['cartographer'],
      being_id: null,
      created_by: 'manual',
    },
    report: {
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
    },
  };
}

/** A client whose list read never answers, so the loading state is observable. */
/**
 * The panel under test never creates a card, so its mocks refuse that call loudly.
 *
 * This exists because widening `CardsClient` with `createCard` broke five hand-written mocks at
 * once. A panel test that silently answered the create path would hide a wiring change, and a
 * panel that started creating cards should fail a test on purpose rather than by omission.
 */
function notUsedByCardsPanel(): Pick<CardsClient, 'createCard' | 'exportCard' | 'importCard'> {
  const refuse = (name: string) => () => {
    throw new Error(`CardsPanel must not call ${name}: that belongs to the create/transfer forms`);
  };
  return {
    createCard: refuse('createCard'),
    exportCard: refuse('exportCard'),
    importCard: refuse('importCard'),
  };
}

function pendingClient(): CardsClient {
  return {
    listCards: () => new Promise(() => {}),
    getCard: () => new Promise(() => {}),
    ...notUsedByCardsPanel(),
  };
}

function clientWithList(cards: readonly CharacterCardSummary[], views: Record<string, CharacterCardView> = {}): CardsClient {
  return {
    async listCards() {
      return {
        world_id: WORLD_ID,
        total: cards.length,
        unreadable: cards.filter((card) => !card.readable).length,
        cards: [...cards],
        correlation_id: 'studio-0042',
      };
    },
    async getCard({ cardId }) {
      const found = views[cardId];
      if (found === undefined) {
        throw {
          code: 'INVALID_ARGUMENT',
          message: `card ${cardId} is not stored in this world`,
          details: { reason: 'card-not-found' },
          correlation_id: 'studio-0042',
        };
      }
      return found;
    },
    ...notUsedByCardsPanel(),
  };
}

describe('CardsPanel / the five states', () => {
  it('renders the loading state while the list is in flight', () => {
    render(<CardsPanel client={pendingClient()} worldId={WORLD_ID} />);

    expect(screen.getByTestId('cards-loading').textContent).toContain('正在读取角色卡');
  });

  it('renders the empty state, and says the world has no cards', async () => {
    render(<CardsPanel client={clientWithList([])} worldId={WORLD_ID} />);

    await waitFor(() => expect(screen.getByTestId('cards-empty')).toBeTruthy());
    expect(screen.getByTestId('cards-empty').textContent).toContain(CARDS_EMPTY_TEXT);
    expect(CARDS_EMPTY_TEXT).toBe('这个世界还没有角色卡');
    // An empty list is not an error card and not a broken row.
    expect(screen.queryByTestId('cards-error')).toBeNull();
    expect(screen.queryByTestId('cards-rows')).toBeNull();
  });

  it('renders the ready state: the list, the scope note, and the card text on demand', async () => {
    render(
      <CardsPanel
        client={clientWithList([summary()], { [CARD_A]: view() })}
        worldId={WORLD_ID}
      />,
    );

    await waitFor(() => expect(screen.getByTestId('cards-list')).toBeTruthy());
    expect(screen.getByTestId('cards-list-summary').textContent).toContain('1 张角色卡');

    // The detail view starts empty: nothing is shown before the reader asks for it.
    expect(screen.getByTestId('cards-detail-idle')).toBeTruthy();
    expect(screen.queryByTestId('card-detail-description')).toBeNull();

    screen.getByTestId(`cards-select-${CARD_A}`).click();

    // The whole point of the job: the card's own text is now on the page, verbatim.
    await waitFor(() => expect(screen.getByTestId('card-detail-description')).toBeTruthy());
    expect(screen.getByTestId('card-detail-description').textContent).toBe(DESCRIPTION);
    expect(screen.getByTestId('card-detail-name').textContent).toBe('Ilya');
  });

  it('renders a read failure as an error card with its code, never as an empty world', async () => {
    render(
      <CardsPanel
        client={{
          async listCards() {
            throw {
              code: 'INVALID_ARGUMENT',
              message: 'the cards root is occupied by a file',
              details: { reason: 'not-a-directory' },
              correlation_id: 'studio-0042',
            };
          },
          getCard: () => new Promise(() => {}),
          ...notUsedByCardsPanel(),
        }}
        worldId={WORLD_ID}
      />,
    );

    await waitFor(() => expect(screen.getByTestId('cards-error')).toBeTruthy());
    expect(screen.getByTestId('cards-error-code').textContent).toBe('INVALID_ARGUMENT');
    expect(screen.getByTestId('cards-error-correlation').textContent).toBe('studio-0042');
    expect(screen.queryByTestId('cards-empty')).toBeNull();
  });

  it('renders backpressure as itself, and recovers on retry', async () => {
    let attempt = 0;
    const client: CardsClient = {
      ...notUsedByCardsPanel(),
      async listCards() {
        attempt += 1;
        if (attempt === 1) {
          throw {
            code: 'BACKPRESSURE',
            message: 'the sidecar queue is full',
            correlation_id: 'studio-7777',
          };
        }
        return {
          world_id: WORLD_ID,
          total: 1,
          unreadable: 0,
          cards: [summary()],
          correlation_id: 'studio-7777',
        };
      },
      async getCard() {
        return view();
      },
    };

    render(<CardsPanel client={client} worldId={WORLD_ID} />);

    await waitFor(() => expect(screen.getByTestId('cards-backpressure')).toBeTruthy());
    expect(screen.getByTestId('cards-backpressure-code').textContent).toBe('BACKPRESSURE');

    screen.getByTestId('cards-backpressure-retry').click();

    await waitFor(() => expect(screen.getByTestId('cards-list')).toBeTruthy());
    expect(attempt).toBe(2);
    expect(screen.queryByTestId('cards-backpressure')).toBeNull();
  });
});

describe('CardsPanel / the scope note', () => {
  it('says a card is an export artifact, not world state, in every state', async () => {
    render(<CardsPanel client={clientWithList([])} worldId={WORLD_ID} />);

    const note = screen.getByTestId('cards-scope-note');
    expect(note.textContent).toContain('卡片是导出物，不是世界状态。');
    expect(note.textContent).toContain('不参与模拟、不进存档');

    await waitFor(() => expect(screen.getByTestId('cards-empty')).toBeTruthy());
    // Still there while empty: the sentence is about what a card *is*, not about rows.
    expect(screen.getByTestId('cards-scope-note').textContent).toContain(
      '卡片是导出物，不是世界状态。',
    );
  });
});

describe('CardsPanel / a broken card inside an otherwise readable list', () => {
  it('shows the broken row marked, and the readable card can still be opened', async () => {
    const broken = summary({
      card_id: 'B'.repeat(32),
      readable: false,
      name: null,
      epithet: null,
      created_by: null,
      problem: 'card-document-invalid',
    });

    render(
      <CardsPanel
        client={clientWithList([summary(), broken], { [CARD_A]: view() })}
        worldId={WORLD_ID}
      />,
    );

    await waitFor(() => expect(screen.getByTestId('cards-list')).toBeTruthy());
    expect(screen.getByTestId('cards-list-summary').textContent).toContain('1 张读不出来');
    expect(screen.getByTestId(`cards-unreadable-${'B'.repeat(32)}`).textContent).toBe('读不出来');

    screen.getByTestId(`cards-select-${CARD_A}`).click();
    await waitFor(() => expect(screen.getByTestId('card-detail-description')).toBeTruthy());
  });

  it('renders a detail read failure with the not-found reason, not an empty card', async () => {
    // The list says the card exists but the detail read refuses: the card vanished between
    // the two reads, which is possible because they are two separate commands.
    render(<CardsPanel client={clientWithList([summary()])} worldId={WORLD_ID} />);

    await waitFor(() => expect(screen.getByTestId('cards-list')).toBeTruthy());
    screen.getByTestId(`cards-select-${CARD_A}`).click();

    await waitFor(() => expect(screen.getByTestId('cards-detail-error')).toBeTruthy());
    expect(screen.getByTestId('cards-detail-error-code').textContent).toBe('INVALID_ARGUMENT');
    expect(screen.queryByTestId('card-detail-description')).toBeNull();
  });
});

/**
 * A client that can read the list and the detail *and* write a card, so the forge flow can be
 * followed from the panel rather than only inside `CardEditForm`.
 *
 * Not built by spreading `notUsedByCardsPanel()`: that helper's `createCard` throws on purpose, and
 * an override spread on top of it is exactly the shape that stops recording if the order is wrong.
 * This is a whole client literal, and the draft is recorded before the scripted host answers.
 */
function clientThatWrites(create: (options: CreateCardOptions) => Promise<CharacterCardReport>): {
  readonly client: CardsClient;
  readonly drafts: CharacterCardDraft[];
  readonly reads: () => number;
} {
  const drafts: CharacterCardDraft[] = [];
  let listReads = 0;
  const client: CardsClient = {
    async listCards() {
      listReads += 1;
      return {
        world_id: WORLD_ID,
        total: 1,
        unreadable: 0,
        cards: [summary()],
        correlation_id: 'studio-0042',
      };
    },
    async getCard() {
      return view();
    },
    async createCard(options) {
      drafts.push(options.draft);
      return await create(options);
    },
    async exportCard() {
      throw new Error('CardsPanel must not export: that belongs to the transfer form');
    },
    async importCard() {
      throw new Error('CardsPanel must not import: that belongs to the transfer form');
    },
  };
  return { client, drafts, reads: () => listReads };
}

function forgedReport(cardId: string): CharacterCardReport {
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
  };
}

describe('CardsPanel / editing and deleting a card', () => {
  it('offers the forge entry point in the ready state, disabled until a card is loaded', async () => {
    render(<CardsPanel client={clientWithList([summary()], { [CARD_A]: view() })} worldId={WORLD_ID} />);

    await waitFor(() => expect(screen.getByTestId('cards-admin')).toBeTruthy());

    // The panel does not pretend there is an in-place edit: it says what the operation really is.
    const note = screen.getByTestId('cards-admin-note').textContent ?? '';
    expect(note).toContain('没有就地编辑');
    expect(note).toContain('旧卡留在原处');

    // Nothing is loaded yet, so there is nothing to forge from — and the panel says why.
    expect((screen.getByTestId('cards-forge-start') as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByTestId('cards-forge-hint').textContent).toContain('选一张能读出来的卡');
  });

  it('opens the forge form on the selected card, seeded with that card’s own text', async () => {
    render(<CardsPanel client={clientWithList([summary()], { [CARD_A]: view() })} worldId={WORLD_ID} />);

    await waitFor(() => expect(screen.getByTestId('cards-list')).toBeTruthy());
    screen.getByTestId(`cards-select-${CARD_A}`).click();
    await waitFor(() => expect(screen.getByTestId('card-detail-description')).toBeTruthy());

    const start = screen.getByTestId('cards-forge-start') as HTMLButtonElement;
    expect(start.disabled).toBe(false);
    fireEvent.click(start);

    expect(screen.getByTestId('card-edit-form')).toBeTruthy();
    expect((screen.getByTestId('card-edit-name') as HTMLInputElement).value).toBe('Ilya');
    expect((screen.getByTestId('card-edit-description') as HTMLTextAreaElement).value).toBe(
      DESCRIPTION,
    );
    // The seeded form names the card it came from, before anything is written.
    expect(screen.getByTestId('card-edit-source-id').textContent).toBe(CARD_A);
  });

  it('shows the delete control disabled, pointing at the selected card’s directory', async () => {
    render(<CardsPanel client={clientWithList([summary()], { [CARD_A]: view() })} worldId={WORLD_ID} />);

    await waitFor(() => expect(screen.getByTestId('cards-list')).toBeTruthy());
    screen.getByTestId(`cards-select-${CARD_A}`).click();
    await waitFor(() => expect(screen.getByTestId('card-detail-description')).toBeTruthy());

    expect((screen.getByTestId('card-delete-button') as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByTestId('card-delete-reason').textContent).toContain('delete_character_card');
    expect(screen.getByTestId('card-delete-directory').textContent).toBe(
      `worlds/${WORLD_ID}/cards/character-${CARD_A}/`,
    );
  });

  it('forges a new card from the panel and re-reads the list from the host', async () => {
    const scripted = clientThatWrites(async () => forgedReport('B'.repeat(32)));
    render(<CardsPanel client={scripted.client} worldId={WORLD_ID} />);

    await waitFor(() => expect(screen.getByTestId('cards-list')).toBeTruthy());
    screen.getByTestId(`cards-select-${CARD_A}`).click();
    await waitFor(() => expect(screen.getByTestId('card-detail-description')).toBeTruthy());
    fireEvent.click(screen.getByTestId('cards-forge-start'));

    fireEvent.change(screen.getByTestId('card-edit-description'), {
      target: { value: 'One who maps the coast, and the river too.' },
    });
    fireEvent.submit(screen.getByTestId('card-edit-form'));

    await waitFor(() => expect(screen.getByTestId('card-edit-done')).toBeTruthy());

    // One write, through the panel's client, from the seeded card with the edited text.
    expect(scripted.drafts).toHaveLength(1);
    expect(scripted.drafts[0].name).toBe('Ilya');
    expect(scripted.drafts[0].description).toBe('One who maps the coast, and the river too.');

    // The two ids are on the page together: that is what explains the second card.
    expect(screen.getByTestId('card-edit-old-id').textContent).toBe(CARD_A);
    expect(screen.getByTestId('card-edit-new-id').textContent).toBe('B'.repeat(32));

    // The list is re-read from the host rather than patched locally: the panel never invents a row.
    await waitFor(() => expect(scripted.reads()).toBeGreaterThan(1));
  });

  it('closes the forge form on cancel, leaving the card untouched', async () => {
    const scripted = clientThatWrites(async () => forgedReport('B'.repeat(32)));
    render(<CardsPanel client={scripted.client} worldId={WORLD_ID} />);

    await waitFor(() => expect(screen.getByTestId('cards-list')).toBeTruthy());
    screen.getByTestId(`cards-select-${CARD_A}`).click();
    await waitFor(() => expect(screen.getByTestId('card-detail-description')).toBeTruthy());
    fireEvent.click(screen.getByTestId('cards-forge-start'));
    expect(screen.getByTestId('card-edit-form')).toBeTruthy();

    fireEvent.click(screen.getByTestId('card-edit-cancel'));

    expect(screen.queryByTestId('card-edit-form')).toBeNull();
    expect(scripted.drafts).toHaveLength(0);
  });
});

describe('CardsPanel / the gallery and its detail drawer', () => {
  it('starts with the drawer closed, and the list still on the page', async () => {
    render(<CardsPanel client={clientWithList([summary()], { [CARD_A]: view() })} worldId={WORLD_ID} />);

    await waitFor(() => expect(screen.getByTestId('cards-gallery')).toBeTruthy());

    // 画廊标题与列表在左边，抽屉关着：这是“画廊 + 抽屉”，不是“列表换成一屏详情”。
    expect(screen.getByTestId('cards-gallery-title').textContent).toContain('卡片画廊');
    expect(screen.getByTestId('cards-list')).toBeTruthy();
    expect(screen.getByTestId('cards-drawer').getAttribute('data-open')).toBe('false');
    expect(screen.getByTestId('cards-drawer-hint').textContent).toContain('抽屉关着');
    expect(screen.getByTestId('cards-detail-idle')).toBeTruthy();
  });

  it('opens the drawer from the list and closes it back to the idle state', async () => {
    render(<CardsPanel client={clientWithList([summary()], { [CARD_A]: view() })} worldId={WORLD_ID} />);

    await waitFor(() => expect(screen.getByTestId('cards-list')).toBeTruthy());
    screen.getByTestId(`cards-select-${CARD_A}`).click();

    await waitFor(() => expect(screen.getByTestId('card-detail-description')).toBeTruthy());
    expect(screen.getByTestId('cards-drawer').getAttribute('data-open')).toBe('true');
    expect(screen.getByTestId('cards-drawer-hint').textContent).toContain('抽屉开着');

    fireEvent.click(screen.getByTestId('cards-drawer-close'));

    // 收起不是“把抽屉变暗然后忘了正文”：选中被清掉，detail 回到 idle，列表还在。
    await waitFor(() => expect(screen.getByTestId('cards-detail-idle')).toBeTruthy());
    expect(screen.getByTestId('cards-drawer').getAttribute('data-open')).toBe('false');
    expect(screen.getByTestId('cards-list')).toBeTruthy();
    expect(screen.queryByTestId('card-detail')).toBeNull();
  });

  it('keeps the drawer shut while the list is still loading', async () => {
    render(<CardsPanel client={pendingClient()} worldId={WORLD_ID} />);

    // loading 状态下没有 cards-ready，也就没有抽屉可开：面板不能先摆一个空抽屉。
    expect(screen.queryByTestId('cards-drawer')).toBeNull();
  });
});
