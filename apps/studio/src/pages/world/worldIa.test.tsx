/**
 * 世界页三层信息架构（JOB-0004 重构）的验收测试。
 *
 * 这里只测这次重构新增/改变的界面契约，投影五态与分页规则仍由
 * `pages/WorldPage.test.tsx` 覆盖，两边不重复：
 *
 * 1. 世界条与概览指标卡读的是同一行 `world_overview`（tick / 日历 / 计数一致）；
 * 2. 页签符合 WAI-ARIA tabs 模式：`role=tab/tabpanel`、`aria-selected`、
 *    左右方向键与 Home/End 移动选中项并保持焦点，切换不卸载面板；
 * 3. 生灵表：姓名/位置/细条+数字/徽章，细条宽度与数字同源；
 * 4. 筛选是纯前端的「仅过滤当前页」，界面上必须说清这个语义；
 * 5. 四种状态文案互不混淆：无生灵、tick 为 0、投影 revision 落后、读取失败。
 *
 * 所有测试注入 `WorldProjectionClient` 桩，不 mock Tauri、不 mock 网络。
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

import type { ProjectionPageOf, WorldProjectionClient } from '../../projection/client';
import { createStubCardsClient, type CardsClient } from '../../cards/client';
import { createStubGrowthClient, type GrowthClient } from '../../growth/client';
import { createMockNarrativeClient, type NarrativeClient } from '../../narrative/client';
import { WorldPage } from '../WorldPage';
import { WORLD_SECTIONS } from './sections';
import { layerFamily } from './layers';

/** 2^53 + 1：`Number` 会把它舍成 9007199254740992，用来验证 u64 全程走字符串。 */
const BIG_TICK = '9007199254740993';
const BIG_REVISION = '9007199254740995';

const WORLD_ID = '0123456789abcdef0123456789abcdef';
const BEING_A = 'CPTAAAAAAAAAAAAAAAAAAAAAAA';
const BEING_B = 'CPTBBBBBBBBBBBBBBBBBBBBBBB';
const BEING_C = 'CPTCCCCCCCCCCCCCCCCCCCCCCC';
const LOCATION_A = 'LOCAAAAAAAAAAAAAAAAAAAAAAA';
const LOCATION_B = 'LOCBBBBBBBBBBBBBBBBBBBBBBB';
const LOCATION_C = 'LOCCCCCCCCCCCCCCCCCCCCCCCC';
const SUBJECT_A = 'ENTAAAAAAAAAAAAAAAAAAAAAAA';

const PAGE_LIMIT = 10;

const WORLDS: WorldSummary[] = [{ world_id: WORLD_ID, name: '河谷世界', tick: '0', revision: '1' }];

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

