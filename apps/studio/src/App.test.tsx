import { invoke } from '@tauri-apps/api/core';
import type { AppInfoDto } from '@worldcreation/contracts';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { App, NAV_PAGES, PAGES } from './App';
import { createStubApprovalClient } from './approvals/client';
import { createStubStateViewClient } from './state/client';
import { pendingRow } from './approvals/fixtures';
import { createMockAiClient } from './ai/client';
import type { AiStatus } from './ai/status';
import { createMockDiagnosticsClient } from './diagnostics/client';
import { createMockNarrativeClient } from './narrative/client';
import { createStubCardsClient } from './cards/client';
import { createMockClient } from './projection/client';
import { createMockUniverseMapClient } from './universe/client';
import type { UniverseMapOptions } from './universe/client';
import type { PlanetRow, StarSystemRow } from './universe/types';
import type { WorldSummary } from '@worldcreation/contracts';
import { createStubAdvanceClient } from './advance/client';
import { advanceReport } from './advance/fixtures';
import { fixtureLayerViewClient } from './views/fixtures';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const invokeMock = vi.mocked(invoke);

/**
 * 这里的两个接缝都是刻意注入的：世界页面现在还会挂载 AI
 * 面板，若不注入 AI 客户端，它的生产 Tauri 客户端就会成为
 * 仅剩的 IPC 调用——破坏下面“完全不 invoke”的断言。
 */
const AI_OFF: AiStatus = {
  enabled: false,
  mode: 'disabled',
  queued: 0,
  in_flight: 0,
  proposals_accepted: '0',
  proposals_rejected: '0',
  proposals_expired: '0',
  requests_dropped: '0',
  last_error: null,
  model_id: null,
  last_latency_ms: null,
};

const AI_CLIENT = createMockAiClient(AI_OFF);

/**
 * 世界页面还会挂载叙事面板（JOB-0025），否则它的生产
 * 客户端就会成为这些测试里剩下的 IPC 调用。一个空的
 * mock store 会渲染该面板的空状态——这是真实状态，不是桩——并
 * 让下面每条“完全不 invoke”的断言仍然诚实。
 */
const NARRATIVE_CLIENT = createMockNarrativeClient();

/**
 * 世界页面还会挂载卡片面板（JOB-0027）。它的生产客户端
 * 否则就会成为剩下的 IPC 调用，因此这里注入一个内存卡片 store：
 * “这个世界没有卡片”是该面板的一个真实状态，而不是它的桩。
 */
const CARDS_CLIENT = createStubCardsClient({ worldId: 'world-1', cards: [] });

/**
 * 世界页面还会挂载诊断面板（JOB-0030）。它的生产
 * 客户端否则就会成为剩下的 IPC 调用（`diagnostics_report`），因此
 * 这里注入一份 mock 报告：面板随之渲染真实的零计数、一个
 * 空的环形缓冲和没有进程采样，这是该面板的真实状态，而不是
 * 它的桩——下面“完全不 invoke”的断言因而保持诚实。
 */
const DIAGNOSTICS_CLIENT = createMockDiagnosticsClient();

/**
 * 世界页面还会挂载图层视图面板（五个 `world_layer_view`
 * 读模型），它在挂载时就会读取。它的生产客户端否则就会成为
 * 剩下的 IPC 调用，因此这里注入一个内存桩，为每个图层各持一份 fixture，并在
 * 此处注入：面板于是渲染真实行，而不是被桩住的状态。
 */
const LAYER_VIEW_CLIENT = fixtureLayerViewClient('world-1');

/**
 * 右侧 Agent 栏在 App 里常驻，所以它一挂载就会读一次审批队列。生产 client 会直接
 * `invoke('approval_list')`，因此凡是断言「一次 IPC 都没发生」的测试都必须注入替身；
 * 空队列是一个真实状态，不是桩。
 */
const APPROVALS_CLIENT = createStubApprovalClient();

/**
 * 「现状」四层的替身：世界页的页签全部常驻挂载，所以这个面板一进页面就会读一次。
 * 用空世界而不是让测试去打真 invoke —— 空世界是「什么都没长出来」的真实读数，
 * 而真 invoke 会让 `not.toHaveBeenCalled()` 那类断言失去意义。
 */
const STATE_VIEW_CLIENT = createStubStateViewClient();

const WORLDS: WorldSummary[] = [
  { world_id: 'world-1', name: '河谷世界', tick: '0', revision: '1' },
];

