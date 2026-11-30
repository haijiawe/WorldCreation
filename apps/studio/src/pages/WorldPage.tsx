/**
 * Studio「世界」页（JOB-0004 起，三层信息架构重构）。
 *
 * 三层结构，从上到下：
 * 1. **世界条**（`world/WorldBar.tsx`）：世界选择、tick、日历、生灵数/地点数，
 *    外加一个留给推进单元的 `advanceSlot`。任何分区下都在，位置固定。
 * 2. **分区页签**（`world/WorldTabs.tsx`）：此刻 / 生灵 / 事件 / 分层 / 产出 / 运维。
 *    分区清单与顺序的唯一权威是 `world/sections.ts`（「此刻」里的分区地图也从它派生）。
 * 3. **各分区自己的内容**：
 *    - 此刻（`world/WorldPulse.tsx`）= 判词 + 概览卡（`world/OverviewGrid.tsx`）
 *      + 最近事件 + 分区地图；
 *    - 分层（`world/LayersSection.tsx`）= 家族切换器（账本族 / 日志族）+ 两族面板；
 *    - 其余分区是既有面板，按语义重新归类，不改各自行为。
 *
 * 数据流没变：页面拿到 `WorldProjectionClient`（见 `projection/client.ts`），
 * 从不直接碰 Tauri、fetch 或文件系统。挂载后先 `list_worlds`（§5.3 第 11 项）选出世界，
 * 三个投影面板才发查询；每个 `projection_query` 都必须带 `world_id`（§5.3 第 1 项），
 * 所以没选中世界时一个查询都不发（`pages/useWorldList.ts`）。
 *
 * 每个面板仍然渲染 `docs/07-studio-ui-and-projection.md` §3 冻结的五态：
 * 加载 / 空 / 就绪 / 错误 / 背压，`STALE_REVISION` 走刷新提示而不是通用失败。
 *
 * 本组件不是世界的真相来源：它只持有自己取到的行（`useProjectionPanel`）与 UI 标记，
 * 不会被当作世界状态读回、不会全局缓存、不会就地修改。
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import type { ReactNode } from 'react';

import type { BeingRow, EventRow, WorldOverviewRow, WorldSummary } from '@worldcreation/contracts';

import { AiPanel } from '../ai/AiPanel';
import { createTauriAiClient, type AiStatusClient } from '../ai/client';
import { createEventFeedRejectionSource } from '../ai/rejections';
import { CardsPanel } from '../cards/CardsPanel';
import { createTauriCardsClient, type CardsClient } from '../cards/client';
import { DiagnosticsPanel } from '../diagnostics/DiagnosticsPanel';
import { createTauriDiagnosticsClient, type DiagnosticsClient } from '../diagnostics/client';
import { GrowthPanel } from '../growth/GrowthPanel';
import { createTauriGrowthClient, type GrowthClient } from '../growth/client';
import { ModelDownloadPanel } from '../models/ModelDownloadPanel';
import {
  createTauriModelDownloadClient,
  type ModelDownloadClient,
} from '../models/ModelDownloadPanel';
import { NarrativePanel } from '../narrative/NarrativePanel';
import { createTauriNarrativeClient, type NarrativeClient } from '../narrative/client';
import type { ProjectionQueryOptions, WorldProjectionClient } from '../projection/client';
import { MapSection } from '../map/MapSection';
import { SkyStrip } from '../sky/SkyStrip';
import { createTauriSkyClient, type SkyClient } from '../sky/client';
import { StateViewPanel } from '../state/StateViewPanel';
import { createTauriStateViewClient, type StateViewClient } from '../state/client';
import { CivilizationPanel } from '../state/civilization/CivilizationPanel';
import { EconomyPanel } from '../state/economy/EconomyPanel';
import { EcologyPanel } from '../state/geography/EcologyPanel';
import { GeographyPanel } from '../state/geography/GeographyPanel';
import { MaterialPanel } from '../state/material/MaterialPanel';
import {
  WorldTransferPanel,
  createTauriWorldTransferClient,
  type WorldTransferClient,
} from '../transfer/WorldTransferPanel';
import { LayerViewPanel } from '../views/LayerViewPanel';
import { createTauriLayerViewClient, type LayerViewClient } from '../views/client';
import type { StatusView } from './panelStates';
import { useProjectionPanel } from './useProjectionPanel';
import { useWorldList } from './useWorldList';
import { BeingListPanel, type BeingFilter } from './world/BeingListPanel';
import { EventFeedPanel } from './world/EventFeedPanel';
import type { EventPlaceFilter } from './world/eventPlace';
import { LayersSection } from './world/LayersSection';
import { WorldBar } from './world/WorldBar';
import { WorldPulse } from './world/WorldPulse';
import { WorldTabs, type WorldTabItem } from './world/WorldTabs';
import {
  DEFAULT_WORLD_SECTION,
  WORLD_SECTIONS,
  isWorldSectionId,
  type WorldSectionId,
} from './world/sections';
import './world.css';

/** 顶栏要的那两个数，只来自概览行。 */
export interface WorldOverviewSummary {
  readonly name: string;
  readonly tick: string;
}

