import { useEffect, useRef, useState, type ComponentType, type KeyboardEvent, type ReactNode } from 'react';
import { ErrorCode, type AppInfoDto } from '@worldcreation/contracts';

import { loadAppInfo, toTypedApiError, type TypedApiError } from './appInfo';
import { checkForUpdate, installUpdate, type UpdateCheckDto } from './updater';
import { AdvanceControl } from './advance/AdvanceControl';
import { createTauriAdvanceClient, type AdvanceClient } from './advance/client';
import { CommandPanel } from './command/CommandPanel';
import { AgentDock, type DockSnapshot } from './agent/AgentDock';
import { createTauriApprovalClient, type ApprovalClient } from './approvals/client';
import { ApprovalsPage } from './approvals/ApprovalsPage';
import { createTauriAiClient, type AiStatusClient } from './ai/client';
import { createTauriCardsClient, type CardsClient } from './cards/client';
import { ContentPacksPage } from './content/ContentPacksPanel';
import { createTauriContentPackClient, type ContentPackClient } from './content/client';
import { createTauriDiagnosticsClient, type DiagnosticsClient } from './diagnostics/client';
import { createTauriMediaClient, type MediaClient } from './media/client';
import { MediaPanel } from './media/MediaPanel';
import { createTauriNarrativeClient, type NarrativeClient } from './narrative/client';
import { WorldPage, type WorldOverviewSummary } from './pages/WorldPage';
import { createTauriClient, type WorldProjectionClient } from './projection/client';
import {
  applyTheme,
  Badge,
  DARK_SCHEME_QUERY,
  readStoredTheme,
  resolveTheme,
  Stat,
  storeTheme,
  ThemeToggle,
  useMediaQuery,
  type ThemeChoice,
} from './theme';
import { createTauriUniverseClient, type UniverseMapClient } from './universe/client';
import { createTauriLayerViewClient, type LayerViewClient } from './views/client';
import { createTauriStateViewClient, type StateViewClient } from './state/client';
import { UniversePage } from './universe/UniversePage';

/**
 * 每个 Studio 页面都必须暴露的五种可见状态
 * （docs/07-studio-ui-and-projection.md §3）：加载 / 空白 / 就绪 / 错误 /
 * backpressure。backpressure 不是普通错误：它表示模拟
 * 已经落后，绝不能呈现为无法解释的失败。
 */
export type AppInfoView =
  | { status: 'loading' }
  | { status: 'ready'; info: AppInfoDto }
  | { status: 'empty'; info: AppInfoDto }
  | { status: 'error'; error: TypedApiError }
  | { status: 'backpressure'; error: TypedApiError };

/** 纯函数：探测成功但没有可用 data dir 时是 "empty"，而不是 "ready"。 */
export function classifyInfo(info: AppInfoDto): AppInfoView {
  return info.data_dir.trim() === '' ? { status: 'empty', info } : { status: 'ready', info };
}

/** 纯函数：BACKPRESSURE 有自己的状态，其他每个错误码都算普通错误。 */
export function classifyError(error: TypedApiError): AppInfoView {
  return error.code === ErrorCode.Backpressure
    ? { status: 'backpressure', error }
    : { status: 'error', error };
}

function CorrelationId({ value, testId }: { value: string; testId: string }) {
  const usable = value.trim() !== '';
  const copy = () => {
    const clipboard = navigator.clipboard;
    if (usable && clipboard) {
      void clipboard.writeText(value).catch(() => undefined);
    }
  };

  return (
    <span className="correlation">
      <code className="correlation__value" data-testid={testId} title="correlation id">
        {usable ? value : '（不可用）'}
      </code>
      {usable ? (
        <button type="button" className="correlation__copy" data-testid={`${testId}-copy`} onClick={copy}>
          复制
        </button>
      ) : null}
    </span>
  );
}

/** 导航可到达的 Studio 页面；未安装路由器。 */
export type StudioPage = 'world' | 'content' | 'media' | 'universe' | 'approvals' | 'app-info';

/**
 * 生产环境投影客户端，每模块只创建一次，因此世界页面的
 * 各面板不会在每次 App 渲染时重新挂载（并重新查询）。
 */
const DEFAULT_PROJECTION_CLIENT: WorldProjectionClient = createTauriClient();

/**
 * 世界页面 AI 面板使用的生产环境 AI sidecar 客户端（JOB-0005 §4.7）。
 * 与投影客户端分开：AI 面板必须能够自行失败，
 * 而不影响三个投影面板。
 */
const DEFAULT_AI_CLIENT: AiStatusClient = createTauriAiClient();

/**
 * 生产环境星图客户端（JOB-0006 §4.3）。与投影客户端分开，
 * 因为星图是另一个命令，没有世界也没有存档会话。
 */
const DEFAULT_UNIVERSE_CLIENT: UniverseMapClient = createTauriUniverseClient();

/**
 * 生产环境叙事读路径客户端（JOB-0025 §9.6）。分开的理由
 * 与其他相同：散文侧信道不是世界状态，因此其
 * 传输层与失败必须能独立于投影。
 */
const DEFAULT_NARRATIVE_CLIENT: NarrativeClient = createTauriNarrativeClient();

/**
 * 生产环境卡片读路径客户端（JOB-0027，CAP-079）。卡片是
 * 挂在世界旁边的导出产物，因此其传输层自成一缝：缺失或
 * 损坏的 `cards/` 目录不得影响投影面板。
 */
const DEFAULT_CARDS_CLIENT: CardsClient = createTauriCardsClient();

/**
 * 生产环境诊断客户端（JOB-0030，CAP-114）。诊断面板是
 * 支撑界面而非世界面板：它读取不属于任何世界的进程级计数器，
 * 且是唯一会写文件的面板。因此其传输层
 * 独立存在，采样或导出失败永远不会影响
 * 投影面板。
 */
const DEFAULT_DIAGNOSTICS_CLIENT: DiagnosticsClient = createTauriDiagnosticsClient();

