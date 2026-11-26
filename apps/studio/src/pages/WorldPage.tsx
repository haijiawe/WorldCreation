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
   * World the page should start on. `undefined`/`null` means "no preference":
   * the page selects the first world returned by `list_worlds`. A preferred id
   * that is no longer listed falls back to the first world as well.
   *
   * This is a preference, not an override: the value is only applied after the
   * world list has been loaded, and the user can change it in the selector.
   */
  readonly worldId?: string | null;
  readonly pageLimit?: number;
  /**
   * AI sidecar client for the AI panel (§4.7). Optional so tests and stories can
   * inject a stub; production falls back to the Tauri client. It is a separate
   * seam from the projection client on purpose: the AI panel is an independent
   * panel, so its transport, its failures and its five states are its own.
   */
  readonly aiClient?: AiStatusClient;
  /**
   * Narrative read-path client (JOB-0025, §9.6). A separate seam for the same
   * reason as `aiClient`: the side channel may be missing, closed or corrupt
   * while the three projection panels stay fully usable, so its failure and its
   * five states are its own. Tests inject a stub so no desktop runtime is needed.
   */
  readonly narrativeClient?: NarrativeClient;
  /**
   * Card read-path client (JOB-0027, CAP-079). Its own seam for the same reason as
   * the two above: the `cards/` directory is an export artifact beside the world,
   * so a missing, corrupt or unreadable card directory must leave the world, event
   * and narrative panels untouched. Tests inject a stub so no desktop runtime and
   * no real filesystem are involved.
   */
  readonly cardsClient?: CardsClient;
  /**
   * Diagnostics client (JOB-0030, CAP-114). Its own seam for the same reason as
   * the three above: the diagnostics panel reads process-wide counters and a
   * process sample, so its failures are its own and a broken sample must not
   * touch the world, narrative or card panels. Tests inject a stub so no desktop
   * runtime is needed.
   */
  readonly diagnosticsClient?: DiagnosticsClient;
  /** Import/export client seam (JOB-0053). Optional so tests need not construct one. */
  readonly transferClient?: WorldTransferClient;
  /** Model download seam (JOB-0055). Optional for the same reason. */
  readonly modelClient?: ModelDownloadClient;
  /**
   * Layer-view transport (`world_layer_view`, the five read models). Its own
   * seam for the same reason as the clients above: these answers are windowed
   * and carry their own coverage verdict, so a layer that cannot be read must
   * not disturb the projection panels.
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
   * Growth-journal export seam (JOB-0063). Optional for the same reason as the other
   * seams: a panel test must not need a desktop runtime or a writable data dir.
   *
   * The panel never calls this on mount — an export writes files — so a test that
   * renders the page without injecting one still observes no IPC traffic.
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

/** Production AI transport; only touched when the AI panel actually reads. */
const DEFAULT_AI_CLIENT: AiStatusClient = createTauriAiClient();

/**
 * Production narrative transport. Created once per module for the same reason as
 * the other defaults: a new client identity on every render would re-run the
 * panel's read effect and re-query the side channel forever.
 */
const DEFAULT_NARRATIVE_CLIENT: NarrativeClient = createTauriNarrativeClient();

/**
 * Production card transport. Module scope for the same reason as the others: a new
 * client identity each render would re-run the card panel's list effect forever.
 */
const DEFAULT_CARDS_CLIENT: CardsClient = createTauriCardsClient();

/**
 * Production diagnostics transport. Module scope for the same reason as the
 * others: a new client identity each render would re-run the panel's read effect
 * and re-sample the process forever.
 */
const DEFAULT_DIAGNOSTICS_CLIENT: DiagnosticsClient = createTauriDiagnosticsClient();

/**
 * Production import/export transport. Module scope for the same reason as the others, though this
 * one holds no effect: the panel only calls it on a button press.
 */
const DEFAULT_TRANSFER_CLIENT: WorldTransferClient = createTauriWorldTransferClient();

/**
 * Production model-download transport. Module scope like the rest: a new identity each render
 * would restart the panel's poll.
 */
const DEFAULT_MODEL_CLIENT: ModelDownloadClient = createTauriModelDownloadClient();

/**
 * Production layer-view transport. Module scope like the rest: a new identity each
 * render would re-run the panel's layer effect and re-read the same layer forever.
 */
const DEFAULT_LAYER_VIEW_CLIENT: LayerViewClient = createTauriLayerViewClient();

/**
 * Production growth-journal transport (JOB-0063). Module scope like the rest; this one holds no
 * effect, since the panel only calls it on a button press.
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
          advanceSlot={advanceSlot?.(null)}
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
  /** 世界列表状态：世界条里的选择器要用它渲染 list_worlds 的五态。 */
  readonly listState: StatusView;
  readonly worlds: readonly WorldSummary[];
  readonly onSelectWorld: (worldId: string) => void;
  readonly onReloadWorlds: () => void;
  /** Called after a successful world import, so the page can re-read the world list. */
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

  // The rejection list is derived from the event feed projection (§4.2), so the
  // source is rebuilt only when the world or the projection client changes.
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
      /*
       * 首屏只组合已经取到的数据：判词读 overview、最近事件读 events，
       * 两处都由本组件持有，所以「此刻」不新增任何查询。
       */
      <WorldPulse
        overview={overview.state}
        onReloadOverview={overview.reload}
        events={events.state}
        onReloadEvents={events.reload}
        onOpenSection={openSection}
        advanceConfigured={advanceSlot !== undefined}
      />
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
         * The side channel's read path (JOB-0025, §9.6): model prose about accepted
         * proposals, not world state. Its own panel keeps a missing or corrupt narrative
         * store from touching what the world actually is.
         */}
        <NarrativePanel client={narrativeClient} worldId={worldId} />
        {/*
         * CAP-079's cards (JOB-0027): an exported artifact beside the world, not world
         * state. Its own seam because a corrupt `cards/` directory must not affect the
         * projection panels or the narrative store.
         */}
        <CardsPanel client={cardsClient} worldId={worldId} />
      </>
    ),
    ops: (
      <>
        {/*
         * CAP-112's missing caller (JOB-0063): the growth journal is per-world, and the
         * panel only writes files on a button press, so an idle page still produces no IPC.
         */}
        <GrowthPanel client={growthClient} worldId={worldId} />
        {/*
         * CAP-005's round trip (JOB-0053): export/import move artifacts rather than world
         * state, which is why they live with the other "write this world out as files"
         * panel instead of with the read paths.
         */}
        <WorldTransferPanel client={transferClient} worldId={worldId} onImported={onWorldImported} />
        {/*
         * CAP-111's missing caller (JOB-0055): process-wide rather than world-scoped — a
         * model is not per-world — which is why it takes no world id.
         */}
        <ModelDownloadPanel client={modelClient} />
        {/*
         * A side panel, not a fourth world panel: it reads the sidecar's own status and
         * renders its own five states, so a model outage leaves the projection panels
         * fully usable (§4.7).
         */}
        <AiPanel client={aiClient} rejections={rejections} />
        {/*
         * CAP-114/115's diagnostics (JOB-0030): a support surface, not a world panel. It
         * reads this process's own counters and samples and takes no world id, so a broken
         * sample cannot touch the panels in the other sections.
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
      <WorldBar
        listState={listState}
        worlds={worlds}
        selectedId={worldId}
        onSelect={onSelectWorld}
        onReloadList={onReloadWorlds}
        overview={overview.state}
        advanceSlot={advanceSlot?.(worldId ?? null)}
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
