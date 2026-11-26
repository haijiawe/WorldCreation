/**
 * Behaviour of the Studio world page under the five-state contract from
 * `docs/07-studio-ui-and-projection.md` §3, plus the world entry point and
 * pagination rules from JOB-0004 §5.3: `list_worlds` runs first and decides
 * which world the page is scoped to, every `projection_query` carries that
 * `world_id`, `next_cursor` is echoed verbatim, `reset: true` replaces rows, and
 * u64 fields stay decimal strings end to end.
 *
 * Row and envelope fixtures come from the generated DTOs, so a shape drift on the
 * contract side fails to compile here instead of quietly rendering blanks.
 *
 * Every test injects a `WorldProjectionClient`; nothing here mocks Tauri or the
 * network, which is exactly the point of the adapter layer.
 */
import type {
  BeingRow,
  EventRow,
  ProjectionRow,
  ProjectionView,
  WorldOverviewRow,
  WorldSummary,
} from '@worldcreation/contracts';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import type {
  ProjectionPageOf,
  ProjectionQueryOptions,
  WorldProjectionClient,
} from '../projection/client';
import type { AiStatusClient } from '../ai/client';
import type { AiStatus } from '../ai/status';
import { createMockNarrativeClient, type NarrativeClient, type NarrativeRow } from '../narrative/client';
import type { CardsClient, CharacterCardSummary, CharacterCardView } from '../cards/client';
import { createStubCardsClient } from '../cards/client';
import { createStubGrowthClient, type GrowthClient } from '../growth/client';
import { growthReportWithRecords } from '../growth/fixtures';
import { WorldPage } from './WorldPage';

type OverviewQuery = (options: ProjectionQueryOptions) => Promise<ProjectionPageOf<WorldOverviewRow>>;
type BeingQuery = (options: ProjectionQueryOptions) => Promise<ProjectionPageOf<BeingRow>>;
type EventQuery = (options: ProjectionQueryOptions) => Promise<ProjectionPageOf<EventRow>>;

/** 2^53 + 1: `Number` would round this to 9007199254740992. */
const BIG_TICK = '9007199254740993';
const BIG_REVISION = '9007199254740995';

/** 32-char lowercase hex, the wire format of a world id. */
const WORLD_ID = '0123456789abcdef0123456789abcdef';
const OTHER_WORLD_ID = 'fedcba9876543210fedcba9876543210';
/** 26-char uppercase base32, the wire format of entity ids. */
const BEING_A = 'CPTAAAAAAAAAAAAAAAAAAAAAAA';
const BEING_B = 'CPTBBBBBBBBBBBBBBBBBBBBBBB';
const BEING_C = 'CPTCCCCCCCCCCCCCCCCCCCCCCC';
const LOCATION_A = 'LOCAAAAAAAAAAAAAAAAAAAAAAA';
const LOCATION_B = 'LOCBBBBBBBBBBBBBBBBBBBBBBB';
const LOCATION_C = 'LOCCCCCCCCCCCCCCCCCCCCCCCC';
const SUBJECT_A = 'ENTAAAAAAAAAAAAAAAAAAAAAAA';

const WORLDS: WorldSummary[] = [
  { world_id: WORLD_ID, name: '河谷世界', tick: '0', revision: '1' },
  { world_id: OTHER_WORLD_ID, name: '盐原世界', tick: BIG_TICK, revision: BIG_REVISION },
];

const OVERVIEW: WorldOverviewRow = {
  world_id: WORLD_ID,
  name: '河谷世界',
  tick: BIG_TICK,
  revision: BIG_REVISION,
  being_count: 3,
  alive_count: 2,
  location_count: 4,
  calendar: { year: 3, day_of_year: 41, hour: 7, minute: 5 },
};

const OTHER_OVERVIEW: WorldOverviewRow = {
  ...OVERVIEW,
  world_id: OTHER_WORLD_ID,
  name: '盐原世界',
  being_count: 0,
  alive_count: 0,
  location_count: 0,
  calendar: { year: 0, day_of_year: 0, hour: 0, minute: 0 },
};

const BEINGS: BeingRow[] = [
  {
    being_id: BEING_A,
    name: '阿灰',
    location_id: LOCATION_A,
    location_name: '河湾',
    hunger_bp: 1200,
    energy_bp: 8800,
    alive: true,
  },
  {
    being_id: BEING_B,
    name: '小满',
    location_id: LOCATION_B,
    location_name: '林间',
    hunger_bp: 4400,
    energy_bp: 6100,
    alive: true,
  },
  {
    being_id: BEING_C,
    name: '石生',
    location_id: LOCATION_C,
    location_name: '旧营地',
    hunger_bp: 9900,
    energy_bp: 200,
    alive: false,
  },
];

/** Ascending on purpose: the page must render the feed newest-first anyway. */
const EVENTS: EventRow[] = [
  {
    sequence: '9001',
    tick: '500',
    kind: 'eat',
    subject_id: SUBJECT_A,
    place_id: null,
    place_name: null,
    summary: '阿灰吃掉了 120 g 浆果',
  },
  {
    sequence: '9002',
    tick: '501',
    kind: 'move',
    subject_id: BEING_B,
    place_id: LOCATION_A,
    place_name: '河湾',
    summary: '小满移动到河湾',
  },
  {
    sequence: '9003',
    tick: '502',
    kind: 'death',
    subject_id: BEING_C,
    place_id: null,
    place_name: null,
    summary: '石生因饥饿死亡',
  },
];