/**
 * 生产环境层视图客户端（五个 `world_layer_view` 读模型）。出于
 * 与其他相同的理由自成一缝：无法读取的层折叠不得
 * 把投影面板一并拖垮。
 */
const DEFAULT_LAYER_VIEW_CLIENT: LayerViewClient = createTauriLayerViewClient();

/**
 * 「现状」四层客户端（`world_state_view`，JOB-0078）：地理、经济、生态、文明。
 * 与 `world_layer_view` 分成两个口——那一族读事实日志、答案带 coverage 判决，
 * 这一族读当前状态、没有窗口。合成一个口就等于让调用方自己分辨每份答案是哪类。
 */
const DEFAULT_STATE_VIEW_CLIENT: StateViewClient = createTauriStateViewClient();

/**
 * 生产媒体 client（CAP-096）。图像与语音各是一次真实的、要花钱的端点调用，
 * 所以它的读状态（media_status）与生成（media_generate）都必须与原生的投影面板隔开：
 * 端点没配时只有这一页显示「未配置」，不该波及别处。
 */
const DEFAULT_MEDIA_CLIENT: MediaClient = createTauriMediaClient();

/**
 * 生产内容包 client（JOB-0106）。八条命令操作的是**数据目录里的文件**：新建、导入、
 * 导出、删除都会真的改磁盘，所以它必须自己一个接缝，不能挂在世界页上——没有选中世界时
 * 「我手上有哪些包」这个问题仍然成立。
 */
const DEFAULT_CONTENT_PACK_CLIENT: ContentPackClient = createTauriContentPackClient();

/**
 * 生产环境审批队列客户端（JOB-0061）。自成一缝，并且是页面而非
 * 世界面板：队列位于 `<data_dir>/agent/` 之下，`approval_list`
 * 不接受 `world_id`，而且这些行比任何单次存档都活得久。把它绑定到“已选中
 * 某个世界”会让一个确实在等待的请求变得不可达。
 */
const DEFAULT_APPROVALS_CLIENT: ApprovalClient = createTauriApprovalClient();
/** 推进世界的传输；生产用 Tauri，测试注入桩。 */
const DEFAULT_ADVANCE_CLIENT: AdvanceClient = createTauriAdvanceClient();

/**
 * 顶栏的世界上下文与状态位。**全部由外层传入**：外壳自己不调用 IPC，所以这里没有
 * loading 态、也没有兜底默认值——没有值就如实显示缺值。
 *
 * 为什么不用 props 之外的办法：世界名和 tick 的真实来源是 `list_worlds` 与世界概览
 * 投影，两者都归世界页面所有。顶栏若自己去查，同一份数据就会有两个订阅者、两套失败态，
 * 而且切页时顶栏会跟着闪一次 loading。
 */
export interface TopbarProps {
  /** 当前页面的中文短标签（与导航页签同一份文字），顶栏用它显示「在哪儿」。 */
  readonly pageLabel: string;
  /** 当前世界名。`null`/空串表示「还没选世界」，显示「未选择世界」。 */
  readonly worldName?: string | null;
  /**
   * 当前世界的整数 tick。wire 上是十进制字符串，这里原样显示、不转 `number`，
   * 也不从墙钟推算——tick 是逻辑时间，换算历法属于世界概览投影的职责。
   */
  readonly tick?: string | null;
  /** AI 侧车是否启用。`null` 表示外壳没拿到这个信号，显示「AI 未接入」。 */
  readonly aiEnabled?: boolean | null;
  /**
   * 待审批数。`null` 表示没有接入这个计数，显示「—」；`0` 是真实的零，必须显示 0。
   */
  readonly pendingApprovals?: number | null;
}

export interface AppProps {
  /** 供测试注入的接缝；生产环境总是使用真实的 Tauri 包装层。 */
  loader?: () => Promise<AppInfoDto>;
  /** 可注入的投影客户端；生产环境使用上面的 Tauri 版本。 */
  client?: WorldProjectionClient;
  /** 可注入的 AI 状态客户端；生产环境使用上面的 Tauri 版本。 */
  aiClient?: AiStatusClient;
  /** 可注入的星图客户端；生产环境使用上面的 Tauri 版本。 */
  universeClient?: UniverseMapClient;
  /** 可注入的叙事读路径客户端；生产环境使用上面的 Tauri 版本。 */
  narrativeClient?: NarrativeClient;
  /** 可注入的卡片读路径客户端；生产环境使用上面的 Tauri 版本。 */
  cardsClient?: CardsClient;
  /** 可注入的 diagnostics 客户端；生产环境使用上面的 Tauri 版本。 */
  diagnosticsClient?: DiagnosticsClient;
  /**
   * 可注入的层视图客户端；生产环境使用上面的 Tauri 版本。该面板
   * 在挂载时就读取，因此一个断言“没有任何东西抵达 Tauri”的测试
   * 即使从不看层面板，也必须在此注入桩。
   */
  layerViewClient?: LayerViewClient;
  /**
   * 可注入的「现状」四层客户端；生产用上面的 Tauri 实现。
   *
   * 世界页的页签全部常驻挂载，所以这个面板一进页面就会读一层。断言「什么都没
   * 到 Tauri」的测试必须在这里注入替身，哪怕它根本不看「现状」页签。
   */
  stateViewClient?: StateViewClient;
  /**
   * 可注入的审批队列客户端；生产环境使用上面的 Tauri 版本。该
   * 面板在挂载时就读取，因此断言“没有任何东西抵达 Tauri”的测试必须
   * 即使从不打开审批标签页，也在此注入桩。
   */
  approvalsClient?: ApprovalClient;
  /** 可注入的媒体传输；生产用上面的 Tauri 实现，测试用桩。 */
  mediaClient?: MediaClient;
  /**
   * 可注入的内容包传输；生产用上面的 Tauri 实现，测试用桩。
   *
   * 这一页挂在导航里而不是常驻，只有切到它才会读列表，所以既有那些断言
   * 「什么都没到 Tauri」的测试不必为它加桩。
   */
  contentClient?: ContentPackClient;
  /** 可注入的推进传输；生产用上面的 Tauri 实现。 */
  advanceClient?: AdvanceClient;
  /**
   * 世界页面首选世界。`null`/`undefined` 表示“无
   * 偏好”：页面选择 `list_worlds` 返回的第一个世界
   * （contract §5.3 第 11 项），因为每个投影查询都以
   * `world_id` 为作用域，没有它就无法再运行。
   */
  worldId?: string | null;
  /** 先显示哪一页；默认为世界页面（JOB-0004）。 */
  initialPage?: StudioPage;
  /**
   * 顶栏的世界名。与 `worldId` 分开：id 是查询参数，名字是给人看的。缺省时顶栏
   * 显示「未选择世界」，而不是拿 `worldId` 当名字——id 是 `WRLD…` 这类机器标识。
   */
  worldName?: string | null;
  /** 顶栏显示的当前 tick；缺省时显示「—」。 */
  tick?: string | null;
  /** 顶栏的 AI 开关态；缺省时显示「AI 未接入」。 */
  aiEnabled?: boolean | null;
  /** 顶栏的待审批数；缺省时显示「—」，与真实的 0 区分开。 */
  pendingApprovals?: number | null;
}

