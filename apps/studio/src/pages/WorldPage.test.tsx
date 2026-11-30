/**
 * Studio 世界页面在 `docs/07-studio-ui-and-projection.md` §3 的五态契约下的
 * 行为，外加 JOB-0004 §5.3 中的世界入口与
 * 分页规则：先运行 `list_worlds` 并据此决定
 * 页面归属于哪个世界，每次 `projection_query` 都携带该
 * `world_id`，`next_cursor` 原样回传，`reset: true` 替换整批行，且
 * u64 字段从头到尾保持十进制字符串。
 *
 * 行与信封的测试数据来自生成的 DTO，因此契约侧一旦形状漂移，
 * 这里会编译失败，而不是悄悄渲染出空白。
 *
 * 每个测试都注入一个 `WorldProjectionClient`；这里没有任何东西 mock Tauri 或
 * 网络，而这正是适配器层的意义所在。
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

/** 2^53 + 1：`Number` 会把它舍入为 9007199254740992。 */
const BIG_TICK = '9007199254740993';
const BIG_REVISION = '9007199254740995';

/** 32 字符小写十六进制，世界 id 的线上格式。 */
const WORLD_ID = '0123456789abcdef0123456789abcdef';
const OTHER_WORLD_ID = 'fedcba9876543210fedcba9876543210';
/** 26 字符大写 base32，实体 id 的线上格式。 */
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
    birth: null,
  },
  {
    being_id: BEING_B,
    name: '小满',
    location_id: LOCATION_B,
    location_name: '林间',
    hunger_bp: 4400,
    energy_bp: 6100,
    alive: true,
    birth: null,
  },
  {
    being_id: BEING_C,
    name: '石生',
    location_id: LOCATION_C,
    location_name: '旧营地',
    hunger_bp: 9900,
    energy_bp: 200,
    alive: false,
    birth: null,
  },
];

/** 刻意按升序给出：页面无论如何都必须以最新在前的方式渲染该信息流。 */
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
 * 一个完整且符合契约形状的页面。默认值就是一份有效的首次响应，因此
 * 测试只覆盖它关心的那个字段。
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

/** 一份完整、健康的 sidecar 状态；测试只覆盖它要探查的字段。 */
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
 * 页面还挂载了叙事面板（JOB-0025），它读取散文侧
 * 通道。注入一个空的 mock 存储可让这些测试保持封闭（不连 Tauri
 * 桥），并渲染该面板真实的空状态而不是桩件：
 * 世界页面并不依赖散文存在，也绝不能如此。
 */
function makeNarrativeClient(rows: readonly NarrativeRow[] = []): NarrativeClient {
  return createMockNarrativeClient({ rows });
}

/**
 * AI 面板为它的拒绝清单读取同一个事件信息流，因此页面现在会
 * 额外发起一次 `event_feed` 查询，使用 AI 面板自己的扫描窗口。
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
      // 卡片面板（JOB-0027）是侧视图，不属于世界状态，因此这里的默认值
      // 是一个空的内存存储：页面必须能在没有桌面运行时的情况下渲染。
      cardsClient={
        options.cardsClient ?? createStubCardsClient({ worldId: WORLD_ID, cards: [] })
      }
      growthClient={options.growthClient}
      worldId={options.worldId}
      pageLimit={PAGE_LIMIT}
    />,
  );
}

/** 每个面板针对所选世界必须发送的请求。 */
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
    // 此时各面板还不应存在：没有 world_id 就没有可查询的对象。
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
    // 信封的修订号以它到达时的同一个十进制字符串显示。
    expect(screen.getByTestId('world-overview-page-revision').textContent).toBe(BIG_REVISION);
    // 健全性检查：确认该测试数据确实超出 Number 的精确范围。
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
    // 实体 id 是不透明字符串：原样显示，绝不当数字解析。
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
    // 游标是不透明的：原样回传，绝不解析。
    expect(screen.getByTestId('being-list-all-loaded')).toBeTruthy();
  });

  it('replaces the old rows and announces a reset when the continuation cursor expired', async () => {
    // 生产环境会在 STALE_REVISION 错误内下发一个重置页，但
    // 面板仍保留替换路径作为纵深防御，因此这里也对它进行驱动。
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
    // reset: true 意味着该页是一份新的首页，因此旧行必须消失。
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
    // 一次失败的续页不能把用户仍可阅读的数据清空。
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

    // list_worlds 是入口：选择器随第一个世界一起出现。
    await screen.findByTestId('world-overview-tick');
    await waitFor(() => {
      expect((screen.getByTestId('world-selector') as HTMLSelectElement).value).toBe(WORLD_ID);
    });
    expect(screen.getByTestId(`world-option-${OTHER_WORLD_ID}`)).toBeTruthy();

    // 所选 id 必须出现在线上请求中，而不只是停留在页面状态里。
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
    // 旧世界的行绝不能活过这次切换（选项标签仍合法地
    // 列出另一个世界的名字，因此断言要落在行本身）。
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
 * JOB-0005 §4.7：AI sidecar 面板是世界页面上的第四个、**独立**面板。
 * 这些测试锁定隔离规则——AI 故障留在 AI
 * 面板内部，三个投影面板继续工作——以及该面板从页面借用数据的
 * 唯一之处：它的拒绝清单由既有事件信息流中的
 * `proposal.*` 事件推导而来。
 */
describe('WorldPage / AI side panel isolation', () => {
  /** 两条拒绝事件与一条普通事件，如信息流会携带的那样。 */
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

    // 既有面板不受这个额外面板影响。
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

    // AI 面板显示自己的故障卡片……
    await screen.findByTestId('ai-panel-error');
    expect(screen.getByTestId('ai-panel-error-code').textContent).toBe('MODEL_UNAVAILABLE');
    // ……只在面板内部：没有任何投影面板继承该故障。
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
    // “关闭”不是降级：世界自身的面板不受影响。
    expect(screen.queryByTestId('ai-panel-degraded-banner')).toBeNull();
    expect(await screen.findByTestId('world-overview-tick')).toBeTruthy();
    expect(screen.getByTestId(`event-row-${EVENTS[0]?.sequence ?? ''}`)).toBeTruthy();
  });

  it('derives the rejection list from the event feed projection, with rejection codes', async () => {
    const { client, events } = makeClient();
    events.mockImplementation(async () => page('event_feed', REJECTION_EVENTS));

    renderWorld(client);

    expect(await screen.findByTestId('ai-panel-rejections')).toBeTruthy();
    // 按序列顺序，最新在前；事件类型就是拒绝码。
    expect(screen.getByTestId('ai-rejection-code-9103').textContent).toBe('proposal.malformed');
    expect(screen.getByTestId('ai-rejection-code-9101').textContent).toBe('proposal.stale');
    expect(screen.queryByTestId('ai-rejection-code-9102')).toBeNull();

    // 一次页面查询用于信息流面板（PAGE_LIMIT），另一次用于 AI 面板。
    expect(events).toHaveBeenCalledWith(scoped(WORLD_ID));
    expect(events).toHaveBeenCalledWith({
      worldId: WORLD_ID,
      cursor: null,
      limit: AI_EVENT_SCAN_LIMIT,
    });
  });
});