/**
 * A complete contract-shaped page. Defaults are a valid first response, so a
 * test overrides only the field it is about.
 */
function page<Row extends ProjectionRow>(
  view: ProjectionView,
  rows: Row[],
  overrides: Partial<Omit<ProjectionPageOf<Row>, 'rows'>> = {},
): ProjectionPageOf<Row> {
  return {
    world_id: WORLD_ID,
    view,
    revision: '1',
    reset: false,
    rows,
    next_cursor: null,
    projection_hash: null,
    ...overrides,
  };
}

function makeClient() {
  const worlds = vi.fn<() => Promise<WorldSummary[]>>(async () => WORLDS);
  const overview = vi.fn<OverviewQuery>(async () => page('world_overview', [OVERVIEW]));
  const beings = vi.fn<BeingQuery>(async () => page('being_list', BEINGS));
  const events = vi.fn<EventQuery>(async () => page('event_feed', EVENTS));
  const client: WorldProjectionClient = {
    listWorlds: worlds,
    queryWorldOverview: overview,
    queryBeings: beings,
    queryEvents: events,
  };
  return { client, worlds, overview, beings, events };
}

const PAGE_LIMIT = 10;

/** A whole, healthy sidecar status; tests override only the field they probe. */
const AI_STATUS: AiStatus = {
  enabled: true,
  mode: 'ready',
  queued: 2,
  in_flight: 1,
  proposals_accepted: '41',
  proposals_rejected: '3',
  proposals_expired: '1',
  requests_dropped: '0',
  last_error: null,
  model_id: 'qwen2.5-7b-instruct',
  last_latency_ms: 320,
};

function makeAiClient(overrides: Partial<AiStatus> = {}): AiStatusClient {
  const current = { ...AI_STATUS, ...overrides };
  return {
    status: async () => current,
    setEnabled: async (enabled: boolean) => ({ ...current, enabled }),
  };
}

/**
 * The page also mounts the narrative panel (JOB-0025), which reads the prose side
 * channel. Injecting an empty mock store keeps these tests hermetic (no Tauri
 * bridge) and renders that panel's real empty state rather than a stub: the
 * world page does not depend on prose existing, and must not.
 */
function makeNarrativeClient(rows: readonly NarrativeRow[] = []): NarrativeClient {
  return createMockNarrativeClient({ rows });
}

/**
 * The AI panel reads the same event feed for its rejection list, so the page now
 * issues one extra `event_feed` query with the AI panel's own scan window.
 */
const AI_EVENT_SCAN_LIMIT = 100;

function renderWorld(
  client: WorldProjectionClient,
  options: {
    worldId?: string | null;
    aiClient?: AiStatusClient;
    narrativeClient?: NarrativeClient;
    cardsClient?: CardsClient;
    growthClient?: GrowthClient;
  } = {},
) {
  return render(
    <WorldPage
      client={client}
      aiClient={options.aiClient ?? makeAiClient()}
      narrativeClient={options.narrativeClient ?? makeNarrativeClient()}
      // The card panel (JOB-0027) is a side view, not world state, so its default here is
      // an empty in-memory store: the page must render without a desktop runtime.
      cardsClient={
        options.cardsClient ?? createStubCardsClient({ worldId: WORLD_ID, cards: [] })
      }
      growthClient={options.growthClient}
      worldId={options.worldId}
      pageLimit={PAGE_LIMIT}
    />,
  );
}

/** The request every panel must send for the selected world. */
function scoped(worldId: string, cursor: string | null = null): ProjectionQueryOptions {
  return { worldId, cursor, limit: PAGE_LIMIT };
}

function pendingForever<T>(): Promise<T> {
  return new Promise<T>(() => undefined);
}