const readyInfo: AppInfoDto = {
  app_version: '0.1.0-probe',
  contract_version: '0.1.0',
  schema_version: 1,
  data_dir: 'C:\\Users\\dev\\AppData\\Roaming\\WorldCreation',
  correlation_id: 'corr-ready-001',
  view_mode: 'studio',
};

/** 应用信息探针现在只是两页中的一页，因此这些测试直接打开它。 */
function renderAppInfo(loader?: () => Promise<AppInfoDto>) {
  const props =
    loader === undefined
      ? { initialPage: 'app-info' as const, approvalsClient: APPROVALS_CLIENT }
      : { initialPage: 'app-info' as const, loader, approvalsClient: APPROVALS_CLIENT };
  return render(<App {...props} />);
}

beforeEach(() => {
  invokeMock.mockReset();
});

/** 每个用例结束都清掉注入的宿主替身，免得 matchMedia 泄漏到下一个用例。 */
afterEach(() => {
  vi.unstubAllGlobals();
});

describe('App navigation', () => {
  it('defaults to the world page and switches to the app-info probe', async () => {
    render(
      <App
        client={createMockClient()}
        aiClient={AI_CLIENT}
        narrativeClient={NARRATIVE_CLIENT}
        cardsClient={CARDS_CLIENT}
        diagnosticsClient={DIAGNOSTICS_CLIENT}
        layerViewClient={LAYER_VIEW_CLIENT}
        stateViewClient={STATE_VIEW_CLIENT}
        approvalsClient={APPROVALS_CLIENT}
        loader={() => new Promise<AppInfoDto>(() => undefined)}
      />,
    );

    expect(screen.getByTestId('nav-world').getAttribute('aria-current')).toBe('page');
    expect(screen.queryByTestId('nav-app-info')?.getAttribute('aria-current')).toBeNull();
    expect(await screen.findByTestId('studio-world')).toBeTruthy();
    // mock 客户端不声明任何世界，于是页面停在世界列表的
    // 空状态：没有 world_id 就不允许发出任何投影查询
    // （contract §5.3 第 1 条）。
    expect(await screen.findByTestId('world-list-empty')).toBeTruthy();

    fireEvent.click(screen.getByTestId('nav-app-info'));

    expect(screen.getByTestId('nav-app-info').getAttribute('aria-current')).toBe('page');
    expect(screen.getByTestId('state-loading')).toBeTruthy();
    expect(screen.queryByTestId('studio-world')).toBeNull();
    // 投影客户端已注入，因此探测 app-info 是唯一的 IPC 调用。
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('mounts the projection panels once the client lists a world', async () => {
    render(
      <App
        client={createMockClient({ worlds: WORLDS })}
        aiClient={AI_CLIENT}
        narrativeClient={NARRATIVE_CLIENT}
        cardsClient={CARDS_CLIENT}
        diagnosticsClient={DIAGNOSTICS_CLIENT}
        layerViewClient={LAYER_VIEW_CLIENT}
        stateViewClient={STATE_VIEW_CLIENT}
        approvalsClient={APPROVALS_CLIENT}
      />,
    );

    // 第一个世界被自动选中，随后查询各个空面板。
    expect(
      await screen.findByTestId('world-option-world-1'),
    ).toBeTruthy();
    expect((screen.getByTestId('world-selector') as HTMLSelectElement).value).toBe('world-1');
    expect(await screen.findByTestId('world-overview-empty')).toBeTruthy();
    expect(screen.getByTestId('being-list-empty')).toBeTruthy();
    expect(screen.getByTestId('event-feed-empty')).toBeTruthy();
    expect(invokeMock).not.toHaveBeenCalled();
  });
});

describe('App / app-info probe', () => {
  it('renders the ready state with versions and a visible correlation id', async () => {
    invokeMock.mockResolvedValue(readyInfo);

    renderAppInfo();

    const ready = await screen.findByTestId('state-ready');
    expect(ready.textContent).toContain('已就绪');
    expect(screen.getByTestId('app-version').textContent).toBe('0.1.0-probe');
    expect(screen.getByTestId('contract-version').textContent).toBe('0.1.0');
    expect(screen.getByTestId('schema-version').textContent).toBe('1');
    expect(screen.getByTestId('data-dir').textContent).toBe(readyInfo.data_dir);
    expect(screen.getByTestId('view-mode').textContent).toBe('studio');
    expect(screen.getByTestId('correlation-id').textContent).toBe('corr-ready-001');
    expect(screen.getByTestId('correlation-id-copy')).toBeTruthy();
    expect(screen.queryByTestId('state-error')).toBeNull();
    expect(invokeMock).toHaveBeenCalledWith('get_app_info', { request: { view_mode: 'studio' } });
  });

  it('renders the typed-error state for an INVALID_ARGUMENT rejection', async () => {
    invokeMock.mockRejectedValue({
      code: 'INVALID_ARGUMENT',
      message: 'unknown view_mode "wizard"; expected one of ["studio", "headless"]',
      correlation_id: 'corr-bad-002',
    });

    renderAppInfo();

    const errorState = await screen.findByTestId('state-error');
    expect(errorState.textContent).toContain('调用失败');
    expect(screen.getByTestId('error-code').textContent).toBe('INVALID_ARGUMENT');
    expect(screen.getByTestId('error-message').textContent).toContain('wizard');
    expect(screen.getByTestId('error-correlation-id').textContent).toBe('corr-bad-002');
    expect(screen.getByTestId('error-correlation-id-copy')).toBeTruthy();
    expect(screen.queryByTestId('state-backpressure')).toBeNull();
    expect(screen.queryByTestId('state-ready')).toBeNull();
  });

  it('renders the distinct backpressure explanation instead of a generic failure', async () => {
    invokeMock.mockRejectedValue({
      code: 'BACKPRESSURE',
      message: 'tick budget exceeded at 20x speed',
      correlation_id: 'corr-bp-003',
    });

    renderAppInfo();

    const backpressure = await screen.findByTestId('state-backpressure');
    expect(backpressure.textContent).toContain('BACKPRESSURE');
    expect(screen.getByTestId('backpressure-explanation').textContent).toContain('无法跟上');
    expect(screen.getByTestId('backpressure-code').textContent).toBe('BACKPRESSURE');
    expect(screen.getByTestId('backpressure-message').textContent).toContain('20x');
    expect(screen.getByTestId('backpressure-correlation-id').textContent).toBe('corr-bp-003');
    // 通用错误面板不得吞掉专用状态。
    expect(screen.queryByTestId('state-error')).toBeNull();
  });

  it('still shows the typed code when the platform rejects with a JSON string', async () => {
    invokeMock.mockRejectedValue(
      JSON.stringify({
        code: 'INVALID_ARGUMENT',
        message: 'unknown view_mode "wizard"',
        correlation_id: 'corr-string-004',
      }),
    );

    renderAppInfo();

    await screen.findByTestId('state-error');
    expect(screen.getByTestId('error-code').textContent).toBe('INVALID_ARGUMENT');
    expect(screen.getByTestId('error-correlation-id').textContent).toBe('corr-string-004');
  });

  it('renders the empty state when the probe succeeds without a data dir', async () => {
    invokeMock.mockResolvedValue({ ...readyInfo, data_dir: '   ', correlation_id: 'corr-empty-005' });

    renderAppInfo();

    const empty = await screen.findByTestId('state-empty');
    expect(empty.textContent).toContain('尚未配置数据目录');
    expect(screen.getByTestId('empty-correlation-id').textContent).toBe('corr-empty-005');
    expect(screen.queryByTestId('state-ready')).toBeNull();
  });

  it('renders the loading state before the probe settles', () => {
    renderAppInfo(() => new Promise<AppInfoDto>(() => undefined));

    expect(screen.getByTestId('state-loading').textContent).toContain('正在读取');
  });
});
const UNIVERSE_PLANET: PlanetRow = {
  planet_id: 'PLTNAV0000000000000000000A',
  name: '导航岩原',
  orbit_index: 0,
  lod: 'full',
  kind: 'rocky',
  mean_temperature_milli_c: 2_621_440,
  mass_earth_milli: 1000,
  has_life: true,
};

const UNIVERSE_SYSTEMS: StarSystemRow[] = [
  {
    system_index: 0,
    world_seed: '4242',
    star: { name: '导航恒星', spectral_class: 'K', luminosity_milli: 700, age_gyr_milli: 5000 },
    planets: [UNIVERSE_PLANET],
  },
];

/**
 * 星图是与世界视图、app-info 探测并列的第三个页面。它
 * 只读，并由一个十进制 u64 作种子，因此这里的导航从不需要 world_id。
 */
describe('App / star map navigation', () => {
  it('keeps the star map in the navigation (re-enabled after JOB-0088)', async () => {
    render(
      <App
        client={createMockClient({ worlds: WORLDS })}
        aiClient={AI_CLIENT}
        narrativeClient={NARRATIVE_CLIENT}
        cardsClient={CARDS_CLIENT}
        diagnosticsClient={DIAGNOSTICS_CLIENT}
        layerViewClient={LAYER_VIEW_CLIENT}
        stateViewClient={STATE_VIEW_CLIENT}
        approvalsClient={APPROVALS_CLIENT}
        universeClient={createMockUniverseMapClient({
          universeSeed: '1',
          systems: UNIVERSE_SYSTEMS,
        })}
      />,
    );

    await screen.findByTestId('world-option-world-1');

    // JOB-0088 把星图放回导航：入口在，但选中之前不渲染那一页。
    // 选星球改在地图上做，星图自己退回「按种子看星系」，所以两个入口同时存在。
    expect(screen.queryByTestId('nav-universe')).toBeTruthy();
    expect(screen.queryByTestId('studio-universe')).toBeNull();
  });

  it('renders the parked star map when it is opened directly, and nothing else', async () => {
    const universeClient = createMockUniverseMapClient({
      universeSeed: '1',
      systems: UNIVERSE_SYSTEMS,
    });
    render(
      <App
        initialPage="universe"
        client={createMockClient()}
        aiClient={AI_CLIENT}
        narrativeClient={NARRATIVE_CLIENT}
        cardsClient={CARDS_CLIENT}
        diagnosticsClient={DIAGNOSTICS_CLIENT}
        layerViewClient={LAYER_VIEW_CLIENT}
        stateViewClient={STATE_VIEW_CLIENT}
        approvalsClient={APPROVALS_CLIENT}
        universeClient={universeClient}
      />,
    );

    expect(await screen.findByTestId('studio-universe')).toBeTruthy();
    expect(await screen.findByTestId('system-row-0')).toBeTruthy();
    expect(screen.getByTestId(`planet-${UNIVERSE_PLANET.planet_id}`)).toBeTruthy();
    expect(screen.queryByTestId('studio-world')).toBeNull();
    // 注入客户端：导航绝不能抵达 Tauri 传输层。
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('queries the star map with a decimal string seed, never a number', async () => {
    const calls: UniverseMapOptions[] = [];
    render(
      <App
        initialPage="universe"
        client={createMockClient()}
        aiClient={AI_CLIENT}
        narrativeClient={NARRATIVE_CLIENT}
        cardsClient={CARDS_CLIENT}
        diagnosticsClient={DIAGNOSTICS_CLIENT}
        layerViewClient={LAYER_VIEW_CLIENT}
        stateViewClient={STATE_VIEW_CLIENT}
        approvalsClient={APPROVALS_CLIENT}
        universeClient={{
          loadUniverseMap(options) {
            calls.push(options);
            return createMockUniverseMapClient({
              universeSeed: options.universeSeed,
              systems: UNIVERSE_SYSTEMS,
            }).loadUniverseMap(options);
          },
        }}
      />,
    );

    await screen.findByTestId('system-row-0');

    expect(calls).toHaveLength(1);
    expect(typeof calls[0]?.universeSeed).toBe('string');
    expect(calls[0]?.universeSeed).toBe('1');
    expect(calls[0]?.cursor).toBeNull();
  });

  it('can navigate back from the parked star map to the world page', async () => {
    render(
      <App
        initialPage="universe"
        client={createMockClient({ worlds: WORLDS })}
        aiClient={AI_CLIENT}
        narrativeClient={NARRATIVE_CLIENT}
        cardsClient={CARDS_CLIENT}
        diagnosticsClient={DIAGNOSTICS_CLIENT}
        layerViewClient={LAYER_VIEW_CLIENT}
        stateViewClient={STATE_VIEW_CLIENT}
        approvalsClient={APPROVALS_CLIENT}
        universeClient={createMockUniverseMapClient({
          universeSeed: '1',
          systems: UNIVERSE_SYSTEMS,
        })}
      />,
    );

    await screen.findByTestId('studio-universe');

    fireEvent.click(screen.getByTestId('nav-world'));

    expect(screen.getByTestId('nav-world').getAttribute('aria-current')).toBe('page');
    expect(await screen.findByTestId('studio-world')).toBeTruthy();
    expect(screen.queryByTestId('studio-universe')).toBeNull();
  });
});

/**
 * 审批队列（JOB-0061）拿到的是独立页面而不是世界面板，因为该
 * 队列是进程级的：`approval_list` 不接受 `world_id`，行存放在
 * `<data_dir>/agent/` 下的 approvals store 里，而一个等待人工处理的请求会比任何
 * 一次存档活得更久。
 * 这条测试就是该决定的接线证据。
 */
describe('App navigation / approval queue', () => {
  it('reaches the approval queue as its own page, not a world panel', async () => {
    const approvalsClient = createStubApprovalClient({ rows: [pendingRow()] });

    render(
      <App
        client={createMockClient()}
        aiClient={AI_CLIENT}
        narrativeClient={NARRATIVE_CLIENT}
        cardsClient={CARDS_CLIENT}
        diagnosticsClient={DIAGNOSTICS_CLIENT}
        layerViewClient={LAYER_VIEW_CLIENT}
        stateViewClient={STATE_VIEW_CLIENT}
        approvalsClient={approvalsClient}
      />,
    );

    // 队列不属于世界页面：选择世界不得挂载它。
    expect(screen.queryByTestId('panel-approvals')).toBeNull();

    fireEvent.click(screen.getByTestId('nav-approvals'));

    expect(screen.getByTestId('nav-approvals').getAttribute('aria-current')).toBe('page');
    expect(await screen.findByTestId('approvals-page')).toBeTruthy();
    // 排队中的请求不是许可，一直到应用层也是如此。
    const row = await screen.findByTestId('approvals-row-1');
    expect(row.getAttribute('data-granted')).toBe('false');
    expect(screen.getByTestId('approvals-row-1-not-granted').textContent).toContain(
      '还没有任何权限',
    );
  });
});

/**
 * 外壳（UI-SHELL）：导航表、顶栏与折叠态。
 *
 * 这些用例只钉外壳承诺过的东西：页面表与既有 testid 的对应关系、顶栏缺值时不伪造
 * 数字、窄窗口折叠后标签仍是可访问名。像素、颜色和动画不在断言范围内。
 */
describe('App shell / page table and topbar', () => {
  it('PAGES 覆盖全部页面 id，且沿用既有 nav-* 断言锚点', () => {
    expect(PAGES.map((entry) => entry.id)).toEqual([
      'world',
      'content',
      'media',
      'universe',
      'approvals',
      'app-info',
    ]);
    expect(PAGES.map((entry) => entry.testId)).toEqual([
      'nav-world',
      'nav-content',
      'nav-media',
      'nav-universe',
      'nav-approvals',
      'nav-app-info',
    ]);
    // JOB-0088：星图重新启用，当前没有搁置项——NAV_PAGES 与 PAGES 同序等长。
    expect(PAGES.filter((entry) => entry.parked).map((entry) => entry.id)).toEqual([]);
    expect(NAV_PAGES.map((entry) => entry.id)).toEqual([
      'world',
      'content',
      'media',
      'universe',
      'approvals',
      'app-info',
    ]);
    // 每项都得能自己渲染出一页：缺组件就等于导航点了没反应。
    for (const entry of PAGES) {
      expect(entry.component).toBeTypeOf('function');
      expect(entry.label.length).toBeGreaterThan(0);
      expect(entry.icon).toBeTruthy();
    }
  });

  it('顶栏缺省时不猜数字：未选择世界、— 与「AI 未接入」', () => {
    render(<App initialPage="app-info" approvalsClient={APPROVALS_CLIENT} loader={async () => readyInfo} />);

    // 应用名在左侧栏的品牌块上；顶栏只写「现在在哪一页」。
    expect(screen.getByTestId('studio-brand').textContent).toContain('WorldCreation');
    expect(screen.getByTestId('studio-topbar').textContent).toContain('应用信息');

    const world = screen.getByTestId('topbar-world');
    expect(world.getAttribute('data-state')).toBe('missing');
    expect(world.textContent).toContain('未选择世界');

    const tick = screen.getByTestId('topbar-tick');
    expect(tick.getAttribute('data-state')).toBe('missing');
    expect(tick.textContent).toContain('—');
    // 缺 tick 时绝不显示 0：0 是一个合法 tick，「不知道」不是。
    expect(tick.textContent).not.toContain('0');

    const ai = screen.getByTestId('topbar-ai');
    expect(ai.textContent).toContain('AI 未接入');
    expect(ai.getAttribute('data-variant')).toBe('quiet');

    const pending = screen.getByTestId('topbar-pending');
    expect(pending.textContent).toContain('—');
    expect(pending.textContent).not.toContain('0');
    expect(pending.getAttribute('data-variant')).toBe('quiet');
  });

  it('顶栏只渲染传进来的数据，不自己调 IPC', async () => {
    render(
      <App
        client={createMockClient({ worlds: WORLDS })}
        aiClient={AI_CLIENT}
        narrativeClient={NARRATIVE_CLIENT}
        cardsClient={CARDS_CLIENT}
        diagnosticsClient={DIAGNOSTICS_CLIENT}
        layerViewClient={LAYER_VIEW_CLIENT}
        stateViewClient={STATE_VIEW_CLIENT}
        approvalsClient={APPROVALS_CLIENT}
        worldName="河谷世界"
        tick="128"
        aiEnabled
        pendingApprovals={3}
      />,
    );

    expect(screen.getByTestId('topbar-world').textContent).toContain('河谷世界');

    const tick = screen.getByTestId('topbar-tick');
    expect(tick.textContent).toContain('128');
    // 数字带单位，否则 128 是 tick 还是毫秒分不清（docs/07 §5）。
    expect(tick.textContent).toContain('tick');

    expect(screen.getByTestId('topbar-ai').textContent).toContain('AI 已启用');

    const pending = screen.getByTestId('topbar-pending');
    expect(pending.textContent).toContain('3');
    expect(pending.getAttribute('data-variant')).toBe('warn');

    // 顶栏数据全部来自 props，所以这里仍然不该发生任何 IPC。
    await screen.findByTestId('world-option-world-1');
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('待审批为 0 时显示真实的 0，而不是缺值', () => {
    render(
      <App initialPage="app-info" approvalsClient={APPROVALS_CLIENT} pendingApprovals={0} loader={async () => readyInfo} />,
    );

    const pending = screen.getByTestId('topbar-pending');
    expect(pending.textContent).toContain('0');
    expect(pending.getAttribute('data-variant')).toBe('quiet');
  });

  it('宽窗口下导航常驻图标加文字', () => {
    render(<App initialPage="app-info" approvalsClient={APPROVALS_CLIENT} loader={async () => readyInfo} />);

    // 本仓 jsdom 没有 matchMedia，useMediaQuery 取 fallback=true，即桌面宽度。
    expect(screen.getByTestId('studio-app').getAttribute('data-nav')).toBe('expanded');
    expect(screen.getByTestId('nav-world').textContent).toContain('世界');
    expect(screen.getByRole('navigation', { name: '主导航' })).toBeTruthy();
  });

  it('窄窗口折叠成图标条，但标签仍是可访问名', () => {
    vi.stubGlobal('matchMedia', (query: string) => ({
      matches: false,
      media: query,
      onchange: null,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
      addListener: () => undefined,
      removeListener: () => undefined,
      dispatchEvent: () => false,
    }));

    render(<App initialPage="app-info" approvalsClient={APPROVALS_CLIENT} loader={async () => readyInfo} />);

    expect(screen.getByTestId('studio-app').getAttribute('data-nav')).toBe('compact');
    // 折叠用视觉裁剪而不是 display:none，所以名字仍在 accessibility tree 里。
    expect(screen.getByRole('button', { name: '世界' })).toBeTruthy();
    expect(screen.getByTestId('nav-app-info').textContent).toContain('应用信息');
  });
});

/**
 * 主题开关在外壳里是「设置」，不是「页面状态」：它得同时做到三件事——
 * 换掉根元素上的 data-theme、把选择写进存储、让三档按钮的 aria-pressed 跟上。
 * 这三件事分别对应颜色、下次打开、读屏，缺一件就会出现「看着换了但读屏没换」这类分叉。
 */
describe('App / theme', () => {
  beforeEach(() => {
    // 上一个用例写进 jsdom localStorage 的选择会带到下一个用例的 initTheme 里，
    // 让「默认跟随系统」这类断言时好时坏。
    window.localStorage.clear();
    document.documentElement.removeAttribute('data-theme');
  });

  afterEach(() => {
    window.localStorage.clear();
    document.documentElement.removeAttribute('data-theme');
  });

  it('没有存储时跟随系统：系统亮色就落 light', () => {
    render(<App initialPage="app-info" approvalsClient={APPROVALS_CLIENT} loader={async () => readyInfo} />);

    // jsdom 没有 matchMedia 时 useMediaQuery 取 fallback=false，也就是「系统不是暗色」。
    expect(document.documentElement.getAttribute('data-theme')).toBe('light');
    expect(screen.getByTestId('theme-system').getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByTestId('theme-dark').getAttribute('aria-pressed')).toBe('false');
  });

  it('点「暗」：根属性换掉，选择写进存储', () => {
    render(<App initialPage="app-info" approvalsClient={APPROVALS_CLIENT} loader={async () => readyInfo} />);

    fireEvent.click(screen.getByTestId('theme-dark'));

    expect(document.documentElement.getAttribute('data-theme')).toBe('dark');
    expect(screen.getByTestId('theme-dark').getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByTestId('theme-system').getAttribute('aria-pressed')).toBe('false');
    // 存的是「用户选了暗」，不是「解析成了暗」——跟随系统那档必须保持可回到原状。
    expect(window.localStorage.getItem('worldcreation.studio.theme')).toBe('dark');
  });

  it('点回「自动」：重新按系统解析，并清掉显式选择', () => {
    render(<App initialPage="app-info" approvalsClient={APPROVALS_CLIENT} loader={async () => readyInfo} />);

    fireEvent.click(screen.getByTestId('theme-dark'));
    expect(document.documentElement.getAttribute('data-theme')).toBe('dark');

    fireEvent.click(screen.getByTestId('theme-system'));
    expect(document.documentElement.getAttribute('data-theme')).toBe('light');
    expect(window.localStorage.getItem('worldcreation.studio.theme')).toBe('system');
  });

  it('系统偏好暗色时，「自动」落 dark 而不是 light', () => {
    vi.stubGlobal('matchMedia', (query: string) => ({
      matches: query === '(prefers-color-scheme: dark)',
      media: query,
      onchange: null,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
      addListener: () => undefined,
      removeListener: () => undefined,
      dispatchEvent: () => false,
    }));

    render(<App initialPage="app-info" approvalsClient={APPROVALS_CLIENT} loader={async () => readyInfo} />);

    expect(document.documentElement.getAttribute('data-theme')).toBe('dark');
    expect(screen.getByTestId('theme-system').getAttribute('aria-pressed')).toBe('true');
  });
});

describe('App / advance slot', () => {
  it('puts the advance control on the world page and advances the selected world', async () => {
    const advance = createStubAdvanceClient({ reports: [advanceReport({ from_tick: '0', to_tick: '10' })] });

    render(
      <App
        client={createMockClient({ worlds: WORLDS })}
        aiClient={AI_CLIENT}
        narrativeClient={NARRATIVE_CLIENT}
        cardsClient={CARDS_CLIENT}
        diagnosticsClient={DIAGNOSTICS_CLIENT}
        layerViewClient={LAYER_VIEW_CLIENT}
        stateViewClient={STATE_VIEW_CLIENT}
        approvalsClient={APPROVALS_CLIENT}
        advanceClient={advance}
      />,
    );

    // 控件挂上了，而且挂的是自动选中的那个世界——不是 null，也不是别的世界。
    expect(await screen.findByTestId('panel-advance')).toBeTruthy();
    expect(await screen.findByTestId('world-option-world-1')).toBeTruthy();

    fireEvent.click(await screen.findByTestId('advance-10'));

    /*
     * 这里不断言 `advance-report`：推进成功后外壳会把整页重挂载（key 带推进纪元），
     * 控件随之重来一遍，报告节点已经不在树上了。这个代价是有意的——不重挂载的话，
     * 顶栏 tick 变了而面板里每一行还是旧 tick 的事实，等于把旧世界当新世界展示。
     * 报告本身由 AdvanceControl.test.tsx 覆盖。
     */
    await waitFor(() => {
      expect(advance.calls).toHaveLength(1);
    });
    expect(advance.calls[0]).toEqual({ worldId: 'world-1', ticks: 10 });

    // 顶栏显示的是推进后的 tick，而不是列表里那个旧的 0。
    await waitFor(() => {
      expect(screen.getByTestId('topbar-tick').textContent).toContain('10');
    });
    expect(invokeMock).not.toHaveBeenCalled();
  });
});