/**
 * 叙事面板与各投影面板一起挂载在世界页面上
 * （JOB-0025）。这里断言两件事，而非放在面板自己的测试里：
 * 页面确实挂载了它，以及损坏或为空的侧通道绝不会
 * 损伤投影面板所显示的内容。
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
    // “模型声音、侧通道存储，而非世界状态”是必需的标签。
    expect(screen.getByTestId('narrative-scope-note').textContent).toContain(
      '模型嗓音（旁路存储），不是世界状态',
    );
    await waitFor(() => expect(seen[0]?.worldId).toBe(WORLD_ID));
    // 空的侧通道是一种独立状态，与数据并排（而不是取代数据）。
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

    // 面板按所选世界挂载，因此切换时必须重新划定
    // 读取范围。一个只读取自己诞生时那个世界的面板，会在新世界名下
    // 显示上一个世界的散文——这是
    // 侧通道绝不能做的事。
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
    // 散文是额外的一层：世界自身的事实仍照旧渲染。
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
    // 隔离：损坏的散文存储不等于损坏的世界。
    expect(screen.queryByTestId('world-overview-error')).toBeNull();
    expect(screen.queryByTestId('being-list-error')).toBeNull();
    expect(screen.queryByTestId('event-feed-error')).toBeNull();
    expect(await screen.findByTestId('world-overview-tick')).toBeTruthy();
    expect(screen.getByTestId(`being-row-${BEING_A}`)).toBeTruthy();
  });
});

/**
 * CAP-079 在世界页面上的卡片（JOB-0027）。
 *
 * 本批的验收问题很直白：你能在页面上*看见卡片文本*吗？
 * 这些测试通过真实的 `WorldPage` 来回答，而不只是通过面板，并且
 * 同时锁定隔离主张——损坏的 `cards/` 目录是损坏的卡片面板，绝不是
 * 损坏的世界。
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
    // 与叙事面板相同的措辞纪律：它是产物，不是世界状态。
    expect(screen.getByTestId('cards-scope-note').textContent).toContain(
      '卡片是导出物，不是世界状态。',
    );
    expect(await screen.findByTestId('cards-empty')).toBeTruthy();
    // 其他面板不受卡片面板存在的影响。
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

    // 卡片的文本，逐字地，位于页面自身的 DOM 内。
    const description = await screen.findByTestId('card-detail-description');
    expect(description.textContent).toBe(CARD_DESCRIPTION);
    // 而世界的事实仍照旧渲染：卡片视图没有取代任何东西。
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
      // 世界页面渲染卡片面板的读取；它没有创建表单也没有转移表单，
      // 因此这些路径绝不能走到。大声拒绝可让页面将来长出这类路径时仍保持如此。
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
    // 隔离：损坏的卡片目录不等于损坏的世界。
    expect(screen.queryByTestId('world-overview-error')).toBeNull();
    expect(screen.queryByTestId('being-list-error')).toBeNull();
    expect(screen.queryByTestId('event-feed-error')).toBeNull();
    expect(await screen.findByTestId('world-overview-tick')).toBeTruthy();
  });
});

describe('WorldPage / growth journal export', () => {
  /*
   * JOB-0063 的接线测试：`growth_export` 曾被注册、测试且可达，
   * 但产品中没有任何东西调用它。这里锁定该面板确实位于世界页面上，
   * 就在转移面板旁边，并且打开该页面**不会**运行导出——
   * 该命令会写入 journal.jsonl / names.json，因此必须等人类主动请求。
   */
  it('mounts the export panel without exporting anything until asked', async () => {
    const growthClient = createStubGrowthClient({ reports: [growthReportWithRecords()] });
    renderWorld(makeClient().client, { growthClient });

    expect(await screen.findByTestId('panel-growth')).toBeTruthy();
    // 它应与其他“把这个世界写成文件”的界面放在一起。
    expect(screen.getByTestId('panel-world-transfer')).toBeTruthy();
    expect(screen.getByTestId('growth-idle')).toBeTruthy();
    expect(growthClient.calls).toEqual([]);
  });
});