describe('WorldPage / five states', () => {
  it('shows the world-list loading state before any world is known', () => {
    const client: WorldProjectionClient = {
      listWorlds: () => pendingForever(),
      queryWorldOverview: () => pendingForever(),
      queryBeings: () => pendingForever(),
      queryEvents: () => pendingForever(),
    };

    renderWorld(client);

    expect(screen.getByTestId('world-list-loading').textContent).toContain('正在列出世界');
    // Panels must not exist yet: without world_id there is nothing to query.
    expect(screen.queryByTestId('panel-world-overview')).toBeNull();
  });

  it('shows a loading state for all three panels once a world is selected', async () => {
    const client: WorldProjectionClient = {
      listWorlds: async () => WORLDS,
      queryWorldOverview: () => pendingForever(),
      queryBeings: () => pendingForever(),
      queryEvents: () => pendingForever(),
    };

    renderWorld(client);

    expect((await screen.findByTestId('world-overview-loading')).textContent).toContain('正在加载');
    expect(screen.getByTestId('being-list-loading').textContent).toContain('正在加载');
    expect(screen.getByTestId('event-feed-loading').textContent).toContain('正在加载');
    expect(screen.queryByTestId('world-overview-empty')).toBeNull();
  });

  it('renders the ready overview row with tick and revision as verbatim u64 strings', async () => {
    const { client, overview } = makeClient();
    overview.mockResolvedValue(page('world_overview', [OVERVIEW], { revision: BIG_REVISION }));

    renderWorld(client);

    const tick = await screen.findByTestId('world-overview-tick');
    expect(tick.textContent).toBe(BIG_TICK);
    expect(screen.getByTestId('world-overview-revision').textContent).toBe(BIG_REVISION);
    // The envelope revision is displayed as the same decimal string it arrived as.
    expect(screen.getByTestId('world-overview-page-revision').textContent).toBe(BIG_REVISION);
    // Sanity check that the fixture really is beyond Number's exact range.
    expect(String(Number(BIG_TICK))).not.toBe(BIG_TICK);
    expect(screen.getByTestId('world-overview-name').textContent).toBe('河谷世界');
    expect(screen.getByTestId('world-overview-world-id').textContent).toBe(WORLD_ID);
    expect(screen.getByTestId('world-overview-beings').textContent).toContain('2 存活 / 共 3');
    expect(screen.getByTestId('world-overview-locations').textContent).toBe('4');
    expect(screen.getByTestId('world-overview-calendar').textContent).toContain('第 3 年');
    expect(screen.getByTestId('world-overview-calendar').textContent).toContain('07:05');
  });

  it('renders the ready being list with location, location id and alive status', async () => {
    const { client } = makeClient();

    renderWorld(client);

    await screen.findByTestId('being-list-rows');
    expect(screen.getByTestId('being-list-rows').children).toHaveLength(3);
    expect(screen.getByTestId(`being-location-${BEING_A}`).textContent).toContain('河湾');
    // Entity ids are opaque strings: shown verbatim, never parsed as numbers.
    expect(screen.getByTestId(`being-location-id-${BEING_A}`).textContent).toBe(LOCATION_A);
    expect(screen.getByTestId(`being-alive-${BEING_C}`).textContent).toBe('已死亡');
    expect(screen.getByTestId('being-list-loaded-count').textContent).toContain('3');
  });

  it('renders the event feed newest first even though the page arrived ascending', async () => {
    const { client } = makeClient();

    renderWorld(client);

    await screen.findByTestId('event-feed-rows');
    const rendered = screen
      .getAllByTestId(/^event-row-/)
      .map((node) => node.getAttribute('data-testid'));
    expect(rendered).toEqual(['event-row-9003', 'event-row-9002', 'event-row-9001']);
    expect(screen.getByTestId('event-subject-9003').textContent).toBe(BEING_C);
    // 地点是事件自己记的（JOB-0087）：有地点写名字，没有地点写「与地点无关」。
    expect(screen.getByTestId('event-place-9002').textContent).toBe('河湾');
    expect(screen.getByTestId('event-place-9002').getAttribute('title')).toBe(LOCATION_A);
    expect(screen.getByTestId('event-place-9003').textContent).toBe('与地点无关');
  });

  it('shows the empty state per panel when a view has no rows', async () => {
    const { client, overview, beings, events } = makeClient();
    overview.mockResolvedValue(page('world_overview', []));
    beings.mockResolvedValue(page('being_list', []));
    events.mockResolvedValue(page('event_feed', []));

    renderWorld(client);

    expect(await screen.findByTestId('world-overview-empty')).toBeTruthy();
    expect(await screen.findByTestId('being-list-empty')).toBeTruthy();
    expect(await screen.findByTestId('event-feed-empty')).toBeTruthy();
    expect(screen.queryByTestId('world-overview-error')).toBeNull();
  });

  it('re-queries a panel when its empty-state reload button is used', async () => {
    const { client, overview } = makeClient();
    overview
      .mockResolvedValueOnce(page('world_overview', []))
      .mockResolvedValueOnce(page('world_overview', [OVERVIEW]));

    renderWorld(client);

    await screen.findByTestId('world-overview-empty');
    fireEvent.click(screen.getByTestId('world-overview-empty-reload'));

    expect(await screen.findByTestId('world-overview-tick')).toBeTruthy();
    expect(overview).toHaveBeenNthCalledWith(2, scoped(WORLD_ID));
  });
});