export interface WorldPageProps {
  readonly client: WorldProjectionClient;
  /**
   * 页面应起始于哪个世界。`undefined`/`null` 表示「无偏好」：
   * 页面选择 `list_worlds` 返回的第一个世界。一个已不再被列出
   * 的偏好 id 同样会回退到第一个世界。
   *
   * 这是一种偏好，不是覆盖：该值只在世界列表加载完成之后
   * 才被应用，且用户可以在选择器中更改它。
   */
  readonly worldId?: string | null;
  readonly pageLimit?: number;
  /**
   * 供 AI 面板使用的 AI sidecar 客户端（§4.7）。可选，使测试与故事可以
   * 注入一个 stub；生产环境回退到 Tauri 客户端。它刻意与投影客户端
   * 是不同的接缝：AI 面板是一个独立的
   * 面板，因此它的传输、它的失败以及它的五种状态都属于它自己。
   */
  readonly aiClient?: AiStatusClient;
  /**
   * 叙事读取路径客户端（JOB-0025，§9.6）。出于与
   * `aiClient` 相同的原因，这是一个独立的接缝：侧信道可能缺失、关闭或损坏，
   * 而三个投影面板仍然完全可用，因此它的失败与它的
   * 五种状态都属于它自己。测试注入 stub，因此无需桌面运行时。
   */
  readonly narrativeClient?: NarrativeClient;
  /**
   * 卡片读取路径客户端（JOB-0027，CAP-079）。出于与
   * 上面两个相同的原因，它有自己的接缝：`cards/` 目录是世界旁边的导出产物，
   * 因此一个缺失、损坏或不可读的卡片目录必须让世界、事件
   * 与叙事面板不受影响。测试注入 stub，因此不涉及桌面运行时，
   * 也不涉及真实文件系统。
   */
  readonly cardsClient?: CardsClient;
  /**
   * 诊断客户端（JOB-0030，CAP-114）。出于与
   * 上面三个相同的原因，它有自己的接缝：诊断面板读取进程级计数器与
   * 一个进程采样，因此它的失败属于它自己，而一个损坏的采样绝不能
   * 影响世界、叙事或卡片面板。测试注入 stub，因此无需桌面
   * 运行时。
   */
  readonly diagnosticsClient?: DiagnosticsClient;
  /** 导入/导出客户端接缝（JOB-0053）。可选，这样测试不必构造它。 */
  readonly transferClient?: WorldTransferClient;
  /** 模型下载接缝（JOB-0055）。出于同样原因为可选。 */
  readonly modelClient?: ModelDownloadClient;
  /**
   * 图层视图传输（`world_layer_view`，五个读取模型）。出于与
   * 上面各客户端相同的原因，它有自己的接缝：这些答案是有窗口的，
   * 并携带自己的覆盖率判定，因此一个读不到的图层绝不能
   * 干扰投影面板。
   */
  readonly layerViewClient?: LayerViewClient;
  /**
   * 「现状」四层读模型（`world_state_view`，JOB-0078）：地理、经济、生态、文明。
   *
   * 与 `layerViewClient` 分成两个口，是因为它们回答的不是同一类问题：那一族读事实
   * 日志、答案带 coverage 判决且是**窗口**；这一族读当前状态、没有窗口也不判断历史。
   * 合成一个口就等于让调用方自己分辨每个答案属于哪一类。
   */
  readonly stateViewClient?: StateViewClient;
  /**
   * 天空投影（`sky_view`，R37）：公历、节气、月相与各城日照。
   *
   * 与 `stateViewClient` 分成两个口：那一族读的是世界状态本身，这一条读的是同一份
   * 状态的现实投影（历法 + 天文），且失败不拖垮任何一层。
   */
  readonly skyClient?: SkyClient;
  /**
   * 成长日志导出接缝（JOB-0063）。出于与其他接缝相同的原因可选：
   * 面板测试不应需要桌面运行时或可写数据目录。
   *
   * 面板在挂载时从不调用它——导出会写文件——因此一个未注入它而
   * 渲染该页面的测试仍然观察不到任何 IPC 流量。
   */
  readonly growthClient?: GrowthClient;
  /**
   * 世界条里「推进 / 暂停」等世界级动作的挂载点。
   *
   * 本页只读，推进是 `world-sim` 的职责（tick 只能由世界级 command 推进），
   * 所以这里只留槽位、不实现动作：传进来就渲染，不传就显示明确的「未接入」占位，
   * 绝不伪造一个假按钮。
   */
  readonly advanceSlot?: (worldId: string | null) => ReactNode;
  /**
   * 把概览里的世界名与 tick 上报给外壳的顶栏。
   *
   * 顶栏不该自己再查一次 `world_overview`：同一 tick 两次查询会给出两个 revision，
   * 而顶栏显示的必须就是这一页看到的那个世界。
   */
  readonly onOverview?: (summary: WorldOverviewSummary | null) => void;
}