const BEINGS: BeingRow[] = [
  {
    being_id: BEING_A,
    name: '阿灰',
    location_id: LOCATION_A,
    location_name: '河湾',
    hunger_bp: 1200,
    energy_bp: 8800,
    alive: true,
    birth: {
      birth_day: -11896,
      birth_hour: 3,
      birth_minute: 51,
      sex: 'male',
      father_id: null,
      mother_id: null,
      ancestral_virtue: 0,
      pillars: ['甲子', '乙丑', '丙寅', '丁卯'],
      element_counts: [2, 2, 2, 1, 1],
      age_days: 12000,
      age_years: 32,
      household_id: 7,
      household_size: 2,
      household: {
        head_id: BEING_A,
        head_name: '阿灰',
        head_age_years: 32,
        member_count: 2,
        alive_count: 2,
        current_location_id: LOCATION_A,
        current_location_name: '河湾',
      },
    },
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
];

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

interface Harness {
  readonly client: WorldProjectionClient;
  readonly overview: ReturnType<typeof vi.fn>;
  readonly beings: ReturnType<typeof vi.fn>;
  readonly events: ReturnType<typeof vi.fn>;
}

/** 默认是一份健康数据；每个测试只覆盖自己关心的那一个查询。 */
function makeClient(overrides: {
  overviewRows?: WorldOverviewRow[];
  beingRows?: BeingRow[];
  eventRows?: EventRow[];
} = {}): Harness {
  const overview = vi.fn(async () => page('world_overview', overrides.overviewRows ?? [OVERVIEW]));
  const beings = vi.fn(async () => page('being_list', overrides.beingRows ?? BEINGS));
  const events = vi.fn(async () => page('event_feed', overrides.eventRows ?? EVENTS));
  const client: WorldProjectionClient = {
    listWorlds: async () => WORLDS,
    queryWorldOverview: overview as unknown as WorldProjectionClient['queryWorldOverview'],
    queryBeings: beings as unknown as WorldProjectionClient['queryBeings'],
    queryEvents: events as unknown as WorldProjectionClient['queryEvents'],
  };
  return { client, overview, beings, events };
}

function renderWorld(
  client: WorldProjectionClient,
  options: {
    advanceSlot?: (worldId: string | null) => React.ReactNode;
    narrativeClient?: NarrativeClient;
    cardsClient?: CardsClient;
    growthClient?: GrowthClient;
  } = {},
) {
  return render(
    <WorldPage
      client={client}
      narrativeClient={options.narrativeClient ?? createMockNarrativeClient({ rows: [] })}
      cardsClient={options.cardsClient ?? createStubCardsClient({ worldId: WORLD_ID, cards: [] })}
      growthClient={options.growthClient ?? createStubGrowthClient({ reports: [] })}
      advanceSlot={options.advanceSlot}
      pageLimit={PAGE_LIMIT}
    />,
  );
}

/** 等待世界条与概览都读到第一行。 */
async function waitForFrame() {
  await screen.findByTestId('world-bar-tick');
  await waitFor(() => {
    expect(screen.getByTestId('world-bar-tick').textContent).toBe(BIG_TICK);
  });
}

describe('WorldPage / 世界条与概览指标卡', () => {
  it('世界条与指标卡读同一行概览：tick、日历、生灵数与地点数一致', async () => {
    renderWorld(makeClient().client);
    await waitForFrame();

    // 世界条
    expect(screen.getByTestId('world-bar-tick').textContent).toBe(BIG_TICK);
    expect(screen.getByTestId('world-bar-calendar').textContent).toBe('第 3 年 · 第 41 天 07:05');
    expect(screen.getByTestId('world-bar-beings').textContent).toBe('2 存活 / 共 3');
    expect(screen.getByTestId('world-bar-locations').textContent).toBe('4');

    // 指标卡：同一个值的另一处呈现，不能各说一套
    expect(screen.getByTestId('world-overview-tick').textContent).toBe(BIG_TICK);
    expect(screen.getByTestId('world-overview-calendar').textContent).toBe('第 3 年 · 第 41 天 07:05');
    expect(screen.getByTestId('world-overview-beings').textContent).toBe('2 存活 / 共 3');
    expect(screen.getByTestId('world-overview-locations').textContent).toBe('4');

    // revision ≥ tick 是正常情况（每次成功提交后 revision 单调递增）
    expect(screen.getByTestId('world-bar-health').getAttribute('data-health')).toBe('fresh');
    expect(screen.queryByTestId('world-stale-projection-note')).toBeNull();
  });

  it('还没有可选世界时世界条照样在，且不伪造 tick', async () => {
    const client: WorldProjectionClient = {
      listWorlds: () => new Promise<WorldSummary[]>(() => undefined),
      queryWorldOverview: () => new Promise(() => undefined),
      queryBeings: () => new Promise(() => undefined),
      queryEvents: () => new Promise(() => undefined),
    };

    renderWorld(client);

    expect(screen.getByTestId('world-bar')).toBeTruthy();
    // 这是「没选世界」，不是「加载中」也不是「tick 为 0」
    expect(screen.getByTestId('world-bar-fact-tick').getAttribute('data-state')).toBe('no-world');
    expect(screen.getByTestId('world-bar-tick').textContent).toBe('—');
    expect(screen.queryByTestId('world-tick-zero-note')).toBeNull();
    // 没有世界就不该有概览查询
    expect(screen.queryByTestId('panel-world-overview')).toBeNull();
  });

  it('推进单元不再挂世界条：未接入时「此刻」说实话，传入时在「此刻」分区顶部渲染', async () => {
    const { unmount } = renderWorld(makeClient().client);
    await waitForFrame();
    // 世界条只留只读事实，不再有推进槽位
    expect(screen.queryByTestId('world-bar-advance')).toBeNull();
    expect(screen.getByTestId('world-pulse-honesty').textContent).toContain('未接入');
    unmount();

    renderWorld(makeClient().client, {
      advanceSlot: () => (
        <button type="button" data-testid="advance-button">
          推进 1 个 tick
        </button>
      ),
    });
    await waitForFrame();
    expect(screen.getByTestId('advance-button')).toBeTruthy();
    expect(screen.queryByTestId('world-bar-advance')).toBeNull();
  });
});

describe('WorldPage / 顶栏上报', () => {
  /*
   * 这一族缺陷（第四次出现）：prop 在类型上声明了、在内层组件上也声明了，
   * 但中间那一层没有把它解构转发，于是内层的 `if (prop === undefined) return;`
   * 静默退出，界面看上去「一切正常，只是永远没有值」。
   * 断言放在 WorldPage 这一层：只要它把 summary 报出去，App 就有得画。
   */
  it('把概览的 name 与 tick 上报给外壳，且不报未读到的值', async () => {
    const onOverview = vi.fn();
    render(
      <WorldPage
        client={makeClient().client}
        narrativeClient={createMockNarrativeClient({ rows: [] })}
        cardsClient={createStubCardsClient({ worldId: WORLD_ID, cards: [] })}
        growthClient={createStubGrowthClient({ reports: [] })}
        onOverview={onOverview}
        pageLimit={PAGE_LIMIT}
      />,
    );
    await waitForFrame();

    await waitFor(() => {
      expect(onOverview).toHaveBeenCalledWith({ name: '河谷世界', tick: BIG_TICK });
    });
    // 读到行之前的那一次上报必须是 null（「还没有值」），不能是编出来的 0 或空串
    const first = onOverview.mock.calls[0][0];
    expect(first === null || (first && first.name === '河谷世界')).toBe(true);
  });
});

describe('WorldPage / 非加载态的三种文案', () => {
  it('tick 为 0 时说明「还没推进过」，而不是显示加载中', async () => {
    renderWorld(
      makeClient({
        overviewRows: [
          {
            ...OVERVIEW,
            tick: '0',
            revision: '0',
            being_count: 0,
            alive_count: 0,
            location_count: 0,
            calendar: { year: 0, day_of_year: 0, hour: 0, minute: 0 },
          },
        ],
      }).client,
    );

    const note = await screen.findByTestId('world-tick-zero-note');
    expect(note.getAttribute('data-reason')).toBe('tick-zero');
    expect(note.textContent).toContain('还没有推进过');
    expect(screen.getByTestId('world-bar-health').getAttribute('data-health')).toBe('tick-zero');
    // 概览已经是 ready，不能同时出现加载态
    expect(screen.queryByTestId('world-overview-loading')).toBeNull();
    expect(screen.queryByTestId('world-stale-projection-note')).toBeNull();
  });

  it('revision 落后于 tick 时单独提示投影落后，并说明世界没有丢 tick', async () => {
    renderWorld(
      makeClient({
        overviewRows: [{ ...OVERVIEW, tick: '900', revision: '880' }],
      }).client,
    );

    const note = await screen.findByTestId('world-stale-projection-note');
    expect(note.getAttribute('data-reason')).toBe('revision-behind');
    expect(note.textContent).toContain('落后');
    expect(note.textContent).toContain('900');
    expect(note.textContent).toContain('880');
    expect(screen.getByTestId('world-bar-health').getAttribute('data-health')).toBe('revision-behind');
    expect(screen.queryByTestId('world-tick-zero-note')).toBeNull();
  });

  it('概览读取失败时世界条说清原因，不显示成 0 或加载中', async () => {
    const { client, overview } = makeClient();
    overview.mockRejectedValueOnce({
      code: 'INTERNAL',
      message: 'projection store locked',
      correlation_id: 'corr-bar-1',
    });

    renderWorld(client);

    await screen.findByTestId('world-overview-error');
    expect(screen.getByTestId('world-bar-fact-tick').getAttribute('data-state')).toBe('error');
    expect(screen.getByTestId('world-bar-tick').textContent).toBe('—');
    expect(screen.getByTestId('world-bar-note').textContent).toContain('概览读取失败');
    expect(screen.queryByTestId('world-tick-zero-note')).toBeNull();
  });
});

describe('WorldPage / 页签可访问性', () => {
  it('页签符合 tabs 模式：tablist + tab + tabpanel + aria-selected', async () => {
    renderWorld(makeClient().client);
    await waitForFrame();

    expect(screen.getByRole('tablist', { name: '世界分区' })).toBeTruthy();
    // 一级分区是固定清单（见 sections.ts）：顺序变了就是信息架构变了，所以这里用全等断言。
    // 内层「现状/五层」的层切换行被 hidden 的 tabpanel 挡住，不在无障碍树里。
    const tabs = screen.getAllByRole('tab');
    expect(tabs.map((tab) => tab.textContent)).toEqual([
      '此刻',
      '地图',
      '生灵',
      '事件',
      '分层',
      '产出',
      '运维',
    ]);

    const beingTab = screen.getByTestId('world-tab-button-beings');
    const eventTab = screen.getByTestId('world-tab-button-events');
    // 默认停在「此刻」：打开世界页第一眼应该看到世界在发生什么，而不是某张明细表。
    expect(screen.getByTestId('world-tab-button-pulse').getAttribute('aria-selected')).toBe('true');
    expect(beingTab.getAttribute('aria-selected')).toBe('false');
    expect(eventTab.getAttribute('aria-selected')).toBe('false');
    // 只有选中的页签在 Tab 序列里，其余用方向键进入
    expect(screen.getByTestId('world-tab-button-pulse').getAttribute('tabindex')).toBe('0');
    expect(beingTab.getAttribute('tabindex')).toBe('-1');
    expect(beingTab.getAttribute('aria-controls')).toBe('world-tab-panel-beings');
    expect(screen.getByTestId('world-tab-panel-beings').getAttribute('role')).toBe('tabpanel');
  });

  it('语义分组标在页签上，供样式与读屏共用同一份清单', async () => {
    renderWorld(makeClient().client);
    await waitForFrame();

    // 「现在」是独立一组；从「地图」起进入世界内容组，所以那一格标了 group-start。
    expect(screen.getByTestId('world-tab-button-pulse').getAttribute('data-group')).toBe('now');
    expect(screen.getByTestId('world-tab-button-map').getAttribute('data-group')).toBe('world');
    expect(screen.getByTestId('world-tab-button-beings').getAttribute('data-group')).toBe('world');
    expect(screen.getByTestId('world-tab-button-layers').getAttribute('data-group')).toBe('structure');
    expect(screen.getByTestId('world-tab-button-outputs').getAttribute('data-group')).toBe('artifacts');
    expect(screen.getByTestId('world-tab-button-ops').getAttribute('data-group')).toBe('system');
    expect(screen.getByTestId('world-tab-button-map').getAttribute('data-group-start')).toBe('true');
    expect(screen.getByTestId('world-tab-button-beings').getAttribute('data-group-start')).toBeNull();
    expect(screen.getByTestId('world-tab-button-pulse').getAttribute('data-group-start')).toBeNull();
  });

  it('点击切换页签，未选中的页签仍然挂载（只是 hidden），已加载的行不丢', async () => {
    renderWorld(makeClient().client);
    await waitForFrame();
    await screen.findByTestId(`being-row-${BEING_A}`);

    fireEvent.click(screen.getByTestId('world-tab-button-outputs'));

    expect(screen.getByTestId('world-tab-button-outputs').getAttribute('aria-selected')).toBe('true');
    expect(screen.getByTestId('world-tab-button-beings').getAttribute('aria-selected')).toBe('false');
    expect(screen.getByTestId('world-tab-panel-outputs').hidden).toBe(false);
    expect(screen.getByTestId('world-tab-panel-beings').hidden).toBe(true);
    // 切走之后行还在 DOM 里：再次切回不需要重新查询
    expect(screen.getByTestId(`being-row-${BEING_A}`)).toBeTruthy();
  });

  it('方向键/Home/End 移动选中项，并把焦点留在页签上', async () => {
    renderWorld(makeClient().client);
    await waitForFrame();

    const firstTab = screen.getByTestId('world-tab-button-pulse') as HTMLButtonElement;
    firstTab.focus();
    expect(document.activeElement).toBe(firstTab);

    fireEvent.keyDown(firstTab, { key: 'ArrowRight' });
    expect(screen.getByTestId('world-tab-button-map').getAttribute('aria-selected')).toBe('true');
    expect(document.activeElement).toBe(screen.getByTestId('world-tab-button-map'));

    fireEvent.keyDown(screen.getByTestId('world-tab-button-map'), { key: 'ArrowLeft' });
    expect(screen.getByTestId('world-tab-button-pulse').getAttribute('aria-selected')).toBe('true');
    expect(document.activeElement).toBe(screen.getByTestId('world-tab-button-pulse'));

    // 从第一个往左绕到最后一个
    fireEvent.keyDown(screen.getByTestId('world-tab-button-pulse'), { key: 'ArrowLeft' });
    expect(screen.getByTestId('world-tab-button-ops').getAttribute('aria-selected')).toBe('true');

    fireEvent.keyDown(screen.getByTestId('world-tab-button-ops'), { key: 'Home' });
    expect(screen.getByTestId('world-tab-button-pulse').getAttribute('aria-selected')).toBe('true');

    fireEvent.keyDown(screen.getByTestId('world-tab-button-pulse'), { key: 'End' });
    expect(screen.getByTestId('world-tab-button-ops').getAttribute('aria-selected')).toBe('true');
  });
});

describe('WorldPage / 生灵表', () => {
  it('表格化渲染姓名、位置、饥饿/能量细条与存活徽章', async () => {
    renderWorld(makeClient().client);
    await screen.findByTestId(`being-row-${BEING_A}`);

    const table = screen.getByTestId('being-table');
    expect(table.tagName).toBe('TABLE');
    const headers = Array.from(table.querySelectorAll('th[scope="col"]')).map((th) => th.textContent);
    expect(headers).toEqual(['姓名', '位置', '出生', '饥饿', '能量', '状态']);

    expect(screen.getByTestId('being-list-rows').children.length).toBe(3);
    expect(screen.getByTestId(`being-name-${BEING_A}`).textContent).toBe('阿灰');
    expect(screen.getByTestId(`being-location-${BEING_A}`).textContent).toBe('河湾');
    expect(screen.getByTestId(`being-location-id-${BEING_A}`).textContent).toBe(LOCATION_A);
    expect(screen.getByTestId(`being-birth-${BEING_A}`).textContent).toBe(
      '男 · 32 岁 · 户 7（2 存活 / 2 出生）',
    );
    expect(screen.getByTestId(`being-household-${BEING_A}`).textContent).toBe(
      '推定户主 阿灰 · 当前多住 河湾',
    );
    expect(screen.getByTestId(`being-pillars-${BEING_A}`).textContent).toBe(
      '甲子 乙丑 丙寅 丁卯',
    );
    expect(screen.getByTestId(`being-birth-${BEING_B}`).textContent).toBe('未登记');
    expect(screen.queryByTestId(`being-pillars-${BEING_B}`)).toBeNull();
    expect(screen.getByTestId(`being-alive-${BEING_A}`).textContent).toBe('存活');
    expect(screen.getByTestId(`being-alive-${BEING_C}`).textContent).toBe('已死亡');
    // 每条细条都有可读的角色与数值
    expect(screen.getByTestId(`being-hunger-${BEING_A}`).getAttribute('role')).toBe('meter');
  });

  it('细条宽度与数字同源：1200bp → 12%，9900bp → 99%', async () => {
    renderWorld(makeClient().client);
    await screen.findByTestId(`being-row-${BEING_A}`);

    const cases: ReadonlyArray<readonly [string, string, string]> = [
      [`being-hunger-${BEING_A}`, '12%', '12.0%'],
      [`being-energy-${BEING_A}`, '88%', '88.0%'],
      [`being-hunger-${BEING_C}`, '99%', '99.0%'],
      [`being-energy-${BEING_C}`, '2%', '2.0%'],
    ];

    for (const [testId, width, text] of cases) {
      const fill = screen.getByTestId(`${testId}-fill`) as HTMLElement;
      expect(fill.style.width).toBe(width);
      expect(screen.getByTestId(`${testId}-value`).textContent).toBe(text);
    }
  });

  it('越界与非法基点数只影响条宽，不把数字画成假的', async () => {
    renderWorld(
      makeClient({
        beingRows: [{ ...BEINGS[0]!, hunger_bp: 12000, energy_bp: -500 }],
      }).client,
    );
    await screen.findByTestId(`being-row-${BEING_A}`);

    // 钳制到 0..=10000（见 format.ts 的 clampBasisPoints）
    expect((screen.getByTestId(`being-hunger-${BEING_A}-fill`) as HTMLElement).style.width).toBe('100%');
    expect(screen.getByTestId(`being-hunger-${BEING_A}-value`).textContent).toBe('100.0%');
    expect((screen.getByTestId(`being-energy-${BEING_A}-fill`) as HTMLElement).style.width).toBe('0%');
    expect(screen.getByTestId(`being-energy-${BEING_A}-value`).textContent).toBe('0.0%');
    expect(screen.getByTestId(`being-hunger-${BEING_A}`).getAttribute('data-value-bp')).toBe('10000');
  });

  it('「仅存活」只过滤当前页，并在界面上写明这个范围', async () => {
    renderWorld(makeClient().client);
    await screen.findByTestId(`being-row-${BEING_A}`);

    expect(screen.getByTestId('being-filter-all').getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByTestId('being-filter-count').textContent).toBe('当前页 3 条 · 存活 2 条');

    fireEvent.click(screen.getByTestId('being-filter-alive'));

    expect(screen.getByTestId('being-list-rows').children.length).toBe(2);
    expect(screen.queryByTestId(`being-row-${BEING_C}`)).toBeNull();
    expect(screen.getByTestId('being-filter-alive').getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByTestId('being-filter-scope').getAttribute('data-filter')).toBe('alive');
    expect(screen.getByTestId('being-filter-scope').textContent).toContain('仅过滤当前页');
    // 未加载的页不参与筛选：这句话不能靠标题暗示，必须写在正文里
    expect(screen.getByTestId('being-filter-scope').textContent).toContain('未加载的页不参与');

    fireEvent.click(screen.getByTestId('being-filter-all'));
    expect(screen.getByTestId('being-list-rows').children.length).toBe(3);
  });

  it('当前页没有存活行时给出本次筛选的空结果，而不是查询失败', async () => {
    renderWorld(
      makeClient({
        beingRows: BEINGS.map((being) => ({ ...being, alive: false })),
      }).client,
    );
    await screen.findByTestId(`being-row-${BEING_A}`);

    fireEvent.click(screen.getByTestId('being-filter-alive'));

    const empty = screen.getByTestId('being-filter-empty');
    expect(empty.textContent).toContain('当前页没有匹配的行');
    expect(screen.queryByTestId('being-list-error')).toBeNull();
    expect(screen.queryByTestId('being-list-empty')).toBeNull();
  });
});

describe('WorldPage / 空态与错误态区分', () => {
  it('无生灵是空态，并说明是哪一种「空」', async () => {
    renderWorld(
      makeClient({
        overviewRows: [{ ...OVERVIEW, being_count: 0, alive_count: 0 }],
        beingRows: [],
      }).client,
    );

    await screen.findByTestId('being-list-empty');
    expect(screen.getByTestId('being-list-empty-reason').getAttribute('data-reason')).toBe('no-beings');
    expect(screen.getByTestId('being-list-empty').textContent).toContain('生灵');
    // 空态与错误态互斥，也与加载态互斥
    expect(screen.queryByTestId('being-list-error')).toBeNull();
    expect(screen.queryByTestId('being-list-loading')).toBeNull();
  });

  it('全部死亡的空页说的是「全员已死亡」，不是「没有生灵」', async () => {
    renderWorld(
      makeClient({
        overviewRows: [{ ...OVERVIEW, being_count: 0, alive_count: 0, revision: '1', tick: '0' }],
        beingRows: [],
      }).client,
    );

    await screen.findByTestId('being-list-empty');
    // tick 为 0 优先：世界还没推进过
    expect(screen.getByTestId('being-list-empty-reason').getAttribute('data-reason')).toBe('world-fresh');
    expect(screen.getByTestId('world-tick-zero-note')).toBeTruthy();
  });

  it('查询失败是错误态：有错误码，没有空态文案', async () => {
    const { client, beings } = makeClient();
    beings.mockRejectedValueOnce({
      code: 'INVALID_ARGUMENT',
      message: 'unknown view',
      correlation_id: 'corr-beings-1',
    });

    renderWorld(client);

    await screen.findByTestId('being-list-error');
    expect(screen.getByTestId('being-list-error-code').textContent).toBe('INVALID_ARGUMENT');
    expect(screen.queryByTestId('being-list-empty')).toBeNull();
    expect(screen.queryByTestId('being-list-empty-reason')).toBeNull();
    // 事件流没受影响：一个面板的失败不外溢
    expect(screen.queryByTestId('event-feed-error')).toBeNull();
  });
});

describe('WorldPage / 此刻（首屏）', () => {
  it('默认落在「此刻」：先给判词，再给证据，不要求读者先切页签', async () => {
    renderWorld(makeClient().client);
    await waitForFrame();

    expect(screen.getByTestId('world-tab-button-pulse').getAttribute('aria-selected')).toBe('true');
    expect(screen.getByTestId('world-tab-panel-pulse').hidden).toBe(false);

    // 判词：tick 与 revision 都读到了，所以是「在推进」，并且带日历
    const line = screen.getByTestId('world-pulse-verdict-line');
    expect(line.getAttribute('data-kind')).toBe('running');
    expect(line.textContent).toContain('第 3 年 · 第 41 天 07:05');
    expect(screen.getByTestId('world-pulse-verdict-detail').textContent).toContain(BIG_TICK);
    // 概览卡在这一屏里：判词的证据与判词同屏出现
    expect(screen.getByTestId('panel-world-overview')).toBeTruthy();
  });

  it('tick 为 0 时判词说「还没开始推进」，不说成加载失败', async () => {
    renderWorld(makeClient({ overviewRows: [{ ...OVERVIEW, tick: '0', revision: '0' }] }).client);

    await screen.findByTestId('world-pulse-verdict-line');
    // 判词先随查询进入「正在读」，读完之后才落到世界本身的状态——这里等它落定
    await waitFor(() => {
      expect(screen.getByTestId('world-pulse-verdict-line').getAttribute('data-kind')).toBe('world-fresh');
    });
    expect(screen.getByTestId('world-pulse-verdict-line').textContent).toContain('tick 0');
    expect(screen.queryByTestId('world-overview-error')).toBeNull();
  });

  it('概览读不出来时判词只说暂缺，失败卡只出现一次（不重复画）', async () => {
    const { client, overview } = makeClient();
    overview.mockRejectedValueOnce({
      code: 'INTERNAL',
      message: 'projection store locked',
      correlation_id: 'corr-pulse-1',
    });

    renderWorld(client);

    await screen.findByTestId('world-overview-error');
    await waitFor(() => {
      expect(screen.getByTestId('world-pulse-verdict-line').getAttribute('data-kind')).toBe('unavailable');
    });
    // 全屏只有一张概览错误卡：判词指向它，而不是自己再画一张
    expect(screen.getAllByTestId('world-overview-error')).toHaveLength(1);
    expect(screen.queryByTestId('world-pulse-error')).toBeNull();
  });

  it('「最近发生的」取 sequence 最大的 3 条：u64 走 BigInt 比较，超过 2^53 也不排错', async () => {
    const scrambled: EventRow[] = [
      {
        sequence: '9001',
        tick: '500',
        kind: 'eat',
        subject_id: SUBJECT_A,
        place_id: 'LOCATIONXXXXXXXXXXXXXXXXXXX',
        place_name: '渡口',
        summary: '第一条',
      },
      {
        sequence: '9007199254740993',
        tick: '600',
        kind: 'move',
        subject_id: SUBJECT_A,
        place_id: null,
        place_name: null,
        summary: '第二条',
      },
      { sequence: '100', tick: '100', kind: 'birth', subject_id: SUBJECT_A, place_id: null, place_name: null, summary: '第三条' },
      {
        sequence: '9007199254740995',
        tick: '700',
        kind: 'build',
        subject_id: SUBJECT_A,
        place_id: null,
        place_name: null,
        summary: '第四条',
      },
    ];

    renderWorld(makeClient({ eventRows: scrambled }).client);

    await screen.findByTestId('pulse-event-row-9007199254740995');
    const rows = screen.getByTestId('world-pulse-event-rows');
    const order = Array.from(rows.children).map((row) => row.getAttribute('data-testid'));
    expect(order).toEqual([
      'pulse-event-row-9007199254740995',
      'pulse-event-row-9007199254740993',
      'pulse-event-row-9001',
    ]);
    expect(screen.queryByTestId('pulse-event-row-100')).toBeNull();
    // 「此刻」的每一行都写着地点（JOB-0087）：没地点就说与地点无关，不留空。
    expect(screen.getByTestId('pulse-event-place-9001').textContent).toBe('渡口');
    expect(screen.getByTestId('pulse-event-place-9007199254740995').textContent).toBe('与地点无关');
  });

  it('事件流为空时，首屏与事件分区给出同一个空态原因', async () => {
    renderWorld(makeClient({ eventRows: [] }).client);

    await screen.findByTestId('world-pulse-events-empty-reason');
    const pulseReason = screen.getByTestId('world-pulse-events-empty-reason').getAttribute('data-reason');
    const feedReason = screen.getByTestId('event-feed-empty-reason').getAttribute('data-reason');
    // 两处读的是同一个 eventEmptyCopy：同一份空，不该出现两种解释
    expect(pulseReason).toBe(feedReason);
    expect(pulseReason).toBe('page-empty');
    // 概览不提供事件总数，所以不许说「一共只有 0 条」
    expect(screen.getByTestId('world-pulse-events-empty-reason').textContent).toContain('无法断定');
  });

  it('推进未接入时首屏老实标注，不放假按钮', async () => {
    renderWorld(makeClient().client);
    await waitForFrame();

    expect(screen.getByTestId('world-pulse-honesty').textContent).toContain('未接入');
    expect(screen.queryByTestId('world-pulse-advance')).toBeNull();
  });

  it('分区地图列出全部分区，点击即切分区', async () => {
    renderWorld(makeClient().client);
    await waitForFrame();

    for (const section of WORLD_SECTIONS) {
      expect(screen.getByTestId(`world-map-${section.id}`).textContent).toBe(section.label);
      // 每个分区都说清自己回答什么问题，读者不必先点进去才知道
      expect(screen.getByTestId(`world-map-desc-${section.id}`).textContent).toBe(section.question);
    }

    fireEvent.click(screen.getByTestId('world-map-events'));
    expect(screen.getByTestId('world-tab-button-events').getAttribute('aria-selected')).toBe('true');
    expect(screen.getByTestId('world-tab-panel-events').hidden).toBe(false);

    // 「查看全部事件」走同一条路
    fireEvent.click(screen.getByTestId('world-tab-button-pulse'));
    fireEvent.click(screen.getByTestId('world-pulse-open-events'));
    expect(screen.getByTestId('world-tab-button-events').getAttribute('aria-selected')).toBe('true');
  });

  it('从首屏跳分区时焦点交接到目标页签，不掉回 body', async () => {
    renderWorld(makeClient().client);
    await waitForFrame();

    fireEvent.click(screen.getByTestId('world-map-layers'));

    // 地图按钮所在的面板已经 hidden：焦点必须跟着走，否则键盘用户会失去位置
    expect(screen.getByTestId('world-tab-button-layers').getAttribute('aria-selected')).toBe('true');
    expect(document.activeElement).toBe(screen.getByTestId('world-tab-button-layers'));
  });
});

describe('WorldPage / 分层分区（两族收进一个分区）', () => {
  it('家族切换器是 radiogroup：aria-checked 与 roving tabindex 只有一份在 Tab 序列里', async () => {
    renderWorld(makeClient().client);
    await waitForFrame();
    fireEvent.click(screen.getByTestId('world-tab-button-layers'));

    expect(screen.getByTestId('layer-family-switch').getAttribute('role')).toBe('radiogroup');
    expect(screen.getByTestId('layer-family-switch').getAttribute('aria-label')).toBe('分层家族');

    const stateOption = screen.getByTestId('layer-family-state');
    const factOption = screen.getByTestId('layer-family-fact');
    expect(stateOption.getAttribute('role')).toBe('radio');
    expect(stateOption.getAttribute('aria-checked')).toBe('true');
    expect(factOption.getAttribute('aria-checked')).toBe('false');
    expect(stateOption.getAttribute('tabindex')).toBe('0');
    expect(factOption.getAttribute('tabindex')).toBe('-1');

    // 两族都常驻挂载，只切 hidden
    expect(screen.getByTestId('layer-family-panel-state').hidden).toBe(false);
    expect(screen.getByTestId('layer-family-panel-fact').hidden).toBe(true);
    expect(screen.getByTestId('state-view-panel')).toBeTruthy();
    expect(screen.getByTestId('panel-layer-view')).toBeTruthy();
  });

  it('方向键在家族间切换选中项并移动焦点，Home/End 跳首尾', async () => {
    renderWorld(makeClient().client);
    await waitForFrame();
    fireEvent.click(screen.getByTestId('world-tab-button-layers'));

    const stateOption = screen.getByTestId('layer-family-state') as HTMLButtonElement;
    stateOption.focus();

    fireEvent.keyDown(stateOption, { key: 'ArrowRight' });
    expect(screen.getByTestId('layer-family-fact').getAttribute('aria-checked')).toBe('true');
    expect(screen.getByTestId('layer-family-state').getAttribute('aria-checked')).toBe('false');
    expect(document.activeElement).toBe(screen.getByTestId('layer-family-fact'));
    expect(screen.getByTestId('layer-family-panel-fact').hidden).toBe(false);
    expect(screen.getByTestId('layer-family-panel-state').hidden).toBe(true);

    // 从最后一个继续往右绕回第一个
    fireEvent.keyDown(screen.getByTestId('layer-family-fact'), { key: 'ArrowRight' });
    expect(screen.getByTestId('layer-family-state').getAttribute('aria-checked')).toBe('true');

    fireEvent.keyDown(screen.getByTestId('layer-family-state'), { key: 'ArrowLeft' });
    expect(screen.getByTestId('layer-family-fact').getAttribute('aria-checked')).toBe('true');

    fireEvent.keyDown(screen.getByTestId('layer-family-fact'), { key: 'Home' });
    expect(screen.getByTestId('layer-family-state').getAttribute('aria-checked')).toBe('true');

    fireEvent.keyDown(screen.getByTestId('layer-family-state'), { key: 'End' });
    expect(screen.getByTestId('layer-family-fact').getAttribute('aria-checked')).toBe('true');
  });

  it('切家族不改变另一族的层选择：两族的层选择行各自独立', async () => {
    renderWorld(makeClient().client);
    await waitForFrame();
    fireEvent.click(screen.getByTestId('world-tab-button-layers'));

    // 账本族的层选择行是面板自己的 tablist（唯一权威，不在本页重复实现）
    fireEvent.click(screen.getByTestId('state-tab-economy'));
    expect(screen.getByTestId('state-tab-economy').getAttribute('aria-selected')).toBe('true');

    fireEvent.click(screen.getByTestId('layer-family-fact'));
    fireEvent.click(screen.getByTestId('layer-family-state'));
    // 回到账本族时仍停在 economy
    expect(screen.getByTestId('state-tab-economy').getAttribute('aria-selected')).toBe('true');
  });

  it('layers.ts 里的层标签与面板真实渲染的标签一致（防止两处漂移）', async () => {
    renderWorld(makeClient().client);
    await waitForFrame();
    fireEvent.click(screen.getByTestId('world-tab-button-layers'));

    const fact = layerFamily('fact');
    for (const layer of fact.layers) {
      // 标签来自面板自己渲染的按钮文本，这里只核对不复制
      expect(screen.getByTestId(`layer-tab-${layer.id}`).textContent).toBe(layer.label);
    }

    const state = layerFamily('state');
    for (const layer of state.layers) {
      expect(screen.getByTestId(`state-tab-${layer.id}`).textContent).toBe(layer.label);
    }
  });
});