describe('WorldPage / pagination', () => {
  it('requests the next being page with the cursor returned by the previous page', async () => {
    const { client, beings } = makeClient();
    beings
      .mockResolvedValueOnce(
        page('being_list', BEINGS.slice(0, 2), { next_cursor: 'cursor-2' }),
      )
      .mockResolvedValueOnce(page('being_list', BEINGS.slice(2), { next_cursor: null }));

    renderWorld(client);

    await screen.findByTestId(`being-row-${BEING_B}`);
    expect(screen.queryByTestId(`being-row-${BEING_C}`)).toBeNull();

    fireEvent.click(screen.getByTestId('being-list-load-more'));

    expect(await screen.findByTestId(`being-row-${BEING_C}`)).toBeTruthy();
    expect(beings).toHaveBeenNthCalledWith(1, scoped(WORLD_ID));
    expect(beings).toHaveBeenNthCalledWith(2, scoped(WORLD_ID, 'cursor-2'));
    expect(screen.getByTestId('being-list-loaded-count').textContent).toContain('3');
    // The cursor is opaque: echoed back verbatim, never parsed.
    expect(screen.getByTestId('being-list-all-loaded')).toBeTruthy();
  });

  it('replaces the old rows and announces a reset when the continuation cursor expired', async () => {
    // Production delivers a reset page inside a STALE_REVISION error, but the
    // panel keeps the replacement path as defence in depth, so it is driven here.
    const { client, beings } = makeClient();
    beings
      .mockResolvedValueOnce(
        page('being_list', BEINGS.slice(0, 2), { next_cursor: 'stale-cursor', revision: '5' }),
      )
      .mockResolvedValueOnce(
        page('being_list', [BEINGS[2]], { revision: '9', reset: true, next_cursor: null }),
      );

    renderWorld(client);

    await screen.findByTestId(`being-row-${BEING_A}`);
    fireEvent.click(screen.getByTestId('being-list-load-more'));

    expect(await screen.findByTestId('being-list-reset-notice')).toBeTruthy();
    expect(screen.getByTestId(`being-row-${BEING_C}`)).toBeTruthy();
    // reset: true means the page is a fresh first page, so old rows must go.
    expect(screen.queryByTestId(`being-row-${BEING_A}`)).toBeNull();
    expect(screen.queryByTestId(`being-row-${BEING_B}`)).toBeNull();
    expect(screen.getByTestId('being-list-loaded-count').textContent).toContain('1');
  });

  it('keeps the already loaded rows visible when loading the next page fails', async () => {
    const { client, beings } = makeClient();
    beings
      .mockResolvedValueOnce(
        page('being_list', BEINGS.slice(0, 2), { next_cursor: 'cursor-2' }),
      )
      .mockRejectedValueOnce({
        code: 'BACKPRESSURE',
        message: 'tick budget exceeded',
        correlation_id: 'corr-bp-2',
      });

    renderWorld(client);

    await screen.findByTestId(`being-row-${BEING_B}`);
    fireEvent.click(screen.getByTestId('being-list-load-more'));

    expect(await screen.findByTestId('being-list-backpressure')).toBeTruthy();
    // A failed continuation must not blank data the user can still read.
    expect(screen.getByTestId(`being-row-${BEING_A}`)).toBeTruthy();
    expect(screen.getByTestId(`being-row-${BEING_B}`)).toBeTruthy();
  });
});

describe('WorldPage / failure states', () => {
  it('offers a refresh prompt instead of a generic error on STALE_REVISION', async () => {
    const { client, beings } = makeClient();
    beings
      .mockRejectedValueOnce({
        code: 'STALE_REVISION',
        message: 'cursor revision 5 is behind 9',
        correlation_id: 'corr-stale-1',
      })
      .mockResolvedValueOnce(page('being_list', BEINGS));

    renderWorld(client);

    const stale = await screen.findByTestId('being-list-stale');
    expect(stale.textContent).toContain('刷新');
    expect(screen.queryByTestId('being-list-error')).toBeNull();
    expect(screen.getByTestId('being-list-error-code').textContent).toBe('STALE_REVISION');

    fireEvent.click(screen.getByTestId('being-list-refresh'));

    expect(await screen.findByTestId(`being-row-${BEING_A}`)).toBeTruthy();
    expect(beings).toHaveBeenNthCalledWith(2, scoped(WORLD_ID));
  });

  it('shows the dedicated backpressure state with a backoff hint', async () => {
    const { client, events } = makeClient();
    events.mockRejectedValueOnce({
      code: 'BACKPRESSURE',
      message: 'tick budget exceeded at 20x speed',
      correlation_id: 'corr-bp-1',
    });

    renderWorld(client);

    const backpressure = await screen.findByTestId('event-feed-backpressure');
    expect(screen.getByTestId('event-feed-backpressure-explanation').textContent).toContain(
      '负载保护',
    );
    expect(screen.getByTestId('event-feed-backpressure-recovery').textContent).toContain('退避');
    expect(screen.getByTestId('event-feed-backpressure-code').textContent).toBe('BACKPRESSURE');
    expect(backpressure.textContent).not.toContain('出错了');
    expect(screen.queryByTestId('event-feed-error')).toBeNull();
    expect(screen.getByTestId('event-feed-backpressure-retry')).toBeTruthy();
  });

  it('marks a non-retryable failure as not retryable and hides the retry button', async () => {
    const { client, overview } = makeClient();
    overview.mockRejectedValueOnce({
      code: 'INVALID_ARGUMENT',
      message: 'unknown view "world_summary"',
      correlation_id: 'corr-bad-1',
    });

    renderWorld(client);

    const failure = await screen.findByTestId('world-overview-error');
    expect(failure.textContent).toContain('INVALID_ARGUMENT');
    expect(screen.getByTestId('world-overview-not-retryable')).toBeTruthy();
    expect(screen.getByTestId('world-overview-error-correlation').textContent).toBe('corr-bad-1');
    expect(screen.queryByTestId('world-overview-retry')).toBeNull();
  });

  it('retries a retryable failure by reloading the first page', async () => {
    const { client, overview } = makeClient();
    overview
      .mockRejectedValueOnce({ code: 'INTERNAL', message: 'boom', correlation_id: 'corr-500' })
      .mockResolvedValueOnce(page('world_overview', [OVERVIEW]));

    renderWorld(client);

    await screen.findByTestId('world-overview-error');
    fireEvent.click(screen.getByTestId('world-overview-retry'));

    expect(await screen.findByTestId('world-overview-tick')).toBeTruthy();
    expect(overview).toHaveBeenNthCalledWith(2, scoped(WORLD_ID));
  });

  it('reports a payload-too-large failure as not retryable with the size cap', async () => {
    const { client, beings } = makeClient();
    beings.mockRejectedValueOnce({
      code: 'PROJECTION_PAYLOAD_TOO_LARGE',
      message: 'projection page 384 KiB exceeds 262144 B',
      correlation_id: 'corr-big',
    });

    renderWorld(client);

    await screen.findByTestId('being-list-error');
    const explanation = screen.getByTestId('being-list-error-explanation').textContent ?? '';
    expect(explanation).toContain('256 KB');
    expect(screen.getByTestId('being-list-not-retryable')).toBeTruthy();
    expect(screen.queryByTestId('being-list-retry')).toBeNull();
  });
});