/**
 * 导航图标：内联 SVG，统一 18×18、1.6px 描边、`currentColor` 上色。
 *
 * 为什么内联而不是引图标库：四个图标不值得多一个依赖，而且描边必须跟着文字色走
 * （静音灰 / 活性强调色），引字体图标反而要额外覆盖 `color`。
 */
/**
 * 品牌标记：一个被轨道穿过的小世界。
 *
 * 它只出现在侧栏顶部，是这页唯一的装饰物——所以做成结构化的几何图形（圆 + 两条
 * 轨道弧），而不是一个抽象字母；配色全部走 `currentColor`，跟着强调色走。
 */
const ICON_BRAND: ReactNode = (
  <svg viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor" strokeWidth="1.5" aria-hidden="true" focusable="false">
    <circle cx="12" cy="12" r="4.6" />
    <path d="M12 7.4c2.9 0 5.3 2.1 5.3 4.6s-2.4 4.6-5.3 4.6" opacity="0.55" />
    <ellipse cx="12" cy="12" rx="9.4" ry="4.2" transform="rotate(-28 12 12)" />
    <circle cx="19.6" cy="8.1" r="1.5" fill="currentColor" stroke="none" />
  </svg>
);

const ICON_WORLD: ReactNode = (
  <svg viewBox="0 0 20 20" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true" focusable="false">
    <circle cx="10" cy="10" r="7.2" />
    <ellipse cx="10" cy="10" rx="3.1" ry="7.2" />
    <path d="M2.8 10h14.4" />
  </svg>
);

const ICON_UNIVERSE: ReactNode = (
  <svg viewBox="0 0 20 20" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true" focusable="false">
    <path d="M10 2.6 17.4 10 10 17.4 2.6 10Z" />
    <circle cx="10" cy="10" r="2.3" />
  </svg>
);

const ICON_APPROVALS: ReactNode = (
  <svg viewBox="0 0 20 20" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true" focusable="false">
    <rect x="4" y="3.6" width="12" height="13" rx="2.2" />
    <path d="M7.6 3.6V2.6h4.8v1" />
    <path d="M7.2 10.9l2 2 4-4.3" />
  </svg>
);

/** 媒体：一个画框 + 一道声波，两件事一眼分开。 */
const ICON_MEDIA: ReactNode = (
  <svg viewBox="0 0 20 20" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true" focusable="false">
    <rect x="2.8" y="4.4" width="10.4" height="8.4" rx="1.6" />
    <path d="M4.6 11.2 7.2 8.4l2.1 2.2 1.6-1.6 2 2.2" />
    <path d="M16.2 6.2v7.6M18 7.8v4.4" />
  </svg>
);

/** 内容包：一只带盖的箱子——「一包一包的数据」，也暗示它会被搬进搬出。 */
const ICON_CONTENT: ReactNode = (
  <svg viewBox="0 0 20 20" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true" focusable="false">
    <path d="M3 7.4h14v8.2a1.2 1.2 0 0 1-1.2 1.2H4.2A1.2 1.2 0 0 1 3 15.6Z" />
    <path d="M2.2 4.4h15.6v3H2.2Z" />
    <path d="M8 11h4" />
  </svg>
);

const ICON_APP_INFO: ReactNode = (
  <svg viewBox="0 0 20 20" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true" focusable="false">
    <circle cx="10" cy="10" r="7.2" />
    <path d="M10 9.2v4.6" />
    <circle cx="10" cy="6.5" r="0.9" fill="currentColor" stroke="none" />
  </svg>
);

/**
 * 页面渲染上下文：外壳把已经构造好的 client 交给页面，页面自己不碰 Tauri。
 * 这样外壳只知道「有哪些数据接缝」，不知道任何 IPC 命令名，测试也只需要换掉 client。
 */
export interface PageRenderProps {
  readonly loader: () => Promise<AppInfoDto>;
  readonly client: WorldProjectionClient;
  readonly aiClient: AiStatusClient;
  readonly universeClient: UniverseMapClient;
  readonly narrativeClient: NarrativeClient;
  readonly cardsClient: CardsClient;
  readonly diagnosticsClient: DiagnosticsClient;
  readonly layerViewClient: LayerViewClient;
  readonly stateViewClient: StateViewClient;
  readonly approvalsClient: ApprovalClient;
  /** 媒体生成传输（CAP-096）；生成要花钱，所以与其它接缝各自独立。 */
  readonly mediaClient: MediaClient;
  /** 内容包传输（JOB-0106）：八条命令会真的读写数据目录，因此单独一个接缝。 */
  readonly contentClient: ContentPackClient;
  readonly worldId?: string | null;
  /** 世界页上报概览，外壳把它画进顶栏（见 `WorldOverviewSummary`）。 */
  readonly onOverview?: (summary: WorldOverviewSummary | null) => void;
  /**
   * 挂到世界页的「推进」槽位。
   *
   * 世界页只留一个槽，因为它不该知道 IPC 怎么走；推进是外壳的动作，
   * 成功后要重读整页，而重读是外壳的事。
   */
  readonly advanceSlot?: (worldId: string | null) => ReactNode;
}