/** 生产 AI transport；只在 AI 面板真正读取时才触碰。 */
const DEFAULT_AI_CLIENT: AiStatusClient = createTauriAiClient();

/**
 * 生产环境的叙事传输。出于与其他默认值相同的原因，在模块范围内只创建一次：
 * 每次渲染都新建客户端身份会反复重跑面板的读取 effect，并
 * 永久地重复查询侧信道。
 */
const DEFAULT_NARRATIVE_CLIENT: NarrativeClient = createTauriNarrativeClient();

/**
 * 生产环境的卡片传输。出于与其他几个相同的原因放在模块作用域：每次渲染
 * 都新建客户端身份会永久重跑卡片面板的列表 effect。
 */
const DEFAULT_CARDS_CLIENT: CardsClient = createTauriCardsClient();

/**
 * 生产环境的诊断传输。出于与
 * 其他几个相同的原因放在模块作用域：每次渲染都新建客户端身份会重跑面板的读取 effect，
 * 并永久地重新采样进程。
 */
const DEFAULT_DIAGNOSTICS_CLIENT: DiagnosticsClient = createTauriDiagnosticsClient();

/**
 * 生产环境的导入/导出传输。出于与其他几个相同的原因放在模块作用域，不过这一个
 * 不持有任何 effect：面板只在按钮按下时调用它。
 */
const DEFAULT_TRANSFER_CLIENT: WorldTransferClient = createTauriWorldTransferClient();

/**
 * 生产环境的模型下载传输。与其他几个一样放在模块作用域：每次渲染新建身份
 * 会重启面板的轮询。
 */
const DEFAULT_MODEL_CLIENT: ModelDownloadClient = createTauriModelDownloadClient();

/**
 * 生产环境的图层视图传输。与其他几个一样放在模块作用域：每次渲染新建
 * 身份都会重跑面板的图层 effect，并永久重新读取同一图层。
 */
const DEFAULT_LAYER_VIEW_CLIENT: LayerViewClient = createTauriLayerViewClient();

/**
 * 生产环境的成长日志传输（JOB-0063）。与其他几个一样放在模块作用域；这一个
 * 不持有 effect，因为面板只在按钮按下时调用它。
 */
const DEFAULT_GROWTH_CLIENT: GrowthClient = createTauriGrowthClient();