describe('WorldPage / world selection', () => {
  it('auto-selects the first listed world and scopes every projection request to it', async () => {
    const { client, overview, beings, events } = makeClient();

    renderWorld(client);

    // list_worlds is the entry point: the selector appears with the first world.
    await screen.findByTestId('world-overview-tick');
    await waitFor(() => {
      expect((screen.getByTestId('world-selector') as HTMLSelectElement).value).toBe(WORLD_ID);
    });
    expect(screen.getByTestId(`world-option-${OTHER_WORLD_ID}`)).toBeTruthy();

    // The selected id must be on the wire, not just in page state.
    expect(overview).toHaveBeenCalledWith(scoped(WORLD_ID));
    expect(beings).toHaveBeenCalledWith(scoped(WORLD_ID));
    expect(events).toHaveBeenCalledWith(scoped(WORLD_ID));
  });

  it('shows the empty state and queries no projection when list_worlds returns no worlds', async () => {
    const { client, worlds, overview, beings, events } = makeClient();
    worlds.mockResolvedValue([]);

    renderWorld(client);

    const empty = await screen.findByTestId('world-list-empty');
    expect(empty.textContent).toContain('还没有任何世界');
    expect(screen.queryByTestId('world-selector')).toBeNull();
    expect(screen.queryByTestId('panel-world-overview')).toBeNull();
    expect(overview).not.toHaveBeenCalled();
    expect(beings).not.toHaveBeenCalled();
    expect(events).not.toHaveBeenCalled();
  });

  it('selects the preferred world when it is still listed', async () => {
    const { client, overview } = makeClient();

    renderWorld(client, { worldId: OTHER_WORLD_ID });

    await waitFor(() => {
      expect((screen.getByTestId('world-selector') as HTMLSelectElement).value).toBe(
        OTHER_WORLD_ID,
      );
    });
    await waitFor(() => {
      expect(overview).toHaveBeenCalledWith(scoped(OTHER_WORLD_ID));
    });
  });

  it('falls back to the first world when the preferred id is no longer listed', async () => {
    const { client, overview } = makeClient();

    renderWorld(client, { worldId: 'world-gone' });

    await waitFor(() => {
      expect((screen.getByTestId('world-selector') as HTMLSelectElement).value).toBe(WORLD_ID);
    });
    await waitFor(() => {
      expect(overview).toHaveBeenCalledWith(scoped(WORLD_ID));
    });
    expect(overview).not.toHaveBeenCalledWith(scoped('world-gone'));
  });

  it('re-queries with the new world_id and drops the previous world rows on switch', async () => {
    const { client, overview } = makeClient();
    overview.mockImplementation(async (options) =>
      page('world_overview', [
        options.worldId === OTHER_WORLD_ID ? OTHER_OVERVIEW : OVERVIEW,
      ]),
    );

    renderWorld(client);

    await screen.findByTestId('world-overview-tick');
    expect(screen.getByTestId('world-overview-name').textContent).toBe('河谷世界');
    expect(screen.getByTestId('world-overview-world-id').textContent).toBe(WORLD_ID);

    fireEvent.change(screen.getByTestId('world-selector'), {
      target: { value: OTHER_WORLD_ID },
    });

    await waitFor(() => {
      expect(screen.getByTestId('world-overview-name').textContent).toBe('盐原世界');
    });
    // The old world's row must not survive the switch (the option label still
    // legitimately lists the other world's name, so assert on the row itself).
    expect(screen.getByTestId('world-overview-world-id').textContent).toBe(OTHER_WORLD_ID);
    expect(overview).toHaveBeenLastCalledWith(scoped(OTHER_WORLD_ID));
  });

  it('reports a list_worlds failure without querying projections, and recovers on retry', async () => {
    const { client, worlds, overview } = makeClient();
    worlds
      .mockRejectedValueOnce({ code: 'INTERNAL', message: 'boom', correlation_id: 'corr-list' })
      .mockResolvedValueOnce(WORLDS);

    renderWorld(client);

    const failure = await screen.findByTestId('world-list-error');
    expect(failure.textContent).toContain('INTERNAL');
    expect(overview).not.toHaveBeenCalled();

    fireEvent.click(screen.getByTestId('world-list-retry'));

    expect(await screen.findByTestId('world-overview-tick')).toBeTruthy();
    expect(overview).toHaveBeenCalledWith(scoped(WORLD_ID));
  });

  it('shows backpressure on the world list without querying projections', async () => {
    const { client, worlds, overview } = makeClient();
    worlds.mockRejectedValueOnce({
      code: 'BACKPRESSURE',
      message: 'world list budget exceeded',
      correlation_id: 'corr-list-bp',
    });

    renderWorld(client);

    expect(await screen.findByTestId('world-list-backpressure')).toBeTruthy();
    expect(screen.getByTestId('world-list-backpressure-code').textContent).toBe('BACKPRESSURE');
    expect(overview).not.toHaveBeenCalled();
  });
});
/**
 * JOB-0005 §4.7: the AI sidecar panel is a fourth, INDEPENDENT panel on the world
 * page. These tests pin the isolation rule - an AI failure stays inside the AI
 * panel, and the three projection panels keep working - plus the one place the
 * panel borrows data from the page: its rejection list is derived from the
 * `proposal.*` events of the existing event feed.
 */