/**
 * 页面组件与 `AppProps` 之间的转接层：每个页面只取它需要的那几个 client。
 *
 * 这些函数都很薄，但它们让 `PAGES` 能写成数据：表里存组件，而不是存 `switch` 分支，
 * 加一个页面就加一行数据，导航、当前页渲染、页面标题三处同时生效。
 */
function WorldRoute({
  client,
  aiClient,
  narrativeClient,
  cardsClient,
  diagnosticsClient,
  layerViewClient,
  stateViewClient,
  worldId,
  onOverview,
  advanceSlot,
}: PageRenderProps) {
  return (
    <WorldPage
      client={client}
      aiClient={aiClient}
      narrativeClient={narrativeClient}
      cardsClient={cardsClient}
      diagnosticsClient={diagnosticsClient}
      layerViewClient={layerViewClient}
      stateViewClient={stateViewClient}
      onOverview={onOverview}
      advanceSlot={advanceSlot}
      worldId={worldId}
    />
  );
}

function UniverseRoute({ universeClient }: PageRenderProps) {
  return <UniversePage client={universeClient} />;
}

function ApprovalsRoute({ approvalsClient }: PageRenderProps) {
  return <ApprovalsPage client={approvalsClient} />;
}

function MediaRoute({ mediaClient, worldId }: PageRenderProps) {
  return (
    <main id="studio-main" tabIndex={-1} className="studio__page" data-testid="media-page">
      <header className="studio__header">
        <p className="studio__kicker">生成</p>
        <h1>媒体</h1>
        <p className="studio__subtitle">
          图像与语音 · <code>media_status</code> / <code>media_generate</code>
        </p>
      </header>
      <MediaPanel client={mediaClient} worldId={worldId ?? null} />
    </main>
  );
}

function ContentRoute({ contentClient }: PageRenderProps) {
  return <ContentPacksPage contentClient={contentClient} />;
}

function AppInfoRoute({ loader }: PageRenderProps) {
  return <AppInfoPage loader={loader} />;
}

/** 一个导航项 = 一个页面。表驱动，不再手写第二份页签列表。 */
export interface StudioPageEntry {
  /** 稳定的页面 id；与 `StudioPage` 联合类型一一对应。 */
  readonly id: StudioPage;
  /** 导航上的中文短标签。窄窗口折叠时被视觉隐藏，但仍留在无障碍名里。 */
  readonly label: string;
  /** 折叠态下唯一可见的东西，所以每个图标都必须能独立表意。 */
  readonly icon: ReactNode;
  /** 导航按钮的 `data-testid`。四个既有 testid 属于对外契约，不得改名。 */
  readonly testId: string;
  /** 页面组件。外壳只负责把 client 传下去。 */
  readonly component: ComponentType<PageRenderProps>;
  /**
   * 搁置：页面代码还在，但不出现在主导航里。
   *
   * 星图曾是唯一的搁置项（JOB-0087）：它的 DTO 没有坐标，节点位置由黄金角螺旋派生，
   * 读起来像一张「假装是宇宙的地图」。JOB-0088 里它被重新启用——**选星球这件事改在
   * 地图上做**（地图头部的「星球」一行读 `list_worlds`），星图退回它本来擅长的角色：
   * 按种子看一个宇宙的星系，不承担世界切换。
   *
   * 机制留着：PAGES 是全部页面，导航只渲染 NAV_PAGES，两者分开让「页面存在」与
   * 「页面可达」成为两件事，而不是靠删代码来表达。当前没有搁置项。
   */
  readonly parked?: boolean;
}

export const PAGES: readonly StudioPageEntry[] = [
  { id: 'world', label: '世界', icon: ICON_WORLD, testId: 'nav-world', component: WorldRoute },
  /* 内容包紧跟「世界」：它是造世界的输入，也是「这个世界用了哪份数据」的答案。
   * 排在「媒体」之前，让 approvals 与 app-info 仍然相邻、app-info 仍然收尾，
   * 侧栏现有的方向键/首尾顺序断言因此不用改一个字。 */
  { id: 'content', label: '内容包', icon: ICON_CONTENT, testId: 'nav-content', component: ContentRoute },
  { id: 'media', label: '媒体', icon: ICON_MEDIA, testId: 'nav-media', component: MediaRoute },
  { id: 'universe', label: '星图', icon: ICON_UNIVERSE, testId: 'nav-universe', component: UniverseRoute },
  { id: 'approvals', label: '审批队列', icon: ICON_APPROVALS, testId: 'nav-approvals', component: ApprovalsRoute },
  { id: 'app-info', label: '应用信息', icon: ICON_APP_INFO, testId: 'nav-app-info', component: AppInfoRoute },
];

/**
 * 主导航真正渲染的项：PAGES 去掉搁置的页面。
 *
 * roving tabindex、方向键首尾、折叠态宽度都按这一份算，否则「最后一个页签」会指向一个
 * 不存在的按钮，End 键会把焦点送到虚空里。
 */
export const NAV_PAGES: readonly StudioPageEntry[] = PAGES.filter((entry) => !entry.parked);

/**
 * 宽度阈值：≥1100px 时左侧导航常驻文字，窄了折成图标条。
 * 与 `styles.css` 里写死的 `--layout-nav-width` / `--layout-rail-width` 配套使用。
 */
const NAV_EXPANDED_QUERY = '(min-width: 1100px)';