/**
 * 生产用的「现状」四层传输（`world_state_view`，JOB-0078）。模块级理由与上面其余
 * 默认一致：每次渲染新建一个客户端身份会让面板的读效应无限重跑。
 *
 * 它读的是**当前状态**而不是事实日志，所以与「五层」那一族是两条路：
 * 那族的答案带 coverage 判决（能不能看见历史），这族没有——历史缺失与当前状态
 * 是两件事，混进同一个封套只会让面板分不清「没有」和「看不到」。
 */
const DEFAULT_STATE_VIEW_CLIENT: StateViewClient = createTauriStateViewClient();

/**
 * 生产用的天空投影传输（`sky_view`，R37）。模块级理由与其余默认一致；
 * 它读的是同一 tick 的公历与天文投影，不改变世界。
 */
const DEFAULT_SKY_CLIENT: SkyClient = createTauriSkyClient();

export function WorldPage({
  client,
  worldId,
  pageLimit = 25,
  aiClient = DEFAULT_AI_CLIENT,
  narrativeClient = DEFAULT_NARRATIVE_CLIENT,
  cardsClient = DEFAULT_CARDS_CLIENT,
  diagnosticsClient = DEFAULT_DIAGNOSTICS_CLIENT,
  transferClient = DEFAULT_TRANSFER_CLIENT,
  modelClient = DEFAULT_MODEL_CLIENT,
  layerViewClient = DEFAULT_LAYER_VIEW_CLIENT,
  growthClient = DEFAULT_GROWTH_CLIENT,
  stateViewClient = DEFAULT_STATE_VIEW_CLIENT,
  skyClient = DEFAULT_SKY_CLIENT,
  advanceSlot,
  onOverview,
}: WorldPageProps) {
  const worldList = useWorldList({ client, preferredId: worldId ?? null });
  const selectedId = worldList.selectedId;

  return (
    <main id="studio-main" tabIndex={-1} className="studio__page" data-testid="studio-world">
      <header className="studio__header">
        <p className="studio__kicker">观测</p>
        <h1>世界</h1>
        <p className="studio__subtitle">
          只读投影 · <code>list_worlds</code> + <code>projection_query</code>{' '}
          <span className="studio__subtitle-note">
            （本页只持有当前页的行与 UI 状态，不缓存世界状态）
          </span>
        </p>
      </header>

      {selectedId === null ? (
        // 还没有世界可选：世界条仍然在，因为选择器本身要显示 list_worlds 的五态；
        // 只是没有投影可读，所以不传 overview（这与「概览加载中」是两回事）。
        <WorldBar
          listState={worldList.state}
          worlds={worldList.worlds}
          selectedId={null}
          onSelect={worldList.select}
          onReloadList={worldList.reload}
        />
      ) : (
        /*
         * `key={selectedId}` 是有意的：切换世界时把这一整棵子树重建，
         * 连带清掉各面板里按世界缓存的行、已选卡片、上次导出路径等 UI 状态 ——
         * 否则旧世界的残留内容会挂在新世界的标题下面。
         * 世界选择器的当前值是 props，重建不会丢选择；代价是切换后焦点回到页面，
         * 以「整页内容换了」为前提，这个代价是接受得起的。
         */
        <WorldFrame
          key={selectedId}
          client={client}
          worldId={selectedId}
          pageLimit={pageLimit}
          aiClient={aiClient}
          narrativeClient={narrativeClient}
          cardsClient={cardsClient}
          diagnosticsClient={diagnosticsClient}
          transferClient={transferClient}
          modelClient={modelClient}
          layerViewClient={layerViewClient}
          growthClient={growthClient}
          stateViewClient={stateViewClient}
          skyClient={skyClient}
          listState={worldList.state}
          worlds={worldList.worlds}
          onSelectWorld={worldList.select}
          onReloadWorlds={worldList.reload}
          onWorldImported={worldList.reload}
          advanceSlot={advanceSlot}
          onOverview={onOverview}
        />
      )}
    </main>
  );
}