describe('WorldPage / AI side panel isolation', () => {
  /** Two rejection events and one ordinary one, as the feed would carry them. */
  const REJECTION_EVENTS: EventRow[] = [
    {
      sequence: '9101',
      tick: '600',
      kind: 'proposal.stale',
      subject_id: SUBJECT_A,
      place_id: null,
      place_name: null,
      summary: '提案基于 revision 3，当前 9',
    },
    {
      sequence: '9102',
      tick: '601',
      kind: 'move',
      subject_id: BEING_B,
      place_id: null,
      place_name: null,
      summary: '小满移动到林间',
    },
    {
      sequence: '9103',
      tick: '602',
      kind: 'proposal.malformed',
      subject_id: SUBJECT_A,
      place_id: null,
      place_name: null,
      summary: 'payload 缺少 kind',
    },
  ];

  it('renders the AI panel alongside the three projection panels', async () => {
    const { client } = makeClient();

    renderWorld(client);

    expect(await screen.findByTestId('panel-ai')).toBeTruthy();
    expect((await screen.findByTestId('ai-panel-mode')).textContent).toBe('就绪');
    expect(screen.getByTestId('ai-panel-model-id').textContent).toBe('qwen2.5-7b-instruct');
    expect(screen.getByTestId('ai-panel-queued').textContent).toBe('2');

    // The existing panels are untouched by the extra panel.
    expect(screen.getByTestId('panel-world-overview')).toBeTruthy();
    expect(screen.getByTestId('panel-being-list')).toBeTruthy();
    expect(screen.getByTestId('panel-event-feed')).toBeTruthy();
    expect(await screen.findByTestId('world-overview-tick')).toBeTruthy();
    expect(screen.getByTestId(`being-row-${BEING_A}`)).toBeTruthy();
  });

  it('keeps the three world panels usable when ai_status fails', async () => {
    const { client, events } = makeClient();
    const aiClient: AiStatusClient = {
      status: async () => {
        throw { code: 'MODEL_UNAVAILABLE', message: 'no model loaded', correlation_id: 'corr-ai' };
      },
      setEnabled: async () => AI_STATUS,
    };

    renderWorld(client, { aiClient });

    // The AI panel shows its own failure card...
    await screen.findByTestId('ai-panel-error');
    expect(screen.getByTestId('ai-panel-error-code').textContent).toBe('MODEL_UNAVAILABLE');
    // ...inside the panel only: no projection panel inherits the failure.
    expect(screen.queryByTestId('world-overview-error')).toBeNull();
    expect(screen.queryByTestId('being-list-error')).toBeNull();
    expect(screen.queryByTestId('event-feed-error')).toBeNull();
    expect(await screen.findByTestId('world-overview-tick')).toBeTruthy();
    expect(screen.getByTestId(`being-row-${BEING_A}`)).toBeTruthy();
    expect(screen.getByTestId(`event-row-${EVENTS[0]?.sequence ?? ''}`)).toBeTruthy();
    expect(events).toHaveBeenCalledWith(scoped(WORLD_ID));
  });

  it('shows AI backpressure inside the AI panel without touching the world panels', async () => {
    const { client, overview } = makeClient();
    const aiClient: AiStatusClient = {
      status: async () => {
        throw { code: 'BACKPRESSURE', message: 'ai queue full', correlation_id: 'corr-bp' };
      },
      setEnabled: async () => AI_STATUS,
    };

    renderWorld(client, { aiClient });

    expect(await screen.findByTestId('ai-panel-backpressure')).toBeTruthy();
    expect(screen.getByTestId('ai-panel-backpressure-code').textContent).toBe('BACKPRESSURE');
    expect(await screen.findByTestId('world-overview-tick')).toBeTruthy();
    expect(overview).toHaveBeenCalledWith(scoped(WORLD_ID));
    expect(screen.queryByTestId('world-overview-backpressure')).toBeNull();
  });

  it('renders the AI empty state when AI is off while the world keeps advancing', async () => {
    const { client } = makeClient();

    renderWorld(client, { aiClient: makeAiClient({ enabled: false, mode: 'disabled' }) });

    const empty = await screen.findByTestId('ai-panel-empty');
    expect(empty.textContent).toContain('AI 已关闭');
    // "Off" is not a degradation: the world's own panels are unaffected.
    expect(screen.queryByTestId('ai-panel-degraded-banner')).toBeNull();
    expect(await screen.findByTestId('world-overview-tick')).toBeTruthy();
    expect(screen.getByTestId(`event-row-${EVENTS[0]?.sequence ?? ''}`)).toBeTruthy();
  });

  it('derives the rejection list from the event feed projection, with rejection codes', async () => {
    const { client, events } = makeClient();
    events.mockImplementation(async () => page('event_feed', REJECTION_EVENTS));

    renderWorld(client);

    expect(await screen.findByTestId('ai-panel-rejections')).toBeTruthy();
    // Sequence order, newest first; the event kind is the rejection code.
    expect(screen.getByTestId('ai-rejection-code-9103').textContent).toBe('proposal.malformed');
    expect(screen.getByTestId('ai-rejection-code-9101').textContent).toBe('proposal.stale');
    expect(screen.queryByTestId('ai-rejection-code-9102')).toBeNull();

    // One page query for the feed panel (PAGE_LIMIT) and one for the AI panel.
    expect(events).toHaveBeenCalledWith(scoped(WORLD_ID));
    expect(events).toHaveBeenCalledWith({
      worldId: WORLD_ID,
      cursor: null,
      limit: AI_EVENT_SCAN_LIMIT,
    });
  });
});