/**
 * 主内容区的锚点 id。外壳的「跳到主内容」指向它，每个页面的 `<main>` 用的是同一个值。
 *
 * 同一时刻只有一个页面挂载（切页是整体重挂载），所以这个 id 不会重复；也正因为
 * 不靠卸载页签来解决焦点问题，锚点才需要一个稳定的落点。
 */
export const STUDIO_MAIN_ID = 'studio-main';

/**
 * 把焦点送到当前页面的主内容区。
 *
 * 先找 `#studio-main`（每个页面的 `<main>` 都带这个 id）；找不到就退回到文档里第一个
 * `<main>`，并临时补一个 `tabindex="-1"`——没有它就是「能看见但焦点落不上去」，
 * 跳转按钮会变成一声不响的假动作。这条兜底是为新增页面准备的：忘了写 id 也不会
 * 让键盘用户掉回外壳起点。
 */
function focusStudioMain(): void {
  const target =
    document.getElementById(STUDIO_MAIN_ID) ?? document.querySelector<HTMLElement>('main');
  if (target === null) {
    return;
  }
  if (!target.hasAttribute('tabindex')) {
    target.setAttribute('tabindex', '-1');
  }
  target.focus();
}

/**
 * 顶栏：应用名 / 世界上下文 / 右侧状态位。
 *
 * 驾驶舱的读法是从左到右「这是哪个应用 → 在看哪个世界 → 系统现在什么状态」。
 * 所有数字都来自 props，缺值显示「未选择世界」「—」「AI 未接入」——不写 0，也不猜。
 */
function StudioTopbar({ pageLabel, worldName, tick, aiEnabled, pendingApprovals }: TopbarProps) {
  const hasWorld = worldName !== null && worldName !== undefined && worldName.trim() !== '';
  const tickText = tick !== null && tick !== undefined && tick.trim() !== '' ? tick : null;
  const pendingText =
    pendingApprovals === null || pendingApprovals === undefined ? null : String(pendingApprovals);

  const aiLabel = aiEnabled === true ? 'AI 已启用' : aiEnabled === false ? 'AI 已关闭' : 'AI 未接入';
  const aiTitle =
    aiEnabled === true
      ? 'AI 侧车已启用：模型只生成提案，落地仍由 world-sim 裁决。'
      : aiEnabled === false
        ? 'AI 侧车已关闭：世界推进不等待模型。'
        : '没有拿到 AI 开关状态；这一位不显示猜测值。';

  const pendingVariant = pendingText === null ? 'quiet' : pendingApprovals === 0 ? 'quiet' : 'warn';
  const pendingTitle =
    pendingText === null
      ? '没有接入待审批计数；这一位不显示 0。'
      : pendingApprovals === 0
        ? '队列里没有等待裁决的请求。'
        : '队列里有等待人工裁决的请求；未裁决的请求不等于权限。';

  return (
    <header className="topbar" data-testid="studio-topbar">
      {/* 应用名归左侧栏的品牌块；顶栏只回答「现在在哪一页」。 */}
      <div className="topbar__crumb">
        <span className="topbar__crumb-root">驾驶舱</span>
        <span className="topbar__crumb-sep" aria-hidden="true">
          /
        </span>
        <span className="topbar__crumb-page" data-testid="topbar-page">
          {pageLabel}
        </span>
      </div>

      <div className="topbar__context">
        <Stat
          label="世界"
          value={hasWorld ? worldName : null}
          missingText="未选择世界"
          mono={false}
          title={hasWorld ? undefined : '还没有选定世界：世界页列出可用世界后由外层传入。'}
          testId="topbar-world"
        />
        {/* tick 是驾驶舱里唯一的「进度」数字，全屏只有它用主读数档（其余读数保持 md）。 */}
        <Stat
          label="tick"
          value={tickText}
          unit={tickText === null ? undefined : 'tick'}
          missingText="—"
          title={tickText === null ? '没有拿到当前世界的 tick；tick 是逻辑时间，不从墙钟推算。' : undefined}
          testId="topbar-tick"
          className="ds-stat--hero"
        />
      </div>

      <div className="topbar__status">
        <Badge variant={aiEnabled === true ? 'ok' : 'quiet'} title={aiTitle} testId="topbar-ai">
          {aiLabel}
        </Badge>
        <Badge variant={pendingVariant} mono title={pendingTitle} testId="topbar-pending">
          待审批 {pendingText ?? '—'}
        </Badge>
      </div>
    </header>
  );
}