interface WorldFrameProps {
  readonly client: WorldProjectionClient;
  readonly worldId: string;
  readonly pageLimit: number;
  readonly aiClient: AiStatusClient;
  readonly narrativeClient: NarrativeClient;
  readonly cardsClient: CardsClient;
  readonly diagnosticsClient: DiagnosticsClient;
  readonly transferClient: WorldTransferClient;
  readonly modelClient: ModelDownloadClient;
  readonly layerViewClient: LayerViewClient;
  readonly growthClient: GrowthClient;
  readonly stateViewClient: StateViewClient;
  /** 天空投影（`sky_view`，R37）：常驻在世界条之后的一条。 */
  readonly skyClient: SkyClient;
  /** 世界列表状态：世界条里的选择器要用它渲染 list_worlds 的五态。 */
  readonly listState: StatusView;
  readonly worlds: readonly WorldSummary[];
  readonly onSelectWorld: (worldId: string) => void;
  readonly onReloadWorlds: () => void;
  /** 在世界导入成功后调用，让页面可以重新读取世界列表。 */
  readonly onWorldImported: () => void;
  readonly advanceSlot?: (worldId: string | null) => ReactNode;
  readonly onOverview?: (summary: WorldOverviewSummary | null) => void;
}

/**
 * 选中世界之后的一切：世界条 + 概览网格 + 页签区。
 *
 * 三个投影查询都在这里持有，而不是各自藏在面板里，原因只有一个：
 * 世界条和概览网格读的是同一行 `world_overview`，两处各发一次查询会让
 * 「世界条的 tick」与「指标卡的 tick」可能来自不同 revision。
 * 面板只接收状态，所以查询数与刷新按钮都只有一份。
 */