/**
 * The narrative panel is mounted on the world page beside the projections
 * (JOB-0025). Two things are asserted here rather than in the panel's own tests:
 * that the page actually mounts it, and that a broken or empty side channel never
 * damages what the projection panels show.
 */
describe('WorldPage / narrative side channel', () => {
  it('mounts the narrative panel scoped to the selected world', async () => {
    const { client } = makeClient();
    const seen: { worldId?: string | null; tick?: number | null }[] = [];
    const narrativeClient: NarrativeClient = {
      async queryNarrative(options = {}) {
        seen.push({ worldId: options.worldId, tick: options.tick });
        return { world_id: WORLD_ID, tick: null, rows: [], total: 0, truncated: false };
      },
    };

    renderWorld(client, { narrativeClient });

    expect(await screen.findByTestId('panel-narrative')).toBeTruthy();
    // "Model voice, side-channel store, not world state" is a required label.
    expect(screen.getByTestId('narrative-scope-note').textContent).toContain(
      '模型嗓音（旁路存储），不是世界状态',
    );
    await waitFor(() => expect(seen[0]?.worldId).toBe(WORLD_ID));
    // An empty side channel is its own state, next to (not instead of) the data.
    expect(await screen.findByTestId('narrative-empty')).toBeTruthy();
    expect(await screen.findByTestId('world-overview-tick')).toBeTruthy();
  });

  it('re-reads the side channel for the newly selected world after a switch', async () => {
    const { client } = makeClient();
    const seen: (string | null | undefined)[] = [];
    const narrativeClient: NarrativeClient = {
      async queryNarrative(options = {}) {
        seen.push(options.worldId);
        return {
          world_id: options.worldId ?? WORLD_ID,
          tick: null,
          rows: [],
          total: 0,
          truncated: false,
        };
      },
    };

    renderWorld(client, { narrativeClient });

    await waitFor(() => expect(seen).toContain(WORLD_ID));
    expect(seen).not.toContain(OTHER_WORLD_ID);

    // The panel is mounted per selected world, so a switch has to re-scope the
    // read. A panel that only ever read the world it was born with would show the
    // previous world's prose under the new world's name — the one thing the
    // side channel must never do.
    fireEvent.change(screen.getByTestId('world-selector'), {
      target: { value: OTHER_WORLD_ID },
    });

    await waitFor(() => expect(seen).toContain(OTHER_WORLD_ID));
  });

  it('renders prose rows without disturbing the projection panels', async () => {
    const { client } = makeClient();

    renderWorld(client, {
      narrativeClient: makeNarrativeClient([
        {
          tick: 4_200,
          sequence: 0,
          proposal_id: 'ai-fixture-0000000000000000',
          text: 'I am simply waiting for the hunger to drop.',
          text_hash: '53bd200eec0e6a1a4d8a63c0a1f43b0e3b9ee3d5c58a0e0bd0c6d0e0aed9ed00',
          intact: true,
        },
      ]),
    });

    expect((await screen.findByTestId('narrative-text-4200-0')).textContent).toBe(
      'I am simply waiting for the hunger to drop.',
    );
    // The prose is an extra layer: the world's own facts still render as before.
    expect(await screen.findByTestId('world-overview-tick')).toBeTruthy();
    expect(screen.getByTestId(`being-row-${BEING_A}`)).toBeTruthy();
    expect(screen.queryByTestId('world-overview-error')).toBeNull();
  });

  it('keeps a failed side channel inside the narrative panel', async () => {
    const { client } = makeClient();
    const narrativeClient: NarrativeClient = {
      async queryNarrative() {
        throw {
          code: 'INTERNAL',
          message: 'cannot open the narrative side channel: file is not a database',
          correlation_id: 'corr-narr-page',
          details: { reason: 'NARRATIVE_STORE_UNAVAILABLE' },
        };
      },
    };

    renderWorld(client, { narrativeClient });

    const card = await screen.findByTestId('narrative-error');
    expect(card.textContent).toContain('模型嗓音（旁路存储）不可用');
    // Isolation: a broken prose store is not a broken world.
    expect(screen.queryByTestId('world-overview-error')).toBeNull();
    expect(screen.queryByTestId('being-list-error')).toBeNull();
    expect(screen.queryByTestId('event-feed-error')).toBeNull();
    expect(await screen.findByTestId('world-overview-tick')).toBeTruthy();
    expect(screen.getByTestId(`being-row-${BEING_A}`)).toBeTruthy();
  });
});