export function App({
  loader = loadAppInfo,
  client = DEFAULT_PROJECTION_CLIENT,
  aiClient = DEFAULT_AI_CLIENT,
  universeClient = DEFAULT_UNIVERSE_CLIENT,
  narrativeClient = DEFAULT_NARRATIVE_CLIENT,
  cardsClient = DEFAULT_CARDS_CLIENT,
  diagnosticsClient = DEFAULT_DIAGNOSTICS_CLIENT,
  layerViewClient = DEFAULT_LAYER_VIEW_CLIENT,
  stateViewClient = DEFAULT_STATE_VIEW_CLIENT,
  approvalsClient = DEFAULT_APPROVALS_CLIENT,
  mediaClient = DEFAULT_MEDIA_CLIENT,
  contentClient = DEFAULT_CONTENT_PACK_CLIENT,
  advanceClient = DEFAULT_ADVANCE_CLIENT,
  worldId,
  initialPage = 'world',
  worldName,
  tick,
  aiEnabled,
  pendingApprovals,
}: AppProps) {
  const [page, setPage] = useState<StudioPage>(initialPage);
  /**
   * 折叠判定走 hook 而不是纯 CSS：CSS 能隐藏文字，但 `title`（悬停提示）与
   * 折叠态下的排版差异需要同一份判定，否则宽窄两态会在 JS 与 CSS 之间打架。
   * 没有 `matchMedia` 的宿主（jsdom）按宽窗口渲染，测试因此看到常驻导航。
   */
  const navExpanded = useMediaQuery(NAV_EXPANDED_QUERY);

  /**
   * 主题意图（自动 / 亮 / 暗）。初始值直接读存储：`main.tsx` 已经在首帧前把
   * `data-theme` 落好了，这里再读一次是为了让开关的按下态与 DOM 上的属性同源——
   * 只读 DOM 属性的话，「跟随系统」会被解析成具体的一档，开关就再也回不到自动。
   */
  const [theme, setTheme] = useState<ThemeChoice>(() => readStoredTheme());
  /** 系统是否偏好暗色。没有 matchMedia 的宿主（jsdom）按亮色算。 */
  const systemDark = useMediaQuery(DARK_SCHEME_QUERY, false);

  /**
   * 意图或系统偏好变了就重算一次并写到根元素上。这里不订阅「每帧」——
   * `useMediaQuery` 只在媒体查询真的翻转时通知。
   */
  useEffect(() => {
    applyTheme(resolveTheme(theme, systemDark));
  }, [theme, systemDark]);

  /** 换主题：先落 DOM 再写存储，用户点下去的那一帧就是新配色，不等下次启动。 */
  const changeTheme = (choice: ThemeChoice) => {
    setTheme(choice);
    storeTheme(choice);
  };

  /**
   * 导航的 roving tabindex：五个页签只留一个 Tab 停靠点。
   *
   * 视觉验收实测：媒体页一轮 Tab 有 76%、应用信息页有 89% 停在常驻外壳上，主内容
   * 反而要按十几次才到得了。页签本身不能靠卸载省掉（切页不卸载是既有设计），
   * 所以改成「一个停靠点 + 方向键换页签」：Tab 只把焦点交给当前页那一个，进入后
   * 用方向键 / Home / End 移动焦点，Enter 或空格才真正切页（原生 button 行为）。
   */
  const navRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const [navCursor, setNavCursor] = useState(() =>
    Math.max(
      0,
      NAV_PAGES.findIndex((entry) => entry.id === initialPage),
    ),
  );

  /**
   * 页签被别处切走时（例如 Agent 栏的「打开审批队列」）把停靠点带过去，
   * 否则唯一可 Tab 到的那个页签会指向一个已经不在当前页的条目。
   */
  useEffect(() => {
    setNavCursor(
      Math.max(
        0,
        NAV_PAGES.findIndex((entry) => entry.id === page),
      ),
    );
  }, [page]);

  /** 把焦点移到第 index 个页签，并让它成为唯一停靠点。 */
  const focusNav = (index: number) => {
    const target = navRefs.current[index];
    if (target === null || target === undefined) {
      return;
    }
    setNavCursor(index);
    target.focus();
  };

  /** 竖排导航用上下键；左右键一并支持，因为折叠成图标条后它看起来也像横排。 */
  const onNavKeyDown = (event: KeyboardEvent<HTMLButtonElement>, index: number) => {
    const last = NAV_PAGES.length - 1;
    switch (event.key) {
      case 'ArrowDown':
      case 'ArrowRight':
        event.preventDefault();
        focusNav(index === last ? 0 : index + 1);
        break;
      case 'ArrowUp':
      case 'ArrowLeft':
        event.preventDefault();
        focusNav(index === 0 ? last : index - 1);
        break;
      case 'Home':
        event.preventDefault();
        focusNav(0);
        break;
      case 'End':
        event.preventDefault();
        focusNav(last);
        break;
      default:
        break;
    }
  };

  /*
   * 顶栏的两个数只能来自真实读数：世界名与 tick 由世界页上报（它已经查过概览），
   * AI 与待批数由 Agent 栏上报（它已经查过队列）。外壳自己不查，免得同一 tick 里
   * 出现两个不同的数。读不出来时保持 `null`，顶栏显示「未选择世界」「—」。
   */
  const [overview, setOverview] = useState<WorldOverviewSummary | null>(null);
  const [dock, setDock] = useState<DockSnapshot | null>(null);
  /*
   * 推进纪元：每成功推进一次就 +1，页面 key 随之变化而整体重挂载。
   *
   * 只更新顶栏 tick 是不够的——面板里每一行都带着它读到的那个 tick，
   * 换 tick 而不重读，界面就把旧世界的事实当成新世界的。
   */
  const [advanceEpoch, setAdvanceEpoch] = useState(0);
  /*
   * 推进报告里的新 tick。单独存一份，而不是去改 `overview`：概览可能压根没读到行
   * （空世界、查询未落），那时候没有「名字」可配，硬造一个对象就是在编数据。
   */
  const [advancedTick, setAdvancedTick] = useState<string | null>(null);

  const active: StudioPageEntry | undefined = PAGES.find((entry) => entry.id === page);
  const ActivePage: ComponentType<PageRenderProps> | undefined = active?.component;

  const renderProps: PageRenderProps = {
    loader,
    client,
    aiClient,
    universeClient,
    narrativeClient,
    cardsClient,
    diagnosticsClient,
    layerViewClient,
    stateViewClient,
    approvalsClient,
    mediaClient,
    contentClient,
    worldId,
    onOverview: setOverview,
    advanceSlot: (advancing: string | null) => (
      <>
        <AdvanceControl
          client={advanceClient}
          worldId={advancing}
          onAdvanced={(nextTick) => {
            setAdvancedTick(nextTick);
            setAdvanceEpoch((epoch) => epoch + 1);
          }}
        />
        <CommandPanel worldId={advancing} />
      </>
    ),
  };

  return (
    <div className="studio" data-testid="studio-app" data-nav={navExpanded ? 'expanded' : 'compact'}>
      {/* 外壳的第一个焦点停靠点：不点它也能用 Tab 走过去，但它让键盘用户一步到正文，
       * 不必先穿过导航与右侧 Agent 栏的十几个控件。目标 #studio-main 由当前页面的
       * <main> 提供（页签切换是整体重挂载，所以同一时刻只有一个主内容区）。
       * 视觉上常态移出视口，只在聚焦时落下（见 .skip-link）。 */}
      <a
        className="skip-link"
        href={`#${STUDIO_MAIN_ID}`}
        data-testid="studio-skip-link"
        onClick={(event) => {
          /* 锚点跳转在部分引擎里只滚动、不把焦点交给目标，那样「跳到主内容」之后按 Tab
           * 还是从外壳继续走，等于没跳。这里显式聚焦，并顺手避免把 #studio-main 写进
           * 窗口地址（应用没有路由，地址栏里的锚点只会变成噪音）。 */
          event.preventDefault();
          focusStudioMain();
        }}
      >
        跳到主内容
      </a>

      <StudioTopbar
        pageLabel={active?.label ?? ''}
        worldName={worldName ?? overview?.name ?? null}
        tick={tick ?? advancedTick ?? overview?.tick ?? null}
        aiEnabled={aiEnabled ?? dock?.aiEnabled ?? null}
        pendingApprovals={pendingApprovals ?? dock?.pendingApprovals ?? null}
      />

      {/* 侧栏把「我是谁 / 去哪 / 怎么显示」三件事收在一列：品牌块在最上，导航居中，
       * 主题与版本落在最下。它占据 grid 的 nav 区，所以折叠成图标条时只有这一列变窄，
       * 页面与 Agent 栏不动。 */}
      <div className="studio__sidebar">
        <div className="studio__brand" data-testid="studio-brand">
          <span className="studio__brand-mark" aria-hidden="true">
            {ICON_BRAND}
          </span>
          <span className="studio__brand-name">WorldCreation</span>
          <span className="studio__brand-tag">模拟器驾驶舱</span>
        </div>

        <nav className="studio__nav" aria-label="主导航" data-testid="studio-nav">
          {NAV_PAGES.map((entry, index) => {
            const selected = entry.id === page;
            return (
              <button
                key={entry.id}
                type="button"
                ref={(element) => {
                  navRefs.current[index] = element;
                }}
                className={selected ? 'nav__tab nav__tab--active' : 'nav__tab'}
                data-testid={entry.testId}
                data-state={selected ? 'active' : 'idle'}
                aria-current={selected ? 'page' : undefined}
                /* 整个导航只剩一个 Tab 停靠点，其余靠方向键进入。 */
                tabIndex={index === navCursor ? 0 : -1}
                onKeyDown={(event) => onNavKeyDown(event, index)}
                /* 折叠态只剩图标，悬停提示补回被视觉隐藏的标签。 */
                title={navExpanded ? undefined : entry.label}
                onClick={() => {
                  setNavCursor(index);
                  setPage(entry.id);
                }}
              >
                <span className="nav__icon">{entry.icon}</span>
                <span className="nav__label">{entry.label}</span>
              </button>
            );
          })}
        </nav>

        <div className="studio__sidebar-foot">
          <ThemeToggle choice={theme} onChange={changeTheme} />
        </div>
      </div>

      {ActivePage !== undefined ? (
        <ActivePage key={`${page}-${advanceEpoch}`} {...renderProps} />
      ) : null}

      {/* 常驻的 Agent 栏：在页面切换之外渲染一次，切页不卸载。
       * 队列不绑世界也不绑页签，所以它不该随页面重建——重建会丢掉「刚刷新过」的
       * 状态，也会让裁决完的行重新闪一次 loading。 */}
      <AgentDock
        approvalClient={approvalsClient}
        aiClient={aiClient}
        onStateChange={setDock}
        onOpenApprovals={() => {
          setPage('approvals');
        }}
      />
    </div>
  );
}