function WorldFrame({
  client,
  worldId,
  pageLimit,
  aiClient,
  narrativeClient,
  cardsClient,
  diagnosticsClient,
  transferClient,
  modelClient,
  layerViewClient,
  growthClient,
  stateViewClient,
  skyClient,
  listState,
  worlds,
  onSelectWorld,
  onReloadWorlds,
  onWorldImported,
  advanceSlot,
  onOverview,
}: WorldFrameProps) {
  const overviewQuery = useCallback(
    (options: ProjectionQueryOptions) => client.queryWorldOverview(options),
    [client],
  );
  const overview = useProjectionPanel<WorldOverviewRow>({ worldId, query: overviewQuery, pageLimit });

  const beingQuery = useCallback(
    (options: ProjectionQueryOptions) => client.queryBeings(options),
    [client],
  );
  const beings = useProjectionPanel<BeingRow>({ worldId, query: beingQuery, pageLimit });

  const eventQuery = useCallback(
    (options: ProjectionQueryOptions) => client.queryEvents(options),
    [client],
  );
  const events = useProjectionPanel<EventRow>({ worldId, query: eventQuery, pageLimit });

  // 生灵筛选是纯前端标记：不触发查询，也不写回任何投影状态。
  const [beingFilter, setBeingFilter] = useState<BeingFilter>('all');

  /**
   * 事件的地点筛选：从地图的「只看这一区/这一地点的事件」带过来。
   *
   * 与生灵筛选同一类东西——纯前端标记，不发查询、不写投影状态；切世界时整棵
   * `WorldFrame` 按 `selectedId` 重建，筛选自然清空。
   */
  const [eventPlace, setEventPlace] = useState<EventPlaceFilter | null>(null);

  // 页签状态上提到这里，分层视图的空态才能「跳到运维」（面板自己不知道分区），
  // 首屏的分区地图也要能切分区。
  const [activeSection, setActiveSection] = useState<WorldSectionId>(DEFAULT_WORLD_SECTION);

  const overviewRow = overview.state.status === 'ready' ? overview.state.rows[0] ?? null : null;

  /**
   * 切分区，并把焦点交接到目标页签。
   *
   * 为什么要动焦点：首屏地图按钮、`world-pulse-open-events`、以及「分层」面板里的
   * 「跳到诊断」都在某个分区面板**内部**。切分区后那块 panel 变成 `hidden`，
   * 浏览器会把焦点丢回 `body`，键盘用户会突然不知道自己站在哪里。
   * 页签条是常驻可见的，所以把焦点放到目标页签上既恢复位置，也不打断阅读。
   *
   * 只在程序化跳转时用（地图/跳诊断）；点页签本身不改焦点，那是用户已经按下的地方。
   */
  const openSection = useCallback((id: WorldSectionId) => {
    setActiveSection(id);
    const target = document.querySelector<HTMLElement>(`[data-testid="world-tab-button-${id}"]`);
    target?.focus();
  }, []);

  // 上报给顶栏：概览行变了才报，避免每次渲染都推一次同样的值。
  useEffect(() => {
    if (onOverview === undefined) {
      return;
    }
    onOverview(overviewRow === null ? null : { name: overviewRow.name, tick: overviewRow.tick });
  }, [onOverview, overviewRow]);

  // 拒绝清单派生自事件 feed 投影（§4.2），因此只有在世界或
  // 投影客户端发生变化时才重建数据源。
  const rejections = useMemo(
    () => createEventFeedRejectionSource(client, worldId),
    [client, worldId],
  );

  // 页签内容全部在这里创建并一次挂载：切换页签只切 hidden，不卸载面板，
  // 所以已加载的行不会因为看了一眼别的页签就丢。
  /*
   * 每个分区的内容。全部在这里创建、一次挂载：切换分区只切 hidden，不卸载面板，
   * 所以已加载的行不会因为看了一眼别的分区就丢（外壳的空态断言也依赖「都在」）。
   *
   * 分区 id 与顺序来自 `world/sections.ts`；这里只按 id 填内容，不再自己维护一份
   * 分区清单——否则首屏的分区地图会与页签条漂移。
   */
  const contents: Record<WorldSectionId, ReactNode> = {
    pulse: (
      <>
        {/*
         * 首屏只组合已经取到的数据：判词读 overview、最近事件读 events，
         * 两处都由本组件持有，所以「此刻」不新增任何查询。
         */}
        <WorldPulse
          overview={overview.state}
          onReloadOverview={overview.reload}
          events={events.state}
          onReloadEvents={events.reload}
          onOpenSection={openSection}
          advanceConfigured={advanceSlot !== undefined}
        />
        {/*
         * 推进单元挂在这里，不挂世界条（2026-11-30）：它 608px 高，挂进世界条会把
         * 世界条撑到 921px、把「此刻的天空」挤出首屏，也让 sticky 条盖掉整页。
         * 放在判词与概览之后就位：先看「现在是什么时刻」，再决定要不要往前走。
         */}
        {advanceSlot === undefined ? null : advanceSlot(worldId)}
      </>
    ),
    map: (
      /*
       * 地图读三样：地理层（地址与地点）、生灵（谁在哪）、事件（发生了什么）。
       * 生灵与事件的状态由本组件持有，所以地图不再发这两条投影查询。
       * active 是「这一分区正被看着」：页签常挂载，地图不该在后台空跑 IPC。
       */
      <MapSection
        client={stateViewClient}
        layerClient={layerViewClient}
        worldId={worldId}
        beings={beings.state}
        events={events.state}
        worlds={worlds}
        onSelectWorld={onSelectWorld}
        active={activeSection === 'map'}
        onOpenEvents={(filter) => {
          setEventPlace(filter ?? null);
          openSection('events');
        }}
      />
    ),
    beings: (
      <BeingListPanel
        state={beings.state}
        filter={beingFilter}
        onFilterChange={setBeingFilter}
        reload={beings.reload}
        loadMore={beings.loadMore}
        overview={overviewRow}
      />
    ),
    events: (
      <EventFeedPanel
        state={events.state}
        reload={events.reload}
        loadMore={events.loadMore}
        overview={overviewRow}
        place={eventPlace}
        onClearPlace={() => {
          setEventPlace(null);
        }}
      />
    ),
    layers: (
      /*
       * 原来「现状」与「五层」是两个同级页签，各自带一条内层层选择行；读者要先点进去
       * 才知道两屏的差别。现在它们收成同一个分区里的两个家族，差别写在家族切换器旁边
       * （见 `world/layers.ts` 与 `world/LayersSection.tsx`），层仍由各面板自己的
       * 选择行决定——那一条是层的唯一权威，这里不重复实现。
       */
      <LayersSection
        stateFamily={
          <StateViewPanel
            client={stateViewClient}
            worldId={worldId}
            renderers={{
              geography: (view) => <GeographyPanel view={view} />,
              ecology: (view) => <EcologyPanel view={view} />,
              economy: (view) => <EconomyPanel view={view} />,
              civilization: (view) => <CivilizationPanel view={view} />,
              material: (view) => <MaterialPanel view={view} />,
            }}
          />
        }
        factFamily={
          <LayerViewPanel
            client={layerViewClient}
            worldId={worldId}
            onOpenDiagnostics={() => {
              // 诊断在「运维」分区：整页唯一的诊断入口，跳过去而不是新开一屏。
              openSection('ops');
            }}
          />
        }
      />
    ),
    outputs: (
      <>
        {/*
         * 侧信道的读取路径（JOB-0025，§9.6）：关于已接受 proposal 的模型散文，
         * 而非世界状态。它自己的面板让缺失或损坏的叙事
         * 存储不影响世界实际上是什么。
         */}
        <NarrativePanel client={narrativeClient} worldId={worldId} />
        {/*
         * CAP-079 的卡片（JOB-0027）：世界旁边的导出产物，不是世界
         * 状态。它有自己的接缝，因为损坏的 `cards/` 目录绝不能影响
         * 投影面板或叙事存储。
         */}
        <CardsPanel client={cardsClient} worldId={worldId} />
      </>
    ),
    ops: (
      <>
        {/*
         * CAP-112 缺失的调用方（JOB-0063）：成长日志是按世界的，而
         * 面板只在按钮按下时写文件，因此空闲页面仍然不产生任何 IPC。
         */}
        <GrowthPanel client={growthClient} worldId={worldId} />
        {/*
         * CAP-005 的往返（JOB-0053）：导出/导入搬运的是产物而非世界
         * 状态，这正是它们与其他「把这个世界写成文件」的面板
         * 放在一起、而不是与读取路径放在一起的原因。
         */}
        <WorldTransferPanel client={transferClient} worldId={worldId} onImported={onWorldImported} />
        {/*
         * CAP-111 缺失的调用方（JOB-0055）：它按进程而非按世界作用——
         * 模型不是按世界的——这正是它不接受世界 id 的原因。
         */}
        <ModelDownloadPanel client={modelClient} />
        {/*
         * 一个侧面板，而不是第四个世界面板：它读取 sidecar 自身的状态并
         * 渲染它自己的五种状态，因此模型故障不会让投影面板
         * 失去可用性（§4.7）。
         */}
        <AiPanel client={aiClient} rejections={rejections} />
        {/*
         * CAP-114/115 的诊断（JOB-0030）：一个支持界面，不是世界面板。它
         * 读取本进程自己的计数器与采样，不接受世界 id，因此一个损坏的
         * 采样无法影响其他分区中的面板。
         */}
        <DiagnosticsPanel client={diagnosticsClient} />
      </>
    ),
  };

  const tabs: readonly WorldTabItem[] = WORLD_SECTIONS.map((section) => ({
    id: section.id,
    label: section.label,
    group: section.group,
    content: contents[section.id],
  }));

  return (
    <>
      {/*
       * 「此刻的天空」（R37）挂在世界条**内部**：世界条是 sticky 的，挂在它后面
       * 会被整条盖住（实测天空条落在文档 1189px 处，滚动时永远在世界条底下）。
       * tick 取自同一份概览行：没有概览就没有可读的时刻，面板自己显示加载态。
       */}
      <WorldBar
        listState={listState}
        worlds={worlds}
        selectedId={worldId}
        onSelect={onSelectWorld}
        onReloadList={onReloadWorlds}
        overview={overview.state}
        skySlot={<SkyStrip client={skyClient} worldId={worldId} tick={overviewRow?.tick ?? null} />}
      />
      {/*
       * 概览卡网格不再固定挂在页签区上方：世界条已经常驻显示 tick / 日历 / 生灵数 /
       * 地点数，再固定画一遍就是同一组数字占两块屏。它现在是「此刻」分区的证据，
       * 见 `world/WorldPulse.tsx`。
       */}
      <WorldTabs
        idPrefix="world-tab"
        label="世界分区"
        tabs={tabs}
        activeId={activeSection}
        onActiveChange={(id) => {
          // 页签 id 来自同一份清单，运行时守卫一次以免将来有人手写 testid 字符串。
          if (isWorldSectionId(id)) {
            setActiveSection(id);
          }
        }}
      />
    </>
  );
}