/**
 * CAP-079's cards on the world page (JOB-0027).
 *
 * The acceptance question for this job is blunt: can you *see the card text* on the page?
 * These tests answer it through the real `WorldPage`, not through the panel alone, and they
 * also pin the isolation claim — a broken `cards/` directory is a broken card panel, never a
 * broken world.
 */
const CARD_ID = 'A'.repeat(32);
const CARD_DESCRIPTION = 'A cartographer.\n\nMaps the coast  \nand the river.';

function cardSummary(overrides: Partial<CharacterCardSummary> = {}): CharacterCardSummary {
  return {
    card_id: CARD_ID,
    readable: true,
    name: 'Ilya',
    epithet: 'the Quiet',
    created_by: 'manual',
    being_bound: false,
    problem: null,
    ...overrides,
  };
}

function cardView(): CharacterCardView {
  return {
    card: {
      schema_version: 1,
      card_id: CARD_ID,
      name: 'Ilya',
      epithet: 'the Quiet',
      description: CARD_DESCRIPTION,
      tags: ['cartographer'],
      being_id: null,
      created_by: 'manual',
    },
    report: {
      manifest_schema_version: 1,
      card_schema_version: 1,
      export_kind: 'character-card',
      world_id: WORLD_ID,
      card_id: CARD_ID,
      directory: `worlds/${WORLD_ID}/cards/character-${CARD_ID}`,
      content_hash: '0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0',
      created: false,
      being_bound: false,
      warnings: [],
      correlation_id: 'corr-cards-page',
    },
  };
}

describe('WorldPage / the card panel', () => {
  it('mounts beside the world, event, AI and narrative panels', async () => {
    const { client } = makeClient();

    renderWorld(client);

    expect(await screen.findByTestId('panel-cards')).toBeTruthy();
    // Same wording discipline as the narrative panel: an artifact, not world state.
    expect(screen.getByTestId('cards-scope-note').textContent).toContain(
      '卡片是导出物，不是世界状态。',
    );
    expect(await screen.findByTestId('cards-empty')).toBeTruthy();
    // The other panels are untouched by the card panel's presence.
    expect(screen.getByTestId('panel-narrative')).toBeTruthy();
    expect(screen.getByTestId('panel-ai')).toBeTruthy();
    expect(screen.getByTestId('panel-world-overview')).toBeTruthy();
  });

  it('shows a card’s own text on the page once the reader opens it', async () => {
    const { client } = makeClient();
    const cardsClient = createStubCardsClient({
      worldId: WORLD_ID,
      cards: [cardSummary()],
      views: { [CARD_ID]: cardView() },
    });

    renderWorld(client, { cardsClient });

    expect((await screen.findByTestId('cards-list-summary')).textContent).toContain('1 张角色卡');
    expect(screen.getByTestId(`cards-row-${CARD_ID}`).textContent).toContain('Ilya');

    fireEvent.click(screen.getByTestId(`cards-select-${CARD_ID}`));

    // The card's text, verbatim, inside the page's own DOM.
    const description = await screen.findByTestId('card-detail-description');
    expect(description.textContent).toBe(CARD_DESCRIPTION);
    // And the world's facts are still rendered: the card view did not replace anything.
    expect(await screen.findByTestId('world-overview-tick')).toBeTruthy();
  });

  it('keeps a broken cards directory inside the card panel', async () => {
    const { client } = makeClient();
    const cardsClient: CardsClient = {
      async listCards() {
        throw {
          code: 'INVALID_ARGUMENT',
          message: 'the cards root is occupied by a file',
          correlation_id: 'corr-cards-broken',
          details: { reason: 'not-a-directory' },
        };
      },
      getCard: () => new Promise(() => {}),
      // The world page renders the card panel's reads; it has no create form and no transfer form,
      // so these paths must never be taken. Refusing loudly keeps that true if the page grows one.
      createCard: () => {
        throw new Error('the world page must not call createCard');
      },
      exportCard: () => {
        throw new Error('the world page must not call exportCard');
      },
      importCard: () => {
        throw new Error('the world page must not call importCard');
      },
    };

    renderWorld(client, { cardsClient });

    const card = await screen.findByTestId('cards-error');
    expect(card.textContent).toContain('卡片目录损坏');
    // Isolation: a broken card directory is not a broken world.
    expect(screen.queryByTestId('world-overview-error')).toBeNull();
    expect(screen.queryByTestId('being-list-error')).toBeNull();
    expect(screen.queryByTestId('event-feed-error')).toBeNull();
    expect(await screen.findByTestId('world-overview-tick')).toBeTruthy();
  });
});

describe('WorldPage / growth journal export', () => {
  /*
   * The wiring test for JOB-0063: `growth_export` was registered, tested and reachable with
   * nothing in the product calling it. This pins that the panel is actually on the world page,
   * beside the transfer panel, and that opening that page does **not** run the export — the
   * command writes journal.jsonl / names.json, so it must wait for a human to ask.
   */
  it('mounts the export panel without exporting anything until asked', async () => {
    const growthClient = createStubGrowthClient({ reports: [growthReportWithRecords()] });
    renderWorld(makeClient().client, { growthClient });

    expect(await screen.findByTestId('panel-growth')).toBeTruthy();
    // It belongs with the other "write this world out as files" surface.
    expect(screen.getByTestId('panel-world-transfer')).toBeTruthy();
    expect(screen.getByTestId('growth-idle')).toBeTruthy();
    expect(growthClient.calls).toEqual([]);
  });
});