type UpdatePanelState =
  | { status: 'idle' }
  | { status: 'checking' }
  | { status: 'result'; result: UpdateCheckDto }
  | { status: 'error'; message: string };

/**
 * 自动更新面板：只在用户点击后访问网络，不在挂载时偷偷请求。
 *
 * `installUpdate` 在 Windows 上会让宿主进程退出，因此安装按钮只在
 * `state=available` 时出现；成功路径不会回到这里，失败才显示错误。
 */
function UpdatePanel() {
  const [state, setState] = useState<UpdatePanelState>({ status: 'idle' });

  const check = () => {
    setState({ status: 'checking' });
    checkForUpdate().then(
      (result) => setState({ status: 'result', result }),
      (error: unknown) =>
        setState({ status: 'error', message: toTypedApiError(error).message }),
    );
  };

  const install = () => {
    setState({ status: 'checking' });
    installUpdate().then(
      (result) => setState({ status: 'result', result }),
      (error: unknown) =>
        setState({ status: 'error', message: toTypedApiError(error).message }),
    );
  };

  return (
    <section className="panel" data-testid="update-panel" aria-live="polite">
      <h2>自动更新</h2>
      <p>
        更新源由宿主环境变量 <code>WORLDCREATION_UPDATE_ENDPOINT</code> 指定；更新包必须通过
        内置公钥验签，验签失败不会安装。
      </p>

      {state.status === 'idle' ? (
        <p className="hint" data-testid="update-idle">
          尚未检查。
        </p>
      ) : null}

      {state.status === 'checking' ? (
        <p className="hint" data-testid="update-checking">
          正在检查或安装，请稍候…
        </p>
      ) : null}

      {state.status === 'error' ? (
        <p className="error-message" data-testid="update-error" role="alert">
          {state.message}
        </p>
      ) : null}

      {state.status === 'result' ? (
        <dl className="facts" data-testid="update-result">
          <div className="facts__row">
            <dt>当前版本</dt>
            <dd data-testid="update-current-version">{state.result.currentVersion}</dd>
          </div>
          <div className="facts__row">
            <dt>状态</dt>
            <dd data-testid="update-state">{state.result.state}</dd>
          </div>
          {state.result.version ? (
            <div className="facts__row">
              <dt>可用版本</dt>
              <dd data-testid="update-version">{state.result.version}</dd>
            </div>
          ) : null}
          {state.result.notes ? (
            <div className="facts__row">
              <dt>更新说明</dt>
              <dd data-testid="update-notes">{state.result.notes}</dd>
            </div>
          ) : null}
          {state.result.endpoint ? (
            <div className="facts__row">
              <dt>更新源</dt>
              <dd className="facts__path" data-testid="update-endpoint">
                {state.result.endpoint}
              </dd>
            </div>
          ) : null}
        </dl>
      ) : null}

      <div className="button-row">
        <button
          type="button"
          className="button"
          data-testid="update-check"
          onClick={check}
          disabled={state.status === 'checking'}
        >
          检查更新
        </button>
        {state.status === 'result' && state.result.state === 'available' ? (
          <button
            type="button"
            className="button"
            data-testid="update-install"
            onClick={install}
          >
            下载并安装 {state.result.version}
          </button>
        ) : null}
      </div>
    </section>
  );
}

function AppInfoPage({ loader }: { loader: () => Promise<AppInfoDto> }) {
  const [view, setView] = useState<AppInfoView>({ status: 'loading' });
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let cancelled = false;
    setView({ status: 'loading' });

    loader().then(
      (info) => {
        if (!cancelled) {
          setView(classifyInfo(info));
        }
      },
      (error: unknown) => {
        if (!cancelled) {
          setView(classifyError(toTypedApiError(error)));
        }
      },
    );

    return () => {
      cancelled = true;
    };
  }, [loader, attempt]);

  const retry = () => {
    setAttempt((value) => value + 1);
  };

  return (
    <main id="studio-main" tabIndex={-1} className="studio__page" data-testid="app-info">
      <header className="studio__header">
        <p className="studio__kicker">宿主</p>
        <h1>应用信息</h1>
        <p className="studio__subtitle">
          应用信息探针 · <code>get_app_info</code>
        </p>
      </header>

      {view.status === 'loading' ? (
        <section className="panel" data-testid="state-loading" aria-live="polite">
          <h2>正在读取应用信息…</h2>
          <p>正在调用本地 Tauri command，请稍候。</p>
        </section>
      ) : null}

      {view.status === 'empty' ? (
        <section className="panel" data-testid="state-empty">
          <h2>尚未配置数据目录</h2>
          <p>探针调用成功，但没有返回可用的数据目录（data_dir 为空），因此还不能显示应用状态。</p>
          <dl className="facts">
            <div className="facts__row">
              <dt>视图模式</dt>
              <dd data-testid="empty-view-mode">{view.info.view_mode}</dd>
            </div>
            <div className="facts__row">
              <dt>correlation id</dt>
              <dd>
                <CorrelationId value={view.info.correlation_id} testId="empty-correlation-id" />
              </dd>
            </div>
          </dl>
          <button type="button" className="button" data-testid="retry" onClick={retry}>
            重新探测
          </button>
        </section>
      ) : null}

      {view.status === 'ready' ? (
        <section className="panel" data-testid="state-ready">
          <h2>已就绪</h2>
          <dl className="facts">
            <div className="facts__row">
              <dt>应用版本</dt>
              <dd data-testid="app-version">{view.info.app_version}</dd>
            </div>
            <div className="facts__row">
              <dt>契约版本</dt>
              <dd data-testid="contract-version">{view.info.contract_version}</dd>
            </div>
            <div className="facts__row">
              <dt>schema 版本</dt>
              <dd data-testid="schema-version">{view.info.schema_version}</dd>
            </div>
            <div className="facts__row">
              <dt>数据目录</dt>
              <dd className="facts__path" data-testid="data-dir">
                {view.info.data_dir}
              </dd>
            </div>
            <div className="facts__row">
              <dt>视图模式</dt>
              <dd data-testid="view-mode">{view.info.view_mode}</dd>
            </div>
            <div className="facts__row">
              <dt>correlation id</dt>
              <dd>
                <CorrelationId value={view.info.correlation_id} testId="correlation-id" />
              </dd>
            </div>
          </dl>
          <button type="button" className="button" data-testid="retry" onClick={retry}>
            重新探测
          </button>
        </section>
      ) : null}

      {view.status === 'error' ? (
        <section className="panel panel--danger" data-testid="state-error" role="alert">
          <h2>调用失败</h2>
          <p className="error-line">
            <span className="error-line__label">错误码</span>
            <code className="error-line__code" data-testid="error-code">
              {view.error.code}
            </code>
          </p>
          <p className="error-message" data-testid="error-message">
            {view.error.message}
          </p>
          <p className="error-line">
            <span className="error-line__label">correlation id</span>
            <CorrelationId value={view.error.correlationId} testId="error-correlation-id" />
          </p>
          <p className="hint">请把错误码和 correlation id 一并提供给支持人员，便于定位同一条日志。</p>
          <button type="button" className="button" data-testid="retry" onClick={retry}>
            重试
          </button>
        </section>
      ) : null}

      {view.status === 'backpressure' ? (
        <section
          className="panel panel--warn"
          data-testid="state-backpressure"
          role="status"
          aria-live="polite"
        >
          <h2>模拟无法跟上（BACKPRESSURE）</h2>
          <p data-testid="backpressure-explanation">
            模拟无法跟上请求的推进速度：世界会落后于墙钟时间，但不会跳过 tick，也不会悄悄改写历史。
            这是负载保护信号，不是通用故障——请降低推进速度，或等待积压处理完毕后再继续。
          </p>
          <p className="error-line">
            <span className="error-line__label">错误码</span>
            <code className="error-line__code" data-testid="backpressure-code">
              {view.error.code}
            </code>
          </p>
          <p className="error-message" data-testid="backpressure-message">
            {view.error.message}
          </p>
          <p className="error-line">
            <span className="error-line__label">correlation id</span>
            <CorrelationId value={view.error.correlationId} testId="backpressure-correlation-id" />
          </p>
          <button type="button" className="button" data-testid="retry" onClick={retry}>
            重试
          </button>
        </section>
      ) : null}

      <UpdatePanel />
    </main>
  );
}